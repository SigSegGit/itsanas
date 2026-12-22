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

/// The same through the vault, on a machine that only ever answers: what was
/// pushed to it. Sabotage: mark a replay that left a file out.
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
    let unapplied = || pi.store.unapplied(&pi.vault).expect("unapplied");
    let outstanding = || unapplied().segments.len();
    assert_eq!(outstanding(), 0, "replayed at every round");

    let chunks = pi.store.stat("a.txt").unwrap().unwrap().chunks;
    for seed in [0x89, 0x8A] {
        let host = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        pi.store.record_holders(&chunks, &host).expect("record");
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
    assert_eq!(before.segments.len(), 2);
    pi.store
        .release("a.txt", itsanas_store::now_unix())
        .expect("release");
    pi.store
        .note_applied(&before, &std::collections::BTreeSet::new())
        .expect("mark");
    assert_ne!(outstanding(), 0);
}
