//! Design tokens (SPEC.md, section 7). Roles follow the terminal version's Delta palette.
use iced::{Color, Theme};

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

pub const BG: Color = rgb(0x0A, 0x18, 0x23);
pub const A1: Color = rgb(0xEA, 0xE7, 0xE3); // prompts, field labels
pub const A2: Color = rgb(0xBD, 0xB4, 0xAA); // section headings
pub const A3: Color = rgb(0x9C, 0x97, 0x92); // secondary text
pub const A4: Color = rgb(0xFF, 0xFF, 0xFF); // input and main text
pub const MINT: Color = rgb(0x5F, 0xC5, 0x99); // brand: logo, success, cursor
pub const LAV: Color = rgb(0xB4, 0xB0, 0xE0); // numbers, accent headings
pub const BLUE: Color = rgb(0x1E, 0x40, 0xFF); // electric blue: selected / primary action
pub const ERR: Color = rgb(0xE0, 0x55, 0x6F);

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
    mix(BG, A3, 0.07)
}
pub fn line() -> Color {
    mix(BG, A3, 0.30)
}

pub fn theme() -> Theme {
    Theme::custom(
        "Elba".to_string(),
        iced::theme::Palette { background: BG, text: A4, primary: BLUE, success: MINT, warning: A2, danger: ERR },
    )
}
