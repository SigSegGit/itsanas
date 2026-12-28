//! The secret of an invitation, shown to machines of the account that made it
//! by accounts that have it, that guess it, and that come too late.

use itsanas_coord::claim::NodeClaim;
use itsanas_net::{PeerService, Pledge};
use itsanas_store::promises::{self, Promise};
use itsanas_store::rooms::{self, Given, Rooms};

use super::*;
use crate::owners::{ClaimBook, Verdict};

const GB: u64 = 1_000_000_000;
const SECRET: [u8; 32] = [9; 32];

fn promise(on: &Machine, secret: [u8; 32], until: u64) -> Promise {
    let promise = Promise {
        code: promises::code_of(&secret),
        bytes: 200 * GB,
        until,
        made: 5,
        word: "my sister".to_owned(),
        uses: Vec::new(),
        over: false,
    };
    promises::offer(&on.node.store, &on.node.vault, &promise).expect("offer");
    promise
}

fn shows(to: &Machine, who: &Machine, secret: [u8; 32]) -> bool {
    let request = Request::Invited {
        secret,
        name: name_of(who.account),
    };
    match asked(&to.node, who.id(), &request) {
        Ok(Response::Stored { accepted }) => accepted,
        other => panic!("another answer than yes or no: {other:?}"),
    }
}

fn given(on: &Machine) -> Vec<(UserId, u64)> {
    let rooms = Rooms::read(&on.node.store, &on.node.vault).expect("rooms");
    rooms.giving().map(|room| (room.to, room.bytes)).collect()
}

/// THE ATTACK: a message forwarded to a group. The first account has the
/// room, as often as it asks; the next, one that comes after the end, one that
/// shows what was taken back and one that guesses are all told no and nothing
/// else. Sabotages: do not look at whether it is used; at its end; at whether
/// it was taken back.
#[test]
fn red_team_an_invitation_gives_its_room_once_and_says_no_the_same_way_to_all() {
    let (alice, bob, carol) = (machine(1, 11), machine(2, 21), machine(3, 31));
    promise(&alice, SECRET, u64::MAX);
    assert!(shows(&alice, &bob, SECRET), "the first is refused");
    assert!(
        shows(&alice, &bob, SECRET),
        "an answer lost on its way loses the room"
    );
    assert!(
        !shows(&alice, &carol, SECRET),
        "one invitation gave room twice"
    );
    assert_eq!(given(&alice), [(bob.id(), 200 * GB)]);

    promise(&alice, [1; 32], 1);
    assert!(!shows(&alice, &carol, [1; 32]), "past its end");
    let back = promise(&alice, [2; 32], u64::MAX);
    promises::end(&alice.node.store, &back).expect("end");
    assert!(!shows(&alice, &carol, [2; 32]), "taken back");
    assert!(!shows(&alice, &carol, [3; 32]), "guessed");
    assert_eq!(given(&alice), [(bob.id(), 200 * GB)]);
}

/// The room of somebody who joined is ended by its name: the invitation gives
/// it back no more, and what was let in stays let in. Sabotage: end what was
/// given by name alone.
#[test]
fn red_team_room_ended_is_not_given_again_by_the_invitation_that_gave_it() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    promise(&alice, SECRET, u64::MAX);
    assert!(shows(&alice, &bob, SECRET));
    let ended = Given {
        to: bob.id(),
        name: "bob".to_owned(),
        bytes: 0,
        until: None,
        price: 0,
        most: 200 * GB,
    };
    rooms::give(&alice.node.store, &alice.node.vault, &ended).expect("give");
    assert_eq!(given(&alice), []);
    assert!(
        !shows(&alice, &bob, SECRET),
        "the same message gives it again"
    );
    assert_eq!(given(&alice), []);
    let rooms = Rooms::read(&alice.node.store, &alice.node.vault).expect("rooms");
    assert_eq!(rooms.given[0].most, 200 * GB);
}

/// Two accounts show one secret to two machines of the inviter that do not
/// see each other. Once these met, one account has the room on both, and it is
/// the same. Sabotage: let each machine keep the one it met.
#[test]
fn red_team_two_accounts_that_use_one_invitation_apart_end_with_one_of_them_everywhere() {
    let (first, second) = (machine(1, 11), machine(1, 12));
    let (bob, carol) = (machine(2, 21), machine(3, 31));
    promise(&first, SECRET, u64::MAX);
    second.syncs_from(&first);
    assert!(shows(&first, &bob, SECRET));
    assert!(shows(&second, &carol, SECRET), "it cannot know");
    first.syncs_from(&second);
    second.syncs_from(&first);
    assert_eq!(given(&first).len(), 1, "both have it, or neither");
    assert_eq!(
        given(&first),
        given(&second),
        "each machine gives it to another"
    );
    let has = given(&first)[0].0;
    for who in [&bob, &carol] {
        assert_eq!(shows(&first, who, SECRET), who.id() == has);
        assert_eq!(shows(&second, who, SECRET), who.id() == has);
    }
}

/// An account that shows one wrong secret after another is not looked at any
/// more, even with the right one, and nobody else is kept waiting by it.
/// Sabotage: count nothing.
#[test]
fn red_team_guessing_at_an_invitation_stops_being_looked_at() {
    let (alice, bob, mallory) = (machine(1, 11), machine(2, 21), machine(3, 31));
    promise(&alice, SECRET, u64::MAX);
    for guess in 100..110 {
        assert!(!shows(&alice, &mallory, [guess; 32]));
    }
    assert!(!shows(&alice, &mallory, SECRET), "guessing has no end");
    assert!(shows(&alice, &bob, SECRET), "one account shuts out another");
}

/// THE ATTACK: a device that says it is of Bob's account, which nobody
/// confirmed, shows a secret it read over his shoulder: it is told what a
/// stranger is, and the room still waits for him. Sabotage: ask who presented a
/// claim, not who is confirmed.
#[test]
fn red_team_a_device_nobody_confirmed_uses_no_invitation() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    promise(&alice, SECRET, u64::MAX);
    let book = ClaimBook::new();
    let service = PeerService::new(&alice.node.store, &alice.node.vault, Pledge::gigabytes(1))
        .with_owners(&book)
        .with_shares(&alice.node);
    let caller = bob.node.store.device_id();
    let claim = NodeClaim {
        owner: bob.id(),
        device: caller,
        pledged_bytes: 0,
        issued_unix: 5,
        revoked: false,
    };
    let bytes = postcard::to_stdvec(&claim.sign(&keys(2))).expect("encode");
    book.take(caller, &bytes, &alice.node.vault).expect("take");
    let request = Request::Invited {
        secret: SECRET,
        name: "bob".to_owned(),
    };
    let shows = || service.handle(&request, caller).expect("ok");
    assert_eq!(shows(), Response::Refused(NOT_SHARED.to_owned()));
    assert_eq!(given(&alice), []);
    book.note(caller, Verdict::Live);
    assert_eq!(shows(), Response::Stored { accepted: true });
    assert_eq!(given(&alice), [(bob.id(), 200 * GB)]);
}

/// Who joined is said by the name the coordinator knows, or by the code of the
/// account when it cannot be asked. Sabotage: take the name shown at its word.
#[test]
fn somebody_whose_name_is_not_confirmed_is_shown_by_their_code() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    promise(&alice, SECRET, u64::MAX);
    assert!(shows(&alice, &bob, SECRET));
    let read = promises::read(&alice.node.store, &alice.node.vault).expect("read");
    assert_eq!(read[0].joined().expect("used").name, bob.id().short());
    assert_eq!(crate::invited::joined(&alice.node), [bob.id().short()]);
    assert!(crate::invited::joined(&alice.node).is_empty(), "said twice");
}
