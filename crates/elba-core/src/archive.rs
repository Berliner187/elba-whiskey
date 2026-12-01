//! Folders as single vault items: streamed tar in, hardened extraction out.
//!
//! Only regular files and directories are stored. Symlinks, devices and sockets are skipped
//! on import and rejected on extraction. Extraction never trusts archive paths.
use crate::error::{Error, Result};
use crate::progress::{CbReader, CbWriter};
use crate::{ItemId, ItemKind, ProgressFn, Vault};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use elba_platform::fs::{DirBuilderExt, OpenOptionsExt, NOFOLLOW};
use std::path::{Component, Path};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use zeroize::Zeroizing;

type Chunk = Zeroizing<Vec<u8>>;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct PackReport {
    pub files: u64,
    pub dirs: u64,
    /// Symlinks and special files that were not stored.
    pub skipped: u64,
}

struct ChanWriter {
    tx: SyncSender<io::Result<Chunk>>,
    buf: Chunk,
}

impl ChanWriter {
    fn new(tx: SyncSender<io::Result<Chunk>>) -> Self {
        ChanWriter { tx, buf: Zeroizing::new(Vec::with_capacity(CHUNK)) }
    }
    fn send_buf(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let v = std::mem::replace(&mut self.buf, Zeroizing::new(Vec::with_capacity(CHUNK)));
        self.tx
            .send(Ok(v))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "consumer stopped"))
    }
}

impl Write for ChanWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(b);
        if self.buf.len() >= CHUNK {
            self.send_buf()?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.send_buf()
    }
}

struct ChanReader {
    rx: Receiver<io::Result<Chunk>>,
    buf: Chunk,
    pos: usize,
}

impl Read for ChanReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.pos < self.buf.len() {
                let n = out.len().min(self.buf.len() - self.pos);
                out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(Ok(v)) => {
                    self.buf = v;
                    self.pos = 0;
                }
                Ok(Err(e)) => return Err(e),
                Err(_) => return Ok(0),
            }
        }
    }
}

fn channel() -> (SyncSender<io::Result<Chunk>>, ChanReader) {
    let (tx, rx) = sync_channel(4);
    (tx, ChanReader { rx, buf: Zeroizing::new(Vec::new()), pos: 0 })
}

fn io_clone(e: &io::Error) -> io::Error {
    io::Error::new(e.kind(), e.to_string())
}

// ------------------------------------------------------------------ import

fn walk(
    b: &mut tar::Builder<ChanWriter>,
    abs: &Path,
    rel: &Path,
    rep: &mut PackReport,
) -> io::Result<()> {
    let mut ents: Vec<_> = fs::read_dir(abs)?.collect::<io::Result<_>>()?;
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let ft = e.file_type()?; // does not follow symlinks
        let r = rel.join(e.file_name());
        if ft.is_dir() {
            b.append_dir(&r, e.path())?;
            rep.dirs += 1;
            walk(b, &e.path(), &r, rep)?;
        } else if ft.is_file() {
            // O_NOFOLLOW closes the check-then-open race with a swapped symlink.
            let mut f = OpenOptions::new()
                .read(true)
                .custom_flags(NOFOLLOW)
                .open(e.path())?;
            if !f.metadata()?.is_file() {
                rep.skipped += 1;
                continue;
            }
            b.append_file(&r, &mut f)?;
            rep.files += 1;
        } else {
            rep.skipped += 1;
        }
    }
    Ok(())
}

fn pack(dir: &Path, w: ChanWriter) -> io::Result<PackReport> {
    let mut b = tar::Builder::new(w);
    b.mode(tar::HeaderMode::Deterministic); // no owner, no timestamps
    let mut rep = PackReport::default();
    walk(&mut b, dir, Path::new(""), &mut rep)?;
    let mut w = b.into_inner()?;
    w.flush()?;
    Ok(rep)
}

fn run_pack<T>(
    dir: &Path,
    consume: impl FnOnce(&mut ChanReader) -> Result<T>,
) -> Result<(T, PackReport)> {
    if !fs::symlink_metadata(dir)?.is_dir() {
        return Err(Error::InvalidParams("not a directory"));
    }
    std::thread::scope(|s| {
        let (tx, mut reader) = channel();
        let tx2 = tx.clone();
        let h = s.spawn(move || {
            let r = pack(dir, ChanWriter::new(tx));
            if let Err(e) = &r {
                let _ = tx2.send(Err(io_clone(e)));
            }
            r
        });
        let res = consume(&mut reader);
        drop(reader); // unblock the producer if the consumer stopped early
        let rep = h.join().map_err(|_| Error::Corrupt("pack thread panicked"))?;
        let v = res?;
        Ok((v, rep?))
    })
}

/// Pack a directory into the vault as a `Folder` item (streaming, no temp files).
pub fn import_dir(vault: &mut Vault, dir: &Path, name: &str) -> Result<(ItemId, PackReport)> {
    import_dir_with(vault, dir, name, &|_| true)
}

/// Like [`import_dir`], reporting progress and allowing cancellation.
pub fn import_dir_with(
    vault: &mut Vault,
    dir: &Path,
    name: &str,
    cb: ProgressFn<'_>,
) -> Result<(ItemId, PackReport)> {
    run_pack(dir, |r| {
        let mut cr = CbReader { inner: r, cb, n: 0 };
        vault.put_blob(ItemKind::Folder, name, &mut cr)
    })
}

/// Replace the content of an existing `Folder` item with the current state of `dir`.
pub fn replace_dir(vault: &mut Vault, id: ItemId, dir: &Path) -> Result<PackReport> {
    replace_dir_with(vault, id, dir, &|_| true)
}

pub fn replace_dir_with(
    vault: &mut Vault,
    id: ItemId,
    dir: &Path,
    cb: ProgressFn<'_>,
) -> Result<PackReport> {
    if vault.info(id)?.kind != ItemKind::Folder {
        return Err(Error::InvalidParams("item is not a folder"));
    }
    run_pack(dir, |r| {
        let mut cr = CbReader { inner: r, cb, n: 0 };
        vault.replace_file(id, &mut cr)
    })
    .map(|(_, rep)| rep)
}

// ------------------------------------------------------------------ export

fn safe_rel(p: &Path) -> Result<&Path> {
    let mut any = false;
    for c in p.components() {
        match c {
            Component::Normal(_) => any = true,
            _ => return Err(Error::Corrupt("unsafe path in archive")),
        }
    }
    if any {
        Ok(p)
    } else {
        Err(Error::Corrupt("empty path in archive"))
    }
}

fn unpack<R: Read>(r: R, dest: &Path) -> Result<R> {
    let mut ar = tar::Archive::new(r);
    {
        let entries = ar.entries().map_err(|_| Error::Corrupt("tar"))?;
        for entry in entries {
            let mut e = entry.map_err(|_| Error::Corrupt("tar entry"))?;
            let path = e.path().map_err(|_| Error::Corrupt("tar path"))?.into_owned();
            let rel = safe_rel(&path)?;
            let target = dest.join(rel);
            let ty = e.header().entry_type();
            if ty.is_dir() {
                fs::DirBuilder::new().recursive(true).mode(0o700).create(&target)?;
            } else if ty.is_file() {
                if let Some(parent) = target.parent() {
                    fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
                }
                let exec = e.header().mode().map(|m| m & 0o100 != 0).unwrap_or(false);
                let mut f = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(if exec { 0o700 } else { 0o600 })
                    .open(&target)?;
                io::copy(&mut e, &mut f).map_err(|_| Error::Corrupt("tar data"))?;
            } else {
                return Err(Error::Corrupt("unsupported entry type in archive"));
            }
        }
    }
    let mut r = ar.into_inner();
    io::copy(&mut r, &mut io::sink())?; // drain: forces every remaining block to authenticate
    Ok(r)
}

/// Extract a `Folder` item into `dest`, which must not exist. On any error the partially
/// extracted tree is removed.
pub fn export_dir(vault: &Vault, id: ItemId, dest: &Path) -> Result<()> {
    export_dir_with(vault, id, dest, &|_| true)
}

pub fn export_dir_with(vault: &Vault, id: ItemId, dest: &Path, cb: ProgressFn<'_>) -> Result<()> {
    if vault.info(id)?.kind != ItemKind::Folder {
        return Err(Error::InvalidParams("item is not a folder"));
    }
    fs::DirBuilder::new().mode(0o700).create(dest).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            Error::AlreadyExists
        } else {
            e.into()
        }
    })?;
    let result: Result<()> = std::thread::scope(|s| {
        let (tx, reader) = channel();
        let tx2 = tx.clone();
        let h = s.spawn(move || {
            let mut w = CbWriter { inner: ChanWriter::new(tx), cb, n: 0 };
            let r = vault.read_file(id, &mut w).and_then(|_| w.flush().map_err(Error::from));
            if let Err(e) = &r {
                let _ = tx2.send(Err(io::Error::new(io::ErrorKind::Other, e.to_string())));
            }
            r
        });
        let un = unpack(reader, dest);
        let producer = h.join().map_err(|_| Error::Corrupt("read thread panicked"))?;
        producer?; // authoritative error (e.g. Tampered) wins
        un.map(|_| ())
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(dest);
    }
    result
}

