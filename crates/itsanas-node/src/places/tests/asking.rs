//! Asking a machine of the account where it is, now (`places/asks.rs`).

use super::*;
use crate::places::asks::{Ask, SKEW};

/// A laptop and a phone of one account; the phone gives its position and,
/// if `answers`, answers when asked.
fn asked_phone(answers: bool) -> Machines {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.choose_answer_locate(answers).expect("answer");
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    assert!(exchange(&m.laptop, &m.phone));
    assert!(
        m.laptop
            .place_ask(&m.phone.store.device_id(), *NOW)
            .expect("ask")
    );
    // The phone's round meets the laptop: the ask comes back with the rows.
    assert!(exchange(&m.phone, &m.laptop));
    m
}

fn asks_held(node: &Node, now: u64) -> usize {
    node.place_asks(now).expect("asks").len()
}

/// THE ATTACK: a machine of another account, or one of this account that
/// is not on its roster (withdrawn, or a copy of the keys never admitted),
/// asks the phone where it is. Neither ask is held nor passed on, and the
/// phone reads nothing for it. Sabotage: take an ask whatever its asker.
#[test]
fn red_team_a_strangers_ask_is_refused_and_never_relayed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let m = asked_phone(true);
    // The laptop's ask went through: the phone answers it.
    assert!(m.phone.place_asked(*NOW + 60));
    m.phone
        .place_read(lyon(*NOW + 60), *NOW + 60)
        .expect("answer");
    assert!(!m.phone.place_asked(*NOW + 60));
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(asks_held(&m.laptop, *NOW + 60), 0);

    let phone = m.phone.store.device_id();
    let stranger = m.stranger.store.device_id();
    let forged = |by: &Node, asker| {
        by.seal_said(&Ask {
            asker,
            asked: phone,
            after_seq: 99,
            made_unix: *NOW + 120,
        })
        .expect("seal")
    };
    let phrase = m.laptop.user.master().to_recovery_phrase().expect("phrase");
    let unlisted =
        Node::restore(&dir.path().join("unlisted"), PASS, "camille", &phrase).expect("restore");
    let rows = [
        forged(&m.stranger, stranger),
        forged(&unlisted, unlisted.store.device_id()),
    ];
    for holder in [&m.laptop, &m.phone] {
        holder.take_places(&rows).expect("take");
        assert_eq!(asks_held(holder, *NOW + 120), 0, "a stranger's ask held");
        let given = holder.place_rows().expect("rows");
        assert!(
            given
                .iter()
                .all(|row| holder.open_said::<Ask>(row).is_none()),
            "an ask passed on"
        );
    }
    assert!(!m.phone.place_asked(*NOW + 120), "asked by a stranger");
    assert!(
        !m.laptop.place_ask(&stranger, *NOW).expect("ask"),
        "a stranger asked"
    );
}

/// THE ATTACK: the switch is off, and an ask arrives: the phone reads no
/// more than without it. Sabotage: answer whatever the switch says.
#[test]
fn red_team_the_switch_off_reads_nothing_for_an_ask() {
    let mut m = asked_phone(false);
    assert_eq!(asks_held(&m.phone, *NOW + 60), 1, "the phone holds the ask");
    assert!(!m.phone.place_asked(*NOW + 60), "asked, the switch off");
    assert!(!m.phone.place_due(*NOW + 60), "due within SPACING");
    assert!(
        !m.phone
            .place_read(lyon(*NOW + 60), *NOW + 60)
            .expect("read"),
        "a reading within SPACING"
    );
    // Its position off, the switch on answers nothing either.
    m.phone.choose_answer_locate(true).expect("answer");
    assert!(m.phone.place_asked(*NOW + 60));
    m.phone.choose_locate(Locate::Off).expect("off");
    assert!(!m.phone.place_asked(*NOW + 60), "asked, its position off");
    assert!(!m.phone.place_due(*NOW + 60));
}

/// Asked, the phone's next reading lands though the last is a minute old,
/// and a reading of the same point at the same date lands too: the newer row
/// is the answer, and the ask is closed on both. Sabotage: keep `SPACING`
/// when asked.
#[test]
fn an_asked_reading_lands_within_spacing() {
    let m = asked_phone(true);
    assert!(m.phone.place_due(*NOW + 60));
    let paris = Place::at(48.8566, 2.3522, 20.0, *NOW + 60).expect("a place");
    assert!(m.phone.place_read(paris, *NOW + 60).expect("read"));
    assert!(!m.phone.place_asked(*NOW + 60), "answered twice");
    assert!(!m.phone.place_due(*NOW + 60));
    assert!(
        !m.phone
            .place_read(lyon(*NOW + 120), *NOW + 120)
            .expect("read"),
        "SPACING was not back once answered"
    );
    assert_eq!(asks_held(&m.phone, *NOW + 60), 0);
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(
        asks_held(&m.laptop, *NOW + 60),
        0,
        "the answer left the ask"
    );
    assert_eq!(seen(&m.laptop, &m.phone), Some(paris));
    // Asked again, the same point at the same date is still an answer.
    m.laptop
        .place_ask(&m.phone.store.device_id(), *NOW + 180)
        .expect("ask");
    assert!(exchange(&m.phone, &m.laptop));
    assert!(m.phone.place_read(paris, *NOW + 180).expect("read"));
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(
        asks_held(&m.laptop, *NOW + 180),
        0,
        "the same point left the ask"
    );
}

/// A position a person wrote is the answer as it is: the phone says it again
/// in a newer row as soon as the ask arrives, and the ask closes. Sabotage:
/// answer a written position with nothing.
#[test]
fn a_typed_position_is_kept_when_asked_and_the_ask_closes() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.choose_answer_locate(true).expect("answer");
    let written = Place::at(48.8566, 2.3522, 0.0, *NOW).expect("a place");
    m.phone.place_typed(Some(written)).expect("write");
    assert!(exchange(&m.laptop, &m.phone));
    m.laptop
        .place_ask(&m.phone.store.device_id(), *NOW)
        .expect("ask");
    assert!(exchange(&m.phone, &m.laptop));
    assert!(
        !m.phone.place_asked(*NOW + 60),
        "the written position did not answer"
    );
    assert!(
        !m.phone
            .place_read(lyon(*NOW + 60), *NOW + 60)
            .expect("read"),
        "a reading replaced the written position"
    );
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(asks_held(&m.laptop, *NOW + 60), 0, "the ask stayed");
    let kept = seen(&m.laptop, &m.phone).expect("a position");
    assert!(kept.typed);
    assert_eq!((kept.lat_e7, kept.lon_e7), (written.lat_e7, written.lon_e7));
}

/// An ask holds 24 hours, and goes on a machine as soon as a position of the
/// asked machine newer than the asker knew arrives there. Sabotage: let an
/// ask hold for ever.
#[test]
fn an_ask_expires_and_goes_when_a_newer_position_arrives() {
    let m = asked_phone(false);
    assert_eq!(asks_held(&m.laptop, *NOW + ASK_LIFE - 1), 1);
    assert_eq!(asks_held(&m.laptop, *NOW + ASK_LIFE), 0, "held past a day");
    // A date a little ahead, two clocks apart, holds; an hour ahead does not.
    assert_eq!(asks_held(&m.laptop, *NOW - SKEW), 1);
    assert_eq!(asks_held(&m.laptop, *NOW - 3600), 0);
    let later = *NOW + SPACING;
    assert!(m.phone.place_read(lyon(later), later).expect("read"));
    assert_eq!(asks_held(&m.phone, later), 0, "answered, and held");
    assert_eq!(asks_held(&m.laptop, later), 1);
    assert!(exchange(&m.laptop, &m.phone));
    assert_eq!(asks_held(&m.laptop, later), 0, "the newer position left it");
}

/// THE ATTACK: a machine of the account with its clock far ahead -- or
/// broken on purpose -- dates an ask years away. Kept, it would never expire
/// and, as the newest, would shut out every honest ask for that machine. It
/// is refused, and an honest ask after it is taken. Sabotage: read a date
/// ahead as now.
#[test]
fn red_team_a_future_dated_ask_is_refused_and_does_not_block_a_newer_one() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    assert!(exchange(&m.laptop, &m.phone));
    let phone = m.phone.store.device_id();
    let dated = |made_unix| {
        m.laptop
            .seal_said(&Ask {
                asker: m.laptop.store.device_id(),
                asked: phone,
                after_seq: 0,
                made_unix,
            })
            .expect("seal")
    };
    let ahead = [dated(u64::MAX), dated(*NOW + 10 * ASK_LIFE)];
    let now = *NOW + 60;
    m.phone.take_asks(&ahead, now).expect("take");
    assert_eq!(asks_held(&m.phone, now), 0, "an ask dated ahead was held");
    assert!(m.laptop.place_ask(&phone, now).expect("ask"));
    assert!(exchange(&m.phone, &m.laptop));
    m.phone.take_asks(&ahead, now).expect("take");
    let held = m.phone.place_asks(now).expect("asks");
    assert_eq!(held.len(), 1, "the honest ask was not taken");
    assert_eq!(
        held[0].made_unix, now,
        "an ask dated ahead shut out the honest one"
    );
}

/// A machine of the version before, which knows no ask, takes the positions
/// of a list holding one, as it takes any row it cannot open: none. Its
/// `take_places` was this module's `take_rows`. Sabotage: refuse the whole
/// list at a row that does not open.
#[test]
fn an_older_peer_ignores_an_ask_among_positions() {
    let m = asked_phone(false);
    let rows = m.laptop.place_rows().expect("rows");
    let asks = rows
        .iter()
        .filter(|row| m.phone.open_said::<Ask>(row).is_some())
        .count();
    assert_eq!(asks, 1, "no ask among the rows");
    let opened = rows
        .iter()
        .filter(|row| m.phone.open_place(row).is_some())
        .count();
    assert_eq!(opened, 1, "the ask opened as a position");
    let dir = tempfile::tempdir().expect("tempdir");
    let phrase = m.laptop.user.master().to_recovery_phrase().expect("phrase");
    let older =
        Node::restore(&dir.path().join("older"), PASS, "camille", &phrase).expect("restore");
    meet(&m.laptop, &older);
    meet(&m.phone, &older);
    older.take_rows(&rows).expect("take");
    assert_eq!(seen(&older, &m.phone), Some(lyon(*NOW)));
    assert_eq!(older.places().expect("places").len(), 1);
}
