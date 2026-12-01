use super::*;
use crate::decor::Decor;
use crate::util::{fmt_ts, human, mmss};
use elba_core::archive;
use elba_core::session::{open_item_with, sync_back_with};
use std::fs;
use std::io::{self, Read, Write};
use elba_platform::fs::{OpenOptionsExt, NOFOLLOW};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
}

impl Progress {
    fn cb(&self) -> impl Fn(u64) -> bool + Sync + '_ {
        move |n| {
            self.done.store(n.min(self.total.load(Ordering::Relaxed).max(n)), Ordering::Relaxed);
            !self.cancel.load(Ordering::Relaxed)
        }
    }
}

struct Counting<'a, T> {
    inner: T,
    p: &'a Progress,
    n: u64,
}

impl<T: Read> Read for Counting<'_, T> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.p.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Other, "cancelled"));
        }
        let k = self.inner.read(b)?;
        self.n += k as u64;
        self.p.done.store(self.n, Ordering::Relaxed);
        Ok(k)
    }
}

impl<T: Write> Write for Counting<'_, T> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.p.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Other, "cancelled"));
        }
        let k = self.inner.write(b)?;
        self.n += k as u64;
        self.p.done.store(self.n, Ordering::Relaxed);
        Ok(k)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub enum JobResult {
    Imported { removed: Result<(), String> },
    Exported { path: PathBuf },
    Opened { dir: SecureDir, open: Open },
    Synced { dir: SecureDir, open: Open, changed: bool },
    Failed { err: Error, session: Option<(SecureDir, Open)> },
}

pub struct Job {
    handle: Option<std::thread::JoinHandle<(Vault, JobResult)>>,
    progress: Arc<Progress>,
    title: &'static str,
    label: String,
    decor: Decor,
    t0: f32,
    cancelling: bool,
    sync: Option<bool>, // Some(close_after) for session sync jobs
    open_name: Option<String>,
    rate: f32,
    last_done: u64,
}

pub struct SessionState {
    pub(super) dir: SecureDir,
    pub(super) open: Open,
    pub(super) name: String,
}

// ---------------------------------------------------------------------- helpers

/// Accepts what terminals paste on drag-and-drop: quotes, backslash-escaped spaces, `~/`.
pub fn parse_user_path(s: &str) -> PathBuf {
    let t = s.trim();
    let t = if t.len() >= 2 && ((t.starts_with('\'') && t.ends_with('\'')) || (t.starts_with('"') && t.ends_with('"'))) {
        &t[1..t.len() - 1]
    } else {
        t
    };
    let mut out = String::new();
    let mut esc = false;
    for c in t.chars() {
        if esc {
            out.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else {
            out.push(c);
        }
    }
    if out == "~" || out.starts_with("~/") {
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(out.trim_start_matches('~').trim_start_matches('/'));
        }
    }
    PathBuf::from(out)
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    dir.join(format!("{stem}-{}{ext}", std::process::id()))
}

fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let c: String = last.chars().filter(|c| !c.is_control()).collect();
    match c.trim() {
        "" | "." | ".." => "item".into(),
        s => s.chars().take(200).collect(),
    }
}

fn tree_bytes(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.is_file() {
        m.len()
    } else if m.is_dir() {
        fs::read_dir(p).map(|rd| rd.flatten().map(|e| tree_bytes(&e.path())).sum()).unwrap_or(0)
    } else {
        0
    }
}

/// Overwrite with zeros, then unlink. On SSDs and copy-on-write file systems (APFS) this does
/// NOT guarantee the old data is unrecoverable.
fn remove_original(p: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(p)?;
    if m.is_dir() {
        for e in fs::read_dir(p)? {
            remove_original(&e?.path())?;
        }
        fs::remove_dir(p)
    } else if m.is_file() {
        if let Ok(mut f) = fs::OpenOptions::new().write(true).open(p) {
            let zeros = vec![0u8; 1 << 20];
            let mut left = m.len();
            while left > 0 {
                let n = left.min(zeros.len() as u64) as usize;
                if f.write_all(&zeros[..n]).is_err() {
                    break;
                }
                left -= n as u64;
            }
            let _ = f.sync_all();
        }
        fs::remove_file(p)
    } else {
        fs::remove_file(p)
    }
}

fn launch(path: &Path) -> bool {
    // Windows has no secure sessions yet, so this is only reached on macOS and Linux.
    let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(cmd)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

fn bar(frac: f32, width: usize) -> String {
    let filled = (frac.clamp(0.0, 1.0) * width as f32) as usize;
    format!("{}{}", "\u{2588}".repeat(filled), "\u{2591}".repeat(width - filled))
}

impl App {
    // ------------------------------------------------------------------ listing

    pub(super) fn enter_files(&mut self) {
        self.file_sel = 0;
        self.load_files();
        self.go(Screen::Files);
    }

    pub(super) fn load_files(&mut self) {
        let Some(v) = &self.vault else { return };
        let mut f: Vec<FileRow> = v
            .list()
            .into_iter()
            .filter(|i| matches!(i.kind, ItemKind::File | ItemKind::Folder))
            .map(|i| FileRow { id: i.id, name: i.name, kind: i.kind, size: i.size, modified: i.modified })
            .collect();
        f.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.files = f;
        if self.file_sel >= self.files.len() {
            self.file_sel = self.files.len().saturating_sub(1);
        }
    }

    fn selected_file(&self) -> Option<&FileRow> {
        self.files.get(self.file_sel)
    }

    pub(super) fn key_files(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Esc => {
                self.input.clear();
                self.go(Screen::Resources);
            }
            KeyCode::Up => {
                self.input.clear();
                self.file_sel = self.file_sel.saturating_sub(1);
            }
            KeyCode::Down => {
                self.input.clear();
                if self.file_sel + 1 < self.files.len() {
                    self.file_sel += 1;
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Enter => {
                if !self.input.is_empty() {
                    match self.input.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|n| *n < self.files.len()) {
                        Some(n) => self.file_sel = n,
                        None => self.say(Kind::Err, "No such item."),
                    }
                    self.input.clear();
                } else if let Some(id) = self.selected_file().map(|f| f.id) {
                    self.start_session_open(id);
                }
            }
            KeyCode::Char('-') => {}
            KeyCode::Char(c) if c.is_ascii_digit() => {
                if self.input.len() < 6 {
                    self.input.push(c);
                }
            }
            KeyCode::Char(c) => {
                let target = self.selected_file().map(|f| f.id);
                match c.to_ascii_uppercase() {
                    'I' => {
                        self.form = Form::new(vec![
                            Field::new("Path to encrypt:", false),
                            Field::new("Remove the original afterwards? (y/N):", false),
                        ]);
                        self.go(Screen::FileImport);
                    }
                    'E' => match target {
                        Some(id) => {
                            self.file_target = Some(id);
                            let default = std::env::var("HOME")
                                .map(|h| {
                                    let d = PathBuf::from(&h).join("Downloads");
                                    if d.is_dir() { d } else { PathBuf::from(h) }
                                })
                                .unwrap_or_else(|_| PathBuf::from("."));
                            self.form = Form::new(vec![Field::with("Export to folder:", false, &default.to_string_lossy())]);
                            self.go(Screen::FileExport);
                        }
                        None => self.say(Kind::Err, "Select an item first."),
                    },
                    'O' => match target {
                        Some(id) => self.start_session_open(id),
                        None => self.say(Kind::Err, "Select an item first."),
                    },
                    'D' => match target {
                        Some(id) => {
                            self.file_target = Some(id);
                            self.go(Screen::FileDelete);
                        }
                        None => self.say(Kind::Err, "Select an item first."),
                    },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(super) fn key_file_import(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Files);
            }
            FormEvent::Submit => {
                let path = parse_user_path(self.form.value(0));
                let remove = self.form.value(1).trim().eq_ignore_ascii_case("y");
                let meta = match fs::symlink_metadata(&path) {
                    Ok(m) => m,
                    Err(_) => {
                        self.say(Kind::Err, "That path does not exist.");
                        self.form.focus = 0;
                        return;
                    }
                };
                if meta.file_type().is_symlink() {
                    self.say(Kind::Err, "Symbolic links are not supported. Give the real file or folder.");
                    return;
                }
                if !meta.is_file() && !meta.is_dir() {
                    self.say(Kind::Err, "Only regular files and folders can be encrypted.");
                    return;
                }
                self.form.clear();
                self.start_import(path, meta.is_dir(), remove);
            }
            FormEvent::None => {}
        }
    }

    pub(super) fn key_file_export(&mut self, k: KeyEvent) {
        match self.form.key(k) {
            FormEvent::Cancel => {
                self.form.clear();
                self.go(Screen::Files);
            }
            FormEvent::Submit => {
                let dest = parse_user_path(self.form.value(0));
                if !fs::metadata(&dest).map(|m| m.is_dir()).unwrap_or(false) {
                    self.say(Kind::Err, "That folder does not exist.");
                    return;
                }
                let Some(id) = self.file_target.take() else { return };
                self.form.clear();
                self.start_export(id, dest);
            }
            FormEvent::None => {}
        }
    }

    pub(super) fn key_file_delete(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                let id = self.file_target.take();
                let res = match (&mut self.vault, id) {
                    (Some(v), Some(id)) => v.delete(id),
                    _ => Err(Error::NotFound),
                };
                match res {
                    Ok(()) => {
                        self.load_files();
                        self.go(Screen::Files);
                        self.say(Kind::Ok, "Removed.");
                    }
                    Err(e) => self.say(Kind::Err, format!("Could not remove: {e}")),
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Enter => {
                self.file_target = None;
                self.go(Screen::Files);
            }
            _ => {}
        }
    }

    pub(super) fn key_job(&mut self, k: KeyEvent) {
        if k.code == KeyCode::Esc {
            if let Some(j) = &mut self.job {
                j.progress.cancel.store(true, Ordering::Relaxed);
                j.cancelling = true;
            }
        }
    }

    pub(super) fn key_session(&mut self, k: KeyEvent) {
        let KeyCode::Char(c) = k.code else {
            if k.code == KeyCode::Esc {
                self.say(Kind::Info, "Choose: S save and close, W save and keep open, X discard and close.");
            }
            return;
        };
        match c.to_ascii_lowercase() {
            's' => self.start_sync(true),
            'w' => self.start_sync(false),
            'x' => {
                self.session = None; // dropping the SecureDir wipes it
                self.load_files();
                self.go(Screen::Files);
                self.say(Kind::Info, "Closed. Changes made in the RAM copy were discarded.");
            }
            'o' => {
                if let Some(s) = &self.session {
                    if self.launch_apps && !launch(&s.open.path) {
                        self.say(Kind::Err, "Could not start an application. Open the path shown above yourself.");
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ jobs

    fn start_job(
        &mut self,
        title: &'static str,
        label: String,
        total: u64,
        sync: Option<bool>,
        work: impl FnOnce(&mut Vault, &Progress) -> JobResult + Send + 'static,
    ) {
        let Some(mut vault) = self.vault.take() else { return };
        let progress = Arc::new(Progress { done: AtomicU64::new(0), total: AtomicU64::new(total), cancel: AtomicBool::new(false) });
        let p2 = progress.clone();
        let handle = std::thread::spawn(move || {
            let r = work(&mut vault, &p2);
            (vault, r)
        });
        self.job = Some(Job {
            handle: Some(handle),
            progress,
            title,
            label,
            decor: Decor::new(),
            t0: self.now,
            cancelling: false,
            sync,
            open_name: None,
            rate: 0.0,
            last_done: 0,
        });
        self.go(Screen::Job);
    }

    fn start_import(&mut self, path: PathBuf, is_dir: bool, remove: bool) {
        let name = safe_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let total = tree_bytes(&path).max(1);
        let label = name.clone();
        self.start_job("ENCRYPTING", label, total, None, move |v, p| {
            let res: Result<(), Error> = if is_dir {
                archive::import_dir_with(v, &path, &name, &p.cb()).map(|_| ())
            } else {
                (|| {
                    let f = fs::OpenOptions::new().read(true).custom_flags(NOFOLLOW).open(&path)?;
                    let mut r = Counting { inner: f, p, n: 0 };
                    v.put_blob(ItemKind::File, &name, &mut r).map(|_| ())
                })()
            };
            match res {
                Ok(()) => JobResult::Imported {
                    removed: if remove { remove_original(&path).map_err(|e| e.to_string()) } else { Ok(()) },
                },
                Err(e) => JobResult::Failed { err: map_cancel(e, p), session: None },
            }
        });
    }

    fn start_export(&mut self, id: ItemId, dest_dir: PathBuf) {
        let Some(info) = self.vault.as_ref().and_then(|v| v.info(id).ok()) else { return };
        let name = safe_name(&info.name);
        self.start_job("DECRYPTING", name.clone(), info.size.max(1), None, move |v, p| {
            let target = unique_path(&dest_dir, &name);
            let res: Result<(), Error> = if info.kind == ItemKind::Folder {
                archive::export_dir_with(v, id, &target, &p.cb())
            } else {
                (|| {
                    let f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target)?;
                    let mut w = Counting { inner: f, p, n: 0 };
                    let r = v.read_file(id, &mut w).map(|_| ());
                    drop(w);
                    if r.is_err() {
                        let _ = fs::remove_file(&target);
                    }
                    r
                })()
            };
            match res {
                Ok(()) => JobResult::Exported { path: target },
                Err(e) => JobResult::Failed { err: map_cancel(e, p), session: None },
            }
        });
    }

    fn start_session_open(&mut self, id: ItemId) {
        let Some(info) = self.vault.as_ref().and_then(|v| v.info(id).ok()) else { return };
        let name = safe_name(&info.name);
        let label = name.clone();
        self.start_job("DECRYPTING TO RAM", label, info.size.max(1), None, move |v, p| {
            let dir = match SecureDir::create() {
                Ok(d) => d,
                Err(e) => return JobResult::Failed { err: e, session: None },
            };
            match open_item_with(&dir, v, id, &p.cb()) {
                Ok(open) => JobResult::Opened { dir, open },
                Err(e) => JobResult::Failed { err: map_cancel(e, p), session: None },
            }
        });
        if let Some(j) = &mut self.job {
            j.open_name = Some(name);
        }
    }

    fn start_sync(&mut self, close: bool) {
        let Some(s) = self.session.take() else { return };
        let SessionState { dir, mut open, name } = s;
        let total = tree_bytes(&open.path).max(1);
        self.start_job("ENCRYPTING CHANGES", name.clone(), total, Some(close), move |v, p| {
            match sync_back_with(v, &mut open, &p.cb()) {
                Ok(changed) => JobResult::Synced { dir, open, changed },
                Err(e) => JobResult::Failed { err: map_cancel(e, p), session: Some((dir, open)) },
            }
        });
        if let Some(j) = &mut self.job {
            j.open_name = Some(name);
        }
    }

    pub(super) fn poll_job(&mut self, dt: f32) {
        let Some(j) = &mut self.job else { return };
        let done = j.progress.done.load(Ordering::Relaxed);
        let inst = done.saturating_sub(j.last_done) as f32 / dt.max(0.001);
        j.rate = if j.rate == 0.0 { inst } else { j.rate * 0.9 + inst * 0.1 };
        j.last_done = done;
        let rows = (j.rate / (1024.0 * 1024.0)).clamp(0.0, 40.0).max(6.0);
        j.decor.step(dt, rows);
        if j.handle.as_ref().map_or(false, |h| h.is_finished()) {
            self.finish_job();
        }
    }

    fn finish_job(&mut self) {
        let Some(mut job) = self.job.take() else { return };
        let Some(handle) = job.handle.take() else { return };
        let (vault, result) = match handle.join() {
            Ok(x) => x,
            Err(_) => {
                self.say(Kind::Err, "The worker crashed. Your vault file on disk is unchanged. Unlock again.");
                self.vault = None;
                self.go(Screen::Login);
                self.form = login_form();
                return;
            }
        };
        self.vault = Some(vault);
        self.load_files();
        self.load_items();
        match result {
            JobResult::Imported { removed } => {
                self.go(Screen::Files);
                match removed {
                    Ok(()) => self.say(Kind::Ok, format!("Encrypted: {}.", job.label)),
                    Err(e) => self.say(Kind::Err, format!("Encrypted, but the original could not be removed: {e}")),
                }
            }
            JobResult::Exported { path } => {
                self.go(Screen::Files);
                self.say(Kind::Ok, format!("Decrypted to {}", path.display()));
            }
            JobResult::Opened { dir, open } => {
                let name = job.open_name.clone().unwrap_or_else(|| job.label.clone());
                if self.launch_apps && !launch(&open.path) {
                    self.say(Kind::Err, "Could not start an application. Open the path shown yourself.");
                }
                self.session = Some(SessionState { dir, open, name });
                self.go(Screen::Session);
            }
            JobResult::Synced { dir, open, changed } => {
                let name = job.open_name.clone().unwrap_or_default();
                if job.sync == Some(true) {
                    drop(dir);
                    self.go(Screen::Files);
                    self.say(Kind::Ok, if changed { "Changes encrypted and saved. RAM copy removed." } else { "No changes. RAM copy removed." });
                } else {
                    self.session = Some(SessionState { dir, open, name });
                    self.go(Screen::Session);
                    self.say(Kind::Ok, if changed { "Changes encrypted and saved." } else { "No changes to save." });
                }
            }
            JobResult::Failed { err, session } => {
                if let Some((dir, open)) = session {
                    let name = job.open_name.clone().unwrap_or_default();
                    self.session = Some(SessionState { dir, open, name });
                    self.go(Screen::Session);
                } else if self.screen == Screen::Job {
                    self.go(Screen::Files);
                }
                match err {
                    Error::Cancelled => self.say(Kind::Info, "Cancelled. Nothing was changed."),
                    e => self.say(Kind::Err, format!("Failed: {e}")),
                }
            }
        }
    }

    /// Before locking: finish or cancel a running job, save and wipe an open session.
    pub(super) fn shutdown_files(&mut self) -> Option<String> {
        let mut problem = None;
        if let Some(mut j) = self.job.take() {
            if j.sync.is_none() {
                j.progress.cancel.store(true, Ordering::Relaxed);
            }
            if let Some(h) = j.handle.take() {
                if let Ok((v, res)) = h.join() {
                    self.vault = Some(v);
                    match res {
                        JobResult::Opened { dir, .. } => drop(dir),
                        JobResult::Synced { dir, open, .. } => drop((dir, open)),
                        JobResult::Failed { session: Some((dir, open)), .. } => {
                            self.session = Some(SessionState { dir, open, name: String::new() });
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(mut s) = self.session.take() {
            if let Some(v) = &mut self.vault {
                if let Err(e) = sync_back_with(v, &mut s.open, &|_| true) {
                    problem = Some(format!("Changes in the RAM copy could not be saved: {e}"));
                }
            }
            drop(s); // wipes the RAM directory
        }
        problem
    }

    // ------------------------------------------------------------------ drawing

    pub(super) fn draw_files(&self, f: &mut Frame, area: Rect) {
        let mut lines = self.banner("ELBA/FILES", area.width);
        lines.push(Line::from(""));
        let rows = (area.height as usize).saturating_sub(14).max(3);
        if self.files.is_empty() {
            lines.push(Line::from(Span::styled(" (nothing encrypted yet - press I to add a file or folder)", self.th.a3())));
        } else {
            let start = (self.file_sel + 1).saturating_sub(rows);
            for (i, r) in self.files.iter().enumerate().skip(start).take(rows) {
                let sel = i == self.file_sel;
                let kind = if r.kind == ItemKind::Folder { "folder" } else { "file  " };
                let name = if r.kind == ItemKind::Folder { format!("{}/", r.name) } else { r.name.clone() };
                lines.push(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(if sel { ">" } else { " " }, self.th.a5()),
                    Span::styled("[", self.th.a3()),
                    Span::styled(format!("{}", i + 1), self.th.a1()),
                    Span::styled("] ", self.th.a3()),
                    Span::styled(name, if sel { self.th.a4().add_modifier(Modifier::BOLD) } else { self.th.a4() }),
                    Span::styled(format!("   {kind}  {}  {}", human(r.size), fmt_ts(r.modified)), self.th.a3()),
                ]));
            }
        }
        lines.push(Line::from(""));
        for (k, t) in [
            ("I", "Encrypt a file or folder (import)"),
            ("E", "Decrypt to a folder (export)"),
            ("O", "Open in RAM, edit, save back (Enter also opens)"),
            ("D", "Delete from the vault"),
            ("Esc", "Back"),
        ] {
            lines.push(Line::from(vec![
                Span::styled(" [", self.th.a3()),
                Span::styled(k.to_string(), self.th.a1()),
                Span::styled("]  \u{2014}  ", self.th.a3()),
                Span::styled(t.to_string(), self.th.a2()),
            ]));
        }
        lines.push(Line::from(vec![
            Span::styled(" ELBA/FILES ~E ", self.th.a1()),
            Span::styled(self.input.clone(), self.th.a4()),
            Span::styled(if self.blink() { "\u{2588}" } else { " " }, self.th.a4()),
        ]));
        f.render_widget(Paragraph::new(lines), area);
    }

    pub(super) fn draw_file_delete(&self, f: &mut Frame, area: Rect) {
        let name = self.files.iter().find(|r| Some(r.id) == self.file_target).map(|r| r.name.clone()).unwrap_or_default();
        let mut lines = self.banner("ELBA/FILES/REMOVE", area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(" Remove ", self.th.a1()),
            Span::styled(name, self.th.a4().add_modifier(Modifier::BOLD)),
            Span::styled(" from the vault permanently?", self.th.a1()),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" [Y] yes, remove      [N] no, keep", self.th.a2())));
        f.render_widget(Paragraph::new(lines), area);
    }

    pub(super) fn draw_job(&self, f: &mut Frame, area: Rect) {
        let Some(j) = &self.job else { return };
        let done = j.progress.done.load(Ordering::Relaxed);
        let total = j.progress.total.load(Ordering::Relaxed).max(1);
        let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
        let elapsed = self.now - j.t0;
        let eta = if j.rate > 1.0 { (total.saturating_sub(done)) as f32 / j.rate } else { 0.0 };
        let mut lines = self.banner(&format!("ELBA/{}", j.title), area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(vec![Span::styled(" ", self.th.a1()), Span::styled(j.label.clone(), self.th.a4().add_modifier(Modifier::BOLD))]));
        lines.push(Line::from(""));
        let w = (area.width as usize).saturating_sub(4).min(60);
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled(bar(frac, w), self.th.a5()),
            Span::styled(format!("  {:>3.0}%", frac * 100.0), self.th.a4()),
        ]));
        lines.push(Line::from(Span::styled(
            format!(
                " {} / {}    {}/s    elapsed {}{}",
                human(done),
                human(total),
                human(j.rate as u64),
                mmss(elapsed),
                if eta > 0.0 { format!("    eta {}", mmss(eta)) } else { String::new() }
            ),
            self.th.a2(),
        )));
        let block = done / elba_payload();
        lines.push(Line::from(Span::styled(
            format!(" XChaCha20-Poly1305 \u{b7} 64 KiB blocks \u{b7} block #{} of {}", block, total / elba_payload() + 1),
            self.th.a3(),
        )));
        lines.push(Line::from(""));
        let used = lines.len() as u16;
        let avail = area.height.saturating_sub(used + 3) as usize;
        f.render_widget(Paragraph::new(lines), Rect::new(area.x, area.y, area.width, used.min(area.height)));
        if self.cfg.crypto_anim && avail >= 3 {
            let deco = j.decor.lines(&self.th, area.width as usize, avail, done);
            f.render_widget(Paragraph::new(deco), Rect::new(area.x, area.y + used, area.width, avail as u16));
        }
        let foot = if j.cancelling { " Cancelling..." } else { " Esc: cancel" };
        let note = if self.cfg.crypto_anim { "   (animation is decorative: random symbols, never real keys or data)" } else { "" };
        f.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(foot, self.th.a2()), Span::styled(note, self.th.a3())])),
            Rect::new(area.x, area.y + area.height.saturating_sub(2), area.width, 1),
        );
    }

    pub(super) fn draw_session(&self, f: &mut Frame, area: Rect) {
        let Some(s) = &self.session else { return };
        let mut lines = self.banner("ELBA/FILES/RAM-SESSION", area.width);
        lines.push(Line::from(""));
        lines.push(Line::from(vec![Span::styled(" Item:   ", self.th.a1()), Span::styled(s.name.clone(), self.th.a4().add_modifier(Modifier::BOLD))]));
        lines.push(Line::from(vec![Span::styled(" Where:  ", self.th.a1()), Span::styled(s.open.path.display().to_string(), self.th.a2())]));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(" The decrypted copy exists only in memory (RAM disk) and is wiped on close.", self.th.a3())));
        lines.push(Line::from(Span::styled(" The program you open it with may keep its own caches, previews or backups.", self.th.a3())));
        lines.push(Line::from(Span::styled(" Locking Elba saves changes and wipes the copy automatically.", self.th.a3())));
        lines.push(Line::from(""));
        for (k, t) in [
            ("S", "Save changes back and close"),
            ("W", "Save changes back, keep open"),
            ("X", "Discard changes and close"),
            ("O", "Launch the application again"),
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
}

fn elba_payload() -> u64 {
    elba_core::PAYLOAD as u64
}

fn map_cancel(e: Error, p: &Progress) -> Error {
    if p.cancel.load(Ordering::Relaxed) && !matches!(e, Error::Cancelled) { Error::Cancelled } else { e }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn drag_and_drop_paths_are_parsed() {
        assert_eq!(parse_user_path("  '/tmp/my file.txt'  "), PathBuf::from("/tmp/my file.txt"));
        assert_eq!(parse_user_path("/tmp/my\\ file\\ (1).txt"), PathBuf::from("/tmp/my file (1).txt"));
        assert_eq!(parse_user_path("\"/a b/c\""), PathBuf::from("/a b/c"));
        std::env::set_var("HOME", "/home/x");
        assert_eq!(parse_user_path("~/Docs/a.txt"), PathBuf::from("/home/x/Docs/a.txt"));
    }

    #[test]
    fn unique_names_never_collide() {
        let d = tempfile::tempdir().unwrap();
        let a = unique_path(d.path(), "r.pdf");
        fs::write(&a, b"x").unwrap();
        let b = unique_path(d.path(), "r.pdf");
        assert_eq!(b.file_name().unwrap(), "r (1).pdf");
        fs::write(&b, b"x").unwrap();
        assert_eq!(unique_path(d.path(), "r.pdf").file_name().unwrap(), "r (2).pdf");
    }
}
