//! A log longer than one page: what a machine wrote after its 256th segment
//! arrives, whichever way the segments came, and a chain passed over for now
//! is not marked as applied.

use super::*;

/// One more than a page and then some.
const EDITS: usize = 300;

/// A machine that sealed each of [`EDITS`] files in a segment of its own.
fn long_writer(seed: u8) -> Node {
    let writer = node(&alice(), seed);
    for edit in 0..EDITS {
        writer
            .store
            .write_file(&format!("{edit:03}.txt"), format!("edit {edit}").as_bytes())
            .expect("write");
        writer.store.flush_segment().expect("flush");
    }
    writer
}

/// The three replays read the first 256 segments of a sibling's chain, for
/// ever, and marked the chain's real end as applied: nothing an active machine
/// wrote after a few weeks reached the others. Sabotage: give
/// `segments_for` 256 in `unapplied`, or in `fetch_only_noting`.
#[test]
fn red_team_edits_past_the_first_page_of_a_log_are_pulled_and_opened() {
    let laptop = long_writer(0x81);
    let desktop = node(&alice(), 0x82);
    for _ in 0..3 {
        pull_all(&desktop, &laptop);
    }
    assert_eq!(desktop.store.list().expect("list").len(), EDITS);

    // Listed only, then one file asked for by name: the last one.
    let phone = node(&alice(), 0x83);
    for _ in 0..2 {
        pull_listing(&phone, &laptop);
    }
    let last = format!("{:03}.txt", EDITS - 1);
    let wanted = itsanas_store::chunks_for(&phone.store, &phone.vault, &last)
        .expect("listing")
        .expect("the newest file of a long log is not listed")
        .into_iter()
        .collect();
    with_server(&laptop, Pledge { bytes: 1 << 30 }, |address| {
        let mut client =
            PeerClient::connect(address, &phone.device, phone.store.owner(), None).expect("dial");
        session::fetch_only(&phone.store, &phone.vault, &mut client, &wanted).expect("get");
    });
    assert_eq!(phone.store.list().expect("list"), vec![last]);
}

/// A machine restored from nothing read 256 segments of each log a session, and
/// had the files deleted later in its folder meanwhile. One session brings the
/// whole of two logs, and what one machine wrote and the other deleted is
/// nowhere. Sabotage: one page a chain.
#[test]
fn red_team_one_session_restores_the_whole_of_long_logs() {
    let laptop = long_writer(0xA1);
    let pi = node(&alice(), 0xA2);
    pull_all(&pi, &laptop);
    for edit in 0..EDITS - 5 {
        let path = format!("{edit:03}.txt");
        pi.store.remove_file(&path).expect("remove");
        pi.store.flush_segment().expect("flush");
    }
    pull_all(&laptop, &pi);
    let left = laptop.store.list().expect("list");
    assert_eq!(left.len(), 5);

    let restored = node(&alice(), 0xA3);
    pull_all(&restored, &pi);
    assert_eq!(restored.store.list().expect("list"), left);
    let trace = restored.store.tombstone("000.txt").expect("read");
    assert!(trace.is_some(), "the delete was not read");
}

/// The same through the vault, on a machine that only ever answers: what was
/// pushed to it. Sabotage: have `outstanding` forget which files were left out.
#[test]
fn red_team_edits_past_the_first_page_of_a_log_are_drained() {
    let laptop = long_writer(0x84);
    let pi = node(&alice(), 0x85);
    with_server(&pi, Pledge { bytes: 1 << 30 }, |address| {
        let mut client =
            PeerClient::connect(address, &laptop.device, laptop.store.owner(), None).expect("dial");
        session::push(&laptop.store, &mut client).expect("push");
    });
    // A file left out is not one applied: it comes once it is wanted again.
    let left = ["000.txt".to_owned()].into();
    session::drain_vault_without(&pi.store, &pi.vault, &left).expect("drain");
    assert_eq!(pi.store.list().expect("list").len(), EDITS - 1);
    for _ in 0..2 {
        session::drain_vault(&pi.store, &pi.vault).expect("drain");
    }
    assert_eq!(pi.store.list().expect("list").len(), EDITS);
}

/// The marker says a chain needs no further look, so it is moved for no chain
/// that was passed over: one whose device was not on the roster yet is applied
/// by the round after it is admitted. And a file let go of is only in the logs
/// from then on: its release empties the markers, even when it falls between
/// a replay and its mark. Sabotage: drop the `may_apply_chain_of` test in
/// `unapplied`; the emptying in `release_file`; or the count of releases.
#[test]
fn red_team_a_chain_passed_over_or_a_file_let_go_is_not_marked_applied() {
    let laptop = node(&alice(), 0x86);
    laptop.store.write_file("a.txt", b"a").expect("write");
    laptop.store.flush_segment().expect("flush");
    let pi = node(&alice(), 0x87);
    let other = DeviceKeys::from_seed(&SecretBytes::new([0x88; 32])).device_id();
    pi.store.admit_member(&other, false).expect("roster");

    pull_all(&pi, &laptop);
    assert_eq!(pi.store.stat("a.txt").expect("stat"), None);
    pi.store
        .admit_member(&laptop.store.device_id(), false)
        .expect("roster");
    pull_all(&pi, &laptop);
    assert_eq!(pi.store.list().expect("list"), vec!["a.txt"]);
    let none = std::collections::BTreeSet::new();
    let unapplied = || pi.store.unapplied(&pi.vault, &none).expect("unapplied");
    let outstanding = || unapplied().chains.len();
    assert_eq!(outstanding(), 0, "replayed at every round");

    let chunks = pi.store.stat("a.txt").unwrap().unwrap().chunks;
    for seed in [0x89, 0x8A] {
        let host = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        pi.store.record_holders(&chunks, &host).expect("record");
        let owned = itsanas_testkit::of_its_own_account(host);
        pi.store.note_owners(&owned).expect("owned");
        pi.store.note_audit(&host, true).expect("audit");
    }
    let let_go = pi.store.release("a.txt", itsanas_store::now_unix());
    assert!(matches!(let_go, Ok(itsanas_store::Release::Gone(_))));
    assert_ne!(outstanding(), 0);
    pull_all(&pi, &laptop);
    assert_eq!(pi.store.list().expect("list"), vec!["a.txt"]);

    // A mark made from a replay the release overlapped changes nothing.
    laptop.store.write_file("b.txt", b"b").expect("write");
    laptop.store.flush_segment().expect("flush");
    pull_listing(&pi, &laptop);
    let before = unapplied();
    assert_eq!(before.chains, [(laptop.store.device_id(), 2)]);
    pi.store
        .release("a.txt", itsanas_store::now_unix())
        .expect("release");
    pi.store
        .note_applied(&before, &std::collections::BTreeSet::new())
        .expect("mark");
    assert_ne!(outstanding(), 0);
}

/// A file freed here is left out of every replay: the markers never moved
/// again, and each round with each peer read the account's whole history.
/// Sabotage: mark nothing when a file was left out.
#[test]
fn red_team_a_file_freed_here_does_not_have_the_log_replayed_at_every_round() {
    let laptop = node(&alice(), 0x8B);
    for name in ["film.mov", "notes.txt"] {
        laptop
            .store
            .write_file(name, name.as_bytes())
            .expect("write");
    }
    laptop.store.flush_segment().expect("flush");
    let pi = node(&alice(), 0x8C);
    itsanas_store::freed::add(pi.store.root(), "film.mov").expect("free");
    pull_all(&pi, &laptop);
    assert_eq!(pi.store.list().expect("list"), ["notes.txt"]);
    let again = session::drain_vault(&pi.store, &pi.vault).expect("drain");
    assert_eq!((again.already_known, again.left_out), (0, 0), "{again:?}");

    // Kept here again, it comes with the next pull.
    itsanas_store::freed::take_out(pi.store.root(), "film.mov").expect("keep");
    pull_all(&pi, &laptop);
    assert_eq!(pi.store.list().expect("list").len(), 2);
}

/// THE ATTACK: a chain that opens, but for one segment near its end, whose body
/// is sealed under another account's key. Read one segment at a time, what came
/// before is known by then: nothing of it is applied, as nothing was when it was
/// checked whole first, and the other machine's log is. Sabotage: keep what was
/// read of a chain refused.
#[test]
fn red_team_a_chain_that_fails_near_its_end_leaves_nothing_of_its_start() {
    use itsanas_store::{LogEntry, Operation, SegmentEnvelope, VersionVector};
    let (pi, honest, sibling) = (
        node(&alice(), 0x70),
        node(&alice(), 0x71),
        node(&alice(), 0x72),
    );
    let mut last = None;
    for (from, name) in [(&honest, "a.txt"), (&sibling, "b.txt"), (&sibling, "c.txt")] {
        let member = from.store.device_id();
        pi.store.admit_member(&member, false).expect("roster");
        from.store.write_file(name, b"").expect("write");
        let segment = from.store.flush_segment().expect("flush").expect("one");
        assert!(pi.vault.put_segment(&segment).expect("kept"));
        last = Some(segment);
    }
    let mut last = last.expect("three");
    let stranger = MasterSecret::from_bytes([0x73; 32]);
    for sealed_by in [&stranger, &alice()] {
        let segment = SegmentEnvelope::create(
            UserKeys::derive(sealed_by).oplog_root(),
            pi.store.owner(),
            &DeviceKeys::from_seed(&SecretBytes::new([0x72; 32])),
            Some(last.segment_id),
            vec![LogEntry {
                sequence: last.last_sequence + 1,
                recorded_unix: 0,
                operation: Operation::Remove {
                    path: "a.txt".to_owned(),
                    version: VersionVector::default(),
                },
            }],
        );
        last = segment.expect("segment");
        assert!(pi.vault.put_segment(&last).expect("kept"));
    }
    for _ in 0..2 {
        let report = session::drain_vault(&pi.store, &pi.vault).expect("drain");
        assert_eq!(report.refused_devices, [sibling.store.device_id()]);
        assert_eq!(pi.store.list().expect("list"), ["a.txt"]);
    }
}

/// Any device key can push a chain under this account's name, up to the pledge.
/// One off the roster was read into memory whole at every round, only to be
/// passed over. Sabotage: read every chain the vault holds.
#[test]
fn red_team_a_strangers_chain_is_not_read_to_be_passed_over() {
    let laptop = node(&alice(), 0x8D);
    laptop.store.write_file("a.txt", b"a").expect("write");
    laptop.store.flush_segment().expect("flush");
    let stranger = node(&alice(), 0x8E);
    stranger.store.write_file("b.txt", b"b").expect("write");
    let forged = stranger.store.flush_segment().expect("flush").expect("one");
    let pi = node(&alice(), 0x8F);
    let member = laptop.store.device_id();
    pi.store.admit_member(&member, false).expect("roster");
    pi.vault.put_segment(&forged).expect("kept");
    pull_listing(&pi, &laptop);

    let none = std::collections::BTreeSet::new();
    let found = pi.store.unapplied(&pi.vault, &none).expect("unapplied");
    let read: Vec<_> = found.chains.iter().map(|(device, _)| *device).collect();
    assert_eq!((read, found.unrostered), (vec![member], 1));
    let drained = session::drain_vault(&pi.store, &pi.vault).expect("drain");
    assert_eq!(drained.unrostered_chains, 1, "passed over and not said");
}

/// What a sibling's log of one-file segments costs: a listing, the same listing
/// with nothing changed, and a round's replay, twice. Prints seconds; peak
/// memory is read from outside, phase by phase. 2,000 segments where a runner's
/// disk may be slow; the ROADMAP's figures are for 20,000
/// (`ITSANAS_MEASURE_SEGMENTS`). Run it with
/// `cargo test --release -p itsanas-net --test two_nodes measure_ -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check: ROADMAP, M11"]
fn measure_a_log_of_one_file_segments() {
    use itsanas_store::{FileEntry, LogEntry, Operation, SegmentEnvelope, VersionVector};
    let pi = node(&alice(), 0x91);
    let keys = UserKeys::derive(&alice());
    let laptop = DeviceKeys::from_seed(&SecretBytes::new([0x92; 32]));
    let count: u64 = std::env::var("ITSANAS_MEASURE_SEGMENTS")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(2_000);
    let mut previous = None;
    let mut left = std::collections::BTreeSet::new();
    for sequence in 1..=count {
        let path = format!("Photos/2026/IMG_{sequence:05}.jpg");
        let hash = *blake3::hash(path.as_bytes()).as_bytes();
        let entry = FileEntry {
            size: 4 << 20,
            modified_unix: 1_700_000_000 + sequence,
            content_hash: hash,
            chunks: vec![ChunkId::from_bytes(hash); 48],
            version: VersionVector::default().advanced(laptop.device_id(), sequence),
            author: laptop.device_id(),
        };
        left.insert(path.clone());
        let written = LogEntry {
            sequence,
            recorded_unix: 1_700_000_000 + sequence,
            operation: Operation::Upsert { path, entry },
        };
        let segment = SegmentEnvelope::create(
            keys.oplog_root(),
            keys.user_id(),
            &laptop,
            previous,
            vec![written],
        )
        .expect("segment");
        previous = Some(segment.segment_id);
        pi.vault.put_segment(&segment).expect("put");
    }
    let phase = |name: &str, run: &dyn Fn()| {
        println!("PHASE {name}");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let began = std::time::Instant::now();
        run();
        println!("DONE {name} {:.3} s", began.elapsed().as_secs_f64());
    };
    for name in ["listing", "listing again"] {
        phase(name, &|| {
            let listing = itsanas_store::catalogue(&pi.store, &pi.vault).expect("listing");
            assert_eq!(listing.files.len() as u64, count);
        });
    }
    for name in ["replay", "replay again"] {
        phase(name, &|| {
            session::drain_vault_without(&pi.store, &pi.vault, &left).expect("drain");
        });
    }
}
