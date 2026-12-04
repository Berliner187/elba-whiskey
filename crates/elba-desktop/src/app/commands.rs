//! Every command of the palette (`⌘K`) and every key chord, in one place. `COMMANDS.md` repeats this
//! list for people; a test keeps the two equal, so neither can drift.

/// One palette command.
pub struct Cmd {
    /// The word that starts it.
    pub name: &'static str,
    /// How it is written, arguments in brackets.
    pub usage: &'static str,
    /// Other words that work.
    pub aliases: &'static [&'static str],
    /// What it does, short enough for one line.
    pub does: &'static str,
    pub example: &'static str,
    /// The key chord that does the same, if any.
    pub hotkey: &'static str,
    /// Left out of the list in the empty box (a surprise).
    pub hidden: bool,
}

const fn cmd(name: &'static str, usage: &'static str, aliases: &'static [&'static str], does: &'static str, example: &'static str, hotkey: &'static str) -> Cmd {
    Cmd { name, usage, aliases, does, example, hotkey, hidden: false }
}

pub const COMMANDS: &[Cmd] = &[
    cmd("new", "new", &[], "New password", "new", "\u{2318}N"),
    cmd("note", "note", &[], "New note", "note", ""),
    cmd("passwords", "passwords", &[], "Go to passwords", "passwords", "\u{2318}1"),
    cmd("notes", "notes", &[], "Go to notes", "notes", "\u{2318}2"),
    cmd("files", "files", &[], "Go to files", "files", "\u{2318}3"),
    cmd("audit", "audit", &[], "Go to the audit", "audit", "\u{2318}4"),
    cmd("settings", "settings", &[], "Settings and themes", "settings", "\u{2318},"),
    cmd("lock", "lock", &[], "Lock the vault now", "lock", "\u{2318}L"),
    cmd("gen", "gen [length]", &["generate"], "Make passwords and show them here; click one to copy it", "gen 24", ""),
    cmd("find", "find <text>", &["f"], "Search the passwords", "find github", ""),
    cmd("sound", "sound on/off", &[], "Sounds on or off", "sound off", ""),
    cmd("volume", "volume [0-100]", &["vol"], "Volume in percent", "volume 50", ""),
    cmd("autolock", "autolock [time]", &["lock-after"], "Idle time before the vault locks: 90s, 5m, 2h, never", "autolock 10m", ""),
    cmd("fold", "fold on/off", &["group"], "One row per site, or one row per entry", "fold off", ""),
    cmd("titles", "titles on/off", &["segments"], "Titles (letters, ages) in the list", "titles off", ""),
    cmd("theme", "theme [name]", &[], "Colour theme", "theme phosphor", ""),
    cmd("sort", "sort name/changed/created", &[], "Order of the passwords", "sort changed", ""),
    cmd("splash", "splash full/short/off", &[], "The logo at start", "splash short", ""),
    cmd("clip", "clip [time]", &[], "Seconds a copied secret stays on the clipboard: 10s, 30s, 1m", "clip 30s", ""),
    cmd("reveal", "reveal [time]", &[], "Seconds a shown password stays on screen", "reveal 10s", ""),
    cmd("dates", "dates iso/long", &[], "2026-12-04 or 4 Dec 2026", "dates long", ""),
    cmd("old", "old [days]", &[], "Days after which the audit calls a password old", "old 730", ""),
    Cmd { hidden: true, ..cmd("party", "party", &["rave", "house", "chaos"], "Any key leaves", "party", "") },
];

/// Key chords, `⌘` is Cmd on macOS and Ctrl elsewhere. Chords that are a palette command's
/// hotkey are listed in `COMMANDS`; this is the full list.
pub const HOTKEYS: &[(&str, &str)] = &[
    ("\u{2318}K", "Open the command box"),
    ("\u{2318}N", "New password"),
    ("\u{2318}S", "Save the entry being edited"),
    ("\u{2318}F", "Search"),
    ("\u{2318}1", "Passwords"),
    ("\u{2318}2", "Notes"),
    ("\u{2318}3", "Files"),
    ("\u{2318}4", "Audit"),
    ("\u{2318},", "Settings and themes"),
    ("\u{2318}L", "Lock"),
    ("\u{2318}\u{21E7}C", "Copy the password"),
    ("\u{2318}\u{21E7}L", "Copy the login"),
    ("\u{2318}\u{21E7}U", "Copy the address"),
    ("\u{2318}\u{21E7}O", "Copy the one-time code"),
    ("\u{2318}\u{232B}", "Delete the entry (asks first)"),
    ("Esc", "Close, or cancel"),
];

/// The command a typed word belongs to, by name or alias.
pub fn command_of(word: &str) -> Option<&'static Cmd> {
    COMMANDS.iter().find(|c| c.name == word || c.aliases.contains(&word))
}
