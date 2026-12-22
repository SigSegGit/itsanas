//! What a person calls the machines of the account (`places/names.rs`).

use super::*;
use crate::places::names::{MAX_NAME, Named, clean};

fn withdraw(from: &Node, gone: &Node) {
    let mut claim: SignedClaim = postcard::from_bytes(&gone.claim_bytes(*NOW)).expect("claim");
    claim.claim.revoked = true;
    let gone = postcard::to_stdvec(&claim.claim.sign(&from.user)).expect("encode");
    from.admit_roster(&[gone]).expect("withdraw");
}

/// A phone named on the laptop is called so everywhere, the last name given
/// wins whoever gave it, and none brings back the start of the id. Sabotage:
/// leave the names out of the rows a machine gives.
#[test]
fn a_machine_named_on_one_is_called_so_on_all() {
    let m = machines();
    let phone = m.phone.store.device_id();
    assert_eq!(m.phone.machine_name(&phone), phone.short());
    assert!(
        m.laptop
            .name_machine(&phone, " Mon  t\u{e9}l\u{e9}phone ")
            .expect("name")
    );
    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(m.phone.machine_name(&phone), "Mon t\u{e9}l\u{e9}phone");

    assert!(m.phone.name_machine(&phone, "Xiaomi").expect("name"));
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(m.laptop.machine_name(&phone), "Xiaomi");

    assert!(m.laptop.name_machine(&phone, "").expect("name"));
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(m.phone.machine_name(&phone), phone.short());
    assert!(m.phone.machine_names().expect("names").is_empty());
}

/// Two names given apart: both machines end on the same one. Sabotage: keep
/// the first met when the sequences are equal.
#[test]
fn two_names_given_apart_end_the_same_everywhere() {
    let m = machines();
    let phone = m.phone.store.device_id();
    m.laptop.name_machine(&phone, "Phone").expect("name");
    m.phone.name_machine(&phone, "Pocket").expect("name");
    exchange(&m.laptop, &m.phone);
    exchange(&m.phone, &m.laptop);
    let winner = if m.laptop.store.device_id() > phone {
        "Phone"
    } else {
        "Pocket"
    };
    assert_eq!(m.laptop.machine_name(&phone), winner);
    assert_eq!(m.phone.machine_name(&phone), winner);
}

/// THE ATTACK: a stranger, or a machine that signs in another's name, calls
/// the phone something; a name that turns the text around it, or longer than
/// a name, arrives signed by a machine of the account. None is shown.
/// Sabotage: take a name whoever signed it; show one as it came.
#[test]
fn red_team_a_name_from_a_stranger_or_unfit_to_show_is_refused() {
    let m = machines();
    let (laptop, phone) = (m.laptop.store.device_id(), m.phone.store.device_id());
    let named = |by, name: &str| Named {
        device: phone,
        by,
        seq: 9,
        name: name.to_owned(),
    };
    let stranger = m.stranger.store.device_id();
    let rows = [
        m.stranger.seal_said(&named(stranger, "A")).expect("seal"),
        // The phone's word under the laptop's id.
        m.phone.seal_said(&named(laptop, "B")).expect("seal"),
        m.phone
            .seal_said(&named(phone, "a\u{202e}b"))
            .expect("seal"),
        m.phone
            .seal_said(&named(phone, &"x".repeat(MAX_NAME + 1)))
            .expect("seal"),
        m.phone
            .seal_said(&named(phone, "two\nlines"))
            .expect("seal"),
        // About a machine that is none of the account's.
        m.phone
            .seal_said(&Named {
                device: stranger,
                ..named(phone, "C")
            })
            .expect("seal"),
    ];
    m.laptop.take_places(&rows).expect("take");
    assert!(m.laptop.machine_names().expect("names").is_empty());
    assert!(!m.laptop.name_machine(&stranger, "D").expect("name"));
    assert!(!m.laptop.name_machine(&phone, "a\u{200f}b").expect("name"));
    assert_eq!(clean("  NAS  "), Some("NAS".to_owned()));
}

/// A withdrawn machine names nothing any more, and the names it gave the
/// others stay, said again by the machine that withdrew it. Sabotage: take a
/// name from a machine that left; forget the names with it.
#[test]
fn red_team_a_withdrawn_machine_names_nothing_and_its_names_stay() {
    let m = machines();
    let (laptop, phone) = (m.laptop.store.device_id(), m.phone.store.device_id());
    m.phone.name_machine(&laptop, "PC").expect("name");
    exchange(&m.laptop, &m.phone);
    m.laptop.keep_names_of(&phone).expect("keep");
    withdraw(&m.laptop, &m.phone);
    assert_eq!(m.laptop.machine_name(&laptop), "PC");
    m.phone.name_machine(&laptop, "Mine now").expect("name");
    m.laptop
        .take_places(&m.phone.place_rows().expect("rows"))
        .expect("take");
    assert_eq!(m.laptop.machine_name(&laptop), "PC");
}
