mod common;
use common::*;
use elba_core::session::{open_item_with, sync_back_with, SecureDir};
use elba_core::{archive, Error, ItemKind};
use std::sync::atomic::{AtomicU64, Ordering};

#[test]
fn folder_import_reports_monotonic_progress_and_can_be_cancelled() {
    let (d, _p, mut v) = new_vault();
    let src = d.path().join("src");
    make_tree(&src);
    let last = AtomicU64::new(0);
    let ok = AtomicU64::new(1);
    let (id, _) = archive::import_dir_with(&mut v, &src, "src", &|n| {
        if n < last.swap(n, Ordering::SeqCst) {
            ok.store(0, Ordering::SeqCst);
        }
        true
    })
    .unwrap();
    assert!(last.load(Ordering::SeqCst) > 300_000 && ok.load(Ordering::SeqCst) == 1);

    let before = v.list().len();
    let r = archive::import_dir_with(&mut v, &src, "again", &|n| n < 100_000);
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert_eq!(v.list().len(), before, "cancelled import must not leave an item");

    // cancel during export leaves nothing behind
    let dest = d.path().join("out");
    let r = archive::export_dir_with(&v, id, &dest, &|n| n < 100_000);
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert!(!dest.exists());
}

#[test]
fn session_open_and_sync_support_cancel_without_leaving_plaintext() {
    let (_d, _p, mut v) = new_vault();
    let big = data(400_000, 7);
    let id = v.put_file("big.bin", &mut &big[..]).unwrap();
    let dir = SecureDir::create().unwrap();
    let r = open_item_with(&dir, &v, id, &|n| n < 100_000);
    assert!(matches!(r, Err(Error::Cancelled)));
    // On macOS the RAM volume holds hidden system entries (.fseventsd, .metadata_never_index):
    // only user-visible leftovers count.
    let visible: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(visible.is_empty(), "partial plaintext removed, found {visible:?}");

    let mut open = open_item_with(&dir, &v, id, &|_| true).unwrap();
    std::fs::write(&open.path, data(500_000, 8)).unwrap();
    let before = v.generation();
    let r = sync_back_with(&mut v, &mut open, &|n| n < 100_000);
    assert!(matches!(r, Err(Error::Cancelled)));
    assert_eq!(v.generation(), before, "cancelled sync changed nothing");
    assert!(sync_back_with(&mut v, &mut open, &|_| true).unwrap());
    assert_eq!(v.list().iter().find(|i| i.id == id).unwrap().size, 500_000);
    assert_eq!(v.info(id).unwrap().kind, ItemKind::File);
}
