use std::fmt;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// Deliberately indistinguishable: wrong password, not a vault, or damaged headers.
    WrongPasswordOrCorrupt,
    /// A block failed authentication: data was modified or damaged.
    Tampered,
    Corrupt(&'static str),
    InvalidParams(&'static str),
    WeakKdf,
    NotFound,
    /// Another process holds the vault open.
    Locked,
    TooLarge,
    AlreadyExists,
    Encode(String),
    Rng,
    Unsupported(&'static str),
    Cancelled,
    Session(String),
    /// Authenticated, but the vault uses the Elba 2.0 format and must be upgraded first.
    NeedsMigration,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::WrongPasswordOrCorrupt => write!(f, "wrong password, or not a valid vault"),
            Error::Tampered => write!(f, "data failed authentication (modified or damaged)"),
            Error::Corrupt(w) => write!(f, "vault is corrupt: {w}"),
            Error::InvalidParams(w) => write!(f, "invalid parameters: {w}"),
            Error::WeakKdf => write!(f, "key-derivation parameters are too weak"),
            Error::NotFound => write!(f, "item not found"),
            Error::Locked => write!(f, "vault is open in another process"),
            Error::TooLarge => write!(f, "item is too large"),
            Error::AlreadyExists => write!(f, "file already exists"),
            Error::Encode(w) => write!(f, "encoding error: {w}"),
            Error::Rng => write!(f, "system random generator failed"),
            Error::Unsupported(w) => write!(f, "unsupported: {w}"),
            Error::Cancelled => write!(f, "cancelled"),
            Error::Session(w) => write!(f, "secure session error: {w}"),
            Error::NeedsMigration => write!(f, "this vault uses the old format and must be upgraded first"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub(crate) struct CancelMarker;
impl fmt::Display for CancelMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cancelled")
    }
}
impl std::error::Error for CancelMarker {}

pub(crate) fn cancelled_io() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, CancelMarker)
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        if e.get_ref().map_or(false, |i| i.is::<CancelMarker>()) {
            Error::Cancelled
        } else {
            Error::Io(e)
        }
    }
}
