//! Files and folders for front-ends: import (a file or a whole folder), export, progress and
//! cancellation, and the small helpers they share. The vault format and the streaming code
//! live in `elba-core`; this is only the part every front-end would otherwise copy.
use elba_core::{archive, Error, ItemId, ItemKind, Vault};
use elba_platform::fs::{OpenOptionsExt, NOFOLLOW};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// How far a long job has got, and a flag to stop it. Shared between the vault thread (which
/// writes it) and the window (which reads it and may cancel).
#[derive(Default)]
pub struct JobProgress {
    done: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
}

impl JobProgress {
    pub fn start(&self, total: u64) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total.max(1), Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    /// 0.0 to 1.0.
    pub fn fraction(&self) -> f32 {
        (self.done() as f64 / self.total().max(1) as f64).min(1.0) as f32
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The callback `elba-core` calls with the running byte count; `false` stops the job.
    pub fn cb(&self) -> impl Fn(u64) -> bool + Sync + '_ {
        move |n| {
            self.done.store(n, Ordering::Relaxed);
            !self.cancel.load(Ordering::Relaxed)
        }
    }

    /// A cancelled job can surface as an I/O error; report it as what it is.
    pub fn map(&self, e: Error) -> Error {
        if self.is_cancelled() && !matches!(e, Error::Cancelled) {
            Error::Cancelled
        } else {
            e
        }
    }
}

struct Counting<'a, T> {
    inner: T,
    p: &'a JobProgress,
    n: u64,
}

impl<T: Read> Read for Counting<'_, T> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.p.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Other, "cancelled"));
        }
        let k = self.inner.read(b)?;
        self.n += k as u64;
        self.p.done.store(self.n, Ordering::Relaxed);
        Ok(k)
    }
}

impl<T: Write> Write for Counting<'_, T> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.p.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Other, "cancelled"));
        }
        let k = self.inner.write(b)?;
        self.n += k as u64;
        self.p.done.store(self.n, Ordering::Relaxed);
        Ok(k)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The last part of a path, without control characters; never empty, `.` or `..`.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let c: String = last.chars().filter(|c| !c.is_control()).collect();
    match c.trim() {
        "" | "." | ".." => "item".into(),
        s => s.chars().take(200).collect(),
    }
}

/// `dir/name`, or `dir/name (1)`, `dir/name (2)` ... so nothing is ever overwritten.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    dir.join(format!("{stem}-{}{ext}", std::process::id()))
}

/// Total size of the files under `p` (symlinks and special files count as nothing).
pub fn tree_bytes(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.is_file() {
        m.len()
    } else if m.is_dir() {
        fs::read_dir(p).map(|rd| rd.flatten().map(|e| tree_bytes(&e.path())).sum()).unwrap_or(0)
    } else {
        0
    }
}

/// Encrypt a file or a folder into the vault. Symbolic links are refused, not followed.
pub fn import_path(v: &mut Vault, path: &Path, p: &JobProgress) -> Result<ItemId, Error> {
    let meta = fs::symlink_metadata(path)?;
    let name = safe_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    p.start(tree_bytes(path));
    let res = if meta.is_dir() {
        archive::import_dir_with(v, path, &name, &p.cb()).map(|(id, _)| id)
    } else if meta.is_file() {
        let f = fs::OpenOptions::new().read(true).custom_flags(NOFOLLOW).open(path)?;
        let mut r = Counting { inner: f, p, n: 0 };
        v.put_blob(ItemKind::File, &name, &mut r)
    } else {
        Err(Error::InvalidParams("only plain files and folders can be imported"))
    };
    res.map_err(|e| p.map(e))
}

/// Decrypt an item into `dest_dir` under a name that does not exist yet. Returns the new path.
pub fn export_item(v: &Vault, id: ItemId, dest_dir: &Path, p: &JobProgress) -> Result<PathBuf, Error> {
    let info = v.info(id)?;
    let target = unique_path(dest_dir, &safe_name(&info.name));
    p.start(info.size);
    let res: Result<(), Error> = if info.kind == ItemKind::Folder {
        archive::export_dir_with(v, id, &target, &p.cb())
    } else {
        (|| {
            let f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target)?;
            let mut w = Counting { inner: f, p, n: 0 };
            let r = v.read_file(id, &mut w).map(|_| ());
            drop(w);
            if r.is_err() {
                let _ = fs::remove_file(&target);
            }
            r
        })()
    };
    res.map_err(|e| p.map(e))?;
    Ok(target)
}

/// Overwrite with zeros, then delete. On SSDs and copy-on-write file systems (APFS) this does
/// NOT make the old data unrecoverable; say so wherever it is offered.
pub fn remove_original(p: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(p)?;
    if m.is_dir() {
        for e in fs::read_dir(p)? {
            remove_original(&e?.path())?;
        }
        fs::remove_dir(p)
    } else if m.is_file() {
        if let Ok(mut f) = fs::OpenOptions::new().write(true).open(p) {
            let zeros = vec![0u8; 1 << 20];
            let mut left = m.len();
            while left > 0 {
                let n = left.min(zeros.len() as u64) as usize;
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                left -= n as u64;
            }
            let _ = f.sync_all();
        }
        fs::remove_file(p)
    } else {
        fs::remove_file(p)
    }
}

/// Ask the system to open a path in the default application.
pub fn launch(path: &Path) -> bool {
    let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(cmd)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}
