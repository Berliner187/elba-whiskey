use std::ffi::OsStr;

/// Stable byte form of an OS string, for hashing. Unix: the raw bytes. Windows: the UTF-16
/// code units, little endian.
pub fn bytes(s: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        std::os::unix::ffi::OsStrExt::as_bytes(s).to_vec()
    }
    #[cfg(windows)]
    {
        std::os::windows::ffi::OsStrExt::encode_wide(s).flat_map(|u| u.to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ascii_is_stable() {
        let b = super::bytes(std::ffi::OsStr::new("ab"));
        #[cfg(unix)]
        assert_eq!(b, b"ab");
        #[cfg(windows)]
        assert_eq!(b, [b'a', 0, b'b', 0]);
    }
}
