//! The vault actor: one thread owns the open [`Vault`]; front-ends talk to it by messages.
//!
//! Why a thread: unlocking runs Argon2 (up to about a second, by design) and saving writes
//! and syncs files. Done on the UI thread, a window would freeze. Here the UI sends a
//! command and keeps drawing; the answer arrives as an [`Event`].
//!
//! Secrets cross the boundary only when asked for (`GetCredential`, `GetNote`), inside types
//! that wipe themselves on drop. Lists carry names and dates, never secrets.
use crate::policy::IdleLock;
use elba_core::items::{Credential, HistoryEntry, HISTORY_MAX};
use elba_core::{CreateOptions, Error, ItemId, ItemInfo, ItemKind, KdfParams, Migration, Vault};
use crate::files::{self, JobProgress};
use elba_core::session::{self, Open, SecureDir};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub struct EngineOptions {
    /// Idle seconds before the vault locks itself; 0 = never.
    pub autolock_secs: u32,
    /// Tests only: use these (weak, fast) key-derivation parameters instead of calibrating.
    pub test_kdf: Option<KdfParams>,
}

impl Default for EngineOptions {
    fn default() -> Self {
        EngineOptions { autolock_secs: 300, test_kdf: None }
    }
}

pub enum Command {
    /// Make a new vault. `kdf_ms`: target unlock time used to calibrate Argon2.
    Create { path: PathBuf, password: Zeroizing<String>, kdf_ms: u32 },
    Unlock { path: PathBuf, password: Zeroizing<String> },
    /// Upgrade an Elba 2.0 vault (after `Reply::NeedsMigration` and the user's consent),
    /// then open it.
    Migrate { path: PathBuf, password: Zeroizing<String> },
    Lock,
    /// The user did something (typed, clicked): postpone the auto-lock. No reply.
    Touch,
    SetAutoLock(u32),
    List,
    GetCredential(ItemId),
    /// `id: None` creates. The history of replaced passwords is kept here, so every
    /// front-end gets it. Fields the editor does not know about must be carried in `cred`.
    SaveCredential { id: Option<ItemId>, cred: Credential },
    GetNote(ItemId),
    SaveNote { id: Option<ItemId>, title: String, text: Zeroizing<String> },
    Rename(ItemId, String),
    /// Replace the tags of an item (see `Vault::set_tags` for the limits).
    SetTags(ItemId, Vec<String>),
    Delete(ItemId),
    /// Encrypt a file or folder. Progress is in [`Engine::progress`].
    ImportPath { path: PathBuf, remove_original: bool },
    /// Decrypt an item into a folder on disk.
    ExportItem { id: ItemId, dest_dir: PathBuf },
    /// The bytes of a file, for viewing in memory. Refused when larger than `max`.
    ReadFile { id: ItemId, max: u64 },
    /// Decrypt an item into a RAM-backed folder, for opening in another program.
    OpenSession(ItemId),
    /// Write changes from the RAM copy back; with `close`, remove the RAM copy too.
    SyncSession { close: bool },
    /// Service and login of every entry (no passwords), to spot duplicates before an import.
    Logins,
    /// Add many entries in ONE commit (all or none). `tags` go on every one.
    ImportRecords { creds: Vec<Credential>, tags: Vec<String> },
    /// The same, with what each entry brings from the other manager: its own tags (a folder)
    /// and the times it was created and last changed there.
    ImportItems { items: Vec<ImportItem>, tags: Vec<String> },
    /// Weak, repeated and old passwords. The report holds names, never passwords.
    /// `old_days`: a password not changed for longer than this is old.
    Audit { old_days: u32 },
    /// The site and the login of every password entry, for grouping the list.
    Sites,
    /// Join entries that are one account (same site, login and password) into `keep`: histories,
    /// notes, one-time code, extra fields and tags are carried over, then the others are deleted.
    /// Refused if they are not the same account.
    Merge { keep: ItemId, remove: Vec<ItemId> },
    VerifyPassword(Zeroizing<String>),
    ChangePassword { old: Zeroizing<String>, new: Zeroizing<String>, kdf_ms: u32 },
    Shutdown,
}

/// One entry of an import.
pub struct ImportItem {
    pub cred: Credential,
    /// Added to the tags common to the whole import.
    pub tags: Vec<String>,
    /// (created, modified), Unix seconds.
    pub times: Option<(i64, i64)>,
}

pub struct UnlockInfo {
    pub items: Vec<ItemInfo>,
    pub generation: u64,
    pub format: u8,
}

pub enum Reply {
    Unlocked(UnlockInfo),
    /// Password was right but the vault is in the Elba 2.0 format. Ask the user, then send
    /// `Command::Migrate`.
    NeedsMigration,
    Migrated { report: Migration, info: UnlockInfo },
    Items(Vec<ItemInfo>),
    Credential(Credential),
    Note(Zeroizing<String>),
    Saved(ItemId),
    /// `removed`: what happened to the original when asked to remove it.
    Logins(Vec<(String, String)>),
    ImportedMany(usize),
    Audit(crate::audit::Report),
    Sites(Vec<crate::group::Site>),
    Imported { id: ItemId, removed: Result<(), String> },
    Exported(PathBuf),
    Bytes(Zeroizing<Vec<u8>>),
    SessionOpened { name: String, path: PathBuf },
    SessionSynced { changed: bool, closed: bool },
    Ok,
    /// The command needs an unlocked vault.
    NotUnlocked,
    Err(Error),
}

pub enum Event {
    Reply { id: u64, reply: Reply },
    /// The vault locked itself after inactivity. `error` is set if closing failed.
    AutoLocked { error: Option<String> },
}

struct Request {
    id: u64,
    cmd: Command,
}

pub struct Engine {
    tx: Sender<Request>,
    rx: Receiver<Event>,
    progress: Arc<JobProgress>,
    next: AtomicU64,
    join: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn spawn(opts: EngineOptions) -> Engine {
        let (tx, req_rx) = channel::<Request>();
        let (ev_tx, rx) = channel::<Event>();
        let progress = Arc::new(JobProgress::default());
        let p2 = progress.clone();
        let join = std::thread::Builder::new()
            .name("elba-vault".into())
            .spawn(move || run(req_rx, ev_tx, opts, p2))
            .expect("cannot start the vault thread");
        Engine { tx, rx, progress, next: AtomicU64::new(1), join: Some(join) }
    }

    /// Queue a command and return at once. The id comes back in the matching `Event::Reply`.
    pub fn send(&self, cmd: Command) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Request { id, cmd });
        id
    }

    /// Progress of the running import, export or session job; `cancel()` stops it.
    pub fn progress(&self) -> &JobProgress {
        &self.progress
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }

    pub fn recv_timeout(&self, d: Duration) -> Option<Event> {
        self.rx.recv_timeout(d).ok()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Request { id: 0, cmd: Command::Shutdown });
        if let Some(j) = self.join.take() {
            let _ = j.join(); // closes the vault: pending wipes are finished first
        }
    }
}

struct Session {
    dir: SecureDir,
    open: Open,
    name: String,
}

struct State {
    vault: Option<Vault>,
    session: Option<Session>,
    progress: Arc<JobProgress>,
    idle: IdleLock,
    test_kdf: Option<KdfParams>,
}

fn run(rx: Receiver<Request>, tx: Sender<Event>, opts: EngineOptions, progress: Arc<JobProgress>) {
    let mut st = State {
        vault: None,
        session: None,
        progress,
        idle: IdleLock::new(opts.autolock_secs, Instant::now()),
        test_kdf: opts.test_kdf,
    };
    loop {
        let wait = match (&st.vault, st.idle.deadline()) {
            (Some(_), Some(dl)) => Some(dl.saturating_duration_since(Instant::now())),
            _ => None,
        };
        let req = match wait {
            Some(d) => match rx.recv_timeout(d) {
                Ok(r) => r,
                Err(RecvTimeoutError::Timeout) => {
                    if st.idle.expired(Instant::now()) {
                        let error = st.close().err().map(|e| e.to_string());
                        let _ = tx.send(Event::AutoLocked { error });
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(r) => r,
                Err(_) => break,
            },
        };
        let stop = matches!(req.cmd, Command::Shutdown);
        let silent = matches!(req.cmd, Command::Touch);
        st.idle.touch(Instant::now());
        let reply = st.handle(req.cmd);
        // Slow commands (unlock) must not eat the user's idle budget.
        st.idle.touch(Instant::now());
        if !silent && !stop {
            let _ = tx.send(Event::Reply { id: req.id, reply });
        }
        if stop {
            break;
        }
    }
    let _ = st.close();
}

fn sorted(mut v: Vec<ItemInfo>) -> Vec<ItemInfo> {
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    v
}

fn kdf_for(test: Option<KdfParams>, ms: u32) -> (KdfParams, bool) {
    match test {
        Some(k) => (k, true),
        None => (elba_core::calibrate(Duration::from_millis(ms.clamp(200, 5000) as u64)), false),
    }
}

impl State {
    /// Close the vault. An open RAM copy is saved back first and then wiped; if saving it
    /// fails the vault still closes, and the error says the changes were lost.
    fn close(&mut self) -> Result<(), Error> {
        let mut problem = None;
        if let Some(mut s) = self.session.take() {
            if let Some(v) = self.vault.as_mut() {
                if let Err(e) = session::sync_back_with(v, &mut s.open, &|_| true) {
                    problem = Some(format!("changes in the RAM copy of {} could not be saved: {e}", s.name));
                }
            }
            if let Err(e) = s.dir.destroy() {
                problem.get_or_insert(format!("the RAM copy could not be wiped: {e}"));
            }
        }
        let closed = match self.vault.take() {
            Some(v) => v.close(),
            None => Ok(()),
        };
        match (closed, problem) {
            (Err(e), _) => Err(e),
            (Ok(()), Some(p)) => Err(Error::Session(p)),
            (Ok(()), None) => Ok(()),
        }
    }

    fn info(v: &Vault) -> UnlockInfo {
        UnlockInfo { items: sorted(v.list()), generation: v.generation(), format: v.format_version() }
    }

    fn handle(&mut self, cmd: Command) -> Reply {
        match cmd {
            Command::Create { path, password, kdf_ms } => {
                if self.vault.is_some() {
                    return Reply::Err(Error::Session("a vault is already open".into()));
                }
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    use elba_platform::fs::DirBuilderExt;
                    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent);
                }
                let (kdf, allow_weak_kdf) = kdf_for(self.test_kdf, kdf_ms);
                match Vault::create(&path, &password, CreateOptions { kdf, allow_weak_kdf }) {
                    Ok(v) => {
                        let info = Self::info(&v);
                        self.vault = Some(v);
                        Reply::Unlocked(info)
                    }
                    Err(e) => Reply::Err(e),
                }
            }
            Command::Unlock { path, password } => {
                if self.vault.is_some() {
                    return Reply::Err(Error::Session("a vault is already open".into()));
                }
                match Vault::open(&path, &password) {
                    Ok(v) => {
                        let info = Self::info(&v);
                        self.vault = Some(v);
                        Reply::Unlocked(info)
                    }
                    Err(Error::NeedsMigration) => Reply::NeedsMigration,
                    Err(e) => Reply::Err(e),
                }
            }
            Command::Migrate { path, password } => {
                if self.vault.is_some() {
                    return Reply::Err(Error::Session("a vault is already open".into()));
                }
                let report = match Vault::migrate(&path, &password) {
                    Ok(r) => r,
                    Err(e) => return Reply::Err(e),
                };
                match Vault::open(&path, &password) {
                    Ok(v) => {
                        let info = Self::info(&v);
                        self.vault = Some(v);
                        Reply::Migrated { report, info }
                    }
                    Err(e) => Reply::Err(e),
                }
            }
            Command::Lock => match self.close() {
                Ok(()) => Reply::Ok,
                Err(e) => Reply::Err(e),
            },
            Command::Touch => Reply::Ok, // activity is recorded by the loop
            Command::SetAutoLock(secs) => {
                self.idle.set_secs(secs);
                Reply::Ok
            }
            Command::Shutdown => Reply::Ok,
            other => {
                let test_kdf = self.test_kdf;
                let Some(v) = self.vault.as_mut() else { return Reply::NotUnlocked };
                Self::with_vault(v, test_kdf, &self.progress, &mut self.session, other)
            }
        }
    }

    fn with_vault(
        v: &mut Vault,
        test_kdf: Option<KdfParams>,
        progress: &JobProgress,
        session: &mut Option<Session>,
        cmd: Command,
    ) -> Reply {
        let r: Result<Reply, Error> = (|| match cmd {
            Command::List => Ok(Reply::Items(sorted(v.list()))),
            Command::GetCredential(id) => Ok(Reply::Credential(v.get_credential(id)?)),
            Command::SaveCredential { id, mut cred } => {
                let name = cred.service.trim().to_string();
                if name.is_empty() {
                    return Err(Error::InvalidParams("service name is required"));
                }
                match id {
                    Some(id) => {
                        let old = v.get_credential(id)?;
                        if !old.password.is_empty() && old.password != cred.password {
                            cred.history.insert(
                                0,
                                HistoryEntry { password: old.password.clone(), replaced: now_secs() },
                            );
                            cred.history.truncate(HISTORY_MAX);
                        }
                        v.set_inline(id, &cred.encode()?)?;
                        v.rename(id, &name)?;
                        Ok(Reply::Saved(id))
                    }
                    None => Ok(Reply::Saved(v.put_inline(ItemKind::Credential, &name, &[], &cred.encode()?)?)),
                }
            }
            Command::GetNote(id) => {
                let bytes = v.get_inline(id)?;
                let text = String::from_utf8(bytes.to_vec()).map_err(|_| Error::Corrupt("note is not text"))?;
                Ok(Reply::Note(Zeroizing::new(text)))
            }
            Command::SaveNote { id, title, text } => {
                let title = title.trim().to_string();
                if title.is_empty() {
                    return Err(Error::InvalidParams("note title is required"));
                }
                match id {
                    Some(id) => {
                        v.set_inline(id, text.as_bytes())?;
                        if v.info(id)?.name != title {
                            v.rename(id, &title)?;
                        }
                        Ok(Reply::Saved(id))
                    }
                    None => Ok(Reply::Saved(v.put_inline(ItemKind::Note, &title, &[], text.as_bytes())?)),
                }
            }
            Command::Rename(id, name) => {
                v.rename(id, name.trim())?;
                Ok(Reply::Ok)
            }
            Command::SetTags(id, tags) => {
                v.set_tags(id, &tags)?;
                Ok(Reply::Ok)
            }
            Command::Delete(id) => {
                v.delete(id)?;
                Ok(Reply::Ok)
            }
            Command::Logins => {
                let mut out = Vec::new();
                for it in v.list().into_iter().filter(|i| i.kind == ItemKind::Credential) {
                    let c = v.get_credential(it.id)?;
                    out.push((c.service.clone(), c.login.clone()));
                }
                Ok(Reply::Logins(out))
            }
            Command::ImportRecords { creds, tags } => {
                let items = creds.into_iter().map(|cred| ImportItem { cred, tags: Vec::new(), times: None }).collect();
                import_items(v, items, tags)
            }
            Command::ImportItems { items, tags } => import_items(v, items, tags),
            Command::Merge { keep, remove } => {
                if remove.is_empty() || remove.contains(&keep) {
                    return Err(Error::InvalidParams("nothing to merge"));
                }
                let mut k = v.get_credential(keep)?;
                let account = |c: &Credential| (crate::group::site_key(&c.url, &c.service), c.login.trim().to_lowercase());
                let who = account(&k);
                let mut tags = v.info(keep)?.tags;
                let mut others = Vec::new();
                for id in &remove {
                    let c = v.get_credential(*id)?;
                    if account(&c) != who || c.password != k.password {
                        return Err(Error::InvalidParams("these entries are not one account"));
                    }
                    for t in v.info(*id)?.tags {
                        if !tags.contains(&t) {
                            tags.push(t);
                        }
                    }
                    others.push(c);
                }
                for c in others {
                    for h in &c.history {
                        if !k.history.iter().any(|x| x.password == h.password) {
                            k.history.push(h.clone());
                        }
                    }
                    let n = c.notes.trim();
                    if !n.is_empty() && !k.notes.contains(n) {
                        if !k.notes.trim().is_empty() {
                            k.notes.push_str("\n\n");
                        }
                        k.notes.push_str(n);
                    }
                    if k.totp.is_none() {
                        k.totp = c.totp.clone();
                    }
                    for f in &c.fields {
                        if !k.fields.iter().any(|x| x.name == f.name) {
                            k.fields.push(f.clone());
                        }
                    }
                    k.favorite |= c.favorite;
                }
                k.history.sort_by(|a, b| b.replaced.cmp(&a.replaced));
                k.history.truncate(HISTORY_MAX);
                v.set_inline(keep, &k.encode()?)?;
                v.set_tags(keep, &tags)?;
                for id in remove {
                    v.delete(id)?;
                }
                Ok(Reply::Saved(keep))
            }
            Command::Sites => {
                let mut out = Vec::new();
                for it in v.list().into_iter().filter(|i| i.kind == ItemKind::Credential) {
                    let c = v.get_credential(it.id)?;
                    out.push(crate::group::Site { id: it.id, key: crate::group::site_key(&c.url, &c.service), login: c.login.clone() });
                }
                Ok(Reply::Sites(out))
            }
            Command::Audit { old_days } => {
                let mut all = Vec::new();
                for it in v.list().into_iter().filter(|i| i.kind == ItemKind::Credential) {
                    all.push((it.id, it.name.clone(), it.modified, v.get_credential(it.id)?));
                }
                Ok(Reply::Audit(crate::audit::audit_with(&all, now_secs(), old_days as i64)))
            }
            Command::ImportPath { path, remove_original } => {
                let id = files::import_path(v, &path, progress)?;
                let removed = if remove_original { files::remove_original(&path).map_err(|e| e.to_string()) } else { Ok(()) };
                Ok(Reply::Imported { id, removed })
            }
            Command::ExportItem { id, dest_dir } => Ok(Reply::Exported(files::export_item(v, id, &dest_dir, progress)?)),
            Command::ReadFile { id, max } => {
                let info = v.info(id)?;
                if info.kind != ItemKind::File {
                    return Err(Error::InvalidParams("only files can be viewed"));
                }
                if info.size > max {
                    return Err(Error::InvalidParams("the file is too large to view"));
                }
                // Reserved up front, so the buffer never grows and leaves copies behind.
                let mut buf = Zeroizing::new(Vec::with_capacity(info.size as usize));
                v.read_file(id, &mut *buf)?;
                Ok(Reply::Bytes(buf))
            }
            Command::OpenSession(id) => {
                if session.is_some() {
                    return Err(Error::Session("close the open RAM copy first".into()));
                }
                let info = v.info(id)?;
                progress.start(info.size);
                let dir = SecureDir::create()?;
                match session::open_item_with(&dir, v, id, &progress.cb()) {
                    Ok(open) => {
                        let reply = Reply::SessionOpened { name: info.name.clone(), path: open.path.clone() };
                        *session = Some(Session { dir, open, name: info.name });
                        Ok(reply)
                    }
                    Err(e) => {
                        let _ = dir.destroy();
                        Err(progress.map(e))
                    }
                }
            }
            Command::SyncSession { close } => {
                let Some(s) = session.as_mut() else { return Err(Error::Session("no RAM copy is open".into())) };
                progress.start(files::tree_bytes(&s.open.path));
                let changed = session::sync_back_with(v, &mut s.open, &progress.cb()).map_err(|e| progress.map(e))?;
                if close {
                    if let Some(s) = session.take() {
                        s.dir.destroy()?;
                    }
                }
                Ok(Reply::SessionSynced { changed, closed: close })
            }
            Command::VerifyPassword(pw) => {
                v.verify_password(&pw)?;
                Ok(Reply::Ok)
            }
            Command::ChangePassword { old, new, kdf_ms } => {
                let (kdf, weak) = kdf_for(test_kdf, kdf_ms);
                v.change_password(&old, &new, kdf, weak)?;
                Ok(Reply::Ok)
            }
            _ => Err(Error::InvalidParams("not a vault command")),
        })();
        r.unwrap_or_else(Reply::Err)
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn import_items(v: &mut Vault, items: Vec<ImportItem>, tags: Vec<String>) -> Result<Reply, Error> {
    let mut batch = Vec::with_capacity(items.len());
    for it in &items {
        let name = it.cred.service.trim().to_string();
        if name.is_empty() {
            return Err(Error::InvalidParams("every entry needs a service name"));
        }
        let mut all = tags.clone();
        for t in &it.tags {
            if !all.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                all.push(t.clone());
            }
        }
        batch.push((name, all, it.cred.encode()?, it.times));
    }
    let ids = v.put_inline_many_at(ItemKind::Credential, &batch)?;
    Ok(Reply::ImportedMany(ids.len()))
}
