//! Unix-only for now: relies on symlinks and mode bits. Windows coverage comes with a real
//! Windows run (see SPEC.md, stage 1 notes).
#![cfg(unix)]
mod common;
use common::*;
use elba_core::{archive, Error, ItemKind, Vault, BLOCK_SIZE};
use std::os::unix::fs::PermissionsExt;

const HDR: usize = 8192;

#[test]
fn folder_roundtrip_skips_symlinks_and_normalises_modes() {
    let (d, _p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    std::os::unix::fs::symlink("/etc/passwd", src.join("link")).unwrap();
    let (id, rep) = archive::import_dir(&mut v, &src, "src").unwrap();
    assert_eq!((rep.files, rep.dirs, rep.skipped), (5, 3, 1));
    assert_eq!(v.info(id).unwrap().kind, ItemKind::Folder);

    let dest = d.path().join("out");
    archive::export_dir(&v, id, &dest).unwrap();
    let mut expect = tree(&src);
    expect.retain(|k, _| k != "link");
    assert_eq!(tree(&dest), expect);
    let m = |p: &str| std::fs::metadata(dest.join(p)).unwrap().permissions().mode() & 0o777;
    assert_eq!(m("run.sh"), 0o700);
    assert_eq!(m("top.txt"), 0o600);
    assert_eq!(m("a"), 0o700);
    assert!(!dest.join("link").exists());
}

#[test]
fn export_refuses_existing_destination() {
    let (d, _p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    let (id, _) = archive::import_dir(&mut v, &src, "src").unwrap();
    let dest = d.path().join("exists");
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(dest.join("keep"), b"x").unwrap();
    assert!(matches!(archive::export_dir(&v, id, &dest), Err(Error::AlreadyExists)));
    assert_eq!(std::fs::read(dest.join("keep")).unwrap(), b"x");
}

fn raw_tar(name: &str, ty: tar::EntryType, link: Option<&str>, body: &[u8]) -> Vec<u8> {
    let mut h = tar::Header::new_gnu();
    {
        let old = h.as_old_mut();
        old.name[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(l) = link {
            old.linkname[..l.len()].copy_from_slice(l.as_bytes());
        }
    }
    h.set_entry_type(ty);
    h.set_size(body.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    let mut out = h.as_bytes().to_vec();
    out.extend_from_slice(body);
    out.resize(out.len().div_ceil(512) * 512, 0);
    out.extend(vec![0u8; 1024]);
    out
}

#[test]
fn hostile_archives_are_rejected_and_write_nothing_outside() {
    let (d, _p, mut v) = new_vault();
    let abs = d.path().join("abs-evil.txt");
    let abs_s = abs.to_string_lossy().into_owned();
    let cases: Vec<Vec<u8>> = vec![
        raw_tar("../evil.txt", tar::EntryType::Regular, None, b"pwn"),
        raw_tar("a/../../evil.txt", tar::EntryType::Regular, None, b"pwn"),
        raw_tar(&abs_s, tar::EntryType::Regular, None, b"pwn"),
        raw_tar("link", tar::EntryType::Symlink, Some("/etc"), b""),
        raw_tar("hl", tar::EntryType::Link, Some("/etc/passwd"), b""),
        raw_tar("dev", tar::EntryType::Char, None, b""),
    ];
    for (i, bytes) in cases.iter().enumerate() {
        let id = v.put_blob(ItemKind::Folder, "evil", &mut &bytes[..]).unwrap();
        let dest = d.path().join(format!("sub{i}")).join("out");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let r = archive::export_dir(&v, id, &dest);
        assert!(matches!(r, Err(Error::Corrupt(_))), "case {i}: {r:?}");
        assert!(!dest.exists(), "case {i}: partial output left behind");
        assert!(!d.path().join("evil.txt").exists());
        assert!(!dest.parent().unwrap().join("evil.txt").exists());
        assert!(!abs.exists());
    }
}

#[test]
fn folder_tampering_never_yields_wrong_tree() {
    let (d, p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    let (id, _) = archive::import_dir(&mut v, &src, "src").unwrap();
    v.close().unwrap();
    let clean = std::fs::read(&p).unwrap();
    let expect = tree(&src);
    let mut saw_tampered = false;
    for b in 0..8usize {
        for off in [0usize, 100, BLOCK_SIZE / 2, BLOCK_SIZE - 1] {
            let mut bad = clean.clone();
            bad[HDR + b * BLOCK_SIZE + off] ^= 1;
            std::fs::write(&p, &bad).unwrap();
            let Ok(v) = Vault::open(&p, "pw") else { continue };
            let dest = d.path().join(format!("o{b}_{off}"));
            match archive::export_dir(&v, id, &dest) {
                Ok(()) => assert_eq!(tree(&dest), expect),
                Err(Error::Tampered) => {
                    saw_tampered = true;
                    assert!(!dest.exists(), "partial plaintext left after failure");
                }
                Err(e) => panic!("unexpected: {e}"),
            }
        }
    }
    assert!(saw_tampered);
}

#[test]
fn import_failure_leaves_vault_unchanged() {
    let (d, p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    std::fs::write(src.join("a/unreadable"), b"x").unwrap();
    std::fs::set_permissions(src.join("a/unreadable"), std::fs::Permissions::from_mode(0o000)).unwrap();
    let before = v.list().len();
    let r = archive::import_dir(&mut v, &src, "src");
    if unsafe_is_root() {
        return; // root can read mode-000 files; nothing to test
    }
    assert!(r.is_err());
    assert_eq!(v.list().len(), before);
    v.close().unwrap();
    assert_eq!(Vault::open(&p, "pw").unwrap().list().len(), before);
}

fn unsafe_is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .map(|s| s.lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some("0")))
        .unwrap_or(false)
}
