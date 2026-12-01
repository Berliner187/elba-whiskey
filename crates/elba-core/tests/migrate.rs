//! Upgrade of vaults written by Elba 2.0 (format v1). The fixture was produced by the
//! original 2.0 code, not by this crate.
use elba_core::items::Credential;
use elba_core::{Error, ItemKind, Vault};
use std::path::PathBuf;

mod common;

const FIXTURE: &[u8] = include_bytes!("fixtures/v1.elba");

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("old.elba");
    std::fs::write(&p, FIXTURE).unwrap();
    (d, p)
}

#[test]
fn v1_vault_is_recognised_only_after_the_password_checks_out() {
    let (_d, p) = fixture();
    assert!(matches!(Vault::open(&p, "pw"), Err(Error::NeedsMigration)));
    assert!(matches!(Vault::open(&p, "wrong"), Err(Error::WrongPasswordOrCorrupt)));
    assert!(matches!(Vault::migrate(&p, "wrong"), Err(Error::WrongPasswordOrCorrupt)));
    assert_eq!(std::fs::read(&p).unwrap(), FIXTURE, "failed attempts must not touch the file");
}

#[test]
fn migration_keeps_every_byte_of_content_and_leaves_a_backup() {
    let (d, p) = fixture();
    let r = Vault::migrate(&p, "pw").unwrap();
    assert_eq!((r.items, r.credentials), (3, 1));
    let backup = r.backup.unwrap();
    assert_eq!(backup.parent().unwrap(), d.path());
    assert_eq!(std::fs::read(&backup).unwrap(), FIXTURE, "backup is a byte-for-byte copy");

    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.format_version(), 2);
    let list = v.list();
    let by = |n: &str| list.iter().find(|i| i.name == n).unwrap().clone();

    let c = v.get_credential(by("Dprofile").id).unwrap();
    assert_eq!(c.login, "kozak_dev");
    assert_eq!(c.password, "hunter2-\u{442}\u{435}\u{441}\u{442}");
    assert_eq!(c.url, "https://dprofile.ru");
    assert!(c.totp.is_none() && c.fields.is_empty() && c.history.is_empty() && !c.favorite);
    // the stored bytes are now the current layout
    Credential::decode(&v.get_inline(by("Dprofile").id).unwrap()).unwrap();

    let note = by("todo");
    assert_eq!(note.tags, ["a"]);
    assert_eq!(&v.get_inline(note.id).unwrap()[..], b"# Title\n**bold**");

    let file = by("blob.bin");
    assert_eq!(file.kind, ItemKind::File);
    let mut out = Vec::new();
    v.read_file(file.id, &mut out).unwrap();
    assert_eq!(out, common::data(70_000, 7));
    v.close().unwrap();
}

#[test]
fn both_header_slots_are_rewritten_so_the_old_wrapper_is_gone_from_the_file() {
    let (_d, p) = fixture();
    Vault::migrate(&p, "pw").unwrap();
    let raw = std::fs::read(&p).unwrap();
    assert_eq!(raw[0], 2);
    assert_eq!(raw[4096], 2);
}

#[test]
fn migrated_vault_is_writable_and_migrating_twice_is_a_no_op() {
    let (_d, p) = fixture();
    Vault::migrate(&p, "pw").unwrap();
    let mut v = Vault::open(&p, "pw").unwrap();
    let mut c = Credential::new("New", "me", "pw1", "", "");
    c.fields.push(elba_core::items::CustomField { name: "pin".into(), value: "1234".into(), hidden: true });
    let id = v.put_inline(ItemKind::Credential, "New", &[], &c.encode().unwrap()).unwrap();
    v.close().unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.get_credential(id).unwrap().fields[0].value, "1234");
    v.close().unwrap();

    let again = Vault::migrate(&p, "pw").unwrap();
    assert!(again.backup.is_none());
    assert_eq!(again.items, 4);
}

#[test]
fn a_second_migration_never_overwrites_an_existing_backup() {
    let (d, p) = fixture();
    std::fs::write(d.path().join("old.elba.v1.bak"), b"precious").unwrap();
    let r = Vault::migrate(&p, "pw").unwrap();
    assert_eq!(std::fs::read(d.path().join("old.elba.v1.bak")).unwrap(), b"precious");
    assert!(r.backup.unwrap().to_string_lossy().ends_with(".v1.bak2"));
}

#[test]
fn password_change_works_after_migration_and_old_password_dies() {
    let (_d, p) = fixture();
    Vault::migrate(&p, "pw").unwrap();
    let mut v = Vault::open(&p, "pw").unwrap();
    v.change_password("pw", "new", common::opts().kdf, true).unwrap();
    v.close().unwrap();
    assert!(matches!(Vault::open(&p, "pw"), Err(Error::WrongPasswordOrCorrupt)));
    Vault::open(&p, "new").unwrap().close().unwrap();
}
