//! Positional I/O, private files and directories, no-follow opens.
//!
//! The trait names match `std::os::unix::fs` on purpose: callers import them from here and
//! the same source compiles on every platform.
//!
//! Permissions: on Unix, `mode(0o600)` / `mode(0o700)` are applied at creation. On Windows
//! mode bits do not exist; a new file inherits the ACL of its directory, which for the Elba
//! data directory under `%APPDATA%` is the current user (plus SYSTEM and Administrators).

#[cfg(unix)]
pub use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};

/// Open flag that makes `open` refuse to follow a symlink (Unix) or open the link itself
/// instead of its target (Windows). Callers must still check `metadata().is_file()`.
#[cfg(unix)]
pub const NOFOLLOW: i32 = libc::O_NOFOLLOW;
#[cfg(windows)]
pub const NOFOLLOW: i32 = 0x0020_0000; // FILE_FLAG_OPEN_REPARSE_POINT

#[cfg(windows)]
mod win {
    use std::fs::File;
    use std::io;

    pub trait FileExt {
        fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()>;
        fn write_all_at(&self, buf: &[u8], offset: u64) -> io::Result<()>;
    }

    impl FileExt for File {
        fn read_exact_at(&self, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
            use std::os::windows::fs::FileExt as W;
            while !buf.is_empty() {
                match self.seek_read(buf, offset) {
                    Ok(0) => {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "failed to fill whole buffer",
                        ))
                    }
                    Ok(n) => {
                        buf = &mut buf[n..];
                        offset += n as u64;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        }

        fn write_all_at(&self, mut buf: &[u8], mut offset: u64) -> io::Result<()> {
            use std::os::windows::fs::FileExt as W;
            while !buf.is_empty() {
                match self.seek_write(buf, offset) {
                    Ok(0) => {
                        return Err(io::Error::new(
                            io::ErrorKind::WriteZero,
                            "failed to write whole buffer",
                        ))
                    }
                    Ok(n) => {
                        buf = &buf[n..];
                        offset += n as u64;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        }
    }

    /// No-op: Windows has no mode bits (see the module docs).
    pub trait OpenOptionsExt {
        fn mode(&mut self, mode: u32) -> &mut Self;
        fn custom_flags(&mut self, flags: i32) -> &mut Self;
    }

    impl OpenOptionsExt for std::fs::OpenOptions {
        fn mode(&mut self, _mode: u32) -> &mut Self {
            self
        }
        fn custom_flags(&mut self, flags: i32) -> &mut Self {
            std::os::windows::fs::OpenOptionsExt::custom_flags(self, flags as u32)
        }
    }

    /// No-op: Windows has no mode bits (see the module docs).
    pub trait DirBuilderExt {
        fn mode(&mut self, mode: u32) -> &mut Self;
    }

    impl DirBuilderExt for std::fs::DirBuilder {
        fn mode(&mut self, _mode: u32) -> &mut Self {
            self
        }
    }
}

#[cfg(windows)]
pub use win::{DirBuilderExt, FileExt, OpenOptionsExt};

#[cfg(not(any(unix, windows)))]
compile_error!("Elba supports Unix-like systems and Windows only");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_io_roundtrip_and_eof() {
        let dir = std::env::temp_dir().join(format!("elba-plat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("f.bin");
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&p)
            .unwrap();
        f.write_all_at(b"hello", 10).unwrap();
        let mut b = [0u8; 5];
        f.read_exact_at(&mut b, 10).unwrap();
        assert_eq!(&b, b"hello");
        let mut big = [0u8; 8];
        assert!(f.read_exact_at(&mut big, 10).is_err());
        drop(f);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
