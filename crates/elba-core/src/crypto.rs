use crate::error::{Error, Result};
use chacha20poly1305::{
    aead::{AeadInPlace, KeyInit},
    Key as AeadKey, Tag, XChaCha20Poly1305, XNonce,
};
use zeroize::Zeroizing;

pub const BLOCK_SIZE: usize = 64 * 1024;
pub const NONCE_LEN: usize = 24;
pub const TAG_LEN: usize = 16;
pub const PAYLOAD: usize = BLOCK_SIZE - NONCE_LEN - TAG_LEN;

pub type Key = Zeroizing<[u8; 32]>;

pub struct Keys {
    pub index: Key,
    pub data: Key,
    pub mac: Key,
}

pub fn derive_keys(mk: &[u8; 32]) -> Keys {
    Keys {
        index: Zeroizing::new(blake3::derive_key("elba v1 index key", mk)),
        data: Zeroizing::new(blake3::derive_key("elba v1 data key", mk)),
        mac: Zeroizing::new(blake3::derive_key("elba v1 header mac key", mk)),
    }
}

pub fn fill_random(buf: &mut [u8]) -> Result<()> {
    getrandom::getrandom(buf).map_err(|_| Error::Rng)
}

pub fn random_array<const N: usize>() -> Result<[u8; N]> {
    let mut a = [0u8; N];
    fill_random(&mut a)?;
    Ok(a)
}

#[derive(Clone, Copy)]
pub enum Kind {
    Index = 0,
    Blob = 1,
}

/// Authenticated context binding a block to its vault, object, version and position.
pub fn block_aad(
    kind: Kind,
    vault_id: &[u8; 16],
    object_id: u128,
    version: u64,
    chunk: u64,
    last: bool,
) -> [u8; 50] {
    let mut a = [0u8; 50];
    a[0] = kind as u8;
    a[1..17].copy_from_slice(vault_id);
    a[17..33].copy_from_slice(&object_id.to_le_bytes());
    a[33..41].copy_from_slice(&version.to_le_bytes());
    a[41..49].copy_from_slice(&chunk.to_le_bytes());
    a[49] = last as u8;
    a
}

/// Encrypt `plain` (<= PAYLOAD, zero-padded) into a full block: nonce | ciphertext | tag.
pub fn seal_block(key: &Key, aad: &[u8], plain: &[u8], out: &mut [u8]) -> Result<()> {
    if out.len() != BLOCK_SIZE || plain.len() > PAYLOAD {
        return Err(Error::TooLarge);
    }
    let nonce: [u8; NONCE_LEN] = random_array()?;
    out[..NONCE_LEN].copy_from_slice(&nonce);
    let tag = {
        let body = &mut out[NONCE_LEN..NONCE_LEN + PAYLOAD];
        body[..plain.len()].copy_from_slice(plain);
        body[plain.len()..].fill(0);
        let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&key[..]));
        cipher
            .encrypt_in_place_detached(XNonce::from_slice(&nonce), aad, body)
            .map_err(|_| Error::Encode("aead".into()))?
    };
    out[BLOCK_SIZE - TAG_LEN..].copy_from_slice(&tag);
    Ok(())
}

/// Authenticate and decrypt a block; returns PAYLOAD bytes (caller trims to true length).
pub fn open_block(key: &Key, aad: &[u8], block: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if block.len() != BLOCK_SIZE {
        return Err(Error::Corrupt("block size"));
    }
    let mut buf = Zeroizing::new(block[NONCE_LEN..NONCE_LEN + PAYLOAD].to_vec());
    let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&key[..]));
    cipher
        .decrypt_in_place_detached(
            XNonce::from_slice(&block[..NONCE_LEN]),
            aad,
            &mut buf[..],
            Tag::from_slice(&block[BLOCK_SIZE - TAG_LEN..]),
        )
        .map_err(|_| Error::Tampered)?;
    Ok(buf)
}

pub fn wrap_mk(kek: &Key, nonce: &[u8; 24], aad: &[u8], mk: &[u8; 32]) -> Result<[u8; 48]> {
    let mut out = [0u8; 48];
    out[..32].copy_from_slice(mk);
    let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&kek[..]));
    let tag = cipher
        .encrypt_in_place_detached(XNonce::from_slice(nonce), aad, &mut out[..32])
        .map_err(|_| Error::Encode("wrap".into()))?;
    out[32..].copy_from_slice(&tag);
    Ok(out)
}

pub fn unwrap_mk(
    kek: &Key,
    nonce: &[u8; 24],
    aad: &[u8],
    wrapped: &[u8; 48],
) -> Result<Zeroizing<[u8; 32]>> {
    let mut mk = Zeroizing::new([0u8; 32]);
    mk.copy_from_slice(&wrapped[..32]);
    let cipher = XChaCha20Poly1305::new(AeadKey::from_slice(&kek[..]));
    cipher
        .decrypt_in_place_detached(
            XNonce::from_slice(nonce),
            aad,
            &mut mk[..],
            Tag::from_slice(&wrapped[32..]),
        )
        .map_err(|_| Error::WrongPasswordOrCorrupt)?;
    Ok(mk)
}
