//! Design tokens (SPEC.md, section 7) and colour themes. Roles follow the terminal version's
//! Delta palette: A1..A4 are the four text tiers, MINT the brand/success colour, and the slots
//! of the old `ACCENT_1..5` map to A1, A2, A3, A4, MINT.
//!
//! The palette in use lives in one place (`CURRENT`); every colour is read through a small
//! function (`a1()`, `bg()`, ...), so changing the theme changes everything at the next redraw.
use iced::{Color, Theme};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Color,
    pub a1: Color,
    pub a2: Color,
    pub a3: Color,
    pub a4: Color,
    pub mint: Color,
    pub lav: Color,
    pub blue: Color,
    pub err: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

const fn hex(v: u32) -> Color {
    rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The default theme: what Elba has looked like so far.
pub const ELBA: Palette = Palette {
    bg: hex(0x0A1823),
    a1: hex(0xEAE7E3),
    a2: hex(0xBDB4AA),
    a3: hex(0x9C9792),
    a4: hex(0xFFFFFF),
    mint: hex(0x5FC599),
    lav: hex(0xB4B0E0),
    blue: hex(0x1E40FF),
    err: hex(0xE0556F),
};

// One palette per thread. The window draws and handles messages on a single thread, so for the
// program this is "the" palette; and tests, which run each on its own thread, cannot disturb
// each other.
thread_local! {
    static CURRENT: std::cell::Cell<Palette> = const { std::cell::Cell::new(ELBA) };
}

pub fn current() -> Palette {
    CURRENT.with(|c| c.get())
}

pub fn set(p: Palette) {
    CURRENT.with(|c| c.set(p));
}

pub fn bg() -> Color {
    current().bg
}
pub fn a1() -> Color {
    current().a1
}
pub fn a2() -> Color {
    current().a2
}
pub fn a3() -> Color {
    current().a3
}
pub fn a4() -> Color {
    current().a4
}
pub fn mint() -> Color {
    current().mint
}
pub fn lav() -> Color {
    current().lav
}
pub fn blue() -> Color {
    current().blue
}
pub fn err() -> Color {
    current().err
}

/// Mix `a` towards `b` by `t` (0..1).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

pub fn surface() -> Color {
    mix(bg(), a3(), 0.07)
}
pub fn line() -> Color {
    mix(bg(), a3(), 0.30)
}

pub fn theme() -> Theme {
    let p = current();
    Theme::custom(
        "Elba".to_string(),
        iced::theme::Palette { background: p.bg, text: p.a4, primary: p.blue, success: p.mint, warning: p.a2, danger: p.err },
    )
}

// ---------------------------------------------------------------- the built-in themes

const fn p(bg: u32, a1: u32, a2: u32, a3: u32, a4: u32, mint: u32, lav: u32, blue: u32, err: u32) -> Palette {
    Palette { bg: hex(bg), a1: hex(a1), a2: hex(a2), a3: hex(a3), a4: hex(a4), mint: hex(mint), lav: hex(lav), blue: hex(blue), err: hex(err) }
}

/// Name and colours. The first is the default. Colours of the ported themes (Light, Strawberry,
/// Green, Ocean, Coffee, Pastel, Falcon, Cascade) are the accents of Elba 2.x with a background
/// and an action colour chosen for the window.
pub const BUILTIN: [(&str, Palette); 12] = [
    ("Elba", ELBA),
    ("Light", p(0xF6F4F0, 0x2B2B2B, 0x4A4A4A, 0x6E6A66, 0x000000, 0x1E8E5A, 0x6B63C9, 0x6C8CFF, 0xC23A52)),
    ("Strawberry", p(0x1F1417, 0xFFCDAA, 0x9CB898, 0xEE8980, 0xFFFFFF, 0x9CB898, 0xB588F7, 0xC2415D, 0xFF6B6B)),
    ("Green", p(0x0C1A12, 0xCBEF43, 0x8DE969, 0x72A98F, 0xFFFFFF, 0x8DE969, 0xB1ABEB, 0x1F8A4C, 0xE0556F)),
    ("Ocean", p(0xEAF1F4, 0x2F4550, 0x2F4550, 0x586F7C, 0x000000, 0x1F8A6B, 0x6F68C9, 0x7FB2D8, 0xC23A52)),
    ("Coffee", p(0x1B1410, 0x997D60, 0xBBBCBF, 0xBCA58D, 0xE3D1DF, 0x8DAA7E, 0xB1ABEB, 0x8A5A32, 0xD9655A)),
    ("Pastel", p(0x1C1B22, 0xEBC4AB, 0xC7EBC3, 0x9CB898, 0xE3D1DF, 0xC7EBC3, 0xB1ABEB, 0x6A5FC1, 0xEE8980)),
    ("Falcon", p(0x141A1C, 0x7E9680, 0xD87F81, 0xB5838D, 0xE3D1DF, 0x7E9680, 0xB1ABEB, 0x4F6B73, 0xD87F81)),
    ("Cascade", p(0x121C1F, 0x8DAAAA, 0xF6D5B6, 0xE9AE8C, 0xE3D1DF, 0x8DAAAA, 0xB1ABEB, 0x3F7C85, 0xE9806E)),
    ("Phosphor", p(0x020A04, 0x33FF66, 0x22CC55, 0x1C9C44, 0xB6FFC8, 0x33FF66, 0x7DFFA1, 0x0F7A2E, 0xFF5555)),
    ("Amber", p(0x0C0802, 0xFFB000, 0xE09A00, 0xA67000, 0xFFE0A0, 0xFFB000, 0xFFCF66, 0x8A5A00, 0xFF6A4D)),
    ("Lisa", p(0xE8E4D8, 0x222222, 0x3A3A3A, 0x6A665C, 0x000000, 0x2E6B3E, 0x4A4AA0, 0x7C9CD8, 0xB02A2A)),
];

pub fn builtin(name: &str) -> Option<Palette> {
    BUILTIN.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim())).map(|(_, p)| *p)
}

// ---------------------------------------------------------------- theme files

/// `#RRGGBB` (the `#` is optional).
pub fn parse_hex(s: &str) -> Option<Color> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.is_ascii() {
        return None;
    }
    u32::from_str_radix(t, 16).ok().map(hex)
}

pub fn to_hex(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

/// A theme file: `name = My theme` and `bg`, `a1`..`a4`, `mint`, `lav`, `blue`, `err`
/// as `#RRGGBB`, one per line; `#` at the start of a line begins a comment. Missing colours
/// are taken from the default theme. Returns None when there is no name or a colour is
/// malformed (a half-understood theme is not shown).
pub fn parse_theme(text: &str) -> Option<(String, Palette)> {
    let mut pal = ELBA;
    let mut name: Option<String> = None;
    for line in text.lines().take(60) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line.split_once('=')?;
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        if k == "name" {
            let n: String = v.chars().filter(|c| !c.is_control()).take(24).collect();
            if n.trim().is_empty() {
                return None;
            }
            name = Some(n.trim().to_string());
            continue;
        }
        let c = parse_hex(v)?;
        match k.as_str() {
            "bg" => pal.bg = c,
            "a1" => pal.a1 = c,
            "a2" => pal.a2 = c,
            "a3" => pal.a3 = c,
            "a4" => pal.a4 = c,
            "mint" => pal.mint = c,
            "lav" => pal.lav = c,
            "blue" => pal.blue = c,
            "err" => pal.err = c,
            _ => return None,
        }
    }
    Some((name?, pal))
}

pub fn to_theme_text(name: &str, p: &Palette) -> String {
    format!(
        "name = {name}\nbg = {}\na1 = {}\na2 = {}\na3 = {}\na4 = {}\nmint = {}\nlav = {}\nblue = {}\nerr = {}\n",
        to_hex(p.bg),
        to_hex(p.a1),
        to_hex(p.a2),
        to_hex(p.a3),
        to_hex(p.a4),
        to_hex(p.mint),
        to_hex(p.lav),
        to_hex(p.blue),
        to_hex(p.err)
    )
}

/// The themes in `dir` (`*.theme`, at most 32 files of at most 2 KB each). Broken files are skipped.
pub fn load_dir(dir: &std::path::Path) -> Vec<(String, Palette)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten().take(32) {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("theme") {
            continue;
        }
        let Ok(md) = std::fs::metadata(&path) else { continue };
        if !md.is_file() || md.len() > 2048 {
            continue;
        }
        if let Some(t) = std::fs::read_to_string(&path).ok().and_then(|s| parse_theme(&s)) {
            out.push(t);
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips_and_bad_input_is_refused() {
        for s in ["#0A1823", "FFFFFF", "#000000", "#B4B0E0"] {
            let c = parse_hex(s).unwrap();
            assert_eq!(to_hex(c), format!("#{}", s.trim_start_matches('#').to_uppercase()));
        }
        for s in ["", "#12345", "#1234567", "#GGGGGG", "#12 456", "\u{ff10}\u{ff10}\u{ff10}"] {
            assert!(parse_hex(s).is_none(), "{s:?}");
        }
    }

    #[test]
    fn theme_text_round_trips_and_partial_files_use_the_default() {
        for (name, pal) in BUILTIN {
            let (n, p) = parse_theme(&to_theme_text(name, &pal)).unwrap();
            assert_eq!((n.as_str(), p), (name, pal));
        }
        let (n, p) = parse_theme("# mine\nname = X\na1 = #112233\n").unwrap();
        assert_eq!(n, "X");
        assert_eq!(to_hex(p.a1), "#112233");
        assert_eq!(p.bg, ELBA.bg);
        assert!(parse_theme("a1 = #112233\n").is_none(), "a name is required");
        assert!(parse_theme("name = X\nunknown = #112233\n").is_none());
        assert!(parse_theme("name = X\nbg = red\n").is_none());
    }

    #[test]
    fn every_builtin_text_is_readable_on_its_background() {
        // Contrast of the main and secondary text against the background (WCAG relative luminance).
        fn lum(c: Color) -> f32 {
            let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        }
        let ratio = |a: Color, b: Color| {
            let (x, y) = (lum(a), lum(b));
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        };
        for (name, p) in BUILTIN {
            assert!(ratio(p.a4, p.bg) >= 7.0, "{name}: main text {:.1}", ratio(p.a4, p.bg));
            assert!(ratio(p.a1, p.bg) >= 4.5, "{name}: labels {:.1}", ratio(p.a1, p.bg));
            assert!(ratio(p.a3, p.bg) >= 3.0, "{name}: secondary {:.1}", ratio(p.a3, p.bg));
            assert!(ratio(p.a4, p.blue) >= 3.0, "{name}: text on the action colour {:.1}", ratio(p.a4, p.blue));
        }
    }
}
