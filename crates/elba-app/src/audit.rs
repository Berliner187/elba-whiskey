//! Offline password audit: weak, repeated and old passwords. Nothing leaves the machine and
//! no password appears in the report: it names entries, never secrets.
//!
//! Strength is an ESTIMATE from length, the kinds of characters, repeats, simple sequences and
//! a short list of very common passwords. It is not a guarantee, and it cannot know whether a
//! password has leaked (that would need the network).
use crate::import::{self, CHANGED_FIELD};
use elba_core::items::Credential;
use elba_core::ItemId;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Below this many estimated bits a password is called weak.
pub const WEAK_BITS: f64 = 45.0;
/// A password not changed for this long is called old.
pub const OLD_DAYS: i64 = 365;

const COMMON: &[&str] = &[
    "password", "123456", "12345678", "123456789", "1234567890", "qwerty", "qwerty123", "abc123", "111111", "000000",
    "iloveyou", "admin", "welcome", "login", "letmein", "monkey", "dragon", "master", "sunshine", "princess", "football",
    "baseball", "shadow", "superman", "trustno1", "passw0rd", "p@ssw0rd", "password1", "password123", "qazwsx",
    "zaq12wsx", "1q2w3e4r", "1qaz2wsx", "q1w2e3r4", "qwertyuiop", "asdfghjkl", "zxcvbnm", "654321", "666666", "121212",
    "123123", "123321", "7777777", "987654321", "michael", "jordan", "harley", "ranger", "hunter2", "hunter", "secret",
    "changeme", "default", "test", "guest", "root", "toor", "pass", "pass123", "temp", "temp123", "freedom", "whatever",
    "qwer1234", "12341234", "11111111", "00000000", "aaaaaa", "google", "facebook", "starwars", "cheese", "computer",
    "йцукен", "пароль", "привет", "123qwe", "qwe123", "1qazxsw2", "123654", "159753", "147258369",
];

const ROWS: &[&str] = &["qwertyuiop", "asdfghjkl", "zxcvbnm", "1234567890", "abcdefghijklmnopqrstuvwxyz", "йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"];

/// Length of the longest piece of a keyboard row (either direction) found in `lower`.
fn longest_row_run(lower: &str) -> usize {
    let mut best = 0;
    for row in ROWS {
        let fwd: Vec<char> = row.chars().collect();
        let rev: Vec<char> = fwd.iter().rev().copied().collect();
        for r in [&fwd, &rev] {
            for len in (4..=r.len()).rev() {
                if len <= best {
                    break;
                }
                if r.windows(len).any(|w| lower.contains(&w.iter().collect::<String>())) {
                    best = len;
                    break;
                }
            }
        }
    }
    best
}

/// Estimated strength in bits (a rough lower-bound style estimate).
pub fn strength_bits(pw: &str) -> f64 {
    let chars: Vec<char> = pw.chars().collect();
    if chars.is_empty() {
        return 0.0;
    }
    let lower = pw.to_lowercase();
    let stripped = lower.trim_end_matches(|c: char| c.is_ascii_digit() || c == '!' || c == '.');
    if COMMON.contains(&lower.as_str()) || COMMON.contains(&stripped) {
        return 8.0;
    }
    let mut pool: f64 = 0.0;
    if chars.iter().any(|c| c.is_ascii_lowercase()) {
        pool += 26.0;
    }
    if chars.iter().any(|c| c.is_ascii_uppercase()) {
        pool += 26.0;
    }
    if chars.iter().any(|c| c.is_ascii_digit()) {
        pool += 10.0;
    }
    if chars.iter().any(|c| c.is_ascii_punctuation() || *c == ' ') {
        pool += 33.0;
    }
    if chars.iter().any(|c| !c.is_ascii()) {
        pool += 60.0;
    }
    let mut distinct: Vec<char> = chars.clone();
    distinct.sort_unstable();
    distinct.dedup();
    // Repeating the same few characters adds little.
    let mut eff = (chars.len() as f64).min(distinct.len() as f64 * 2.0);
    // Runs like 'abc', '321'.
    let mut run = 0usize;
    for w in chars.windows(3) {
        let (a, b, c) = (w[0] as i64, w[1] as i64, w[2] as i64);
        if b - a == c - b && (b - a).abs() == 1 {
            run += 1;
        }
    }
    eff -= run as f64;
    // Keyboard rows and the alphabet, forwards or backwards, four or more in a row.
    let long = longest_row_run(&lower);
    if long >= 4 {
        eff -= long as f64 - 1.0;
    }
    (eff.max(1.0) * pool.max(10.0).log2()).max(0.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub id: ItemId,
    pub name: String,
    pub detail: String,
    /// When the password was last changed, Unix seconds (0 for the weak ones).
    pub when: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub members: Vec<(ItemId, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Entries that have a password.
    pub checked: usize,
    pub weak: Vec<Finding>,
    /// The same password on different sites or accounts.
    pub repeated: Vec<Group>,
    pub old: Vec<Finding>,
    /// The same site, the same login and the same password more than once: one account that was
    /// saved several times (`google.com` and `google.com/login`, say). Newest first in a group.
    pub duplicates: Vec<Group>,
}

impl Report {
    pub fn problems(&self) -> usize {
        self.weak.len() + self.repeated.iter().map(|g| g.members.len()).sum::<usize>() + self.old.len() + self.duplicates.iter().map(|g| g.members.len()).sum::<usize>()
    }
}

/// When the password was last changed: the date kept from an import, else `modified`.
pub fn changed_at(c: &Credential, modified: i64) -> i64 {
    c.fields
        .iter()
        .find(|f| f.name == CHANGED_FIELD)
        .and_then(|f| import::parse_date(&f.value))
        .unwrap_or(modified)
}

/// `entries`: id, entry name, last-modified Unix time, content. `now`: Unix seconds.
pub fn audit(entries: &[(ItemId, String, i64, Credential)], now: i64) -> Report {
    audit_with(entries, now, OLD_DAYS)
}

/// The same, with the number of days after which a password counts as old.
pub fn audit_with(entries: &[(ItemId, String, i64, Credential)], now: i64, old_after_days: i64) -> Report {
    let mut r = Report::default();
    let mut old_days: HashMap<ItemId, i64> = HashMap::new();
    let mut by_hash: HashMap<[u8; 32], Vec<(ItemId, String)>> = HashMap::new();
    // One account = site + login + password.
    let mut who: HashMap<ItemId, (String, String)> = HashMap::new();
    let mut by_account: HashMap<(String, String, [u8; 32]), Vec<(ItemId, String, i64)>> = HashMap::new();
    for (id, name, modified, c) in entries {
        if c.password.is_empty() {
            continue;
        }
        r.checked += 1;
        let bits = strength_bits(&c.password);
        if bits < WEAK_BITS {
            let n = c.password.chars().count();
            let why = if bits <= 8.0 {
                "a very common password".to_string()
            } else if n < 8 {
                format!("short: {n} characters")
            } else {
                format!("easy to guess (about {} bits)", bits.round() as i64)
            };
            r.weak.push(Finding { id: *id, name: name.clone(), detail: why, when: 0 });
        }
        let h: [u8; 32] = Sha256::digest(c.password.as_bytes()).into();
        by_hash.entry(h).or_default().push((*id, name.clone()));
        let key = crate::group::site_key(&c.url, &c.service);
        let login = c.login.trim().to_lowercase();
        who.insert(*id, (key.clone(), login.clone()));
        if !key.is_empty() {
            by_account.entry((key, login, h)).or_default().push((*id, name.clone(), *modified));
        }
        let when = changed_at(c, *modified);
        let days = (now - when) / 86_400;
        if days > old_after_days {
            old_days.insert(*id, days);
            r.old.push(Finding { id: *id, name: name.clone(), detail: format!("not changed for {} days", days), when });
        }
    }
    // Saved twice is not "the same password on two services": such a group counts as one account.
    let mut dups: Vec<Group> = by_account
        .into_values()
        .filter(|m| m.len() > 1)
        .map(|mut m| {
            m.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
            Group { members: m.into_iter().map(|(id, name, _)| (id, name)).collect() }
        })
        .collect();
    dups.sort_by(|a, b| b.members.len().cmp(&a.members.len()).then_with(|| a.members[0].1.to_lowercase().cmp(&b.members[0].1.to_lowercase())));
    r.duplicates = dups;
    let mut groups: Vec<Group> = by_hash.into_values().filter(|m| {
        let mut ids: Vec<&(String, String)> = m.iter().filter_map(|(id, _)| who.get(id)).collect();
        ids.sort();
        ids.dedup();
        m.len() > 1 && ids.len() > 1
    }).map(|mut members| {
        members.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        Group { members }
    }).collect();
    groups.sort_by(|a, b| b.members.len().cmp(&a.members.len()).then_with(|| a.members[0].1.cmp(&b.members[0].1)));
    r.repeated = groups;
    r.weak.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    r.old.sort_by(|a, b| old_days[&b.id].cmp(&old_days[&a.id]).then_with(|| a.name.cmp(&b.name)));
    r
}
