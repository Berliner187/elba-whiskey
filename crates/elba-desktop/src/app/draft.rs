//! The entry being created or edited: plain data plus the rules for turning it into a
//! `Credential`. No drawing here, so it can be tested without a window.
use elba_app::entries;
use elba_app::generator::{self, Charset};
use elba_app::secret::{SecretBuf, SecretEdit};
use elba_app::totp::{self, Parsed};
use elba_core::items::{Credential, CustomField, Totp};
use elba_core::ItemId;
use iced::widget::text_editor;
use zeroize::{Zeroize, Zeroizing};

pub struct DraftField {
    pub name: String,
    pub value: String,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenKind {
    Password,
    Phrase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenSet {
    Lower,
    Upper,
    Digits,
    Symbols,
}

#[derive(Clone, Debug)]
pub enum DraftEdit {
    Service(String),
    Login(String),
    Url(String),
    Tags(String),
    Notes(text_editor::Action),
    /// A pasted secret or `otpauth://` link.
    Totp(String),
    TotpRemove,
    ToggleFavorite,
    Password(SecretEdit),
    AddField,
    RemoveField(usize),
    FieldName(usize, String),
    FieldValue(usize, String),
    FieldHidden(usize),
    GenKind(GenKind),
    GenLen(i32),
    GenSet(GenSet),
    GenWords(i32),
    GenCapitalize,
    Generate,
}

#[derive(Clone, Copy)]
pub struct Gen {
    pub kind: GenKind,
    pub len: usize,
    pub cs: Charset,
    pub words: usize,
    pub capitalize: bool,
}

impl Default for Gen {
    fn default() -> Self {
        Gen { kind: GenKind::Password, len: 20, cs: Charset::default(), words: 6, capitalize: false }
    }
}

impl Gen {
    pub fn bits(&self) -> f64 {
        match self.kind {
            GenKind::Password => generator::password_bits(self.len, self.cs),
            GenKind::Phrase => generator::passphrase_bits(self.words),
        }
    }

    pub fn make(&self) -> Zeroizing<String> {
        match self.kind {
            GenKind::Password => generator::generate(self.len, self.cs),
            GenKind::Phrase => generator::passphrase(self.words, "-", self.capitalize),
        }
    }
}

pub struct Draft {
    pub id: Option<ItemId>,
    /// The entry as stored (history, TOTP, anything this form does not edit travels with it).
    pub base: Credential,
    pub service: String,
    pub login: String,
    pub url: String,
    pub tags: String,
    pub notes: text_editor::Content,
    pub favorite: bool,
    pub password: SecretBuf,
    /// What was typed or pasted for the one-time code (secret key or link).
    pub totp_input: String,
    /// Set from a QR picture.
    pub totp_new: Option<Totp>,
    pub totp_remove: bool,
    pub fields: Vec<DraftField>,
    pub gen: Gen,
    /// The password just generated, shown in the clear for a few seconds.
    pub shown: Option<Zeroizing<String>>,
}

pub const MAX_FIELDS: usize = 12;

impl Draft {
    pub fn new() -> Draft {
        Draft {
            id: None,
            base: Credential::default(),
            service: String::new(),
            login: String::new(),
            url: String::new(),
            tags: String::new(),
            notes: text_editor::Content::new(),
            favorite: false,
            password: SecretBuf::new(),
            totp_input: String::new(),
            totp_new: None,
            totp_remove: false,
            fields: Vec::new(),
            gen: Gen::default(),
            shown: None,
        }
    }

    pub fn from_entry(id: ItemId, c: &Credential, item_tags: &[String]) -> Draft {
        let mut d = Draft::new();
        d.id = Some(id);
        d.base = c.clone();
        d.service = c.service.clone();
        d.login = c.login.clone();
        d.url = c.url.clone();
        d.tags = entries::user_tags(item_tags).join(", ");
        d.notes = text_editor::Content::with_text(&c.notes);
        d.favorite = c.favorite || entries::is_favorite(item_tags);
        d.password.set(&c.password);
        d.fields = c
            .fields
            .iter()
            .map(|f| DraftField { name: f.name.clone(), value: f.value.clone(), hidden: f.hidden })
            .collect();
        d
    }

    /// The tags to store with the item.
    pub fn tags_to_store(&self) -> Vec<String> {
        entries::compose_tags(&entries::parse_tags(&self.tags), self.favorite)
    }

    /// What the one-time-code box holds, if it holds something readable:
    /// `Ok(Some(account))` for one account, `Err(why)` otherwise.
    pub fn totp_check(&self) -> Option<Result<Parsed, String>> {
        if self.totp_new.is_some() || self.totp_input.trim().is_empty() {
            return None;
        }
        Some(match totp::parse_any(&self.totp_input) {
            Ok(mut got) if got.items.len() == 1 => Ok(got.items.remove(0)),
            Ok(got) => Err(format!(
                "That export holds {} accounts. Close this form and drop the picture on the list to add them all.",
                got.items.len()
            )),
            Err(e) => Err(format!("One-time code: {e}.")),
        })
    }

    /// Take the account from a QR picture. Empty service and login are filled in from it.
    pub fn attach(&mut self, p: Parsed) {
        if self.service.trim().is_empty() {
            self.service = p.title().to_string();
        }
        if self.login.trim().is_empty() {
            self.login = p.account.clone();
        }
        self.totp_new = Some(p.totp.clone());
        self.totp_input.zeroize();
        self.totp_remove = false;
    }

    /// Why this draft cannot be saved yet, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.service.trim().is_empty() {
            return Some("The service name is required.".to_string());
        }
        match self.totp_check() {
            Some(Err(why)) => Some(why),
            _ => None,
        }
    }

    pub fn to_credential(&self) -> Credential {
        let mut c = self.base.clone();
        c.service = self.service.trim().to_string();
        c.login = self.login.trim().to_string();
        c.url = self.url.trim().to_string();
        let mut notes = self.notes.text();
        while notes.ends_with('\n') {
            notes.pop(); // the editor always ends its text with a newline
        }
        c.notes = notes;
        c.favorite = self.favorite;
        if self.totp_remove {
            c.totp = None;
        } else if let Some(t) = &self.totp_new {
            c.totp = Some(t.clone());
        } else if let Some(Ok(p)) = self.totp_check() {
            c.totp = Some(p.totp.clone());
        }
        c.password = self.password.as_str().to_string();
        c.fields = self
            .fields
            .iter()
            .filter(|f| !f.name.trim().is_empty() || !f.value.is_empty())
            .map(|f| CustomField { name: f.name.trim().to_string(), value: f.value.clone(), hidden: f.hidden })
            .collect();
        c
    }

    /// Apply one edit. Returns a message for the user if something was refused.
    pub fn apply(&mut self, e: DraftEdit) -> Option<&'static str> {
        match e {
            DraftEdit::Service(s) => self.service = s,
            DraftEdit::Login(s) => self.login = s,
            DraftEdit::Url(s) => self.url = s,
            DraftEdit::Tags(s) => self.tags = s,
            DraftEdit::Notes(a) => self.notes.perform(a),
            DraftEdit::Totp(s) => {
                self.totp_input.zeroize();
                self.totp_input = s;
                self.totp_new = None;
                self.totp_remove = false;
            }
            DraftEdit::TotpRemove => {
                self.totp_input.zeroize();
                self.totp_new = None;
                self.totp_remove = true;
            }
            DraftEdit::ToggleFavorite => self.favorite = !self.favorite,
            DraftEdit::Password(p) => {
                self.shown = None; // what is on screen would no longer match
                if !self.password.apply(p) {
                    return Some("That does not fit: a password is at most 256 bytes.");
                }
            }
            DraftEdit::AddField => {
                if self.fields.len() >= MAX_FIELDS {
                    return Some("That is the most custom fields one entry can have.");
                }
                self.fields.push(DraftField { name: String::new(), value: String::new(), hidden: false });
            }
            DraftEdit::RemoveField(i) => {
                if i < self.fields.len() {
                    let mut f = self.fields.remove(i);
                    f.value.zeroize();
                }
            }
            DraftEdit::FieldName(i, s) => {
                if let Some(f) = self.fields.get_mut(i) {
                    f.name = s;
                }
            }
            DraftEdit::FieldValue(i, s) => {
                if let Some(f) = self.fields.get_mut(i) {
                    f.value = s;
                }
            }
            DraftEdit::FieldHidden(i) => {
                if let Some(f) = self.fields.get_mut(i) {
                    f.hidden = !f.hidden;
                }
            }
            DraftEdit::GenKind(k) => self.gen.kind = k,
            DraftEdit::GenLen(d) => {
                self.gen.len = (self.gen.len as i32 + d).clamp(generator::PASSWORD_MIN as i32, generator::PASSWORD_MAX as i32) as usize
            }
            DraftEdit::GenWords(d) => {
                self.gen.words = (self.gen.words as i32 + d).clamp(generator::WORDS_MIN as i32, generator::WORDS_MAX as i32) as usize
            }
            DraftEdit::GenCapitalize => self.gen.capitalize = !self.gen.capitalize,
            DraftEdit::GenSet(w) => {
                let mut cs = self.gen.cs;
                match w {
                    GenSet::Lower => cs.lower = !cs.lower,
                    GenSet::Upper => cs.upper = !cs.upper,
                    GenSet::Digits => cs.digits = !cs.digits,
                    GenSet::Symbols => cs.symbols = !cs.symbols,
                }
                // At least one group stays on.
                if cs.lower || cs.upper || cs.digits || cs.symbols {
                    self.gen.cs = cs;
                }
            }
            DraftEdit::Generate => {
                let p = self.gen.make();
                if !self.password.set(&p) {
                    return Some("The generated password does not fit.");
                }
                self.shown = Some(p);
            }
        }
        None
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.service.zeroize();
        self.login.zeroize();
        self.url.zeroize();
        self.tags.zeroize();
        self.totp_input.zeroize();
        for f in &mut self.fields {
            f.value.zeroize();
            f.name.zeroize();
        }
        // The editor's own copy of the notes is replaced, not wiped: documented in SPEC.
        self.notes = text_editor::Content::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elba_core::items::HistoryEntry;

    fn stored() -> Credential {
        let mut c = Credential::new("GitHub", "kozak", "old-pw", "https://github.com", "line one\nline two");
        c.history.push(HistoryEntry { password: "older".into(), replaced: 1_700_000_000 });
        c.fields.push(CustomField { name: "pin".into(), value: "1234".into(), hidden: true });
        c.favorite = true;
        c
    }

    #[test]
    fn editing_keeps_everything_the_form_does_not_show() {
        let c = stored();
        let mut d = Draft::from_entry(7, &c, &["\u{2605}".to_string(), "work".to_string()]);
        assert_eq!(d.tags, "work");
        assert!(d.favorite);
        d.apply(DraftEdit::Service("GitHub 2".into()));
        let out = d.to_credential();
        assert_eq!(out.service, "GitHub 2");
        assert_eq!(out.password, "old-pw", "an untouched password stays");
        assert_eq!(out.history.len(), 1, "the history travels with the entry");
        assert_eq!(out.notes, "line one\nline two");
        assert_eq!(out.fields[0].value, "1234");
        assert_eq!(d.tags_to_store(), ["\u{2605}", "work"]);
    }

    const LINK: &str = "otpauth://totp/Example:alice@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

    #[test]
    fn a_pasted_link_or_secret_sets_the_one_time_code() {
        let mut d = Draft::new();
        d.apply(DraftEdit::Service("Example".into()));
        assert!(d.to_credential().totp.is_none());
        d.apply(DraftEdit::Totp("jbsw y3dp ehpk 3pxp".into()));
        assert!(d.problem().is_none());
        let t = d.to_credential().totp.clone().expect("secret taken");
        assert_eq!((t.digits, t.period, t.algorithm), (6, 30, 0));
        d.apply(DraftEdit::Totp(LINK.into()));
        assert_eq!(d.to_credential().totp.clone().unwrap().secret, t.secret);
    }

    #[test]
    fn an_unreadable_one_time_code_blocks_saving_with_a_reason() {
        let mut d = Draft::new();
        d.apply(DraftEdit::Service("Example".into()));
        d.apply(DraftEdit::Totp("not base32!".into()));
        assert!(d.problem().unwrap().contains("base32"));
        d.apply(DraftEdit::Totp(String::new()));
        assert!(d.problem().is_none(), "an empty box means no change");
    }

    #[test]
    fn the_stored_one_time_code_stays_unless_removed_or_replaced() {
        let mut c = stored();
        c.totp = Some(Totp { secret: b"12345678901234567890".to_vec(), digits: 8, period: 30, algorithm: 1 });
        let mut d = Draft::from_entry(1, &c, &[]);
        assert!(d.to_credential().totp == c.totp, "untouched: kept as it was, 8 digits and SHA-256 included");
        d.apply(DraftEdit::TotpRemove);
        assert!(d.to_credential().totp.is_none());
        d.apply(DraftEdit::Totp(LINK.into())); // typing after removing puts a new one in
        let t = d.to_credential().totp.clone().unwrap();
        assert_eq!(t.digits, 6);
    }

    #[test]
    fn a_qr_account_fills_the_empty_name_and_login_only() {
        let p = totp::parse_otpauth(LINK).unwrap();
        let mut d = Draft::new();
        d.attach(p);
        assert_eq!((d.service.as_str(), d.login.as_str()), ("Example", "alice@example.com"));
        assert!(d.to_credential().totp.is_some());
        let mut d = Draft::new();
        d.apply(DraftEdit::Service("Mine".into()));
        d.apply(DraftEdit::Login("me".into()));
        d.attach(totp::parse_otpauth(LINK).unwrap());
        assert_eq!((d.service.as_str(), d.login.as_str()), ("Mine", "me"));
    }

    #[test]
    fn a_google_export_with_many_accounts_is_not_forced_into_one_entry() {
        let mig = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../elba-app/tests/fixtures/migration.txt")).unwrap();
        let mut d = Draft::new();
        d.apply(DraftEdit::Service("X".into()));
        d.apply(DraftEdit::Totp(mig));
        assert!(d.problem().unwrap().contains("2 accounts"));
    }

    #[test]
    fn a_new_draft_needs_a_service_name() {
        let mut d = Draft::new();
        assert!(d.problem().is_some());
        d.apply(DraftEdit::Service("  ".into()));
        assert!(d.problem().is_some());
        d.apply(DraftEdit::Service(" Mail ".into()));
        assert!(d.problem().is_none());
        assert_eq!(d.to_credential().service, "Mail");
    }

    #[test]
    fn password_edits_and_generation_fill_the_secret_buffer() {
        let mut d = Draft::new();
        for ch in ["\u{43f}", "w", "1"] {
            d.apply(DraftEdit::Password(SecretEdit::Insert(ch.into())));
        }
        d.apply(DraftEdit::Password(SecretEdit::Backspace));
        assert_eq!(d.to_credential().password, "\u{43f}w");
        d.apply(DraftEdit::Generate);
        let shown = d.shown.clone().expect("the generated password is shown");
        assert_eq!(d.to_credential().password, *shown);
        assert_eq!(shown.chars().count(), 20);
        d.apply(DraftEdit::Password(SecretEdit::Insert("x".into())));
        assert!(d.shown.is_none(), "typing hides the old generated text");
    }

    #[test]
    fn generator_settings_stay_in_range_and_keep_one_group_on() {
        let mut d = Draft::new();
        for _ in 0..200 {
            d.apply(DraftEdit::GenLen(10));
        }
        assert_eq!(d.gen.len, 128);
        for _ in 0..200 {
            d.apply(DraftEdit::GenLen(-10));
            d.apply(DraftEdit::GenWords(-1));
        }
        assert_eq!((d.gen.len, d.gen.words), (4, 3));
        for s in [GenSet::Lower, GenSet::Upper, GenSet::Digits, GenSet::Symbols] {
            d.apply(DraftEdit::GenSet(s));
        }
        let cs = d.gen.cs;
        assert!(cs.lower || cs.upper || cs.digits || cs.symbols);
        d.apply(DraftEdit::GenKind(GenKind::Phrase));
        d.apply(DraftEdit::GenWords(3));
        d.apply(DraftEdit::Generate);
        assert!(d.shown.clone().unwrap().contains('-'), "a passphrase is words joined by hyphens");
    }

    #[test]
    fn custom_fields_can_be_added_changed_hidden_and_removed() {
        let mut d = Draft::new();
        d.apply(DraftEdit::AddField);
        d.apply(DraftEdit::FieldName(0, " PIN ".into()));
        d.apply(DraftEdit::FieldValue(0, "4321".into()));
        d.apply(DraftEdit::FieldHidden(0));
        d.apply(DraftEdit::AddField); // left empty: dropped when saving
        let c = d.to_credential();
        assert_eq!(c.fields.len(), 1);
        assert_eq!((c.fields[0].name.as_str(), c.fields[0].value.as_str(), c.fields[0].hidden), ("PIN", "4321", true));
        d.apply(DraftEdit::RemoveField(0));
        assert_eq!(d.fields.len(), 1);
        for _ in 0..MAX_FIELDS {
            d.apply(DraftEdit::AddField);
        }
        assert_eq!(d.fields.len(), MAX_FIELDS);
        assert!(d.apply(DraftEdit::AddField).is_some(), "the limit is explained");
        d.apply(DraftEdit::RemoveField(99)); // out of range: nothing happens
    }
}
