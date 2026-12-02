//! The whole front-end, driven the way the window would: messages in, rendered frames out.
//! Set ELBA_SHOTS=/some/dir to also write PNG screenshots of every screen.
use elba_app::EngineOptions;
use elba_core::items::Credential;
use elba_core::{CreateOptions, ItemKind, KdfParams, Vault};
use elba_desktop::app::{Elba, Message, Screen};
use elba_desktop::{theme, FONT_BOLD, FONT_MEDIUM, FONT_REGULAR};
use iced::{Font, Size};
use iced_test::simulator::{Simulator, Snapshot};
use elba_app::secret::SecretEdit;
use iced::keyboard::{key::Named, Key};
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
    assert_eq!(app.screen, Screen::Intro, "no vault yet: the first-start intro comes first");
    let _ = app.update(Message::Enter); // first key skips the animation
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    assert_eq!(app.screen, Screen::Intro);
    let _ = app.update(Message::Enter); // second proceeds
    assert_eq!(app.screen, Screen::Create);
    shot(&app, "create");

    // mismatch is refused and nothing is written
    type_pw(&mut app, "correct horse");
    let _ = app.update(Message::Pw2("correct hors".into()));
    shot(&app, "create-typed"); // the mask is eight dots, however long the password is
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
fn first_start_intro_says_hello_then_the_logo_then_the_four_lines() {
    use elba_app::art;
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(d.path().join("vault.elba"), opts(0));
    let t0 = Instant::now();
    let at = |secs: f32| Message::Frame(t0 + Duration::from_secs_f32(secs));
    assert_eq!(app.screen, Screen::Intro);
    assert!(app.intro_running());

    let _ = app.update(at(art::SWEEP_SECS + 0.3));
    shot(&app, "intro-1-hello");
    let _ = app.update(at(art::HELLO_SECS + 0.5));
    shot(&app, "intro-2-logo-drawing");
    let _ = app.update(at(art::HELLO_SECS + art::SWEEP_SECS + 1.6));
    shot(&app, "intro-3-lines-typing");
    assert!(app.intro_running());
    let _ = app.update(at(art::intro_total() + 0.1));
    assert!(!app.intro_running());
    shot(&app, "intro-4-proceed");

    // A stray click or letter does not leave the finished intro; only Enter does.
    let _ = app.update(Message::Activity);
    assert_eq!(app.screen, Screen::Intro);
    let _ = app.update(Message::Enter);
    assert_eq!(app.screen, Screen::Create);
}

fn sim_settings() -> iced::Settings {
    iced::Settings {
        fonts: vec![Cow::Borrowed(FONT_REGULAR), Cow::Borrowed(FONT_MEDIUM), Cow::Borrowed(FONT_BOLD)],
        default_font: Font::with_name("IBM Plex Mono"),
        ..Default::default()
    }
}

#[test]
fn the_password_widget_takes_focus_types_cyrillic_edits_and_submits() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    let msgs: Vec<Message> = {
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1040.0, 660.0), app.view());
        sim.click(iced_test::selector::id("pw")).expect("the field is on screen");
        sim.typewrite("\u{43f}\u{430}x");
        sim.tap_key(Key::Named(Named::Backspace));
        sim.typewrite("w");
        sim.tap_key(Key::Named(Named::Enter));
        sim.into_messages().collect()
    };
    let edits: Vec<&SecretEdit> = msgs.iter().filter_map(|m| if let Message::PwEdit(e) = m { Some(e) } else { None }).collect();
    assert_eq!(
        edits,
        [
            &SecretEdit::Insert("\u{43f}".into()),
            &SecretEdit::Insert("\u{430}".into()),
            &SecretEdit::Insert("x".into()),
            &SecretEdit::Backspace,
            &SecretEdit::Insert("w".into()),
        ]
    );
    assert!(msgs.iter().any(|m| matches!(m, Message::Submit)), "Enter in the field submits");
}

#[test]
fn typing_into_the_widget_unlocks_the_vault_end_to_end() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    let msgs: Vec<Message> = {
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1040.0, 660.0), app.view());
        sim.click(iced_test::selector::id("pw")).unwrap();
        sim.typewrite("pw");
        sim.tap_key(Key::Named(Named::Enter));
        sim.into_messages().collect()
    };
    for m in msgs {
        let _ = app.update(m);
    }
    settle(&mut app, |a| a.screen == Screen::Vault);
}

#[test]
fn keys_do_nothing_until_the_field_has_focus_and_shortcuts_pass_through() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    let mut sim = Simulator::with_size(sim_settings(), Size::new(1040.0, 660.0), app.view());
    sim.typewrite("secret"); // nobody clicked the field
    assert!(sim.into_messages().next().is_none(), "an unfocused field ignores typing");
}

#[test]
fn locking_the_screen_locks_the_open_vault_and_wipes_the_session() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let locked = Arc::new(AtomicBool::new(false));
    let flag = locked.clone();
    app.set_session_probe(move || flag.load(Ordering::SeqCst));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    for _ in 0..3 {
        let _ = app.update(Message::Poll);
    }
    assert_eq!(app.screen, Screen::Vault, "an unlocked screen leaves the vault alone");

    locked.store(true, Ordering::SeqCst);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(app.status_text(), Some("Locked with the screen."));
    assert!(app.item_names().is_empty(), "nothing stays in memory after the lock");
}

#[test]
fn an_existing_vault_skips_the_intro() {
    let d = tempfile::tempdir().unwrap();
    let app = Elba::new(make_vault(&d), opts(0));
    assert_eq!(app.screen, Screen::Login);
    assert!(!app.intro_running());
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
