use itsanas_coord::claim::SignedClaim;
use itsanas_net::Places as _;

use super::*;

const PASS: &str = "a passphrase for a test and nowhere else";
/// The tests' clock: the real one, read once, since what crosses an
/// exchange is read against the real clock (an ask dated ahead is refused).
static NOW: std::sync::LazyLock<u64> = std::sync::LazyLock::new(itsanas_discover::now_unix);

struct Machines {
    _dir: tempfile::TempDir,
    laptop: Node,
    phone: Node,
    stranger: Node,
}

/// Two machines of one account that know each other, and one of another.
fn machines() -> Machines {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = |name: &str| dir.path().join(name);
    let (laptop, phrase) = Node::create(&home("laptop"), PASS, "camille").expect("create");
    let phone = Node::restore(&home("phone"), PASS, "camille", &phrase.0).expect("restore");
    let (stranger, _) = Node::create(&home("stranger"), PASS, "dominique").expect("create");
    meet(&laptop, &phone);
    Machines {
        laptop,
        phone,
        stranger,
        _dir: dir,
    }
}

fn meet(one: &Node, other: &Node) {
    one.admit_roster(&[other.claim_bytes(*NOW)]).expect("admit");
    other.admit_roster(&[one.claim_bytes(*NOW)]).expect("admit");
}

/// The phone leaves the account, as the laptop hears it.
fn withdraw(m: &Machines) {
    let mut claim: SignedClaim = postcard::from_bytes(&m.phone.claim_bytes(*NOW)).expect("claim");
    claim.claim.revoked = true;
    let gone = postcard::to_stdvec(&claim.claim.sign(&m.laptop.user)).expect("encode");
    m.laptop.admit_roster(&[gone]).expect("withdraw");
}

fn lyon(at: u64) -> Place {
    Place::at(45.764_043, 4.835_659, 12.3, at).expect("a place")
}

/// `from` dials `to`, as a round does.
fn exchange(from: &Node, to: &Node) -> bool {
    match to.exchange(from.store.device_id(), &from.place_rows().expect("rows")) {
        Some(rows) => {
            from.take_places(&rows).expect("take");
            true
        }
        None => false,
    }
}

fn seen(by: &Node, of: &Node) -> Option<Place> {
    by.places()
        .expect("places")
        .into_iter()
        .find(|(device, _)| *device == of.store.device_id())
        .map(|(_, place)| place)
}

#[test]
fn a_machine_says_where_it_is_only_once_asked_to_and_the_others_read_it() {
    let mut m = machines();
    assert!(
        !m.phone.place_read(lyon(*NOW), *NOW).expect("read"),
        "off, and said"
    );
    assert!(!m.phone.home.join(FILE).exists(), "off, and written down");
    m.phone.choose_locate(Locate::Exact).expect("choose");
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    assert!(exchange(&m.laptop, &m.phone));
    let got = seen(&m.laptop, &m.phone).expect("the phone's place");
    assert_eq!((got.lat_e7, got.lon_e7), (457_640_430, 48_356_590));
    assert_eq!((got.accuracy_m, got.fixed_unix), (13, *NOW));
    // The choice itself is in the file, for the next start.
    let reopened = crate::config::Config::load(&Node::config_path(&m.phone.home)).expect("load");
    assert_eq!(reopened.locate, Locate::Exact);
}

/// What leaves the machine is rounded, not what is shown. Sabotage: round
/// nothing under `approximate`.
#[test]
fn red_team_an_approximate_position_is_rounded_before_it_leaves_the_machine() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    m.phone.choose_locate(Locate::Approximate).expect("choose");
    let own = seen(&m.phone, &m.phone).expect("own");
    assert_eq!(
        (own.lat_e7, own.lon_e7, own.accuracy_m),
        (458_000_000, 48_000_000, 10_000),
        "the exact position is still in what is sent"
    );
    // Back to exact, the next reading is taken: not the rounded one for a while.
    m.phone.choose_locate(Locate::Exact).expect("choose");
    assert!(m.phone.place_due(*NOW));
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    let south = Place::at(-33.868_8, -70.66, 5.0, *NOW).expect("a place");
    let rounded = south.under(Locate::Approximate).expect("a place");
    assert_eq!(
        (rounded.lat_e7, rounded.lon_e7),
        (-339_000_000, -707_000_000)
    );
}

/// THE ATTACK: a stranger asks where an account's machines are, or dials in
/// with rows of its own. Sabotage: answer whoever asks.
#[test]
fn red_team_a_stranger_learns_no_position_and_teaches_none() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    m.stranger.choose_locate(Locate::Exact).expect("choose");
    m.stranger.place_read(lyon(*NOW), *NOW).expect("read");
    let theirs = m.stranger.place_rows().expect("rows");
    assert_eq!(
        m.phone.exchange(m.stranger.store.device_id(), &theirs),
        None
    );
    // Nor does one of the account's own rows open in other hands.
    m.stranger
        .take_places(&m.phone.place_rows().expect("rows"))
        .expect("take");
    assert_eq!(m.stranger.places().expect("places").len(), 1);
    m.phone.take_places(&theirs).expect("take");
    assert_eq!(m.phone.places().expect("places").len(), 1);
}

/// THE ATTACK: one machine of the account, stolen, says another is elsewhere.
/// It has the account's key; it has not the other machine's. Sabotage: do not
/// check the signature.
#[test]
fn red_team_a_machine_of_the_account_cannot_move_another() {
    let mut m = machines();
    m.laptop.choose_locate(Locate::Exact).expect("choose");
    m.laptop.place_read(lyon(*NOW), *NOW).expect("read");
    exchange(&m.laptop, &m.phone);
    // The phone seals a newer row about the laptop, with its own key.
    let forged = m
        .phone
        .seal_said(&Row {
            device: m.laptop.store.device_id(),
            seq: 99,
            place: Place::at(0.0, 0.0, 1.0, *NOW + 1),
        })
        .expect("seal");
    m.phone
        .take_places(std::slice::from_ref(&forged))
        .expect("take");
    m.laptop.take_places(&[forged]).expect("take");
    for node in [&m.phone, &m.laptop] {
        assert_eq!(
            seen(node, &m.laptop).map(|place| place.lat_e7),
            Some(457_640_430)
        );
    }
}

/// A row out of order never replaces a newer one: the machine would be shown
/// where it was. Sabotage: take every row that opens.
#[test]
fn red_team_an_older_position_never_replaces_a_newer_one() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    let old = m.phone.place_rows().expect("rows");
    let paris = Place::at(48.85, 2.35, 10.0, *NOW + SPACING).expect("a place");
    assert!(m.phone.place_read(paris, paris.fixed_unix).expect("read"));
    exchange(&m.laptop, &m.phone);
    m.laptop.take_places(&old).expect("take");
    assert_eq!(seen(&m.laptop, &m.phone), Some(paris));
}

/// Turned off, a position is gone everywhere it had reached, through a
/// machine that only passes rows on, and an old copy does not bring it back.
/// Sabotage: on off, drop the row rather than write an empty newer one.
#[test]
fn red_team_turning_it_off_erases_the_position_everywhere() {
    let mut m = machines();
    let phrase = m.laptop.user.master().to_recovery_phrase().expect("phrase");
    let pi = Node::restore(
        &m.laptop.home.with_file_name("pi"),
        PASS,
        "camille",
        &phrase,
    )
    .expect("restore");
    meet(&m.laptop, &pi);
    meet(&m.phone, &pi);
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    let old = m.phone.place_rows().expect("rows");
    exchange(&m.laptop, &m.phone);
    exchange(&pi, &m.laptop);
    assert!(
        seen(&pi, &m.phone).is_some(),
        "a machine passes on what it knows"
    );

    m.phone.choose_locate(Locate::Off).expect("choose");
    assert!(
        !m.phone
            .place_read(lyon(*NOW + SPACING), *NOW + SPACING)
            .expect("read")
    );
    exchange(&m.laptop, &m.phone);
    exchange(&pi, &m.laptop);
    pi.take_places(&old).expect("take");
    for node in [&m.phone, &m.laptop, &pi] {
        assert_eq!(seen(node, &m.phone), None, "still shown");
    }
}

/// The choice turned off in the file by hand, or whose erasing was cut short.
/// Sabotage: send the rows as the file has them.
#[test]
fn red_team_the_choice_in_the_file_is_the_one_kept_to() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    m.phone.config.locate = Locate::Off;
    exchange(&m.laptop, &m.phone);
    assert_eq!(seen(&m.laptop, &m.phone), None);
}

/// A withdrawn machine is told nothing and shown no more. Sabotage: ask the
/// roster whether the machine was ever of the account.
#[test]
fn red_team_a_withdrawn_machine_is_told_nothing_and_shown_no_more() {
    let mut m = machines();
    m.laptop.choose_locate(Locate::Exact).expect("choose");
    m.laptop.place_read(lyon(*NOW), *NOW).expect("read");
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    exchange(&m.laptop, &m.phone);
    withdraw(&m);
    assert_eq!(
        seen(&m.laptop, &m.phone),
        None,
        "a withdrawn machine is shown"
    );
    assert_eq!(m.laptop.exchange(m.phone.store.device_id(), &[]), None);
    assert_eq!(
        positions_given(&m.laptop),
        1,
        "a withdrawn machine's position is passed on"
    );
}

#[test]
fn a_position_is_a_place_and_not_a_track() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    let next = |seconds| Place::at(48.85, 2.35, 10.0, *NOW + seconds).expect("a place");
    assert!(
        !m.phone
            .place_read(next(SPACING - 1), *NOW + SPACING - 1)
            .expect("read"),
        "too soon"
    );
    assert!(!m.phone.place_due(*NOW + SPACING - 1));
    assert!(m.phone.place_due(*NOW + SPACING));
    assert!(
        m.phone
            .place_read(next(SPACING), *NOW + SPACING)
            .expect("read")
    );
    assert_eq!(positions_given(&m.phone), 1, "a trail");
}

#[test]
fn a_position_somebody_wrote_is_replaced_by_nobody_else() {
    let mut m = machines();
    m.laptop.choose_locate(Locate::Exact).expect("choose");
    assert!(m.laptop.place_typed(Some(lyon(*NOW))).expect("typed"));
    let read = Place::at(48.85, 2.35, 10.0, *NOW + 10 * SPACING).expect("a place");
    assert!(!m.laptop.place_read(read, read.fixed_unix).expect("read"));
    assert!(seen(&m.laptop, &m.laptop).is_some_and(|place| place.typed));
    m.laptop.place_typed(None).expect("taken back");
    assert!(m.laptop.place_read(read, read.fixed_unix).expect("read"));
    assert_eq!(seen(&m.laptop, &m.laptop), Some(read));
}

/// A home put back from a copy numbers its rows from where the copy was: its
/// own machine would be shown where it was then, for as many rows.
#[test]
fn a_machine_whose_home_was_put_back_is_still_heard() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    for step in 0..4 {
        m.phone
            .place_read(lyon(*NOW + step * SPACING), *NOW + step * SPACING)
            .expect("read");
    }
    exchange(&m.laptop, &m.phone);
    std::fs::remove_file(m.phone.home.join(FILE)).expect("remove");
    let paris = Place::at(48.85, 2.35, 10.0, *NOW + 9 * SPACING).expect("a place");
    m.phone.place_read(paris, paris.fixed_unix).expect("read");
    exchange(&m.phone, &m.laptop);
    exchange(&m.phone, &m.laptop);
    assert_eq!(seen(&m.laptop, &m.phone), Some(paris));
}

#[test]
fn a_file_that_does_not_read_and_a_point_off_the_earth_are_no_position() {
    let mut m = machines();
    for (lat, lon) in [(90.1, 0.0), (0.0, -180.1), (f64::NAN, 0.0)] {
        assert_eq!(Place::at(lat, lon, 1.0, *NOW), None);
    }
    let wide = Place::at(0.0, 0.0, f64::NAN, *NOW).expect("a place");
    assert_eq!(wide.accuracy_m, u32::MAX);
    let off = m
        .phone
        .seal_said(&Row {
            device: m.phone.store.device_id(),
            seq: 1,
            place: Some(Place {
                lat_e7: 900_000_001,
                ..lyon(*NOW)
            }),
        })
        .expect("seal");
    m.laptop.take_places(&[off]).expect("take");
    assert_eq!(seen(&m.laptop, &m.phone), None);
    m.phone.choose_locate(Locate::Exact).expect("choose");
    std::fs::write(m.phone.home.join(FILE), b"not rows").expect("write");
    assert!(m.phone.place_read(lyon(*NOW), *NOW).expect("read"));
    assert!(seen(&m.phone, &m.phone).is_some());
}

/// On disk, no position is in the clear. Sabotage: keep the rows unsealed.
#[test]
fn red_team_the_file_holds_no_position_in_the_clear() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    m.phone.place_read(lyon(*NOW), *NOW).expect("read");
    let bytes = std::fs::read(m.phone.home.join(FILE)).expect("read");
    let point = postcard::to_stdvec(&(457_640_430_i32, 48_356_590_i32)).expect("encode");
    let device = *m.phone.store.device_id().as_bytes();
    assert!(!bytes.windows(point.len()).any(|seen| seen == point));
    assert!(!bytes.windows(32).any(|seen| seen == device));
}

/// A date from the future, once (a clock set ahead, a wrong GPS week), would
/// leave every honest reading after it ignored. Sabotage: keep the date given.
#[test]
fn red_team_one_wrong_date_does_not_freeze_the_position() {
    let mut m = machines();
    m.phone.choose_locate(Locate::Exact).expect("choose");
    assert!(m.phone.place_read(lyon(u64::MAX), *NOW).expect("read"));
    assert_eq!(
        seen(&m.phone, &m.phone).map(|place| place.fixed_unix),
        Some(*NOW)
    );
    // The clock was two days ahead, and is set right.
    let later = *NOW + 2 * 86_400;
    assert!(m.phone.place_read(lyon(later), later).expect("read"));
    let paris = Place::at(48.85, 2.35, 10.0, *NOW + SPACING).expect("a place");
    assert!(m.phone.place_due(*NOW + SPACING), "never asked again");
    assert!(m.phone.place_read(paris, *NOW + SPACING).expect("read"));
    assert_eq!(seen(&m.phone, &m.phone), Some(paris));
}

/// How many of the rows `node` gives are positions.
fn positions_given(node: &Node) -> usize {
    let rows = node.place_rows().expect("rows");
    rows.iter()
        .filter(|sealed| node.open_place(sealed).is_some())
        .count()
}

mod asking;
mod counting;
mod naming;
mod running;
mod sealed;
mod tending;
