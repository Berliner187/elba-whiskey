//! Preferences that are not secret: sound and splash. Kept in a small plain-text file next to
//! the vault (`sound = on`, `splash = short`); never inside the vault, never anything private.
//! A missing or damaged file just means the defaults.
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Splash {
    /// The logo is drawn at the full pace on every start.
    Full,
    /// Quick logo (the default). The very first start always plays the whole intro.
    Short,
    /// No animation at all.
    Off,
}

impl Splash {
    pub fn name(self) -> &'static str {
        match self {
            Splash::Full => "full",
            Splash::Short => "short",
            Splash::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Splash> {
        match s.trim().to_ascii_lowercase().as_str() {
            "full" => Some(Splash::Full),
            "short" => Some(Splash::Short),
            "off" => Some(Splash::Off),
            _ => None,
        }
    }
}

/// How the list of passwords is ordered (favourites always come first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    /// Most recently changed first.
    Changed,
    /// Most recently created first.
    Created,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Changed => "changed",
            Sort::Created => "created",
        }
    }

    pub fn parse(s: &str) -> Option<Sort> {
        match s.trim().to_ascii_lowercase().as_str() {
            "name" => Some(Sort::Name),
            "changed" | "modified" => Some(Sort::Changed),
            "created" => Some(Sort::Created),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The name of the colour theme (a built-in one or a file in `themes/`).
    pub theme: String,
    pub sort: Sort,
    pub sound: bool,
    pub splash: Splash,
    /// 0.0 to 1.0. Quiet by default.
    pub volume: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { sound: true, splash: Splash::Short, volume: 0.8, sort: Sort::Name, theme: "Elba".to_string() }
    }
}

impl Settings {
    /// Read the file; anything unreadable or unknown falls back to the default for that key.
    pub fn load(path: &Path) -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(path) else { return s };
        for line in text.lines().take(50) {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "sound" => match v.to_ascii_lowercase().as_str() {
                    "on" | "true" | "yes" | "1" => s.sound = true,
                    "off" | "false" | "no" | "0" => s.sound = false,
                    _ => {}
                },
                "splash" => {
                    if let Some(p) = Splash::parse(v) {
                        s.splash = p;
                    }
                }
                "theme" => {
                    let n: String = v.chars().filter(|c| !c.is_control()).take(24).collect();
                    if !n.trim().is_empty() {
                        s.theme = n.trim().to_string();
                    }
                }
                "sort" => {
                    if let Some(p) = Sort::parse(v) {
                        s.sort = p;
                    }
                }
                "volume" => {
                    if let Ok(x) = v.parse::<f32>() {
                        if x.is_finite() {
                            s.volume = x.clamp(0.0, 1.0);
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// Write the file in one piece (a half-written file is never seen).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("conf.tmp");
        let text = format!(
            "# Elba preferences. Nothing secret lives here.\nsound = {}\nsplash = {}\nvolume = {:.2}\nsort = {}\ntheme = {}\n",
            if self.sound { "on" } else { "off" },
            self.splash.name(),
            self.volume,
            self.sort.name(),
            self.theme
        );
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)
    }
}
