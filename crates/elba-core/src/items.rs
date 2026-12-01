//! Typed helpers for the content of vault items.
//!
//! Every item carries a `schema` number in the (encrypted) index. Readers know every past
//! schema and lift it to the current one in memory, so adding a field never breaks old data.
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// Item content layout written by this version.
pub const SCHEMA_CURRENT: u16 = 2;
/// Layout written by Elba 2.0 (index format v1).
pub const SCHEMA_V1: u16 = 1;
/// Passwords kept in a credential's history.
pub const HISTORY_MAX: usize = 10;

/// Time-based one-time password settings (RFC 6238).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Totp {
    /// Raw shared secret (decoded from base32).
    pub secret: Vec<u8>,
    /// 6 to 8.
    pub digits: u8,
    /// Seconds per step, usually 30.
    pub period: u32,
    /// 0 = SHA-1, 1 = SHA-256, 2 = SHA-512.
    pub algorithm: u8,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CustomField {
    pub name: String,
    pub value: String,
    /// Hidden fields are masked like passwords.
    pub hidden: bool,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct HistoryEntry {
    pub password: String,
    /// Unix seconds when this password was replaced.
    pub replaced: i64,
}

/// Schema 2.
#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Credential {
    pub service: String,
    pub login: String,
    pub password: String,
    pub url: String,
    pub notes: String,
    pub totp: Option<Totp>,
    pub fields: Vec<CustomField>,
    /// Newest first, at most [`HISTORY_MAX`].
    pub history: Vec<HistoryEntry>,
    pub favorite: bool,
}

/// Schema 1, as written by Elba 2.0. Read-only.
#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct CredentialV1 {
    service: String,
    login: String,
    password: String,
    url: String,
    notes: String,
}

impl Credential {
    pub fn new(service: &str, login: &str, password: &str, url: &str, notes: &str) -> Credential {
        // Field by field: a type with a wiping `Drop` cannot be built with `..default()`.
        let mut c = Credential::default();
        c.service.push_str(service);
        c.login.push_str(login);
        c.password.push_str(password);
        c.url.push_str(url);
        c.notes.push_str(notes);
        c
    }

    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>> {
        postcard::to_stdvec(self)
            .map(Zeroizing::new)
            .map_err(|e| Error::Encode(e.to_string()))
    }

    /// Decode the current schema.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        postcard::from_bytes(bytes).map_err(|_| Error::Corrupt("credential"))
    }

    /// Decode content written under `schema` and lift it to the current layout.
    pub fn decode_schema(bytes: &[u8], schema: u16) -> Result<Self> {
        match schema {
            SCHEMA_CURRENT => Self::decode(bytes),
            SCHEMA_V1 => {
                let mut old: CredentialV1 =
                    postcard::from_bytes(bytes).map_err(|_| Error::Corrupt("credential"))?;
                let mut c = Credential::default();
                c.service = std::mem::take(&mut old.service);
                c.login = std::mem::take(&mut old.login);
                c.password = std::mem::take(&mut old.password);
                c.url = std::mem::take(&mut old.url);
                c.notes = std::mem::take(&mut old.notes);
                Ok(c)
            }
            _ => Err(Error::Corrupt("credential schema")),
        }
    }
}
