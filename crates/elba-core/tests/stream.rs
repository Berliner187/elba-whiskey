mod common;
use common::*;
use elba_core::Vault;
use std::io::{self, Read, Write};

struct Gen {
    left: u64,
    x: u64,
}
impl Read for Gen {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = (b.len() as u64).min(self.left) as usize;
        for c in b[..n].chunks_mut(8) {
            self.x ^= self.x << 13;
            self.x ^= self.x >> 7;
            self.x ^= self.x << 17;
            let v = self.x.to_le_bytes();
            c.copy_from_slice(&v[..c.len()]);
        }
        self.left -= n as u64;
        Ok(n)
    }
}

struct HashOut(blake3::Hasher, u64);
impl Write for HashOut {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.update(b);
        self.1 += b.len() as u64;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn peak_rss_mib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
}

struct FailAfter {
    inner: Gen,
    ok: u64,
}
impl Read for FailAfter {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.ok == 0 {
            return Err(io::Error::new(io::ErrorKind::Other, "disk unplugged"));
        }
        let n = b.len().min(self.ok as usize);
        let r = self.inner.read(&mut b[..n])?;
        self.ok -= r as u64;
        Ok(r)
    }
}

#[test]
fn reader_failure_mid_stream_leaves_vault_intact_and_reuses_space() {
    let (_d, p, mut v) = new_vault();
    v.put_inline(elba_core::ItemKind::Note, "keep", &[], b"k").unwrap();
    let size = std::fs::metadata(&p).unwrap().len();
    let gen = v.generation();
    let r = v.put_file("bad", &mut FailAfter { inner: Gen { left: 1 << 30, x: 1 }, ok: 5_000_000 });
    assert!(matches!(r, Err(elba_core::Error::Io(_))));
    assert_eq!(v.generation(), gen);
    assert_eq!(v.list().len(), 1);
    let id = v.put_file("good", &mut Gen { left: 5_000_000, x: 2 }).unwrap();
    assert_eq!(std::fs::metadata(&p).unwrap().len(), size, "blocks from the failed write were reused");
    let mut out = HashOut(blake3::Hasher::new(), 0);
    v.read_file(id, &mut out).unwrap();
    assert_eq!(out.1, 5_000_000);
    v.close().unwrap();
}

/// Run explicitly: cargo test --release --test stream -- --ignored --nocapture
#[test]
#[ignore]
fn stream_1_5_gib_with_bounded_memory() {
    let (_d, p, mut v) = new_vault();
    let total: u64 = 1536 * 1024 * 1024;
    let mut h = blake3::Hasher::new();
    {
        let mut g = Gen { left: total, x: 99 };
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = g.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
    }
    let expect = h.finalize();
    let id = v.put_file("huge", &mut Gen { left: total, x: 99 }).unwrap();
    v.close().unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    let mut out = HashOut(blake3::Hasher::new(), 0);
    v.read_file(id, &mut out).unwrap();
    assert_eq!(out.1, total);
    assert_eq!(out.0.finalize(), expect);
    let rss = peak_rss_mib();
    println!("peak RSS: {rss} MiB for {} MiB file", total / 1048576);
    assert!(rss < 150, "memory must not scale with file size (got {rss} MiB)");
}
