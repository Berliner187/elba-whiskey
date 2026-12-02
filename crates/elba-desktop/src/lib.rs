//! Elba desktop front-end. Draws, and turns input into `elba-app` commands; nothing else.
//! The vault lives on the engine thread; secrets reach this layer only when asked for.
#![forbid(unsafe_code)]

pub mod app;
pub mod logo;
pub mod md_highlight;
pub mod secret_input;
pub mod theme;

pub const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
pub const FONT_MEDIUM: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf");
pub const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf");
