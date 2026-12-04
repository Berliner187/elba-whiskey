use super::*;
use crate::config::Config;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use elba_core::KdfParams;
use ratatui::{backend::TestBackend, Terminal};
use std::time::Duration;

const W: u16 = 110;
const H: u16 = 36;

fn weak() -> Option<KdfParams> {
    Some(KdfParams::new(64, 1, 1))
}

fn new_app(dir: &tempfile::TempDir) -> App {
    let mut app = App::new(dir.path().join("vault.elba"), dir.path().to_path_buf(), Config::default(), weak());
    app.launch_apps = false;
    app
}

fn render(app: &App) -> String {
    let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
    t.draw(|f| app.draw(f)).unwrap();
    let b = t.backend().buffer();
    (0..H).map(|y| (0..W).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

fn press(app: &mut App, c: KeyCode) {
    app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    pump(app);
}

fn typ(app: &mut App, s: &str) {
    for c in s.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn pump(app: &mut App) {
    while app.has_pending() {
        app.run_pending();
    }
}

fn advance(app: &mut App, secs: f32) {
    let mut left = secs;
    while left > 0.0 {
        let d = left.min(0.05);
        app.tick(Duration::from_secs_f32(d));
        left -= d;
    }
}

fn skip_intro(app: &mut App) {
    press(app, KeyCode::Enter); // first key skips to the end
    press(app, KeyCode::Enter); // second proceeds
}

fn created(dir: &tempfile::TempDir) -> App {
    let mut app = new_app(dir);
    skip_intro(&mut app);
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources, "{}", render(&app));
    app
}

fn add(app: &mut App, service: &str, login: &str, pw: &str) {
    typ(app, "a");
    typ(app, service);
    press(app, KeyCode::Enter);
    typ(app, login);
    press(app, KeyCode::Enter);
    typ(app, pw);
    press(app, KeyCode::Enter);
    press(app, KeyCode::Enter);
    press(app, KeyCode::Enter);
}

#[test]
fn first_run_says_hello_then_pauses_then_shows_the_logo_and_four_lines() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    assert_eq!(app.screen, Screen::Intro);
    advance(&mut app, 0.2);
    let early = render(&app);
    assert!(early.contains('\u{b7}'), "ghost dots are visible before the sweep");
    assert!(!early.contains("HH       HH"), "laser has not reached the letters yet");
    // HELLO is drawn and held; ELBA is not there yet.
    advance(&mut app, anim::SWEEP_SECS + 0.3 - 0.2);
    let hello = render(&app);
    assert!(hello.contains("HH       HH") && hello.contains("HHHHHHHHHHH") && hello.contains("LLLLLLLLLLL"), "{hello}");
    assert!(!hello.contains("EEEEEEEEEEEEEE") && !hello.contains("Proceed"));
    // After the pause HELLO is gone and ELBA starts to appear.
    advance(&mut app, anim::HELLO_SECS + 0.2 - (anim::SWEEP_SECS + 0.3));
    let gap = render(&app);
    assert!(!gap.contains("HH       HH") && !gap.contains("OO       OO"), "HELLO is wiped: {gap}");
    assert!(!gap.contains("EEEEEEEEEEEEEE"), "ELBA letters not drawn yet");
    advance(&mut app, anim::SWEEP_SECS);
    let mid = render(&app);
    assert!(mid.contains("EEEEEEEEEEEEEE") && mid.contains("LLLLLLLLLLLLLLL"));
    assert!(!mid.contains("Proceed"));
    advance(&mut app, anim::say_total() + 0.5);
    let end = render(&app);
    let pos: Vec<usize> = anim::SAY.iter().map(|l| end.find(l).unwrap_or_else(|| panic!("missing: {l}\n{end}"))).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "lines out of order");
    assert!(end.contains("ELBA/SAY ~E") && end.contains("Proceed..."));
    assert!(!end.contains("HH       HH"), "HELLO does not come back");
}

#[test]
fn text_is_typed_character_by_character() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    advance(&mut app, anim::HELLO_SECS + anim::SWEEP_SECS + 0.55 + 0.3);
    let r = render(&app);
    assert!(r.contains("Your da") && !r.contains("Your data is kept confidential through Elba."), "{r}");
}

#[test]
fn hello_is_only_for_the_first_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = new_app(&dir);
    advance(&mut first, anim::SWEEP_SECS + 0.3);
    assert!(render(&first).contains("HH       HH"));
    // With a vault on disk the app goes straight to the login: no HELLO, no intro.
    drop(created(&dir));
    let mut app = new_app(&dir);
    advance(&mut app, anim::SWEEP_SECS);
    assert_eq!(app.screen, Screen::Login);
    assert!(!render(&app).contains("HH       HH"));
}

#[test]
fn intro_can_be_skipped_then_enter_goes_to_create() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    advance(&mut app, 0.2);
    press(&mut app, KeyCode::Char(' '));
    assert!(render(&app).contains("The files will be hidden under lock and key."));
    assert_eq!(app.screen, Screen::Intro);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Create);
    assert!(render(&app).contains("ELBA/NEW-VAULT"));
}

#[test]
fn create_validates_then_creates_and_login_works() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    skip_intro(&mut app);
    typ(&mut app, "short");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "short");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("at least 10"));
    assert_eq!(app.screen, Screen::Create);
    app.form.clear();
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "different horse battery");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("do not match"));
    app.form.clear();
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources);
    assert!(dir.path().join("vault.elba").exists());
    assert!(render(&app).contains("Vault created"));

    press(&mut app, KeyCode::Char('r')); // lock
    assert_eq!(app.screen, Screen::Login);
    advance(&mut app, 3.0);
    let login = render(&app);
    assert!(login.contains("WHISKEY UANNAR FOR UNIX") && login.contains("by Berliner187") && login.contains("ELBA/LOGIN ~E"));
    assert!(login.contains("EEEEEEEEEEEEEE") && login.contains(env!("CARGO_PKG_VERSION")));

    typ(&mut app, "wrong password here");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Login);
    assert!(render(&app).contains("Wrong password"));
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources);
}

#[test]
fn password_field_never_shows_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    skip_intro(&mut app);
    typ(&mut app, "ab");
    let short = render(&app).matches('*').count();
    typ(&mut app, "super secret phrase");
    let r = render(&app);
    assert!(!r.contains("super secret"));
    assert_eq!(r.matches('*').count(), short, "the mask must not reveal the length");
    assert_eq!(short, 8);
}

#[test]
fn add_view_reveal_edit_delete() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    add(&mut app, "Dprofile", "kozak_dev", "pa55-w0rd!");
    assert_eq!(app.screen, Screen::View, "{}", render(&app));
    let v = render(&app);
    assert!(v.contains("Dprofile") && v.contains("kozak_dev"));
    assert!(!v.contains("pa55-w0rd!"), "password must be hidden by default");
    press(&mut app, KeyCode::Char('v'));
    assert!(render(&app).contains("pa55-w0rd!"));
    advance(&mut app, REVEAL_SECS + 0.5);
    assert!(!render(&app).contains("pa55-w0rd!"), "auto-hide");

    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::Resources);
    let list = render(&app);
    assert!(list.contains("[1]") && list.contains("Dprofile") && list.contains("[-A]") && list.contains("[-Z]"));
    assert!(list.contains("SELECT RESOURCE BY NUMBER"));

    // generated password when left empty
    add(&mut app, "Generated", "me", "");
    assert_eq!(app.screen, Screen::View);
    assert_eq!(app.view.as_ref().unwrap().cred.password.len(), 20);
    press(&mut app, KeyCode::Esc);

    // numbers are sorted case-insensitively: Dprofile = 1, Generated = 2
    typ(&mut app, "2");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.as_ref().unwrap().cred.service, "Generated");
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.screen, Screen::ConfirmDelete);
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.screen, Screen::View);
    press(&mut app, KeyCode::Char('d'));
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.screen, Screen::Resources);
    assert_eq!(app.items.len(), 1);
}

#[test]
fn dash_prefixed_commands_like_delta() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    typ(&mut app, "-A");
    assert_eq!(app.screen, Screen::Edit);
    press(&mut app, KeyCode::Esc);
    typ(&mut app, "-S");
    assert_eq!(app.screen, Screen::Settings);
    press(&mut app, KeyCode::Esc);
    typ(&mut app, "-N");
    assert_eq!(app.screen, Screen::Notes);
}

#[test]
fn edit_keeps_data_and_renames() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    add(&mut app, "Old", "u", "p4ssw0rd-1");
    press(&mut app, KeyCode::Char('e'));
    assert_eq!(app.screen, Screen::Edit);
    for _ in 0..3 {
        press(&mut app, KeyCode::Backspace);
    }
    typ(&mut app, "New");
    for _ in 0..5 {
        press(&mut app, KeyCode::Enter);
    }
    assert_eq!(app.screen, Screen::View, "{}", render(&app));
    assert_eq!(app.view.as_ref().unwrap().cred.service, "New");
    assert_eq!(app.view.as_ref().unwrap().cred.password, "p4ssw0rd-1");
    assert_eq!(app.items.len(), 1);
    assert_eq!(app.items[0].1, "New");
}

#[test]
fn data_survives_lock_and_unlock() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    add(&mut app, "Keep", "me", "s3cret-value");
    press(&mut app, KeyCode::Esc);
    app.on_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    assert_eq!(app.screen, Screen::Login);
    assert!(app.items.is_empty() && app.view.is_none(), "memory cleared on lock");
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.items.len(), 1);
    typ(&mut app, "1");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.view.as_ref().unwrap().cred.password, "s3cret-value");
}

#[test]
fn change_master_password() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    add(&mut app, "X", "y", "z-password-1");
    press(&mut app, KeyCode::Esc);
    typ(&mut app, "c");
    typ(&mut app, "wrong current pw");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "brand new passphrase");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "brand new passphrase");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("current password is wrong"));
    app.form.fields[0].value.clear();
    app.form.focus = 0;
    typ(&mut app, "correct horse battery");
    for _ in 0..3 {
        press(&mut app, KeyCode::Enter);
    }
    assert_eq!(app.screen, Screen::Resources, "{}", render(&app));
    app.on_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Login, "old password must be rejected");
    typ(&mut app, "brand new passphrase");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources);
    assert_eq!(app.items.len(), 1);
}

#[test]
fn autolock_closes_the_vault_after_inactivity() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    assert!(app.vault.is_some());
    advance(&mut app, 299.0);
    assert_eq!(app.screen, Screen::Resources);
    advance(&mut app, 2.0);
    assert_eq!(app.screen, Screen::Login);
    assert!(app.vault.is_none());
    assert!(render(&app).contains("inactivity"));
    // lock released: another opener can take the file
    assert!(elba_core::Vault::open(&dir.path().join("vault.elba"), "correct horse battery").is_ok());
}

#[test]
fn activity_postpones_autolock() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    for _ in 0..4 {
        advance(&mut app, 200.0);
        press(&mut app, KeyCode::Up);
    }
    assert_eq!(app.screen, Screen::Resources);
}

#[test]
fn erase_requires_phrase_and_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.elba");
    let mut app = created(&dir);
    typ(&mut app, "z");
    assert_eq!(app.screen, Screen::ConfirmErase);
    typ(&mut app, "delete all data");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert!(path.exists() && !app.quit, "wrong phrase must not erase");
    app.form.fields[0].value.clear();
    app.form.fields[1].value.clear();
    app.form.focus = 0;
    typ(&mut app, "DELETE ALL DATA");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "wrong password!!");
    press(&mut app, KeyCode::Enter);
    assert!(path.exists() && !app.quit, "wrong password must not erase");
    app.form.fields[1].value.clear();
    app.form.focus = 1;
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert!(!path.exists());
    assert!(app.quit);
}

#[test]
fn settings_persist_and_apply() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    typ(&mut app, "s");
    typ(&mut app, "2"); // themes
    typ(&mut app, "3"); // Amber
    assert_eq!(app.screen, Screen::Settings);
    assert_eq!(Config::load(dir.path()).theme, "Amber");
    typ(&mut app, "1");
    typ(&mut app, "5"); // Rose accent
    let c = Config::load(dir.path());
    assert!(c.accent.is_some());
    typ(&mut app, "4");
    typ(&mut app, "1"); // auto-lock off
    assert_eq!(Config::load(dir.path()).autolock_secs, 0);
    advance(&mut app, 10_000.0);
    assert_eq!(app.screen, Screen::Settings, "auto-lock is off now");
}

#[test]
fn self_check_screen_lists_passing_tests() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    typ(&mut app, "u");
    let r = render(&app);
    assert!(r.contains("CHECK MODULES") && r.contains("argon2id.kat") && r.contains("blake3.kat"));
    assert_eq!(r.matches("[  OK  ]").count(), 5, "{r}");
    assert!(!r.contains("FAIL"));
}

#[test]
fn tiny_terminal_is_handled() {
    let dir = tempfile::tempdir().unwrap();
    let app = new_app(&dir);
    let mut t = Terminal::new(TestBackend::new(40, 10)).unwrap();
    t.draw(|f| app.draw(f)).unwrap();
}

#[test]
fn ctrl_c_quits_and_releases_the_vault() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit && app.vault.is_none());
}

#[test]
fn works_without_truecolor() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = new_app(&dir);
    app.th.truecolor = false;
    advance(&mut app, 4.0);
    let r = render(&app);
    assert!(r.contains("EEEEEEEEEEEEEE"));
}

// ---------------------------------------------------------------------- notes

fn ctrl(app: &mut App, c: char) {
    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    pump(app);
}

fn open_notes(app: &mut App) {
    typ(app, "n");
    assert_eq!(app.screen, Screen::Notes, "{}", render(app));
}

fn new_note(app: &mut App, title: &str, body: &[&str]) {
    typ(app, "a");
    typ(app, title);
    press(app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::NoteEditor, "{}", render(app));
    for (i, line) in body.iter().enumerate() {
        if i > 0 {
            press(app, KeyCode::Enter);
        }
        typ(app, line);
    }
}

#[test]
fn note_create_save_leave_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Ideas", &["# Plan", "first line"]);
    assert!(render(&app).contains("ELBA/NOTES/IDEAS *") && render(&app).contains("modified"));
    ctrl(&mut app, 's');
    assert!(render(&app).contains("Saved.") && render(&app).contains("saved"));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::Notes);
    let list = render(&app);
    assert!(list.contains("[1]") && list.contains("Ideas"));
    typ(&mut app, "1");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::NoteEditor);
    let ed = render(&app);
    assert!(ed.contains("# Plan") && ed.contains("first line"));
    assert_eq!(&*app.editor.borrow().as_ref().unwrap().text(), "# Plan\nfirst line");
}

#[test]
fn formatting_hotkeys_and_preview() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Fmt", &["hello"]);
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'b');
    assert_eq!(&*app.editor.borrow().as_ref().unwrap().text(), "**hello**");
    ctrl(&mut app, 'z');
    assert_eq!(&*app.editor.borrow().as_ref().unwrap().text(), "hello");
    ctrl(&mut app, 'y');
    ctrl(&mut app, 'p');
    let pv = render(&app);
    assert!(pv.contains("PREVIEW") && pv.contains("hello") && !pv.contains("**"), "{pv}");
    press(&mut app, KeyCode::Esc);
    assert!(!render(&app).contains("PREVIEW"));
    assert_eq!(app.screen, Screen::NoteEditor);
}

#[test]
fn leaving_with_unsaved_changes_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Draft", &["work in progress"]);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::NoteLeave);
    assert!(render(&app).contains("unsaved changes"));
    press(&mut app, KeyCode::Esc); // keep editing
    assert_eq!(app.screen, Screen::NoteEditor);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('n')); // discard
    assert_eq!(app.screen, Screen::Notes);
    assert!(app.notes.is_empty(), "discarded new note must not exist");
    new_note(&mut app, "Kept", &["saved via prompt"]);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.screen, Screen::Notes);
    assert_eq!(app.notes.len(), 1);
}

#[test]
fn locking_autosaves_unsaved_note() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Auto", &["do not lose me"]);
    ctrl(&mut app, 'l');
    assert_eq!(app.screen, Screen::Login);
    assert!(app.editor.borrow().is_none(), "editor memory is dropped on lock");
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    open_notes(&mut app);
    typ(&mut app, "1");
    press(&mut app, KeyCode::Enter);
    assert_eq!(&*app.editor.borrow().as_ref().unwrap().text(), "do not lose me");
}

#[test]
fn autolock_also_saves_the_note() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Idle", &["typed then walked away"]);
    advance(&mut app, 301.0);
    assert_eq!(app.screen, Screen::Login);
    let v = elba_core::Vault::open(&dir.path().join("vault.elba"), "correct horse battery").unwrap();
    let info = v.list().into_iter().find(|i| i.name == "Idle").expect("note saved");
    assert_eq!(&v.get_inline(info.id).unwrap()[..], b"typed then walked away");
}

#[test]
fn paste_goes_to_editor_and_password_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Paste", &["a"]);
    app.on_paste("line1\r\nline2\x07".to_string());
    assert_eq!(&*app.editor.borrow().as_ref().unwrap().text(), "aline1\nline2");
    ctrl(&mut app, 's');
    press(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'l');
    app.on_paste("correct horse battery\n".to_string());
    assert_eq!(app.form.value(0), "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources);
}

#[test]
fn ctrl_c_in_the_editor_copies_instead_of_quitting() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "Keep", &["important"]);
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'c');
    assert!(!app.quit && app.screen == Screen::NoteEditor);
    assert!(app.vault.is_some());
}

#[test]
fn notes_search_rename_delete() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    for (t, b) in [("Alpha", "contains the needle here"), ("Beta", "nothing"), ("Gamma", "another NEEDLE")] {
        new_note(&mut app, t, &[b]);
        ctrl(&mut app, 's');
        press(&mut app, KeyCode::Esc);
    }
    assert_eq!(app.notes.len(), 3);
    typ(&mut app, "/");
    typ(&mut app, "needle");
    press(&mut app, KeyCode::Enter);
    let r = render(&app);
    assert!(r.contains("2 match") && r.contains("Alpha") && r.contains("Gamma") && !r.contains("Beta"), "{r}");
    press(&mut app, KeyCode::Esc);
    assert!(render(&app).contains("Beta"));

    typ(&mut app, "r"); // rename first (Alpha)
    for _ in 0..5 {
        press(&mut app, KeyCode::Backspace);
    }
    typ(&mut app, "Zulu");
    press(&mut app, KeyCode::Enter);
    assert!(app.notes.iter().any(|n| n.1 == "Zulu") && !app.notes.iter().any(|n| n.1 == "Alpha"));

    typ(&mut app, "d");
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.notes.len(), 3);
    typ(&mut app, "d");
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(app.notes.len(), 2);
}

#[test]
fn find_inside_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    new_note(&mut app, "F", &["alpha beta", "gamma beta"]);
    ctrl(&mut app, 'f');
    typ(&mut app, "beta");
    press(&mut app, KeyCode::Enter);
    assert!(app.editor.borrow().as_ref().unwrap().has_selection());
    assert_eq!(app.editor.borrow().as_ref().unwrap().cy, 0);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.editor.borrow().as_ref().unwrap().cy, 1);
    press(&mut app, KeyCode::Esc);
    assert!(!app.find_open);
}

#[test]
fn large_note_edits_and_renders_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_notes(&mut app);
    let big: String = (0..8000).map(|i| format!("line {i} with some **bold** words to wrap around the screen width\n")).collect();
    typ(&mut app, "a");
    typ(&mut app, "Big");
    press(&mut app, KeyCode::Enter);
    app.on_paste(big);
    let t = std::time::Instant::now();
    for _ in 0..40 {
        press(&mut app, KeyCode::PageUp);
        let _ = render(&app);
    }
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    ctrl(&mut app, 's');
    assert!(render(&app).contains("Saved."));
}

// ---------------------------------------------------------------------- files

fn wait_job(app: &mut App) {
    for _ in 0..1500 {
        app.tick(Duration::from_millis(20));
        if app.job.is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("job did not finish");
}

fn open_files(app: &mut App) {
    typ(app, "f");
    assert_eq!(app.screen, Screen::Files, "{}", render(app));
}

fn import(app: &mut App, path: &std::path::Path, remove: bool) {
    typ(app, "i");
    typ(app, &format!("'{}'", path.display()));
    press(app, KeyCode::Enter);
    typ(app, if remove { "y" } else { "n" });
    press(app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Job, "{}", render(app));
    wait_job(app);
}

fn export_to(app: &mut App, dest: &std::path::Path) {
    typ(app, "e");
    assert_eq!(app.screen, Screen::FileExport);
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    typ(app, &dest.display().to_string());
    press(app, KeyCode::Enter);
    wait_job(app);
}

fn blob(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

#[test]
fn encrypt_and_decrypt_a_file_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("my report.pdf");
    std::fs::write(&src, blob(300_000, 1)).unwrap();
    open_files(&mut app);
    import(&mut app, &src, false);
    assert_eq!(app.screen, Screen::Files);
    assert!(render(&app).contains("my report.pdf") && render(&app).contains("Encrypted"));
    assert!(src.exists(), "original is kept unless asked");

    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    export_to(&mut app, &out);
    assert_eq!(std::fs::read(out.join("my report.pdf")).unwrap(), blob(300_000, 1));
    export_to(&mut app, &out);
    assert_eq!(std::fs::read(out.join("my report (1).pdf")).unwrap(), blob(300_000, 1));
    assert_eq!(std::fs::read(&src).unwrap(), blob(300_000, 1), "source untouched");
}

#[test]
fn remove_original_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("secret.txt");
    std::fs::write(&src, b"top secret").unwrap();
    open_files(&mut app);
    import(&mut app, &src, true);
    assert!(!src.exists());
    assert_eq!(app.files.len(), 1);
}

#[test]
fn folders_roundtrip_through_the_ui() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("project");
    std::fs::create_dir_all(src.join("a/b")).unwrap();
    std::fs::write(src.join("top.txt"), b"hello").unwrap();
    std::fs::write(src.join("a/b/data.bin"), blob(150_000, 3)).unwrap();
    open_files(&mut app);
    import(&mut app, &src, false);
    assert!(render(&app).contains("project/") && render(&app).contains("folder"));
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    export_to(&mut app, &out);
    assert_eq!(std::fs::read(out.join("project/top.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(out.join("project/a/b/data.bin")).unwrap(), blob(150_000, 3));
}

#[cfg(unix)]
#[test]
fn bad_import_paths_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    open_files(&mut app);
    typ(&mut app, "i");
    typ(&mut app, "/definitely/not/here");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "n");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("does not exist") && app.screen == Screen::FileImport);
    app.form.clear();
    let target = dir.path().join("real.txt");
    std::fs::write(&target, b"x").unwrap();
    let link = dir.path().join("link.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    typ(&mut app, &link.display().to_string());
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "n");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("Symbolic links"), "{}", render(&app));
    assert!(app.files.is_empty());
}

fn sparse(path: &std::path::Path, mib: u64) {
    let f = std::fs::File::create(path).unwrap();
    f.set_len(mib * 1024 * 1024).unwrap();
}

#[test]
fn cancelling_leaves_the_vault_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("huge.bin");
    sparse(&src, 600);
    open_files(&mut app);
    typ(&mut app, "i");
    typ(&mut app, &src.display().to_string());
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "n");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Job);
    press(&mut app, KeyCode::Esc);
    wait_job(&mut app);
    assert!(render(&app).contains("Cancelled"), "{}", render(&app));
    assert!(app.files.is_empty());
    assert_eq!(app.screen, Screen::Files);
    assert!(app.vault.is_some());
}

#[test]
fn animation_is_decorative_shows_real_progress_and_can_be_switched_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("big.bin");
    sparse(&src, 800);
    open_files(&mut app);
    for anim in [true, false] {
        app.cfg.crypto_anim = anim;
        typ(&mut app, "i");
        typ(&mut app, &src.display().to_string());
        press(&mut app, KeyCode::Enter);
        typ(&mut app, "n");
        press(&mut app, KeyCode::Enter);
        for _ in 0..8 {
            app.tick(Duration::from_millis(60));
            std::thread::sleep(Duration::from_millis(30));
        }
        let r = render(&app);
        assert!(r.contains("ENCRYPTING") && r.contains("XChaCha20-Poly1305") && r.contains("big.bin"), "{r}");
        assert!(r.contains('%') && r.contains("MiB"), "real progress numbers");
        assert_eq!(r.contains("0x0"), anim, "hex rows only with animation on\n{r}");
        assert_eq!(r.contains("decorative"), anim);
        press(&mut app, KeyCode::Esc);
        wait_job(&mut app);
    }
}

#[cfg(target_os = "linux")]
mod sessions {
    use super::*;

    fn session_for(dir: &tempfile::TempDir, content: &[u8]) -> (App, std::path::PathBuf) {
        let mut app = created(dir);
        let src = dir.path().join("doc.txt");
        std::fs::write(&src, content).unwrap();
        open_files(&mut app);
        import(&mut app, &src, false);
        typ(&mut app, "o");
        assert_eq!(app.screen, Screen::Job);
        wait_job(&mut app);
        assert_eq!(app.screen, Screen::Session, "{}", render(&app));
        let p = app.session.as_ref().unwrap().open.path.clone();
        (app, p)
    }

    fn vault_content(dir: &tempfile::TempDir, app: &App) -> Vec<u8> {
        let _ = dir;
        let id = app.files[0].id;
        let mut out = Vec::new();
        app.vault.as_ref().unwrap().read_file(id, &mut out).unwrap();
        out
    }

    #[test]
    fn open_edit_save_keep_then_close() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, p) = session_for(&dir, b"original");
        assert!(p.starts_with("/dev/shm") || p.starts_with("/run"));
        assert!(render(&app).contains("RAM") && render(&app).contains("wiped"));
        assert_eq!(std::fs::read(&p).unwrap(), b"original");
        std::fs::write(&p, b"edited once").unwrap();
        typ(&mut app, "w");
        wait_job(&mut app);
        assert_eq!(app.screen, Screen::Session);
        assert_eq!(vault_content(&dir, &app), b"edited once");
        std::fs::write(&p, b"edited twice").unwrap();
        typ(&mut app, "s");
        wait_job(&mut app);
        assert_eq!(app.screen, Screen::Files);
        assert!(!p.exists(), "RAM copy removed");
        assert!(app.session.is_none());
        assert_eq!(vault_content(&dir, &app), b"edited twice");
    }

    #[test]
    fn discard_drops_changes_and_wipes() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, p) = session_for(&dir, b"keep me");
        std::fs::write(&p, b"unwanted").unwrap();
        typ(&mut app, "x");
        assert_eq!(app.screen, Screen::Files);
        assert!(!p.exists());
        assert_eq!(vault_content(&dir, &app), b"keep me");
    }

    #[test]
    fn locking_saves_edits_and_wipes_the_ram_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, p) = session_for(&dir, b"before lock");
        std::fs::write(&p, b"saved on lock").unwrap();
        ctrl(&mut app, 'l');
        assert_eq!(app.screen, Screen::Login);
        assert!(!p.exists() && app.session.is_none());
        typ(&mut app, "correct horse battery");
        press(&mut app, KeyCode::Enter);
        open_files(&mut app);
        assert_eq!(vault_content(&dir, &app), b"saved on lock");
    }

    #[test]
    fn autolock_while_session_open_also_saves() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, p) = session_for(&dir, b"v1");
        std::fs::write(&p, b"v2 edited externally").unwrap();
        advance(&mut app, 400.0);
        assert_eq!(app.screen, Screen::Login);
        assert!(!p.exists());
        let v = elba_core::Vault::open(&dir.path().join("vault.elba"), "correct horse battery").unwrap();
        let info = v.list().into_iter().find(|i| i.name == "doc.txt").unwrap();
        let mut out = Vec::new();
        v.read_file(info.id, &mut out).unwrap();
        assert_eq!(out, b"v2 edited externally");
    }
}

#[test]
fn deleting_a_file_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    let src = dir.path().join("x.bin");
    std::fs::write(&src, b"x").unwrap();
    open_files(&mut app);
    import(&mut app, &src, false);
    typ(&mut app, "d");
    assert_eq!(app.screen, Screen::FileDelete);
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.files.len(), 1);
    typ(&mut app, "d");
    press(&mut app, KeyCode::Char('y'));
    assert!(app.files.is_empty());
}

#[test]
fn animation_toggle_and_recalibration_in_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    typ(&mut app, "s");
    assert!(render(&app).contains("Encryption animation, decorative (on)"));
    typ(&mut app, "6");
    assert!(!Config::load(dir.path()).crypto_anim);
    assert!(render(&app).contains("decorative (off)"));
    typ(&mut app, "7");
    assert_eq!(app.screen, Screen::Recalibrate);
    typ(&mut app, "wrong password!!");
    press(&mut app, KeyCode::Enter);
    assert!(render(&app).contains("Wrong password") && app.screen == Screen::Recalibrate);
    app.form.clear();
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Settings);
    assert!(render(&app).contains("Re-wrapped"));
    ctrl(&mut app, 'l');
    typ(&mut app, "correct horse battery");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Resources, "same password still unlocks after re-wrap");
}

const V1_VAULT: &[u8] = include_bytes!("../../../elba-core/tests/fixtures/v1.elba");

#[test]
fn old_format_vault_asks_before_upgrading_then_opens() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vault.elba"), V1_VAULT).unwrap();
    let mut app = new_app(&dir);
    skip_intro(&mut app);
    assert_eq!(app.screen, Screen::Login);

    typ(&mut app, "pw");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.screen, Screen::Migrate);
    let r = render(&app);
    assert!(r.contains("format 1") && r.contains("vault.elba.v1.bak"), "{r}");
    assert_eq!(std::fs::read(dir.path().join("vault.elba")).unwrap(), V1_VAULT, "nothing changes before Y");

    typ(&mut app, "n");
    assert_eq!(app.screen, Screen::Login);
    assert!(app.migrate_pw.is_none());

    typ(&mut app, "pw");
    press(&mut app, KeyCode::Enter);
    typ(&mut app, "y");
    assert_eq!(app.screen, Screen::Resources, "{}", render(&app));
    assert!(render(&app).contains("Dprofile"));
    assert_eq!(std::fs::read(dir.path().join("vault.elba.v1.bak")).unwrap(), V1_VAULT);
}

#[test]
fn editing_an_entry_keeps_totp_fields_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = created(&dir);
    add(&mut app, "GitHub", "me", "pw-one");
    let id = app.items[0].0;
    // data the terminal screen cannot show, written as the desktop app would
    {
        let v = app.vault.as_mut().unwrap();
        let mut c = v.get_credential(id).unwrap();
        c.totp = Some(elba_core::items::Totp { secret: vec![1, 2, 3], digits: 6, period: 30, algorithm: 0 });
        c.fields.push(elba_core::items::CustomField { name: "pin".into(), value: "1234".into(), hidden: true });
        c.favorite = true;
        v.set_inline(id, &c.encode().unwrap()).unwrap();
    }
    app.open_view(id);
    app.start_edit(Some(id));
    app.form.fields[2].value.clear();
    for ch in "pw-two".chars() {
        app.form.fields[2].value.push(ch);
    }
    app.save_entry();
    let c = app.vault.as_ref().unwrap().get_credential(id).unwrap();
    assert_eq!(c.password, "pw-two");
    assert_eq!(c.history.len(), 1);
    assert_eq!(c.history[0].password, "pw-one");
    assert!(c.totp.is_some() && c.favorite);
    assert_eq!(c.fields[0].value, "1234");
}
