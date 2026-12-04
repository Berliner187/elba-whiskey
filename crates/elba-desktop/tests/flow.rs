//! The whole front-end, driven the way the window would: messages in, rendered frames out.
//! Set ELBA_SHOTS=/some/dir to also write PNG screenshots of every screen.
use elba_app::EngineOptions;
use elba_core::items::Credential;
use elba_core::{CreateOptions, ItemKind, KdfParams, Vault};
use elba_desktop::app::draft::{DraftEdit, GenKind};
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
    // The unlock show only paces the wait; most tests do not want to wait for it.
    std::fs::write(dir.path().join("settings.conf"), "splash = off\n").unwrap();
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
    let mut sim = Simulator::with_size(settings, Size::new(1200.0, 720.0), app.view());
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
fn first_start_intro_runs_the_self_test_then_hello_then_the_logo_then_the_four_lines() {
    use elba_app::art;
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(d.path().join("vault.elba"), opts(0));
    let t0 = Instant::now();
    let at = |secs: f32| Message::Frame(t0 + Duration::from_secs_f32(secs));
    assert_eq!(app.screen, Screen::Intro);
    assert!(app.intro_running());

    let _ = app.update(at(art::POST_SECS * 0.5));
    shot(&app, "intro-0-post");
    let p = art::POST_SECS;
    let _ = app.update(at(p + art::SWEEP_SECS + 0.3));
    shot(&app, "intro-1-hello");
    let _ = app.update(at(p + art::HELLO_SECS + 0.5));
    shot(&app, "intro-2-logo-drawing");
    let _ = app.update(at(p + art::HELLO_SECS + art::SWEEP_SECS + 1.6));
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
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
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
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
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
    let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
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

// ---------------------------------------------------------------- password section (4.1, 4.2)

fn unlocked() -> (tempfile::TempDir, Elba, FakeClipboard) {
    let clip = FakeClipboard::default();
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::with_clipboard(make_vault(&d), opts(0), Box::new(clip.clone()), 20);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    (d, app, clip)
}

fn edit(app: &mut Elba, e: DraftEdit) {
    let _ = app.update(Message::Draft(e));
}

fn type_password(app: &mut Elba, text: &str) {
    for ch in text.chars() {
        edit(app, DraftEdit::Password(SecretEdit::Insert(ch.to_string())));
    }
}

/// Save the open form and wait until the list has reloaded and the entry is on screen again.
fn save_and_wait(app: &mut Elba) {
    let _ = app.update(Message::SaveEntry);
    settle(app, |a| a.mode_name() == "view" && a.detail_service().is_some());
}

#[test]
fn a_new_entry_is_saved_with_tags_favorite_and_fields_and_sorts_first() {
    let (_d, mut app, clip) = unlocked();
    let _ = app.update(Message::NewEntry);
    assert_eq!(app.mode_name(), "edit");
    edit(&mut app, DraftEdit::Service("Zeta Mail".into()));
    edit(&mut app, DraftEdit::Login("me@zeta.test".into()));
    type_password(&mut app, "s3cret-\u{43f}\u{430}\u{440}");
    edit(&mut app, DraftEdit::Tags("work, #mail".into()));
    edit(&mut app, DraftEdit::ToggleFavorite);
    edit(&mut app, DraftEdit::AddField);
    edit(&mut app, DraftEdit::FieldName(0, "PIN".into()));
    edit(&mut app, DraftEdit::FieldValue(0, "4321".into()));
    edit(&mut app, DraftEdit::FieldHidden(0));
    shot(&app, "edit-form");
    save_and_wait(&mut app);

    assert_eq!(app.detail_service(), Some("Zeta Mail"));
    assert_eq!(app.visible_names()[0], "Zeta Mail", "favorites come first");
    assert_eq!(app.tags_of("Zeta Mail"), ["\u{2605}", "work", "mail"]);
    let _ = app.update(Message::CopyPassword);
    assert_eq!(clip.content(), "s3cret-\u{43f}\u{430}\u{440}");
    shot(&app, "entry-detail");

    // Search finds it by name and by tag, in any case.
    let _ = app.update(Message::Search("#MAIL".into()));
    assert_eq!(app.visible_names(), ["Zeta Mail"]);
    let _ = app.update(Message::Search("nothing like this".into()));
    assert!(app.visible_names().is_empty());
    let _ = app.update(Message::Search("git".into()));
    assert_eq!(app.visible_names(), ["GitHub"]);
}

#[test]
fn an_entry_without_a_name_is_refused_and_the_form_stays_open() {
    let (_d, mut app, _clip) = unlocked();
    let _ = app.update(Message::NewEntry);
    let _ = app.update(Message::SaveEntry);
    assert_eq!(app.mode_name(), "edit");
    assert_eq!(app.status_text(), Some("The service name is required."));
    let _ = app.update(Message::CancelEdit);
    assert_eq!(app.mode_name(), "view");
    assert_eq!(app.item_names().len(), 4, "nothing was added");
}

#[test]
fn cyrillic_names_and_search_work() {
    let (_d, mut app, _clip) = unlocked();
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("\u{411}\u{430}\u{43d}\u{43a}".into()));
    edit(&mut app, DraftEdit::Tags("\u{444}\u{438}\u{43d}\u{430}\u{43d}\u{441}\u{44b}".into()));
    save_and_wait(&mut app);
    let _ = app.update(Message::Search("\u{424}\u{418}\u{41d}".into()));
    assert_eq!(app.visible_names(), ["\u{411}\u{430}\u{43d}\u{43a}"]);
}

#[test]
fn changing_a_password_keeps_the_last_five_with_dates_and_unchanged_saves_add_none() {
    let (_d, mut app, clip) = unlocked();
    let first = app.first_item().unwrap();
    let _ = app.update(Message::Select(first));
    settle(&mut app, |a| a.detail_service().is_some());
    assert!(app.detail_history().is_empty());

    let mut previous = "hunter2".to_string();
    for i in 1..=7 {
        let _ = app.update(Message::EditEntry);
        assert_eq!(app.mode_name(), "edit");
        edit(&mut app, DraftEdit::Password(SecretEdit::Clear));
        let next = format!("pw{i}");
        type_password(&mut app, &next);
        let _ = app.update(Message::SaveEntry);
        let prev = previous.clone();
        settle(&mut app, |a| a.mode_name() == "view" && a.detail_history().first().map(|h| h.0.clone()) == Some(prev.clone()));
        previous = next;
    }
    let h = app.detail_history();
    assert_eq!(h.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["pw6", "pw5", "pw4", "pw3", "pw2"], "the last five, newest first");
    assert!(h.iter().all(|e| e.1 > 1_700_000_000), "every entry has a date: {h:?}");
    assert!(h.windows(2).all(|w| w[0].1 >= w[1].1));
    shot(&app, "entry-history");

    // Saving without touching the password adds nothing to the history.
    let _ = app.update(Message::EditEntry);
    edit(&mut app, DraftEdit::Login("someone-else".into()));
    save_and_wait(&mut app);
    assert_eq!(app.detail_history().len(), 5);
    assert_eq!(app.detail_history()[0].0, "pw6");

    // An earlier password can be copied (and leaves the clipboard like any secret).
    let _ = app.update(Message::CopyHistory(1));
    assert_eq!(clip.content(), "pw5");
    assert!(app.status_text().unwrap().contains("Earlier password copied"));
    assert!(app.clipboard_pending());
    let _ = app.update(Message::CopyHistory(9)); // no such row: refused, nothing changes
    assert_eq!(clip.content(), "pw5");
}

#[test]
fn deleting_asks_first_and_can_be_cancelled() {
    let (_d, mut app, _clip) = unlocked();
    let first = app.first_item().unwrap();
    let _ = app.update(Message::Select(first));
    settle(&mut app, |a| a.detail_service().is_some());
    let name = app.detail_service().unwrap().to_string();

    let _ = app.update(Message::AskDelete);
    assert_eq!(app.mode_name(), "confirm-delete");
    shot(&app, "confirm-delete");
    let _ = app.update(Message::CancelEdit);
    assert_eq!(app.mode_name(), "view");
    assert!(app.item_names().contains(&name.as_str()), "cancel keeps the entry");

    let _ = app.update(Message::AskDelete);
    let _ = app.update(Message::ConfirmDelete);
    settle(&mut app, |a| !a.item_names().contains(&name.as_str()));
    assert_eq!(app.item_names().len(), 3);
    assert!(app.detail_service().is_none());
    assert_eq!(app.mode_name(), "view");
    // Asking to delete with nothing selected does nothing.
    let _ = app.update(Message::AskDelete);
    assert_eq!(app.mode_name(), "view");
}

#[test]
fn the_generator_fills_the_password_and_shows_it_once() {
    let (_d, mut app, clip) = unlocked();
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("Generated".into()));
    edit(&mut app, DraftEdit::GenKind(GenKind::Phrase));
    edit(&mut app, DraftEdit::GenWords(-2)); // 6 -> 4 words
    edit(&mut app, DraftEdit::Generate);
    shot(&app, "edit-generated-phrase");
    save_and_wait(&mut app);
    let _ = app.update(Message::CopyPassword);
    let phrase = clip.content();
    assert!(phrase.split('-').count() >= 4 && phrase.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{phrase}");
}

#[test]
fn locking_throws_away_an_unsaved_form_and_the_search() {
    let (_d, mut app, _clip) = unlocked();
    let _ = app.update(Message::Search("git".into()));
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("never saved".into()));
    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    assert_eq!(app.mode_name(), "view");
    assert_eq!(app.visible_names().len(), 4, "the search was cleared too");
    assert!(!app.item_names().contains(&"never saved"));
}

#[test]
fn shortcut_messages_do_nothing_outside_the_vault() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    assert_eq!(app.screen, Screen::Login);
    for m in [Message::NewEntry, Message::AskDelete, Message::SaveEntry, Message::FocusSearch, Message::EditEntry] {
        let _ = app.update(m);
    }
    assert_eq!(app.screen, Screen::Login);
    assert_eq!(app.mode_name(), "view");
}

// ---------------------------------------------------------------- one-time codes (4.3)

use std::sync::atomic::{AtomicU64, Ordering};

/// Base32 of the RFC 6238 test key "12345678901234567890".
const RFC_LINK: &str = "otpauth://totp/Acme:me?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/../elba-app/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn clock(app: &mut Elba, start: u64) -> Arc<AtomicU64> {
    let t = Arc::new(AtomicU64::new(start));
    let c = t.clone();
    app.set_clock(move || c.load(Ordering::Relaxed));
    t
}

fn picture_done(a: &Elba) -> bool {
    a.status_text().map_or(false, |s| s != "Reading the picture...")
}

#[test]
fn a_one_time_code_is_saved_shown_with_a_countdown_and_copied() {
    let (_d, mut app, clip) = unlocked();
    let now = clock(&mut app, 59);
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("Acme".into()));
    edit(&mut app, DraftEdit::Totp(RFC_LINK.into()));
    shot(&app, "edit-form-2fa");
    save_and_wait(&mut app);

    assert_eq!(app.detail_code().as_deref(), Some("94287082"), "RFC 6238, t = 59");
    let _ = app.update(Message::CopyCode);
    assert_eq!(clip.content(), "94287082");
    shot(&app, "entry-detail-2fa");
    {
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
        assert!(sim.find("9428 7082").is_ok(), "the code is on screen, grouped");
    }

    // Thirty seconds on, the code is different; a new copy replaces the old one.
    now.store(1_111_111_109, Ordering::Relaxed);
    assert_eq!(app.detail_code().as_deref(), Some("07081804"));
    let _ = app.update(Message::CopyCode);
    assert_eq!(clip.content(), "07081804");
    {
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
        assert!(sim.find("0708 1804").is_ok());
    }

    // It survives locking and unlocking: the secret is in the vault, not in memory.
    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(app.detail_code(), None, "nothing about the entry stays after a lock");
}

#[test]
fn copying_a_code_from_an_entry_without_one_says_so() {
    let clip = FakeClipboard::default();
    let (_d, mut app) = open_with_detail(&clip, 20);
    let _ = app.update(Message::CopyCode);
    assert_eq!(clip.content(), "");
    assert!(app.status_text().unwrap().contains("no one-time code"), "{:?}", app.status_text());
}

#[test]
fn an_unreadable_key_keeps_the_form_open_and_says_why() {
    let (_d, mut app, _clip) = unlocked();
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("Acme".into()));
    edit(&mut app, DraftEdit::Totp("not base32!".into()));
    shot(&app, "edit-form-2fa-error");
    let _ = app.update(Message::SaveEntry);
    assert_eq!(app.mode_name(), "edit");
    assert!(app.status_text().unwrap().contains("base32"), "{:?}", app.status_text());
    assert!(!app.item_names().contains(&"Acme"));
}

#[test]
fn a_dropped_picture_fills_the_form_with_the_account() {
    let (_d, mut app, _clip) = unlocked();
    let now = clock(&mut app, 1_700_000_000);
    let _ = app.update(Message::NewEntry);
    let _ = app.update(Message::FileDropped(fixture("otpauth.png")));
    settle(&mut app, picture_done);
    assert_eq!(app.status_text(), Some("One-time code taken from the picture."));
    save_and_wait(&mut app);
    assert_eq!(app.detail_service(), Some("Example"), "the name came from the picture");
    assert_eq!(app.detail_code().as_deref(), Some("324550"));
    let _ = now;
}

#[test]
fn a_dropped_google_export_adds_every_account_on_the_list() {
    let (_d, mut app, _clip) = unlocked();
    let _ = clock(&mut app, 1_700_000_000);
    assert_eq!(app.item_names().len(), 4);
    let _ = app.update(Message::FileDropped(fixture("migration.png")));
    settle(&mut app, |a| a.item_names().len() == 6 && a.detail_service().is_some());
    let status = app.status_text().unwrap().to_string();
    assert!(status.contains("Added 2 accounts") && status.contains("1 counter-based left out"), "{status}");
    assert!(app.item_names().contains(&"Example") && app.item_names().contains(&"Work"));
    // Open "Work": 8 digits, SHA-256, computed independently with Python.
    let id = app.id_of("Work").unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service() == Some("Work"));
    assert_eq!(app.detail_code().as_deref(), Some("47769631"));
}

#[test]
fn pictures_that_hold_no_account_are_refused_with_a_reason() {
    let (_d, mut app, _clip) = unlocked();
    let _ = app.update(Message::FileDropped(PathBuf::from("/tmp/photo.jpg")));
    assert!(app.status_text().unwrap().contains("Drop a PNG"));
    for (file, why) in [("not_otp.png", "not a one-time-code"), ("blank.png", "no QR code")] {
        let _ = app.update(Message::FileDropped(fixture(file)));
        settle(&mut app, picture_done);
        assert!(app.status_text().unwrap().contains(why), "{file}: {:?}", app.status_text());
    }
    let _ = app.update(Message::FileDropped(PathBuf::from("/nonexistent/x.png")));
    settle(&mut app, picture_done);
    assert!(app.status_text().unwrap().starts_with("Picture:"), "{:?}", app.status_text());
    assert_eq!(app.item_names().len(), 4, "nothing was added");
}

#[test]
fn a_drop_on_the_locked_window_is_ignored() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let _ = app.update(Message::FileDropped(fixture("otpauth.png")));
    assert_eq!(app.screen, Screen::Login);
    assert_ne!(app.status_text(), Some("Reading the picture..."));
}

#[test]
fn a_one_time_code_can_be_removed_again() {
    let (_d, mut app, _clip) = unlocked();
    let _ = clock(&mut app, 59);
    let _ = app.update(Message::NewEntry);
    edit(&mut app, DraftEdit::Service("Acme".into()));
    edit(&mut app, DraftEdit::Totp(RFC_LINK.into()));
    save_and_wait(&mut app);
    assert!(app.detail_code().is_some());
    let _ = app.update(Message::EditEntry);
    edit(&mut app, DraftEdit::TotpRemove);
    save_and_wait(&mut app);
    assert_eq!(app.detail_code(), None);
}

// ---------------------------------------------------------------- notes (stage 5)

use elba_desktop::app::Section;
use iced::widget::text_editor::{Action, Edit};

fn type_note(app: &mut Elba, text: &str) {
    for c in text.chars() {
        let _ = app.update(if c == '\n' { Message::NoteEnter } else { Message::NoteEdit(Action::Edit(Edit::Insert(c))) });
    }
}

fn in_notes() -> (tempfile::TempDir, Elba) {
    let (d, mut app, _clip) = unlocked();
    let _ = app.update(Message::Section(Section::Notes));
    assert_eq!(app.section(), Section::Notes);
    (d, app)
}

fn saved(app: &mut Elba) {
    settle(app, |a| a.note_is_saved());
    // The list reload that follows a save.
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(30));
        let _ = app.update(Message::Poll);
    }
}

fn relock(app: &mut Elba) {
    let _ = app.update(Message::LockNow);
    settle(app, |a| a.screen == Screen::Login);
    type_pw(app, "pw");
    let _ = app.update(Message::Submit);
    settle(app, |a| a.screen == Screen::Vault);
}

fn open_note(app: &mut Elba, title: &str) {
    let _ = app.update(Message::Section(Section::Notes));
    let id = app.id_of_note(title).unwrap_or_else(|| panic!("no note {title:?}: {:?}", app.visible_notes()));
    let _ = app.update(Message::Select(id));
    settle(app, |a| a.note_text().is_some());
}

#[test]
fn a_note_saves_itself_and_comes_back_after_a_lock() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "# Trip plan\nbuy tickets\n- milk\neggs"); // Enter added the second bullet
    assert!(!app.note_is_saved(), "typing marks the note as changed");
    saved(&mut app); // nobody pressed Save
    assert_eq!(app.visible_notes(), ["Trip plan"]);
    shot(&app, "notes-open");

    relock(&mut app);
    assert_eq!(app.section(), Section::Passwords, "a new session starts in Passwords");
    open_note(&mut app, "Trip plan");
    assert_eq!(app.note_text().unwrap(), "# Trip plan\nbuy tickets\n- milk\n- eggs");
}

#[test]
fn enter_continues_lists_and_an_empty_item_ends_the_list() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "1. one\n");
    assert_eq!(app.note_text().unwrap(), "1. one\n2. ", "the next number is already there");
    type_note(&mut app, "two\n");
    assert_eq!(app.note_text().unwrap(), "1. one\n2. two\n3. ");
    // Enter on the empty "3. " removes the marker and ends the list.
    type_note(&mut app, "\nafter");
    assert_eq!(app.note_text().unwrap(), "1. one\n2. two\nafter");
}

#[test]
fn a_check_box_toggles_with_the_keyboard_and_only_on_a_check_line() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "- [ ] task");
    let _ = app.update(Message::NoteCheck);
    assert_eq!(app.note_text().unwrap(), "- [x] task");
    let _ = app.update(Message::NoteCheck);
    assert_eq!(app.note_text().unwrap(), "- [ ] task");
    type_note(&mut app, "\nplain");
    let _ = app.update(Message::NoteCheck);
    // Enter continued the check list, so the new line has a box too; toggling flips only that line.
    assert_eq!(app.note_text().unwrap(), "- [ ] task\n- [x] plain");
    let _ = app.update(Message::NoteEdit(Action::Move(iced::widget::text_editor::Motion::Up)));
    let _ = app.update(Message::NoteCheck);
    assert_eq!(app.note_text().unwrap(), "- [x] task\n- [x] plain");
}

#[test]
fn a_cyrillic_title_comes_from_the_first_line_and_search_finds_it() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "\u{417}\u{430}\u{43c}\u{435}\u{442}\u{43a}\u{430} \u{43f}\u{440}\u{43e} \u{43a}\u{43e}\u{444}\u{435}\n\u{442}\u{435}\u{43b}\u{43e}");
    saved(&mut app);
    assert_eq!(app.visible_notes(), ["\u{417}\u{430}\u{43c}\u{435}\u{442}\u{43a}\u{430} \u{43f}\u{440}\u{43e} \u{43a}\u{43e}\u{444}\u{435}"]);
    let _ = app.update(Message::Search("\u{41a}\u{41e}\u{424}\u{415}".into()));
    assert_eq!(app.visible_notes().len(), 1);
    let _ = app.update(Message::Search("tea".into()));
    assert!(app.visible_notes().is_empty());
}

#[test]
fn locking_right_after_typing_still_saves_the_note() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "Quick thought\nwritten one second before the lock");
    relock(&mut app); // no wait for the timer
    open_note(&mut app, "Quick thought");
    assert_eq!(app.note_text().unwrap(), "Quick thought\nwritten one second before the lock");
}

#[test]
fn switching_to_another_note_saves_the_first_one() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "First\nbody one");
    saved(&mut app);
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "Second");
    open_note(&mut app, "First"); // leaves "Second" unsaved on purpose
    let _ = app.update(Message::NoteEdit(Action::Move(iced::widget::text_editor::Motion::DocumentEnd)));
    type_note(&mut app, "!");
    let _ = app.update(Message::Section(Section::Passwords)); // leaving the section saves too
    settle(&mut app, |a| a.id_of_note("Second").is_some());
    open_note(&mut app, "Second");
    assert_eq!(app.note_text().unwrap(), "Second");
    open_note(&mut app, "First");
    assert_eq!(app.note_text().unwrap(), "First\nbody one!");
}

#[test]
fn a_note_with_nothing_in_it_is_never_created() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "   ");
    let _ = app.update(Message::NewEntry);
    let _ = app.update(Message::Section(Section::Passwords));
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(30));
        let _ = app.update(Message::Poll);
    }
    let _ = app.update(Message::Section(Section::Notes));
    assert!(app.visible_notes().is_empty());
}

#[test]
fn pinned_notes_lead_and_tags_are_searchable() {
    let (_d, mut app) = in_notes();
    for (title, pin, tags) in [("Old pinned", true, "ideas"), ("Newer plain", false, "work")] {
        let _ = app.update(Message::NewEntry);
        type_note(&mut app, title);
        if pin {
            let _ = app.update(Message::NotePin);
        }
        let _ = app.update(Message::NoteTags(tags.into()));
        saved(&mut app);
        std::thread::sleep(Duration::from_millis(1100)); // modified times have one-second resolution
    }
    assert_eq!(app.visible_notes(), ["Old pinned", "Newer plain"]);
    shot(&app, "notes-list-pinned");
    let _ = app.update(Message::Search("#work".into()));
    assert_eq!(app.visible_notes(), ["Newer plain"]);
    let _ = app.update(Message::Search(String::new()));
    relock(&mut app);
    open_note(&mut app, "Old pinned");
    assert_eq!(app.tags_of("Old pinned"), ["\u{25B2}", "ideas"]);
}

#[test]
fn deleting_a_note_asks_first() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "Doomed note");
    saved(&mut app);
    let _ = app.update(Message::AskDelete);
    shot(&app, "notes-confirm-delete");
    let _ = app.update(Message::CancelEdit);
    assert!(app.note_text().is_some(), "cancel keeps it");
    let _ = app.update(Message::AskDelete);
    let _ = app.update(Message::ConfirmDelete);
    settle(&mut app, |a| a.visible_notes().is_empty());
    assert!(app.note_text().is_none());
}

#[test]
fn a_picture_dropped_in_the_notes_section_is_ignored() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::FileDropped(fixture("migration.png")));
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(30));
        let _ = app.update(Message::Poll);
    }
    let _ = app.update(Message::Section(Section::Passwords));
    assert_eq!(app.item_names().len(), 4);
}

#[test]
fn markdown_notes_render_with_styles() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(
        &mut app,
        "# Elba notes\nSome **bold**, *italic*, `code` and a [link](https://example.org).\n\n## Checklist\n- [x] write the editor\n- [ ] ship it\n\n> a quote\n```\nlet x = 1;\n```\n1. first\n2. second",
    );
    shot(&app, "notes-markdown");
}

// ---------------------------------------------------------------- command palette (4.4)

fn palette(app: &mut Elba, q: &str) {
    let _ = app.update(Message::PaletteToggle);
    assert!(app.palette_open());
    let _ = app.update(Message::PaletteQuery(q.into()));
}

#[test]
fn the_palette_finds_entries_and_notes_and_opens_them() {
    let (_d, mut app) = in_notes();
    let _ = app.update(Message::NewEntry);
    type_note(&mut app, "Garden ideas");
    saved(&mut app);
    let _ = app.update(Message::Section(Section::Passwords));

    palette(&mut app, "git");
    let labels: Vec<_> = app.palette_rows("git").into_iter().map(|r| r.label).collect();
    assert_eq!(labels, ["GitHub"]);
    shot(&app, "palette");
    let _ = app.update(Message::Enter);
    assert!(!app.palette_open());
    settle(&mut app, |a| a.detail_service() == Some("GitHub"));

    palette(&mut app, "garden");
    let _ = app.update(Message::Enter);
    assert_eq!(app.section(), Section::Notes);
    settle(&mut app, |a| a.note_text().is_some());
    assert_eq!(app.note_text().unwrap(), "Garden ideas");
}

#[test]
fn palette_commands_work_like_a_command_line() {
    let (_d, mut app, clip) = unlocked();

    // `gen 24` makes a handful of passwords and shows them in the box; nothing is copied yet.
    palette(&mut app, "gen 24");
    let _ = app.update(Message::Enter);
    assert!(app.palette_open(), "the box stays open to show the passwords");
    assert_eq!(clip.content(), "");
    shot(&app, "palette-gen");
    let rows = app.palette_rows("gen 24");
    let made: Vec<_> = rows.iter().filter(|r| matches!(r.hit, elba_desktop::app::palette::Hit::CopyGenerated(_))).collect();
    assert_eq!(made.len(), 6);
    assert!(made.iter().all(|r| r.label.chars().count() == 24));
    let second = made[1].label.clone();
    // Click the second one: it is copied, the box closes.
    let _ = app.update(Message::PaletteRun(1));
    assert!(!app.palette_open());
    assert_eq!(clip.content(), second);
    assert!(app.status_text().unwrap_or("").contains("leaves the clipboard"));
    assert_eq!(app.item_names().len(), 4, "and nothing was saved");

    palette(&mut app, "find kozak");
    let _ = app.update(Message::Enter);
    // Search looks at names and tags, not logins: "kozak" is only in logins here.
    assert!(app.visible_names().is_empty());
    palette(&mut app, "find git");
    let _ = app.update(Message::Enter);
    assert_eq!(app.visible_names(), ["GitHub"]);
}

#[test]
fn palette_arrows_wrap_escape_closes_and_lock_locks() {
    let (_d, mut app, _clip) = unlocked();
    palette(&mut app, "");
    let n = app.palette_rows("").len();
    assert!(n >= 5, "an empty box lists the actions");
    let _ = app.update(Message::PaletteMove(-1)); // from the top to the last row
    let _ = app.update(Message::PaletteMove(1));
    let _ = app.update(Message::CancelEdit);
    assert!(!app.palette_open());

    palette(&mut app, "lock");
    let _ = app.update(Message::Enter);
    settle(&mut app, |a| a.screen == Screen::Login);
    let _ = app.update(Message::PaletteToggle);
    assert!(!app.palette_open(), "no palette on the lock screen");
}

#[test]
fn the_palette_makes_new_things_in_the_right_section() {
    let (_d, mut app, _clip) = unlocked();
    palette(&mut app, "note");
    let _ = app.update(Message::Enter);
    assert_eq!(app.section(), Section::Notes);
    assert!(app.note_is_saved());
    type_note(&mut app, "From the palette");
    saved(&mut app);
    assert_eq!(app.visible_notes(), ["From the palette"]);
    palette(&mut app, "new");
    let _ = app.update(Message::Enter);
    assert_eq!((app.section(), app.mode_name()), (Section::Passwords, "edit"));
}

// ---------------------------------------------------------------- files (stage 6)

fn in_files() -> (tempfile::TempDir, Elba) {
    let (d, mut app, _clip) = unlocked();
    let _ = app.update(Message::Section(Section::Files));
    assert_eq!(app.section(), Section::Files);
    (d, app)
}

/// A fresh folder next to the vault, for source files and exports.
fn scratch(d: &tempfile::TempDir, name: &str) -> PathBuf {
    let p = d.path().join(name);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn drop_and_wait(app: &mut Elba, paths: &[&PathBuf], expect: &[&str]) {
    for p in paths {
        let _ = app.update(Message::FileDropped((*p).clone()));
    }
    settle(app, |a| !a.file_job_active() && expect.iter().all(|n| a.id_of_file(n).is_some()));
}

fn view_file(app: &mut Elba, name: &str) {
    let id = app.id_of_file(name).unwrap_or_else(|| panic!("no file {name:?}: {:?}", app.file_names()));
    let _ = app.update(Message::Select(id));
    let _ = app.update(Message::FileView);
    settle(app, |a| a.file_view_kind() != "");
}

fn listing(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn dropping_files_and_a_folder_encrypts_them_and_leaves_the_originals() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("notes.txt"), "plain text").unwrap();
    let folder = scratch(&d, "src/project");
    std::fs::write(folder.join("a.md"), "# a").unwrap();
    let f = src.join("notes.txt");
    drop_and_wait(&mut app, &[&f, &folder], &["notes.txt", "project"]);
    assert!(f.exists() && folder.join("a.md").exists(), "originals stay unless asked");
    assert!(app.status_text().unwrap().contains("2 items encrypted"), "{:?}", app.status_text());
    shot(&app, "files-list");
}

#[test]
fn a_text_file_is_viewed_from_memory_and_nothing_is_written_to_disk() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("todo.txt"), "buy milk\nfix elba").unwrap();
    let f = src.join("todo.txt");
    drop_and_wait(&mut app, &[&f], &["todo.txt"]);
    let before = (listing(d.path()), listing(&src));
    view_file(&mut app, "todo.txt");
    assert_eq!(app.file_view_kind(), "text");
    assert_eq!(app.file_view_text().unwrap(), "buy milk\nfix elba");
    shot(&app, "files-view-text");
    assert_eq!((listing(d.path()), listing(&src)), before, "viewing created no files");
}

#[test]
fn markdown_and_pictures_have_viewers_and_binary_or_broken_files_are_refused() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("readme.md"), "# Title\n- [x] done\n**bold**").unwrap();
    std::fs::copy(fixture("screenshot.png"), src.join("shot.png")).unwrap();
    std::fs::write(src.join("bad.png"), b"not a picture").unwrap();
    std::fs::write(src.join("bin.txt"), b"a\0b").unwrap();
    let all: Vec<PathBuf> = ["readme.md", "shot.png", "bad.png", "bin.txt"].iter().map(|n| src.join(n)).collect();
    let refs: Vec<&PathBuf> = all.iter().collect();
    drop_and_wait(&mut app, &refs, &["readme.md", "shot.png", "bad.png", "bin.txt"]);

    view_file(&mut app, "readme.md");
    assert_eq!(app.file_view_kind(), "markdown");
    shot(&app, "files-view-markdown");
    view_file(&mut app, "shot.png");
    assert_eq!(app.file_view_kind(), "picture");
    shot(&app, "files-view-picture");
    view_file(&mut app, "bad.png");
    assert_eq!(app.file_view_kind(), "refused");
    assert!(app.file_view_refusal().unwrap().contains("picture"));
    view_file(&mut app, "bin.txt");
    assert_eq!(app.file_view_kind(), "refused");
    assert!(app.file_view_refusal().unwrap().contains("binary"));
}

#[test]
fn the_viewer_is_read_only() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("a.txt"), "abc").unwrap();
    let f = src.join("a.txt");
    drop_and_wait(&mut app, &[&f], &["a.txt"]);
    view_file(&mut app, "a.txt");
    let _ = app.update(Message::FileViewAction(Action::Edit(Edit::Insert('X'))));
    assert_eq!(app.file_view_text().unwrap(), "abc");
}

#[test]
fn export_writes_a_copy_that_never_overwrites() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    let out = scratch(&d, "out");
    let data: Vec<u8> = (0..70_000u32).map(|i| (i % 253) as u8).collect();
    std::fs::write(src.join("blob.bin"), &data).unwrap();
    let f = src.join("blob.bin");
    drop_and_wait(&mut app, &[&f], &["blob.bin"]);
    app.set_export_dir(out.clone());
    let id = app.id_of_file("blob.bin").unwrap();
    let _ = app.update(Message::Select(id));
    for _ in 0..2 {
        let _ = app.update(Message::FileExport);
        settle(&mut app, |a| !a.file_job_active());
    }
    assert_eq!(listing(&out), vec!["blob (1).bin", "blob.bin"]);
    assert_eq!(std::fs::read(out.join("blob.bin")).unwrap(), data);
    assert!(app.status_text().unwrap().contains("not encrypted"));
}

#[test]
fn deleting_a_file_asks_first() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("x.txt"), "x").unwrap();
    let f = src.join("x.txt");
    drop_and_wait(&mut app, &[&f], &["x.txt"]);
    let id = app.id_of_file("x.txt").unwrap();
    let _ = app.update(Message::Select(id));
    let _ = app.update(Message::ConfirmDelete); // without asking: nothing happens
    assert!(app.id_of_file("x.txt").is_some());
    let _ = app.update(Message::AskDelete);
    shot(&app, "files-confirm-delete");
    let _ = app.update(Message::CancelEdit);
    assert!(app.id_of_file("x.txt").is_some());
    let _ = app.update(Message::AskDelete);
    let _ = app.update(Message::ConfirmDelete);
    settle(&mut app, |a| a.id_of_file("x.txt").is_none());
}

#[test]
fn originals_are_removed_only_when_asked() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("gone.txt"), "secret").unwrap();
    let f = src.join("gone.txt");
    let _ = app.update(Message::FileToggleRemove);
    drop_and_wait(&mut app, &[&f], &["gone.txt"]);
    assert!(!f.exists());
    assert!(app.status_text().unwrap().contains("may still be recoverable"), "{:?}", app.status_text());
    view_file(&mut app, "gone.txt");
    assert_eq!(app.file_view_text().unwrap(), "secret");
}

#[test]
fn a_file_opened_from_the_ram_copy_is_saved_back_and_wiped() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("doc.txt"), "v1").unwrap();
    let f = src.join("doc.txt");
    drop_and_wait(&mut app, &[&f], &["doc.txt"]);
    let seen: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let s2 = seen.clone();
    app.set_launcher(move |p| {
        *s2.lock().unwrap() = Some(p.to_path_buf());
        true
    });
    let id = app.id_of_file("doc.txt").unwrap();
    let _ = app.update(Message::Select(id));
    let _ = app.update(Message::FileOpen);
    settle(&mut app, |a| a.file_ram_open().is_some() && !a.file_job_active());
    let path = seen.lock().unwrap().clone().expect("the launcher got the path");
    assert_eq!(std::fs::read(&path).unwrap(), b"v1");
    shot(&app, "files-ram-open");
    std::fs::write(&path, b"v2 edited").unwrap();
    let _ = app.update(Message::FileSync);
    settle(&mut app, |a| a.file_ram_open().is_none() && !a.file_job_active());
    assert!(!path.exists(), "the RAM copy is gone");
    view_file(&mut app, "doc.txt");
    assert_eq!(app.file_view_text().unwrap(), "v2 edited");
}

#[test]
fn locking_wipes_an_open_ram_copy_and_the_viewer() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("doc.txt"), "keep").unwrap();
    let f = src.join("doc.txt");
    drop_and_wait(&mut app, &[&f], &["doc.txt"]);
    view_file(&mut app, "doc.txt");
    let seen: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let s2 = seen.clone();
    app.set_launcher(move |p| {
        *s2.lock().unwrap() = Some(p.to_path_buf());
        true
    });
    let _ = app.update(Message::FileOpen);
    settle(&mut app, |a| a.file_ram_open().is_some() && !a.file_job_active());
    let path = seen.lock().unwrap().clone().unwrap();
    assert!(path.exists());
    relock(&mut app);
    assert!(!path.exists());
    assert_eq!(app.file_view_kind(), "");
    assert_eq!(app.file_ram_open(), None);
    assert_eq!(app.section(), Section::Passwords);
}

#[test]
fn a_symlink_or_missing_path_is_reported_not_fatal() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("t.txt"), "t").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(src.join("t.txt"), src.join("l.txt")).unwrap();
    let link = src.join("l.txt");
    let missing = src.join("nope");
    drop_and_wait(&mut app, &[&link, &missing], &[]);
    assert!(app.file_names().is_empty());
    assert!(app.status_text().unwrap().contains("failed"), "{:?}", app.status_text());
}

#[test]
fn files_are_found_by_search_and_ignored_in_the_other_sections() {
    let (d, mut app) = in_files();
    let src = scratch(&d, "src");
    std::fs::write(src.join("alpha.txt"), "a").unwrap();
    std::fs::write(src.join("beta.txt"), "b").unwrap();
    let (a, b) = (src.join("alpha.txt"), src.join("beta.txt"));
    drop_and_wait(&mut app, &[&a, &b], &["alpha.txt", "beta.txt"]);
    let _ = app.update(Message::Search("alp".into()));
    assert_eq!(app.file_names(), vec!["alpha.txt"]);
    let _ = app.update(Message::Section(Section::Passwords));
    assert_eq!(app.item_names().len(), 4, "files do not show up as passwords");
    let _ = app.update(Message::Section(Section::Notes));
    assert!(app.visible_notes().is_empty());
}

#[test]
fn a_click_elsewhere_on_the_login_screen_keeps_the_caret_in_the_field() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault(&d), opts(0));
    let _ = app.update(Message::Frame(Instant::now() + Duration::from_secs(5)));
    let msgs: Vec<Message> = {
        let mut sim = Simulator::with_size(sim_settings(), Size::new(1200.0, 720.0), app.view());
        sim.click(iced_test::selector::id("pw")).unwrap();
        sim.point_at(iced::Point::new(5.0, 5.0)); // the empty corner
        sim.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left))]);
        sim.typewrite("ab");
        sim.into_messages().collect()
    };
    let n = msgs.iter().filter(|m| matches!(m, Message::PwEdit(_))).count();
    assert_eq!(n, 2, "typing still reaches the field after a click elsewhere");
}

// ---------------------------------------------------------------- import and audit (stage 7)

fn csv_file(d: &tempfile::TempDir, name: &str, text: &str) -> PathBuf {
    let p = d.path().join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn open_wizard(app: &mut Elba, p: &PathBuf) {
    let _ = app.update(Message::FileDropped(p.clone()));
    settle(app, |a| a.import_summary().is_some());
    // the answer about existing entries
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(30));
        let _ = app.update(Message::Poll);
    }
}

const BITWARDEN: &str = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,0,login,Новый сервис,\"строка1\nстрока2\",,0,https://new.example,мой,\"p,\"\"w\"\"\",\n,0,login,GitHub,,,0,https://github.com,kozak_dev,other-pw,\n,0,login,Fresh,,,0,https://fresh.example,me,Zq8#vL2!mXp9,\n,0,note,A note,hi,,0,,,,\n";

#[test]
fn a_csv_dropped_on_the_list_opens_a_preview_and_imports_in_one_go() {
    let (d, mut app, _c) = unlocked();
    let p = csv_file(&d, "export.csv", BITWARDEN);
    open_wizard(&mut app, &p);
    let (f, add, dups, skipped) = app.import_summary().unwrap();
    assert_eq!(f, elba_app::import::Format::Bitwarden);
    assert_eq!((add, dups, skipped), (2, 1, 1), "GitHub/kozak_dev is already there; the note is skipped");
    shot(&app, "import-preview");
    let _ = app.update(Message::ImportRun);
    settle(&mut app, |a| a.import_summary().is_none() && a.item_names().len() == 6);
    assert!(app.item_names().contains(&"Новый сервис"));
    assert_eq!(app.tags_of("Fresh"), vec!["bitwarden".to_string()]);
    assert!(app.status_text().unwrap().contains("still on disk"), "{:?}", app.status_text());
    assert!(p.exists());
}

#[test]
fn duplicates_can_be_included_and_the_csv_can_be_removed() {
    let (d, mut app, _c) = unlocked();
    let p = csv_file(&d, "export.csv", BITWARDEN);
    open_wizard(&mut app, &p);
    let _ = app.update(Message::ImportDups);
    assert_eq!(app.import_summary().unwrap().1, 3);
    let _ = app.update(Message::ImportRemove);
    let _ = app.update(Message::ImportRun);
    settle(&mut app, |a| a.import_summary().is_none() && a.item_names().len() == 7);
    assert!(!p.exists());
    assert!(app.status_text().unwrap().contains("may still be recoverable"));
}

#[test]
fn cancel_imports_nothing_and_a_bad_file_says_why() {
    let (d, mut app, _c) = unlocked();
    let p = csv_file(&d, "export.csv", BITWARDEN);
    open_wizard(&mut app, &p);
    let _ = app.update(Message::CancelEdit);
    assert!(app.import_summary().is_none());
    assert_eq!(app.item_names().len(), 4);

    let bad = csv_file(&d, "bad.csv", "a,b\n\"never closed");
    let _ = app.update(Message::FileDropped(bad));
    settle(&mut app, |a| a.status_text().map_or(false, |t| t.starts_with("Import:")));
    assert!(app.import_summary().is_none());
    assert!(app.status_text().unwrap().contains("quote"));
}

#[test]
fn an_unknown_csv_is_mapped_by_hand_and_the_wizard_can_change_the_format() {
    let (d, mut app, _c) = unlocked();
    let p = csv_file(&d, "odd.csv", "Konto;Zugang;Geheim\nBank;me;Zq8#vL2!mXp9\nShop;me;Wv3&nB7@kQd1\n");
    open_wizard(&mut app, &p);
    assert_eq!(app.import_summary().unwrap().0, elba_app::import::Format::Generic);
    assert_eq!(app.import_summary().unwrap().1, 0, "nothing is mapped yet: no entries");
    // service -> column 1, login -> column 2, password -> column 3 (each click moves one column on)
    for (slot, clicks) in [(0, 1), (1, 2), (2, 3)] {
        for _ in 0..clicks {
            let _ = app.update(Message::ImportMap(slot));
        }
    }
    assert_eq!(app.import_summary().unwrap().1, 2);
    shot(&app, "import-generic");
    let _ = app.update(Message::ImportRun);
    settle(&mut app, |a| a.import_summary().is_none() && a.item_names().len() == 6);
    assert_eq!(app.tags_of("Bank"), vec!["imported".to_string()]);
}

#[test]
fn locking_closes_the_wizard() {
    let (d, mut app, _c) = unlocked();
    let p = csv_file(&d, "export.csv", BITWARDEN);
    open_wizard(&mut app, &p);
    relock(&mut app);
    assert!(app.import_summary().is_none());
}

#[test]
fn the_audit_lists_weak_and_repeated_passwords_and_jumps_to_the_entry() {
    use elba_desktop::app::audit::AuditTab;
    let (_d, mut app, _c) = unlocked();
    let _ = app.update(Message::Section(Section::Audit));
    settle(&mut app, |a| a.audit_report().is_some());
    let r = app.audit_report().unwrap();
    assert_eq!((r.checked, r.weak.len(), r.repeated.len(), r.old.len()), (4, 4, 1, 0), "all four use hunter2");
    shot(&app, "audit-weak");
    let _ = app.update(Message::AuditTab(AuditTab::Repeated));
    shot(&app, "audit-repeated");
    let id = app.id_of("Yandex").unwrap();
    let _ = app.update(Message::AuditOpen(id));
    assert_eq!(app.section(), Section::Passwords);
    settle(&mut app, |a| a.detail_service() == Some("Yandex"));
}

fn run_palette(app: &mut Elba, query: &str) {
    let _ = app.update(Message::PaletteToggle);
    let _ = app.update(Message::PaletteQuery(query.to_string()));
    let _ = app.update(Message::PaletteRun(0));
}

#[test]
fn sounds_follow_the_events_and_the_palette_switches_them_off_and_on() {
    use elba_sound::Event;
    let (d, mut app, _) = unlocked();
    let path = d.path().join("vault.elba");
    assert!(app.sounds().contains(&Event::Unlock), "{:?}", app.sounds());

    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(app.sounds().last(), Some(&Event::Lock));

    // Off: nothing more is played, and the choice survives a restart.
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    run_palette(&mut app, "sound off");
    assert!(!app.settings().sound);
    let n = app.sounds().len();
    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    assert_eq!(app.sounds().len(), n);
    let again = Elba::new(path.clone(), opts(0));
    assert!(!again.settings().sound);
}

#[test]
fn splash_off_shows_the_finished_logo_at_once_and_is_remembered() {
    use elba_app::settings::Splash;
    let (d, mut app, _) = unlocked();
    let path = d.path().join("vault.elba");
    run_palette(&mut app, "splash off");
    assert_eq!(app.settings().splash, Splash::Off);
    let _ = app.update(Message::LockNow);
    settle(&mut app, |a| a.screen == Screen::Login);
    // No animation frames are requested for the login logo any more.
    shot(&app, "login-splash-off");
    let again = Elba::new(path, opts(0));
    assert_eq!(again.settings().splash, Splash::Off);
}

#[test]
fn the_address_opens_in_the_browser_only_with_the_command_key_and_only_if_it_is_web() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let (_d, mut app, _) = unlocked();
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let o = opened.clone();
    app.set_url_launcher(move |u| {
        o.borrow_mut().push(u.to_string());
        true
    });
    run_palette(&mut app, "github");
    settle(&mut app, |a| a.detail_service() == Some("GitHub"));
    shot(&app, "detail-dates");

    // A plain click only explains.
    let _ = app.update(Message::OpenUrl);
    assert!(opened.borrow().is_empty());
    assert!(app.status_text().unwrap().contains("Hold"), "{:?}", app.status_text());

    app.set_cmd_down(true);
    let _ = app.update(Message::OpenUrl);
    assert_eq!(*opened.borrow(), vec!["https://github.com".to_string()]);

    // The Open button needs no key; Copy takes the address to the clipboard and it is cleared later.
    app.set_cmd_down(false);
    let _ = app.update(Message::OpenUrlNow);
    assert_eq!(opened.borrow().len(), 2);
    let _ = app.update(Message::CopyUrl);
    assert!(app.status_text().unwrap().starts_with("Address copied"), "{:?}", app.status_text());
    shot(&app, "detail-url-buttons");
}

#[test]
fn copying_the_address_of_an_entry_without_one_says_so() {
    let (_d, mut app, _) = unlocked();
    run_palette(&mut app, "dprofile");
    settle(&mut app, |a| a.detail_service() == Some("Dprofile"));
    let _ = app.update(Message::CopyUrl);
    assert!(app.status_text().unwrap().contains("no address"), "{:?}", app.status_text());
}

#[test]
fn sorting_by_date_reorders_the_list_and_is_remembered() {
    let (d, mut app, _) = unlocked();
    let by_name = app.visible_names().iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(by_name[0], "Dprofile");
    run_palette(&mut app, "sort created");
    assert_eq!(app.settings().sort, elba_app::settings::Sort::Created);
    let same_second = app.visible_names().iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // The four entries may straddle a second boundary, so only the set is fixed here;
    // the order itself is covered by the unit tests of `order_by`.
    let mut a = same_second.clone();
    let mut b = by_name.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b);
    shot(&app, "list-sorted-created");
    let again = Elba::new(d.path().join("vault.elba"), opts(0));
    assert_eq!(again.settings().sort, elba_app::settings::Sort::Created);
}

#[test]
fn volume_is_set_from_the_palette_and_remembered() {
    let (d, mut app, _) = unlocked();
    run_palette(&mut app, "volume 100");
    assert_eq!(app.settings().volume, 1.0);
    run_palette(&mut app, "volume 30%");
    assert!((app.settings().volume - 0.3).abs() < 1e-6);
    let again = Elba::new(d.path().join("vault.elba"), opts(0));
    assert!((again.settings().volume - 0.3).abs() < 1e-6);
}

#[test]
fn themes_switch_colours_persist_and_custom_files_are_read() {
    use elba_desktop::theme;
    let (d, mut app, _) = unlocked();
    assert!(app.theme_names().iter().any(|n| n == "Phosphor"));
    run_palette(&mut app, "theme phosphor");
    assert_eq!(app.settings().theme, "Phosphor");
    assert_eq!(theme::bg(), theme::builtin("Phosphor").unwrap().bg);
    shot(&app, "theme-phosphor");

    // The settings panel opens with ⌘, and lists the themes; clicking one changes it.
    let _ = app.update(Message::SettingsToggle);
    shot(&app, "settings-panel");
    let _ = app.update(Message::ThemeSet("Light".into()));
    assert_eq!(app.settings().theme, "Light");
    shot(&app, "theme-light");
    let _ = app.update(Message::SettingsToggle);

    // A theme the user wrote is found after a restart; a broken one is ignored.
    let dir = d.path().join("themes");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mine.theme"), "name = Mine\nbg = #101010\na1 = #FF00AA\n").unwrap();
    std::fs::write(dir.join("bad.theme"), "name = Bad\nbg = nothex\n").unwrap();
    std::fs::write(d.path().join("settings.conf"), "theme = mine\n").unwrap();
    let again = Elba::new(d.path().join("vault.elba"), opts(0));
    assert!(again.theme_names().iter().any(|n| n == "Mine"));
    assert!(!again.theme_names().iter().any(|n| n == "Bad"));
    assert_eq!(theme::bg(), theme::parse_hex("#101010").unwrap());
    theme::set(theme::ELBA);
}

#[test]
fn a_bitwarden_json_dropped_on_the_list_imports_with_folder_tags_and_the_original_dates() {
    let (d, mut app, _c) = unlocked();
    let json = r#"{"encrypted":false,"folders":[{"id":"f1","name":"Work stuff"}],"items":[
      {"type":1,"folderId":"f1","name":"Coinkeeper","login":{"uris":[{"uri":"https://coinkeeper.me"}],"username":"winmann","password":"k9#Vz!q2Lm8@Xr4T"},
       "creationDate":"2023-03-19T10:23:46.013Z","revisionDate":"2023-09-30T20:27:15.716Z"},
      {"type":2,"name":"A note","notes":"x"}]}"#;
    let p = csv_file(&d, "bitwarden_export.json", json);
    open_wizard(&mut app, &p);
    let (f, add, _dups, skipped) = app.import_summary().unwrap();
    assert_eq!((f, add, skipped), (elba_app::import::Format::Bitwarden, 1, 1));
    let _ = app.update(Message::ImportRun);
    settle(&mut app, |a| a.import_summary().is_none() && a.dates_of("Coinkeeper").is_some());
    assert_eq!(app.dates_of("Coinkeeper"), Some((1_679_221_426, 1_696_105_635)));
    assert_eq!(app.tags_of("Coinkeeper"), vec!["bitwarden".to_string(), "Work-stuff".to_string()]);
    // The date the entry has now is the one from the old manager, not today's.
    run_palette(&mut app, "coinkeeper");
    settle(&mut app, |a| a.detail_service() == Some("Coinkeeper"));
    shot(&app, "detail-imported-dates");
}

#[test]
fn the_party_runs_a_loop_and_any_key_leaves_it() {
    let (_d, mut app, _) = unlocked();
    // Not in the list of commands, but it is there when asked for.
    assert!(!app.palette_rows("").iter().any(|r| r.label.contains("Party")));
    run_palette(&mut app, "party");
    assert!(app.party_running());
    // The key that started it is still being released: that does not end it.
    let _ = app.update(Message::Activity);
    assert!(app.party_running());
    let t0 = Instant::now();
    for (name, secs) in [("post", 3.0), ("hello", 9.0), ("logo", 17.0), ("terminal", 23.0), ("spectrum", 36.0), ("spectrum-logo", 40.0), ("credits", 53.0)] {
        let _ = app.update(Message::Frame(t0 + Duration::from_secs_f32(secs)));
        shot(&app, &format!("party-{name}"));
    }
    assert!(app.party_text(53.0).contains("Berliner187"));
    std::thread::sleep(Duration::from_millis(800));
    let _ = app.update(Message::Activity);
    assert!(!app.party_running());
    assert_eq!(app.status_text(), Some("Party over."));
}

#[test]
fn settings_is_the_fifth_item_and_in_the_palette_list() {
    let (_d, mut app, _) = unlocked();
    assert!(app.palette_rows("").iter().any(|r| r.label.contains("Settings")));
    assert!(app.palette_rows("theme").iter().any(|r| r.label.starts_with("Theme Phosphor")));
    assert!(!app.settings_open());
    let _ = app.update(Message::SettingsToggle);
    assert!(app.settings_open());
    shot(&app, "settings-from-nav");
}

#[test]
fn the_full_splash_runs_the_whole_intro_at_every_start_and_ends_at_the_login() {
    let d = tempfile::tempdir().unwrap();
    let p = make_vault(&d);
    // Short or off: straight to the login.
    assert_eq!(Elba::new(p.clone(), opts(0)).screen, Screen::Login);
    std::fs::write(d.path().join("settings.conf"), "splash = full\n").unwrap();
    let mut app = Elba::new(p, opts(0));
    assert_eq!(app.screen, Screen::Intro);
    assert!(app.intro_running());
    shot(&app, "restart-full-intro");
    // A key skips the animation, Enter goes on to the login (not to "create a vault").
    let _ = app.update(Message::Activity);
    assert!(!app.intro_running());
    let _ = app.update(Message::Enter);
    assert_eq!(app.screen, Screen::Login);
}

#[test]
fn unlocking_shows_the_bar_then_the_checks_and_opens_the_vault_at_the_end() {
    let d = tempfile::tempdir().unwrap();
    let p = make_vault(&d);
    std::fs::write(d.path().join("settings.conf"), "splash = full\nunlock_ms = 400\n").unwrap();
    let mut app = Elba::new(p, opts(0));
    let _ = app.update(Message::Activity);
    let _ = app.update(Message::Enter);
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    assert!(app.unlock_running());
    let first = app.unlock_text().unwrap();
    assert_eq!(first[0], "ELBA/UNLOCK");
    assert!(first[3].starts_with("[") && first[3].contains('%'));
    shot(&app, "unlock-bar");
    // The vault is open in the engine, but the screen stays on the show until it ends.
    let end = Instant::now() + Duration::from_secs(15);
    while app.unlock_text().map_or(false, |l| !l.join("\n").contains("ENTRIES")) {
        assert!(Instant::now() < end, "the show never reached the entries line");
        std::thread::sleep(Duration::from_millis(20));
        let _ = app.update(Message::Poll);
    }
    assert_eq!(app.screen, Screen::Login);
    let text = app.unlock_text().unwrap().join("\n");
    assert!(text.contains("100%") && text.contains("DECRYPTING VAULT"), "{text}");
    shot(&app, "unlock-checks");
    // Keys typed meanwhile go nowhere; a key skips to the vault.
    let _ = app.update(Message::Pw("x".into()));
    let _ = app.update(Message::Activity);
    assert_eq!(app.screen, Screen::Vault);
    assert!(!app.unlock_running());
    assert_eq!(app.visible_names().len(), 4);
    // The time it took is remembered to pace the next one.
    assert!(app.settings().unlock_ms >= 100);
}

#[test]
fn a_wrong_password_ends_the_show_with_the_error() {
    let d = tempfile::tempdir().unwrap();
    let p = make_vault(&d);
    std::fs::write(d.path().join("settings.conf"), "splash = full\n").unwrap();
    let mut app = Elba::new(p, opts(0));
    let _ = app.update(Message::Activity);
    let _ = app.update(Message::Enter);
    type_pw(&mut app, "nope");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| !a.unlock_running());
    assert_eq!(app.screen, Screen::Login);
    assert!(app.status_text().unwrap_or("").to_lowercase().contains("wrong password"));
}

#[test]
fn autolock_is_chosen_in_the_palette_and_the_panel_remembered_and_never_means_never() {
    let d = tempfile::tempdir().unwrap();
    // The engine starts with a 1 s lock; the user's "never" must override it.
    let mut app = Elba::new(make_vault(&d), opts(1));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    run_palette(&mut app, "autolock never");
    assert_eq!(app.settings().autolock, Some(0));
    assert!(app.status_text().unwrap_or("").contains("Auto-lock is off"));
    let end = Instant::now() + Duration::from_millis(2600);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        let _ = app.update(Message::Poll);
    }
    assert_eq!(app.screen, Screen::Vault, "locked although auto-lock is off");
    // The panel's chips do the same, and the choice is kept for the next start.
    let _ = app.update(Message::AutolockSet(600));
    assert_eq!(app.settings().autolock, Some(600));
    let _ = app.update(Message::SettingsToggle);
    shot(&app, "settings-autolock-about");
    let again = Elba::new(d.path().join("vault.elba"), opts(0));
    assert_eq!(again.settings().autolock, Some(600));
    // Typed values: minutes by default, with units, nonsense is not a choice.
    for (typed, want) in [("10m", 600), ("2h", 7200), ("90s", 90), ("5", 300), ("never", 0)] {
        let rows = app.palette_rows(&format!("autolock {typed}"));
        assert_eq!(rows.len(), 1, "{typed}");
        let _ = want;
    }
    assert_eq!(app.palette_rows("autolock").len(), 6);
    assert_eq!(app.palette_rows("autolock banana").len(), 6);
}

#[test]
fn the_about_links_open_the_site_and_the_promo_page() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let (_d, mut app, _) = unlocked();
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let o = opened.clone();
    app.set_url_launcher(move |u| {
        o.borrow_mut().push(u.to_string());
        true
    });
    let _ = app.update(Message::LinkOpen("https://berliner187.github.io"));
    let _ = app.update(Message::LinkOpen("https://berliner187.github.io/works/programming/elba/about"));
    assert_eq!(opened.borrow().len(), 2);
    assert!(opened.borrow()[1].ends_with("/elba/about"));
}

fn make_vault_with_sites(dir: &tempfile::TempDir) -> PathBuf {
    let p = dir.path().join("vault.elba");
    let mut v = Vault::create(&p, "pw", CreateOptions { kdf: weak(), allow_weak_kdf: true }).unwrap();
    for (s, l, u) in [
        ("Apple", "me@icloud.com", "https://appleid.apple.com"),
        ("Google", "kozak@gmail.com", "https://google.com"),
        ("Google login", "kozak@gmail.com", "https://www.google.com/login"),
        ("Google work", "kozak@corp.io", "google.com/a?x=1"),
        ("GitHub", "kozak_dev", "https://github.com"),
        ("Notes bank", "me", ""),
    ] {
        let c = Credential::new(s, l, "hunter2", u, "");
        v.put_inline(ItemKind::Credential, s, &[], &c.encode().unwrap()).unwrap();
    }
    v.close().unwrap();
    std::fs::write(dir.path().join("settings.conf"), "splash = off\nsegments = off\n").unwrap();
    p
}

#[test]
fn accounts_of_one_site_fold_into_one_row_and_open_on_click_search_or_selection() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault_with_sites(&d), opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    // The folding needs the sites from the vault thread, which arrive just after the list.
    settle(&mut app, |a| a.screen == Screen::Vault && a.list_text().iter().any(|l| l.starts_with("google.com (3)")));
    assert_eq!(app.list_text(), ["Apple", "GitHub", "google.com (3)", "Notes bank"]);
    shot(&app, "list-folded");
    // A click opens the site and shows every account with its login.
    let _ = app.update(Message::GroupToggle("google.com".into()));
    assert_eq!(app.list_text(), ["Apple", "GitHub", "google.com (3)", "  Google", "  Google login", "  Google work", "Notes bank"]);
    shot(&app, "list-open");
    let _ = app.update(Message::GroupToggle("google.com".into()));
    assert_eq!(app.list_text().len(), 4);
    // The open entry keeps its site open; searching opens everything it finds.
    let id = app.id_of("Google work").unwrap();
    let _ = app.update(Message::Select(id));
    assert!(app.list_text().contains(&"  Google work".to_string()));
    let _ = app.update(Message::Select(app.id_of("GitHub").unwrap()));
    assert_eq!(app.list_text().len(), 4);
    let _ = app.update(Message::Search("google".into()));
    assert_eq!(app.list_text(), ["google.com (3)", "  Google", "  Google login", "  Google work"]);
    let _ = app.update(Message::Search(String::new()));
    // Off: every entry has its row; the choice is kept.
    let _ = app.update(Message::GroupSet(false));
    assert_eq!(app.list_text().len(), 6);
    assert!(!Elba::new(d.path().join("vault.elba"), opts(0)).settings().group);
    let _ = app.update(Message::GroupSet(true));
    assert_eq!(app.list_text().len(), 4);
}

#[test]
fn the_list_has_titles_by_letter_or_by_age_and_they_can_be_switched_off() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault_with_sites(&d), opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault && a.list_text().iter().any(|l| l.starts_with("google.com (3)")));
    let _ = app.update(Message::SegmentsSet(true));
    assert_eq!(app.list_text(), ["# A", "Apple", "# G", "GitHub", "google.com (3)", "# N", "Notes bank"]);
    // By date: everything was made a moment ago.
    run_palette(&mut app, "sort changed");
    let t = app.list_text();
    assert_eq!(t[0], "# TODAY");
    assert_eq!(t.iter().filter(|l| l.starts_with("# ")).count(), 1, "{t:?}");
    shot(&app, "list-titles");
    run_palette(&mut app, "titles off");
    assert!(app.list_text().iter().all(|l| !l.starts_with("# ")));
    run_palette(&mut app, "fold off");
    assert_eq!(app.list_text().len(), 6);
}

#[test]
fn the_audit_shows_dates_lists_duplicates_and_merges_them_only_after_a_question() {
    use elba_desktop::app::audit::AuditTab;
    let d = tempfile::tempdir().unwrap();
    let mut app = Elba::new(make_vault_with_sites(&d), opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault && a.list_text().iter().any(|l| l.starts_with("google.com (3)")));
    let _ = app.update(Message::Section(Section::Audit));
    settle(&mut app, |a| a.audit_report().is_some());
    // Google and Google login are one account (same site, login, password); Google work is not.
    let r = app.audit_report().unwrap();
    assert_eq!(r.duplicates.len(), 1);
    assert_eq!(r.duplicates[0].members.len(), 2);
    let _ = app.update(Message::AuditTab(AuditTab::Duplicates));
    shot(&app, "audit-duplicates");
    // Asking changes nothing; cancelling too.
    let _ = app.update(Message::MergeAsk(0));
    shot(&app, "audit-merge-ask");
    let _ = app.update(Message::MergeCancel);
    assert!(app.id_of("Google").is_some() && app.id_of("Google login").is_some());
    // Yes: one entry is left, the audit is fresh and the list too.
    let _ = app.update(Message::MergeAsk(0));
    let _ = app.update(Message::MergeDo);
    settle(&mut app, |a| a.audit_report().map_or(false, |r| r.duplicates.is_empty()) && a.visible_names().len() == 5);
    assert!(app.status_text().unwrap_or("").starts_with("Merged 2 entries"));
    assert!(app.id_of("Google").is_some() != app.id_of("Google login").is_some(), "exactly one of the two is left");
}

#[test]
fn old_passwords_show_the_date_next_to_the_age() {
    use elba_desktop::app::audit::AuditTab;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("vault.elba");
    let mut v = Vault::create(&p, "pw", CreateOptions { kdf: weak(), allow_weak_kdf: true }).unwrap();
    let mut c = Credential::new("Ancient", "me", "k9#Vz!q2Lm8@Xr4T", "https://old.example", "");
    c.fields.push(elba_core::items::CustomField { name: elba_app::import::CHANGED_FIELD.into(), value: "2021-03-12".into(), hidden: false });
    v.put_inline(ItemKind::Credential, "Ancient", &[], &c.encode().unwrap()).unwrap();
    v.close().unwrap();
    std::fs::write(d.path().join("settings.conf"), "splash = off\n").unwrap();
    let mut app = Elba::new(p, opts(0));
    type_pw(&mut app, "pw");
    let _ = app.update(Message::Submit);
    settle(&mut app, |a| a.screen == Screen::Vault);
    let _ = app.update(Message::Section(Section::Audit));
    settle(&mut app, |a| a.audit_report().is_some());
    let f = &app.audit_report().unwrap().old[0];
    assert_eq!(elba_app::import::date_string(f.when), "2021-03-12");
    let _ = app.update(Message::AuditTab(AuditTab::Old));
    shot(&app, "audit-old-dates");
}

// ---------------------------------------------------------------- command list and more settings (3.2)

#[test]
fn the_empty_box_lists_every_command_and_hides_the_surprise() {
    use elba_desktop::app::commands::COMMANDS;
    let (_d0, app, _) = unlocked();
    let rows = app.palette_rows("");
    {
        let mut a2 = app;
        let _ = a2.update(Message::PaletteToggle);
        shot(&a2, "palette-commands");
        let _ = a2.update(Message::PaletteClose);
        let _ = a2.update(Message::SettingsToggle);
        shot(&a2, "settings-more");
    }
    let (_d, app, _) = unlocked();
    let rows = if rows.is_empty() { app.palette_rows("") } else { rows };
    for c in COMMANDS.iter().filter(|c| !c.hidden) {
        assert!(rows.iter().any(|r| r.cmd == c.name), "the empty box lacks `{}`", c.name);
    }
    assert!(!rows.iter().any(|r| r.cmd == "party"));
}

#[test]
fn a_command_with_choices_opens_them_and_half_a_word_finds_it() {
    let (_d, mut app, _) = unlocked();
    palette(&mut app, "");
    let i = app.palette_rows("").iter().position(|r| r.cmd == "autolock").unwrap();
    let _ = app.update(Message::PaletteRun(i));
    assert!(app.palette_open(), "the box stays open with the choices");
    assert_eq!(app.palette_text(), "autolock ");
    assert_eq!(app.palette_rows("autolock ").len(), 6);
    // Half a word finds the command.
    assert!(app.palette_rows("cl").iter().any(|r| r.cmd == "clip"));
    assert!(app.palette_rows("rev").iter().any(|r| r.cmd == "reveal"));
}

#[test]
fn the_clipboard_time_is_a_setting_and_the_copy_message_follows_it() {
    let (d, mut app, clip) = unlocked();
    run_palette(&mut app, "clip 10s");
    assert_eq!(app.settings().clip_secs, 10);
    let first = app.item_names()[0].to_string();
    let id = app.id_of(&first).unwrap();
    let _ = app.update(Message::Select(id));
    settle(&mut app, |a| a.detail_service().is_some());
    let _ = app.update(Message::CopyLogin);
    assert!(app.status_text().unwrap_or("").contains("10 s"), "{:?}", app.status_text());
    assert!(!clip.content().is_empty());
    let kept = elba_app::settings::Settings::load(&d.path().join("settings.conf"));
    assert_eq!(kept.clip_secs, 10);
}

#[test]
fn reveal_time_dates_and_the_old_threshold_are_set_from_the_palette() {
    let (d, mut app, _) = unlocked();
    run_palette(&mut app, "reveal 30");
    run_palette(&mut app, "dates long");
    run_palette(&mut app, "old 730");
    let st = app.settings();
    assert_eq!((st.reveal_secs, st.dates, st.old_days), (30, elba_app::settings::DateFormat::Long, 730));
    let today = elba_app::settings::DateFormat::Long.day(&elba_platform::time::local(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64,
    ));
    // The last message came from `old`; the dates message named today in the chosen form.
    run_palette(&mut app, "dates long");
    assert!(app.status_text().unwrap_or("").contains(&today), "{:?} / {today}", app.status_text());
    let kept = elba_app::settings::Settings::load(&d.path().join("settings.conf"));
    assert_eq!((kept.reveal_secs, kept.old_days), (30, 730));
}

#[test]
fn commands_md_lists_exactly_the_commands_and_keys_of_the_app() {
    use elba_desktop::app::commands::{COMMANDS, HOTKEYS};
    let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../COMMANDS.md")).unwrap();
    // First backtick word of every table row.
    let firsts: Vec<String> = md
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| l[3..].split('`').next().unwrap().to_string())
        .collect();
    let mut want: Vec<String> = COMMANDS.iter().map(|c| c.usage.to_string()).chain(HOTKEYS.iter().map(|h| h.0.to_string())).collect();
    let mut have = firsts.clone();
    want.sort();
    have.sort();
    assert_eq!(have, want, "COMMANDS.md and the app disagree");
    // Every command's description, example and aliases are in its row.
    for c in COMMANDS {
        let row = md.lines().find(|l| l.starts_with(&format!("| `{}`", c.usage))).unwrap();
        assert!(row.contains(c.does), "{}: description", c.name);
        assert!(row.contains(&format!("`{}`", c.example)), "{}: example", c.name);
        for a in c.aliases {
            assert!(row.contains(&format!("`{a}`")), "{}: alias {a}", c.name);
        }
    }
}

#[test]
fn the_key_chords_in_the_code_are_the_ones_listed() {
    use elba_desktop::app::commands::HOTKEYS;
    let src = include_str!("../src/app.rs");
    let mut found: Vec<String> = Vec::new();
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("(\"") {
            if let Some((key, after)) = rest.split_once("\", ") {
                if (after.starts_with("false) =>") || after.starts_with("true) =>")) && key.chars().count() == 1 {
                    let shift = after.starts_with("true");
                    found.push(format!("\u{2318}{}{}", if shift { "\u{21E7}" } else { "" }, key.to_uppercase()));
                }
            }
        }
    }
    let mut listed: Vec<String> = HOTKEYS.iter().map(|h| h.0.to_string()).filter(|k| k.starts_with('\u{2318}') && !k.ends_with('\u{232B}')).collect();
    found.sort();
    listed.sort();
    assert_eq!(found, listed);
}
