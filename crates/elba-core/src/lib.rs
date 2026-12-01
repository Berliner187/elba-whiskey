//! Elba vault core: single-file encrypted container.
//! Format and threat model: see TZ.md.
#![forbid(unsafe_code)]

mod crypto;
mod header;
mod index;
mod kdf;
mod progress;
mod vault;
mod selftest;

pub mod archive;
pub mod error;
pub mod items;
pub mod session;

pub use error::{Error, Result};
pub use index::{ItemId, ItemInfo, ItemKind};
pub use kdf::{calibrate, KdfParams};
pub use progress::ProgressFn;
pub use selftest::{run as selftest, Check};
pub use vault::{CreateOptions, Migration, Vault};

/// Size of one encrypted block on disk.
pub const BLOCK_SIZE: usize = crypto::BLOCK_SIZE;
/// Plaintext bytes carried by one block.
pub const PAYLOAD: usize = crypto::PAYLOAD;
