use elba_core::{calibrate, CreateOptions, ItemKind, KdfParams, Vault};
use std::time::{Duration, Instant};

fn main() {
    let p = std::env::temp_dir().join("elba-bench.elba");
    let _ = std::fs::remove_file(&p);
    let t = Instant::now();
    let cal = calibrate(Duration::from_millis(700));
    println!("calibrated: {cal:?} in {:?}", t.elapsed());

    let t = Instant::now();
    let mut v = Vault::create(&p, "correct horse", CreateOptions { kdf: KdfParams::INTERACTIVE, allow_weak_kdf: false }).unwrap();
    println!("create (256 MiB Argon2id): {:?}", t.elapsed());

    let data = vec![0x5au8; 200 * 1024 * 1024];
    let t = Instant::now();
    let id = v.put_file("big", &mut &data[..]).unwrap();
    let e = t.elapsed();
    println!("put 200 MiB: {:?} ({:.0} MiB/s)", e, 200.0 / e.as_secs_f64());
    let t = Instant::now();
    let mut out = Vec::with_capacity(data.len());
    v.read_file(id, &mut out).unwrap();
    let e = t.elapsed();
    assert_eq!(out, data);
    println!("read 200 MiB: {:?} ({:.0} MiB/s)", e, 200.0 / e.as_secs_f64());
    let t = Instant::now();
    for i in 0..200 { v.put_inline(ItemKind::Note, &format!("n{i}"), &[], &[1u8; 2000]).unwrap(); }
    println!("200 small commits: {:?} ({:?} each)", t.elapsed(), t.elapsed() / 200);
    v.close().unwrap();
    let t = Instant::now();
    let v = Vault::open(&p, "correct horse").unwrap();
    println!("open: {:?}, items {}", t.elapsed(), v.list().len());
    drop(v);
    let _ = std::fs::remove_file(&p);
}
