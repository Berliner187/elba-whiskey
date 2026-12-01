use crate::crypto::{fill_random, Key};
use crate::error::{Error, Result};
use crate::kdf::KdfParams;

pub const HEADER_SIZE: usize = 4096;
pub const HEADERS_TOTAL: u64 = 2 * HEADER_SIZE as u64;
/// Elba 2.0 layout: index without `format`/`pending`, items without `schema`.
pub const V1: u8 = 1;
/// Current layout.
pub const V2: u8 = 2;
const BODY_END: usize = 168;
const MAC_END: usize = 200;
const MAX_INDEX_BLOCKS: u64 = 1 << 24;

/// Plaintext, authenticated header. Layout (little endian):
///  0 version | 1..4 reserved | 4 m_kib | 8 t | 12 p | 16 salt[32] | 48 vault_id[16]
///  64 generation | 72 index_start | 80 index_blocks | 88 index_len
///  96 wrap_nonce[24] | 120 wrapped_mk[48] | 168 mac[32] | 200.. random padding
#[derive(Clone)]
pub struct Header {
    pub version: u8,
    pub kdf: KdfParams,
    pub salt: [u8; 32],
    pub vault_id: [u8; 16],
    pub generation: u64,
    pub index_start: u64,
    pub index_blocks: u64,
    pub index_len: u64,
    pub wrap_nonce: [u8; 24],
    pub wrapped_mk: [u8; 48],
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

impl Header {
    fn body(&self) -> [u8; BODY_END] {
        let mut b = [0u8; BODY_END];
        b[0] = self.version;
        b[4..8].copy_from_slice(&self.kdf.m_kib.to_le_bytes());
        b[8..12].copy_from_slice(&self.kdf.t.to_le_bytes());
        b[12..16].copy_from_slice(&self.kdf.p.to_le_bytes());
        b[16..48].copy_from_slice(&self.salt);
        b[48..64].copy_from_slice(&self.vault_id);
        b[64..72].copy_from_slice(&self.generation.to_le_bytes());
        b[72..80].copy_from_slice(&self.index_start.to_le_bytes());
        b[80..88].copy_from_slice(&self.index_blocks.to_le_bytes());
        b[88..96].copy_from_slice(&self.index_len.to_le_bytes());
        b[96..120].copy_from_slice(&self.wrap_nonce);
        b[120..168].copy_from_slice(&self.wrapped_mk);
        b
    }

    /// Static part bound to the wrapped master key (excludes generation / index pointer).
    pub fn static_aad(&self) -> [u8; 64] {
        let mut a = [0u8; 64];
        a.copy_from_slice(&self.body()[..64]);
        a
    }

    pub fn encode(&self, mac_key: &Key) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; HEADER_SIZE];
        fill_random(&mut buf)?;
        let body = self.body();
        buf[..BODY_END].copy_from_slice(&body);
        let mac = blake3::keyed_hash(mac_key, &body);
        buf[BODY_END..MAC_END].copy_from_slice(mac.as_bytes());
        Ok(buf)
    }

    pub fn verify_mac(buf: &[u8], mac_key: &Key) -> bool {
        if buf.len() < MAC_END {
            return false;
        }
        let expect = blake3::keyed_hash(mac_key, &buf[..BODY_END]);
        let mut got = [0u8; 32];
        got.copy_from_slice(&buf[BODY_END..MAC_END]);
        expect == blake3::Hash::from(got) // constant-time comparison
    }

    /// Structural parse of an *unauthenticated* header. Bounds are enforced because the
    /// values are used before the MAC can be checked.
    pub fn parse(buf: &[u8]) -> Result<Header> {
        if buf.len() < HEADER_SIZE || !matches!(buf[0], V1 | V2) || buf[1..4] != [0, 0, 0] {
            return Err(Error::WrongPasswordOrCorrupt);
        }
        let kdf = KdfParams::new(u32_at(buf, 4), u32_at(buf, 8), u32_at(buf, 12));
        kdf.validate().map_err(|_| Error::WrongPasswordOrCorrupt)?;
        let h = Header {
            version: buf[0],
            kdf,
            salt: buf[16..48].try_into().unwrap(),
            vault_id: buf[48..64].try_into().unwrap(),
            generation: u64_at(buf, 64),
            index_start: u64_at(buf, 72),
            index_blocks: u64_at(buf, 80),
            index_len: u64_at(buf, 88),
            wrap_nonce: buf[96..120].try_into().unwrap(),
            wrapped_mk: buf[120..168].try_into().unwrap(),
        };
        if h.index_blocks == 0 || h.index_blocks > MAX_INDEX_BLOCKS {
            return Err(Error::WrongPasswordOrCorrupt);
        }
        Ok(h)
    }
}
