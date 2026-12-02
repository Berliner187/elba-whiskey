//! The import wizard: drop a CSV export on the passwords list, check the preview, import.
//!
//! The file is read and parsed on a thread, the vault thread says which entries exist already,
//! and one commit adds everything. Passwords stay under a mask in the preview. Cell text lives
//! in wiped buffers (`elba_app::import::Table` and `Credential` zeroize on drop).
use super::{Elba, Kind, Purpose};
use elba_app::files as jobs;
use elba_app::import::{self, Candidate, Dup, Format, Mapping, Table};
use elba_app::Command;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

pub const FORMATS: [Format; 10] = [
    Format::Bitwarden,
    Format::OnePassword,
    Format::LastPass,
    Format::KeePass,
    Format::ProtonPass,
    Format::Dashlane,
    Format::Apple,
    Format::Chrome,
    Format::Firefox,
    Format::Generic,
];

/// Names of the six mappable fields, in the order of `Mapping`.
pub const SLOTS: [&str; 6] = ["Service", "Login", "Password", "URL", "Notes", "2FA"];

pub struct Wizard {
    pub path: PathBuf,
    pub table: Table,
    pub format: Format,
    pub mapping: Mapping,
    pub cands: Vec<Candidate>,
    pub skipped: usize,
    pub totp_bad: usize,
    pub existing: Vec<(String, String)>,
    pub include_dups: bool,
    pub remove_original: bool,
}

impl Wizard {
    /// Run the mapping over the table again (after the format or a column changed).
    pub fn refresh(&mut self) {
        let ex = import::extract(&self.table, &self.mapping);
        self.cands = ex.candidates;
        self.skipped = ex.skipped;
        self.totp_bad = ex.totp_bad;
        import::mark_duplicates(&mut self.cands, &self.existing);
    }

    pub fn dups(&self) -> usize {
        self.cands.iter().filter(|c| c.dup != Dup::No).count()
    }

    /// How many entries a click on Import adds.
    pub fn to_add(&self) -> usize {
        self.cands.iter().filter(|c| c.dup == Dup::No || self.include_dups).count()
    }

    fn slot(&mut self, i: usize) -> &mut Option<usize> {
        match i {
            0 => &mut self.mapping.service,
            1 => &mut self.mapping.login,
            2 => &mut self.mapping.password,
            3 => &mut self.mapping.url,
            4 => &mut self.mapping.notes,
            _ => &mut self.mapping.totp,
        }
    }

    pub fn slot_value(&self, i: usize) -> Option<usize> {
        match i {
            0 => self.mapping.service,
            1 => self.mapping.login,
            2 => self.mapping.password,
            3 => self.mapping.url,
            4 => self.mapping.notes,
            _ => self.mapping.totp,
        }
    }
}

type Loaded = Result<(PathBuf, Table), import::Error>;

pub struct Loading {
    rx: mpsc::Receiver<Loaded>,
}

fn load(path: &Path) -> Loaded {
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(import::MAX_BYTES as u64 + 1).read_to_end(&mut buf))
        .map_err(|_| import::Error::Malformed("the file could not be read"))?;
    let text = import::decode_text(&buf)?;
    drop(zeroize::Zeroizing::new(buf));
    Ok((path.to_path_buf(), import::parse_any(&text)?))
}

impl Elba {
    // ------------------------------------------------------------------ tests and state

    /// `(format, entries to add, duplicates, skipped rows)` while the wizard is open.
    pub fn import_summary(&self) -> Option<(Format, usize, usize, usize)> {
        let w = self.wizard.as_ref()?;
        Some((w.format, w.to_add(), w.dups(), w.skipped))
    }

    pub fn import_open(&self) -> bool {
        self.wizard.is_some() || self.import_rx.is_some()
    }

    // ------------------------------------------------------------------ steps

    /// A CSV file was dropped on the passwords list.
    pub(super) fn import_start(&mut self, path: PathBuf) {
        if self.import_open() {
            self.say(Kind::Info, "Finish or cancel the open import first.");
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.import_rx = Some(Loading { rx });
        self.busy = Some("Reading the file...");
        std::thread::spawn(move || {
            let _ = tx.send(load(&path));
        });
    }

    /// Called from the timer.
    pub(super) fn import_poll(&mut self) {
        let got = match self.import_rx.as_ref().map(|l| l.rx.try_recv()) {
            Some(Ok(g)) => g,
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.import_rx = None;
                self.busy = None;
                self.say(Kind::Err, "Could not read the file.");
                return;
            }
            _ => return,
        };
        self.import_rx = None;
        self.busy = None;
        match got {
            Ok((path, table)) => {
                let format = import::detect(&table.header);
                let mapping = import::mapping_for(format, &table.header);
                let mut w = Wizard {
                    path,
                    table,
                    format,
                    mapping,
                    cands: Vec::new(),
                    skipped: 0,
                    totp_bad: 0,
                    existing: Vec::new(),
                    include_dups: false,
                    remove_original: false,
                };
                w.refresh();
                // Park it; the vault thread says which entries exist already.
                self.wizard = Some(w);
                self.send(Command::Logins, Purpose::ImportLogins);
            }
            Err(e) => self.say(Kind::Err, format!("Import: {e}.")),
        }
    }

    pub(super) fn import_logins(&mut self, existing: Vec<(String, String)>) {
        if let Some(w) = self.wizard.as_mut() {
            w.existing = existing;
            w.refresh();
            let n = w.cands.len();
            let name = w.format.name();
            self.say(Kind::Info, format!("{n} entries found ({name}). Check the preview, then import."));
        }
    }

    pub(super) fn import_cancel(&mut self) {
        self.wizard = None;
        self.import_rx = None;
    }

    pub(super) fn import_format(&mut self) {
        if let Some(w) = self.wizard.as_mut() {
            let i = FORMATS.iter().position(|f| *f == w.format).unwrap_or(0);
            w.format = FORMATS[(i + 1) % FORMATS.len()];
            w.mapping = import::mapping_for(w.format, &w.table.header);
            w.refresh();
        }
    }

    pub(super) fn import_map(&mut self, slot: usize) {
        if let Some(w) = self.wizard.as_mut() {
            let cols = w.table.header.len();
            let next = match w.slot_value(slot) {
                None if cols > 0 => Some(0),
                Some(i) if i + 1 < cols => Some(i + 1),
                _ => None,
            };
            *w.slot(slot) = next;
            w.refresh();
        }
    }

    pub(super) fn import_toggle_dups(&mut self) {
        if let Some(w) = self.wizard.as_mut() {
            w.include_dups = !w.include_dups;
        }
    }

    pub(super) fn import_toggle_remove(&mut self) {
        if let Some(w) = self.wizard.as_mut() {
            w.remove_original = !w.remove_original;
        }
    }

    pub(super) fn import_run(&mut self) {
        let Some(w) = self.wizard.as_ref() else { return };
        if self.busy.is_some() {
            return;
        }
        let creds: Vec<_> = w
            .cands
            .iter()
            .filter(|c| c.dup == Dup::No || w.include_dups)
            .map(|c| elba_app::engine::ImportItem { cred: c.cred.clone(), tags: c.folder_tag.clone().into_iter().collect(), times: c.times() })
            .collect();
        if creds.is_empty() {
            self.say(Kind::Info, "Nothing to import: every entry is already in the vault.");
            return;
        }
        let tags = vec![w.format.tag().to_string()];
        self.busy = Some("Importing...");
        self.send(Command::ImportItems { items: creds, tags }, Purpose::ImportRecords);
    }

    pub(super) fn import_done(&mut self, n: usize) {
        let Some(w) = self.wizard.take() else { return };
        self.send(Command::List, Purpose::Relist);
        let plural = if n == 1 { "" } else { "s" };
        let mut msg = format!("Imported {n} entr{}, tagged #{}.", if n == 1 { "y" } else { "ies" }, w.format.tag());
        let _ = plural;
        if w.totp_bad > 0 {
            msg.push_str(&format!(" {} one-time codes could not be read.", w.totp_bad));
        }
        let mut kind = Kind::Ok;
        if w.remove_original {
            match jobs::remove_original(&w.path) {
                Ok(()) => msg.push_str(" The export file was overwritten and deleted; on an SSD or APFS the old bytes may still be recoverable."),
                Err(e) => {
                    kind = Kind::Err;
                    msg.push_str(&format!(" The export file could not be removed: {e}."));
                }
            }
        } else {
            msg.push_str(" The export file is still on disk and holds every password in the clear: delete it.");
        }
        self.say(kind, msg);
    }
}
