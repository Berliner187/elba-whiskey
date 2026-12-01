//! Temporary plaintext sessions for opening vault files in other programs.
//!
//! Plaintext lives only in a RAM-backed directory that is wiped and removed on close/drop.
//! Linux: a directory on tmpfs/ramfs (verified via /proc/mounts), mode 0700.
//! macOS: RAM disk via `hdiutil` (EXPERIMENTAL, not verified on real hardware yet).
//!
//! Residual risks (documented to the user): tmpfs pages may be swapped on systems with
//! unencrypted swap; the program that opens the file may keep its own caches or previews.
use crate::archive;
use crate::crypto::{fill_random, random_array};
use crate::error::{Error, Result};
use crate::progress::{CbReader, CbWriter};
use crate::{ItemId, ItemKind, ProgressFn, Vault};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub struct SecureDir {
    root: PathBuf,
    #[cfg(target_os = "macos")]
    dev: Option<String>,
    done: bool,
}

#[cfg(target_os = "linux")]
fn unescape_mount(s: &str) -> String {
    s.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\")
}

/// File-system type of the mount that contains `path` (longest mount-point prefix).
#[cfg(target_os = "linux")]
fn fs_type(path: &Path) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut it = line.split_whitespace();
        let (_dev, mp, ty) = (it.next()?, it.next()?, it.next()?);
        let mp = PathBuf::from(unescape_mount(mp));
        if real.starts_with(&mp) {
            let len = mp.as_os_str().len();
            if best.as_ref().map_or(true, |(l, _)| len >= *l) {
                best = Some((len, ty.to_string()));
            }
        }
    }
    best.map(|(_, t)| t)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl SecureDir {
    #[cfg(target_os = "linux")]
    pub fn create() -> Result<SecureDir> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(x) = std::env::var_os("XDG_RUNTIME_DIR") {
            candidates.push(PathBuf::from(x));
        }
        candidates.push(PathBuf::from("/dev/shm"));
        for base in candidates {
            if !base.is_dir() {
                continue;
            }
            if !matches!(fs_type(&base).as_deref(), Some("tmpfs") | Some("ramfs")) {
                continue;
            }
            let root = base.join(format!("elba-{}", hex(&random_array::<16>()?)));
            if fs::DirBuilder::new().mode(0o700).create(&root).is_ok() {
                return Ok(SecureDir { root, done: false });
            }
        }
        Err(Error::Session("no RAM-backed directory available".into()))
    }

    #[cfg(target_os = "macos")]
    pub fn create() -> Result<SecureDir> {
        use std::process::Command;
        let sectors = 512u64 * 2048; // 512 MiB
        let out = Command::new("hdiutil")
            .args(["attach", "-nomount", &format!("ram://{sectors}")])
            .output()?;
        if !out.status.success() {
            return Err(Error::Session("hdiutil attach failed".into()));
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let dev = text.split_whitespace().next().unwrap_or("").to_string();
        if !dev.starts_with("/dev/disk") {
            return Err(Error::Session("unexpected hdiutil output".into()));
        }
        let detach = |d: &str| {
            let _ = Command::new("hdiutil").args(["detach", d, "-force"]).output();
        };
        let vol = format!("Elba{}", hex(&random_array::<4>()?));
        let ok = Command::new("diskutil")
            .args(["erasevolume", "HFS+", &vol, &dev])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let root = PathBuf::from(format!("/Volumes/{vol}"));
        if !ok || !root.is_dir() {
            detach(&dev);
            return Err(Error::Session("could not create RAM volume".into()));
        }
        // Keep Spotlight away from decrypted files.
        let _ = fs::write(root.join(".metadata_never_index"), b"");
        let _ = fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        Ok(SecureDir { root, dev: Some(dev), done: false })
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub fn create() -> Result<SecureDir> {
        Err(Error::Unsupported("secure sessions need Linux or macOS"))
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Overwrite and remove everything; detach the RAM disk on macOS.
    pub fn destroy(mut self) -> Result<()> {
        self.cleanup()
    }

    fn cleanup(&mut self) -> Result<()> {
        if self.done {
            return Ok(());
        }
        self.done = true;
        #[cfg(target_os = "macos")]
        {
            // The RAM volume root cannot be removed; wipe what we can, then detach the disk.
            let _ = wipe_contents(&self.root);
            if let Some(dev) = &self.dev {
                let ok = std::process::Command::new("hdiutil")
                    .args(["detach", dev, "-force"])
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false);
                if !ok {
                    return Err(Error::Session("could not detach the RAM disk".into()));
                }
            }
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            wipe_tree(&self.root)
        }
    }
}

impl Drop for SecureDir {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

/// Overwrite and delete everything inside `dir`, keeping going after errors.
fn wipe_contents(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let mut first_err: Option<Error> = None;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        let ft = e.file_type()?;
        let res: Result<()> = if ft.is_dir() {
            wipe_tree(&p)
        } else if ft.is_file() {
            if let Ok(meta) = fs::metadata(&p) {
                if let Ok(mut f) = OpenOptions::new().write(true).open(&p) {
                    let mut left = meta.len();
                    let mut buf = vec![0u8; 64 * 1024];
                    while left > 0 {
                        let n = left.min(buf.len() as u64) as usize;
                        let _ = fill_random(&mut buf[..n]);
                        if f.write_all(&buf[..n]).is_err() {
                            break;
                        }
                        left -= n as u64;
                    }
                    let _ = f.sync_all();
                }
            }
            fs::remove_file(&p).map_err(Error::from)
        } else {
            fs::remove_file(&p).map_err(Error::from) // symlink or special file made by an application
        };
        if let Err(e) = res {
            first_err.get_or_insert(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn wipe_tree(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let r = wipe_contents(dir);
    let r2 = fs::remove_dir(dir).map_err(Error::from);
    r.and(r2)
}

/// An item that has been decrypted into a [`SecureDir`].
pub struct Open {
    pub path: PathBuf,
    id: ItemId,
    kind: ItemKind,
    digest: blake3::Hash,
}

fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last.chars().filter(|c| *c != '\0' && !c.is_control()).collect();
    match cleaned.trim() {
        "" | "." | ".." => "item".to_string(),
        s => s.chars().take(200).collect(),
    }
}

struct HashingWriter<W: Write>(W, blake3::Hasher);
impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.0.write(b)?;
        self.1.update(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct HashingReader<R: Read>(R, blake3::Hasher);
impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(b)?;
        self.1.update(&b[..n]);
        Ok(n)
    }
}

fn file_digest(p: &Path) -> io::Result<blake3::Hash> {
    let mut f = fs::File::open(p)?;
    let mut h = blake3::Hasher::new();
    io::copy(&mut f, &mut h)?;
    Ok(h.finalize())
}

/// Content digest of a directory tree (regular files and directories only, sorted).
fn tree_digest(root: &Path) -> io::Result<blake3::Hash> {
    fn go(dir: &Path, rel: &Path, h: &mut blake3::Hasher) -> io::Result<()> {
        let mut ents: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let ft = e.file_type()?;
            let r = rel.join(e.file_name());
            let rb = r.as_os_str().as_encoded_bytes_compat();
            if ft.is_dir() {
                h.update(b"D");
                h.update(&(rb.len() as u64).to_le_bytes());
                h.update(&rb);
                go(&e.path(), &r, h)?;
            } else if ft.is_file() {
                h.update(b"F");
                h.update(&(rb.len() as u64).to_le_bytes());
                h.update(&rb);
                h.update(file_digest(&e.path())?.as_bytes());
            }
        }
        Ok(())
    }
    let mut h = blake3::Hasher::new();
    go(root, Path::new(""), &mut h)?;
    Ok(h.finalize())
}

trait EncodedBytes {
    fn as_encoded_bytes_compat(&self) -> Vec<u8>;
}
impl EncodedBytes for std::ffi::OsStr {
    fn as_encoded_bytes_compat(&self) -> Vec<u8> {
        std::os::unix::ffi::OsStrExt::as_bytes(self).to_vec()
    }
}

/// Decrypt a `File` or `Folder` item into the session directory.
pub fn open_item(dir: &SecureDir, vault: &Vault, id: ItemId) -> Result<Open> {
    open_item_with(dir, vault, id, &|_| true)
}

pub fn open_item_with(dir: &SecureDir, vault: &Vault, id: ItemId, cb: ProgressFn<'_>) -> Result<Open> {
    let info = vault.info(id)?;
    if !matches!(info.kind, ItemKind::File | ItemKind::Folder) {
        return Err(Error::InvalidParams("only files and folders can be opened in a session"));
    }
    let sub = dir.path().join(&hex(&id.to_le_bytes())[..8]);
    fs::DirBuilder::new().mode(0o700).create(&sub)?;
    let path = sub.join(safe_name(&info.name));
    let res: Result<Open> = (|| match info.kind {
        ItemKind::File => {
            let f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
            let mut w = CbWriter { inner: HashingWriter(f, blake3::Hasher::new()), cb, n: 0 };
            vault.read_file(id, &mut w)?;
            w.flush()?;
            Ok(Open { path: path.clone(), id, kind: info.kind, digest: w.inner.1.finalize() })
        }
        _ => {
            archive::export_dir_with(vault, id, &path, cb)?;
            let digest = tree_digest(&path)?;
            Ok(Open { path: path.clone(), id, kind: info.kind, digest })
        }
    })();
    if res.is_err() {
        let _ = wipe_tree(&sub);
    }
    res
}

/// Write changes back into the vault if the plaintext was modified. Returns `true` if updated.
pub fn sync_back(vault: &mut Vault, open: &mut Open) -> Result<bool> {
    sync_back_with(vault, open, &|_| true)
}

pub fn sync_back_with(vault: &mut Vault, open: &mut Open, cb: ProgressFn<'_>) -> Result<bool> {
    match open.kind {
        ItemKind::File => {
            if file_digest(&open.path)? == open.digest {
                return Ok(false);
            }
            let f = fs::File::open(&open.path)?;
            let mut r = CbReader { inner: HashingReader(f, blake3::Hasher::new()), cb, n: 0 };
            vault.replace_file(open.id, &mut r)?;
            open.digest = r.inner.1.finalize();
            Ok(true)
        }
        ItemKind::Folder => {
            let now = tree_digest(&open.path)?;
            if now == open.digest {
                return Ok(false);
            }
            archive::replace_dir_with(vault, open.id, &open.path, cb)?;
            open.digest = tree_digest(&open.path)?;
            Ok(true)
        }
        _ => Err(Error::InvalidParams("not a file or folder")),
    }
}
