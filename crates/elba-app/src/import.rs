//! Importing passwords from other managers' CSV exports.
//!
//! The file is read into memory, parsed with a small strict-but-forgiving CSV reader, matched
//! to a known format by its header, and turned into credentials. Every buffer that holds
//! cell text is wiped when dropped. Nothing here touches the disk or the vault: the engine
//! writes the result in one commit.
use crate::totp;
use elba_core::items::{Credential, CustomField};
use std::fmt;
use zeroize::{Zeroize, Zeroizing};

/// Largest file read.
pub const MAX_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_ROWS: usize = 50_000;
pub const MAX_COLS: usize = 64;
pub const MAX_CELL: usize = 64 * 1024;
/// Name of the custom field that keeps the date a password was last changed elsewhere.
pub const CHANGED_FIELD: &str = "Password changed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooBig,
    Empty,
    /// Not UTF-8 or UTF-16 text.
    Encoding,
    Malformed(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooBig => write!(f, "the file is too large for an import"),
            Error::Empty => write!(f, "the file is empty"),
            Error::Encoding => write!(f, "the file is not text (UTF-8 or UTF-16)"),
            Error::Malformed(why) => write!(f, "cannot read this file: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A parsed CSV file. The cells are wiped on drop.
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Drop for Table {
    fn drop(&mut self) {
        for r in &mut self.rows {
            for c in r.iter_mut() {
                c.zeroize();
            }
        }
        for c in &mut self.header {
            c.zeroize();
        }
    }
}

/// Bytes to text: UTF-8 (with or without a BOM) or UTF-16 with a BOM (what Excel writes).
pub fn decode_text(bytes: &[u8]) -> Result<Zeroizing<String>, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::TooBig);
    }
    if bytes.is_empty() {
        return Err(Error::Empty);
    }
    let utf16 = |b: &[u8], le: bool| -> Result<Zeroizing<String>, Error> {
        if b.len() % 2 != 0 {
            return Err(Error::Encoding);
        }
        let units: Vec<u16> = b.chunks_exact(2).map(|p| if le { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
        String::from_utf16(&units).map(Zeroizing::new).map_err(|_| Error::Encoding)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(body).map(|s| Zeroizing::new(s.to_owned())).map_err(|_| Error::Encoding)
}

/// A file of any supported kind: Bitwarden's JSON export, or CSV.
pub fn parse_any(text: &str) -> Result<Table, Error> {
    if crate::bwjson::looks_like_json(text) {
        crate::bwjson::to_table(text)
    } else {
        parse_csv(text)
    }
}

/// Parse CSV. The delimiter (comma, semicolon or tab) is taken from the first line. Quoted
/// cells may hold the delimiter, quotes (doubled) and line breaks. Blank lines are skipped.
pub fn parse_csv(text: &str) -> Result<Table, Error> {
    let delim = sniff(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false; // inside quotes
    let mut was_quoted = false; // the cell began with a quote (so an empty cell is still a cell)
    let mut chars = text.chars().peekable();

    macro_rules! end_cell {
        () => {{
            if cell.len() > MAX_CELL {
                wipe(&mut rows, &mut row, &mut cell);
                return Err(Error::Malformed("a cell is far too long"));
            }
            row.push(std::mem::take(&mut cell));
            if row.len() > MAX_COLS {
                wipe(&mut rows, &mut row, &mut cell);
                return Err(Error::Malformed("too many columns"));
            }
            was_quoted = false;
        }};
    }
    macro_rules! end_row {
        () => {{
            end_cell!();
            let blank = row.len() == 1 && row[0].is_empty() && !was_quoted;
            if blank {
                row.clear();
            } else {
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_ROWS + 1 {
                    wipe(&mut rows, &mut row, &mut cell);
                    return Err(Error::Malformed("too many rows"));
                }
            }
        }};
    }

    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() && !was_quoted => {
                quoted = true;
                was_quoted = true;
            }
            c if c == delim => end_cell!(),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                end_row!();
            }
            '\n' => end_row!(),
            c => cell.push(c),
        }
    }
    if quoted {
        wipe(&mut rows, &mut row, &mut cell);
        return Err(Error::Malformed("a quote is never closed"));
    }
    if !cell.is_empty() || !row.is_empty() || was_quoted {
        end_row!();
    }
    let _ = was_quoted;
    let mut it = rows.into_iter();
    let Some(mut header) = it.next() else { return Err(Error::Empty) };
    for h in &mut header {
        *h = h.trim().trim_start_matches('\u{feff}').to_string();
    }
    Ok(Table { header, rows: it.collect() })
}

fn wipe(rows: &mut Vec<Vec<String>>, row: &mut Vec<String>, cell: &mut String) {
    cell.zeroize();
    for c in row.iter_mut() {
        c.zeroize();
    }
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            c.zeroize();
        }
    }
}

fn sniff(text: &str) -> char {
    let first = text.lines().next().unwrap_or("");
    let mut best = (',', 0usize);
    for d in [',', ';', '\t'] {
        let mut n = 0;
        let mut q = false;
        for c in first.chars() {
            if c == '"' {
                q = !q;
            } else if c == d && !q {
                n += 1;
            }
        }
        if n > best.1 {
            best = (d, n);
        }
    }
    best.0
}

// ---------------------------------------------------------------- formats

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bitwarden,
    OnePassword,
    LastPass,
    KeePass,
    ProtonPass,
    Dashlane,
    Apple,
    Chrome,
    Firefox,
    Generic,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::Bitwarden => "Bitwarden",
            Format::OnePassword => "1Password",
            Format::LastPass => "LastPass",
            Format::KeePass => "KeePass / KeePassXC",
            Format::ProtonPass => "Proton Pass",
            Format::Dashlane => "Dashlane",
            Format::Apple => "Apple Passwords / Safari",
            Format::Chrome => "Chrome / Edge",
            Format::Firefox => "Firefox",
            Format::Generic => "Other CSV (choose the columns)",
        }
    }

    /// The tag the imported entries get.
    pub fn tag(self) -> &'static str {
        match self {
            Format::Bitwarden => "bitwarden",
            Format::OnePassword => "1password",
            Format::LastPass => "lastpass",
            Format::KeePass => "keepass",
            Format::ProtonPass => "proton",
            Format::Dashlane => "dashlane",
            Format::Apple => "apple",
            Format::Chrome => "browser",
            Format::Firefox => "firefox",
            Format::Generic => "imported",
        }
    }
}

/// Which column holds what. `None` = nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mapping {
    pub service: Option<usize>,
    pub login: Option<usize>,
    /// Used when the login cell is empty (Proton Pass keeps an e-mail apart).
    pub login_alt: Option<usize>,
    pub password: Option<usize>,
    pub url: Option<usize>,
    pub notes: Option<usize>,
    pub totp: Option<usize>,
    pub changed: Option<usize>,
    /// When the entry was created and last changed where it came from (kept as the entry's own
    /// dates).
    pub created: Option<usize>,
    pub modified: Option<usize>,
    /// The folder, kept as a tag.
    pub folder: Option<usize>,
    /// Only rows whose column holds exactly this (case-insensitive) are logins.
    pub only: Option<(usize, &'static str)>,
    /// Skip rows whose URL is exactly this (LastPass keeps secure notes under it).
    pub skip_url: Option<&'static str>,
}

fn find(h: &[String], names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| h.iter().position(|c| c.trim().eq_ignore_ascii_case(n)))
}

/// Guess the format from the header row.
pub fn detect(header: &[String]) -> Format {
    let has = |n: &str| find(header, &[n]).is_some();
    if has("login_uri") && has("login_username") {
        Format::Bitwarden
    } else if has("grouping") && has("extra") && has("password") {
        Format::LastPass
    } else if has("httpRealm") && has("password") {
        Format::Firefox
    } else if has("username2") && has("password") {
        Format::Dashlane
    } else if has("createTime") && has("vault") && has("password") {
        Format::ProtonPass
    } else if (has("group") && has("title") && has("password")) || (has("login name") && has("web site")) {
        Format::KeePass
    } else if has("title") && has("password") && (has("archived") || has("favorite") || has("otpauth")) {
        if has("archived") || has("favorite") { Format::OnePassword } else { Format::Apple }
    } else if has("name") && has("url") && has("username") && has("password") {
        Format::Chrome
    } else {
        Format::Generic
    }
}

/// The column mapping for a known format (for `Generic`, a best guess by common names).
pub fn mapping_for(format: Format, h: &[String]) -> Mapping {
    let f = |names: &[&str]| find(h, names);
    match format {
        Format::Bitwarden => Mapping {
            service: f(&["name"]),
            login: f(&["login_username"]),
            password: f(&["login_password"]),
            url: f(&["login_uri"]),
            notes: f(&["notes"]),
            totp: f(&["login_totp"]),
            created: f(&["creationDate"]),
            modified: f(&["revisionDate"]),
            folder: f(&["folder"]),
            only: f(&["type"]).map(|i| (i, "login")),
            ..Default::default()
        },
        Format::LastPass => Mapping {
            service: f(&["name"]),
            login: f(&["username"]),
            password: f(&["password"]),
            url: f(&["url"]),
            notes: f(&["extra"]),
            totp: f(&["totp"]),
            skip_url: Some("http://sn"),
            ..Default::default()
        },
        Format::Firefox => Mapping {
            login: f(&["username"]),
            password: f(&["password"]),
            url: f(&["url"]),
            changed: f(&["timePasswordChanged"]),
            created: f(&["timeCreated"]),
            modified: f(&["timePasswordChanged"]),
            ..Default::default()
        },
        Format::Dashlane => Mapping {
            service: f(&["title"]),
            login: f(&["username"]),
            login_alt: f(&["username2"]),
            password: f(&["password"]),
            url: f(&["url"]),
            notes: f(&["note"]),
            totp: f(&["otpSecret"]),
            ..Default::default()
        },
        Format::ProtonPass => Mapping {
            service: f(&["name"]),
            login: f(&["username"]),
            login_alt: f(&["email"]),
            password: f(&["password"]),
            url: f(&["url"]),
            notes: f(&["note"]),
            totp: f(&["totp"]),
            changed: f(&["modifyTime"]),
            created: f(&["createTime"]),
            modified: f(&["modifyTime"]),
            ..Default::default()
        },
        Format::KeePass => Mapping {
            service: f(&["title", "account"]),
            login: f(&["username", "login name"]),
            password: f(&["password"]),
            url: f(&["url", "web site"]),
            notes: f(&["notes", "comments"]),
            totp: f(&["totp"]),
            changed: f(&["last modified"]),
            created: f(&["created", "creation time"]),
            modified: f(&["last modified", "last modification time"]),
            folder: f(&["group"]),
            ..Default::default()
        },
        Format::OnePassword | Format::Apple => Mapping {
            service: f(&["title"]),
            login: f(&["username"]),
            password: f(&["password"]),
            url: f(&["url", "website"]),
            notes: f(&["notes"]),
            totp: f(&["otpauth"]),
            ..Default::default()
        },
        Format::Chrome | Format::Generic => Mapping {
            service: f(&["name", "title", "service", "site"]),
            login: f(&["username", "login", "user", "email"]),
            password: f(&["password", "pass"]),
            url: f(&["url", "website", "web site", "uri", "link"]),
            notes: f(&["note", "notes", "comments", "extra"]),
            totp: f(&["totp", "otp", "otpauth", "otpsecret"]),
            created: f(&["created", "date created", "creation date", "created at", "created_at"]),
            modified: f(&["modified", "last modified", "updated", "updated at", "updated_at", "date modified"]),
            ..Default::default()
        },
    }
}

// ---------------------------------------------------------------- records

/// Whether an entry is already in the vault (or earlier in the same file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dup {
    No,
    InVault,
    InFile,
}

pub struct Candidate {
    pub cred: Credential,
    pub dup: Dup,
    /// Unix seconds, when the source file says.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    /// A tag made from the folder (empty when there is none).
    pub folder_tag: Option<String>,
}

impl Candidate {
    /// The (created, modified) pair to store: one missing date is taken from the other.
    pub fn times(&self) -> Option<(i64, i64)> {
        let (c, m) = (self.created.or(self.modified)?, self.modified.or(self.created)?);
        Some((c.min(m), m))
    }
}

pub struct Extracted {
    pub candidates: Vec<Candidate>,
    /// Rows that are not logins or hold nothing usable.
    pub skipped: usize,
    /// One-time codes that could not be read (the rest of the entry is still imported).
    pub totp_bad: usize,
}

fn host_of(url: &str) -> String {
    let u = url.trim();
    let u = u.split_once("://").map_or(u, |(_, r)| r);
    let host = u.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A date from a CSV: Unix seconds or milliseconds, or `YYYY-MM-DD` with anything after it.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        let n: i64 = s.parse().ok()?;
        let secs = if n > 100_000_000_000 { n / 1000 } else { n };
        return (secs > 0).then_some(secs);
    }
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    if !(1970..=2200).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = days_from_civil(y, m, d) * 86_400;
    // An optional time (`T10:23:46.013Z`, `10:23:46`, `10:23`) and zone offset (`+03:00`).
    if matches!(b.get(10), Some(b'T') | Some(b' ')) && b.len() >= 16 && b[13] == b':' {
        let (hh, mm) = (num(11, 13)?, num(14, 16)?);
        let ss = if b.len() >= 19 && b[16] == b':' { num(17, 19)? } else { 0 };
        if hh > 23 || mm > 59 || ss > 60 {
            return None;
        }
        secs += hh * 3600 + mm * 60 + ss;
        let rest = s.get(if b.len() >= 19 && b[16] == b':' { 19 } else { 16 }..).unwrap_or("");
        let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
        if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
            let z = rest[1..].replace(':', "");
            if z.len() == 4 {
                if let (Ok(oh), Ok(om)) = (z[..2].parse::<i64>(), z[2..].parse::<i64>()) {
                    let off = oh * 3600 + om * 60;
                    secs -= if sign == '+' { off } else { -off };
                }
            }
        }
    }
    Some(secs)
}

/// `YYYY-MM-DD` of Unix seconds.
pub fn date_string(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

/// Turn the rows into entries with the given column mapping.
pub fn extract(t: &Table, m: &Mapping) -> Extracted {
    let mut out = Extracted { candidates: Vec::new(), skipped: 0, totp_bad: 0 };
    let cell = |row: &Vec<String>, i: Option<usize>| -> String { i.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default() };
    for row in &t.rows {
        if let Some((i, want)) = m.only {
            if !row.get(i).map_or(false, |v| v.trim().eq_ignore_ascii_case(want)) {
                out.skipped += 1;
                continue;
            }
        }
        let url = cell(row, m.url);
        if m.skip_url.map_or(false, |u| url == u) {
            out.skipped += 1;
            continue;
        }
        let mut login = cell(row, m.login);
        if login.is_empty() {
            login = cell(row, m.login_alt);
        }
        let password = cell(row, m.password);
        let mut service = cell(row, m.service);
        if service.is_empty() {
            service = host_of(&url);
        }
        if service.is_empty() {
            service = login.clone();
        }
        let totp_text = cell(row, m.totp);
        if service.is_empty() || (password.is_empty() && totp_text.is_empty() && login.is_empty()) {
            out.skipped += 1;
            continue;
        }
        let mut c = Credential::new(&service, &login, &password, &url, &cell(row, m.notes));
        if !totp_text.is_empty() {
            match totp::parse_any(&totp_text).ok().and_then(|i| i.items.into_iter().next()) {
                Some(p) => c.totp = Some(p.totp.clone()),
                None => out.totp_bad += 1,
            }
        }
        if let Some(secs) = parse_date(&cell(row, m.changed)) {
            c.fields.push(CustomField { name: CHANGED_FIELD.into(), value: date_string(secs), hidden: false });
        }
        let folder_tag = {
            let f = cell(row, m.folder);
            let t: String = f.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
            let t: String = t.trim_start_matches('#').chars().take(24).collect();
            (!t.is_empty()).then_some(t)
        };
        out.candidates.push(Candidate {
            cred: c,
            dup: Dup::No,
            created: parse_date(&cell(row, m.created)),
            modified: parse_date(&cell(row, m.modified)),
            folder_tag,
        });
    }
    out
}

fn key(service: &str, login: &str) -> (String, String) {
    (service.trim().to_lowercase(), login.trim().to_lowercase())
}

/// Flag entries that match one in the vault (`existing`: service and login pairs) or an
/// earlier row of the same file.
pub fn mark_duplicates(c: &mut [Candidate], existing: &[(String, String)]) {
    use std::collections::HashSet;
    let vault: HashSet<(String, String)> = existing.iter().map(|(s, l)| key(s, l)).collect();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for cand in c.iter_mut() {
        let k = key(&cand.cred.service, &cand.cred.login);
        cand.dup = if vault.contains(&k) {
            Dup::InVault
        } else if !seen.insert(k) {
            Dup::InFile
        } else {
            Dup::No
        };
    }
}
