#![allow(dead_code)]
use elba_core::{CreateOptions, KdfParams, Vault};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn opts() -> CreateOptions {
    CreateOptions { kdf: KdfParams::new(64, 1, 1), allow_weak_kdf: true }
}

pub fn new_vault() -> (tempfile::TempDir, PathBuf, Vault) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("v.elba");
    let v = Vault::create(&p, "pw", opts()).unwrap();
    (d, p, v)
}

pub fn data(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(12345);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

/// path -> None for directories, Some(bytes) for files
pub fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn go(base: &Path, dir: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let rel = e.path().strip_prefix(base).unwrap().to_string_lossy().into_owned();
            let ft = e.file_type().unwrap();
            if ft.is_dir() {
                out.insert(rel, None);
                go(base, &e.path(), out);
            } else if ft.is_file() {
                out.insert(rel, Some(std::fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut m = BTreeMap::new();
    go(root, root, &mut m);
    m
}

pub fn make_tree(root: &Path) {
    std::fs::create_dir_all(root.join("a/b/empty")).unwrap();
    std::fs::write(root.join("top.txt"), b"hello").unwrap();
    std::fs::write(root.join("sp ace.md"), b"# md").unwrap();
    std::fs::write(root.join("a/b/data.bin"), data(300_000, 1)).unwrap();
    std::fs::write(root.join("a/\u{438}\u{43c}\u{44f}.txt"), "unicode name").unwrap();
    std::fs::write(root.join("run.sh"), b"#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
