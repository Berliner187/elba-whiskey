use crate::anim;
use crate::editor::Editor;
use crate::markdown;
use crate::clip;
use crate::config::Config;
use crate::form::{Field, Form, FormEvent};
use crate::gen;
use crate::theme::{self, Palette, ThemeCtx};
use crate::util;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use elba_core::items::Credential;
use elba_core::session::{Open, SecureDir};
use elba_core::{Check, CreateOptions, Error, ItemId, ItemKind, KdfParams, Vault};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::path::PathBuf;
use std::time::Duration;
use zeroize::Zeroizing;

pub const CODENAME: &str = "WHISKEY UANNAR";
/// The one version of Elba (the workspace version).
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");
const CLIP_SECS: f32 = 20.0;
const REVEAL_SECS: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Intro,
    Login,
    Create,
    Resources,
    View,
    Edit,
    ChangeMp,
    ConfirmDelete,
    Settings,
    SetAccent,
    SetTheme,
    SetKdf,
    SetLock,
    Check,
    #[allow(dead_code)]
    Placeholder,
    ConfirmErase,
    Migrate,
    Notes,
    NoteEditor,
    NoteTitle,
    NoteSearch,
    NoteDelete,
    NoteLeave,
    Files,
    FileImport,
    FileExport,
    FileDelete,
    Job,
    Session,
    Recalibrate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pending {
    Unlock,
    Create,
    ChangeMp,
    Erase,
    Recalibrate,
    Migrate,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Info,
    Ok,
    Err,
}

struct Status {
    text: String,
    kind: Kind,
    until: f32,
}

struct ViewState {
    id: ItemId,
    cred: Credential,
    revealed_until: Option<f32>,
    regen_armed_until: f32,
}

pub struct App {
    pub quit: bool,
    pub screen: Screen,
    path: PathBuf,
    home: PathBuf,
    cfg: Config,
    th: ThemeCtx,
    form: Form,
    vault: Option<Vault>,
    items: Vec<(ItemId, String)>,
    input: String,
    sel: usize,
    status: Option<Status>,
    now: f32,
    screen_t0: f32,
    last_activity: f32,
    pending: Option<Pending>,
    busy: Option<String>,
    view: Option<ViewState>,
    edit_id: Option<ItemId>,
    clip_clear_at: Option<f32>,
    test_kdf: Option<KdfParams>,
    checks: Vec<Check>,
    placeholder: String,
    menu_sel: usize,
    failed_attempts: u32,
    notes: Vec<(ItemId, String)>,
    note_hits: Option<Vec<(ItemId, String)>>,
    note_sel: usize,
    editor: RefCell<Option<Editor>>,
    note_id: Option<ItemId>,
    note_title: String,
    note_renaming: bool,
    preview: bool,
    preview_scroll: Cell<usize>,
    find_open: bool,
    find_form: Form,
    files: Vec<FileRow>,
    file_sel: usize,
    job: Option<files::Job>,
    session: Option<files::SessionState>,
    file_target: Option<ItemId>,
    pub launch_apps: bool,
    /// Password typed for a vault that needs the format upgrade; kept only while the
    /// confirmation screen is up.
    migrate_pw: Option<Zeroizing<String>>,
}

pub struct FileRow {
    pub id: ItemId,
    pub name: String,
    pub kind: ItemKind,
    pub size: u64,
    pub modified: i64,
}

fn palette(cfg: &Config) -> Palette {
    let mut p = theme::preset(&cfg.theme);
    if let Some(a) = cfg.accent {
        p.a5 = a;
    }
    p
}

fn login_form() -> Form {
    Form::new(vec![Field::new("ELBA/LOGIN ~E", true)])
}

impl App {
    pub fn new(path: PathBuf, home: PathBuf, cfg: Config, test_kdf: Option<KdfParams>) -> App {
        let th = ThemeCtx::new(palette(&cfg), cfg.paint_bg);
        let first_run = !path.exists();
        let mut app = App {
            quit: false,
            screen: if first_run { Screen::Intro } else { Screen::Login },
            path,
            home,
            cfg,
            th,
            form: login_form(),
            vault: None,
            items: Vec::new(),
            input: String::new(),
            sel: 0,
            status: None,
            now: 0.0,
            screen_t0: 0.0,
            last_activity: 0.0,
            pending: None,
            busy: None,
            view: None,
            edit_id: None,
            clip_clear_at: None,
            test_kdf,
            checks: Vec::new(),
            placeholder: String::new(),
            menu_sel: 0,
            failed_attempts: 0,
            notes: Vec::new(),
            note_hits: None,
            note_sel: 0,
            editor: RefCell::new(None),
            note_id: None,
            note_title: String::new(),
            note_renaming: false,
            preview: false,
            preview_scroll: Cell::new(0),
            find_open: false,
            find_form: Form::new(vec![Field::new("Find:", false)]),
            files: Vec::new(),
            file_sel: 0,
            job: None,
            session: None,
            file_target: None,
            migrate_pw: None,
            launch_apps: true,
        };
        if first_run {
            app.form = create_form();
        }
        app
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Wants frequent redraws (animation, blinking, countdowns).
    pub fn animating(&self) -> bool {
        let t = self.now - self.screen_t0;
        self.busy.is_some() || self.screen == Screen::Job || self.screen == Screen::Intro || (self.screen == Screen::Login && t < anim::SWEEP_SECS + 0.5)
    }

    fn go(&mut self, s: Screen) {
        self.screen = s;
        self.screen_t0 = self.now;
        self.menu_sel = 0;
    }

    fn say(&mut self, kind: Kind, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), kind, until: self.now + 6.0 });
    }

    // ------------------------------------------------------------------ time

    pub fn tick(&mut self, dt: Duration) {
        self.now += dt.as_secs_f32();
        self.poll_job(dt.as_secs_f32());
        if let Some(s) = &self.status {
            if self.now > s.until {
                self.status = None;
            }
        }
        if let Some(at) = self.clip_clear_at {
            if self.now >= at {
                clip::clear();
                self.clip_clear_at = None;
            }
        }
        if let Some(v) = &mut self.view {
            if v.revealed_until.map_or(false, |t| self.now >= t) {
                v.revealed_until = None;
            }
        }
        if self.vault.is_some()
            && self.cfg.autolock_secs > 0
            && self.now - self.last_activity > self.cfg.autolock_secs as f32
        {
            self.lock("Locked after inactivity.");
        }
    }

    fn lock(&mut self, msg: &str) {
        let mut msg = msg.to_string();
        if let Some(err) = self.autosave_note() {
            msg = format!("{msg} Note could not be saved: {err}");
        }
        if let Some(err) = self.shutdown_files() {
            msg = format!("{msg} {err}");
        }
        let msg = msg.trim();
        if let Some(v) = self.vault.take() {
            let _ = v.close();
        }
        if self.clip_clear_at.take().is_some() {
            clip::clear();
        }
        self.items.clear();
        self.notes.clear();
        self.files.clear();
        self.note_hits = None;
        *self.editor.get_mut() = None;
        self.note_id = None;
        self.view = None;
        self.input.clear();
        self.edit_id = None;
        self.migrate_pw = None;
        self.form = login_form();
        self.go(Screen::Login);
        if !msg.is_empty() {
            self.say(Kind::Info, msg);
        }
    }

    pub fn shutdown(&mut self) {
        self.lock("");
    }

    // ------------------------------------------------------------------ items

    fn load_items(&mut self) {
        let Some(v) = &self.vault else { return };
        let mut items: Vec<(ItemId, String)> = v
            .list()
            .into_iter()
            .filter(|i| i.kind == ItemKind::Credential)
            .map(|i| (i.id, i.name))
            .collect();
        items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        self.items = items;
        if self.sel >= self.items.len() {
            self.sel = self.items.len().saturating_sub(1);
        }
    }

    fn open_view(&mut self, id: ItemId) {
        let cred = {
            let Some(v) = &self.vault else { return };
            match v.get_credential(id) {
                Ok(c) => c,
                Err(e) => {
                    self.say(Kind::Err, format!("Cannot read entry: {e}"));
                    return;
                }
            }
        };
        self.view = Some(ViewState { id, cred, revealed_until: None, regen_armed_until: 0.0 });
        self.go(Screen::View);
    }

    // ------------------------------------------------------------------ input

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release || self.pending.is_some() {
            return;
        }
        self.last_activity = self.now;
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            match k.code {
                KeyCode::Char('c') if self.screen != Screen::NoteEditor => {
                    self.lock("");
                    self.quit = true;
                    return;
                }
                KeyCode::Char('l') if self.vault.is_some() => {
                    self.lock("Locked.");
                    return;
                }
                _ => {}
            }
        }
        match self.screen {
            Screen::Intro => self.key_intro(k),
            Screen::Login => self.key_login(k),
            Screen::Create => self.key_create(k),
            Screen::Resources => self.key_resources(k),
            Screen::View => self.key_view(k),
            Screen::Edit => self.key_edit(k),
            Screen::ChangeMp => self.key_change_mp(k),
            Screen::ConfirmDelete => self.key_confirm_delete(k),
            Screen::ConfirmErase => self.key_confirm_erase(k),
            Screen::Migrate => self.key_migrate(k),
            Screen::Settings | Screen::SetAccent | Screen::SetTheme | Screen::SetKdf | Screen::SetLock => {
                self.key_menu(k)
            }
            Screen::Files => self.key_files(k),
            Screen::FileImport => self.key_file_import(k),
            Screen::FileExport => self.key_file_export(k),
            Screen::FileDelete => self.key_file_delete(k),
            Screen::Job => self.key_job(k),
            Screen::Session => self.key_session(k),
            Screen::Recalibrate => self.key_recalibrate(k),
            Screen::Notes => self.key_notes(k),
            Screen::NoteEditor => self.key_editor(k),
            Screen::NoteTitle => self.key_note_title(k),
            Screen::NoteSearch => self.key_note_search(k),
            Screen::NoteDelete => self.key_note_delete(k),
            Screen::NoteLeave => self.key_note_leave(k),
            Screen::Check | Screen::Placeholder => {
                if matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('b') | KeyCode::Char('q')) {
                    self.go(Screen::Resources);
                }
            }
        }
    }

    fn key_intro(&mut self, k: KeyEvent) {
        let t = self.now - self.screen_t0;
        let total = elba_app::art::cli_intro_total();
        if t < total {
            self.screen_t0 = self.now - total - 0.01; // skip to the end
        } else if k.code == KeyCode::Enter {
            self.form = create_form();
            self.go(Screen::Create);
        }
    }

    fn key_login(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Submit => {
                if self.form.value(0).is_empty() {
                    self.say(Kind::Err, "Enter your master password.");
                } else {
                    self.busy = Some("Unlocking...".into());
                    self.pending = Some(Pending::Unlock);
                }
            }
            FormEvent::Cancel => self.form.clear(),
            FormEvent::None => {}
        }
    }

    fn key_create(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Submit => {
                let (a, b) = (self.form.value(0).to_string(), self.form.value(1).to_string());
                let a = Zeroizing::new(a);
                let b = Zeroizing::new(b);
                if a.chars().count() < 10 {
                    self.say(Kind::Err, "Use at least 10 characters.");
                } else if *a != *b {
                    self.say(Kind::Err, "The two passwords do not match.");
                    self.form.fields[1].value.clear();
                    self.form.focus = 1;
                } else {
                    self.busy = Some("Calibrating key derivation and creating the vault...".into());
                    self.pending = Some(Pending::Create);
                }
            }
            FormEvent::Cancel => {
                self.form.clear();
                self.quit = true;
            }
            FormEvent::None => {}
        }
    }

    fn target_number(&self) -> Option<usize> {
        if self.input.is_empty() {
            if self.items.is_empty() { None } else { Some(self.sel) }
        } else {
            self.input.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|n| *n < self.items.len())
        }
    }

    fn key_resources(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Up => {
                self.input.clear();
                self.sel = self.sel.saturating_sub(1);
            }
            KeyCode::Down => {
                self.input.clear();
                if self.sel + 1 < self.items.len() {
                    self.sel += 1;
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Esc => self.input.clear(),
            KeyCode::Enter => match self.target_number() {
                Some(n) => {
                    let id = self.items[n].0;
                    self.input.clear();
                    self.sel = n;
                    self.open_view(id);
                }
                None => self.say(Kind::Err, "No such resource."),
            },
            KeyCode::Char('-') => {}
            KeyCode::Char(c) if c.is_ascii_digit() => {
                if self.input.len() < 6 {
                    self.input.push(c);
                }
            }
            KeyCode::Char(c) => match c.to_ascii_uppercase() {
                'A' => self.start_edit(None),
                'D' => match self.target_number() {
                    Some(n) => {
                        self.sel = n;
                        self.input.clear();
                        let id = self.items[n].0;
                        self.open_view(id);
                        self.go(Screen::ConfirmDelete);
                    }
                    None => self.say(Kind::Err, "Select a resource first."),
                },
                'C' => {
                    self.form = Form::new(vec![
                        Field::new("Current master password:", true),
                        Field::new("New master password:", true),
                        Field::new("Repeat new password:", true),
                    ]);
                    self.go(Screen::ChangeMp);
                }
                'F' => self.enter_files(),
                'N' => self.enter_notes(),
                'S' => self.go(Screen::Settings),
                'U' => {
                    self.checks = elba_core::selftest();
                    self.go(Screen::Check);
                }
                'R' => self.lock("Locked."),
                'X' => {
                    self.lock("");
                    self.quit = true;
                }
                'Z' => {
                    self.form = Form::new(vec![
                        Field::new("Type DELETE ALL DATA to confirm:", false),
                        Field::new("Master password:", true),
                    ]);
                    self.go(Screen::ConfirmErase);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn start_edit(&mut self, id: Option<ItemId>) {
        self.edit_id = id;
        self.form = match (id, &self.view) {
            (Some(_), Some(v)) => Form::new(vec![
                Field::with("Service:", false, &v.cred.service),
                Field::with("Login:", false, &v.cred.login),
                Field::with("Password (empty = generate):", true, &v.cred.password),
                Field::with("URL (optional):", false, &v.cred.url),
                Field::with("Notes (optional):", false, &v.cred.notes),
            ]),
            _ => Form::new(vec![
                Field::new("Service:", false),
                Field::new("Login:", false),
                Field::new("Password (empty = generate):", true),
                Field::new("URL (optional):", false),
                Field::new("Notes (optional):", false),
            ]),
        };
        self.go(Screen::Edit);
    }

    fn key_edit(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                if self.edit_id.is_some() { self.go(Screen::View) } else { self.go(Screen::Resources) }
            }
            FormEvent::Submit => self.save_entry(),
            FormEvent::None => {}
        }
    }

    fn save_entry(&mut self) {
        let service = self.form.value(0).trim().to_string();
        if service.is_empty() {
            self.say(Kind::Err, "Service name is required.");
            self.form.focus = 0;
            return;
        }
        let mut password = Zeroizing::new(self.form.value(2).to_string());
        let generated = password.is_empty();
        if generated {
            password = gen::generate(20, gen::Charset::default());
        }
        // Editing keeps what this screen does not show (TOTP, custom fields, history, favorite).
        let mut cred = match (self.edit_id, &self.vault) {
            (Some(id), Some(v)) => match v.get_credential(id) {
                Ok(c) => c,
                Err(e) => {
                    self.say(Kind::Err, format!("Cannot read entry: {e}"));
                    return;
                }
            },
            _ => Credential::default(),
        };
        cred.service = service.clone();
        cred.login = self.form.value(1).to_string();
        if cred.password != password.as_str() && !cred.password.is_empty() {
            cred.history.insert(
                0,
                elba_core::items::HistoryEntry { password: cred.password.clone(), replaced: util::now_secs() },
            );
            cred.history.truncate(elba_core::items::HISTORY_MAX);
        }
        cred.password = password.to_string();
        cred.url = self.form.value(3).trim().to_string();
        cred.notes = self.form.value(4).to_string();
        let bytes = match cred.encode() {
            Ok(b) => b,
            Err(e) => {
                self.say(Kind::Err, e.to_string());
                return;
            }
        };
        let edit_id = self.edit_id;
        let res: Result<ItemId, Error> = match (&mut self.vault, edit_id) {
            (Some(v), Some(id)) => v.set_inline(id, &bytes).and_then(|_| v.rename(id, &service)).map(|_| id),
            (Some(v), None) => v.put_inline(ItemKind::Credential, &service, &[], &bytes),
            (None, _) => Err(Error::Corrupt("vault is locked")),
        };
        match res {
            Ok(id) => {
                self.form.clear();
                self.load_items();
                self.edit_id = None;
                self.open_view(id);
                if generated {
                    self.say(Kind::Ok, "Saved. A new password was generated (press C to copy).");
                } else {
                    self.say(Kind::Ok, "Saved.");
                }
            }
            Err(e) => self.say(Kind::Err, format!("Could not save: {e}")),
        }
    }

    fn key_view(&mut self, k: KeyEvent) {
        let now = self.now;
        let Some(v) = &mut self.view else {
            self.go(Screen::Resources);
            return;
        };
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') | KeyCode::Backspace => {
                self.view = None;
                self.go(Screen::Resources);
            }
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'v' => v.revealed_until = if v.revealed_until.is_some() { None } else { Some(now + REVEAL_SECS) },
                'c' => {
                    let pw = Zeroizing::new(v.cred.password.clone());
                    match clip::copy(&pw) {
                        Ok(()) => {
                            self.clip_clear_at = Some(now + CLIP_SECS);
                            self.say(Kind::Ok, format!("Password copied. Clipboard clears in {CLIP_SECS:.0} s."));
                        }
                        Err(e) => self.say(Kind::Err, e),
                    }
                }
                'l' => {
                    let login = v.cred.login.clone();
                    match clip::copy(&login) {
                        Ok(()) => self.say(Kind::Ok, "Login copied."),
                        Err(e) => self.say(Kind::Err, e),
                    }
                }
                'e' => {
                    let id = v.id;
                    self.start_edit(Some(id));
                }
                'd' => self.go(Screen::ConfirmDelete),
                'g' => {
                    if now < v.regen_armed_until {
                        let id = v.id;
                        v.cred.password = gen::generate(20, gen::Charset::default()).to_string();
                        let bytes = v.cred.encode();
                        v.regen_armed_until = 0.0;
                        let res = match (bytes, &mut self.vault) {
                            (Ok(b), Some(vault)) => vault.set_inline(id, &b),
                            (Err(e), _) => Err(e),
                            (_, None) => Err(Error::Corrupt("vault is locked")),
                        };
                        match res {
                            Ok(()) => self.say(Kind::Ok, "New password saved (press C to copy)."),
                            Err(e) => self.say(Kind::Err, format!("Could not save: {e}")),
                        }
                    } else {
                        v.regen_armed_until = now + 5.0;
                        self.say(Kind::Info, "Press G again within 5 s to REPLACE the saved password.");
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn key_confirm_delete(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                let Some(id) = self.view.as_ref().map(|v| v.id) else {
                    self.go(Screen::Resources);
                    return;
                };
                let res = match &mut self.vault {
                    Some(v) => v.delete(id),
                    None => Err(Error::Corrupt("vault is locked")),
                };
                match res {
                    Ok(()) => {
                        self.view = None;
                        self.load_items();
                        self.go(Screen::Resources);
                        self.say(Kind::Ok, "Removed.");
                    }
                    Err(e) => self.say(Kind::Err, format!("Could not remove: {e}")),
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter => {
                if self.view.is_some() { self.go(Screen::View) } else { self.go(Screen::Resources) }
            }
            _ => {}
        }
    }

    fn key_change_mp(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Resources);
            }
            FormEvent::Submit => {
                let (new, rep) = (self.form.value(1).to_string(), self.form.value(2).to_string());
                if new.chars().count() < 10 {
                    self.say(Kind::Err, "Use at least 10 characters.");
                } else if new != rep {
                    self.say(Kind::Err, "The two passwords do not match.");
                } else {
                    self.busy = Some("Re-wrapping the master key...".into());
                    self.pending = Some(Pending::ChangeMp);
                }
            }
            FormEvent::None => {}
        }
    }

    fn key_confirm_erase(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Resources);
            }
            FormEvent::Submit => {
                if self.form.value(0) != "DELETE ALL DATA" {
                    self.say(Kind::Err, "Confirmation phrase does not match. Nothing was deleted.");
                } else {
                    self.busy = Some("Verifying password...".into());
                    self.pending = Some(Pending::Erase);
                }
            }
            FormEvent::None => {}
        }
    }

    fn key_migrate(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.busy = Some("Upgrading the vault...".into());
                self.pending = Some(Pending::Migrate);
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.migrate_pw = None;
                self.form = login_form();
                self.go(Screen::Login);
            }
            _ => {}
        }
    }

    pub fn on_paste(&mut self, text: String) {
        if self.pending.is_some() || self.busy.is_some() {
            return;
        }
        self.last_activity = self.now;
        if self.screen == Screen::NoteEditor {
            if self.find_open {
                for c in text.chars().filter(|c| !c.is_control()) {
                    self.find_form.fields[0].value.push(c);
                }
            } else if !self.preview {
                if let Some(ed) = self.editor.get_mut() {
                    ed.insert_str(&text);
                }
            }
            return;
        }
        let in_form = matches!(
            self.screen,
            Screen::Login | Screen::Create | Screen::Edit | Screen::ChangeMp | Screen::ConfirmErase | Screen::NoteTitle | Screen::NoteSearch
                | Screen::FileImport | Screen::FileExport | Screen::Recalibrate
        );
        if in_form {
            let f = &mut self.form.fields[self.form.focus];
            for c in text.chars().filter(|c| !c.is_control()) {
                if f.value.chars().count() < 512 {
                    f.value.push(c);
                }
            }
        }
    }

    // ------------------------------------------------------------------ menus

    fn menu_items(&self) -> Vec<String> {
        match self.screen {
            Screen::Settings => vec![
                "Customize Color Accent".into(),
                "Manage Themes".into(),
                format!("KDF Calibration (target {} ms)", self.cfg.kdf_ms),
                format!(
                    "Auto-lock timeout ({})",
                    if self.cfg.autolock_secs == 0 { "off".into() } else { format!("{} min", self.cfg.autolock_secs / 60) }
                ),
                format!("Paint background ({})", if self.cfg.paint_bg { "on" } else { "off" }),
                format!("Encryption animation, decorative ({})", if self.cfg.crypto_anim { "on" } else { "off" }),
                "Apply KDF calibration to this vault now".to_string(),
            ],
            Screen::SetAccent => theme::ACCENTS.iter().map(|(n, _)| n.to_string()).collect(),
            Screen::SetTheme => theme::PRESETS.iter().map(|(n, _)| n.to_string()).collect(),
            Screen::SetKdf => ["500 ms", "700 ms (default)", "1000 ms", "1500 ms"].iter().map(|s| s.to_string()).collect(),
            Screen::SetLock => ["Off", "1 minute", "5 minutes", "15 minutes", "30 minutes"].iter().map(|s| s.to_string()).collect(),
            _ => Vec::new(),
        }
    }

    fn key_menu(&mut self, k: KeyEvent) {
        let n = self.menu_items().len();
        match k.code {
            KeyCode::Esc | KeyCode::Char('b') => {
                if self.screen == Screen::Settings { self.go(Screen::Resources) } else { self.go(Screen::Settings) }
            }
            KeyCode::Up => self.menu_sel = self.menu_sel.saturating_sub(1),
            KeyCode::Down => self.menu_sel = (self.menu_sel + 1).min(n.saturating_sub(1)),
            KeyCode::Enter => self.menu_pick(self.menu_sel),
            KeyCode::Char(c) if c.is_ascii_digit() => {
                let i = (c as usize).wrapping_sub('1' as usize);
                if i < n {
                    self.menu_pick(i);
                }
            }
            _ => {}
        }
    }

    fn menu_pick(&mut self, i: usize) {
        match self.screen {
            Screen::Settings => match i {
                0 => self.go(Screen::SetAccent),
                1 => self.go(Screen::SetTheme),
                2 => self.go(Screen::SetKdf),
                3 => self.go(Screen::SetLock),
                4 => {
                    self.cfg.paint_bg = !self.cfg.paint_bg;
                    self.apply_cfg();
                }
                5 => {
                    self.cfg.crypto_anim = !self.cfg.crypto_anim;
                    self.apply_cfg();
                }
                _ => {
                    self.form = Form::new(vec![Field::new("Master password:", true)]);
                    self.go(Screen::Recalibrate);
                }
            },
            Screen::SetAccent => {
                if let Some((_, rgb)) = theme::ACCENTS.get(i) {
                    self.cfg.accent = Some(*rgb);
                    self.apply_cfg();
                    self.go(Screen::Settings);
                }
            }
            Screen::SetTheme => {
                if let Some((name, _)) = theme::PRESETS.get(i) {
                    self.cfg.theme = name.to_string();
                    self.cfg.accent = None;
                    self.apply_cfg();
                    self.go(Screen::Settings);
                }
            }
            Screen::SetKdf => {
                if let Some(ms) = [500u32, 700, 1000, 1500].get(i) {
                    self.cfg.kdf_ms = *ms;
                    self.apply_cfg();
                    self.go(Screen::Settings);
                    self.say(Kind::Info, "Applies when you create a vault or change the master password.");
                }
            }
            Screen::SetLock => {
                if let Some(s) = [0u32, 60, 300, 900, 1800].get(i) {
                    self.cfg.autolock_secs = *s;
                    self.apply_cfg();
                    self.go(Screen::Settings);
                }
            }
            _ => {}
        }
    }

    fn apply_cfg(&mut self) {
        self.th = ThemeCtx::new(palette(&self.cfg), self.cfg.paint_bg);
        if let Err(e) = self.cfg.save(&self.home) {
            self.say(Kind::Err, format!("Could not save settings: {e}"));
        }
    }

    fn key_recalibrate(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Settings);
            }
            FormEvent::Submit => {
                if self.form.value(0).is_empty() {
                    self.say(Kind::Err, "Enter your master password.");
                } else {
                    self.busy = Some("Calibrating and re-wrapping the master key...".into());
                    self.pending = Some(Pending::Recalibrate);
                }
            }
            FormEvent::None => {}
        }
    }

    // ------------------------------------------------------------------ blocking work

    pub fn run_pending(&mut self) {
        let Some(p) = self.pending.take() else { return };
        self.busy = None;
        match p {
            Pending::Unlock => {
                let pw = Zeroizing::new(self.form.value(0).to_string());
                self.form.clear();
                match Vault::open(&self.path, &pw) {
                    Ok(v) => {
                        self.vault = Some(v);
                        self.failed_attempts = 0;
                        self.load_items();
                        self.sel = 0;
                        self.go(Screen::Resources);
                        self.say(Kind::Ok, "Unlocked.");
                    }
                    Err(Error::WrongPasswordOrCorrupt) => {
                        self.failed_attempts += 1;
                        self.say(Kind::Err, "Wrong password, or this is not a vault file.");
                    }
                    Err(Error::Locked) => self.say(Kind::Err, "The vault is open in another process."),
                    Err(Error::NeedsMigration) => {
                        self.migrate_pw = Some(pw);
                        self.go(Screen::Migrate);
                    }
                    Err(e) => self.say(Kind::Err, e.to_string()),
                }
            }
            Pending::Migrate => {
                let Some(pw) = self.migrate_pw.take() else {
                    self.go(Screen::Login);
                    return;
                };
                match Vault::migrate(&self.path, &pw) {
                    Ok(m) => match Vault::open(&self.path, &pw) {
                        Ok(v) => {
                            self.vault = Some(v);
                            self.failed_attempts = 0;
                            self.load_items();
                            self.sel = 0;
                            self.go(Screen::Resources);
                            let b = m.backup.map(|p| p.display().to_string()).unwrap_or_default();
                            self.say(Kind::Ok, format!("Upgraded to format 2. Old copy: {b}"));
                        }
                        Err(e) => {
                            self.go(Screen::Login);
                            self.say(Kind::Err, format!("Upgraded, but cannot reopen: {e}"));
                        }
                    },
                    Err(e) => {
                        self.go(Screen::Login);
                        self.say(
                            Kind::Err,
                            format!("Upgrade failed: {e}. If a .v1.bak copy exists next to the vault, it is intact."),
                        );
                    }
                }
            }
            Pending::Create => {
                let pw = Zeroizing::new(self.form.value(0).to_string());
                self.form.clear();
                let (kdf, weak) = match self.test_kdf {
                    Some(k) => (k, true),
                    None => (elba_core::calibrate(Duration::from_millis(self.cfg.kdf_ms as u64)), false),
                };
                if let Some(parent) = self.path.parent() {
                    let _ = std::fs::DirBuilder::new().recursive(true).mode_0700().create(parent);
                }
                match Vault::create(&self.path, &pw, CreateOptions { kdf, allow_weak_kdf: weak }) {
                    Ok(v) => {
                        self.vault = Some(v);
                        self.load_items();
                        self.go(Screen::Resources);
                        self.say(
                            Kind::Ok,
                            format!("Vault created. Argon2id: {} MiB x {} x {}.", kdf.m_kib / 1024, kdf.t, kdf.p),
                        );
                    }
                    Err(e) => {
                        self.form = create_form();
                        self.say(Kind::Err, format!("Could not create the vault: {e}"));
                    }
                }
            }
            Pending::ChangeMp => {
                let (old, new) = (
                    Zeroizing::new(self.form.value(0).to_string()),
                    Zeroizing::new(self.form.value(1).to_string()),
                );
                let (kdf, weak) = match self.test_kdf {
                    Some(k) => (k, true),
                    None => (elba_core::calibrate(Duration::from_millis(self.cfg.kdf_ms as u64)), false),
                };
                let res = match &mut self.vault {
                    Some(v) => v.change_password(&old, &new, kdf, weak),
                    None => Err(Error::Corrupt("vault is locked")),
                };
                match res {
                    Ok(()) => {
                        self.form.clear();
                        self.go(Screen::Resources);
                        self.say(Kind::Ok, "Master password changed.");
                    }
                    Err(Error::WrongPasswordOrCorrupt) => {
                        self.form.fields[0].value.clear();
                        self.form.focus = 0;
                        self.say(Kind::Err, "The current password is wrong.");
                    }
                    Err(e) => self.say(Kind::Err, format!("Could not change the password: {e}")),
                }
            }
            Pending::Recalibrate => {
                let pw = Zeroizing::new(self.form.value(0).to_string());
                let (kdf, weak) = match self.test_kdf {
                    Some(k) => (k, true),
                    None => (elba_core::calibrate(Duration::from_millis(self.cfg.kdf_ms as u64)), false),
                };
                let res = match &mut self.vault {
                    Some(v) => v.change_password(&pw, &pw, kdf, weak),
                    None => Err(Error::Corrupt("vault is locked")),
                };
                match res {
                    Ok(()) => {
                        self.form.clear();
                        self.go(Screen::Settings);
                        self.say(Kind::Ok, format!("Re-wrapped: Argon2id {} MiB x {} x {}.", kdf.m_kib / 1024, kdf.t, kdf.p));
                    }
                    Err(Error::WrongPasswordOrCorrupt) => {
                        self.form.clear();
                        self.say(Kind::Err, "Wrong password. Nothing was changed.");
                    }
                    Err(e) => self.say(Kind::Err, format!("Could not re-wrap: {e}")),
                }
            }
            Pending::Erase => {
                let pw = Zeroizing::new(self.form.value(1).to_string());
                let verified = self.vault.as_ref().map(|v| v.verify_password(&pw).is_ok()).unwrap_or(false);
                if !verified {
                    self.form.fields[1].value.clear();
                    self.form.focus = 1;
                    self.say(Kind::Err, "Wrong password. Nothing was deleted.");
                    return;
                }
                self.form.clear();
                let v = self.vault.take();
                if self.clip_clear_at.take().is_some() {
                    clip::clear();
                }
                match v.map(|v| v.erase(&self.path)) {
                    Some(Ok(())) => {
                        self.items.clear();
                        self.view = None;
                        self.form = create_form();
                        self.go(Screen::Login);
                        self.quit = true;
                    }
                    Some(Err(e)) => self.say(Kind::Err, format!("Erase failed: {e}")),
                    None => {}
                }
            }
        }
    }

    // ------------------------------------------------------------------ drawing

    pub fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let bg = if self.th.paint_bg {
            Style::default().bg(self.th.c(self.th.pal.bg)).fg(self.th.c(self.th.pal.a1))
        } else {
            Style::default()
        };
        f.render_widget(Block::default().style(bg), area);
        if area.width < 60 || area.height < 22 {
            let msg = Paragraph::new(vec![
                Line::from(Span::styled("Terminal too small", self.th.err())),
                Line::from(Span::styled("Need at least 60 x 22", self.th.a3())),
            ])
            .alignment(Alignment::Center);
            f.render_widget(msg, Rect::new(area.x, area.y + area.height / 2, area.width, 2.min(area.height)));
            return;
        }
        let body = Rect::new(area.x, area.y, area.width, area.height - 1);
        if let Some(b) = &self.busy {
            self.draw_busy(f, body, b);
        } else {
            match self.screen {
                Screen::Intro => self.draw_intro(f, body),
                Screen::Login => self.draw_login(f, body),
                Screen::Create => self.draw_create(f, body),
                Screen::Resources => self.draw_resources(f, body),
                Screen::View => self.draw_view(f, body),
                Screen::Edit => self.draw_form_screen(
                    f,
                    body,
                    if self.edit_id.is_some() { "ELBA/EDIT" } else { "ELBA/ADD" },
                    vec![],
                ),
                Screen::ChangeMp => self.draw_form_screen(f, body, "ELBA/MASTER-PASSWORD", self.strength_lines(2)),
                Screen::ConfirmDelete => self.draw_confirm_delete(f, body),
                Screen::Migrate => self.draw_migrate(f, body),
                Screen::ConfirmErase => self.draw_form_screen(
                    f,
                    body,
                    "ELBA/REMOVE-ALL-DATA",
                    vec![
                        Line::from(Span::styled(" This destroys the vault file and every secret in it.", self.th.err())),
                        Line::from(Span::styled(" Without the file there is no way back. Copies you made are not affected.", self.th.a3())),
                        Line::from(""),
                    ],
                ),
                Screen::Settings | Screen::SetAccent | Screen::SetTheme | Screen::SetKdf | Screen::SetLock => {
                    self.draw_menu(f, body)
                }
                Screen::Files => self.draw_files(f, body),
                Screen::FileImport => self.draw_form_screen(
                    f,
                    body,
                    "ELBA/FILES/ENCRYPT",
                    vec![
                        Line::from(Span::styled(" Drag a file or folder into this window, or type its path.", self.th.a3())),
                        Line::from(Span::styled(" It is encrypted into the vault. Symlinks are skipped.", self.th.a3())),
                        Line::from(""),
                    ],
                ),
                Screen::FileExport => self.draw_form_screen(
                    f,
                    body,
                    "ELBA/FILES/DECRYPT",
                    vec![
                        Line::from(Span::styled(" The decrypted copy is written to this folder as plain data.", self.th.a3())),
                        Line::from(Span::styled(" Existing files are never overwritten.", self.th.a3())),
                        Line::from(""),
                    ],
                ),
                Screen::FileDelete => self.draw_file_delete(f, body),
                Screen::Job => self.draw_job(f, body),
                Screen::Session => self.draw_session(f, body),
                Screen::Recalibrate => self.draw_form_screen(
                    f,
                    body,
                    "ELBA/SETTINGS/KDF",
                    vec![
                        Line::from(Span::styled(format!(" Re-wraps the master key with new Argon2id parameters (target {} ms).", self.cfg.kdf_ms), self.th.a3())),
                        Line::from(Span::styled(" Your password stays the same. Takes a few seconds.", self.th.a3())),
                        Line::from(""),
                    ],
                ),
                Screen::Notes => self.draw_notes(f, body),
                Screen::NoteEditor => self.draw_editor(f, body),
                Screen::NoteTitle => self.draw_form_screen(
                    f,
                    body,
                    if self.note_renaming { "ELBA/NOTES/RENAME" } else { "ELBA/NOTES/NEW" },
                    vec![],
                ),
                Screen::NoteSearch => self.draw_form_screen(f, body, "ELBA/NOTES/SEARCH", vec![]),
                Screen::NoteDelete => self.draw_note_confirm(f, body, true),
                Screen::NoteLeave => self.draw_note_confirm(f, body, false),
                Screen::Check => self.draw_check(f, body),
                Screen::Placeholder => self.draw_placeholder(f, body),
            }
        }
        self.draw_status(f, Rect::new(area.x, area.y + area.height - 1, area.width, 1));
    }

    fn blink(&self) -> bool {
        (self.now * 2.0) as u32 % 2 == 0
    }

    fn banner(&self, title: &str, width: u16) -> Vec<Line<'static>> {
        let w = width as usize;
        let dashes = "-".repeat(w);
        let head = format!("---- {title} ");
        let tail = "-".repeat(w.saturating_sub(head.chars().count()));
        vec![
            Line::from(Span::styled(dashes.clone(), self.th.a3())),
            Line::from(vec![
                Span::styled("---- ", self.th.a3()),
                Span::styled(title.to_string(), self.th.a2()),
                Span::styled(format!(" {tail}"), self.th.a3()),
            ]),
            Line::from(Span::styled(dashes, self.th.a3())),
        ]
    }

    fn header_lines(&self) -> Vec<Line<'static>> {
        let row = |l: &str, mid: &str, r: &str| {
            Line::from(Span::styled(format!("{l}  {mid:^28}  {r}"), self.th.a2()))
        };
        vec![
            row("E", &format!("{CODENAME} FOR UNIX"), "A"),
            row("L", "Mino Arimo", "B"),
            row("B", RELEASE, "L"),
            row("A", "by Berliner187", "E"),
        ]
    }

    fn draw_busy(&self, f: &mut Frame, area: Rect, msg: &str) {
        let dots = ".".repeat(((self.now * 3.0) as usize % 3) + 1);
        let p = Paragraph::new(vec![Line::from(Span::styled(format!("{msg}{dots}"), self.th.a2()))])
            .alignment(Alignment::Center);
        f.render_widget(p, Rect::new(area.x, area.y + area.height / 2, area.width, 1));
    }

    fn draw_intro(&self, f: &mut Frame, area: Rect) {
        // First HELLO, then (after a pause) the ELBA logo and the four lines under it.
        let t_all = self.now - self.screen_t0;
        let hello = t_all < anim::HELLO_SECS;
        let t = (t_all - anim::HELLO_SECS).max(0.0);
        let say_t = t - anim::SWEEP_SECS;
        let mut lines: Vec<Line<'static>> = Vec::new();
        for (i, (vis, active)) in anim::say_progress(say_t.max(0.0)).into_iter().enumerate() {
            if say_t <= 0.0 {
                break;
            }
            let text: String = anim::SAY[i].chars().take(vis).collect();
            let started = vis > 0 || active;
            if started || say_t > 0.0 && vis == anim::SAY[i].chars().count() {
                let mut spans = vec![Span::styled(anim::SAY_PREFIX, self.th.a1()), Span::styled(text, self.th.a3())];
                if active && self.blink() {
                    spans.push(Span::styled("\u{2588}", self.th.a3()));
                }
                lines.push(Line::from(spans));
                lines.push(Line::from(""));
            }
        }
        if t_all >= elba_app::art::cli_intro_total() {
            lines.push(Line::from(Span::styled(
                if self.blink() { " Proceed...  (Enter)" } else { " Proceed...         " },
                self.th.a4(),
            )));
        }
        let total = anim::LOGO.len() as u16 + 2 + 10;
        let top = area.height.saturating_sub(total) / 2;
        let chunks = Layout::vertical([
            Constraint::Length(top),
            Constraint::Length(anim::LOGO.len() as u16),
            Constraint::Length(2),
            Constraint::Min(0),
        ])
        .split(area);
        let art = if hello { anim::hello_lines(t_all, &self.th) } else { anim::logo_lines(t, &self.th) };
        f.render_widget(Paragraph::new(art).alignment(Alignment::Center), chunks[1]);
        let left = area.width.saturating_sub(anim::SAY_PREFIX.len() as u16 + 46) / 2;
        let r = Rect::new(chunks[3].x + left, chunks[3].y, chunks[3].width.saturating_sub(left), chunks[3].height);
        f.render_widget(Paragraph::new(lines), r);
    }

    fn brand_screen(&self, f: &mut Frame, area: Rect, t: f32, extra: Vec<Line<'static>>, extra_h: u16) {
        let total = 4 + 1 + 1 + anim::LOGO.len() as u16 + 1 + extra_h;
        let top = area.height.saturating_sub(total) / 2;
        let ch = Layout::vertical([
            Constraint::Length(top),
            Constraint::Length(4),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(anim::LOGO.len() as u16),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(area);
        f.render_widget(Paragraph::new(self.header_lines()).alignment(Alignment::Center), ch[1]);
        f.render_widget(
            Paragraph::new(Line::from(Span::styled("_".repeat(area.width as usize), self.th.a3()))),
            ch[2],
        );
        f.render_widget(Paragraph::new(anim::logo_lines(t, &self.th)).alignment(Alignment::Center), ch[4]);
        f.render_widget(Paragraph::new(extra), ch[6]);
    }

    fn draw_login(&self, f: &mut Frame, area: Rect) {
        let t = self.now - self.screen_t0;
        let mut lines = vec![Line::from("")];
        lines.extend(self.form.lines(&self.th, self.blink()));
        self.brand_screen(f, area, t, lines, 4);
    }

    fn strength_lines(&self, field: usize) -> Vec<Line<'static>> {
        let pw = self.form.value(field);
        if pw.is_empty() {
            return vec![Line::from(""), Line::from("")];
        }
        let bits = util::entropy_bits(pw);
        let label = util::strength_label(bits);
        let filled = ((bits / 100.0).clamp(0.0, 1.0) * 24.0) as usize;
        let style = if bits < 40.0 { self.th.err() } else if bits < 60.0 { self.th.a2() } else { self.th.ok() };
        vec![
            Line::from(vec![
                Span::styled(" Strength: ", self.th.a3()),
                Span::styled("\u{2588}".repeat(filled), style),
                Span::styled("\u{2591}".repeat(24 - filled), self.th.a3()),
                Span::styled(format!(" {label} (~{:.0} bits, rough estimate)", bits), self.th.a3()),
            ]),
            Line::from(""),
        ]
    }

    fn draw_create(&self, f: &mut Frame, area: Rect) {
        let mut lines = self.banner("ELBA/NEW-VAULT", area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(format!(" No vault found. Creating: {}", self.path.display()), self.th.a2())));
        lines.push(Line::from(Span::styled(" The master password cannot be recovered. Elba has no reset and no backdoor.", self.th.a3())));
        lines.push(Line::from(Span::styled(" Use a long passphrase (10+ characters).", self.th.a3())));
        lines.push(Line::from(""));
        lines.extend(self.form.lines(&self.th, self.blink()));
        lines.extend(self.strength_lines(0));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_form_screen(&self, f: &mut Frame, area: Rect, title: &str, extra: Vec<Line<'static>>) {
        let mut lines = self.banner(title, area.width);
        lines.push(Line::from(""));
        lines.extend(extra);
        lines.extend(self.form.lines(&self.th, self.blink()));
        lines.push(Line::from(Span::styled(" Tab/Up/Down: move   Enter: next / save   Esc: cancel", self.th.a3())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn commands(&self) -> Vec<Line<'static>> {
        let row = |k: &str, text: &str| {
            Line::from(vec![
                Span::styled(" [", self.th.a3()),
                Span::styled(format!("-{k}"), self.th.a1()),
                Span::styled("]  \u{2014}  ", self.th.a3()),
                Span::styled(text.to_string(), self.th.a2()),
            ])
        };
        vec![
            row("A", "Add New Resource"),
            row("D", "Remove Resource"),
            row("C", "Change Master-Password"),
            row("F", "File Encryption"),
            row("N", "Notes"),
            row("S", "Settings"),
            row("U", "Self-check / Update"),
            Line::from(""),
            row("R", "Restart (lock)"),
            row("X", "Exit"),
            row("Z", "Remove ALL Data"),
        ]
    }

    fn draw_resources(&self, f: &mut Frame, area: Rect) {
        let banner = self.banner("ELBA/RESOURCES", area.width);
        f.render_widget(Paragraph::new(banner), Rect::new(area.x, area.y, area.width, 3));
        let body = Rect::new(area.x, area.y + 4, area.width, area.height.saturating_sub(4));
        let wide = area.width >= 84;
        let prompt_h = 3u16;
        let main_h = body.height.saturating_sub(prompt_h);

        let (list_area, cmd_area) = if wide {
            let c = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .split(Rect::new(body.x, body.y, body.width, main_h));
            (c[0], c[1])
        } else {
            let cmd_h = 11u16.min(main_h);
            let list_h = main_h.saturating_sub(cmd_h + 1);
            (
                Rect::new(body.x, body.y, body.width, list_h),
                Rect::new(body.x, body.y + list_h + 1, body.width, cmd_h),
            )
        };

        // list with a scrolling window
        let rows = list_area.height as usize;
        let mut lines: Vec<Line<'static>> = Vec::new();
        if self.items.is_empty() {
            lines.push(Line::from(Span::styled(" (no resources yet - press A to add one)", self.th.a3())));
        } else {
            let start = if rows == 0 { 0 } else { (self.sel + 1).saturating_sub(rows) };
            for (i, (_, name)) in self.items.iter().enumerate().skip(start).take(rows) {
                let selected = i == self.sel;
                lines.push(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(if selected { ">" } else { " " }, self.th.a5()),
                    Span::styled("[", self.th.a3()),
                    Span::styled(format!("{}", i + 1), self.th.a1()),
                    Span::styled("] ", self.th.a3()),
                    Span::styled(
                        name.clone(),
                        if selected { self.th.a4().add_modifier(Modifier::BOLD) } else { self.th.a4() },
                    ),
                ]));
            }
        }
        f.render_widget(Paragraph::new(lines), list_area);
        f.render_widget(Paragraph::new(self.commands()), cmd_area);

        let py = body.y + main_h;
        let prompt = vec![
            Line::from(Span::styled(" [ - SELECT RESOURCE BY NUMBER - ]", self.th.a2())),
            Line::from(vec![
                Span::styled(" ELBA/RESOURCES ~E ", self.th.a1()),
                Span::styled(self.input.clone(), self.th.a4()),
                Span::styled(if self.blink() { "\u{2588}" } else { " " }, self.th.a4()),
            ]),
        ];
        f.render_widget(Paragraph::new(prompt), Rect::new(body.x, py, body.width, prompt_h.min(body.height)));
    }

    fn draw_view(&self, f: &mut Frame, area: Rect) {
        let Some(v) = &self.view else { return };
        let info = self.vault.as_ref().and_then(|vt| vt.info(v.id).ok());
        let mut lines = self.banner(&format!("ELBA/RESOURCES/{}", v.cred.service.to_uppercase()), area.width);
        lines.push(Line::from(""));
        let kv = |k: &str, val: String, style: Style| {
            Line::from(vec![Span::styled(format!(" {k:<10}"), self.th.a1()), Span::styled(val, style)])
        };
        lines.push(kv("Service:", v.cred.service.clone(), self.th.a4()));
        lines.push(kv("Login:", v.cred.login.clone(), self.th.a4()));
        let pw = if v.revealed_until.is_some() { v.cred.password.clone() } else { "\u{2022}".repeat(util::MASK_LEN) };
        lines.push(kv("Password:", pw, self.th.a4()));
        if !v.cred.url.is_empty() {
            lines.push(kv("URL:", v.cred.url.clone(), self.th.a2()));
        }
        if !v.cred.notes.is_empty() {
            lines.push(kv("Notes:", v.cred.notes.clone(), self.th.a2()));
        }
        if let Some(i) = info {
            lines.push(Line::from(""));
            lines.push(kv("Created:", util::fmt_ts(i.created) + " UTC", self.th.a3()));
            lines.push(kv("Modified:", util::fmt_ts(i.modified) + " UTC", self.th.a3()));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(""));
        for (k, t) in [
            ("C", "Copy password"),
            ("L", "Copy login"),
            ("V", "Show / hide password (hides itself after 10 s)"),
            ("E", "Edit"),
            ("G", "Generate a new password"),
            ("D", "Delete"),
            ("Esc", "Back"),
        ] {
            lines.push(Line::from(vec![
                Span::styled(" [", self.th.a3()),
                Span::styled(k.to_string(), self.th.a1()),
                Span::styled("]  \u{2014}  ", self.th.a3()),
                Span::styled(t.to_string(), self.th.a2()),
            ]));
        }
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_migrate(&self, f: &mut Frame, area: Rect) {
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut lines = self.banner("ELBA/UPGRADE", area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" This vault was made by Elba 2.0 (format 1).", self.th.a1())));
        lines.push(Line::from(Span::styled(
            format!(" Elba will first copy it to {name}.v1.bak, then upgrade it to format 2."),
            self.th.a1(),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" Elba 2.0 cannot open the upgraded file.", self.th.a2())));
        lines.push(Line::from(Span::styled(
            " The copy still opens with your current password: delete it once you are sure.",
            self.th.a3(),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" [Y] upgrade      [N] cancel", self.th.a2())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_confirm_delete(&self, f: &mut Frame, area: Rect) {
        let name = self.view.as_ref().map(|v| v.cred.service.clone()).unwrap_or_default();
        let mut lines = self.banner("ELBA/REMOVE", area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(" Remove ", self.th.a1()),
            Span::styled(name, self.th.a4().add_modifier(Modifier::BOLD)),
            Span::styled(" permanently?", self.th.a1()),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" [Y] yes, remove      [N] no, keep", self.th.a2())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_menu(&self, f: &mut Frame, area: Rect) {
        let title = match self.screen {
            Screen::Settings => "ELBA/SETTINGS",
            Screen::SetAccent => "ELBA/SETTINGS/ACCENT",
            Screen::SetTheme => "ELBA/SETTINGS/THEMES",
            Screen::SetKdf => "ELBA/SETTINGS/KDF",
            _ => "ELBA/SETTINGS/AUTO-LOCK",
        };
        let mut lines = self.banner(title, area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(""));
        for (i, text) in self.menu_items().into_iter().enumerate() {
            let sel = i == self.menu_sel;
            lines.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(if sel { ">" } else { " " }, self.th.a5()),
                Span::styled("[", self.th.a3()),
                Span::styled(format!("{}", i + 1), self.th.a1()),
                Span::styled("] - ", self.th.a3()),
                Span::styled(text, if sel { self.th.a4().add_modifier(Modifier::BOLD) } else { self.th.a2() }),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" Number or Up/Down + Enter. Esc: back", self.th.a3())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_check(&self, f: &mut Frame, area: Rect) {
        let mut lines: Vec<Line<'static>> = vec![
            Line::from(Span::styled("====================", self.th.a2())).alignment(Alignment::Center),
            Line::from(Span::styled("-- CHECK MODULES --", self.th.a1())).alignment(Alignment::Center),
            Line::from(Span::styled("====================", self.th.a2())).alignment(Alignment::Center),
            Line::from(""),
        ];
        for c in &self.checks {
            let (tag, st) = if c.ok { ("  OK  ", self.th.ok()) } else { (" FAIL ", self.th.err()) };
            lines.push(Line::from(vec![
                Span::styled(" [", self.th.a4()),
                Span::styled(tag, st),
                Span::styled(format!("] - {}", c.name), self.th.a4()),
            ]));
        }
        lines.push(Line::from(""));
        let all = self.checks.iter().all(|c| c.ok);
        lines.push(Line::from(Span::styled(
            if all { " All known-answer tests passed." } else { " A self-test failed. Do not trust this build." },
            if all { self.th.ok() } else { self.th.err() },
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(format!(" Elba {RELEASE} \"{CODENAME}\""), self.th.a2())));
        lines.push(Line::from(Span::styled(" Updates are never downloaded or installed automatically.", self.th.a3())));
        lines.push(Line::from(Span::styled(" To update: brew upgrade elba", self.th.a3())));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" Esc: back", self.th.a3())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_placeholder(&self, f: &mut Frame, area: Rect) {
        let mut lines = self.banner("ELBA", area.width);
        lines.push(Line::from(""));
        for l in self.placeholder.lines() {
            lines.push(Line::from(Span::styled(format!(" {l}"), self.th.a2())));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" Esc: back", self.th.a3())));
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_status(&self, f: &mut Frame, area: Rect) {
        let line = if let Some(s) = &self.status {
            let st = match s.kind {
                Kind::Info => self.th.a2(),
                Kind::Ok => self.th.ok(),
                Kind::Err => self.th.err(),
            };
            Line::from(Span::styled(format!(" {}", s.text), st))
        } else {
            let hint = match self.screen {
                Screen::Login => " Enter: unlock   Ctrl-C: quit",
                Screen::Resources => " Type a number + Enter, or a command letter. Ctrl-L: lock   Ctrl-C: quit",
                Screen::Intro => {
                    if self.now - self.screen_t0 >= elba_app::art::cli_intro_total() {
                        " Enter: proceed"
                    } else {
                        " Press any key to skip"
                    }
                }
                _ => " Ctrl-L: lock   Ctrl-C: quit",
            };
            Line::from(Span::styled(hint, self.th.a3()))
        };
        f.render_widget(Paragraph::new(line), area);
    }
}

fn create_form() -> Form {
    Form::new(vec![Field::new("Master password:", true), Field::new("Repeat password:", true)])
}

trait DirModeExt {
    fn mode_0700(&mut self) -> &mut Self;
}
impl DirModeExt for std::fs::DirBuilder {
    fn mode_0700(&mut self) -> &mut Self {
        elba_platform::fs::DirBuilderExt::mode(self, 0o700)
    }
}

mod files;
mod notes;

#[cfg(test)]
mod tests;
