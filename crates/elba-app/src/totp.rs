//! One-time codes (TOTP, RFC 6238) and the links that carry their secrets.
//!
//! HMAC here is part of the TOTP protocol, not of the vault format: the vault itself is
//! still protected by Argon2id and XChaCha20-Poly1305 only.
//!
//! Understood inputs:
//! - `otpauth://totp/Issuer:account?secret=...&issuer=...&algorithm=...&digits=...&period=...`
//! - `otpauth-migration://offline?data=...` (Google Authenticator "export accounts")
//! - a bare base32 secret
//!
//! Errors never contain secret material.
use std::fmt;

use elba_core::items::Totp;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

/// Longest secret accepted, in bytes (RFC 4226 asks for 16 or more; 128 is generous).
pub const MAX_SECRET: usize = 128;
/// Longest link or text accepted.
pub const MAX_TEXT: usize = 16 * 1024;
/// Most accounts taken from one Google export.
pub const MAX_ACCOUNTS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Nothing to read.
    Empty,
    /// Text is too long.
    TooBig,
    /// Not a one-time-code link or secret.
    NotOtp,
    /// Counter-based (HOTP) or an unsupported hash: nothing usable.
    Unsupported,
    /// The secret is not valid base32.
    BadSecret,
    /// A parameter (digits, period, algorithm) is out of range.
    BadParam,
    /// The Google export is damaged.
    Damaged,
    /// The picture is not a readable PNG.
    BadImage,
    /// No QR code found in the picture.
    NoQr,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Empty => "nothing to read",
            Error::TooBig => "too long",
            Error::NotOtp => "this is not a one-time-code link or secret",
            Error::Unsupported => "only time-based codes are supported",
            Error::BadSecret => "the secret is not valid base32",
            Error::BadParam => "digits, period or algorithm is out of range",
            Error::Damaged => "the export is damaged",
            Error::BadImage => "not a readable PNG picture",
            Error::NoQr => "no QR code found in the picture",
        })
    }
}

impl std::error::Error for Error {}

/// One account read from a link.
pub struct Parsed {
    pub issuer: String,
    pub account: String,
    pub totp: Totp,
}

impl Parsed {
    /// A name for the new entry: the issuer, else the account.
    pub fn title(&self) -> &str {
        if self.issuer.is_empty() {
            &self.account
        } else {
            &self.issuer
        }
    }
}

impl fmt::Debug for Parsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parsed")
            .field("issuer", &self.issuer)
            .field("account", &self.account)
            .field("totp", &"<hidden>")
            .finish()
    }
}

/// Everything found in one input.
#[derive(Debug)]
pub struct Imported {
    pub items: Vec<Parsed>,
    /// Accounts that were left out (counter-based or unsupported hash).
    pub skipped: usize,
}

// ---------------------------------------------------------------- codes

fn mac_bytes(t: &Totp, counter: u64) -> Zeroizing<Vec<u8>> {
    let msg = counter.to_be_bytes();
    macro_rules! run {
        ($h:ty) => {{
            let mut m = <Hmac<$h> as Mac>::new_from_slice(&t.secret).expect("HMAC takes any key length");
            m.update(&msg);
            Zeroizing::new(m.finalize().into_bytes().to_vec())
        }};
    }
    match t.algorithm {
        1 => run!(Sha256),
        2 => run!(Sha512),
        _ => run!(Sha1),
    }
}

/// The code for a given Unix time (seconds), as digits with leading zeros kept.
pub fn code(t: &Totp, unix: u64) -> String {
    let period = u64::from(t.period.max(1));
    let d = mac_bytes(t, unix / period);
    let off = usize::from(d[d.len() - 1] & 0x0f);
    let bin = u32::from_be_bytes([d[off] & 0x7f, d[off + 1], d[off + 2], d[off + 3]]);
    let digits = u32::from(t.digits.clamp(6, 8));
    format!("{:0width$}", bin % 10u32.pow(digits), width = digits as usize)
}

/// Seconds until the current code stops being valid (1..=period).
pub fn seconds_left(t: &Totp, unix: u64) -> u32 {
    let period = t.period.max(1);
    period - (unix % u64::from(period)) as u32
}

/// "123456" → "123 456", "12345678" → "1234 5678".
pub fn grouped(code: &str) -> String {
    let n = code.chars().count();
    let first = if n % 3 == 0 { 3 } else { n / 2 + n % 2 };
    let mut out = String::with_capacity(n + 1);
    for (i, c) in code.chars().enumerate() {
        if i == first {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------- base32

/// Decode base32 (RFC 4648). Case, spaces and dashes are ignored; padding ends the input.
pub fn parse_base32(s: &str) -> Result<Vec<u8>, Error> {
    let mut out: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::new());
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.chars() {
        let v = match c {
            ' ' | '-' | '\t' | '\n' | '\r' => continue,
            '=' => break,
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32,
            '2'..='7' => c as u32 - '2' as u32 + 26,
            _ => return Err(Error::BadSecret),
        };
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
        if out.len() > MAX_SECRET {
            return Err(Error::BadSecret);
        }
    }
    if out.is_empty() {
        return Err(Error::BadSecret);
    }
    Ok(std::mem::take(&mut *out))
}

fn totp_from(secret: Vec<u8>, algorithm: u8, digits: u8, period: u32) -> Result<Totp, Error> {
    if secret.is_empty() || secret.len() > MAX_SECRET || algorithm > 2 || !(6..=8).contains(&digits) || !(1..=3600).contains(&period) {
        return Err(Error::BadParam);
    }
    Ok(Totp { secret, digits, period, algorithm })
}

// ---------------------------------------------------------------- otpauth://

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn split_label(label: &str) -> (String, String) {
    match label.split_once(':') {
        Some((i, a)) => (i.trim().to_string(), a.trim().to_string()),
        None => (String::new(), label.trim().to_string()),
    }
}

/// Parse one `otpauth://totp/...` link.
pub fn parse_otpauth(text: &str) -> Result<Parsed, Error> {
    let text = text.trim();
    if text.len() > MAX_TEXT {
        return Err(Error::TooBig);
    }
    const SCHEME: &str = "otpauth://";
    if !starts_with_ci(text, SCHEME) {
        return Err(Error::NotOtp);
    }
    let rest = &text[SCHEME.len()..];
    let (kind, rest) = rest.split_once('/').ok_or(Error::NotOtp)?;
    if kind.eq_ignore_ascii_case("hotp") {
        return Err(Error::Unsupported);
    }
    if !kind.eq_ignore_ascii_case("totp") {
        return Err(Error::NotOtp);
    }
    let (label, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (mut issuer, account) = split_label(&percent_decode(label));

    let (mut secret, mut algorithm, mut digits, mut period) = (None, 0u8, 6u8, 30u32);
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        let v = percent_decode(v);
        match percent_decode(k).to_ascii_lowercase().as_str() {
            "secret" if secret.is_none() => secret = Some(parse_base32(&v)?),
            "issuer" => issuer = v.trim().to_string(),
            "algorithm" => {
                algorithm = match v.to_ascii_uppercase().as_str() {
                    "SHA1" => 0,
                    "SHA256" => 1,
                    "SHA512" => 2,
                    _ => return Err(Error::BadParam),
                }
            }
            "digits" => digits = v.parse().map_err(|_| Error::BadParam)?,
            "period" => period = v.parse().map_err(|_| Error::BadParam)?,
            _ => {}
        }
    }
    let secret = secret.ok_or(Error::BadSecret)?;
    Ok(Parsed { issuer, account, totp: totp_from(secret, algorithm, digits, period)? })
}

// ---------------------------------------------------------------- Google export

fn base64_decode(s: &str) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.chars() {
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' | '-' => 62,
            '/' | '_' => 63,
            '=' => break,
            ' ' | '\n' | '\r' | '\t' => continue,
            _ => return Err(Error::Damaged),
        };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

enum Val<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Other,
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Result<u64, Error> {
        let mut v = 0u64;
        for shift in (0..70).step_by(7) {
            let byte = *self.b.get(self.i).ok_or(Error::Damaged)?;
            self.i += 1;
            if shift < 64 {
                v |= u64::from(byte & 0x7f) << shift;
            }
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Error::Damaged)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.i.checked_add(n).filter(|e| *e <= self.b.len()).ok_or(Error::Damaged)?;
        let s = &self.b[self.i..end];
        self.i = end;
        Ok(s)
    }

    /// Next `(field number, value)`, or `None` at the end.
    fn next(&mut self) -> Result<Option<(u64, Val<'a>)>, Error> {
        if self.i >= self.b.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let val = match key & 7 {
            0 => Val::Varint(self.varint()?),
            1 => {
                self.take(8)?;
                Val::Other
            }
            2 => {
                let n = usize::try_from(self.varint()?).map_err(|_| Error::Damaged)?;
                Val::Bytes(self.take(n)?)
            }
            5 => {
                self.take(4)?;
                Val::Other
            }
            _ => return Err(Error::Damaged),
        };
        Ok(Some((key >> 3, val)))
    }
}

/// One `OtpParameters` message. `Ok(None)` means "valid, but not something we can use".
fn parse_otp_parameters(b: &[u8]) -> Result<Option<Parsed>, Error> {
    let mut r = Reader { b, i: 0 };
    let mut secret: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::new());
    let (mut name, mut issuer) = (String::new(), String::new());
    let (mut algo, mut digits, mut kind) = (0u64, 0u64, 0u64);
    while let Some((field, val)) = r.next()? {
        match (field, val) {
            (1, Val::Bytes(s)) => *secret = s.to_vec(),
            (2, Val::Bytes(s)) => name = String::from_utf8_lossy(s).into_owned(),
            (3, Val::Bytes(s)) => issuer = String::from_utf8_lossy(s).into_owned(),
            (4, Val::Varint(v)) => algo = v,
            (5, Val::Varint(v)) => digits = v,
            (6, Val::Varint(v)) => kind = v,
            _ => {}
        }
    }
    // type: 0 unspecified, 1 HOTP, 2 TOTP. algorithm: 0/1 SHA1, 2 SHA256, 3 SHA512, 4 MD5.
    let algorithm = match algo {
        0 | 1 => 0,
        2 => 1,
        3 => 2,
        _ => return Ok(None),
    };
    if kind == 1 || secret.is_empty() {
        return Ok(None);
    }
    let digits = if digits == 2 { 8 } else { 6 };
    let (label_issuer, account) = split_label(&name);
    if issuer.is_empty() {
        issuer = label_issuer;
    }
    let totp = totp_from(std::mem::take(&mut *secret), algorithm, digits, 30)?;
    Ok(Some(Parsed { issuer: issuer.trim().to_string(), account, totp }))
}

/// Parse `otpauth-migration://offline?data=...`.
pub fn parse_migration(text: &str) -> Result<Imported, Error> {
    let text = text.trim();
    if text.len() > MAX_TEXT {
        return Err(Error::TooBig);
    }
    if !starts_with_ci(text, "otpauth-migration://") {
        return Err(Error::NotOtp);
    }
    let query = text.split_once('?').map(|(_, q)| q).ok_or(Error::Damaged)?;
    let data = query
        .split('&')
        .find_map(|p| p.strip_prefix("data="))
        .ok_or(Error::Damaged)?;
    let bytes = Zeroizing::new(base64_decode(&percent_decode(data))?);

    let mut r = Reader { b: &bytes, i: 0 };
    let (mut items, mut skipped) = (Vec::new(), 0usize);
    while let Some((field, val)) = r.next()? {
        if let (1, Val::Bytes(m)) = (field, val) {
            if items.len() + skipped >= MAX_ACCOUNTS {
                return Err(Error::TooBig);
            }
            match parse_otp_parameters(m)? {
                Some(p) => items.push(p),
                None => skipped += 1,
            }
        }
    }
    if items.is_empty() && skipped == 0 {
        return Err(Error::Damaged);
    }
    Ok(Imported { items, skipped })
}

/// Links only: `otpauth://` or `otpauth-migration://`. A bare secret is not accepted here,
/// so a random QR code is never mistaken for an account.
pub fn parse_link(text: &str) -> Result<Imported, Error> {
    let t = text.trim();
    if t.is_empty() {
        return Err(Error::Empty);
    }
    if starts_with_ci(t, "otpauth-migration://") {
        parse_migration(t)
    } else if starts_with_ci(t, "otpauth://") {
        Ok(Imported { items: vec![parse_otpauth(t)?], skipped: 0 })
    } else {
        Err(Error::NotOtp)
    }
}

/// A link, or a bare base32 secret (for the entry form).
pub fn parse_any(text: &str) -> Result<Imported, Error> {
    let t = text.trim();
    if t.is_empty() {
        return Err(Error::Empty);
    }
    if t.len() > MAX_TEXT {
        return Err(Error::TooBig);
    }
    match parse_link(t) {
        Err(Error::NotOtp) => {
            let totp = totp_from(parse_base32(t)?, 0, 6, 30)?;
            Ok(Imported { items: vec![Parsed { issuer: String::new(), account: String::new(), totp }], skipped: 0 })
        }
        other => other,
    }
}
