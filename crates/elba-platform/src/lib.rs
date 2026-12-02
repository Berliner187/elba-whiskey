//! Operating-system differences, in one place.
//!
//! Rules for this crate:
//! - it is a leaf: it depends on nothing else from Elba, so `elba-core` can use it;
//! - it is the only crate where `unsafe` is allowed, and every block carries a `SAFETY` note;
//! - there is no network code here or anywhere else in Elba.
#![deny(unsafe_code)]

pub mod audio;
pub mod clipboard;
pub mod fs;
pub mod hardening;
pub mod osstr;
pub mod paths;
pub mod screen;
pub mod time;
