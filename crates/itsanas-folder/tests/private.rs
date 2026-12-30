//! The files of private folders and the synced one.

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::Folder;
use itsanas_store::{ChunkerConfig, Store};

struct Node {
    _dir: tempfile::TempDir,
    store: Store,
    folder: Folder,
}

fn node() -> Node {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
        ChunkerConfig::default(),
    )
    .expect("store");
    let folder = Folder::open(dir.path().join("folder")).expect("folder");
    Node {
        _dir: dir,
        store,
        folder,
    }
}

/// Sealed, a private file is of no use on the disk, and gone from it, it would
/// read as deleted. What a version before this one wrote there goes, and the
/// account keeps it. Sabotage: `is_private` always false.
#[test]
fn red_team_a_private_file_is_not_written_into_the_synced_folder() {
    let node = node();
    let id = [1; 16];
    let path = itsanas_store::private::object_path(&id, &id, b"name").unwrap();
    itsanas_store::private::put(&node.store, &path, &b"sealed"[..], None).unwrap();
    node.store.write_file("a.txt", b"a").unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(report.exported, ["a.txt"]);
    assert!(!node.folder.root().join(&path).exists());

    // As a version before wrote it, with its line in the ledger.
    let real = node.folder.root().join(&path);
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, b"sealed").unwrap();
    let as_written = node.store.local_state("a.txt").unwrap().expect("there");
    node.store.set_local_state(&path, &as_written).unwrap();
    for _ in 0..2 {
        let report = node.folder.reconcile(&node.store, false).unwrap();
        assert!(report.removed_from_store.is_empty(), "{report:?}");
        assert!(!node.folder.root().join(&path).exists());
        assert!(node.store.stat(&path).unwrap().is_some(), "deleted");
    }
}
