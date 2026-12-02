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
