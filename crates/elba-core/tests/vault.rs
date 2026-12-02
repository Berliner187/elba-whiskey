use elba_core::items::Credential;
use elba_core::{CreateOptions, Error, ItemKind, KdfParams, Vault, BLOCK_SIZE, PAYLOAD};
use std::path::{Path, PathBuf};

const HDR: usize = 8192;

fn opts() -> CreateOptions {
    CreateOptions { kdf: KdfParams::new(64, 1, 1), allow_weak_kdf: true }
}

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("v.elba");
    (d, p)
}

fn data(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(12345);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn open_err(p: &Path, pw: &str) -> Error {
    match Vault::open(p, pw) {
        Ok(_) => panic!("open unexpectedly succeeded"),
        Err(e) => e,
    }
}

fn read(v: &Vault, id: u128) -> elba_core::Result<Vec<u8>> {
    let mut out = Vec::new();
    v.read_file(id, &mut out)?;
    Ok(out)
}

fn changed_blocks(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..(a.len() - HDR) / BLOCK_SIZE)
        .filter(|i| {
            let r = HDR + i * BLOCK_SIZE..HDR + (i + 1) * BLOCK_SIZE;
            a[r.clone()] != b[r]
        })
        .collect()
}

#[test]
fn roundtrip_all_item_kinds_and_edge_sizes() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let cred = Credential::new("Dprofile", "kozak_dev", "s3cret", "", "");
    let cid = v.put_inline(ItemKind::Credential, "Dprofile", &[], &cred.encode().unwrap()).unwrap();
    let nid = v.put_inline(ItemKind::Note, "todo", &["a".into()], b"# Title\n**bold** *it*").unwrap();
    let sizes = [0, 1, PAYLOAD - 1, PAYLOAD, PAYLOAD + 1, 3 * PAYLOAD + 17];
    let mut files = vec![];
    for (i, s) in sizes.iter().enumerate() {
        let d = data(*s, i as u32);
        let id = v.put_file(&format!("f{i}"), &mut &d[..]).unwrap();
        files.push((id, d));
    }
    v.close().unwrap();

    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.list().len(), 2 + sizes.len());
    let got = Credential::decode(&v.get_inline(cid).unwrap()).unwrap();
    assert_eq!((got.login.as_str(), got.password.as_str()), ("kozak_dev", "s3cret"));
    assert_eq!(&v.get_inline(nid).unwrap()[..], b"# Title\n**bold** *it*");
    for (id, d) in files {
        assert_eq!(read(&v, id).unwrap(), d);
    }
}

#[test]
fn wrong_password_and_garbage_files_are_indistinguishable() {
    let (d, p) = tmp();
    Vault::create(&p, "right", opts()).unwrap().close().unwrap();
    assert!(matches!(open_err(&p, "wrong"), Error::WrongPasswordOrCorrupt));
    let g = d.path().join("garbage");
    std::fs::write(&g, data(HDR + BLOCK_SIZE * 3, 9)).unwrap();
    assert!(matches!(open_err(&g, "right"), Error::WrongPasswordOrCorrupt));
    let tiny = d.path().join("tiny");
    std::fs::write(&tiny, b"hi").unwrap();
    assert!(matches!(open_err(&tiny, "right"), Error::WrongPasswordOrCorrupt));
}

#[test]
fn second_open_is_refused_while_locked() {
    let (_d, p) = tmp();
    let _v = Vault::create(&p, "pw", opts()).unwrap();
    assert!(matches!(open_err(&p, "pw"), Error::Locked));
}

#[test]
fn weak_kdf_refused_and_no_file_left() {
    let (_d, p) = tmp();
    let r = Vault::create(
        &p,
        "pw",
        CreateOptions { kdf: KdfParams::new(1024, 1, 1), allow_weak_kdf: false },
    );
    assert!(matches!(r, Err(Error::WeakKdf)));
    assert!(!p.exists());
}

#[test]
fn unicode_password_is_normalised() {
    let (_d, p) = tmp();
    Vault::create(&p, "caf\u{e9}", opts()).unwrap().close().unwrap();
    assert!(Vault::open(&p, "cafe\u{301}").is_ok());
}

#[test]
fn file_size_hides_item_count() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let empty = std::fs::metadata(&p).unwrap().len();
    for i in 0..30 {
        v.put_inline(ItemKind::Note, &format!("n{i}"), &[], &data(500, i)).unwrap();
    }
    assert_eq!(std::fs::metadata(&p).unwrap().len(), empty);
    assert_eq!((empty as usize - HDR) % (128 * BLOCK_SIZE), 0);
    let big = data(10 * 1024 * 1024, 5);
    v.put_file("big", &mut &big[..]).unwrap();
    let len = std::fs::metadata(&p).unwrap().len() as usize;
    assert_eq!((len - HDR) % (128 * BLOCK_SIZE), 0);
    assert!(len > empty as usize);
}

/// Flipping any byte of any block must never yield wrong data: error or exact original.
#[test]
fn block_tampering_never_returns_wrong_data() {
    let (_d, p) = tmp();
    let orig = data(2 * PAYLOAD + 100, 3);
    let id;
    {
        let mut v = Vault::create(&p, "pw", opts()).unwrap();
        id = v.put_file("f", &mut &orig[..]).unwrap();
        v.close().unwrap();
    }
    let clean = std::fs::read(&p).unwrap();
    let mut saw_tampered = false;
    for b in 0..8usize {
        for off in [0usize, 23, 24, 1000, BLOCK_SIZE / 2, BLOCK_SIZE - 17, BLOCK_SIZE - 1] {
            let mut bad = clean.clone();
            bad[HDR + b * BLOCK_SIZE + off] ^= 0x01;
            std::fs::write(&p, &bad).unwrap();
            if let Ok(v) = Vault::open(&p, "pw") {
                match read(&v, id) {
                    Ok(d) => assert_eq!(d, orig, "silent corruption at block {b} off {off}"),
                    Err(Error::Tampered) => saw_tampered = true,
                    Err(e) => panic!("unexpected {e}"),
                }
            }
        }
    }
    assert!(saw_tampered);
}

/// Flipping any authenticated header byte: error, or a genuine older/newer state.
#[test]
fn header_tampering_never_yields_foreign_state() {
    let (_d, p) = tmp();
    {
        let mut v = Vault::create(&p, "pw", opts()).unwrap();
        v.put_inline(ItemKind::Note, "x", &[], b"payload").unwrap();
        // dropped without close(): fallback generation stays intact, as after a crash
    }
    let clean = std::fs::read(&p).unwrap();
    for slot in 0..2usize {
        for byte in 0..200usize {
            let mut bad = clean.clone();
            bad[slot * 4096 + byte] ^= 0x80;
            std::fs::write(&p, &bad).unwrap();
            if let Ok(v) = Vault::open(&p, "pw") {
                let l = v.list();
                assert!(l.len() <= 1, "slot {slot} byte {byte}");
                if let Some(it) = l.first() {
                    assert_eq!(it.name, "x");
                    assert_eq!(&v.get_inline(it.id).unwrap()[..], b"payload");
                }
            }
        }
    }
}

#[test]
fn torn_header_write_falls_back_to_previous_generation() {
    let (_d, p) = tmp();
    {
        let mut v = Vault::create(&p, "pw", opts()).unwrap();
        v.put_inline(ItemKind::Note, "A", &[], b"a").unwrap(); // gen 2 -> slot 1
        v.put_inline(ItemKind::Note, "B", &[], b"b").unwrap(); // gen 3 -> slot 0
    }
    let mut raw = std::fs::read(&p).unwrap();
    raw[..4096].copy_from_slice(&data(4096, 77)); // newest header destroyed
    std::fs::write(&p, &raw).unwrap();
    let mut v = Vault::open(&p, "pw").unwrap();
    let names: Vec<_> = v.list().into_iter().map(|i| i.name).collect();
    assert_eq!(names, vec!["A".to_string()]);
    v.put_inline(ItemKind::Note, "C", &[], b"c").unwrap(); // still writable
    v.close().unwrap();
    assert_eq!(Vault::open(&p, "pw").unwrap().list().len(), 2);
}

#[test]
fn swapping_blocks_is_detected() {
    let (_d, p) = tmp();
    let before;
    let id;
    {
        let v = Vault::create(&p, "pw", opts()).unwrap();
        drop(v);
        before = std::fs::read(&p).unwrap();
    }
    {
        let mut v = Vault::open(&p, "pw").unwrap();
        let d = data(3 * PAYLOAD - 5, 1);
        id = v.put_file("f", &mut &d[..]).unwrap();
    }
    let mut raw = std::fs::read(&p).unwrap();
    let ch = changed_blocks(&before, &raw);
    let (a, b) = (ch[0], ch[1]);
    for i in 0..BLOCK_SIZE {
        raw.swap(HDR + a * BLOCK_SIZE + i, HDR + b * BLOCK_SIZE + i);
    }
    std::fs::write(&p, &raw).unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    assert!(matches!(read(&v, id), Err(Error::Tampered)));
}

#[test]
fn change_password_revokes_old_password_on_this_file() {
    let (_d, p) = tmp();
    {
        let mut v = Vault::create(&p, "old", opts()).unwrap();
        v.put_inline(ItemKind::Note, "n", &[], b"keep").unwrap();
        assert!(matches!(
            v.change_password("nope", "new", KdfParams::new(64, 1, 1), true),
            Err(Error::WrongPasswordOrCorrupt)
        ));
        v.put_inline(ItemKind::Note, "m", &[], b"still works").unwrap();
        v.change_password("old", "new", KdfParams::new(64, 1, 1), true).unwrap();
        // dropped without close(): the old slot must not accept the old password
    }
    assert!(matches!(open_err(&p, "old"), Error::WrongPasswordOrCorrupt));
    let v = Vault::open(&p, "new").unwrap();
    assert_eq!(v.list().len(), 2);
}

#[test]
fn delete_wipes_old_ciphertext() {
    let (_d, p) = tmp();
    let s0;
    let id;
    {
        let v = Vault::create(&p, "pw", opts()).unwrap();
        drop(v);
        s0 = std::fs::read(&p).unwrap();
    }
    let mut v = Vault::open(&p, "pw").unwrap();
    let d = data(3 * PAYLOAD, 4);
    id = v.put_file("f", &mut &d[..]).unwrap();
    let s1 = std::fs::read(&p).unwrap();
    let touched = changed_blocks(&s0, &s1);
    assert!(touched.len() >= 4);
    v.delete(id).unwrap();
    v.close().unwrap();
    let s2 = std::fs::read(&p).unwrap();
    for b in touched {
        let r = HDR + b * BLOCK_SIZE..HDR + (b + 1) * BLOCK_SIZE;
        assert_ne!(s1[r.clone()], s2[r], "block {b} still holds old ciphertext");
    }
}

#[test]
fn replace_file_and_free_space_reuse() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let a = data(5 * PAYLOAD, 1);
    let id = v.put_file("f", &mut &a[..]).unwrap();
    let size = std::fs::metadata(&p).unwrap().len();
    for round in 0..6u32 {
        let b = data(5 * PAYLOAD + round as usize, 10 + round);
        v.replace_file(id, &mut &b[..]).unwrap();
        assert_eq!(read(&v, id).unwrap(), b);
    }
    assert_eq!(std::fs::metadata(&p).unwrap().len(), size, "space must be reused");
    v.close().unwrap();
}

#[test]
fn many_items_multi_block_index_and_deletes() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let mut ids = vec![];
    for i in 0..200u32 {
        ids.push(v.put_inline(ItemKind::Note, &format!("note {i}"), &[], &data(1024, i)).unwrap());
    }
    for (i, id) in ids.iter().enumerate() {
        if i % 2 == 0 {
            v.delete(*id).unwrap();
        }
    }
    v.close().unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.list().len(), 100);
    for (i, id) in ids.iter().enumerate() {
        if i % 2 == 1 {
            assert_eq!(&v.get_inline(*id).unwrap()[..], &data(1024, i as u32)[..]);
        } else {
            assert!(matches!(v.get_inline(*id), Err(Error::NotFound)));
        }
    }
}

#[test]
fn selftest_passes() {
    for c in elba_core::selftest() {
        assert!(c.ok, "self-test failed: {}", c.name);
    }
}

#[test]
fn erase_destroys_headers_and_file() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    v.put_inline(ItemKind::Note, "n", &[], b"x").unwrap();
    let copy = std::fs::read(&p).unwrap();
    v.erase(&p).unwrap();
    assert!(!p.exists());
    // an attacker holding the old bytes can still open the old copy: erase protects this file only
    std::fs::write(&p, &copy).unwrap();
    assert!(Vault::open(&p, "pw").is_ok());
}

#[test]
fn crash_before_wipe_is_finished_by_the_next_open() {
    let (_d, p) = tmp();
    let s0;
    {
        let v = Vault::create(&p, "pw", opts()).unwrap();
        drop(v);
        s0 = std::fs::read(&p).unwrap();
    }
    let mut v = Vault::open(&p, "pw").unwrap();
    let d = data(3 * PAYLOAD, 4);
    let id = v.put_file("f", &mut &d[..]).unwrap();
    let s1 = std::fs::read(&p).unwrap();
    let touched = changed_blocks(&s0, &s1);
    assert!(touched.len() >= 4);
    v.delete(id).unwrap();
    drop(v); // no close(): the process "dies" before the wipe
    let s2 = std::fs::read(&p).unwrap();
    let still_old = touched
        .iter()
        .filter(|&&b| s1[HDR + b * BLOCK_SIZE..HDR + (b + 1) * BLOCK_SIZE] == s2[HDR + b * BLOCK_SIZE..HDR + (b + 1) * BLOCK_SIZE])
        .count();
    assert!(still_old >= 3, "the crash must leave the deleted blocks unwiped (found {still_old})");

    let v = Vault::open(&p, "pw").unwrap(); // recovery happens here
    assert!(v.list().is_empty());
    let s3 = std::fs::read(&p).unwrap();
    for b in touched {
        let r = HDR + b * BLOCK_SIZE..HDR + (b + 1) * BLOCK_SIZE;
        assert_ne!(s1[r.clone()], s3[r], "block {b} still holds old ciphertext after recovery");
    }
    v.close().unwrap();
}

#[test]
fn clean_close_leaves_nothing_pending_and_reads_do_not_write() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let d = data(2 * PAYLOAD, 9);
    let id = v.put_file("f", &mut &d[..]).unwrap();
    v.delete(id).unwrap();
    v.close().unwrap();
    let a = std::fs::read(&p).unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    let gen = v.generation();
    v.close().unwrap();
    let b = std::fs::read(&p).unwrap();
    assert_eq!(a, b, "open+close of a clean vault must not touch the file");
    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.generation(), gen);
}

#[test]
fn tags_are_stored_cleaned_and_survive_reopen() {
    let (_d, p) = tmp();
    let mut v = Vault::create(&p, "pw", opts()).unwrap();
    let id = v.put_inline(ItemKind::Credential, "Mail", &[], b"x").unwrap();
    let many: Vec<String> = (0..30).map(|i| format!("t{i}")).collect();
    let mut tags = vec!["  work ".to_string(), "".to_string(), "work".to_string(), "\u{43f}\u{43e}\u{447}\u{442}\u{430}".to_string()];
    tags.extend(many);
    v.set_tags(id, &tags).unwrap();
    let got = v.info(id).unwrap().tags;
    assert_eq!(&got[..2], ["work", "\u{43f}\u{43e}\u{447}\u{442}\u{430}"]);
    assert_eq!(got.len(), 16, "at most 16 tags");
    v.close().unwrap();
    let v = Vault::open(&p, "pw").unwrap();
    assert_eq!(v.info(id).unwrap().tags, got);
}
