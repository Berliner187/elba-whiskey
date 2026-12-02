//! Bitwarden's unencrypted JSON export, turned into the same table the CSV importer works on
//! (so the wizard, the duplicate check and the column mapping are shared). The JSON carries
//! more than the CSV: the folder of each entry and its creation and revision dates.
//!
//! A small strict parser, no dependencies: nesting depth at most 24, input at most
//! `import::MAX_BYTES`. Every string of the parsed tree is wiped when it is dropped.
use crate::import::{Error, Table, MAX_CELL, MAX_COLS, MAX_ROWS};
use zeroize::Zeroize;

#[allow(dead_code)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn wipe(&mut self) {
        match self {
            Json::Str(s) => s.zeroize(),
            Json::Arr(a) => a.iter_mut().for_each(Json::wipe),
            Json::Obj(o) => {
                for (k, v) in o.iter_mut() {
                    k.zeroize();
                    v.wipe();
                }
            }
            _ => {}
        }
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn text(&self, key: &str) -> String {
        match self.get(key) {
            Some(Json::Str(s)) => s.clone(),
            Some(Json::Num(n)) => n.to_string(),
            _ => String::new(),
        }
    }
}

struct Wiped(Json);

impl Drop for Wiped {
    fn drop(&mut self) {
        self.0.wipe();
    }
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

const MAX_DEPTH: usize = 24;

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), Error> {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(Error::Malformed("not valid JSON"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::Malformed("the JSON is nested too deeply"));
        }
        self.ws();
        match self.b.get(self.i).copied() {
            Some(b'{') => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(o));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.eat(b':')?;
                    let v = self.value(depth + 1)?;
                    o.push((k, v));
                    if o.len() > MAX_ROWS * 4 {
                        return Err(Error::Malformed("too many entries"));
                    }
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(o));
                        }
                        _ => return Err(Error::Malformed("not valid JSON")),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(a));
                }
                loop {
                    a.push(self.value(depth + 1)?);
                    if a.len() > MAX_ROWS + 1 {
                        return Err(Error::Malformed("too many entries"));
                    }
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(a));
                        }
                        _ => return Err(Error::Malformed("not valid JSON")),
                    }
                }
            }
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Json::Bool(false))
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Json::Null)
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let st = self.i;
                while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[st..self.i]).map_err(|_| Error::Malformed("not valid JSON"))?;
                t.parse::<f64>().map(Json::Num).map_err(|_| Error::Malformed("not valid JSON"))
            }
            _ => Err(Error::Malformed("not valid JSON")),
        }
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        let h = self.b.get(self.i..self.i + 4).ok_or(Error::Malformed("not valid JSON"))?;
        let s = std::str::from_utf8(h).map_err(|_| Error::Malformed("not valid JSON"))?;
        self.i += 4;
        u32::from_str_radix(s, 16).map_err(|_| Error::Malformed("not valid JSON"))
    }

    fn string(&mut self) -> Result<String, Error> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err(Error::Malformed("not valid JSON"));
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or(Error::Malformed("not valid JSON"))?;
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or(Error::Malformed("not valid JSON"))?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut u = self.hex4()?;
                            if (0xD800..0xDC00).contains(&u) {
                                // A surrogate pair: the low half must follow.
                                if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return Err(Error::Malformed("not valid JSON"));
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(Error::Malformed("not valid JSON"));
                                }
                                u = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00);
                            }
                            char::from_u32(u).ok_or(Error::Malformed("not valid JSON"))?
                        }
                        _ => return Err(Error::Malformed("not valid JSON")),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c if c < 0x20 => return Err(Error::Malformed("not valid JSON")),
                c => out.push(c),
            }
            if out.len() > MAX_CELL {
                out.zeroize();
                return Err(Error::Malformed("a value is far too long"));
            }
        }
        String::from_utf8(out).map_err(|_| Error::Malformed("not valid JSON"))
    }
}

/// Whether the text looks like a JSON document (rather than CSV).
pub fn looks_like_json(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

const HEADER: [&str; 12] =
    ["folder", "favorite", "type", "name", "notes", "fields", "login_uri", "login_username", "login_password", "login_totp", "creationDate", "revisionDate"];

/// Read a Bitwarden JSON export as a table with the columns of Bitwarden's CSV plus
/// `creationDate` and `revisionDate`. Entries that are not logins (notes, cards, identities)
/// and entries in the trash get a `type` the importer skips.
pub fn to_table(text: &str) -> Result<Table, Error> {
    let mut p = P { b: text.as_bytes(), i: 0 };
    let root = Wiped(p.value(0)?);
    p.ws();
    if p.i != p.b.len() {
        return Err(Error::Malformed("not valid JSON"));
    }
    let root = &root.0;
    if matches!(root.get("encrypted"), Some(Json::Bool(true))) {
        return Err(Error::Malformed("this export is encrypted; export it again as an unencrypted .json"));
    }
    let Some(Json::Arr(items)) = root.get("items") else {
        return Err(Error::Malformed("this JSON has no list of items (is it a Bitwarden export?)"));
    };
    let folders: Vec<(String, String)> = match root.get("folders") {
        Some(Json::Arr(f)) => f.iter().map(|x| (x.text("id"), x.text("name"))).collect(),
        _ => Vec::new(),
    };
    debug_assert!(HEADER.len() <= MAX_COLS);
    let mut rows: Vec<Vec<String>> = Vec::new();
    for it in items.iter().take(MAX_ROWS) {
        let kind = match it.get("type") {
            Some(Json::Num(n)) if *n == 1.0 => "login",
            Some(Json::Num(n)) if *n == 2.0 => "note",
            Some(Json::Num(n)) if *n == 3.0 => "card",
            Some(Json::Num(n)) if *n == 4.0 => "identity",
            _ => "other",
        };
        let in_trash = matches!(it.get("deletedDate"), Some(Json::Str(s)) if !s.is_empty());
        let login = it.get("login");
        let l = |k: &str| login.map(|x| x.text(k)).unwrap_or_default();
        let uri = match login.and_then(|x| x.get("uris")) {
            Some(Json::Arr(u)) => u.first().map(|x| x.text("uri")).unwrap_or_default(),
            _ => String::new(),
        };
        let fields = match it.get("fields") {
            Some(Json::Arr(f)) => f.iter().map(|x| format!("{}: {}", x.text("name"), x.text("value"))).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        };
        let folder = {
            let id = it.text("folderId");
            folders.iter().find(|(i, _)| !id.is_empty() && *i == id).map(|(_, n)| n.clone()).unwrap_or_default()
        };
        rows.push(vec![
            folder,
            if matches!(it.get("favorite"), Some(Json::Bool(true))) { "1".into() } else { String::new() },
            if in_trash { "deleted".into() } else { kind.into() },
            it.text("name"),
            it.text("notes"),
            fields,
            uri,
            l("username"),
            l("password"),
            l("totp"),
            it.text("creationDate"),
            it.text("revisionDate"),
        ]);
    }
    if rows.is_empty() {
        return Err(Error::Empty);
    }
    Ok(Table { header: HEADER.iter().map(|s| s.to_string()).collect(), rows })
}
