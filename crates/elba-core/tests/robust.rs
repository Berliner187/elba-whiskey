//! Hostile and damaged input: nothing may panic, hang, or return data that is not exactly
//! what was stored. Deterministic stand-in for fuzzing (seeded, so failures reproduce);
//! real `cargo fuzz` targets need a nightly toolchain and come later.
use elba_core::items::Credential;
use elba_core::{ItemKind, Vault};
use std::collections::BTreeMap;

mod common;
use common::{data, new_vault};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn read_item(v: &Vault, id: u128, kind: ItemKind) -> elba_core::Result<Vec<u8>> {
    if kind == ItemKind::File {
        let mut out = Vec::new();
        v.read_file(id, &mut out)?;
        Ok(out)
    } else {
        Ok(v.get_inline(id)?.to_vec())
    }
}

fn snapshot(v: &Vault) -> BTreeMap<String, Vec<u8>> {
    v.list().into_iter().map(|i| (i.name, read_item(v, i.id, i.kind).unwrap())).collect()
}

#[test]
fn mutated_vault_files_are_rejected_or_read_back_exactly() {
    let (d, p, mut v) = new_vault();
    v.put_inline(ItemKind::Note, "a", &[], b"alpha").unwrap();
    v.put_inline(ItemKind::Credential, "c", &[], &Credential::new("c", "l", "p", "", "").encode().unwrap())
        .unwrap();
    v.put_file("f", &mut &data(100_000, 3)[..]).unwrap();
    v.close().unwrap();
    let original = std::fs::read(&p).unwrap();
    let want = snapshot(&Vault::open(&p, "pw").unwrap());

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let scratch = d.path().join("m.elba");
    let (mut rejected, mut identical, mut tampered) = (0, 0, 0);
    for round in 0..400 {
        let mut b = original.clone();
        match round % 4 {
            0 => {
                // flip bits inside the two headers
                for _ in 0..1 + rng.below(4) {
                    let i = rng.below(8192);
                    b[i] ^= 1 << rng.below(8);
                }
            }
            1 => {
                // damage the first blocks (index and data live there)
                for _ in 0..1 + rng.below(4) {
                    let i = 8192 + rng.below(4 * 65536);
                    b[i] ^= 1 << rng.below(8);
                }
            }
            2 => {
                // truncate to an arbitrary length
                let n = rng.below(b.len());
                b.truncate(n);
            }
            _ => {
                // overwrite a run with random bytes
                let at = rng.below(b.len() - 64);
                for k in 0..64 {
                    b[at + k] = rng.next() as u8;
                }
            }
        }
        std::fs::write(&scratch, &b).unwrap();
        match Vault::open(&scratch, "pw") {
            Err(_) => rejected += 1,
            Ok(v) => {
                // The index is authenticated, so the list of items must be exactly right.
                // Data blocks are checked when read: each read returns exactly the stored
                // bytes or an error, never anything else.
                let mut names: Vec<String> = v.list().into_iter().map(|i| i.name).collect();
                names.sort(); // list order follows random item ids
                assert_eq!(names, want.keys().cloned().collect::<Vec<_>>(), "round {round}");
                for i in v.list() {
                    match read_item(&v, i.id, i.kind) {
                        Ok(bytes) => assert_eq!(bytes, want[&i.name], "round {round}: wrong data for {}", i.name),
                        Err(_) => tampered += 1,
                    }
                }
                identical += 1;
            }
        }
    }
    assert!(rejected > 50 && identical > 0 && tampered > 0, "rejected {rejected}, opened {identical}, tampered reads {tampered}");
}

#[test]
fn random_bytes_never_crash_the_credential_decoder() {
    let mut rng = Rng(42);
    for _ in 0..5000 {
        let n = rng.below(300);
        let buf: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        for schema in [0u16, 1, 2, 3, u16::MAX] {
            let _ = Credential::decode_schema(&buf, schema);
        }
    }
    // a length prefix that promises far more than the input holds
    let huge = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 1, 2, 3];
    for schema in [1u16, 2] {
        assert!(Credential::decode_schema(&huge, schema).is_err());
    }
}

#[test]
fn old_format_input_never_crashes_open() {
    // A v1 header with garbage behind it must come out as "wrong password or corrupt".
    let (d, _p, _v) = new_vault();
    let scratch = d.path().join("g.elba");
    let mut rng = Rng(7);
    for _ in 0..50 {
        let mut b: Vec<u8> = (0..8192 + 65536).map(|_| rng.next() as u8).collect();
        b[0] = 1 + (rng.below(2) as u8);
        b[1..4].fill(0);
        std::fs::write(&scratch, &b).unwrap();
        assert!(Vault::open(&scratch, "pw").is_err());
    }
}
