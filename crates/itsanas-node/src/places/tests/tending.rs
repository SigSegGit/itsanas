//! One machine of the account looked after from another
//! (`places/tending.rs`).

use super::*;
use crate::config::Tended as Choice;
use crate::places::tending::{Answered, Change, Outcome, Stands, Tended, WISH_LIFE, Wish};

const GB: u64 = 1 << 30;

fn stands(allows: bool, offer: u64) -> Stands {
    Stands {
        allows,
        offer,
        paused_until: None,
    }
}

const fn offers(bytes: u64) -> Change {
    Change {
        offer: Some(bytes),
        pause: None,
    }
}

/// A laptop, and a NAS (`phone`) that lets the others look after it, which
/// the laptop heard.
fn nas() -> Machines {
    let mut m = machines();
    m.phone.config.tended = Choice::Allowed;
    assert!(m.phone.say_stands(stands(true, GB), None).expect("say"));
    assert!(exchange(&m.laptop, &m.phone));
    m
}

fn wish(m: &Machines, change: Change) -> bool {
    m.laptop
        .wish(&m.phone.store.device_id(), change, *NOW)
        .expect("wish")
}

fn answer(node: &Node, wish: &Wish, stands: Stands) {
    let answered = Answered {
        asker: wish.asker,
        made_unix: wish.made_unix,
        outcome: Outcome::Done,
    };
    assert!(node.say_stands(stands, Some(answered)).expect("answer"));
}

#[test]
fn a_wish_reaches_the_machine_and_its_answer_comes_back() {
    let m = nas();
    assert!(wish(&m, offers(2 * GB)));
    // Another one before the first is heard adds to it.
    assert!(wish(
        &m,
        Change {
            offer: None,
            pause: Some(60)
        }
    ));
    assert!(exchange(&m.laptop, &m.phone));
    let heard = m.phone.wish_here(*NOW).expect("read").expect("a wish");
    assert_eq!(heard.asker, m.laptop.store.device_id());
    assert_eq!(
        (heard.change.offer, heard.change.pause),
        (Some(2 * GB), Some(60))
    );
    answer(&m.phone, &heard, stands(true, 2 * GB));
    assert_eq!(m.phone.wish_here(*NOW).expect("read"), None, "obeyed twice");
    assert!(exchange(&m.laptop, &m.phone));
    assert!(
        m.laptop.wishes(*NOW).expect("read").is_empty(),
        "it waits still"
    );
    let (said, last) = m.laptop.machines_tended().expect("read")[&m.phone.store.device_id()];
    assert_eq!(said.offer, 2 * GB);
    assert_eq!(last.expect("an answer").outcome, Outcome::Done);
}

/// THE ATTACK: a machine that lets nobody look after it is told to offer
/// everything or to stop; one that let them and no longer does is told so by
/// whoever still holds a wish. Sabotage: answer a wish whatever the choice.
#[test]
fn red_team_a_machine_obeys_only_where_a_person_let_the_others() {
    let mut m = machines();
    assert!(!m.phone.say_stands(stands(false, GB), None).expect("say"));
    assert!(exchange(&m.laptop, &m.phone));
    assert!(!wish(&m, offers(0)), "asked of a machine that said nothing");

    m.phone.config.tended = Choice::Allowed;
    assert!(m.phone.say_stands(stands(true, GB), None).expect("say"));
    assert!(exchange(&m.laptop, &m.phone));
    assert!(wish(&m, offers(0)));
    assert!(exchange(&m.laptop, &m.phone));
    assert!(m.phone.wish_here(*NOW).expect("read").is_some());
    // The person takes it back: at once here, before anything is said.
    m.phone.config.tended = Choice::Refused;
    assert_eq!(m.phone.wish_here(*NOW).expect("read"), None);
    assert!(m.phone.say_stands(stands(false, GB), None).expect("say"));
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(m.laptop.wishes(*NOW).expect("read"), []);
    assert!(!wish(&m, offers(0)), "asked after it was refused");
    // Let again later, what was wished before is not done.
    m.phone.config.tended = Choice::Allowed;
    assert!(m.phone.say_stands(stands(true, GB), None).expect("say"));
    assert_eq!(m.phone.wish_here(*NOW).expect("read"), None, "an old wish");
}

/// THE ATTACK: a machine of another account, a copy of the keys never
/// admitted, and a machine since withdrawn each ask the NAS to offer nothing.
/// Sabotage: take a wish whoever it is from.
#[test]
fn red_team_a_strangers_wish_is_neither_obeyed_nor_passed_on() {
    let dir = tempfile::tempdir().expect("tempdir");
    let m = nas();
    let asked = m.phone.store.device_id();
    let phrase = m.laptop.user.master().to_recovery_phrase().expect("phrase");
    let unlisted =
        Node::restore(&dir.path().join("unlisted"), PASS, "camille", &phrase).expect("restore");
    let by = |node: &Node, asker| {
        node.seal_said(&Wish {
            asker,
            asked,
            made_unix: *NOW,
            change: offers(0),
        })
        .expect("seal")
    };
    let rows = [
        by(&m.stranger, m.stranger.store.device_id()),
        by(&unlisted, unlisted.store.device_id()),
        // In the name of the laptop, by one that is not it.
        by(&unlisted, m.laptop.store.device_id()),
    ];
    for holder in [&m.laptop, &m.phone] {
        holder.take_places(&rows).expect("take");
        assert_eq!(holder.wishes(*NOW).expect("read"), []);
        let given = holder.place_rows().expect("rows");
        assert!(
            given
                .iter()
                .all(|row| holder.open_said::<Wish>(row).is_none())
        );
    }
    // One that was of the account when it asked, and is withdrawn since.
    let other = m.laptop.store.device_id();
    assert!(m.laptop.say_stands(stands(true, GB), None).expect("say"));
    let asks = m
        .phone
        .seal_said(&Wish {
            asker: asked,
            asked: other,
            made_unix: *NOW,
            change: offers(0),
        })
        .expect("seal");
    m.laptop
        .take_places(std::slice::from_ref(&asks))
        .expect("take");
    assert_eq!(
        m.laptop.wishes(*NOW).expect("read").len(),
        1,
        "no wish to withdraw"
    );
    withdraw(&m);
    assert!(
        m.laptop.wishes(*NOW).expect("read").is_empty(),
        "a withdrawn machine's"
    );
}

/// THE ATTACK: a wish already answered comes again from a machine that was
/// away, after the person chose otherwise; and one dated in a year shuts out
/// the honest ones. Sabotage: forget the date of the last answer.
#[test]
fn red_team_a_wish_is_obeyed_once_and_none_from_the_future() {
    let m = nas();
    assert!(wish(&m, offers(2 * GB)));
    let old = m.laptop.place_rows().expect("rows");
    assert!(exchange(&m.laptop, &m.phone));
    let heard = m.phone.wish_here(*NOW).expect("read").expect("a wish");
    answer(&m.phone, &heard, stands(true, 2 * GB));
    m.phone.take_places(&old).expect("take");
    assert_eq!(m.phone.wish_here(*NOW).expect("read"), None, "obeyed again");
    // The same laptop wishes again in the same second: heard all the same.
    assert!(exchange(&m.laptop, &m.phone));
    assert!(wish(&m, offers(3 * GB)));
    assert!(exchange(&m.laptop, &m.phone));
    let heard = m.phone.wish_here(*NOW).expect("read").expect("the second");
    assert_eq!(heard.change.offer, Some(3 * GB));
    assert_eq!(
        m.phone.wish_here(*NOW + WISH_LIFE + 60).expect("read"),
        None,
        "a wish held for ever"
    );
    let ahead = m
        .laptop
        .seal_said(&Wish {
            made_unix: *NOW + 365 * 86_400,
            ..heard
        })
        .expect("seal");
    m.phone.take_places(&[ahead]).expect("take");
    let kept = m
        .phone
        .wish_here(*NOW)
        .expect("read")
        .expect("still the honest one");
    assert_eq!(kept.made_unix, heard.made_unix);
}

/// A NAS whose clock is an hour ahead answered: what is wished next would be
/// dropped by everybody, and is refused rather than said to wait. Sabotage:
/// keep it all the same.
#[test]
fn a_wish_nobody_would_hold_is_refused_at_once() {
    let m = nas();
    assert!(wish(&m, offers(2 * GB)));
    let mut heard = m.laptop.wishes(*NOW).expect("read")[0];
    heard.made_unix = *NOW + 3600;
    answer(&m.phone, &heard, stands(true, GB));
    assert!(exchange(&m.laptop, &m.phone));
    assert!(!wish(&m, offers(3 * GB)), "said to wait, and dropped");
}

/// Another machine's word about the NAS is not the NAS's.
#[test]
fn red_team_nobody_says_how_another_machine_stands() {
    let m = nas();
    let forged = m
        .laptop
        .seal_said(&Tended {
            device: m.phone.store.device_id(),
            seq: 99,
            stands: stands(true, 0),
            answered: None,
        })
        .expect("seal");
    m.laptop.take_places(&[forged]).expect("take");
    let (said, _) = m.laptop.machines_tended().expect("read")[&m.phone.store.device_id()];
    assert_eq!(said.offer, GB);
}
