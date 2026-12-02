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
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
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
    VerifyPassword(Zeroizing<String>),
    ChangePassword { old: Zeroizing<String>, new: Zeroizing<String>, kdf_ms: u32 },
    Shutdown,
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
    next: AtomicU64,
    join: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn spawn(opts: EngineOptions) -> Engine {
        let (tx, req_rx) = channel::<Request>();
        let (ev_tx, rx) = channel::<Event>();
        let join = std::thread::Builder::new()
            .name("elba-vault".into())
            .spawn(move || run(req_rx, ev_tx, opts))
            .expect("cannot start the vault thread");
        Engine { tx, rx, next: AtomicU64::new(1), join: Some(join) }
    }

    /// Queue a command and return at once. The id comes back in the matching `Event::Reply`.
    pub fn send(&self, cmd: Command) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Request { id, cmd });
        id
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

struct State {
    vault: Option<Vault>,
    idle: IdleLock,
    test_kdf: Option<KdfParams>,
}

fn run(rx: Receiver<Request>, tx: Sender<Event>, opts: EngineOptions) {
    let mut st = State {
        vault: None,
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
    fn close(&mut self) -> Result<(), Error> {
        match self.vault.take() {
            Some(v) => v.close(),
            None => Ok(()),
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
                Self::with_vault(v, test_kdf, other)
            }
        }
    }

    fn with_vault(v: &mut Vault, test_kdf: Option<KdfParams>, cmd: Command) -> Reply {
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
