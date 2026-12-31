//! A limited machine and the files of private folders.

use super::*;

/// Nobody lists a private file to a limit: neither kept nor let go of, it left
/// the log unapplied and every round read the whole of it again, for ever; and
/// one opened once stayed. Lifted, the limit brings it back, and lets go of none.
/// Sabotage: leave `here_and_elsewhere` out of `choose_here`; or treat a machine
/// without a limit as one that has one.
#[test]
fn red_team_a_private_file_does_not_keep_a_limited_phone_asking() {
    let master = MasterSecret::from_bytes([0x5D; 32]);
    let big = machine(&master, 82);
    let small = machine(&master, 83);
    let id = [1; 16];
    let path = itsanas_store::private::object_path(&id, &id, b"name").expect("path");
    let sealed = vec![7u8; 100 * 1024];
    itsanas_store::private::put(&big.store, &path, &sealed[..], None).expect("put");
    big.store.write_file("a.txt", b"a").expect("write");
    big.store.flush_segment().expect("flush");
    sync(&small, &big, &tight());
    drain(&small, &tight());
    assert!(small.store.stat(&path).expect("read").is_none(), "fetched");
    let left = std::iter::once(path.clone()).collect();
    assert!(small.store.is_applied(&small.vault, &left).expect("read"));
    let known = itsanas_store::private::objects(&small.store, &small.vault, &id);
    assert_eq!(known.expect("listed").len(), 1, "it cannot be asked for");

    // Opened there, it goes again once others are proved to have it.
    let wanted = std::iter::once(path.clone()).collect();
    let chunks = itsanas_store::chunks_for_all(&small.store, &small.vault, &wanted);
    let chunks = chunks.expect("chunks");
    with_server(&big, |address| {
        let owner = small.store.owner();
        let mut client = PeerClient::connect(address, &small.device, owner, None).expect("connect");
        itsanas_net::session::fetch_only(&small.store, &small.vault, &mut client, &chunks)
            .expect("fetch");
    });
    assert!(small.store.stat(&path).expect("read").is_some());
    note_a_second_holder(&small, &big);
    let report = sync(&small, &big, &tight());
    assert_eq!(
        report.released, 1,
        "a private file seen once stays for ever"
    );
    assert!(small.store.stat(&path).expect("read").is_none());

    // A file freed by hand has every round choose, on a machine that keeps all.
    let all = Keeping::everything();
    small.store.write_file("b.txt", b"freed").expect("write");
    small.store.flush_segment().expect("flush");
    sync(&small, &big, &all);
    drain(&small, &all);
    itsanas_store::freed::add(small.store.root(), "b.txt").expect("freed");
    note_a_second_holder(&small, &big);
    let report = sync(&small, &big, &all);
    assert_eq!(report.released, 1, "the freed one alone");
    drain(&small, &all);
    assert!(
        small.store.stat(&path).expect("read").is_some(),
        "let go of"
    );
}
