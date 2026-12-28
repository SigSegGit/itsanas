use itsanas_net::{PeerServer, Pledge};

use super::*;
use crate::testing::{PASSPHRASE, noise, serving_pledged};

/// A node with `files` of its account, and a host recorded as holding every
/// piece of them, which serves those `held` says; `body` is given both.
fn with_a_host(
    files: &[(&str, usize)],
    held: impl Fn(&str) -> bool,
    body: impl FnOnce(&Node, &Targets, DeviceId),
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let make = |name: &str| {
        let made = Node::create(&dir.path().join(name), PASSPHRASE, name);
        made.expect("node").0
    };
    let (node, host) = (make("here"), make("host"));
    let device = host.store.device_id();
    for (path, size) in files {
        let entry = node.store.write_file(path, &noise(*size)).expect("write");
        for chunk in &entry.chunks {
            let sealed = node
                .store
                .blobs()
                .get(chunk)
                .expect("read")
                .expect("sealed");
            if held(path) {
                let kept = host.vault.put_chunk(node.store.owner(), chunk, &sealed);
                kept.expect("hold");
            }
        }
        let recorded = node.store.record_holders(&entry.chunks, &device);
        recorded.expect("record");
    }
    node.store.flush_segment().expect("flush");
    let server = PeerServer::bind("127.0.0.1:0").expect("bind");
    serving_pledged(&server, &host, Pledge::bytes(1 << 40), |at| {
        body(&node, &vec![(at.to_string(), Some(device))], device);
    });
}

fn made(node: &Node, at: &Targets) -> Proof {
    prove_from(node, &[7; 32], &[&|| at.clone()], &|| false).expect("proof")
}

/// Every file drawn comes back from the other machine alone: this one's own
/// pieces are deleted first, which changes nothing. Sabotage: count only what
/// this machine has too.
#[test]
fn red_team_a_proof_reads_the_others_and_never_this_machine() {
    with_a_host(
        &[("a.txt", 300), ("b.bin", 200_000), ("c.txt", 9)],
        |_| true,
        |node, at, _| {
            for (_, entry) in node.store.entries().expect("entries") {
                for chunk in &entry.chunks {
                    node.store.blobs().remove(chunk).expect("removed here");
                }
            }
            let proof = made(node, at);
            assert_eq!(
                (proof.whole, proof.gone, proof.away),
                (3, 0, 0),
                "{proof:?}"
            );
            assert_eq!((proof.machines, proof.bytes), (1, 200_309));
            proof.keep(&node.home);
            assert_eq!(Proof::last(&node.home), proof);
            assert!(!is_due(&node.home, proof.at + EVERY - 1));
            assert!(is_due(&node.home, proof.at + EVERY));
        },
    );
}

/// A machine recorded as holding a file it does not give any more is found
/// out: the file is counted, and the record goes, so that the copy is made
/// again. The file it does give is not touched. Sabotage: keep the records in
/// [`ask`].
#[test]
fn red_team_a_copy_that_is_not_given_back_is_said_and_no_longer_counted() {
    with_a_host(
        &[("kept.txt", 400), ("lost.txt", 500)],
        |path| path == "kept.txt",
        |node, at, host| {
            let proof = made(node, at);
            assert_eq!((proof.whole, proof.gone), (1, 1), "{proof:?}");
            assert_eq!(proof.names, ["lost.txt"]);
            let counted = |path: &str| {
                let entry = node.store.stat(path).expect("stat").expect("a file");
                let holders = node
                    .store
                    .remote_holders(&entry.chunks[0])
                    .expect("holders");
                holders.iter().any(|one| one.device == host)
            };
            assert!(counted("kept.txt"), "a copy given back is not counted");
            assert!(
                !counted("lost.txt"),
                "a copy not given back is still counted"
            );
            let written = std::fs::read_to_string({
                proof.keep(&node.home);
                node.home.join(FILE)
            });
            assert!(
                !written.expect("kept").contains("lost.txt"),
                "a file is named on disk"
            );
        },
    );
}

/// A piece the other machine holds spoiled is no copy, and it does not become
/// one again because that machine goes on saying it holds it; one it lost is
/// sent again at once. Sabotages: `note_released` is not called; nothing is
/// sent again.
#[test]
fn red_team_a_spoiled_copy_never_counts_again_on_the_word_of_its_machine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = |name: &str| dir.path().join(name);
    let (node, words) = Node::create(&home("here"), PASSPHRASE, "camille").expect("create");
    let host = Node::restore(&home("host"), PASSPHRASE, "camille", &words.0).expect("restore");
    let peer = host.store.device_id();
    let owner = node.store.owner();
    let piece = |path: &str, size: usize| {
        let entry = node.store.write_file(path, &noise(size)).expect("write");
        node.store
            .record_holders(&entry.chunks, &peer)
            .expect("record");
        entry.chunks[0]
    };
    let (spoiled, lost) = (piece("spoiled", 500), piece("lost", 700));
    let kept = host.vault.put_chunk(owner, &spoiled, &[7; 540]);
    kept.expect("hold");
    node.store.flush_segment().expect("flush");
    let server = PeerServer::bind("127.0.0.1:0").expect("bind");
    serving_pledged(&server, &host, Pledge::bytes(1 << 40), |at| {
        let proof = made(&node, &vec![(at.to_string(), Some(peer))]);
        assert_eq!(proof.gone, 2, "{proof:?}");
    });
    let counted = |chunk: &ChunkId| {
        let holders = node.store.remote_holders(chunk).expect("holders");
        holders.iter().any(|one| one.device == peer)
    };
    assert!(counted(&lost), "a piece it lost was not sent again");
    assert!(!counted(&spoiled));
    // What a round does when the two sides' summaries agree.
    node.store
        .record_holders(&[spoiled, lost], &peer)
        .expect("record");
    assert!(!counted(&spoiled), "counted again on its word");
}

/// A host that is off proves nothing, for or against: nothing is said lost, no
/// record goes, and the last proof stays the one shown. Sabotage: count a file
/// whose machine did not answer as gone.
#[test]
fn red_team_a_machine_that_is_off_loses_nothing_in_a_proof() {
    with_a_host(
        &[("a.txt", 300)],
        |_| true,
        |node, at, host| {
            made(node, at).keep(&node.home);
            let before = Proof::last(&node.home);
            let nobody = vec![("127.0.0.1:1".to_owned(), Some(host))];
            let mut proof = made(node, &nobody);
            assert_eq!(
                (proof.away, proof.gone, proof.whole),
                (1, 0, 0),
                "{proof:?}"
            );
            proof.tried += 10;
            proof.keep(&node.home);
            let after = Proof::last(&node.home);
            assert_eq!((after.at, after.whole), (before.at, 1));
            assert_eq!(after.tried, proof.tried);
            let entry = node.store.stat("a.txt").expect("stat").expect("a file");
            assert_eq!(
                node.store
                    .remote_holders(&entry.chunks[0])
                    .expect("holders")
                    .len(),
                1
            );
        },
    );
}

/// A file whose log entry waits is counted as on no other machine yet, whoever
/// gives its pieces: a machine made from the 24 words would not know of it.
/// Sabotage: count the pieces alone.
#[test]
fn red_team_a_file_no_sealed_log_names_is_not_proved_to_come_back() {
    with_a_host(
        &[("a.txt", 300)],
        |_| true,
        |node, at, _| {
            assert_eq!(made(node, at).whole, 1);
            node.store.hold_log();
            // The same content, so the host has all of it.
            let same = node.store.read_file("a.txt").expect("read").expect("whole");
            node.store.write_file("b.txt", &same).expect("write");
            assert!(node.store.flush_segment().expect("flush").is_none());
            let proof = made(node, at);
            assert_eq!((proof.whole, proof.waiting), (1, 1), "{proof:?}");
        },
    );
}
