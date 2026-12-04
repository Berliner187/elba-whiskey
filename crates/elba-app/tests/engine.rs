use elba_app::{Command, Engine, EngineOptions, Event, Reply};
use elba_core::items::Credential;
use elba_core::{Error, KdfParams, Vault};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const V1_VAULT: &[u8] = include_bytes!("../../elba-core/tests/fixtures/v1.elba");

fn pw(s: &str) -> Zeroizing<String> {
    Zeroizing::new(s.to_string())
}

fn weak() -> Option<KdfParams> {
    Some(KdfParams::new(64, 1, 1))
}

fn engine(autolock_secs: u32) -> Engine {
    Engine::spawn(EngineOptions { autolock_secs, test_kdf: weak() })
}

fn reply(e: &Engine, id: u64) -> Reply {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        match e.recv_timeout(Duration::from_millis(100)) {
            Some(Event::Reply { id: got, reply }) if got == id => return reply,
            _ => {}
        }
    }
    panic!("no reply for request {id}");
}

fn call(e: &Engine, cmd: Command) -> Reply {
    let id = e.send(cmd);
    reply(e, id)
}

fn vault_path() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("sub").join("vault.elba");
    (d, p)
}

fn created(e: &Engine, p: &PathBuf) {
    match call(e, Command::Create { path: p.clone(), password: pw("pw"), kdf_ms: 500 }) {
        Reply::Unlocked(i) => assert!(i.items.is_empty() && i.format == 2),
        _ => panic!("create failed"),
    }
}

#[test]
fn create_save_list_read_lock_unlock() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p); // also creates the missing parent directory

    let c = Credential::new("GitHub", "me", "hunter2", "https://github.com", "");
    let Reply::Saved(id) = call(&e, Command::SaveCredential { id: None, cred: c }) else { panic!() };
    let Reply::Saved(nid) = call(&e, Command::SaveNote { id: None, title: "todo".into(), text: pw("# hi") }) else {
        panic!()
    };

    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert_eq!(items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["GitHub", "todo"]);
    let Reply::Credential(got) = call(&e, Command::GetCredential(id)) else { panic!() };
    assert_eq!(got.password, "hunter2");
    let Reply::Note(t) = call(&e, Command::GetNote(nid)) else { panic!() };
    assert_eq!(&*t, "# hi");

    assert!(matches!(call(&e, Command::Lock), Reply::Ok));
    assert!(matches!(call(&e, Command::List), Reply::NotUnlocked));
    assert!(matches!(call(&e, Command::GetCredential(id)), Reply::NotUnlocked));

    assert!(matches!(call(&e, Command::Unlock { path: p.clone(), password: pw("nope") }), Reply::Err(Error::WrongPasswordOrCorrupt)));
    let Reply::Unlocked(info) = call(&e, Command::Unlock { path: p, password: pw("pw") }) else { panic!() };
    assert_eq!(info.items.len(), 2);
}

#[test]
fn sending_a_slow_unlock_does_not_block_the_caller() {
    let (_d, p) = vault_path();
    let e = Engine::spawn(EngineOptions { autolock_secs: 0, test_kdf: Some(KdfParams::new(256 * 1024, 3, 2)) });
    created(&e, &p);
    call(&e, Command::Lock);

    let t = Instant::now();
    let id = e.send(Command::Unlock { path: p, password: pw("pw") });
    let sent_in = t.elapsed();
    assert!(e.try_recv().is_none(), "the answer cannot be ready this fast");
    let Reply::Unlocked(_) = reply(&e, id) else { panic!() };
    let total = t.elapsed();
    assert!(sent_in < Duration::from_millis(20), "send blocked for {sent_in:?}");
    assert!(total > sent_in * 5, "unlock should take real time ({total:?}) to make this test meaningful");
}

#[test]
fn replacing_a_password_keeps_history_and_unknown_fields() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    let mut c = Credential::new("Bank", "me", "one", "", "");
    c.favorite = true;
    c.fields.push(elba_core::items::CustomField { name: "pin".into(), value: "1234".into(), hidden: true });
    let Reply::Saved(id) = call(&e, Command::SaveCredential { id: None, cred: c }) else { panic!() };

    for next in ["two", "three"] {
        let Reply::Credential(mut c) = call(&e, Command::GetCredential(id)) else { panic!() };
        c.password = next.into();
        c.service = "Bank (renamed)".into();
        assert!(matches!(call(&e, Command::SaveCredential { id: Some(id), cred: c }), Reply::Saved(_)));
    }
    let Reply::Credential(c) = call(&e, Command::GetCredential(id)) else { panic!() };
    assert_eq!(c.password, "three");
    assert_eq!(c.history.iter().map(|h| h.password.as_str()).collect::<Vec<_>>(), ["two", "one"]);
    assert!(c.favorite && c.fields[0].value == "1234");
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert_eq!(items[0].name, "Bank (renamed)");
}

#[test]
fn history_keeps_the_last_five_each_with_a_date() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    assert_eq!(elba_core::items::HISTORY_MAX, 5);
    let Reply::Saved(id) = call(&e, Command::SaveCredential { id: None, cred: Credential::new("S", "l", "p0", "", "") }) else {
        panic!()
    };
    for i in 1..=8 {
        let Reply::Credential(mut c) = call(&e, Command::GetCredential(id)) else { panic!() };
        c.password = format!("p{i}");
        call(&e, Command::SaveCredential { id: Some(id), cred: c });
    }
    let Reply::Credential(c) = call(&e, Command::GetCredential(id)) else { panic!() };
    let old: Vec<&str> = c.history.iter().map(|h| h.password.as_str()).collect();
    assert_eq!(old, ["p7", "p6", "p5", "p4", "p3"]);
    assert!(c.history.iter().all(|h| h.replaced > 1_700_000_000), "dates are real Unix times");
    assert!(c.history.windows(2).all(|w| w[0].replaced >= w[1].replaced), "newest first");
}

#[test]
fn tags_are_set_through_the_engine_and_survive_a_relock() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    let Reply::Saved(id) = call(&e, Command::SaveCredential { id: None, cred: Credential::new("Mail", "l", "p", "", "") }) else {
        panic!()
    };
    assert!(matches!(call(&e, Command::SetTags(id, vec!["work".into(), "\u{2605}".into()])), Reply::Ok));
    call(&e, Command::Lock);
    let Reply::Unlocked(info) = call(&e, Command::Unlock { path: p.clone(), password: pw("pw") }) else { panic!() };
    assert_eq!(info.items[0].tags, ["work", "\u{2605}"]);
}

#[test]
fn history_is_capped() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    let Reply::Saved(id) = call(&e, Command::SaveCredential { id: None, cred: Credential::new("S", "l", "p0", "", "") }) else {
        panic!()
    };
    for i in 1..=15 {
        let Reply::Credential(mut c) = call(&e, Command::GetCredential(id)) else { panic!() };
        c.password = format!("p{i}");
        call(&e, Command::SaveCredential { id: Some(id), cred: c });
    }
    let Reply::Credential(c) = call(&e, Command::GetCredential(id)) else { panic!() };
    assert_eq!(c.history.len(), elba_core::items::HISTORY_MAX);
    assert_eq!(c.history[0].password, "p14");
}

#[test]
fn empty_names_are_refused() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    assert!(matches!(call(&e, Command::SaveCredential { id: None, cred: Credential::new("  ", "", "", "", "") }), Reply::Err(_)));
    assert!(matches!(call(&e, Command::SaveNote { id: None, title: " ".into(), text: pw("x") }), Reply::Err(_)));
}

#[test]
fn locks_itself_after_inactivity_and_wipes_nothing_it_should_keep() {
    let (_d, p) = vault_path();
    let e = engine(1);
    created(&e, &p);
    let Reply::Saved(_) = call(&e, Command::SaveNote { id: None, title: "n".into(), text: pw("keep") }) else { panic!() };

    let t = Instant::now();
    let mut locked = false;
    while t.elapsed() < Duration::from_secs(5) {
        if let Some(Event::AutoLocked { error }) = e.recv_timeout(Duration::from_millis(100)) {
            assert!(error.is_none());
            locked = true;
            break;
        }
    }
    assert!(locked, "no auto-lock within 5 s");
    assert!(t.elapsed() >= Duration::from_millis(900), "locked too early: {:?}", t.elapsed());
    assert!(matches!(call(&e, Command::List), Reply::NotUnlocked));
    // data survived and the file lock is released
    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.list().len(), 1);
}

#[test]
fn touch_postpones_the_lock() {
    let (_d, p) = vault_path();
    let e = engine(2);
    created(&e, &p);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(3500) {
        e.send(Command::Touch);
        if let Some(Event::AutoLocked { .. }) = e.recv_timeout(Duration::from_millis(400)) {
            panic!("locked while the user was active");
        }
    }
    assert!(matches!(call(&e, Command::List), Reply::Items(_)));
}

#[test]
fn old_vault_asks_first_then_migrates_and_opens() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("old.elba");
    std::fs::write(&p, V1_VAULT).unwrap();
    let e = engine(0);

    assert!(matches!(call(&e, Command::Unlock { path: p.clone(), password: pw("pw") }), Reply::NeedsMigration));
    assert_eq!(std::fs::read(&p).unwrap(), V1_VAULT, "nothing may change before consent");
    assert!(matches!(call(&e, Command::List), Reply::NotUnlocked));

    let Reply::Migrated { report, info } = call(&e, Command::Migrate { path: p.clone(), password: pw("pw") }) else {
        panic!()
    };
    assert_eq!(info.items.len(), 3);
    assert_eq!(info.format, 2);
    assert_eq!(std::fs::read(report.backup.unwrap()).unwrap(), V1_VAULT);
    let id = info.items.iter().find(|i| i.name == "Dprofile").unwrap().id;
    let Reply::Credential(c) = call(&e, Command::GetCredential(id)) else { panic!() };
    assert_eq!(c.login, "kozak_dev");
}

#[test]
fn password_change_and_verification() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    assert!(matches!(call(&e, Command::VerifyPassword(pw("pw"))), Reply::Ok));
    assert!(matches!(call(&e, Command::VerifyPassword(pw("bad"))), Reply::Err(Error::WrongPasswordOrCorrupt)));
    assert!(matches!(call(&e, Command::ChangePassword { old: pw("bad"), new: pw("x"), kdf_ms: 500 }), Reply::Err(_)));
    assert!(matches!(call(&e, Command::ChangePassword { old: pw("pw"), new: pw("new"), kdf_ms: 500 }), Reply::Ok));
    call(&e, Command::Lock);
    assert!(matches!(call(&e, Command::Unlock { path: p.clone(), password: pw("pw") }), Reply::Err(_)));
    assert!(matches!(call(&e, Command::Unlock { path: p, password: pw("new") }), Reply::Unlocked(_)));
}

#[test]
fn dropping_the_engine_closes_the_vault_and_releases_the_file() {
    let (_d, p) = vault_path();
    {
        let e = engine(0);
        created(&e, &p);
        assert!(matches!(call(&e, Command::Unlock { path: p.clone(), password: pw("pw") }), Reply::Err(_)), "already open");
    }
    Vault::open(&p, "pw").unwrap().close().unwrap();
}

#[test]
fn a_second_engine_cannot_open_a_vault_that_is_in_use() {
    let (_d, p) = vault_path();
    let a = engine(0);
    created(&a, &p);
    let b = engine(0);
    assert!(matches!(call(&b, Command::Unlock { path: p, password: pw("pw") }), Reply::Err(Error::Locked)));
}

// ---- files ----

fn open_vault(e: &Engine, p: &PathBuf) {
    created(e, p);
}

#[test]
fn import_export_roundtrip_file_and_folder() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);

    let src = d.path().join("src");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(src.join("a.bin"), &data).unwrap();
    std::fs::write(src.join("sub").join("b.txt"), b"hello").unwrap();

    let Reply::Imported { id: fid, removed } =
        call(&e, Command::ImportPath { path: src.join("a.bin"), remove_original: false })
    else {
        panic!("import file")
    };
    assert!(removed.is_ok() && src.join("a.bin").exists());
    let Reply::Imported { id: did, .. } = call(&e, Command::ImportPath { path: src.clone(), remove_original: false })
    else {
        panic!("import dir")
    };

    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let Reply::Exported(fp) = call(&e, Command::ExportItem { id: fid, dest_dir: out.clone() }) else { panic!() };
    assert_eq!(std::fs::read(&fp).unwrap(), data);
    // a second export never overwrites
    let Reply::Exported(fp2) = call(&e, Command::ExportItem { id: fid, dest_dir: out.clone() }) else { panic!() };
    assert_ne!(fp, fp2);
    let Reply::Exported(dp) = call(&e, Command::ExportItem { id: did, dest_dir: out.clone() }) else { panic!() };
    assert_eq!(std::fs::read(dp.join("sub").join("b.txt")).unwrap(), b"hello");
}

#[test]
fn read_file_in_memory_and_size_limit() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let f = d.path().join("pic.txt");
    std::fs::write(&f, b"0123456789").unwrap();
    let Reply::Imported { id, .. } = call(&e, Command::ImportPath { path: f, remove_original: false }) else { panic!() };

    let Reply::Bytes(b) = call(&e, Command::ReadFile { id, max: 100 }) else { panic!() };
    assert_eq!(&b[..], b"0123456789");
    assert!(matches!(call(&e, Command::ReadFile { id, max: 5 }), Reply::Err(_)));
}

#[test]
fn remove_original_deletes_source() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let f = d.path().join("secret.txt");
    std::fs::write(&f, b"data").unwrap();
    let Reply::Imported { removed, .. } = call(&e, Command::ImportPath { path: f.clone(), remove_original: true })
    else {
        panic!()
    };
    assert!(removed.is_ok());
    assert!(!f.exists());
}

#[cfg(unix)]
#[test]
fn symlink_is_refused() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let target = d.path().join("t.txt");
    std::fs::write(&target, b"x").unwrap();
    let link = d.path().join("l.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(matches!(call(&e, Command::ImportPath { path: link, remove_original: false }), Reply::Err(_)));
}

#[test]
fn session_open_sync_close_and_lock_wipes() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let f = d.path().join("doc.txt");
    std::fs::write(&f, b"v1").unwrap();
    let Reply::Imported { id, .. } = call(&e, Command::ImportPath { path: f, remove_original: false }) else { panic!() };

    let Reply::SessionOpened { path, .. } = call(&e, Command::OpenSession(id)) else { panic!("open") };
    assert_eq!(std::fs::read(&path).unwrap(), b"v1");
    std::fs::write(&path, b"v2 changed").unwrap();
    let Reply::SessionSynced { changed, closed } = call(&e, Command::SyncSession { close: true }) else { panic!() };
    assert!(changed && closed);
    assert!(!path.exists());
    let Reply::Bytes(b) = call(&e, Command::ReadFile { id, max: 100 }) else { panic!() };
    assert_eq!(&b[..], b"v2 changed");

    // lock with an open RAM copy: the copy is wiped
    let Reply::SessionOpened { path, .. } = call(&e, Command::OpenSession(id)) else { panic!() };
    let _ = call(&e, Command::Lock);
    assert!(!path.exists());
}

#[test]
fn a_cancelled_import_leaves_nothing_in_the_vault() {
    let (d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let big = d.path().join("big.bin");
    {
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(300 * 1024 * 1024).unwrap();
    }
    let id = e.send(Command::ImportPath { path: big, remove_original: false });
    let end = Instant::now() + Duration::from_secs(60);
    while e.progress().done() == 0 {
        assert!(Instant::now() < end, "import never started");
        std::thread::sleep(Duration::from_millis(1));
    }
    e.progress().cancel();
    assert!(matches!(reply(&e, id), Reply::Err(Error::Cancelled)));
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert!(items.is_empty(), "no half-written item");
}

#[test]
fn many_entries_go_in_with_one_commit_and_logins_and_audit_work() {
    use elba_core::{CreateOptions, ItemKind};
    // The commit count, straight on the vault.
    let d = tempfile::tempdir().unwrap();
    let mut v = Vault::create(&d.path().join("v.elba"), "pw", CreateOptions { kdf: KdfParams::new(64, 1, 1), allow_weak_kdf: true }).unwrap();
    let g = v.generation();
    let items: Vec<_> = (0..50)
        .map(|i| (format!("S{i}"), vec!["imported".to_string()], Credential::new(&format!("S{i}"), "u", "pw", "", "").encode().unwrap()))
        .collect();
    let ids = v.put_inline_many(ItemKind::Credential, &items).unwrap();
    assert_eq!((ids.len(), v.generation()), (50, g + 1), "one commit for all");
    v.close().unwrap();

    // Through the engine.
    let (_d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let creds = vec![
        Credential::new("Mail", "me", "123456", "", ""),
        Credential::new("Bank", "me", "k9#Vz!q2Lm8@Xr4T", "", ""),
        Credential::new("Shop", "me", "k9#Vz!q2Lm8@Xr4T", "", ""),
    ];
    let Reply::ImportedMany(n) = call(&e, Command::ImportRecords { creds, tags: vec!["bitwarden".into()] }) else { panic!() };
    assert_eq!(n, 3);
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert!(items.iter().all(|i| i.tags == ["bitwarden"]) && items.len() == 3);
    let Reply::Logins(l) = call(&e, Command::Logins) else { panic!() };
    assert!(l.contains(&("Mail".to_string(), "me".to_string())));
    let Reply::Audit(r) = call(&e, Command::Audit { old_days: 365 }) else { panic!() };
    assert_eq!((r.checked, r.weak.len(), r.repeated.len()), (3, 1, 1));
    // An entry without a name stops the whole import: nothing is added.
    let bad = vec![Credential::new("Ok", "", "x", "", ""), Credential::new("  ", "", "x", "", "")];
    assert!(matches!(call(&e, Command::ImportRecords { creds: bad, tags: vec![] }), Reply::Err(_)));
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert_eq!(items.len(), 3);
}

#[test]
fn imported_entries_keep_their_own_dates_and_folder_tags_and_nonsense_dates_are_ignored() {
    use elba_app::engine::ImportItem;
    let (_d, p) = vault_path();
    let e = engine(0);
    open_vault(&e, &p);
    let item = |name: &str, tags: &[&str], times| ImportItem { cred: Credential::new(name, "u", "k9#Vz!q2Lm8@Xr4T", "", ""), tags: tags.iter().map(|t| t.to_string()).collect(), times };
    let items = vec![
        item("Old", &["Work"], Some((1_679_221_426, 1_696_105_635))),
        item("Swapped", &[], Some((1_696_105_635, 1_679_221_426))),
        item("Future", &[], Some((1_679_221_426, 4_000_000_000))),
        item("Plain", &[], None),
    ];
    let Reply::ImportedMany(n) = call(&e, Command::ImportItems { items, tags: vec!["bitwarden".into()] }) else { panic!() };
    assert_eq!(n, 4);
    let Reply::Items(list) = call(&e, Command::List) else { panic!() };
    let by = |n: &str| list.iter().find(|i| i.name == n).unwrap().clone();
    let old = by("Old");
    assert_eq!((old.created, old.modified), (1_679_221_426, 1_696_105_635));
    assert_eq!(old.tags, ["bitwarden", "Work"]);
    for n in ["Swapped", "Future", "Plain"] {
        let i = by(n);
        assert!(i.created > 1_700_000_000_i64 && i.created == i.modified, "{n}: {} {}", i.created, i.modified);
    }
}

#[test]
fn merging_one_account_keeps_everything_and_refuses_strangers() {
    let (_d, p) = vault_path();
    let e = engine(0);
    created(&e, &p);
    let mut a = Credential::new("Google", "me@gmail.com", "pw-1", "https://google.com", "");
    a.history.push(elba_core::items::HistoryEntry { password: "old-a".into(), replaced: 100 });
    let mut b = Credential::new("Google login", "ME@gmail.com", "pw-1", "https://www.google.com/login", "recovery: 42");
    b.favorite = true;
    b.history.push(elba_core::items::HistoryEntry { password: "old-b".into(), replaced: 200 });
    b.fields.push(elba_core::items::CustomField { name: "pin".into(), value: "1234".into(), hidden: true });
    let other = Credential::new("Google work", "me@corp.io", "pw-2", "https://google.com/a", "");
    let Reply::Saved(ia) = call(&e, Command::SaveCredential { id: None, cred: a }) else { panic!() };
    let Reply::Saved(ib) = call(&e, Command::SaveCredential { id: None, cred: b }) else { panic!() };
    let Reply::Saved(io) = call(&e, Command::SaveCredential { id: None, cred: other }) else { panic!() };
    assert!(matches!(call(&e, Command::SetTags(ib, vec!["mail".into()])), Reply::Ok));

    // Another login is not the same account.
    assert!(matches!(call(&e, Command::Merge { keep: ia, remove: vec![io] }), Reply::Err(_)));
    assert!(matches!(call(&e, Command::Merge { keep: ia, remove: vec![ia] }), Reply::Err(_)));
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert_eq!(items.len(), 3, "a refused merge changes nothing");

    assert!(matches!(call(&e, Command::Merge { keep: ia, remove: vec![ib] }), Reply::Saved(k) if k == ia));
    let Reply::Items(items) = call(&e, Command::List) else { panic!() };
    assert_eq!(items.len(), 2);
    let Reply::Credential(c) = call(&e, Command::GetCredential(ia)) else { panic!() };
    assert_eq!(c.password, "pw-1");
    assert_eq!(c.history.iter().map(|h| h.password.as_str()).collect::<Vec<_>>(), ["old-b", "old-a"]);
    assert!(c.notes.contains("recovery: 42") && c.favorite && c.fields.iter().any(|f| f.name == "pin"));
    let kept = items.iter().find(|i| i.id == ia).unwrap();
    assert!(kept.tags.contains(&"mail".to_string()), "{:?}", kept.tags);
}
