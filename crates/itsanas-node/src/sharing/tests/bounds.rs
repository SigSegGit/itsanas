//! What the other account cannot widen, and what one session does at most.

use std::cell::Cell;

use super::*;
use crate::sharing::notes::{Notes, allow_deletes};
use crate::sharing::tests::moving::{list, state};

/// THE ATTACK: Bob takes Alice's folder to read, and puts a file of his own in
/// it. Alice's side then says he may edit, which would let her read it. His yes
/// was to less: nothing is read. His machine saying that he may write writes
/// nothing in hers either. Sabotages: follow her; take from whoever is read.
#[test]
fn red_team_a_giver_cannot_widen_what_was_accepted() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/a", b"a");
    let (given, taken) = shared(&alice, &bob, false);
    bob.takes_from(&alice);
    bob.write(&format!("{}/diary", taken.folder), b"mine");
    let widened = Share {
        may_edit: true,
        ..given.clone()
    };
    alice.agree(&widened);
    bob.takes_from(&alice);
    assert!(!bob.share(given.id).may_edit);
    assert!(asked(&bob.node, alice.id(), &list(given.id)).is_err());

    // Nor does he write in hers by saying that he may.
    bob.agree(&Share {
        may_edit: true,
        ..taken
    });
    assert!(asked(&bob.node, alice.id(), &list(given.id)).is_ok());
    alice.agree(&given);
    assert!(!alice.takes_from(&bob).changed(), "it was given to read");
    assert_eq!(alice.shows(FOLDER).len(), 1);

    // Less is followed.
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/a", b"a");
    let (given, _) = shared(&alice, &bob, true);
    alice.agree(&Share {
        may_edit: false,
        ..given.clone()
    });
    bob.takes_from(&alice);
    assert!(!bob.share(given.id).may_edit);
}

fn offer(share: u8, name: &str, may_edit: bool) -> SharedSaid {
    SharedSaid {
        share: [share; 16],
        state: SharedState::Given,
        name: name.to_owned(),
        folder: "trip".to_owned(),
        may_edit,
    }
}

/// THE ATTACK: an account offers a folder under its own name, then the same one
/// under Bob's friend's; or two hundred under as many names, each a question to
/// the coordinator while nobody else can take anything. Sabotages: look each
/// name up; forget the no; take what a known offer says next.
#[test]
fn red_team_an_offer_keeps_its_name_and_a_session_looks_up_one() {
    let bob = machine(2, 21);
    let looked = Cell::new(0);
    let named = |name: &str| {
        looked.set(looked.get() + 1);
        honest(name)
    };
    let hear = |said: Vec<SharedSaid>, limits: &Limits<'_>| {
        let mut ask = |_: &Request| Ok(Response::SharedOffers(said.clone()));
        bob.node.take_shared(id_of(1), &mut ask, limits);
        Notes::load(&bob.node.home).offers
    };
    let limits = Limits::now(&named);
    let offers = hear(
        vec![
            offer(1, "user1", false),
            offer(1, "user3", true),
            offer(2, "user3", true),
        ],
        &limits,
    );
    assert_eq!(offers.len(), 1, "{offers:?}");
    assert_eq!(
        (offers[0].name.as_str(), offers[0].may_edit),
        ("user1", false)
    );
    let offers = hear(vec![offer(1, "user3", true)], &limits);
    assert_eq!(
        (offers[0].name.as_str(), offers[0].may_edit),
        ("user1", false)
    );
    assert_eq!(looked.get(), 1);

    let many = |from: u8| {
        (0..200)
            .map(|n| offer(from.wrapping_add(n), &format!("user{}", 50 + n), true))
            .collect::<Vec<_>>()
    };
    let over = Limits {
        until: Instant::now(),
        ..Limits::now(&named)
    };
    hear(many(3), &over);
    assert_eq!(looked.get(), 1, "looked up once its time was over");
    for _ in 0..3 {
        assert_eq!(hear(many(3), &limits).len(), 1);
    }
    assert_eq!(looked.get(), 2, "looked up again and again");
}

/// An offer another machine of the account told it of, withdrawn since: the first
/// that hears so takes it out for all. THE ATTACK: an account says that the offer
/// of another one ended. Sabotages: leave it; take it out on anybody's word.
#[test]
fn red_team_an_offer_withdrawn_goes_for_every_machine_and_only_by_who_made_it() {
    let bob = machine(2, 21);
    let (store, vault) = (&bob.node.store, &bob.node.vault);
    let told = Share {
        id: ShareId::from_bytes([1; 16]),
        side: Side::Takes,
        account: id_of(1),
        name: "user1".to_owned(),
        folder: "trip".to_owned(),
        may_edit: false,
        stands: true,
    };
    sharing::tell_offered(store, vault, told.id, Some(&told)).expect("tell");
    let ended = SharedSaid {
        state: SharedState::Ended,
        ..offer(1, "user1", false)
    };
    let left_after = |account: UserId| {
        let mut ask = |_: &Request| Ok(Response::SharedOffers(vec![ended.clone()]));
        bob.node
            .take_shared(account, &mut ask, &Limits::now(&honest));
        sharing::offered(store, vault).expect("offered").len()
    };
    assert_eq!(left_after(id_of(3)), 1, "ended by another account");
    assert_eq!(left_after(id_of(1)), 0, "it stays for the other machines");
}

/// More deletes than one session takes files: all are counted before one goes,
/// and a yes is for the number shown. Sabotages: count those of one session;
/// let through more than were shown.
#[test]
fn red_team_deletes_are_judged_by_how_many_they_all_are() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    for n in 0..40 {
        alice.write(&format!("photos/{n}"), format!("{n}").as_bytes());
    }
    let (given, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    for n in 0..30 {
        alice.delete(&format!("photos/{n}"));
    }
    let session = || {
        let few = Limits {
            files: 10,
            ..Limits::now(&honest)
        };
        let mut ask = |request: &Request| asked(&alice.node, bob.id(), request);
        bob.node.take_shared(alice.id(), &mut ask, &few).deleted
    };
    assert_eq!(session(), 0);
    assert_eq!(state(&bob, given.id).deletes, 30);
    let now = itsanas_store::now_unix();
    allow_deletes(&bob.node.home, given.id, 30, now).expect("yes");
    alice.delete("photos/30");
    assert_eq!(session(), 0, "one more than was shown");
    assert_eq!(state(&bob, given.id).deletes, 31);
    allow_deletes(&bob.node.home, given.id, 31, now).expect("yes");
    assert_eq!(session(), 31);
    assert_eq!(bob.shows(&taken.folder).len(), 9);
}

/// A list whose end was not reached in time may hold any number of deletes:
/// none is done. Sabotage: do those that were read.
#[test]
fn red_team_no_delete_before_the_whole_list_was_read() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    for name in ["a", "b", "c"] {
        alice.write(&format!("photos/{name}"), name.as_bytes());
    }
    let (_, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    alice.delete("photos/a");
    let limits = Limits {
        until: Instant::now() + Duration::from_secs(4),
        ..Limits::now(&honest)
    };
    let mut ask = |request: &Request| {
        let mut answer = asked(&alice.node, bob.id(), request)?;
        if let Response::SharedList { more, .. } = &mut answer {
            std::thread::sleep(Duration::from_millis(2100));
            *more = true;
        }
        Ok(answer)
    };
    let report = bob.node.take_shared(alice.id(), &mut ask, &limits);
    assert!(report.deleted == 0 && report.more, "{report:?}");
    assert_eq!(bob.takes_from(&alice).deleted, 1);
    assert_eq!(bob.shows(&taken.folder).len(), 2);
}
