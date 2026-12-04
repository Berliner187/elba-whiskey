pub mod audit;
pub mod commands;
pub mod draft;
mod entry_view;
pub mod files;
mod files_view;
pub mod import;
mod import_view;
pub mod notes;
mod notes_view;
pub mod party;
mod unlock;
mod list_view;
mod settings_view;
pub mod palette;

use crate::logo;
use crate::theme::{self, a1, a2, a3, a4, bg, blue, err, lav, mint};
use draft::{Draft, DraftEdit};
use notes::NoteEdit;
use audit::AuditTab;
use files::Files;
use palette::Palette;
use elba_app::art;
use elba_app::{qr, totp};
use elba_app::entries;
use elba_app::secret::{SecretBuf, SecretEdit};
use crate::secret_input::secret_input;
use elba_app::policy::{ClipGuard, Clipboard, SleepDetector};
use elba_app::{Command, Engine, EngineOptions, Event, Reply, UnlockInfo};
use elba_core::items::Credential;
use elba_core::{Error, ItemId, ItemInfo, ItemKind};
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, row, rich_text, span, text};
use iced::{Alignment, Border, Color, Element, Length, Subscription, Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use elba_platform::clipboard::SystemClipboard;
use elba_platform::screen::{self, SecureInput};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const CHAR_W: f32 = 9.6; // IBM Plex Mono advance at size 16
const LABEL_W: f32 = 17.0 * CHAR_W + 6.0;
/// Room for the eight mask bullets, the caret and the padding.
const FIELD_W: f32 = (crate::secret_input::MASK_BULLETS as f32 + 2.0) * CHAR_W + 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// First start only: HELLO, the logo, the four SAY lines.
    Intro,
    Login,
    Create,
    Migrate,
    Vault,
}

/// The parts of the vault shown in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Passwords,
    Notes,
    Files,
    Audit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Info,
    Ok,
    Err,
}

#[derive(Clone, Copy)]
enum Copy {
    Password,
    Login,
    /// The address, as it is stored.
    Url,
    History(usize),
    /// The current one-time code.
    Totp,
}

/// What the right-hand pane of the vault shows.
enum Mode {
    View,
    Edit(Box<Draft>),
    ConfirmDelete,
}

enum Purpose {
    Unlock,
    Create,
    Migrate,
    Detail(ItemId),
    /// An entry was sent to be saved; the tags go next.
    Save { tags: Vec<String> },
    Tags(ItemId),
    /// Reload the list, then select this entry (if any).
    Refresh(Option<ItemId>),
    Delete,
    NoteLoad(ItemId),
    /// `rev`: which version of the text was sent. `id`: the note before the save (None = new).
    NoteSave { rev: u64, id: Option<ItemId>, tags: Option<Vec<String>> },
    NoteTags,
    /// Reload the list and change nothing else.
    Relist,
    Sites,
    Merge(usize),
    ImportLogins,
    ImportRecords,
    Audit,
    FileImport,
    FileExport,
    FileRead { id: ItemId, name: String, kind: elba_app::view::Kind },
    FileOpen,
    FileSync,
    /// Entries made from a picture: all but the last, then the last (which reloads the list).
    ImportMore,
    ImportLast,
    Lock,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Replaces the whole field (tests; not what the keyboard sends).
    Pw(String),
    Pw2(String),
    /// One edit from the password widget.
    PwEdit(SecretEdit),
    Pw2Edit(SecretEdit),
    Submit,
    Frame(Instant),
    Poll,
    Select(ItemId),
    LockNow,
    MigrateYes,
    MigrateNo,
    Activity,
    /// The command key (Ctrl off macOS) went down or up.
    Mods(bool),
    SettingsToggle,
    ThemeSet(String),
    SoundSet(bool),
    VolumeSet(u32),
    SplashSet(elba_app::settings::Splash),
    /// Idle seconds before the vault locks itself; 0 = never.
    AutolockSet(u32),
    /// Seconds a copied secret stays on the clipboard.
    ClipSet(u32),
    /// Seconds a shown password stays on screen.
    RevealSet(u32),
    DatesSet(elba_app::settings::DateFormat),
    OldDaysSet(u32),
    /// Open or fold one site of the list.
    GroupToggle(String),
    GroupSet(bool),
    SegmentsSet(bool),
    /// A link of the About block, opened in the browser.
    LinkOpen(&'static str),
    SortSet(elba_app::settings::Sort),
    /// The address in the open entry was clicked.
    OpenUrl,
    /// The Open button: no ⌘ needed.
    OpenUrlNow,
    CopyUrl,
    /// The Enter key (also counts as activity).
    Enter,
    FocusSecond,
    CopyPassword,
    CopyLogin,
    CopyCode,
    /// A file was dropped on the window.
    FileDropped(PathBuf),
    Reveal,
    Search(String),
    FocusSearch,
    NewEntry,
    EditEntry,
    SaveEntry,
    CancelEdit,
    AskDelete,
    ConfirmDelete,
    Draft(DraftEdit),
    ShowHistory(usize),
    CopyHistory(usize),
    Section(Section),
    NoteEdit(iced::widget::text_editor::Action),
    NoteEnter,
    NoteCheck,
    NoteTags(String),
    NotePin,
    ImportFormat,
    ImportMap(usize),
    ImportDups,
    ImportRemove,
    ImportRun,
    AuditTab(AuditTab),
    AuditOpen(ItemId),
    /// Ask before merging the saved-twice entries of this group of the audit.
    MergeAsk(usize),
    MergeDo,
    MergeCancel,
    FileToggleRemove,
    FileCancel,
    FileView,
    FileOpen,
    FileExport,
    FileSync,
    FileViewAction(iced::widget::text_editor::Action),
    PaletteToggle,
    PaletteClose,
    PaletteQuery(String),
    PaletteMove(i32),
    PaletteRun(usize),
    CloseRequested(iced::window::Id),
}

pub struct Elba {
    engine: Engine,
    path: PathBuf,
    pub screen: Screen,
    pw: SecretBuf,
    pw2: SecretBuf,
    /// Kept only between sending `Unlock` and its answer, in case the vault turns out to
    /// need the format upgrade (then the user confirms and we must send the password again).
    migrate_pw: Option<Zeroizing<String>>,
    busy: Option<&'static str>,
    /// The show while the vault opens (see `unlock.rs`).
    unlocking: Option<unlock::Unlocking>,
    /// The site and login of each password entry (for folding the list by site).
    sites: std::collections::HashMap<ItemId, elba_app::group::Site>,
    /// The sites the user has opened in the list.
    expanded: std::collections::HashSet<String>,
    status: Option<(String, Kind)>,
    t0: Instant,
    now: Instant,
    pending: HashMap<u64, Purpose>,
    items: Vec<ItemInfo>,
    selected: Option<ItemId>,
    detail: Option<Credential>,
    last_touch: Instant,
    clip: Box<dyn Clipboard>,
    guard: ClipGuard,
    reveal_until: Option<Instant>,
    sleep: SleepDetector,
    /// Asks the OS whether the screen is locked (replaced in tests).
    session_locked: Box<dyn Fn() -> bool>,
    secure_input: SecureInput,
    capture_hidden: bool,
    focus_pending: bool,
    mode: Mode,
    section: Section,
    note: Option<NoteEdit>,
    note_confirm_delete: bool,
    files: Files,
    wizard: Option<import::Wizard>,
    import_rx: Option<import::Loading>,
    audit: Option<elba_app::audit::Report>,
    audit_tab: AuditTab,
    /// The group of duplicates the user is being asked about.
    merge_ask: Option<usize>,
    /// The next audit report arrives silently (a message about a merge is on the status line).
    audit_quiet: bool,
    palette: Option<Palette>,
    search: String,
    /// Which history row is shown in the clear, and until when.
    hist_shown: Option<(usize, Instant)>,
    /// When the freshly generated password stops being shown in the form.
    shown_until: Option<Instant>,
    lock_note: Option<&'static str>,
    /// Unix seconds; replaced in tests.
    clock: Box<dyn Fn() -> u64>,
    /// The answer of the thread that reads a dropped picture.
    qr_rx: Option<mpsc::Receiver<Result<totp::Imported, totp::Error>>>,
    /// What to say once the list has reloaded (default: "Saved.").
    refresh_note: Option<String>,
    settings: elba_app::settings::Settings,
    cmd_down: bool,
    party: Option<party::Party>,
    /// Themes found in `themes/` next to the vault.
    custom_themes: Vec<(String, theme::Palette)>,
    /// The settings panel (⌘,).
    pub(crate) settings_open: bool,
    /// Opens a web address in the default browser (replaced in tests).
    url_launcher: Box<dyn Fn(&str) -> bool>,
    /// Plays a sound. Empty in tests and in `Elba::new`; `boot` installs the real one.
    sink: Option<Box<dyn Fn(elba_sound::Event, f32)>>,
    /// The sounds asked for so far (the last 64), for tests.
    sounds: Vec<elba_sound::Event>,
}

/// A theme by name: the user's files first (so they can override), then the built-in ones.
fn find_theme(custom: &[(String, theme::Palette)], name: &str) -> Option<theme::Palette> {
    custom.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, p)| *p).or_else(|| theme::builtin(name))
}

/// The kinds of item the window shows.
fn kept(i: &ItemInfo) -> bool {
    matches!(i.kind, ItemKind::Credential | ItemKind::Note | ItemKind::File | ItemKind::Folder)
}

/// A timer on a plain thread. (`iced::time::every` needs the tokio or smol executor, and
/// those bring socket libraries; Elba contains no network code, so it does without them.)
/// The thread stops by itself once the subscription is dropped.
fn ticker(ms: u64) -> Subscription<Message> {
    use iced::futures::{channel::mpsc, SinkExt, StreamExt};
    Subscription::run_with(ms, |ms| {
        let ms = *ms;
        iced::stream::channel(1, move |mut out: mpsc::Sender<Message>| async move {
            let (mut tx, mut rx) = mpsc::channel::<()>(1);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(ms));
                if let Err(e) = tx.try_send(()) {
                    if e.is_disconnected() {
                        break;
                    }
                }
            });
            while rx.next().await.is_some() {
                let _ = out.send(Message::Poll).await;
            }
        })
    })
}

/// Read a dropped picture (at most `qr::MAX_FILE` bytes) and look for accounts in it.
fn read_picture(path: &Path) -> Result<totp::Imported, totp::Error> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(qr::MAX_FILE as u64 + 1).read_to_end(&mut buf))
        .map_err(|_| totp::Error::BadImage)?;
    qr::import_png(&buf)
}

impl Elba {
    pub fn boot() -> (Elba, Task<Message>) {
        let mut app = Elba::new(elba_platform::paths::data_dir().join("vault.elba"), EngineOptions::default());
        app.sink = Some(Box::new(|e, volume| {
            // Synthesised in memory on its own thread; nothing is written anywhere.
            std::thread::spawn(move || elba_platform::audio::play(elba_sound::render(e, volume), elba_sound::RATE));
        }));
        app.beep(if !app.path.exists() { elba_sound::Event::FirstRun } else { elba_sound::Event::Startup });
        let focus = app.focus_field();
        (app, focus)
    }

    pub fn new(path: PathBuf, opts: EngineOptions) -> Elba {
        let clip_secs = elba_app::settings::Settings::load(&path.with_file_name("settings.conf")).clip_secs;
        Elba::with_clipboard(path, opts, Box::new(SystemClipboard), clip_secs)
    }

    /// The clipboard is injected so tests can watch what would be copied and cleared.
    pub fn with_clipboard(path: PathBuf, opts: EngineOptions, clip: Box<dyn Clipboard>, clip_secs: u32) -> Elba {
        let now = Instant::now();
        let settings = elba_app::settings::Settings::load(&path.with_file_name("settings.conf"));
        // The full splash is the whole intro at every start; otherwise only a first start has it.
        let screen = if path.exists() && settings.splash != elba_app::settings::Splash::Full { Screen::Login } else { Screen::Intro };
        let custom_themes = theme::load_dir(&path.with_file_name("themes"));
        theme::set(find_theme(&custom_themes, &settings.theme).unwrap_or(theme::ELBA));
        Elba {
            engine: Engine::spawn(opts),
            path,
            screen,
            pw: SecretBuf::new(),
            pw2: SecretBuf::new(),
            migrate_pw: None,
            clip,
            guard: ClipGuard::new(clip_secs),
            reveal_until: None,
            sleep: SleepDetector::new(SystemTime::now(), now),
            session_locked: Box::new(screen::session_locked),
            secure_input: SecureInput::new(),
            capture_hidden: false,
            focus_pending: true,
            mode: Mode::View,
            section: Section::Passwords,
            note: None,
            note_confirm_delete: false,
            files: Files::new(),
            wizard: None,
            import_rx: None,
            audit: None,
            audit_tab: AuditTab::Weak,
            merge_ask: None,
            audit_quiet: false,
            palette: None,
            search: String::new(),
            hist_shown: None,
            shown_until: None,
            lock_note: None,
            clock: Box::new(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())),
            qr_rx: None,
            refresh_note: None,
            settings,
            cmd_down: false,
            party: None,
            custom_themes,
            settings_open: false,
            url_launcher: Box::new(|u| elba_app::files::launch(std::path::Path::new(u))),
            sink: None,
            sounds: Vec::new(),
            busy: None,
            unlocking: None,
            sites: Default::default(),
            expanded: Default::default(),
            status: None,
            t0: now,
            now,
            pending: HashMap::new(),
            items: Vec::new(),
            selected: None,
            detail: None,
            last_touch: now,
        }
    }

    /// Tests: a fixed clock for one-time codes.
    pub fn set_clock(&mut self, f: impl Fn() -> u64 + 'static) {
        self.clock = Box::new(f);
    }

    /// The open entry's current one-time code, if it has one.
    pub fn detail_code(&self) -> Option<String> {
        let t = self.detail.as_ref()?.totp.as_ref()?;
        Some(totp::code(t, (self.clock)()))
    }

    pub fn status_text(&self) -> Option<&str> {
        self.status.as_ref().map(|(t, _)| t.as_str())
    }

    pub fn item_names(&self) -> Vec<&str> {
        self.items.iter().filter(|i| i.kind == ItemKind::Credential).map(|i| i.name.as_str()).collect()
    }

    /// Tests: the id of the entry with this name.
    pub fn id_of(&self, name: &str) -> Option<ItemId> {
        self.items.iter().find(|i| i.kind == ItemKind::Credential && i.name == name).map(|i| i.id)
    }

    pub fn detail_service(&self) -> Option<&str> {
        self.detail.as_ref().map(|c| c.service.as_str())
    }

    /// Names in the list after the search filter, in display order.
    pub fn visible_names(&self) -> Vec<&str> {
        self.items.iter().filter(|i| i.kind == ItemKind::Credential && entries::matches(i, &self.search)).map(|i| i.name.as_str()).collect()
    }

    /// `view`, `edit` or `confirm-delete`.
    pub fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::View => "view",
            Mode::Edit(_) => "edit",
            Mode::ConfirmDelete => "confirm-delete",
        }
    }

    pub fn tags_of(&self, name: &str) -> Vec<String> {
        self.items.iter().find(|i| i.name == name).map(|i| i.tags.clone()).unwrap_or_default()
    }

    /// (created, modified) of the entry with this name, Unix seconds.
    pub fn dates_of(&self, name: &str) -> Option<(i64, i64)> {
        self.items.iter().find(|i| i.name == name).map(|i| (i.created, i.modified))
    }

    /// The open entry's earlier passwords, newest first, with the Unix time each was replaced.
    pub fn detail_history(&self) -> Vec<(String, i64)> {
        self.detail.as_ref().map(|c| c.history.iter().map(|h| (h.password.clone(), h.replaced)).collect()).unwrap_or_default()
    }

    pub fn first_item(&self) -> Option<ItemId> {
        self.items.iter().find(|i| i.kind == ItemKind::Credential).map(|i| i.id)
    }

    /// Seconds since the logo animation started.
    pub fn anim_t(&self) -> f32 {
        self.now.saturating_duration_since(self.t0).as_secs_f32()
    }

    /// Play a short bass sound, unless sound is off.
    pub(crate) fn beep(&mut self, e: elba_sound::Event) {
        if !self.settings.sound {
            return;
        }
        if self.sounds.len() >= 64 {
            self.sounds.remove(0);
        }
        self.sounds.push(e);
        if let Some(sink) = &self.sink {
            sink(e, self.settings.volume);
        }
    }

    /// Tests: what "open in the browser" does with the address.
    pub fn set_url_launcher(&mut self, f: impl Fn(&str) -> bool + 'static) {
        self.url_launcher = Box::new(f);
    }

    /// Tests: pretend the command key is held.
    pub fn set_cmd_down(&mut self, down: bool) {
        self.cmd_down = down;
    }

    /// A click on the address: with the command key it opens in the browser, otherwise it
    /// only says how (so a stray click never leaves the app).
    fn open_url(&mut self, button: bool) {
        let Some(c) = &self.detail else { return };
        if !self.cmd_down && !button {
            self.say(Kind::Info, "Hold \u{2318} and click to open the address in the browser.");
            return;
        }
        match entries::web_url(&c.url) {
            Some(u) => {
                let ok = (self.url_launcher)(&u);
                if ok {
                    self.say(Kind::Ok, "Opened in the browser.");
                } else {
                    self.say(Kind::Err, "Could not start the browser.");
                }
            }
            None => self.say(Kind::Err, "Only http and https addresses are opened."),
        }
    }

    pub(crate) fn theme_palette(&self, name: &str) -> Option<theme::Palette> {
        find_theme(&self.custom_themes, name)
    }

    /// Every theme name, built-in first, then the user's.
    pub fn theme_names(&self) -> Vec<String> {
        let mut v: Vec<String> = theme::BUILTIN.iter().map(|(n, _)| n.to_string()).collect();
        for (n, _) in &self.custom_themes {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                v.push(n.clone());
            }
        }
        v
    }

    /// Switch the colours now and keep the choice.
    pub(crate) fn set_theme(&mut self, name: &str) {
        let Some(p) = find_theme(&self.custom_themes, name) else {
            self.say(Kind::Err, format!("No theme called \u{ab}{name}\u{bb}."));
            return;
        };
        theme::set(p);
        let canonical = self.theme_names().into_iter().find(|n| n.eq_ignore_ascii_case(name)).unwrap_or_else(|| name.to_string());
        let mut st = self.settings.clone();
        st.theme = canonical.clone();
        self.set_settings(st);
        self.say(Kind::Ok, format!("Theme: {canonical}."));
    }

    /// Re-sort the list after the sort mode changed.
    pub(crate) fn resort(&mut self) {
        entries::order_by(&mut self.items, self.settings.sort);
    }

    /// Tests: what has been played.
    pub fn sounds(&self) -> &[elba_sound::Event] {
        &self.sounds
    }

    pub fn settings(&self) -> elba_app::settings::Settings {
        self.settings.clone()
    }

    /// Change a preference and keep it in `settings.conf` next to the vault.
    /// How long a shown password stays on screen.
    pub(crate) fn reveal_for(&self) -> Duration {
        Duration::from_secs(self.settings.reveal_secs as u64)
    }

    /// A day as the user chose to read it.
    pub(crate) fn day(&self, secs: i64) -> String {
        self.settings.dates.day(&elba_platform::time::local(secs))
    }

    pub(crate) fn day_time(&self, secs: i64) -> String {
        self.settings.dates.day_time(&elba_platform::time::local(secs))
    }

    pub(crate) fn set_settings(&mut self, s: elba_app::settings::Settings) {
        self.guard.set_delay(s.clip_secs);
        self.settings = s;
        match self.settings.save(&self.path.with_file_name("settings.conf")) {
            Ok(()) => {}
            Err(e) => self.say(Kind::Err, format!("Cannot keep the preference: {e}")),
        }
    }

    /// The time the logo animation is at: full pace, quick, or already finished.
    fn logo_t(&self) -> f32 {
        use elba_app::settings::Splash;
        match self.settings.splash {
            Splash::Full => self.anim_t(),
            Splash::Short => self.anim_t() * 3.0,
            Splash::Off => art::SETTLE_SECS,
        }
    }

    fn say(&mut self, kind: Kind, text: impl Into<String>) {
        self.status = Some((text.into(), kind));
    }

    /// Lock the vault; an open note is saved first (the engine runs commands in order).
    fn send_lock(&mut self) {
        self.flush_note();
        self.send(Command::Lock, Purpose::Lock);
    }

    fn send(&mut self, cmd: Command, why: Purpose) {
        let id = self.engine.send(cmd);
        self.pending.insert(id, why);
    }

    fn go(&mut self, s: Screen) {
        self.screen = s;
        self.t0 = self.now;
        self.focus_pending = true;
        // Keystrokes are shielded from other processes while a password can be typed.
        self.secure_input.set(matches!(s, Screen::Login | Screen::Create));
    }

    fn focus_field(&self) -> Task<Message> {
        match self.screen {
            Screen::Login | Screen::Create => iced::widget::operation::focus(FieldId::new("pw")),
            Screen::Vault if self.palette.is_some() => iced::widget::operation::focus(FieldId::new("palette")),
            Screen::Vault if self.section == Section::Notes => {
                if self.note.is_some() { iced::widget::operation::focus(FieldId::new("note")) } else { Task::none() }
            }
            Screen::Vault if matches!(self.mode, Mode::Edit(_)) => iced::widget::operation::focus(FieldId::new("f_service")),
            _ => Task::none(),
        }
    }

    pub fn revealed(&self) -> bool {
        self.reveal_until.is_some()
    }

    pub fn clipboard_pending(&self) -> bool {
        self.guard.is_pending()
    }

    /// Hide the window from screen capture once it exists (it may not at the first call).
    fn ensure_privacy(&mut self) {
        if !self.capture_hidden && std::env::var_os("ELBA_ALLOW_CAPTURE").is_none() {
            self.capture_hidden = screen::exclude_windows_from_capture() > 0;
        }
        self.secure_input.set(matches!(self.screen, Screen::Login | Screen::Create));
    }

    /// Time-driven rules: clipboard clearing, password re-hiding, lock after sleep.
    fn tick(&mut self) {
        let now = Instant::now();
        self.guard.tick(self.clip.as_mut(), now);
        if self.reveal_until.map_or(false, |t| now >= t) {
            self.reveal_until = None;
        }
        if self.hist_shown.map_or(false, |(_, t)| now >= t) {
            self.hist_shown = None;
        }
        self.unlock_poll();
        self.autosave_note();
        self.files_poll();
        self.import_poll();
        match self.qr_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(got)) => {
                self.qr_rx = None;
                self.on_picture(got);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.qr_rx = None;
                self.say(Kind::Err, "Could not read the picture.");
            }
            _ => {}
        }
        if let Mode::Edit(d) = &mut self.mode {
            if d.shown.is_some() && self.shown_until.map_or(true, |t| now >= t) {
                d.shown = None;
            }
        }
        if self.sleep.slept(SystemTime::now(), now) && self.screen == Screen::Vault {
            self.lock_note = Some("Locked after sleep.");
            self.send_lock();
        } else if self.screen == Screen::Vault && (self.session_locked)() && !self.pending.values().any(|p| matches!(p, Purpose::Lock)) {
            // S19: the screen was locked (or another user switched in) while the vault was open.
            self.lock_note = Some("Locked with the screen.");
            self.send_lock();
        }
    }

    /// Tests: stand-in for the operating system's "screen is locked" answer.
    pub fn set_session_probe(&mut self, probe: impl Fn() -> bool + 'static) {
        self.session_locked = Box::new(probe);
    }

    pub fn intro_running(&self) -> bool {
        self.screen == Screen::Intro && self.anim_t() < art::intro_total()
    }

    /// Any key (or click) skips the animation; Enter on the finished intro goes on to the
    /// create-vault screen, which then shows the logo already settled.
    fn intro_key(&mut self, enter: bool) {
        if self.intro_running() {
            let total = Duration::from_secs_f32(art::intro_total() + 0.01);
            self.t0 = self.now.checked_sub(total).unwrap_or(self.t0);
        } else if enter {
            self.go(if self.path.exists() { Screen::Login } else { Screen::Create });
            let settled = Duration::from_secs_f32(art::SETTLE_SECS + 0.01);
            self.t0 = self.now.checked_sub(settled).unwrap_or(self.t0);
        }
    }

    fn copy_secret(&mut self, what: Copy) {
        let now = Instant::now();
        let unix = (self.clock)();
        let Some(c) = self.detail.as_ref() else {
            self.say(Kind::Info, "Select a service first.");
            return;
        };
        let text: Result<Zeroizing<String>, String> = match what {
            Copy::Password => Ok(c.password.clone()),
            Copy::Login => Ok(c.login.clone()),
            Copy::Url => {
                if c.url.trim().is_empty() {
                    Err("this entry has no address".to_string())
                } else {
                    Ok(c.url.trim().to_string())
                }
            }
            Copy::History(i) => c.history.get(i).map(|h| h.password.clone()).ok_or_else(|| "no such history entry".to_string()),
            Copy::Totp => c
                .totp
                .as_ref()
                .map(|t| totp::code(t, unix))
                .ok_or_else(|| "this entry has no one-time code".to_string()),
        }
        .map(Zeroizing::new);
        match text.and_then(|t| self.guard.copy(self.clip.as_mut(), &t, now)) {
            Ok(()) => {
                let what_text = match what {
                    Copy::Password => "Password",
                    Copy::Login => "Login",
                    Copy::Url => "Address",
                    Copy::History(_) => "Earlier password",
                    Copy::Totp => "Code",
                };
                let msg = format!("{what_text} copied. It leaves the clipboard in {} s.", self.guard.delay_secs());
                self.beep(elba_sound::Event::Copy);
                self.say(Kind::Ok, msg);
            }
            Err(e) => self.say(Kind::Err, format!("Cannot copy: {e}")),
        }
    }

    // ------------------------------------------------------------------ pictures

    /// A file was dropped on the window: look for QR codes in it, off the UI thread.
    fn drop_file(&mut self, path: PathBuf) {
        if self.screen == Screen::Vault && self.section == Section::Files {
            self.files_drop(path);
            return;
        }
        if self.screen != Screen::Vault || self.section != Section::Passwords || matches!(self.mode, Mode::ConfirmDelete) {
            return;
        }
        let is_csv = path.extension().map_or(false, |e| matches!(e.to_string_lossy().to_lowercase().as_str(), "csv" | "tsv" | "txt" | "json"));
        if is_csv {
            self.import_start(path);
            return;
        }
        if self.qr_rx.is_some() {
            self.say(Kind::Info, "Still reading the previous picture.");
            return;
        }
        if !path.extension().map_or(false, |e| e.eq_ignore_ascii_case("png")) {
            self.say(Kind::Err, "Drop a PNG with a QR code (a screenshot is one), or a CSV or JSON export to import passwords.");
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.qr_rx = Some(rx);
        self.say(Kind::Info, "Reading the picture...");
        std::thread::spawn(move || {
            let _ = tx.send(read_picture(&path));
        });
    }

    fn on_picture(&mut self, got: Result<totp::Imported, totp::Error>) {
        let got = match got {
            Ok(g) => g,
            Err(e) => {
                self.say(Kind::Err, format!("Picture: {e}."));
                return;
            }
        };
        let n = got.items.len();
        let skipped = got.skipped;
        let left_out = if skipped > 0 { format!(" {skipped} counter-based left out.") } else { String::new() };
        if n == 0 {
            self.say(Kind::Err, "Nothing usable in the picture: only counter-based codes, which Elba does not support.");
            return;
        }
        match &mut self.mode {
            Mode::Edit(d) => {
                if n == 1 {
                    let p = got.items.into_iter().next().expect("one item");
                    d.attach(p);
                    self.say(Kind::Ok, "One-time code taken from the picture.");
                } else {
                    self.say(Kind::Err, format!("The picture holds {n} accounts. Close the form and drop it on the list to add them all."));
                }
            }
            Mode::View => {
                let plural = if n == 1 { "" } else { "s" };
                self.refresh_note = Some(format!("Added {n} account{plural} with one-time codes.{left_out}"));
                for (i, p) in got.items.into_iter().enumerate() {
                    let title = if p.title().is_empty() { "One-time code".to_string() } else { p.title().to_string() };
                    let mut c = Credential::new(&title, &p.account, "", "", "");
                    c.totp = Some(p.totp);
                    let why = if i + 1 == n { Purpose::ImportLast } else { Purpose::ImportMore };
                    self.send(Command::SaveCredential { id: None, cred: c }, why);
                }
            }
            Mode::ConfirmDelete => {}
        }
    }

    // ------------------------------------------------------------------ update

    /// The user did something: keep the vault from auto-locking.
    fn touch(&mut self) {
        self.ensure_privacy();
        if self.screen == Screen::Vault && self.last_touch.elapsed() > Duration::from_secs(1) {
            self.last_touch = Instant::now();
            self.engine.send(Command::Touch);
        }
    }

    pub fn update(&mut self, m: Message) -> Task<Message> {
        let mut task = Task::none();
        // The show ends on any key or click (not at once: the key that started it is still
        // being released), and what was pressed does nothing else.
        if let Some(p) = &self.party {
            if !matches!(m, Message::Frame(_) | Message::Poll | Message::Mods(_) | Message::CloseRequested(_)) {
                if p.started.elapsed() > std::time::Duration::from_millis(700) {
                    self.party_stop();
                }
                return Task::none();
            }
        }
        // While the vault opens only the clock and a skip are listened to.
        if self.unlocking.is_some()
            && !matches!(m, Message::Frame(_) | Message::Poll | Message::Mods(_) | Message::CloseRequested(_) | Message::Activity | Message::Enter)
        {
            return Task::none();
        }
        if !matches!(m, Message::Frame(_) | Message::Poll) {
            self.touch();
        }
        match m {
            Message::Pw(s) => {
                self.pw.set(&s);
            }
            Message::Pw2(s) => {
                self.pw2.set(&s);
            }
            Message::PwEdit(e) => {
                if !self.pw.apply(e) {
                    self.say(Kind::Err, "That does not fit: a password is at most 256 bytes.");
                }
            }
            Message::Pw2Edit(e) => {
                if !self.pw2.apply(e) {
                    self.say(Kind::Err, "That does not fit: a password is at most 256 bytes.");
                }
            }
            Message::Frame(t) => {
                self.now = t;
                self.unlock_poll();
                self.ensure_privacy();
            }
            Message::FocusSecond => task = iced::widget::operation::focus(FieldId::new("pw2")),
            Message::CopyPassword => self.copy_secret(Copy::Password),
            Message::CopyLogin => self.copy_secret(Copy::Login),
            Message::CopyCode => self.copy_secret(Copy::Totp),
            Message::FileDropped(path) => self.drop_file(path),
            Message::Reveal => {
                self.reveal_until = if self.reveal_until.is_some() || self.detail.is_none() {
                    None
                } else {
                    Some(Instant::now() + self.reveal_for())
                };
            }
            Message::Enter if self.palette.is_some() => task = self.palette_run(None),
            Message::Enter => {
                match self.screen {
                    Screen::Intro => self.intro_key(true),
                    _ => return self.update(Message::Activity),
                }
            }
            Message::Mods(down) => self.cmd_down = down,
            Message::SettingsToggle => self.settings_toggle(),
            Message::ThemeSet(n) => self.set_theme(&n),
            Message::SoundSet(b) => self.set_sound(b),
            Message::VolumeSet(n) => self.set_volume(n),
            Message::SplashSet(m) => self.set_splash(m),
            Message::AutolockSet(n) => self.set_autolock(n),
            Message::ClipSet(n) => self.set_clip(n),
            Message::RevealSet(n) => self.set_reveal(n),
            Message::DatesSet(f) => self.set_dates(f),
            Message::OldDaysSet(n) => self.set_old_days(n),
            Message::GroupToggle(k) => self.toggle_group(k),
            Message::GroupSet(b) => self.set_group(b),
            Message::SegmentsSet(b) => self.set_segments(b),
            Message::LinkOpen(u) => self.open_link(u),
            Message::SortSet(m) => self.set_sort(m),
            Message::OpenUrl => self.open_url(false),
            Message::OpenUrlNow => self.open_url(true),
            Message::CopyUrl => self.copy_secret(Copy::Url),
            Message::Activity => {
                self.unlock_skip();
                if self.screen == Screen::Intro {
                    self.intro_key(false);
                }
                // The login box never loses the caret: a click anywhere puts it back.
                if self.screen == Screen::Login && !self.focus_pending {
                    self.focus_pending = true;
                }
            }
            Message::Search(q) => self.search = q,
            Message::FocusSearch => {
                if self.screen == Screen::Vault {
                    self.mode = Mode::View;
                    task = iced::widget::operation::focus(FieldId::new("search"));
                }
            }
            Message::NewEntry if self.screen == Screen::Vault && self.section == Section::Notes => self.new_note(),
            Message::NewEntry if self.screen == Screen::Vault && self.section == Section::Audit => {
                self.say(Kind::Info, "Open an entry from the list to change its password.");
            }
            Message::NewEntry if self.screen == Screen::Vault && self.section == Section::Files => {
                self.say(Kind::Info, "Drag files, archives or folders onto this window. They are encrypted as they are read.");
            }
            Message::NewEntry => {
                if self.screen == Screen::Vault {
                    self.mode = Mode::Edit(Box::new(Draft::new()));
                    self.selected = None;
                    self.detail = None;
                    self.focus_pending = true;
                }
            }
            Message::EditEntry => {
                if let (Some(id), Some(c)) = (self.selected, self.detail.as_ref()) {
                    let tags = self.items.iter().find(|i| i.id == id).map(|i| i.tags.clone()).unwrap_or_default();
                    self.mode = Mode::Edit(Box::new(Draft::from_entry(id, c, &tags)));
                    self.reveal_until = None;
                    self.hist_shown = None;
                    self.focus_pending = true;
                }
            }
            Message::CancelEdit if self.palette.is_some() => self.palette = None,
            Message::CancelEdit if self.wizard.is_some() => self.import_cancel(),
            Message::CancelEdit if self.section == Section::Notes => self.note_confirm_delete = false,
            Message::CancelEdit if self.section == Section::Files => {
                if self.files.confirm_delete {
                    self.files.confirm_delete = false;
                } else {
                    self.file_close_view();
                }
            }
            Message::CancelEdit if self.settings_open => self.settings_open = false,
            Message::CancelEdit => {
                if !matches!(self.mode, Mode::View) {
                    self.mode = Mode::View;
                    self.shown_until = None;
                }
            }
            Message::AskDelete if self.section == Section::Files => self.file_ask_delete(),
            Message::AskDelete if self.section == Section::Notes => {
                if self.screen == Screen::Vault && self.note.is_some() {
                    self.note_confirm_delete = true;
                }
            }
            Message::AskDelete => {
                if matches!(self.mode, Mode::View) && self.detail.is_some() {
                    self.mode = Mode::ConfirmDelete;
                }
            }
            Message::ConfirmDelete if self.section == Section::Files => {
                if let (true, Some(id)) = (self.files.confirm_delete, self.selected) {
                    self.files.confirm_delete = false;
                    self.files.shown = None;
                    self.send(Command::Delete(id), Purpose::Delete);
                }
            }
            Message::ConfirmDelete if self.section == Section::Notes => {
                if let (true, Some(n)) = (self.note_confirm_delete, self.note.as_ref()) {
                    self.note_confirm_delete = false;
                    match n.id {
                        Some(id) => {
                            self.note = None;
                            self.send(Command::Delete(id), Purpose::Delete);
                        }
                        None => self.note = None,
                    }
                }
            }
            Message::ConfirmDelete => {
                if let (Mode::ConfirmDelete, Some(id)) = (&self.mode, self.selected) {
                    self.mode = Mode::View;
                    self.send(Command::Delete(id), Purpose::Delete);
                }
            }
            Message::SaveEntry if self.section == Section::Notes => self.flush_note(),
            Message::SaveEntry => self.save_entry(),
            Message::Draft(e) => {
                if let Mode::Edit(d) = &mut self.mode {
                    let generated = matches!(e, DraftEdit::Generate);
                    let refused = d.apply(e);
                    if generated {
                        self.shown_until = Some(Instant::now() + self.reveal_for());
                    }
                    if let Some(msg) = refused {
                        self.say(Kind::Err, msg);
                    }
                }
            }
            Message::ShowHistory(i) => {
                self.hist_shown = match self.hist_shown {
                    Some((n, _)) if n == i => None,
                    _ => Some((i, Instant::now() + self.reveal_for())),
                };
            }
            Message::CopyHistory(i) => self.copy_secret(Copy::History(i)),
            Message::Section(s) => {
                self.switch_section(s);
                self.focus_pending = true;
            }
            Message::NoteEdit(a) => self.note_action(a),
            Message::NoteEnter => self.note_enter(),
            Message::NoteCheck => self.note_toggle_check(),
            Message::NoteTags(s) => self.note_tags(s),
            Message::NotePin => self.note_pin(),
            Message::ImportFormat => self.import_format(),
            Message::ImportMap(i) => self.import_map(i),
            Message::ImportDups => self.import_toggle_dups(),
            Message::ImportRemove => self.import_toggle_remove(),
            Message::ImportRun => self.import_run(),
            Message::AuditTab(t) => self.audit_set_tab(t),
            Message::AuditOpen(id) => self.audit_open(id),
            Message::MergeAsk(i) => self.merge_ask = Some(i),
            Message::MergeCancel => self.merge_ask = None,
            Message::MergeDo => self.merge_do(),
            Message::FileToggleRemove => self.file_toggle_remove(),
            Message::FileCancel => self.file_cancel(),
            Message::FileView => self.file_view(),
            Message::FileOpen => self.file_open_ram(),
            Message::FileExport => self.file_export(),
            Message::FileSync => self.file_sync(),
            Message::FileViewAction(a) => self.file_view_action(a),
            Message::PaletteToggle => self.palette_toggle(),
            Message::PaletteClose => self.palette = None,
            Message::PaletteQuery(q) => self.palette_query(q),
            Message::PaletteMove(d) => self.palette_move(d),
            Message::PaletteRun(i) => task = self.palette_run(Some(i)),
            Message::Poll => {
                if self.screen == Screen::Intro {
                    // The blinking prompt needs a clock once the frames stop.
                    self.now = self.now.max(Instant::now());
                }
                self.tick();
                self.ensure_privacy();
                self.drain();
            }
            Message::Submit => self.submit(),
            Message::Select(id) if self.section == Section::Notes => self.open_note(id),
            Message::Select(id) if self.section == Section::Files => self.select_file(id),
            Message::Select(id) => {
                self.selected = Some(id);
                self.mode = Mode::View;
                self.hist_shown = None;
                self.reveal_until = None;
                self.detail = None;
                self.send(Command::GetCredential(id), Purpose::Detail(id));
            }
            Message::LockNow => {
                if self.screen == Screen::Vault {
                    self.send_lock();
                }
            }
            Message::MigrateYes => {
                if let Some(pw) = self.migrate_pw.take() {
                    self.busy = Some("Upgrading the vault...");
                    let path = self.path.clone();
                    self.send(Command::Migrate { path, password: pw }, Purpose::Migrate);
                }
            }
            Message::MigrateNo => {
                self.migrate_pw = None;
                self.go(Screen::Login);
            }
            Message::CloseRequested(id) => {
                self.flush_note();
                self.guard.flush(self.clip.as_mut());
                self.secure_input.set(false);
                // Close the vault properly (finishes pending wipes) before the window goes.
                let rid = self.engine.send(Command::Lock);
                let end = Instant::now() + Duration::from_secs(3);
                while Instant::now() < end {
                    if let Some(Event::Reply { id: got, .. }) = self.engine.recv_timeout(Duration::from_millis(50)) {
                        if got == rid {
                            break;
                        }
                    }
                }
                return iced::window::close(id);
            }
        }
        self.drain();
        if self.focus_pending {
            self.focus_pending = false;
            task = Task::batch([task, self.focus_field()]);
        }
        task
    }

    fn save_entry(&mut self) {
        let Mode::Edit(d) = &self.mode else { return };
        if self.busy.is_some() {
            return;
        }
        if let Some(why) = d.problem() {
            self.say(Kind::Err, why);
            return;
        }
        let (id, cred, tags) = (d.id, d.to_credential(), d.tags_to_store());
        self.send(Command::SaveCredential { id, cred }, Purpose::Save { tags });
    }

    fn submit(&mut self) {
        if self.busy.is_some() || self.unlocking.is_some() {
            return;
        }
        match self.screen {
            Screen::Login => {
                if self.pw.is_empty() {
                    self.say(Kind::Err, "Enter your master password.");
                    return;
                }
                let pw = self.pw.take();
                self.migrate_pw = Some(Zeroizing::new(pw.to_string()));
                self.busy = Some("Unlocking...");
                self.unlock_begin();
                let path = self.path.clone();
                self.send(Command::Unlock { path, password: pw }, Purpose::Unlock);
            }
            Screen::Create => {
                if self.pw.is_empty() {
                    self.say(Kind::Err, "Choose a master password.");
                } else if self.pw.as_str() != self.pw2.as_str() {
                    self.say(Kind::Err, "The two passwords differ.");
                    self.pw2.clear();
                } else {
                    let pw = self.pw.take();
                    self.pw2.clear();
                    self.busy = Some("Deriving the key. This takes about a second...");
                    let path = self.path.clone();
                    self.send(Command::Create { path, password: pw, kdf_ms: 700 }, Purpose::Create);
                }
            }
            _ => {}
        }
    }

    fn drain(&mut self) {
        while let Some(ev) = self.engine.try_recv() {
            match ev {
                Event::Reply { id, reply } => {
                    if let Some(why) = self.pending.remove(&id) {
                        self.on_reply(why, reply);
                    }
                }
                Event::AutoLocked { error } => {
                    self.reset_session();
                    self.go(Screen::Login);
                    let msg = match error {
                        Some(e) => format!("Locked after inactivity. Closing reported: {e}"),
                        None => "Locked after inactivity.".to_string(),
                    };
                    self.say(Kind::Info, msg);
                }
            }
        }
    }

    fn reset_session(&mut self) {
        self.sites.clear();
        self.expanded.clear();
        self.party = None;
        self.unlocking = None;
        // Nothing secret may outlive the session: clipboard (if still ours), revealed text, data.
        self.guard.flush(self.clip.as_mut());
        self.reveal_until = None;
        self.mode = Mode::View;
        self.section = Section::Passwords;
        self.note = None;
        self.note_confirm_delete = false;
        self.files.clear();
        self.wizard = None;
        self.import_rx = None;
        self.audit = None;
        self.palette = None;
        self.hist_shown = None;
        self.shown_until = None;
        self.search.clear();
        self.items.clear();
        self.selected = None;
        self.detail = None;
        self.pending.clear();
        self.migrate_pw = None;
        self.pw.clear();
        self.pw2.clear();
    }

    fn enter_vault(&mut self, info: UnlockInfo) {
        self.items = info.items.into_iter().filter(|i| kept(i)).collect();
        entries::order_by(&mut self.items, self.settings.sort);
        self.selected = None;
        self.detail = None;
        self.sites.clear();
        self.expanded.clear();
        self.send(Command::Sites, Purpose::Sites);
        self.go(Screen::Vault);
        // The user's choice of the idle time (the engine starts with its own default).
        if let Some(n) = self.settings.autolock {
            self.engine.send(Command::SetAutoLock(n));
        }
    }

    fn on_reply(&mut self, why: Purpose, reply: Reply) {
        self.busy = None;
        match (why, reply) {
            (Purpose::Unlock, Reply::Unlocked(info)) => {
                self.migrate_pw = None;
                self.beep(elba_sound::Event::Unlock);
                // With the show on, the vault opens when it ends.
                if let Some(info) = self.unlock_done(info) {
                    self.enter_vault(info);
                    self.say(Kind::Ok, "Unlocked.");
                }
            }
            (Purpose::Unlock, Reply::NeedsMigration) => {
                self.unlocking = None;
                self.go(Screen::Migrate)
            }
            (Purpose::Create, Reply::Unlocked(info)) => {
                self.enter_vault(info);
                self.beep(elba_sound::Event::Unlock);
                self.say(Kind::Ok, "Vault created.");
            }
            (Purpose::Migrate, Reply::Migrated { report, info }) => {
                self.enter_vault(info);
                let b = report.backup.map(|p| p.display().to_string()).unwrap_or_default();
                self.say(Kind::Ok, format!("Upgraded to format 2. Old copy: {b}"));
            }
            (Purpose::Detail(id), Reply::Credential(c)) => {
                if self.selected == Some(id) {
                    self.detail = Some(c);
                }
            }
            (Purpose::Save { tags }, Reply::Saved(id)) => {
                if !self.items.iter().any(|i| i.id == id) {
                    self.beep(elba_sound::Event::Added);
                }
                self.send(Command::SetTags(id, tags), Purpose::Tags(id));
            }
            (Purpose::Tags(id), Reply::Ok) => {
                self.send(Command::List, Purpose::Refresh(Some(id)));
            }
            (Purpose::NoteLoad(id), Reply::Note(text)) => {
                if self.selected == Some(id) {
                    let tags = self.items.iter().find(|i| i.id == id).map(|i| i.tags.clone()).unwrap_or_default();
                    self.note = Some(NoteEdit::new(Some(id), &text, &tags));
                    self.focus_pending = true;
                }
            }
            (Purpose::NoteSave { rev, id, tags }, Reply::Saved(new_id)) => self.note_saved(rev, id, new_id, tags),
            (Purpose::NoteSave { .. }, Reply::Err(e)) => self.note_failed(&e.to_string()),
            (Purpose::NoteTags, Reply::Ok) => self.send(Command::List, Purpose::Relist),
            (Purpose::Relist, Reply::Items(items)) => {
                self.items = items.into_iter().filter(|i| kept(i)).collect();
                entries::order_by(&mut self.items, self.settings.sort);
                self.send(Command::Sites, Purpose::Sites);
            }
            (Purpose::ImportLogins, Reply::Logins(l)) => self.import_logins(l),
            (Purpose::ImportLogins, Reply::Err(e)) => {
                self.import_cancel();
                self.say(Kind::Err, e.to_string());
            }
            (Purpose::ImportRecords, Reply::ImportedMany(n)) => {
                self.beep(elba_sound::Event::Done);
                self.import_done(n)
            }
            (Purpose::Audit, Reply::Audit(r)) => self.audit_got(r),
            (Purpose::Merge(n), Reply::Saved(id)) => {
                self.beep(elba_sound::Event::Done);
                self.merge_ask = None;
                self.audit_quiet = true;
                self.audit_request();
                self.send(Command::List, Purpose::Relist);
                let name = self.items.iter().find(|i| i.id == id).map(|i| i.name.clone()).unwrap_or_default();
                self.say(Kind::Ok, format!("Merged {n} entries into \u{ab}{name}\u{bb}."));
            }
            (Purpose::Merge(_), Reply::Err(e)) => {
                self.merge_ask = None;
                self.say(Kind::Err, e.to_string());
            }
            (Purpose::Sites, Reply::Sites(v)) => self.sites = v.into_iter().map(|s| (s.id, s)).collect(),
            (Purpose::Sites, _) => {}
            (Purpose::FileImport, Reply::Imported { id, removed }) => self.file_imported(id, removed),
            (Purpose::FileImport, Reply::Err(e)) => self.file_import_failed(e),
            (Purpose::FileExport, Reply::Exported(p)) => self.file_exported(p),
            (Purpose::FileRead { id, name, kind }, Reply::Bytes(b)) => self.file_read(id, name, kind, b),
            (Purpose::FileOpen, Reply::SessionOpened { path, .. }) => self.file_opened(path),
            (Purpose::FileOpen, Reply::Err(e)) => self.file_open_failed(e),
            (Purpose::FileSync, Reply::SessionSynced { changed, .. }) => self.file_synced(changed),
            (Purpose::FileSync, Reply::Err(e)) => self.file_sync_failed(e),
            (Purpose::FileExport | Purpose::FileRead { .. }, Reply::Err(e)) => self.file_failed(e),
            (Purpose::ImportMore, Reply::Saved(_)) => {}
            (Purpose::ImportLast, Reply::Saved(id)) => {
                self.send(Command::List, Purpose::Refresh(Some(id)));
            }
            (Purpose::Delete, Reply::Ok) => {
                self.selected = None;
                self.detail = None;
                self.send(Command::List, Purpose::Refresh(None));
                self.beep(elba_sound::Event::Deleted);
                self.say(Kind::Ok, "Deleted.");
            }
            (Purpose::Refresh(select), Reply::Items(items)) => {
                self.items = items.into_iter().filter(|i| kept(i)).collect();
                entries::order_by(&mut self.items, self.settings.sort);
                self.send(Command::Sites, Purpose::Sites);
                self.mode = Mode::View;
                if let Some(id) = select {
                    self.selected = Some(id);
                    self.detail = None;
                    self.send(Command::GetCredential(id), Purpose::Detail(id));
                    let note = self.refresh_note.take().unwrap_or_else(|| "Saved.".to_string());
                    self.say(Kind::Ok, note);
                }
            }
            (Purpose::Lock, _) => {
                self.beep(elba_sound::Event::Lock);
                self.reset_session();
                self.go(Screen::Login);
                let note = self.lock_note.take().unwrap_or("Locked.");
                self.say(Kind::Info, note);
            }
            (why, Reply::Err(e)) => {
                self.migrate_pw = None;
                self.unlocking = None;
                let text = match e {
                    Error::WrongPasswordOrCorrupt => "Wrong password, or this is not a vault file.".to_string(),
                    Error::Locked => "The vault is open in another process.".to_string(),
                    e => e.to_string(),
                };
                if matches!(why, Purpose::Migrate) {
                    self.go(Screen::Login);
                }
                self.beep(elba_sound::Event::Error);
                self.say(Kind::Err, text);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ subscriptions

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            iced::event::listen_with(|event, _status, _window| match event {
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    // Cmd on macOS, Ctrl elsewhere: L lock, Shift+C copy password, Shift+L copy login.
                    let k = match key.as_ref() {
                        iced::keyboard::Key::Character(c) => c.to_lowercase(),
                        _ => String::new(),
                    };
                    use iced::keyboard::{key::Named, Key};
                    if matches!(key.as_ref(), Key::Named(Named::Enter)) {
                        Some(Message::Enter)
                    } else if matches!(key.as_ref(), Key::Named(Named::ArrowDown)) {
                        Some(Message::PaletteMove(1))
                    } else if matches!(key.as_ref(), Key::Named(Named::ArrowUp)) {
                        Some(Message::PaletteMove(-1))
                    } else if matches!(key.as_ref(), Key::Named(Named::Escape)) {
                        Some(Message::CancelEdit)
                    } else if modifiers.command() && matches!(key.as_ref(), Key::Named(Named::Backspace | Named::Delete)) {
                        Some(Message::AskDelete)
                    } else if modifiers.command() {
                        match (k.as_str(), modifiers.shift()) {
                            ("l", false) => Some(Message::LockNow),
                            ("n", false) => Some(Message::NewEntry),
                            ("k", false) => Some(Message::PaletteToggle),
                            (",", false) => Some(Message::SettingsToggle),
                            ("1", false) => Some(Message::Section(Section::Passwords)),
                            ("2", false) => Some(Message::Section(Section::Notes)),
                            ("3", false) => Some(Message::Section(Section::Files)),
                            ("4", false) => Some(Message::Section(Section::Audit)),
                            ("f", false) => Some(Message::FocusSearch),
                            ("s", false) => Some(Message::SaveEntry),
                            ("c", true) => Some(Message::CopyPassword),
                            ("l", true) => Some(Message::CopyLogin),
                            ("u", true) => Some(Message::CopyUrl),
                            ("o", true) => Some(Message::CopyCode),
                            _ => Some(Message::Activity),
                        }
                    } else {
                        Some(Message::Activity)
                    }
                }
                iced::Event::Window(iced::window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => Some(Message::Mods(m.command())),
                iced::Event::Keyboard(_) | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
                    Some(Message::Activity)
                }
                _ => None,
            }),
            iced::window::close_requests().map(Message::CloseRequested),
        ];
        let animating = match self.screen {
            Screen::Vault => self.party.is_some(),
            Screen::Intro => self.intro_running(),
            _ => self.unlocking.is_some() || !logo::is_done(self.logo_t()),
        };
        if animating {
            subs.push(iced::window::frames().map(Message::Frame));
        }
        if !self.pending.is_empty() || self.busy.is_some() || self.qr_rx.is_some() || self.files.busy() || self.import_rx.is_some() {
            subs.push(ticker(80));
        } else if self.reveal_until.is_some()
            || self.screen == Screen::Intro
            || self.hist_shown.is_some()
            || self.note.as_ref().map_or(false, |n| n.dirty())
            || matches!(&self.mode, Mode::Edit(d) if d.shown.is_some())
        {
            subs.push(ticker(500));
        } else if self.screen == Screen::Vault {
            subs.push(ticker(530));
        }
        Subscription::batch(subs)
    }

    // ------------------------------------------------------------------ view

    pub fn view(&self) -> Element<'_, Message> {
        let body: Element<Message> = match self.screen {
            Screen::Intro => self.view_intro(),
            Screen::Login if self.unlocking.is_some() => self.view_unlock(),
            Screen::Login => self.view_login(),
            Screen::Create => self.view_create(),
            Screen::Migrate => self.view_migrate(),
            Screen::Vault => self.view_vault(),
        };
        let body = if self.screen == Screen::Vault && self.party.is_some() {
            self.party_view()
        } else if self.screen == Screen::Vault {
            self.settings_view(self.palette_view(body))
        } else {
            body
        };
        container(column![body, self.status_line()])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(bg().into()), ..Default::default() })
            .into()
    }

    fn status_line(&self) -> Element<'_, Message> {
        let (msg, color) = match (&self.busy, &self.status) {
            (Some(b), _) => ((*b).to_string(), a2()),
            (None, Some((t, Kind::Err))) => (t.clone(), err()),
            (None, Some((t, Kind::Ok))) => (t.clone(), mint()),
            (None, Some((t, Kind::Info))) => (t.clone(), a2()),
            _ => (String::new(), a3()),
        };
        // A block cursor after the message, blinking like the one of an old terminal.
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let cursor = if (ms / 530) % 2 == 0 { "\u{2588}" } else { " " };
        container(row![text(" ELBA/SAY ~E ").size(13).color(a3()), text(msg).size(13).color(color), text(format!(" {cursor}")).size(13).color(mint())])
            .padding([8, 16])
            .width(Length::Fill)
            .style(|_| container::Style {
                border: Border { color: theme::line(), width: 0.0, radius: 0.0.into() },
                background: Some(theme::surface().into()),
                ..Default::default()
            })
            .into()
    }

    fn logo_view(&self) -> Element<'_, Message> {
        self.art_view(logo::frame(self.logo_t()))
    }

    fn art_view(&self, frame: Vec<Vec<logo::Cell>>) -> Element<'_, Message> {
        let mut rows = column![].spacing(0);
        for line in frame {
            let mut spans: Vec<iced::widget::text::Span<'_, (), iced::Font>> = Vec::new();
            let mut cur = String::new();
            let mut col: Option<Color> = None;
            for (ch, c) in line {
                if col.map_or(false, |k| k != c) {
                    spans.push(span(std::mem::take(&mut cur)).color(col.unwrap()));
                }
                col = Some(c);
                cur.push(ch);
            }
            if let Some(c) = col {
                spans.push(span(cur).color(c));
            }
            rows = rows.push(rich_text(spans).size(13).line_height(1.05));
        }
        rows.into()
    }

    fn masked_field<'a>(
        &'a self,
        label: &'a str,
        filled: bool,
        id: &'static str,
        on_edit: fn(SecretEdit) -> Message,
        on_submit: Message,
        label_w: Option<f32>,
    ) -> Element<'a, Message> {
        // A box, so it is plain where to type; the caret is always there, as in a terminal.
        let input = secret_input(filled, on_edit)
            .framed("master password")
            .sticky(label_w.is_none()) // login: one field, it always keeps the caret
            .id(FieldId::new(id))
            .on_submit(on_submit)
            .width(Length::Fixed(FIELD_W + 150.0));
        row![container(text(label).size(16).color(a1())).width(label_w.map_or(Length::Shrink, Length::Fixed)), input]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
    }

    fn centered<'a>(&self, inner: Element<'a, Message>) -> Element<'a, Message> {
        container(inner).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into()
    }

    /// First start: HELLO, a pause, the ELBA logo, then the four lines typed under it.
    fn view_intro(&self) -> Element<'_, Message> {
        let t = self.anim_t();
        if t < art::POST_SECS {
            return self.view_post(t);
        }
        let t = t - art::POST_SECS;
        let frame = if t < art::HELLO_SECS { logo::hello_frame(t) } else { logo::frame(t - art::HELLO_SECS) };
        let say_t = t - art::HELLO_SECS - art::SWEEP_SECS;
        // Every row always exists, so the picture does not jump while the lines appear.
        let mut lines = column![].spacing(8);
        for (i, (vis, active)) in art::say_progress(say_t.max(0.0)).into_iter().enumerate() {
            let started = say_t > 0.0 && (vis > 0 || active);
            let shown: String = if started { art::SAY[i].chars().take(vis).collect() } else { String::new() };
            let prefix = if started { art::SAY_PREFIX } else { "" };
            lines = lines.push(row![text(prefix).size(14).color(a1()), text(shown).size(14).color(a3())]);
        }
        let done = !self.intro_running();
        let blink_on = (self.anim_t() * 2.0) as u32 % 2 == 0;
        let prompt = if done && blink_on { " Proceed...  (Enter)" } else { "" };
        let col = column![
            self.art_view(frame),
            text("").size(10),
            container(lines).width(Length::Fixed(540.0)),
            text("").size(6),
            container(text(prompt).size(14).color(a4())).width(Length::Fixed(540.0)),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        self.centered(col.into())
    }

    /// The power-on self-test: a column of checks, left-aligned, like a workstation booting.
    fn view_post(&self, t: f32) -> Element<'_, Message> {
        let mut col = column![].spacing(2);
        for (i, l) in art::post_lines(t).into_iter().enumerate() {
            let c = if i == 0 { lav() } else { a1() };
            col = col.push(text(if l.is_empty() { " ".to_string() } else { l }).size(15).color(c));
        }
        self.centered(container(col).width(Length::Fixed(540.0)).into())
    }

    fn view_login(&self) -> Element<'_, Message> {
        let col = column![
            self.logo_view(),
            text("").size(10),
            text("Your data is kept confidential through Elba.").size(14).color(a3()),
            text("").size(10),
            self.masked_field("ELBA/LOGIN ~E", !self.pw.is_empty(), "pw", Message::PwEdit, Message::Submit, None),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        self.centered(col.into())
    }

    fn view_create(&self) -> Element<'_, Message> {
        let col = column![
            self.logo_view(),
            text("").size(10),
            text("First start: choose a master password. There is no reset. If you forget it, the data is gone.")
                .size(14)
                .color(a3()),
            text("").size(10),
            self.masked_field("Master password:", !self.pw.is_empty(), "pw", Message::PwEdit, Message::FocusSecond, Some(LABEL_W)),
            self.masked_field("Repeat password:", !self.pw2.is_empty(), "pw2", Message::Pw2Edit, Message::Submit, Some(LABEL_W)),
        ]
        .spacing(8)
        .align_x(Alignment::Center);
        self.centered(col.into())
    }

    fn view_migrate(&self) -> Element<'_, Message> {
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let col = column![
            text("ELBA/UPGRADE").size(18).color(lav()),
            text("This vault was made by Elba 2.0 (format 1).").size(15).color(a1()),
            text(format!("Elba will first copy it to {name}.v1.bak, then upgrade it to format 2.")).size(15).color(a1()),
            text("Elba 2.0 cannot open the upgraded file. The copy still opens with your current password.")
                .size(14)
                .color(a3()),
            row![
                self.action("Upgrade", Message::MigrateYes, true),
                self.action("Cancel", Message::MigrateNo, false)
            ]
            .spacing(12),
        ]
        .spacing(14)
        .align_x(Alignment::Center);
        self.centered(col.into())
    }

    /// Electric blue = the thing you can press. Primary: solid blue, white text.
    fn action<'a>(&self, label: impl iced::widget::text::IntoFragment<'a>, msg: Message, primary: bool) -> Element<'a, Message> {
        button(text(label).size(15).color(a4()))
            .padding([8, 20])
            .on_press(msg)
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let bg = if primary { Some(if hover { theme::mix(blue(), a4(), 0.12) } else { blue() }.into()) } else { None };
                button::Style {
                    background: bg,
                    text_color: a4(),
                    border: Border { color: if primary { blue() } else if hover { a4() } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    ..Default::default()
                }
            })
            .into()
    }

    fn section_label<'a>(&self, n: &'a str, name: &'a str) -> Element<'a, Message> {
        column![
            row![text(n).size(13).color(lav()), text(name).size(13).color(a3())].spacing(12),
            container(text("")).width(Length::Fill).height(Length::Fixed(1.0)).style(|_| container::Style {
                background: Some(theme::line().into()),
                ..Default::default()
            }),
        ]
        .spacing(8)
        .into()
    }
}
