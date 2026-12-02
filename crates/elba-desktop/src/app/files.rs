//! The files section: drop files or folders on the window to encrypt them, look at text,
//! Markdown and pictures straight from memory, open anything else from a RAM copy, export.
//!
//! Jobs run on the vault thread, one at a time; this side keeps a queue of dropped paths and
//! shows the progress the vault thread reports. Nothing here writes plaintext to disk except
//! an export the user asked for, and the RAM copy (which the vault thread wipes).
use super::{Elba, Kind, Purpose, Screen, Section};
use elba_app::files as jobs;
use elba_app::view::{self, Kind as Viewable};
use elba_app::Command;
use elba_core::{Error, ItemId, ItemKind};
use iced::widget::image::Handle;
use iced::widget::text_editor::{self, Action};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Import,
    Export,
    Read,
    Open,
    Sync,
}

pub struct Job {
    pub label: String,
    pub kind: JobKind,
}

pub enum Body {
    Text { content: text_editor::Content, markdown: bool },
    Picture { handle: Handle, note: String },
    /// Could not be shown; the reason is for the user.
    Refused(String),
}

/// What the viewer holds. Lives in memory only and is dropped on lock.
pub struct Shown {
    pub id: ItemId,
    pub name: String,
    pub body: Body,
}

/// A decrypted copy of one item in the RAM-backed folder, open in another program.
pub struct Ram {
    pub id: ItemId,
    pub name: String,
}

#[derive(Default)]
struct Tally {
    done: u32,
    failed: u32,
    last_error: Option<String>,
    cancelled: bool,
    removal_problem: Option<String>,
    last_id: Option<ItemId>,
}

pub struct Files {
    pub(super) queue: VecDeque<PathBuf>,
    pub(super) job: Option<Job>,
    pub(super) remove_originals: bool,
    pub(super) confirm_delete: bool,
    pub(super) shown: Option<Shown>,
    pub(super) ram: Option<Ram>,
    decode_rx: Option<mpsc::Receiver<(ItemId, String, Result<view::Picture, String>)>>,
    export_dir: PathBuf,
    tally: Tally,
    launcher: Box<dyn Fn(&std::path::Path) -> bool>,
}

impl Files {
    pub fn new() -> Files {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        let downloads = home.join("Downloads");
        Files {
            queue: VecDeque::new(),
            job: None,
            remove_originals: false,
            confirm_delete: false,
            shown: None,
            ram: None,
            decode_rx: None,
            export_dir: if downloads.is_dir() { downloads } else { home },
            tally: Tally::default(),
            launcher: Box::new(jobs::launch),
        }
    }

    /// Forget what was on screen (lock, section change). The RAM copy is the vault thread's to wipe.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.job = None;
        self.confirm_delete = false;
        self.shown = None;
        self.ram = None;
        self.decode_rx = None;
        self.tally = Tally::default();
    }

    /// Leaving the section: the view goes, but a running job and an open RAM copy stay tracked.
    pub fn leave(&mut self) {
        self.confirm_delete = false;
        self.shown = None;
        self.decode_rx = None;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.decode_rx.is_some()
    }
}

pub fn human(n: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < 3 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[i]) }
}

impl Elba {
    // ------------------------------------------------------------------ tests and state

    pub fn set_export_dir(&mut self, p: PathBuf) {
        self.files.export_dir = p;
    }

    /// Tests: what "open in another program" does with the RAM copy's path.
    pub fn set_launcher(&mut self, f: impl Fn(&std::path::Path) -> bool + 'static) {
        self.files.launcher = Box::new(f);
    }

    /// Names of the files and folders in the list, newest first.
    pub fn file_names(&self) -> Vec<String> {
        self.visible_files().iter().map(|i| i.name.clone()).collect()
    }

    pub fn id_of_file(&self, name: &str) -> Option<ItemId> {
        self.items.iter().find(|i| matches!(i.kind, ItemKind::File | ItemKind::Folder) && i.name == name).map(|i| i.id)
    }

    pub fn file_job_active(&self) -> bool {
        self.files.busy() || !self.files.queue.is_empty()
    }

    /// `text`, `markdown`, `picture`, `refused` or empty.
    pub fn file_view_kind(&self) -> &'static str {
        match self.files.shown.as_ref().map(|s| &s.body) {
            Some(Body::Text { markdown: false, .. }) => "text",
            Some(Body::Text { markdown: true, .. }) => "markdown",
            Some(Body::Picture { .. }) => "picture",
            Some(Body::Refused(_)) => "refused",
            None => "",
        }
    }

    pub fn file_view_text(&self) -> Option<String> {
        match self.files.shown.as_ref().map(|s| &s.body) {
            Some(Body::Text { content, .. }) => Some(content.text()),
            _ => None,
        }
    }

    pub fn file_view_refusal(&self) -> Option<&str> {
        match self.files.shown.as_ref().map(|s| &s.body) {
            Some(Body::Refused(r)) => Some(r),
            _ => None,
        }
    }

    pub fn file_ram_open(&self) -> Option<&str> {
        self.files.ram.as_ref().map(|r| r.name.as_str())
    }

    pub(super) fn visible_files(&self) -> Vec<&elba_core::ItemInfo> {
        let mut v: Vec<_> = self
            .items
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::File | ItemKind::Folder) && elba_app::entries::matches(i, &self.search))
            .collect();
        v.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
        v
    }

    pub(super) fn selected_file(&self) -> Option<&elba_core::ItemInfo> {
        let id = self.selected?;
        self.items.iter().find(|i| i.id == id && matches!(i.kind, ItemKind::File | ItemKind::Folder))
    }

    // ------------------------------------------------------------------ import

    /// A path was dropped on the window.
    pub(super) fn files_drop(&mut self, path: PathBuf) {
        self.files.queue.push_back(path);
        if self.files.job.is_none() {
            self.files.tally = Tally::default();
            self.import_next();
        }
    }

    fn import_next(&mut self) {
        match self.files.queue.pop_front() {
            Some(path) => {
                let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "item".into());
                self.files.job = Some(Job { label, kind: JobKind::Import });
                self.send(Command::ImportPath { path, remove_original: self.files.remove_originals }, Purpose::FileImport);
            }
            None => {
                self.files.job = None;
                let t = std::mem::take(&mut self.files.tally);
                self.send(Command::List, Purpose::Relist);
                let n = t.done;
                let plural = if n == 1 { "" } else { "s" };
                if t.cancelled {
                    self.say(Kind::Info, format!("Cancelled. {n} item{plural} encrypted before that."));
                } else if let Some(e) = t.last_error {
                    self.say(Kind::Err, format!("{n} encrypted, {} failed: {e}", t.failed));
                } else if let Some(p) = t.removal_problem {
                    self.say(Kind::Err, format!("{n} item{plural} encrypted, but an original could not be removed: {p}"));
                } else if self.files.remove_originals {
                    self.say(
                        Kind::Ok,
                        format!("{n} item{plural} encrypted. The originals were overwritten and deleted; on an SSD or APFS the old bytes may still be recoverable."),
                    );
                } else {
                    self.say(Kind::Ok, format!("{n} item{plural} encrypted. The originals are still where they were."));
                }
                if let Some(id) = t.last_id {
                    if self.section == Section::Files {
                        self.selected = Some(id);
                    }
                }
            }
        }
    }

    pub(super) fn file_imported(&mut self, id: ItemId, removed: Result<(), String>) {
        self.files.tally.done += 1;
        self.files.tally.last_id = Some(id);
        if let Err(e) = removed {
            self.files.tally.removal_problem = Some(e);
        }
        self.import_next();
    }

    pub(super) fn file_import_failed(&mut self, e: Error) {
        if matches!(e, Error::Cancelled) {
            self.files.tally.cancelled = true;
            self.files.queue.clear();
        } else {
            self.files.tally.failed += 1;
            self.files.tally.last_error = Some(e.to_string());
        }
        self.import_next();
    }

    pub(super) fn file_toggle_remove(&mut self) {
        self.files.remove_originals = !self.files.remove_originals;
    }

    /// Stop what is running and forget the queue.
    pub(super) fn file_cancel(&mut self) {
        if self.files.job.is_some() {
            self.files.queue.clear();
            self.engine.progress().cancel();
        }
    }

    // ------------------------------------------------------------------ select, view, export

    pub(super) fn select_file(&mut self, id: ItemId) {
        self.selected = Some(id);
        self.files.confirm_delete = false;
        self.files.shown = None;
        self.files.decode_rx = None;
    }

    pub(super) fn file_view(&mut self) {
        let Some(it) = self.selected_file() else { return };
        let (id, name, size) = (it.id, it.name.clone(), it.size);
        let kind = if it.kind == ItemKind::File { view::kind_of(&name) } else { Viewable::Other };
        if kind == Viewable::Other {
            self.say(Kind::Info, "Elba shows text, Markdown and pictures. Use Open for anything else.");
            return;
        }
        if size > view::limit_for(kind) {
            self.say(Kind::Err, format!("Too large to view here ({}). Use Open or Export.", human(size)));
            return;
        }
        self.files.shown = None;
        self.files.job = Some(Job { label: name.clone(), kind: JobKind::Read });
        self.send(Command::ReadFile { id, max: view::limit_for(kind) }, Purpose::FileRead { id, name, kind });
    }

    pub(super) fn file_read(&mut self, id: ItemId, name: String, kind: Viewable, bytes: Zeroizing<Vec<u8>>) {
        self.files.job = None;
        if self.selected != Some(id) {
            return;
        }
        match kind {
            Viewable::Text | Viewable::Markdown => {
                let body = match view::decode_text(&bytes) {
                    Ok(t) => Body::Text { content: text_editor::Content::with_text(&t), markdown: kind == Viewable::Markdown },
                    Err(e) => Body::Refused(e),
                };
                self.files.shown = Some(Shown { id, name, body });
            }
            Viewable::Picture => {
                // Decoding can take a moment on a big picture: do it off the UI thread.
                let (tx, rx) = mpsc::channel();
                self.files.decode_rx = Some(rx);
                self.files.job = Some(Job { label: name.clone(), kind: JobKind::Read });
                std::thread::spawn(move || {
                    let got = view::decode_picture(&bytes);
                    let _ = tx.send((id, name, got));
                });
            }
            Viewable::Other => {}
        }
    }

    /// Called from the timer: pick up a decoded picture.
    pub(super) fn files_poll(&mut self) {
        let got = match self.files.decode_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(g)) => g,
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.files.decode_rx = None;
                self.files.job = None;
                self.say(Kind::Err, "Could not decode the picture.");
                return;
            }
            _ => return,
        };
        self.files.decode_rx = None;
        self.files.job = None;
        let (id, name, res) = got;
        if self.selected != Some(id) {
            return;
        }
        let body = match res {
            Ok(p) => {
                let note = if p.original != (p.width, p.height) {
                    format!("{}x{} px, shown at {}x{}", p.original.0, p.original.1, p.width, p.height)
                } else {
                    format!("{}x{} px", p.width, p.height)
                };
                Body::Picture { handle: Handle::from_rgba(p.width, p.height, p.rgba.to_vec()), note }
            }
            Err(e) => Body::Refused(e),
        };
        self.files.shown = Some(Shown { id, name, body });
    }

    pub(super) fn file_close_view(&mut self) {
        self.files.shown = None;
    }

    pub(super) fn file_view_action(&mut self, a: Action) {
        if a.is_edit() {
            return;
        }
        if let Some(Shown { body: Body::Text { content, .. }, .. }) = self.files.shown.as_mut() {
            content.perform(a);
        }
    }

    pub(super) fn file_export(&mut self) {
        let Some(it) = self.selected_file() else { return };
        let (id, name) = (it.id, it.name.clone());
        if self.files.job.is_some() {
            return;
        }
        self.files.job = Some(Job { label: name, kind: JobKind::Export });
        let dest_dir = self.files.export_dir.clone();
        self.send(Command::ExportItem { id, dest_dir }, Purpose::FileExport);
    }

    pub(super) fn file_exported(&mut self, path: PathBuf) {
        self.files.job = None;
        self.say(Kind::Ok, format!("Exported to {}. That copy is not encrypted.", path.display()));
    }

    pub(super) fn file_open_ram(&mut self) {
        let Some(it) = self.selected_file() else { return };
        let (id, name) = (it.id, it.name.clone());
        if self.files.ram.is_some() {
            self.say(Kind::Info, "One RAM copy is open already. Save and close it first.");
            return;
        }
        if self.files.job.is_some() {
            return;
        }
        self.files.job = Some(Job { label: name.clone(), kind: JobKind::Open });
        self.files.ram = Some(Ram { id, name });
        self.send(Command::OpenSession(id), Purpose::FileOpen);
    }

    pub(super) fn file_opened(&mut self, path: PathBuf) {
        self.files.job = None;
        if !(self.files.launcher)(&path) {
            self.say(Kind::Err, "The RAM copy is ready but no program could be started. Save and close it.");
        } else {
            self.say(Kind::Ok, "Opened from a RAM copy. When you are done, press \u{ab}Save and close\u{bb}.");
        }
    }

    pub(super) fn file_open_failed(&mut self, e: Error) {
        self.files.job = None;
        self.files.ram = None;
        let e = if matches!(e, Error::Cancelled) { "cancelled".to_string() } else { e.to_string() };
        self.say(Kind::Err, format!("Could not open: {e}"));
    }

    pub(super) fn file_sync(&mut self) {
        if self.files.ram.is_none() || self.files.job.is_some() {
            return;
        }
        let name = self.files.ram.as_ref().map(|r| r.name.clone()).unwrap_or_default();
        self.files.job = Some(Job { label: name, kind: JobKind::Sync });
        self.send(Command::SyncSession { close: true }, Purpose::FileSync);
    }

    pub(super) fn file_synced(&mut self, changed: bool) {
        self.files.job = None;
        self.files.ram = None;
        let msg = if changed { "Changes saved into the vault. The RAM copy is wiped." } else { "No changes. The RAM copy is wiped." };
        self.send(Command::List, Purpose::Relist);
        self.say(Kind::Ok, msg);
    }

    pub(super) fn file_sync_failed(&mut self, e: Error) {
        self.files.job = None;
        self.say(Kind::Err, format!("Could not save the changes: {e}. The RAM copy is still open."));
    }

    pub(super) fn file_failed(&mut self, e: Error) {
        self.files.job = None;
        let e = if matches!(e, Error::Cancelled) { "cancelled".to_string() } else { e.to_string() };
        self.say(Kind::Err, e);
    }

    // ------------------------------------------------------------------ delete

    pub(super) fn file_ask_delete(&mut self) {
        if self.screen != Screen::Vault || self.selected_file().is_none() {
            return;
        }
        if self.files.ram.as_ref().map(|r| r.id) == self.selected {
            self.say(Kind::Info, "This file is open from a RAM copy. Save and close it first.");
            return;
        }
        self.files.confirm_delete = true;
    }
}
