//! Application logic for Elba front-ends, with no user interface in it.
//!
//! - [`art`]: the first-start artwork (ELBA logo, HELLO greeting, laser sweep, SAY lines).
//! - [`generator`]: passwords and passphrases (EFF wordlist).
//! - [`totp`], [`qr`]: one-time codes, `otpauth://` links, Google exports, QR pictures.
//! - [`markdown`]: light Markdown rules for notes.
//! - [`files`]: importing and exporting files and folders, progress and cancel.
//! - [`secret`]: the fixed-size buffer a password is typed into.
//! - [`engine`]: a background thread that owns the open vault. Heavy work (key derivation,
//!   disk I/O, encryption) happens there, so a window never freezes. Front-ends send
//!   [`Command`]s and read [`Event`]s.
//! - [`policy`]: idle auto-lock and clipboard-clearing rules as small, testable state
//!   machines that take the time as an argument.
//!
//! The front-ends (terminal today, desktop next) stay thin: they draw, and they translate
//! input into commands.
#![forbid(unsafe_code)]

pub mod art;
pub mod audit;
pub mod bwjson;
pub mod engine;
pub mod entries;
pub mod files;
pub mod generator;
pub mod group;
pub mod import;
pub mod markdown;
pub mod party;
pub mod policy;
pub mod qr;
pub mod secret;
pub mod settings;
pub mod totp;
pub mod view;

pub use engine::{Command, Engine, EngineOptions, Event, Reply, UnlockInfo};
