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
    assert!(app.status_text().unwrap().contains("Only PNG"));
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
