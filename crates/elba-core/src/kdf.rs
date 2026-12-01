use crate::error::{Error, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// Argon2id parameters. Memory in KiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// Default for interactive unlock (~0.5-1 s on a modern laptop; use `calibrate` to tune).
    pub const INTERACTIVE: KdfParams = KdfParams { m_kib: 256 * 1024, t: 3, p: 4 };

    pub const fn new(m_kib: u32, t: u32, p: u32) -> Self {
        KdfParams { m_kib, t, p }
    }

    /// Hard bounds (also applied to untrusted headers to prevent resource-exhaustion).
    pub fn validate(&self) -> Result<()> {
        if !(1..=16).contains(&self.p) {
            return Err(Error::InvalidParams("argon2 p"));
        }
        if !(1..=64).contains(&self.t) {
            return Err(Error::InvalidParams("argon2 t"));
        }
        if self.m_kib < 8 * self.p || self.m_kib > 4 * 1024 * 1024 {
            return Err(Error::InvalidParams("argon2 m"));
        }
        Ok(())
    }

    /// Floor required to create a real vault.
    pub fn is_strong(&self) -> bool {
        self.m_kib >= 64 * 1024 && self.t >= 2
    }
}

/// Password -> 32-byte key-encryption key. Password is NFKC-normalised so the same
/// text unlocks the vault on every platform.
pub(crate) fn derive_kek(
    password: &str,
    salt: &[u8; 32],
    params: &KdfParams,
) -> Result<Zeroizing<[u8; 32]>> {
    params.validate()?;
    let normalized: Zeroizing<String> = Zeroizing::new(password.nfkc().collect());
    let p = Params::new(params.m_kib, params.t, params.p, Some(32))
        .map_err(|_| Error::InvalidParams("argon2"))?;
    let a = Argon2::new(Algorithm::Argon2id, Version::V0x13, p);
    let mut out = Zeroizing::new([0u8; 32]);
    a.hash_password_into(normalized.as_bytes(), salt, &mut out[..])
        .map_err(|_| Error::InvalidParams("argon2 run"))?;
    Ok(out)
}

/// Pick the largest memory cost (64 MiB..1 GiB) whose unlock time stays within `target`.
pub fn calibrate(target: Duration) -> KdfParams {
    let salt = [7u8; 32];
    let mut best = KdfParams::new(64 * 1024, 3, 4);
    let mut m = 64 * 1024u32;
    while m <= 1024 * 1024 {
        let cand = KdfParams::new(m, 3, 4);
        let start = Instant::now();
        if derive_kek("calibration", &salt, &cand).is_err() {
            break;
        }
        if start.elapsed() > target {
            break;
        }
        best = cand;
        m *= 2;
    }
    best
}
