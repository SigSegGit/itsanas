//! The operation log, versions and tombstones: every write announced once,
//! the chain linked, and deletes that supersede what they deleted.

use itsanas_crypto::{MasterSecret, UserKeys};
use itsanas_store::{CausalOrder, FileEntry, Operation, SEGMENT_FILL, validate_chain};
use itsanas_testkit as testkit;

use crate::store_for;

// ---------------------------------------------------------------------------
// The operation log
// ---------------------------------------------------------------------------

#[test]
fn every_write_is_announced_in_the_log_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let alice = testkit::alice();
    let store = store_for(&alice.master, dir.path());

    for file in &alice.files {
        store.write_file(file.path, &file.content).unwrap();
    }
    store.remove_file(alice.files[0].path).unwrap();

    let segment = store.flush_segment().unwrap().expect("pending writes");
    let body = segment
        .open(UserKeys::derive(&alice.master).oplog_root())
        .unwrap();

    let upserts = body
        .entries
        .iter()
        .filter(|e| matches!(e.operation, Operation::Upsert { .. }))
        .count();
    let removes = body
        .entries
        .iter()
        .filter(|e| matches!(e.operation, Operation::Remove { .. }))
        .count();

    assert_eq!(upserts, alice.files.len(), "wrong number of upserts logged");
    assert_eq!(removes, 1, "the delete was not logged");

    let sequences: Vec<u64> = body.entries.iter().map(|e| e.sequence).collect();
    let mut expected: Vec<u64> = (1..=sequences.len() as u64).collect();
    expected.sort_unstable();
    assert_eq!(sequences, expected, "sequence numbers are not dense from 1");

    // A second flush has nothing left to do.
    assert!(
        store.flush_segment().unwrap().is_none(),
        "entries were re-emitted, so a peer would replay them twice"
    );
}

#[test]
fn the_segment_chain_links_up_across_many_flushes() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([26; 32]), dir.path());

    for round in 0..5 {
        store
            .write_file(
                &format!("file-{round}.txt"),
                format!("body {round}").as_bytes(),
            )
            .unwrap();
        store.flush_segment().unwrap().expect("one pending write");
    }

    let chain = store.segments().unwrap();
    assert_eq!(chain.len(), 5);
    validate_chain(&chain).expect("the chain this store built must validate");

    assert_eq!(
        chain[0].previous, None,
        "the first segment has a predecessor"
    );
    for pair in chain.windows(2) {
        assert_eq!(
            pair[1].previous,
            Some(pair[0].segment_id),
            "the chain is broken between two consecutive segments"
        );
        assert!(
            pair[1].first_sequence > pair[0].last_sequence,
            "sequence numbers overlap between segments"
        );
    }
}

#[test]
fn unsealed_writes_survive_a_restart_and_are_announced_afterwards() {
    // Simulates a power cut between a write and the next flush. The entry must
    // not be lost, or the peer never learns the file exists.
    let dir = tempfile::tempdir().unwrap();
    let master = MasterSecret::from_bytes([27; 32]);

    {
        let store = store_for(&master, dir.path());
        store
            .write_file("unannounced.txt", b"written but not flushed")
            .unwrap();
        assert_eq!(store.stats().unwrap().unsealed_entries, 1);
        // Dropped without flushing.
    }

    let store = store_for(&master, dir.path());
    assert_eq!(
        store.stats().unwrap().unsealed_entries,
        1,
        "a pending log entry was lost across a restart"
    );

    let segment = store.flush_segment().unwrap().expect("the pending entry");
    let body = segment
        .open(UserKeys::derive(&master).oplog_root())
        .unwrap();
    assert_eq!(body.entries.len(), 1);
    assert_eq!(body.entries[0].operation.path(), "unannounced.txt");
}

// ---------------------------------------------------------------------------
// Versions and tombstones
// ---------------------------------------------------------------------------

#[test]
fn each_write_advances_this_devices_component_of_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([40; 32]), dir.path());
    let device = store.device_id();

    let first = store.write_file("a.txt", b"one").unwrap();
    let second = store.write_file("a.txt", b"two").unwrap();

    assert!(
        second.version.get(&device) > first.version.get(&device),
        "a second write did not advance the version, so peers cannot tell \
         which of the two is newer"
    );
    assert_eq!(
        first.version.compare(&second.version),
        CausalOrder::Before,
        "consecutive writes on one device must be causally ordered, never \
         concurrent"
    );
}

#[test]
fn writes_to_different_paths_do_not_make_each_other_look_concurrent() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([41; 32]), dir.path());

    let a = store.write_file("a.txt", b"first").unwrap();
    let b = store.write_file("b.txt", b"second").unwrap();

    // b was written with full knowledge of a, on the same device.
    assert_eq!(a.version.compare(&b.version), CausalOrder::Before);
}

#[test]
fn deleting_leaves_a_tombstone_that_supersedes_the_deleted_version() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([42; 32]), dir.path());

    let entry = store.write_file("doomed.txt", b"content").unwrap();
    assert!(store.remove_file("doomed.txt").unwrap());

    let tombstone = store.tombstone("doomed.txt").unwrap().expect(
        "a delete must leave a tombstone, or an offline device \
                 resurrects the file when it returns",
    );

    assert_eq!(
        entry.version.compare(&tombstone.version),
        CausalOrder::Before,
        "the tombstone does not dominate the version it deleted, so the delete \
         would look concurrent with its own target"
    );
    assert_eq!(store.read_file("doomed.txt").unwrap(), None);
    assert_eq!(store.list().unwrap(), Vec::<String>::new());
}

#[test]
fn recreating_a_deleted_file_supersedes_the_tombstone() {
    // Otherwise the re-creation looks concurrent with its own delete, and the
    // file materialises as a conflict pair against a file that no longer exists.
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([43; 32]), dir.path());

    store.write_file("phoenix.txt", b"first life").unwrap();
    store.remove_file("phoenix.txt").unwrap();
    let tombstone = store.tombstone("phoenix.txt").unwrap().unwrap();

    let reborn = store.write_file("phoenix.txt", b"second life").unwrap();

    assert_eq!(
        tombstone.version.compare(&reborn.version),
        CausalOrder::Before,
        "re-creating a deleted file did not build on the tombstone's version"
    );
    assert_eq!(
        store.tombstone("phoenix.txt").unwrap(),
        None,
        "the tombstone survived the re-creation; the path is now both present \
         and deleted"
    );
    assert_eq!(
        store.read_file("phoenix.txt").unwrap().unwrap(),
        b"second life"
    );
}

#[test]
fn removing_a_file_that_is_not_there_reports_false_and_logs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([44; 32]), dir.path());

    assert!(!store.remove_file("never-existed.txt").unwrap());
    assert_eq!(store.stats().unwrap().unsealed_entries, 0);
    assert_eq!(store.tombstone("never-existed.txt").unwrap(), None);
}

/// A first folder of some sixteen gigabytes was sealed into one segment no
/// frame could carry, and the chain waited behind it for ever. Sabotage: seal
/// everything pending at once.
#[test]
fn red_team_a_large_batch_is_sealed_in_segments_a_frame_can_carry() {
    let dir = tempfile::tempdir().unwrap();
    let master = MasterSecret::from_bytes([27; 32]);
    let store = store_for(&master, dir.path());
    let small = store.write_file("small.txt", b"one chunk").unwrap();
    let film = FileEntry {
        chunks: vec![small.chunks[0]; 50_000],
        ..small
    };
    for index in 0..7 {
        store
            .republish(&format!("films/{index}.mkv"), &film)
            .unwrap();
    }
    let last = store.flush_segment().unwrap().expect("pending writes");

    let chain = store.segments().unwrap();
    assert!(chain.len() > 1, "eleven megabytes of log in one segment");
    for segment in &chain {
        assert!(
            segment.sealed_body.len() <= SEGMENT_FILL + 64 * 1024,
            "a segment of {} bytes",
            segment.sealed_body.len()
        );
    }
    validate_chain(&chain).unwrap();
    assert_eq!(store.head_segment().unwrap(), Some(last.segment_id));
    assert_eq!(store.chain_length().unwrap(), chain.len() as u64);
    let sequences: Vec<u64> = chain
        .iter()
        .flat_map(|segment| store.open_segment(segment).unwrap().entries)
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(sequences, (1..=8).collect::<Vec<_>>(), "an entry was lost");
    assert!(store.flush_segment().unwrap().is_none(), "sealed twice");
}

/// The page, the folder pass and a phone's buttons all seal on the same store.
/// Two flushes that read the same pending entries used to seal them twice, and
/// every other machine then refused this device's chain for good.
#[test]
fn red_team_flushes_at_the_same_moment_seal_each_entry_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_for(&MasterSecret::from_bytes([28; 32]), dir.path());
    let together = std::sync::Barrier::new(4);

    let refused: usize = std::thread::scope(|scope| {
        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let (store, together) = (&store, &together);
                scope.spawn(move || {
                    let flushes = (0..12).map(|turn| {
                        let path = format!("{writer}/{turn}.txt");
                        let written = store.write_file(&path, b"x").is_ok();
                        // Every thread comes here every turn, or the others
                        // would wait for one that gave up.
                        together.wait();
                        written && store.flush_segment().is_ok()
                    });
                    flushes.filter(|done| !done).count()
                })
            })
            .collect();
        writers.into_iter().map(|one| one.join().unwrap()).sum()
    });
    assert_eq!(refused, 0, "a write or a flush was refused");

    let segments = store.segments().unwrap();
    validate_chain(&segments).unwrap();
    let entries: usize = segments
        .iter()
        .map(|segment| store.open_segment(segment).unwrap().entries.len())
        .sum();
    assert_eq!(entries, 4 * 12, "an entry was sealed twice or never");
}

/// A store whose identity another disk also uses writes nothing: not a
/// rename, not an older version brought back, not a protected file, not a
/// delete of a file it only lists. Each of these changed the index and the
/// pending log first and only then failed to seal, so the file showed under
/// two names for good. Sabotage: take `writing` instead of `turn` in `place`,
/// `bring_back`, `republish` or `remove_unheld`.
#[test]
fn red_team_a_store_with_a_twin_changes_nothing_at_all() {
    use itsanas_crypto::{DeviceKeys, SecretBytes};
    use itsanas_store::{ChunkerConfig, Store, StoreError, Tombstone, Vault, deletion};

    let dir = tempfile::tempdir().unwrap();
    let master = MasterSecret::from_bytes([0x2C; 32]);
    let open = |name: &str, seed: u8| {
        Store::open_for_testing(
            dir.path().join(name),
            UserKeys::derive(&master),
            DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
            ChunkerConfig::default(),
        )
        .unwrap()
    };
    let store = open("one", 1);
    let vault = Vault::open(dir.path().join("vault")).unwrap();
    store.write_file("a.txt", b"first").unwrap();
    store.write_file("a.txt", b"second").unwrap();
    let kept = store.write_file("kept.txt", b"kept").unwrap();
    store.flush_segment().unwrap();

    // Listed from a sibling's log, and not here.
    let sibling = open("sibling", 2);
    sibling.write_file("listed.txt", b"there").unwrap();
    vault
        .put_segment(&sibling.flush_segment().unwrap().unwrap())
        .unwrap();

    // Deleted outright by that sibling, and protected here.
    let version = kept.version.advanced(sibling.device_id(), 9);
    let gone = Operation::Remove {
        path: "kept.txt".to_owned(),
        version: version.clone(),
    };
    deletion::protect(&store, &sibling.device_id(), &gone, 1_000).unwrap();
    let tombstone = Tombstone {
        version,
        removed_unix: 1_000,
        author: sibling.device_id(),
    };
    assert!(
        store
            .adopt_tombstone("kept.txt", &kept.version, &tombstone)
            .unwrap()
    );

    let twin = open("two", 1);
    twin.write_file("b.txt", b"elsewhere").unwrap();
    store
        .note_twin(&twin.flush_segment().unwrap().unwrap())
        .unwrap();
    let older = itsanas_store::versions(&store, &vault, "a.txt").unwrap();
    let older = older.iter().find(|version| !version.current).unwrap().id();

    let refused = [
        itsanas_store::rename_known(&store, &vault, "a.txt", "c.txt").map(|_| ()),
        itsanas_store::bring_back_version(&store, &vault, "a.txt", &older).map(|_| ()),
        deletion::restore_protected(&store, "kept.txt").map(|_| ()),
        itsanas_store::remove_known(&store, &vault, "listed.txt").map(|_| ()),
    ];
    for (at, answer) in refused.iter().enumerate() {
        assert!(
            matches!(answer, Err(StoreError::Twin(_))),
            "{at}: {answer:?}"
        );
    }
    assert_eq!(store.list().unwrap(), vec!["a.txt"]);
    assert_eq!(store.read_file("a.txt").unwrap().unwrap(), b"second");
    assert_eq!(store.stats().unwrap().unsealed_entries, 0);
}
