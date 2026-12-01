#![cfg(target_os = "linux")]
mod common;
use common::*;
use elba_core::session::{open_item, sync_back, SecureDir};
use elba_core::{archive, ItemKind};
use std::os::unix::fs::PermissionsExt;

fn read(v: &elba_core::Vault, id: u128) -> Vec<u8> {
    let mut o = Vec::new();
    v.read_file(id, &mut o).unwrap();
    o
}

#[test]
fn session_dir_is_private_ram_backed_and_removed() {
    let dir = SecureDir::create().unwrap();
    let path = dir.path().to_path_buf();
    assert!(path.starts_with("/dev/shm") || path.starts_with("/run"));
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
    std::fs::write(path.join("x"), b"secret").unwrap();
    dir.destroy().unwrap();
    assert!(!path.exists());
}

#[test]
fn drop_cleans_up() {
    let path;
    {
        let dir = SecureDir::create().unwrap();
        path = dir.path().to_path_buf();
        std::fs::write(path.join("x"), b"secret").unwrap();
    }
    assert!(!path.exists());
}

#[test]
fn file_edit_roundtrip() {
    let (_d, _p, mut v) = new_vault();
    let orig = data(200_000, 2);
    let id = v.put_file("report.pdf", &mut &orig[..]).unwrap();
    let dir = SecureDir::create().unwrap();
    let mut open = open_item(&dir, &v, id).unwrap();
    assert!(open.path.starts_with(dir.path()));
    assert_eq!(std::fs::read(&open.path).unwrap(), orig);
    assert_eq!(std::fs::metadata(&open.path).unwrap().permissions().mode() & 0o777, 0o600);

    assert!(!sync_back(&mut v, &mut open).unwrap(), "unchanged must not rewrite");
    let gen = v.generation();
    assert_eq!(gen, v.generation());

    let edited = data(250_000, 3);
    std::fs::write(&open.path, &edited).unwrap();
    assert!(sync_back(&mut v, &mut open).unwrap());
    assert_eq!(read(&v, id), edited);
    assert!(!sync_back(&mut v, &mut open).unwrap());
    dir.destroy().unwrap();
}

#[test]
fn hostile_item_name_stays_inside_session() {
    let (_d, _p, mut v) = new_vault();
    let id = v.put_file("../../../etc/cron.d/evil", &mut &b"x"[..]).unwrap();
    let dir = SecureDir::create().unwrap();
    let open = open_item(&dir, &v, id).unwrap();
    assert!(open.path.starts_with(dir.path()));
    assert_eq!(open.path.file_name().unwrap(), "evil");
}

#[test]
fn folder_edit_roundtrip() {
    let (d, _p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    let (id, _) = archive::import_dir(&mut v, &src, "project").unwrap();
    let dir = SecureDir::create().unwrap();
    let mut open = open_item(&dir, &v, id).unwrap();
    assert!(!sync_back(&mut v, &mut open).unwrap());
    std::fs::write(open.path.join("new.txt"), b"added in session").unwrap();
    std::fs::remove_file(open.path.join("top.txt")).unwrap();
    assert!(sync_back(&mut v, &mut open).unwrap());
    dir.destroy().unwrap();

    let out = d.path().join("final");
    archive::export_dir(&v, id, &out).unwrap();
    let t = tree(&out);
    assert!(t.contains_key("new.txt") && !t.contains_key("top.txt"));
    assert_eq!(v.info(id).unwrap().kind, ItemKind::Folder);
}

#[test]
fn notes_cannot_be_opened_in_a_session() {
    let (_d, _p, mut v) = new_vault();
    let id = v.put_inline(ItemKind::Note, "n", &[], b"text").unwrap();
    let dir = SecureDir::create().unwrap();
    assert!(open_item(&dir, &v, id).is_err());
}
