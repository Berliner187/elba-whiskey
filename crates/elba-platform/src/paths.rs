use std::path::PathBuf;

/// Directory for the vault and settings.
///
/// `ELBA_HOME` wins. Otherwise `~/.elba` on Unix and `%APPDATA%\Elba` on Windows.
/// The desktop app will use the native per-OS location and offer to move an old vault.
pub fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("ELBA_HOME") {
        return PathBuf::from(p);
    }
    #[cfg(windows)]
    {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        base.join("Elba")
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join(".elba")
    }
}
