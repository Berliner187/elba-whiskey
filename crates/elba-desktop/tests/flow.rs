//! The whole front-end, driven the way the window would: messages in, rendered frames out.
//! Set ELBA_SHOTS=/some/dir to also write PNG screenshots of every screen.
use elba_app::EngineOptions;
use elba_core::items::Credential;
use elba_core::{CreateOptions, ItemKind, KdfParams, Vault};
use elba_desktop::app::{Elba, Message, Screen};
use elba_desktop::{theme, FONT_BOLD, FONT_MEDIUM, FONT_REGULAR};
use iced::{Font, Size};
use iced_test::simulator::{Simulator, Snapshot};
use elba_app::policy::Clipboard;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn weak() -> KdfParams {
    KdfParams::new(64, 1, 1)
}

fn opts(autolock_secs: u32) -> EngineOptions {
    EngineOptions { autolock_secs, test_kdf: Some(weak()) }
}

fn make_vault(dir: &tempfile::TempDir) -> PathBuf {
    let p = dir.path().join("vault.elba");
    let mut v = Vault::create(&p, "pw", CreateOptions { kdf: weak(), allow_weak_kdf: true }).unwrap();
    for (s, l, u) in [("GitHub", "kozak_dev", "https://github.com"), ("Dprofile", "kozak_dev", ""), ("Yandex", "kozak187er", "https://yandex.com"), ("\u{41f}\u{43e}\u{447}\u{442}\u{430}", "me", "")] {
        let c = Credential::new(s, l, "hunter2", u, "");
        v.put_inline(ItemKind::Credential, s, &[], &c.encode().unwrap()).unwrap();
    }
    v.close().unwrap();
    p
}

fn settle(app: &mut Elba, until: impl Fn(&Elba) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !until(app) {
        assert!(Instant::now() < end, "timed out; status: {:?}", app.status_text());
        std::thread::sleep(Duration::from_millis(20));
        let _ = app.update(Message::Poll);
    }
}

fn snapshot(app: &Elba) -> Snapshot {
    let settings = iced::Settings {
        fonts: vec![Cow::Borrowed(FONT_REGULAR), Cow::Borrowed(FONT_MEDIUM), Cow::Borrowed(FONT_BOLD)],
        default_font: Font::with_name("IBM Plex Mono"),
        ..Default::default()
    };
    let mut sim = Simulator::with_size(settings, Size::new(1040.0, 660.0), app.view());
    sim.snapshot(&theme::theme()).unwrap()
}

fn shot(app: &Elba, name: &str) {
    if let Ok(dir) = std::env::var("ELBA_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::path::Path::new(&dir).join(name);
        let _ = std::fs::remove_file(format!("{}-tiny-skia.png", path.display())); // stale shot
        snapshot(app).matches_image(path).unwrap();
    } else {
        let _ = snapshot(app); // at least prove that it renders
    }
}

fn type_pw(app: &mut Elba, pw: &str) {
    let _ = app.update(Message::Pw(pw.into()));
}

#[test]
fn first_start_creates_a_vault_then_locks_and_unlocks() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("new").join("vault.elba");
    let mut app = Elba::new(path.clone(), opts(0));
    assert_eq!(app.screen, Screen::Create);
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    shot(&app, "create");

    // mismatch is refused and nothing is written
    type_pw(&mut app, "correct horse");
    let _ = app.update(Message::Pw2("correct hors".into()));
    let _ = app.update(Message::Submit);
    assert_eq!(app.screen, Screen::Create);
    assert_eq!(app.status_text(), Some("The two passwords differ."));
    assert!(!path.exists());

    type_pw(&mut app, "correct horse");
    let _ = app.update(Message::Pw2("correct horse".into()));
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    assert!(path.exists());

    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    type_pw(&mut app, "correct horse");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
}

#[test]
fn login_lists_services_and_shows_details_without_the_password() {
    let d = tempfile::tempdir().unwrap();
    let p = make_vault(&d);
    let mut app = Elba::new(p, opts(0));
    assert_eq!(app.screen, Screen::Login);
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    shot(&app, "login");

    type_pw(&mut app, "wrong");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.status_text().is_some());
    assert_eq!(app.screen, Screen::Login);
    assert!(app.status_text().unwrap().contains("Wrong password"));

    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    assert_eq!(app.item_names(), ["Dprofile", "GitHub", "Yandex", "\u{41f}\u{43e}\u{447}\u{442}\u{430}"]);
    shot(&app, "vault-empty-detail");

    let id = app.first_item().unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service().is_some());
    assert_eq!(app.detail_service(), Some("Dprofile"));
    shot(&app, "vault-detail");

    // the plaintext password must not appear anywhere in the rendered tree
    let mut sim = Simulator::new(app.view());
    assert!(sim.find("hunter2").is_err(), "password text is on screen");
}

#[test]
fn locking_clears_everything_that_was_on_screen() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    let id = app.first_item().unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service().is_some());

    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert!(app.item_names().is_empty());
    assert!(app.detail_service().is_none());
}

#[test]
fn inactivity_locks_the_window() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(1));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(app.status_text(), Some("Locked after inactivity."));
    assert!(app.item_names().is_empty());
}

#[test]
fn old_format_vault_asks_before_upgrading() {
    const V1: &[u8] = include_bytes!("../../elba-core/tests/fixtures/v1.elba");
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("vault.elba");
    std::fs::write(&p, V1).unwrap();
    let mut app = Elba::new(p.clone(), opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Migrate);
    assert_eq!(std::fs::read(&p).unwrap(), V1, "nothing changes before consent");
    shot(&app, "migrate");

    let _ = app.update(Message::MigrateNo);
    assert_eq!(app.screen, Screen::Login);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Migrate);
    let _ = app.update(Message::MigrateYes);
    settle(&mut app, |a| a.screen == Screen::Vault);
    assert_eq!(app.item_names(), ["Dprofile"]);
    assert_eq!(std::fs::read(d.path().join("vault.elba.v1.bak")).unwrap(), V1);
}

// ---------------------------------------------------------------- clipboard and reveal

#[derive(Default)]
struct Inner {
    counter: u64,
    content: String,
}

#[derive(Clone, Default)]
struct FakeClipboard(Arc<Mutex<Inner>>);

impl Clipboard for FakeClipboard {
    fn set_secret(&mut self, text: &str) -> Result<u64, String> {
        let mut i = self.0.lock().unwrap();
        i.counter += 1;
        i.content = text.into();
        Ok(i.counter)
    }
    fn clear_if_unchanged(&mut self, token: u64) {
        let mut i = self.0.lock().unwrap();
        if i.counter == token {
            i.content.clear();
        }
    }
}

impl FakeClipboard {
    fn content(&self) -> String {
        self.0.lock().unwrap().content.clone()
    }
    fn user_copies(&self, text: &str) {
        let mut i = self.0.lock().unwrap();
        i.counter += 1;
        i.content = text.into();
    }
}

fn open_with_detail(clip: &FakeClipboard, clip_secs: u32) -> (tempfile::TempDir, Elba) {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::with_clipboard(make_vault(&d), opts(0), Box::new(clip.clone()), clip_secs);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    let id = app.first_item().unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service().is_some());
    (d, app)
}

#[test]
fn copying_puts_the_secret_on_the_clipboard_and_locking_takes_it_off() {
    let clip = FakeClipboard::default();
    let (_d, mut app) = open_with_detail(&clip, 20);
    let _ = app.update(Message::CopyPassword);
    assert_eq!(clip.content(), "hunter2");
    assert!(app.clipboard_pending());
    assert!(app.status_text().unwrap().contains("Password copied"));
    let _ = app.update(Message::CopyLogin);
    assert_eq!(clip.content(), "kozak_dev");

    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(clip.content(), "", "locking must clear our secret from the clipboard");
    assert!(!app.clipboard_pending());
}

#[test]
fn the_clipboard_clears_by_itself_but_never_clears_something_the_user_copied() {
    let clip = FakeClipboard::default();
    let (_d, mut app) = open_with_detail(&clip, 0); // zero delay: due at the next tick
    let _ = app.update(Message::CopyPassword);
    assert_eq!(clip.content(), "hunter2");
    std::thread::sleep(Duration::from_millis(5));
    let _ = app.update(Message::Poll);
    assert_eq!(clip.content(), "");

    let _ = app.update(Message::CopyPassword);
    clip.user_copies("my shopping list");
    std::thread::sleep(Duration::from_millis(5));
    let _ = app.update(Message::Poll);
    assert_eq!(clip.content(), "my shopping list");
}

#[test]
fn copying_without_a_selection_does_nothing() {
    let clip = FakeClipboard::default();
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::with_clipboard(make_vault(&d), opts(0), Box::new(clip.clone()), 20);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    let _ = app.update(Message::CopyPassword);
    assert_eq!(clip.content(), "");
    assert_eq!(app.status_text(), Some("Select a service first."));
}

#[test]
fn revealing_shows_the_password_and_locking_hides_it_again() {
    let clip = FakeClipboard::default();
    let (_d, mut app) = open_with_detail(&clip, 20);
    assert!(!app.revealed());
    assert!(Simulator::new(app.view()).find("hunter2").is_err());

    let _ = app.update(Message::Reveal);
    assert!(app.revealed());
    shot(&app, "vault-revealed");
    assert!(Simulator::new(app.view()).find("hunter2").is_ok(), "revealed password is not on screen");

    let _ = app.update(Message::Reveal); // toggle off
    assert!(!app.revealed());
    let _ = app.update(Message::Reveal);
    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert!(!app.revealed());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn without_a_secure_clipboard_copy_fails_loudly_instead_of_copying_insecurely() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0)); // real system clipboard (stub here)
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    let id = app.first_item().unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service().is_some());
    let _ = app.update(Message::CopyPassword);
    assert!(app.status_text().unwrap().starts_with("Cannot copy"));
}
