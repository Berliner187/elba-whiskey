use crate::theme::Rgb;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Non-secret preferences, stored as plain text next to the vault.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub theme: String,
    pub accent: Option<Rgb>,
    pub paint_bg: bool,
    pub autolock_secs: u32,
    pub kdf_ms: u32,
    pub crypto_anim: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { theme: "Delta".into(), accent: None, paint_bg: true, autolock_secs: 300, kdf_ms: 700, crypto_anim: true }
    }
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn home_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("ELBA_HOME") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".elba")
}

impl Config {
    pub fn load(dir: &Path) -> Config {
        let mut c = Config::default();
        let Ok(text) = fs::read_to_string(dir.join("config")) else { return c };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "theme" => c.theme = v.to_string(),
                "accent" => c.accent = if v == "none" { None } else { parse_hex(v) },
                "paint_bg" => c.paint_bg = v == "true",
                "crypto_anim" => c.crypto_anim = v == "true",
                "autolock_secs" => c.autolock_secs = v.parse().unwrap_or(c.autolock_secs),
                "kdf_ms" => c.kdf_ms = v.parse::<u32>().map(|x| x.clamp(200, 5000)).unwrap_or(c.kdf_ms),
                _ => {}
            }
        }
        c
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let acc = match self.accent {
            Some((r, g, b)) => format!("#{r:02X}{g:02X}{b:02X}"),
            None => "none".into(),
        };
        let text = format!(
            "theme={}\naccent={}\npaint_bg={}\nautolock_secs={}\nkdf_ms={}\ncrypto_anim={}\n",
            self.theme, acc, self.paint_bg, self.autolock_secs, self.kdf_ms, self.crypto_anim
        );
        let tmp = dir.join("config.tmp");
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, dir.join("config"))
    }
}
