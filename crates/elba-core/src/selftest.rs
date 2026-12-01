//! Start-up self-check. Vectors were produced by independent implementations
//! (argon2-cffi/reference C, libsodium via PyNaCl, official `blake3` Python bindings),
//! not by this crate, so a regression or a bad build of a dependency shows up here.
use crate::crypto::{
    block_aad, derive_keys, open_block, seal_block, unwrap_mk, wrap_mk, Kind, BLOCK_SIZE,
};
use crate::header::Header;
use crate::kdf::KdfParams;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{AeadInPlace, KeyInit},
    Key as AeadKey, XChaCha20Poly1305, XNonce,
};
use zeroize::Zeroizing;

pub struct Check {
    pub name: &'static str,
    pub ok: bool,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn seq<const N: usize>() -> [u8; N] {
    let mut a = [0u8; N];
    for (i, x) in a.iter_mut().enumerate() {
        *x = i as u8;
    }
    a
}

fn argon2id_kat() -> bool {
    let p = match Params::new(64, 2, 1, Some(32)) {
        Ok(p) => p,
        Err(_) => return false,
    };
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(b"password", &seq::<32>(), &mut out)
        .is_ok()
        && hex(&out) == "c69292eade4d82142df1f938d162cc8e1ede3e2a2c2e61fad8eb43a19b94760a"
}

fn xchacha_kat() -> bool {
    let key = seq::<32>();
    let nonce = seq::<24>();
    let mut buf = b"Elba known-answer test plaintext.".to_vec();
    let c = XChaCha20Poly1305::new(AeadKey::from_slice(&key));
    let Ok(tag) = c.encrypt_in_place_detached(XNonce::from_slice(&nonce), b"elba-selftest-aad", &mut buf)
    else {
        return false;
    };
    buf.extend_from_slice(&tag);
    hex(&buf)
        == "dbae6d1eb0b9e3c1442a0bafa521df8d39675cc08ea23d9b137b56d849c88d2d703864902de72e6d6d4d892d5714fcc18b"
}

fn blake3_kats() -> bool {
    hex(blake3::hash(b"abc").as_bytes())
        == "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        && hex(&blake3::derive_key("elba v1 index key", &seq::<32>()))
            == "0900dd45ad2488793f3525018d443d9c721f3dd246065bdaaa47ab8295bc73e0"
        && hex(blake3::keyed_hash(&seq::<32>(), b"header-body").as_bytes())
            == "ebcdc12e743ee6bea20fa4884e2f499f6332568e7b1740ea82da45ef04f2cc07"
}

fn block_roundtrip_and_tamper() -> bool {
    let key = Zeroizing::new(seq::<32>());
    let aad = block_aad(Kind::Blob, &[1; 16], 7, 1, 0, true);
    let mut blk = vec![0u8; BLOCK_SIZE];
    if seal_block(&key, &aad, b"payload", &mut blk).is_err() {
        return false;
    }
    let good = open_block(&key, &aad, &blk).map(|p| &p[..7] == b"payload").unwrap_or(false);
    let wrong_ctx = block_aad(Kind::Blob, &[1; 16], 7, 1, 1, true);
    let rejects_ctx = open_block(&key, &wrong_ctx, &blk).is_err();
    blk[1000] ^= 1;
    let rejects_flip = open_block(&key, &aad, &blk).is_err();
    good && rejects_ctx && rejects_flip
}

fn key_wrap_and_header_mac() -> bool {
    let kek = Zeroizing::new(seq::<32>());
    let other = Zeroizing::new([9u8; 32]);
    let nonce = seq::<24>();
    let mk = [5u8; 32];
    let Ok(w) = wrap_mk(&kek, &nonce, b"aad", &mk) else { return false };
    let ok = unwrap_mk(&kek, &nonce, b"aad", &w).map(|m| *m == mk).unwrap_or(false);
    let bad_key = unwrap_mk(&other, &nonce, b"aad", &w).is_err();
    let bad_aad = unwrap_mk(&kek, &nonce, b"aaX", &w).is_err();

    let h = Header {
        version: crate::header::V2,
        kdf: KdfParams::new(64, 1, 1),
        salt: [1; 32],
        vault_id: [2; 16],
        generation: 3,
        index_start: 0,
        index_blocks: 1,
        index_len: 10,
        wrap_nonce: nonce,
        wrapped_mk: w,
    };
    let keys = derive_keys(&mk);
    let Ok(mut buf) = h.encode(&keys.mac) else { return false };
    let mac_ok = Header::verify_mac(&buf, &keys.mac);
    buf[70] ^= 1;
    let mac_rejects = !Header::verify_mac(&buf, &keys.mac);
    ok && bad_key && bad_aad && mac_ok && mac_rejects
}

pub fn run() -> Vec<Check> {
    vec![
        Check { name: "argon2id.kat", ok: argon2id_kat() },
        Check { name: "xchacha20poly1305.kat", ok: xchacha_kat() },
        Check { name: "blake3.kat", ok: blake3_kats() },
        Check { name: "block.seal_open_tamper", ok: block_roundtrip_and_tamper() },
        Check { name: "keywrap.header_mac", ok: key_wrap_and_header_mac() },
    ]
}
