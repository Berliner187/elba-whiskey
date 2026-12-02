use crate::logo;
use crate::theme::{self, A1, A2, A3, A4, BG, BLUE, ERR, LAV, MINT};
use elba_app::art;
use elba_app::secret::{SecretBuf, SecretEdit};
use crate::secret_input::secret_input;
use elba_app::policy::{ClipGuard, Clipboard, SleepDetector};
use elba_app::{Command, Engine, EngineOptions, Event, Reply, UnlockInfo};
use elba_core::items::Credential;
use elba_core::{Error, ItemId, ItemInfo, ItemKind};
use iced::widget::Id as FieldId;
use iced::widget::{button, column, container, row, rich_text, scrollable, span, text};
use iced::{Alignment, Border, Color, Element, Length, Subscription, Task};
use std::collections::HashMap;
use std::path::PathBuf;
use elba_platform::clipboard::SystemClipboard;
use elba_platform::screen::{self, SecureInput};
use std::time::{Duration, Instant, SystemTime};
use zeroize::Zeroizing;

/// How long a revealed password stays on screen.
const REVEAL_SECS: u64 = 10;
/// How long a copied secret stays on the clipboard.
const CLIP_SECS: u32 = 20;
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
}

enum Purpose {
    Unlock,
    Create,
    Migrate,
    Detail(ItemId),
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
    /// The Enter key (also counts as activity).
    Enter,
    FocusSecond,
    CopyPassword,
    CopyLogin,
    Reveal,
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
    lock_note: Option<&'static str>,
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

impl Elba {
    pub fn boot() -> (Elba, Task<Message>) {
        let app = Elba::new(elba_platform::paths::data_dir().join("vault.elba"), EngineOptions::default());
        let focus = app.focus_field();
        (app, focus)
    }

    pub fn new(path: PathBuf, opts: EngineOptions) -> Elba {
        Elba::with_clipboard(path, opts, Box::new(SystemClipboard), CLIP_SECS)
    }

    /// The clipboard is injected so tests can watch what would be copied and cleared.
    pub fn with_clipboard(path: PathBuf, opts: EngineOptions, clip: Box<dyn Clipboard>, clip_secs: u32) -> Elba {
        let now = Instant::now();
        let screen = if path.exists() { Screen::Login } else { Screen::Intro };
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
            lock_note: None,
            busy: None,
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

    pub fn status_text(&self) -> Option<&str> {
        self.status.as_ref().map(|(t, _)| t.as_str())
    }

    pub fn item_names(&self) -> Vec<&str> {
        self.items.iter().map(|i| i.name.as_str()).collect()
    }

    pub fn detail_service(&self) -> Option<&str> {
        self.detail.as_ref().map(|c| c.service.as_str())
    }

    pub fn first_item(&self) -> Option<ItemId> {
        self.items.first().map(|i| i.id)
    }

    /// Seconds since the logo animation started.
    pub fn anim_t(&self) -> f32 {
        self.now.saturating_duration_since(self.t0).as_secs_f32()
    }

    fn say(&mut self, kind: Kind, text: impl Into<String>) {
        self.status = Some((text.into(), kind));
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
        if self.sleep.slept(SystemTime::now(), now) && self.screen == Screen::Vault {
            self.lock_note = Some("Locked after sleep.");
            self.send(Command::Lock, Purpose::Lock);
        } else if self.screen == Screen::Vault && (self.session_locked)() && !self.pending.values().any(|p| matches!(p, Purpose::Lock)) {
            // S19: the screen was locked (or another user switched in) while the vault was open.
            self.lock_note = Some("Locked with the screen.");
            self.send(Command::Lock, Purpose::Lock);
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
            self.go(Screen::Create);
            let settled = Duration::from_secs_f32(art::SETTLE_SECS + 0.01);
            self.t0 = self.now.checked_sub(settled).unwrap_or(self.t0);
        }
    }

    fn copy_secret(&mut self, what: Copy) {
        let now = Instant::now();
        let res = self.detail.as_ref().map(|c| {
            let text = match what {
                Copy::Password => &c.password,
                Copy::Login => &c.login,
            };
            self.guard.copy(self.clip.as_mut(), text, now)
        });
        match res {
            Some(Ok(())) => {
                let msg = match what {
                    Copy::Password => format!("Password copied. It leaves the clipboard in {CLIP_SECS} s."),
                    Copy::Login => format!("Login copied. It leaves the clipboard in {CLIP_SECS} s."),
                };
                self.say(Kind::Ok, msg);
            }
            Some(Err(e)) => self.say(Kind::Err, format!("Cannot copy: {e}")),
            None => self.say(Kind::Info, "Select a service first."),
        }
    }

    // ------------------------------------------------------------------ update

    pub fn update(&mut self, m: Message) -> Task<Message> {
        let mut task = Task::none();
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
                self.ensure_privacy();
            }
            Message::FocusSecond => task = iced::widget::operation::focus(FieldId::new("pw2")),
            Message::CopyPassword => self.copy_secret(Copy::Password),
            Message::CopyLogin => self.copy_secret(Copy::Login),
            Message::Reveal => {
                self.reveal_until = if self.reveal_until.is_some() || self.detail.is_none() {
                    None
                } else {
                    Some(Instant::now() + Duration::from_secs(REVEAL_SECS))
                };
            }
            Message::Enter => {
                match self.screen {
                    Screen::Intro => self.intro_key(true),
                    _ => return self.update(Message::Activity),
                }
            }
            Message::Activity => {
                self.ensure_privacy();
                if self.screen == Screen::Intro {
                    self.intro_key(false);
                }
                if self.screen == Screen::Vault && self.last_touch.elapsed() > Duration::from_secs(1) {
                    self.last_touch = Instant::now();
                    self.engine.send(Command::Touch);
                }
            }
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
            Message::Select(id) => {
                self.selected = Some(id);
                self.detail = None;
                self.send(Command::GetCredential(id), Purpose::Detail(id));
            }
            Message::LockNow => {
                if self.screen == Screen::Vault {
                    self.send(Command::Lock, Purpose::Lock);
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

    fn submit(&mut self) {
        if self.busy.is_some() {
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
        // Nothing secret may outlive the session: clipboard (if still ours), revealed text, data.
        self.guard.flush(self.clip.as_mut());
        self.reveal_until = None;
        self.items.clear();
        self.selected = None;
        self.detail = None;
        self.pending.clear();
        self.migrate_pw = None;
        self.pw.clear();
        self.pw2.clear();
    }

    fn enter_vault(&mut self, info: UnlockInfo) {
        self.items = info.items.into_iter().filter(|i| i.kind == ItemKind::Credential).collect();
        self.selected = None;
        self.detail = None;
        self.go(Screen::Vault);
    }

    fn on_reply(&mut self, why: Purpose, reply: Reply) {
        self.busy = None;
        match (why, reply) {
            (Purpose::Unlock, Reply::Unlocked(info)) => {
                self.migrate_pw = None;
                self.enter_vault(info);
                self.say(Kind::Ok, "Unlocked.");
            }
            (Purpose::Unlock, Reply::NeedsMigration) => self.go(Screen::Migrate),
            (Purpose::Create, Reply::Unlocked(info)) => {
                self.enter_vault(info);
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
            (Purpose::Lock, _) => {
                self.reset_session();
                self.go(Screen::Login);
                let note = self.lock_note.take().unwrap_or("Locked.");
                self.say(Kind::Info, note);
            }
            (why, Reply::Err(e)) => {
                self.migrate_pw = None;
                let text = match e {
                    Error::WrongPasswordOrCorrupt => "Wrong password, or this is not a vault file.".to_string(),
                    Error::Locked => "The vault is open in another process.".to_string(),
                    e => e.to_string(),
                };
                if matches!(why, Purpose::Migrate) {
                    self.go(Screen::Login);
                }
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
                    if matches!(key.as_ref(), iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter)) {
                        Some(Message::Enter)
                    } else if modifiers.command() {
                        match (k.as_str(), modifiers.shift()) {
                            ("l", false) => Some(Message::LockNow),
                            ("c", true) => Some(Message::CopyPassword),
                            ("l", true) => Some(Message::CopyLogin),
                            _ => Some(Message::Activity),
                        }
                    } else {
                        Some(Message::Activity)
                    }
                }
                iced::Event::Keyboard(_) | iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
                    Some(Message::Activity)
                }
                _ => None,
            }),
            iced::window::close_requests().map(Message::CloseRequested),
        ];
        let animating = match self.screen {
            Screen::Vault => false,
            Screen::Intro => self.intro_running(),
            _ => !logo::is_done(self.anim_t()),
        };
        if animating {
            subs.push(iced::window::frames().map(Message::Frame));
        }
        if !self.pending.is_empty() || self.busy.is_some() {
            subs.push(ticker(80));
        } else if self.reveal_until.is_some() || self.screen == Screen::Intro {
            subs.push(ticker(500));
        } else if self.screen == Screen::Vault {
            subs.push(ticker(1000));
        }
        Subscription::batch(subs)
    }

    // ------------------------------------------------------------------ view

    pub fn view(&self) -> Element<'_, Message> {
        let body: Element<Message> = match self.screen {
            Screen::Intro => self.view_intro(),
            Screen::Login => self.view_login(),
            Screen::Create => self.view_create(),
            Screen::Migrate => self.view_migrate(),
            Screen::Vault => self.view_vault(),
        };
        container(column![body, self.status_line()])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style { background: Some(BG.into()), ..Default::default() })
            .into()
    }

    fn status_line(&self) -> Element<'_, Message> {
        let (msg, color) = match (&self.busy, &self.status) {
            (Some(b), _) => ((*b).to_string(), A2),
            (None, Some((t, Kind::Err))) => (t.clone(), ERR),
            (None, Some((t, Kind::Ok))) => (t.clone(), MINT),
            (None, Some((t, Kind::Info))) => (t.clone(), A2),
            _ => (String::new(), A3),
        };
        container(row![text(" ELBA/SAY ~E ").size(13).color(A3), text(msg).size(13).color(color)])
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
        self.art_view(logo::frame(self.anim_t()))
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
        // No frame: the prompt and the caret say where to type, as in a terminal.
        let input = secret_input(filled, on_edit).id(FieldId::new(id)).on_submit(on_submit).width(Length::Fixed(FIELD_W));
        row![container(text(label).size(16).color(A1)).width(label_w.map_or(Length::Shrink, Length::Fixed)), input]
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
        let frame = if t < art::HELLO_SECS { logo::hello_frame(t) } else { logo::frame(t - art::HELLO_SECS) };
        let say_t = t - art::HELLO_SECS - art::SWEEP_SECS;
        // Every row always exists, so the picture does not jump while the lines appear.
        let mut lines = column![].spacing(8);
        for (i, (vis, active)) in art::say_progress(say_t.max(0.0)).into_iter().enumerate() {
            let started = say_t > 0.0 && (vis > 0 || active);
            let shown: String = if started { art::SAY[i].chars().take(vis).collect() } else { String::new() };
            let prefix = if started { art::SAY_PREFIX } else { "" };
            lines = lines.push(row![text(prefix).size(14).color(A1), text(shown).size(14).color(A3)]);
        }
        let done = !self.intro_running();
        let blink_on = (self.anim_t() * 2.0) as u32 % 2 == 0;
        let prompt = if done && blink_on { " Proceed...  (Enter)" } else { "" };
        let col = column![
            self.art_view(frame),
            text("").size(10),
            container(lines).width(Length::Fixed(540.0)),
            text("").size(6),
            container(text(prompt).size(14).color(A4)).width(Length::Fixed(540.0)),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        self.centered(col.into())
    }

    fn view_login(&self) -> Element<'_, Message> {
        let col = column![
            self.logo_view(),
            text("").size(10),
            text("Your data is kept confidential through Elba.").size(14).color(A3),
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
                .color(A3),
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
            text("ELBA/UPGRADE").size(18).color(LAV),
            text("This vault was made by Elba 2.0 (format 1).").size(15).color(A1),
            text(format!("Elba will first copy it to {name}.v1.bak, then upgrade it to format 2.")).size(15).color(A1),
            text("Elba 2.0 cannot open the upgraded file. The copy still opens with your current password.")
                .size(14)
                .color(A3),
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
    fn action<'a>(&self, label: &'a str, msg: Message, primary: bool) -> Element<'a, Message> {
        button(text(label).size(15).color(A4))
            .padding([8, 20])
            .on_press(msg)
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let bg = if primary { Some(if hover { theme::mix(BLUE, A4, 0.12) } else { BLUE }.into()) } else { None };
                button::Style {
                    background: bg,
                    text_color: A4,
                    border: Border { color: if primary { BLUE } else if hover { A4 } else { theme::line() }, width: 1.0, radius: 0.0.into() },
                    ..Default::default()
                }
            })
            .into()
    }

    fn section_label<'a>(&self, n: &'a str, name: &'a str) -> Element<'a, Message> {
        column![
            row![text(n).size(13).color(LAV), text(name).size(13).color(A3)].spacing(12),
            container(text("")).width(Length::Fill).height(Length::Fixed(1.0)).style(|_| container::Style {
                background: Some(theme::line().into()),
                ..Default::default()
            }),
        ]
        .spacing(8)
        .into()
    }

    fn view_vault(&self) -> Element<'_, Message> {
        let sidebar = column![
            self.section_label("01", "PASSWORDS"),
            text("notes/   soon").size(14).color(theme::mix(BG, A3, 0.6)),
            text("files/   soon").size(14).color(theme::mix(BG, A3, 0.6)),
            container(text("")).height(Length::Fill),
            self.action("Lock  \u{2318}L", Message::LockNow, false),
        ]
        .spacing(10)
        .width(Length::Fixed(190.0))
        .height(Length::Fill);

        let mut list = column![].spacing(2);
        for it in &self.items {
            let selected = self.selected == Some(it.id);
            let id = it.id;
            list = list.push(
                button(text(it.name.clone()).size(15).color(if selected { A4 } else { A1 }))
                    .width(Length::Fill)
                    .padding([6, 10])
                    .on_press(Message::Select(id))
                    .style(move |_, status| {
                        let hover = matches!(status, button::Status::Hovered);
                        button::Style {
                            background: if selected { Some(BLUE.into()) } else if hover { Some(theme::surface().into()) } else { None },
                            text_color: A4,
                            border: Border::default(),
                            ..Default::default()
                        }
                    }),
            );
        }
        if self.items.is_empty() {
            list = list.push(text("No passwords yet.").size(14).color(A3));
        }
        let middle = column![self.section_label("", "SERVICES"), scrollable(list).height(Length::Fill)]
            .spacing(10)
            .width(Length::Fixed(310.0))
            .height(Length::Fill);

        row![
            container(sidebar).padding(20),
            container(middle).padding([20, 10]),
            container(self.detail_view()).padding(20).width(Length::Fill),
        ]
        .height(Length::Fill)
        .into()
    }

    fn detail_view(&self) -> Element<'_, Message> {
        let Some(c) = &self.detail else {
            return column![self.section_label("", "DETAILS"), text("Select a service.").size(14).color(A3)].spacing(10).into();
        };
        let field = |label: &'static str, value: String| -> Element<'_, Message> {
            row![text(format!("{label:<10}")).size(15).color(A3), text(value).size(15).color(A4)].spacing(8).into()
        };
        let mut col = column![
            text(c.service.clone()).size(26).color(A4),
            container(text("")).height(Length::Fixed(6.0)),
            field("Login", c.login.clone()),
            field(
                "Password",
                if self.reveal_until.is_some() { c.password.clone() } else { "\u{2022}".repeat(8) },
            ),
        ]
        .spacing(8);
        if !c.url.is_empty() {
            col = col.push(field("URL", c.url.clone()));
        }
        if !c.notes.is_empty() {
            col = col.push(field("Notes", c.notes.clone()));
        }
        col = col.push(container(text("")).height(Length::Fixed(10.0)));
        col = col.push(
            row![
                self.action(if self.reveal_until.is_some() { "Hide" } else { "Reveal 10 s" }, Message::Reveal, false),
                self.action("Copy password", Message::CopyPassword, true),
                self.action("Copy login", Message::CopyLogin, false),
            ]
            .spacing(10),
        );
        col = col.push(text("\u{2318}\u{21E7}C copy password    \u{2318}\u{21E7}L copy login").size(13).color(A3));
        col = col.push(text(format!("What you copy leaves the clipboard after {CLIP_SECS} s.")).size(13).color(A3));
        col.into()
    }
}
