//! Application logic for Elba front-ends, with no user interface in it.
//!
//! - [`engine`]: a background thread that owns the open vault. Heavy work (key derivation,
//!   disk I/O, encryption) happens there, so a window never freezes. Front-ends send
//!   [`Command`]s and read [`Event`]s.
//! - [`policy`]: idle auto-lock and clipboard-clearing rules as small, testable state
//!   machines that take the time as an argument.
//!
//! The front-ends (terminal today, desktop next) stay thin: they draw, and they translate
//! input into commands.
#![forbid(unsafe_code)]

pub mod engine;
pub mod policy;

pub use engine::{Command, Engine, EngineOptions, Event, Reply, UnlockInfo};
