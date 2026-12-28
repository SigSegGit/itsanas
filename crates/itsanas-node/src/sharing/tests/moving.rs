//! What moves between two accounts, and what waits.

use super::*;
use crate::sharing::notes::{Notes, State};

pub(super) fn state(machine: &Machine, id: ShareId) -> State {
    let notes = Notes::load(&machine.node.home);
    notes.states.get(&id).cloned().unwrap_or_default()
}

fn both() -> (Machine, Machine) {
    (machine(1, 11), machine(2, 21))
}

/// Edits, deletes, renames and what comes back from the trash, both ways; and
/// a session with nothing new writes nothing.
#[test]
fn what_one_account_does_in_the_folder_the_other_has() {
    let (alice, bob) = both();
    alice.write("photos/a.jpg", b"a");
    alice.write("photos/day 1/b.jpg", b"b");
    alice.write("photos/empty", b"");
    alice.write("private.txt", b"secret");
    let (given, taken) = shared(&alice, &bob, true);
    let there = |machine: &Machine| machine.shows(&taken.folder);

    let report = bob.takes_from(&alice);
    assert_eq!((report.files, report.more), (3, false), "{report:?}");
    assert_eq!(there(&bob), alice.shows(FOLDER));
    assert_eq!(there(&bob)["day 1/b.jpg"], "b");
    let quiet = bob.node.store.head_segment().expect("head");
    assert!(!bob.takes_from(&alice).changed() && !alice.takes_from(&bob).changed());
    assert_eq!(bob.node.store.head_segment().expect("head"), quiet);
    assert!(state(&bob, given.id).whole);

    bob.write("Shared/user1/photos/a.jpg", b"a, by bob");
    bob.delete("Shared/user1/photos/day 1/b.jpg");
    assert!(!bob.takes_from(&alice).changed(), "alice is behind");
    let report = alice.takes_from(&bob);
    assert_eq!((report.files, report.deleted), (1, 1), "{report:?}");
    assert_eq!(alice.shows(FOLDER)["a.jpg"], "a, by bob");
    assert!(!alice.shows(FOLDER).contains_key("day 1/b.jpg"));
    let (store, vault) = (&alice.node.store, &alice.node.vault);
    let trash = itsanas_store::deletion::shared(store, vault).expect("trash");
    assert!(trash.contains_key("photos/day 1/b.jpg"), "not in the trash");

    itsanas_store::deletion::restore_shared(store, vault, "photos/day 1/b.jpg").expect("restore");
    itsanas_store::rename_known(store, vault, "photos/a.jpg", "photos/c.jpg").expect("rename");
    let report = bob.takes_from(&alice);
    assert_eq!((report.files, report.deleted, report.bytes), (2, 1, 0));
    assert_eq!(there(&bob), alice.shows(FOLDER));
    assert_eq!(there(&bob)["day 1/b.jpg"], "b");
    assert_eq!(bob.shows("Shared/user1").len(), there(&bob).len());
}

/// Both edited: the two are kept, under the same names on both sides.
#[test]
fn a_file_both_edited_is_two_files_the_same_for_both() {
    let (alice, bob) = both();
    alice.write("photos/a.txt", b"first");
    let (_, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    alice.write("photos/a.txt", b"by alice");
    bob.write("Shared/user1/photos/a.txt", b"by bob");
    for _ in 0..2 {
        bob.takes_from(&alice);
        alice.takes_from(&bob);
    }
    let shown = alice.shows(FOLDER);
    assert_eq!(shown, bob.shows(&taken.folder));
    let mut contents: Vec<&String> = shown.values().collect();
    contents.sort();
    assert_eq!(contents, ["by alice", "by bob"]);
}

/// Sabotage: the side that may only read is taken from.
#[test]
fn red_team_a_folder_given_to_read_takes_nothing_back_and_yields_the_name() {
    let (alice, bob) = both();
    alice.write("photos/a.txt", b"first");
    let (given, taken) = shared(&alice, &bob, false);
    bob.takes_from(&alice);
    bob.write("Shared/user1/photos/a.txt", b"by bob");
    bob.write("Shared/user1/photos/new.txt", b"new");
    alice.write("photos/a.txt", b"second");
    assert!(!alice.takes_from(&bob).changed(), "it was given to read");
    let shown = |id: ShareId| asked(&bob.node, alice.id(), &list(id));
    assert!(
        shown(given.id).is_err(),
        "bob's machine answers all the same"
    );
    bob.takes_from(&alice);
    let here = bob.shows(&taken.folder);
    assert_eq!(here["a.txt"], "second", "the giver's keeps the name");
    assert!(here.values().any(|content| content == "by bob"));
    assert!(!bob.takes_from(&alice).changed(), "again at every session");
    assert_eq!(alice.shows(FOLDER).len(), 1);

    // Let to edit, under a share he accepts anew: what he wrote before goes too.
    alice.stop(given.id);
    bob.takes_from(&alice);
    let id = ShareId::random().expect("random");
    for (side, before) in [(&alice, &given), (&bob, &taken)] {
        side.agree(&Share {
            id,
            may_edit: true,
            ..before.clone()
        });
    }
    bob.takes_from(&alice);
    alice.takes_from(&bob);
    assert_eq!(alice.shows(FOLDER), bob.shows(&taken.folder));
    assert_eq!(alice.shows(FOLDER).len(), 3);
}

pub(super) fn list(id: ShareId) -> Request {
    Request::SharedList {
        share: *id.as_bytes(),
        groups: Vec::new(),
        after: None,
    }
}

/// Nothing is written before it is accepted; a stop on either side is heard by
/// the other and takes nothing back. Sabotage: take from who offers.
#[test]
fn red_team_nothing_moves_before_a_yes_nor_after_a_stop() {
    let (alice, bob) = both();
    alice.write("photos/a.txt", b"a");
    let given = Share {
        id: ShareId::random().expect("random"),
        side: Side::Gives,
        account: bob.id(),
        name: "user2".to_owned(),
        folder: FOLDER.to_owned(),
        may_edit: true,
        stands: true,
    };
    alice.agree(&given);
    let report = bob.takes_from(&alice);
    assert!(!report.changed(), "{report:?}");
    assert!(report.said[0].contains("user1 shares the folder \"photos\""));
    assert!(bob.takes_from(&alice).said.is_empty(), "said every round");
    assert!(!alice.takes_from(&bob).changed());
    assert_eq!(state(&alice, given.id).met, 0, "bob did not accept yet");
    let offer = Notes::load(&bob.node.home).offers[0].clone();
    assert_eq!(
        (offer.share, offer.account, offer.may_edit),
        (given.id, alice.id(), true)
    );

    bob.agree(&Share {
        side: Side::Takes,
        account: alice.id(),
        name: "user1".to_owned(),
        folder: place_for("user1", FOLDER),
        ..given.clone()
    });
    bob.takes_from(&alice);
    assert_eq!(Notes::load(&bob.node.home).offers.len(), 0);
    alice.takes_from(&bob);
    assert!(state(&alice, given.id).met > 0);

    bob.stop(given.id);
    alice.write("photos/b.txt", b"b");
    assert!(!bob.takes_from(&alice).changed());
    let said = alice.takes_from(&bob).said;
    assert!(said[0].contains("stopped sharing"), "{said:?}");
    assert!(!alice.share(given.id).stands);
    assert_eq!(bob.shows(&place_for("user1", FOLDER)).len(), 1);
    assert_eq!(alice.shows(FOLDER).len(), 2);
}

/// THE ATTACK: an account offers a folder under another's name. Sabotage:
/// believe the name it gives.
#[test]
fn red_team_an_offer_under_a_name_that_is_not_its_account_is_not_shown() {
    let (mut mallory, bob) = both();
    "user9".clone_into(&mut mallory.node.config.username);
    let given = Share {
        id: ShareId::random().expect("random"),
        side: Side::Gives,
        account: bob.id(),
        name: "user2".to_owned(),
        folder: FOLDER.to_owned(),
        may_edit: true,
        stands: true,
    };
    mallory.agree(&given);
    assert_eq!(bob.takes_from(&mallory).said.len(), 0);
    assert_eq!(Notes::load(&bob.node.home).offers.len(), 0);
    for (name, folder) in [("user1/..", "photos"), ("user1", "nul"), ("..", "x")] {
        let said = SharedSaid {
            share: [1; 16],
            state: SharedState::Given,
            name: name.to_owned(),
            folder: folder.to_owned(),
            may_edit: true,
        };
        let report = bob.node.take_shared(
            mallory.id(),
            &mut |_: &Request| Ok(Response::SharedOffers(vec![said.clone()])),
            &Limits::now(&|_| Some(mallory.id())),
        );
        assert!(report.said.is_empty(), "{name}/{folder} was offered");
    }
}

/// A folder emptied at once there, by a disk that dropped, empties nothing
/// here before a yes; new files still come. Sabotage: count nothing.
#[test]
fn red_team_many_deletes_at_once_wait_for_a_yes() {
    let (alice, bob) = both();
    for n in 0..30 {
        alice.write(&format!("photos/{n}.jpg"), format!("{n}").as_bytes());
    }
    let (given, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    for n in 0..21 {
        alice.delete(&format!("photos/{n}.jpg"));
    }
    alice.write("photos/new.jpg", b"new");
    for _ in 0..2 {
        let report = bob.takes_from(&alice);
        assert_eq!(report.deleted, 0, "{report:?}");
        assert!(report.said.iter().any(|said| said.contains("21 files")));
    }
    assert_eq!(state(&bob, given.id).deletes, 21);
    assert_eq!(bob.shows(&taken.folder).len(), 31);
    assert!(!alice.takes_from(&bob).changed(), "they are not given back");

    let now = itsanas_store::now_unix();
    crate::sharing::notes::allow_deletes(&bob.node.home, given.id, 21, now).expect("yes");
    assert_eq!(bob.takes_from(&alice).deleted, 21);
    assert_eq!(state(&bob, given.id).deletes, 0);
    assert_eq!(bob.shows(&taken.folder), alice.shows(FOLDER));
}

/// Two files are the whole of it: gone together, they wait too.
#[test]
fn red_team_a_small_folder_moved_away_there_is_not_emptied_here() {
    let (alice, bob) = both();
    alice.write("photos/a", b"a");
    alice.write("photos/b", b"b");
    let (_, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    let (store, vault) = (&alice.node.store, &alice.node.vault);
    itsanas_store::rename_known(store, vault, "photos", "elsewhere").expect("rename");
    assert_eq!(bob.takes_from(&alice).deleted, 0);
    assert_eq!(bob.shows(&taken.folder).len(), 2);
}

/// A side still reading its own log neither takes nor lists: what it read so
/// far says that files deleted since are there. Sabotage: ask it nothing.
#[test]
fn red_team_a_machine_still_reading_its_log_takes_and_gives_nothing() {
    let (alice, bob) = both();
    alice.write("photos/a", b"a");
    let (given, taken) = shared(&alice, &bob, true);
    let reading = |machine: &Machine, at: u64| {
        let sibling = itsanas_crypto::DeviceId::from_bytes([0xCC; 32]);
        machine
            .node
            .store
            .note_reading(&[(sibling, 9)], at)
            .expect("note");
    };
    let now = itsanas_store::now_unix();
    reading(&bob, now);
    assert!(!bob.takes_from(&alice).changed());
    reading(&bob, 0);
    reading(&alice, now);
    let answer = asked(&alice.node, bob.id(), &list(given.id));
    assert!(matches!(answer, Err(NetError::Refused(why)) if why == NOT_READY));
    let report = bob.takes_from(&alice);
    assert!(!report.changed() && report.more, "{report:?}");
    reading(&alice, 0);
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 1);
}

/// A large file goes in pieces, and a cut costs the piece under way: what came
/// is not asked again. Sabotage: begin again at the first piece.
#[test]
fn red_team_a_file_cut_on_its_way_goes_on_from_there() {
    let (alice, bob) = both();
    let film = itsanas_testkit::filler("film", 3 << 16);
    alice.write("photos/film.mp4", &film);
    let cut = alice.node.store.stat("photos/film.mp4").expect("stat");
    let chunks = cut.expect("written").chunks.len();
    let (_, taken) = shared(&alice, &bob, true);
    let mut pieces = 0;
    let mut session = |after: usize| {
        let mut here = 0;
        let report = bob.node.take_shared(
            alice.id(),
            &mut |request: &Request| {
                if matches!(request, Request::SharedRead { .. }) {
                    if here == after {
                        return Err(NetError::Io(std::io::ErrorKind::ConnectionReset.into()));
                    }
                    here += 1;
                    pieces += 1;
                }
                asked(&alice.node, bob.id(), request)
            },
            &Limits::now(&honest),
        );
        (report, pieces)
    };
    let (cut, _) = session(2);
    assert_eq!(cut.files, 0);
    assert!(cut.said[0].contains("not finished"), "{cut:?}");
    let (cut, _) = session(1);
    assert_eq!(cut.files, 0);
    let (done, asked_for) = session(usize::MAX);
    assert_eq!(done.files, 1, "{done:?}");
    assert_eq!(asked_for, chunks, "a piece came twice");
    let path = format!("{}/film.mp4", taken.folder);
    let here = bob.node.store.read_file(&path).expect("read");
    assert!(here.is_some_and(|here| here == film));
    let left = std::fs::read_dir(bob.dir.path().join("shared-parts")).expect("dir");
    assert_eq!(left.count(), 0, "the pieces stay on the disk");
}

/// One session of `bob` with a machine of the other account that answers as
/// `alice`'s, but for what `instead` says of a piece: the path asked for, and
/// how many were asked for before.
fn session(
    bob: &Machine,
    alice: &Machine,
    mut instead: impl FnMut(&str, usize) -> Option<NetError>,
) -> (Report, usize) {
    let mut pieces = 0;
    let report = bob.node.take_shared(
        alice.id(),
        &mut |request: &Request| {
            if let Request::SharedRead { path, .. } = request {
                if let Some(error) = instead(path, pieces) {
                    return Err(error);
                }
                pieces += 1;
            }
            asked(&alice.node, bob.id(), request)
        },
        &Limits::now(&honest),
    );
    (report, pieces)
}

fn refusal(why: &str) -> NetError {
    NetError::Refused(why.to_owned())
}

/// A long film comes from one machine in several sessions, and between two of
/// them another machine of that account answers: one that let its content go,
/// then one that has not heard of it. What came is still here. Sabotage: let go
/// of the pieces at the end of a session.
#[test]
fn red_team_pieces_received_outlast_a_machine_that_lacks_the_file() {
    let (alice, bob) = both();
    let laptop = machine(1, 12);
    alice.write("photos/film.mp4", &itsanas_testkit::filler("film", 3 << 16));
    let film = alice.node.store.stat("photos/film.mp4").expect("stat");
    let chunks = film.expect("written").chunks.len();
    let (given, taken) = shared(&alice, &bob, true);
    laptop.agree(&given);
    let cut = |_: &str, before: usize| {
        let reset = std::io::ErrorKind::ConnectionReset;
        (before == 2).then(|| NetError::Io(reset.into()))
    };
    let (_, first) = session(&bob, &alice, cut);
    assert_eq!(first, 2);
    session(&bob, &alice, |_, _| Some(refusal(NOT_HERE)));
    bob.takes_from(&laptop);
    let (done, rest) = session(&bob, &alice, |_, _| None);
    assert_eq!((done.files, rest), (1, chunks - 2), "a piece came twice");
    assert_eq!(bob.shows(&taken.folder).len(), 1);
}

/// Said of a folder of which a file was on no machine met, "up to date" has the
/// other person delete it. Nor is it said by a machine that has not heard of
/// that file; it is once the file came, or was deleted there. Sabotages: look
/// at the deletes alone; believe the last machine met.
#[test]
fn red_team_a_folder_is_up_to_date_only_once_every_file_came() {
    let (alice, bob) = both();
    let laptop = machine(1, 12);
    let (given, _) = shared(&alice, &bob, true);
    laptop.agree(&given);
    let whole = || state(&bob, given.id).whole;
    alice.write("photos/a.jpg", b"a");
    laptop.syncs_from(&alice);
    for last in ["b.jpg", "c.jpg"] {
        alice.write(&format!("photos/{last}"), last.as_bytes());
        let (report, _) = session(&bob, &alice, |path, _| {
            (path == last).then(|| refusal(NOT_HERE))
        });
        assert!(!whole(), "{last} did not come: {report:?}");
        bob.takes_from(&laptop);
        assert!(!whole(), "{last} is not known to the laptop");
        if last == "b.jpg" {
            bob.takes_from(&alice);
        } else {
            alice.delete("photos/c.jpg");
            bob.takes_from(&alice);
        }
        assert!(whole(), "nothing is left: {last}");
        bob.takes_from(&laptop);
        assert!(whole());
    }
}

/// A round soon is for what can come: not for a file the machine that answers
/// lacks, nor while it reads its own log, nor for one it sends wrong. Sabotage:
/// go on whenever something is left.
#[test]
fn red_team_no_round_is_hurried_while_nothing_can_come() {
    let (alice, bob) = both();
    alice.write("photos/film.mp4", &itsanas_testkit::filler("film", 3 << 16));
    shared(&alice, &bob, true);
    for why in [NOT_HERE, NOT_READY, HOST_STORAGE_FAILING] {
        let (report, _) = session(&bob, &alice, |_, _| Some(refusal(why)));
        assert!(!report.goes_on(), "{why}: {report:?}");
    }
    let wrong = bob.node.take_shared(
        alice.id(),
        &mut |request: &Request| match request {
            Request::SharedRead { .. } => Ok(Response::SharedPiece {
                bytes: vec![0; 4 << 16],
            }),
            request => asked(&alice.node, bob.id(), request),
        },
        &Limits::now(&honest),
    );
    assert!(!wrong.goes_on(), "{wrong:?}");
    let some = Limits {
        bytes: 1,
        ..Limits::now(&honest)
    };
    let cut = bob.node.take_shared(
        alice.id(),
        &mut |request: &Request| asked(&alice.node, bob.id(), request),
        &some,
    );
    assert!(cut.files == 0 && cut.goes_on(), "{cut:?}");
}

/// One file there on a damaged part of a disk stops itself alone, and one that
/// came wrong takes nothing of another away. Sabotages: end the session at the
/// first; let go of every piece of the share.
#[test]
fn red_team_one_bad_file_of_the_other_side_costs_no_other() {
    let (alice, bob) = both();
    alice.write("photos/a.jpg", b"a");
    alice.write("photos/b.jpg", b"b");
    alice.write("photos/film.mp4", &itsanas_testkit::filler("film", 3 << 16));
    let (_, taken) = shared(&alice, &bob, true);
    let (report, _) = session(&bob, &alice, |path, before| match path {
        "a.jpg" => Some(refusal(HOST_STORAGE_FAILING)),
        "film.mp4" if before == 3 => Some(refusal("later")),
        _ => None,
    });
    assert_eq!(report.files, 1, "{report:?}");
    let mut asked_for = Vec::new();
    bob.node.take_shared(
        alice.id(),
        &mut |request: &Request| match request {
            Request::SharedRead { path, .. } if path == "a.jpg" => {
                Ok(Response::SharedPiece { bytes: vec![b'x'] })
            }
            request => {
                if let Request::SharedRead { chunk, .. } = request {
                    asked_for.push(*chunk);
                }
                asked(&alice.node, bob.id(), request)
            }
        },
        &Limits::now(&honest),
    );
    assert_eq!(asked_for.first(), Some(&2), "the film began again");
    assert_eq!(bob.shows(&taken.folder).len(), 2);
}

/// The bytes of one session are bounded, and it says there are more.
#[test]
fn red_team_one_session_does_not_take_a_whole_library() {
    let (alice, bob) = both();
    for n in 0..5 {
        let film = itsanas_testkit::filler(&format!("film {n}"), 1 << 16);
        alice.write(&format!("photos/{n}.mp4"), &film);
    }
    let (_, taken) = shared(&alice, &bob, true);
    let mut sessions = 0;
    loop {
        let report = bob.node.take_shared(
            alice.id(),
            &mut |request: &Request| asked(&alice.node, bob.id(), request),
            &Limits {
                bytes: 3 << 15,
                ..Limits::now(&honest)
            },
        );
        sessions += 1;
        assert!(report.bytes <= 5 << 15, "{report:?}");
        if !report.more {
            break;
        }
        assert!(sessions < 9, "it never ends");
    }
    assert!(sessions >= 3, "{sessions}");
    assert_eq!(bob.shows(&taken.folder).len(), 5);
}

/// No room: nothing of the file is fetched, nothing is deleted for it, and the
/// machine says which file. Sabotage: find out at the last byte.
#[test]
fn red_team_a_file_with_no_room_for_it_is_not_fetched() {
    let (alice, bob) = both();
    alice.write("photos/film.mp4", &itsanas_testkit::filler("film", 1 << 16));
    let (given, taken) = shared(&alice, &bob, true);
    let budget = |allowed| itsanas_store::store::WriteBudget {
        allowed,
        elsewhere: 0,
        local_ceiling: None,
        folder_copy: itsanas_store::store::FolderCopy::None,
    };
    let store = &bob.node.store;
    store.set_write_budget(Some(budget(1 << 15))).expect("set");
    let report = bob.takes_from(&alice);
    assert_eq!((report.files, report.bytes), (0, 0));
    let no_room = state(&bob, given.id).no_room;
    assert_eq!(no_room, Some(("film.mp4".to_owned(), 1 << 16)));
    store.set_write_budget(Some(budget(3 << 16))).expect("set");
    bob.takes_from(&alice);
    assert_eq!(state(&bob, given.id).no_room, None);
    assert_eq!(bob.shows(&taken.folder).len(), 1);
}

/// Each keeps what they have at a stop, so what one deleted while apart is no
/// word to the other when the folder is shared again: every file comes back to
/// who deleted it, and a delete made from then on is one.
#[test]
fn red_team_a_folder_shared_again_does_not_replay_the_deletes_made_apart() {
    let (alice, bob) = both();
    for n in 0..10 {
        alice.write(&format!("photos/{n}"), format!("{n}").as_bytes());
    }
    let (given, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 10);

    alice.stop(given.id);
    bob.takes_from(&alice);
    let there = |n: u32| format!("{}/{n}", taken.folder);
    (0..3).for_each(|n| bob.delete(&there(n)));
    alice.delete("photos/9");
    shared(&alice, &bob, true);
    for _ in 0..3 {
        alice.takes_from(&bob);
        bob.takes_from(&alice);
    }
    assert_eq!(alice.shows(FOLDER).len(), 10, "{:?}", alice.shows(FOLDER));
    assert_eq!(alice.shows(FOLDER), bob.shows(&taken.folder));

    // Of one that came back, and by each side.
    alice.delete("photos/0");
    bob.delete(&there(9));
    for _ in 0..3 {
        bob.takes_from(&alice);
        alice.takes_from(&bob);
    }
    assert_eq!(alice.shows(FOLDER).len(), 8, "{:?}", alice.shows(FOLDER));
    assert_eq!(alice.shows(FOLDER), bob.shows(&taken.folder));
}

/// Audit, 2026-12-23: a delete of a file whose name leaves no place for the
/// trash's own ended the session, at every session: the deletes after it were
/// never made, nor the next folder looked at. Sabotage: `?` on it.
#[test]
fn red_team_a_delete_the_trash_cannot_name_stops_no_other() {
    let (alice, bob) = both();
    let long = format!("a/{}", vec!["x".repeat(200); 4].join("/"));
    let deep = format!("{long}/{}", "y".repeat(120));
    for path in [deep.as_str(), "b"] {
        alice.write(&format!("photos/{path}"), path.as_bytes());
    }
    // Enough beside them that two deletes are not many.
    (0..10).for_each(|n| alice.write(&format!("photos/c{n}"), b"stays"));
    let (_, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 12);
    for path in [deep.as_str(), "b"] {
        itsanas_store::remove_known_many(
            &alice.node.store,
            &alice.node.vault,
            [format!("photos/{path}").as_str()],
        )
        .expect("deleted for good");
    }
    let report = bob.takes_from(&alice);
    assert_eq!(bob.shows(&taken.folder).len(), 11, "{report:?}");
}
