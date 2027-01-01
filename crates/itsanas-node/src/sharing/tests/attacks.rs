//! A machine of another account that wants more than it was given, and one
//! that lies about what it has.

use itsanas_coord::claim::NodeClaim;
use itsanas_net::protocol::shared::MAX_PAST;
use itsanas_net::{PeerService, Pledge};

use super::*;
use crate::owners::{ClaimBook, Verdict};

fn read(id: ShareId, path: &str, content: &[u8]) -> Request {
    Request::SharedRead {
        share: *id.as_bytes(),
        path: path.to_owned(),
        content_hash: *blake3::hash(content).as_bytes(),
        chunk: 0,
    }
}

/// THE ATTACK: Mallory's machine, confirmed, asks Alice's for the folder she
/// gives Bob; and Bob's for what is outside it. Each answer is the same
/// refusal. Sabotages: look the share up without its account; join the path
/// without looking at it; serve a stopped share.
#[test]
fn red_team_only_the_other_side_of_a_share_that_stands_reads_and_only_the_folder() {
    let (alice, bob, mallory) = (machine(1, 11), machine(2, 21), machine(3, 31));
    alice.write("photos/a.jpg", b"a");
    alice.write("diary.txt", b"secret");
    alice.write("photos2/x.jpg", b"other");
    let (given, _) = shared(&alice, &bob, true);
    let refused = |who: &Machine, request: &Request| matches!(asked(&alice.node, who.id(), request), Err(NetError::Refused(why)) if why == NOT_SHARED);
    let list = super::moving::list;
    assert!(asked(&alice.node, bob.id(), &list(given.id)).is_ok());
    assert!(asked(&alice.node, bob.id(), &read(given.id, "a.jpg", b"a")).is_ok());

    for request in [
        list(given.id),
        read(given.id, "a.jpg", b"a"),
        list(ShareId::from_bytes([7; 16])),
    ] {
        assert!(refused(&mallory, &request), "{request:?}");
    }
    let said = asked(&alice.node, mallory.id(), &Request::SharedOffers).expect("answer");
    assert_eq!(said, Response::SharedOffers(Vec::new()), "a share is named");
    assert!(refused(&bob, &list(ShareId::from_bytes([7; 16]))));
    for path in [
        "../diary.txt",
        "../photos2/x.jpg",
        "/diary.txt",
        "a/../../diary.txt",
        "",
        "C:/diary.txt",
    ] {
        assert!(refused(&bob, &read(given.id, path, b"secret")), "{path:?}");
    }
    // The hash of a file outside is no way to it, nor is an earlier content.
    let of = |path, content| asked(&alice.node, bob.id(), &read(given.id, path, content));
    assert!(matches!(of("a.jpg", b"secret"), Err(NetError::Refused(why)) if why == NOT_HERE));
    alice.write("photos/a.jpg", b"b");
    assert!(of("a.jpg", b"a").is_err());
    assert!(of("a.jpg", b"b").is_ok());

    alice.stop(given.id);
    assert!(refused(&bob, &list(given.id)), "stopped a second ago");
    assert!(refused(&bob, &read(given.id, "a.jpg", b"b")));
}

/// THE ATTACK: a device that signs itself a claim, one nobody confirmed, and
/// one withdrawn. Sabotage: ask who presented a claim, not who is confirmed.
#[test]
fn red_team_a_device_unconfirmed_or_withdrawn_is_told_nothing() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/a.jpg", b"a");
    shared(&alice, &bob, true);
    let book = ClaimBook::new();
    let service = PeerService::new(&alice.node.store, &alice.node.vault, Pledge::gigabytes(1))
        .with_owners(&book)
        .with_shares(&alice.node);
    let caller = bob.node.store.device_id();
    let offers = || service.handle(&Request::SharedOffers, caller).expect("ok");
    let nothing = Response::Refused(NOT_SHARED.to_owned());
    assert_eq!(offers(), nothing, "a stranger");
    let claim = NodeClaim {
        owner: bob.id(),
        device: caller,
        pledged_bytes: 0,
        issued_unix: 5,
        revoked: false,
    };
    let bytes = postcard::to_stdvec(&claim.sign(&keys(2))).expect("encode");
    book.take(caller, &bytes, &alice.node.vault).expect("take");
    assert_eq!(offers(), nothing, "nobody confirmed it");
    book.note(caller, Verdict::Live);
    assert!(matches!(offers(), Response::SharedOffers(said) if said.len() == 1));
    book.note(caller, Verdict::Withdrawn);
    assert_eq!(offers(), nothing, "withdrawn, and told all the same");
}

/// Bob withdraws his phone while Alice's machine holds a yes about it: it reads
/// on for minutes at most, for as long as the coordinator can be asked. Out of
/// reach, it is asked once in those minutes and the yes lasts its time.
/// Sabotage: hold to the yes.
#[test]
fn red_team_a_yes_about_a_device_is_asked_again_before_it_reads_on() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/a.jpg", b"a");
    let (given, _) = shared(&alice, &bob, true);
    let caller = bob.node.store.device_id();
    let claim = NodeClaim {
        owner: bob.id(),
        device: caller,
        pledged_bytes: 0,
        issued_unix: 5,
        revoked: false,
    };
    let bytes = postcard::to_stdvec(&claim.sign(&keys(2))).expect("encode");
    let after = |says: Verdict| {
        let times = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&times);
        let book = ClaimBook::new().asking(
            alice.id(),
            Box::new(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
                0 => Verdict::Live,
                _ => says,
            }),
        );
        book.take(caller, &bytes, &alice.node.vault).expect("take");
        let service = PeerService::new(&alice.node.store, &alice.node.vault, Pledge::gigabytes(1))
            .with_owners(&book)
            .with_shares(&alice.node);
        let reads = || {
            let answer = service
                .handle(&super::moving::list(given.id), caller)
                .expect("ok");
            matches!(answer, Response::SharedList { .. })
        };
        assert!(reads() && times.load(Ordering::SeqCst) == 1, "a fresh yes");
        let old = std::time::Instant::now()
            .checked_sub(crate::owners::SHARED_STANDING_FOR)
            .expect("a clock older than minutes");
        book.note_at(caller, Verdict::Live, old);
        (reads(), reads(), times.load(Ordering::SeqCst))
    };
    assert_eq!(after(Verdict::Withdrawn), (false, false, 2));
    assert_eq!(after(Verdict::NoAnswer), (true, true, 2));
}

type Lie = Box<dyn FnMut(&mut Vec<u8>)>;

/// THE ATTACK: other bytes than the content said, more of them, pieces that
/// never end, a list that goes round. Nothing is written of it, the session
/// ends, and an honest one after it finishes. Sabotages: write what comes;
/// ask on without looking at what came.
#[test]
fn red_team_a_peer_that_lies_about_a_file_gets_none_of_it_written() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    let film = itsanas_testkit::filler("film", 1 << 16);
    alice.write("photos/film.mp4", &film);
    let (_, taken) = shared(&alice, &bob, true);
    let path = format!("{}/film.mp4", taken.folder);
    let lies: [Lie; 4] = [
        Box::new(|bytes| bytes[0] ^= 1),
        Box::new(|bytes| bytes.push(0)),
        Box::new(Vec::clear),
        Box::new(|bytes| bytes.extend(vec![7; 2 << 16])),
    ];
    for (at, mut change) in lies.into_iter().enumerate() {
        let mut asked_for = 0;
        let report = bob.node.take_shared(
            alice.id(),
            &mut |request: &Request| {
                let mut answer = asked(&alice.node, bob.id(), request)?;
                if let Response::SharedPiece { bytes } = &mut answer {
                    asked_for += 1;
                    change(bytes);
                }
                Ok(answer)
            },
            &Limits::now(&honest),
        );
        assert_eq!(report.files, 0, "lie {at}: {report:?}");
        assert!(asked_for < 40, "lie {at} was asked on");
        let kept = report.bytes;
        assert!(kept <= film.len() as u64, "lie {at}: {kept} bytes kept");
        assert!(bob.node.store.stat(&path).expect("stat").is_none());
    }
    let mut pages = 0;
    let mut first = None;
    let report = bob.node.take_shared(
        alice.id(),
        &mut |request: &Request| {
            let answer = asked(&alice.node, bob.id(), request)?;
            let Response::SharedList { rows, live, .. } = answer else {
                return Ok(answer);
            };
            pages += 1;
            let rows = first.get_or_insert(rows).clone();
            let more = true;
            Ok(Response::SharedList { rows, more, live })
        },
        &Limits::now(&honest),
    );
    assert!(pages == 2 && report.files == 0, "{pages} pages");
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 1, "no honest session after");
}

/// THE ATTACK: rows whose path leaves the folder, or writes the account's own
/// files: its rules, its trash, its shares. Sabotage: join and write.
#[test]
fn red_team_a_row_whose_path_is_not_in_the_folder_writes_nothing() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/a", b"a");
    let (given, taken) = shared(&alice, &bob, true);
    let before = bob.node.store.list().expect("list");
    for path in [
        "../../../diary.txt",
        "..",
        "/x",
        ".itsanas/../../../../.itsanas/account/direct.apply.1.0.0",
        "nul",
        "a\\b",
        "invoice\u{202E}fdp.exe",
    ] {
        let report = bob.node.take_shared(
            alice.id(),
            &mut |request: &Request| {
                let mut answer = asked(&alice.node, bob.id(), request)?;
                if let Response::SharedList { rows, .. } = &mut answer {
                    path.clone_into(&mut rows[0].path);
                }
                Ok(answer)
            },
            &Limits::now(&honest),
        );
        assert_eq!(report.files, 0, "{path:?}: {report:?}");
        assert_eq!(bob.node.store.list().expect("list"), before, "{path:?}");
    }
    let notes = notes::Notes::load(&bob.node.home);
    assert_eq!(notes.states[&given.id].unheld, 1, "and nothing says so");
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 1);
}

/// A past as long as is told is still one a peer reads.
#[test]
fn what_is_told_of_an_often_edited_file_is_bounded() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    for n in 0..MAX_PAST + 20 {
        alice.write("photos/a", n.to_string().as_bytes());
    }
    let (given, taken) = shared(&alice, &bob, true);
    let answer = asked(&alice.node, bob.id(), &super::moving::list(given.id));
    let Ok(Response::SharedList { rows, .. }) = answer else {
        panic!("no list")
    };
    assert_eq!(rows[0].past.len(), MAX_PAST);
    assert!(rows[0].is_acceptable());
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder)["a"], (MAX_PAST + 19).to_string());
}
