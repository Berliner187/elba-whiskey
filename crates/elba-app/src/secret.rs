//! A fixed-size buffer for a password being typed (SPEC S5, S8, S10).
//!
//! The memory is reserved once and never grows, so typing cannot leave older copies of the
//! password behind after a reallocation. Deleting a character overwrites its bytes at once,
//! and everything is wiped when the buffer is dropped or handed out with [`SecretBuf::take`].
use zeroize::Zeroizing;

/// The longest password Elba accepts, in bytes (UTF-8).
pub const MAX_SECRET_BYTES: usize = 256;

/// One edit to a secret field, produced by the password widget.
#[derive(Clone, PartialEq, Eq)]
pub enum SecretEdit {
    /// Text typed at the caret (usually one character).
    Insert(String),
    /// Delete the last character.
    Backspace,
    /// Delete everything.
    Clear,
}

// A message log must never show what was typed.
impl std::fmt::Debug for SecretEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecretEdit::Insert(_) => f.write_str("SecretEdit::Insert(..)"),
            SecretEdit::Backspace => f.write_str("SecretEdit::Backspace"),
            SecretEdit::Clear => f.write_str("SecretEdit::Clear"),
        }
    }
}

pub struct SecretBuf {
    bytes: Zeroizing<Vec<u8>>,
}

impl SecretBuf {
    pub fn new() -> SecretBuf {
        SecretBuf { bytes: Zeroizing::new(Vec::with_capacity(MAX_SECRET_BYTES)) }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn len_chars(&self) -> usize {
        self.as_str().chars().count()
    }

    pub fn as_str(&self) -> &str {
        // Only whole `&str`s are ever pushed, so this cannot fail.
        std::str::from_utf8(&self.bytes).unwrap_or("")
    }

    /// Append `s`. Returns false (and changes nothing) if it would not fit.
    /// Control characters (Enter, Tab, Escape, ...) are not passwords and are refused.
    pub fn push_str(&mut self, s: &str) -> bool {
        if s.is_empty() || s.chars().any(|c| c.is_control()) || self.bytes.len() + s.len() > MAX_SECRET_BYTES {
            return false;
        }
        self.bytes.extend_from_slice(s.as_bytes());
        true
    }

    /// Delete the last character, overwriting its bytes.
    pub fn pop(&mut self) {
        let Some(c) = self.as_str().chars().next_back() else { return };
        let end = self.bytes.len();
        for b in &mut self.bytes[end - c.len_utf8()..] {
            *b = 0;
        }
        self.bytes.truncate(end - c.len_utf8());
    }

    pub fn clear(&mut self) {
        self.bytes.fill(0);
        self.bytes.clear();
    }

    /// Replace the whole content (tests, paste).
    pub fn set(&mut self, s: &str) -> bool {
        self.clear();
        self.push_str(s) || s.is_empty()
    }

    /// Apply one edit from the widget. Returns false if an insert was refused.
    pub fn apply(&mut self, e: SecretEdit) -> bool {
        match e {
            SecretEdit::Insert(mut s) => {
                let ok = self.push_str(&s);
                zeroize::Zeroize::zeroize(&mut s);
                ok
            }
            SecretEdit::Backspace => {
                self.pop();
                true
            }
            SecretEdit::Clear => {
                self.clear();
                true
            }
        }
    }

    /// Hand the password out, leaving a fresh empty buffer behind. The old memory is wiped
    /// when the caller drops the returned value.
    pub fn take(&mut self) -> Zeroizing<String> {
        let out = Zeroizing::new(self.as_str().to_string());
        self.clear();
        out
    }
}

impl Default for SecretBuf {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_deleting_including_cyrillic() {
        let mut b = SecretBuf::new();
        for s in ["п", "а", "р", "о", "л", "ь", "1"] {
            assert!(b.apply(SecretEdit::Insert(s.into())));
        }
        assert_eq!(b.as_str(), "пароль1");
        assert_eq!(b.len_chars(), 7);
        b.apply(SecretEdit::Backspace);
        b.apply(SecretEdit::Backspace);
        assert_eq!(b.as_str(), "парол");
        b.apply(SecretEdit::Clear);
        assert!(b.is_empty());
    }

    #[test]
    fn buffer_never_grows_and_refuses_overflow_and_control_chars() {
        let mut b = SecretBuf::new();
        let ptr = b.bytes.as_ptr();
        let cap = b.bytes.capacity();
        assert!(b.push_str(&"x".repeat(MAX_SECRET_BYTES)));
        assert!(!b.push_str("y"), "one byte too many is refused");
        assert_eq!(b.bytes.capacity(), cap);
        assert_eq!(b.bytes.as_ptr(), ptr, "no reallocation, so no stray copies");
        b.clear();
        assert!(!b.push_str("a\nb") && !b.push_str("\t") && b.is_empty());
    }

    #[test]
    fn take_empties_the_buffer_and_returns_the_text() {
        let mut b = SecretBuf::new();
        b.push_str("correct horse");
        let t = b.take();
        assert_eq!(&*t, "correct horse");
        assert!(b.is_empty());
    }

    #[test]
    fn debug_output_never_shows_the_typed_text() {
        let s = format!("{:?}", SecretEdit::Insert("hunter2".into()));
        assert!(!s.contains("hunter2"));
    }
}
