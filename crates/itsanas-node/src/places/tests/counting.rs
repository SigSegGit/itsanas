//! What each machine of the account gives and keeps (`places/totals.rs`).

use super::*;
use crate::places::totals::{Counted, TOTALS_FILE, Totals};

const GB: u64 = 1_000_000_000;

fn figures(given: u64, own: u64) -> Totals {
    Totals {
        given: given * GB,
        held: GB,
        own: own * GB,
        alone: 0,
        free: Some(9 * GB),
    }
}

fn said_by(holder: &Node, of: &Node) -> Option<Totals> {
    holder
        .machine_totals()
        .expect("totals")
        .remove(&of.store.device_id())
        .map(|(totals, _)| totals)
}

fn row(of: &Node, seq: u64, totals: Totals) -> Counted {
    Counted {
        device: of.store.device_id(),
        seq,
        totals,
        at_unix: *NOW,
    }
}

/// Each machine's figures reach the others with its location off; they are
/// written again an hour later if they moved, a day later if not, and at once
/// when a person changed the space given. Sabotage: say them at each round.
#[test]
fn each_machine_says_what_it_gives_and_keeps_and_not_at_every_round() {
    let m = machines();
    let first = figures(50, 3);
    assert!(m.phone.say_totals(first, *NOW).expect("say"));
    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(said_by(&m.laptop, &m.phone), Some(first));

    let kept = std::fs::read(m.phone.home.join(TOTALS_FILE)).expect("kept");
    let moved = figures(50, 4);
    assert!(!m.phone.say_totals(moved, *NOW + 60).expect("say"));
    assert!(!m.phone.say_totals(first, *NOW + 7200).expect("say"));
    assert_eq!(
        std::fs::read(m.phone.home.join(TOTALS_FILE)).expect("kept"),
        kept,
        "written with nothing to say"
    );
    assert!(m.phone.say_totals(figures(60, 4), *NOW + 60).expect("say"));
    assert!(
        m.phone
            .say_totals(figures(60, 5), *NOW + 7200)
            .expect("say")
    );
    assert!(
        m.phone
            .say_totals(figures(60, 5), *NOW + 7200 + 86_400)
            .expect("say")
    );
    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(said_by(&m.laptop, &m.phone), Some(figures(60, 5)));
}

/// THE ATTACK: a stranger, or another machine of the account under the
/// phone's id, says what the phone holds; the phone says more than a disk
/// holds; a row said before comes back. Sabotage: take what came as it came.
#[test]
fn red_team_only_a_machine_says_its_own_figures_and_only_ones_a_disk_holds() {
    let m = machines();
    let real = figures(50, 3);
    let kept = [m.phone.seal_said(&row(&m.phone, 5, real)).expect("seal")];
    m.laptop.take_totals(&kept).expect("take");
    let absurd = Totals {
        given: u64::MAX,
        ..real
    };
    let more_alone_than_kept = Totals {
        alone: 4 * GB,
        ..real
    };
    let rows = [
        m.stranger
            .seal_said(&row(&m.phone, 9, figures(1, 1)))
            .expect("seal"),
        m.laptop
            .seal_said(&row(&m.phone, 9, figures(2, 1)))
            .expect("seal"),
        m.phone.seal_said(&row(&m.phone, 9, absurd)).expect("seal"),
        m.phone
            .seal_said(&row(&m.phone, 9, more_alone_than_kept))
            .expect("seal"),
        m.phone
            .seal_said(&row(&m.phone, 4, figures(3, 1)))
            .expect("seal"),
        // One machine's version is not its figures.
        m.phone.version_rows(1).expect("rows").remove(0),
    ];
    m.laptop.take_totals(&rows).expect("take");
    assert_eq!(said_by(&m.laptop, &m.phone), Some(real));
    let file = std::fs::read(m.laptop.home.join(TOTALS_FILE)).expect("file");
    let clear = postcard::to_stdvec(&real).expect("encode");
    assert!(
        !file.windows(clear.len()).any(|part| part == clear),
        "the figures are on the disk in the clear"
    );
}

/// A machine withdrawn from the account counts no more in it. Sabotage: keep
/// showing the figures of a machine that left.
#[test]
fn red_team_a_withdrawn_machine_counts_no_more() {
    let m = machines();
    m.phone.say_totals(figures(50, 3), *NOW).expect("say");
    assert!(exchange(&m.phone, &m.laptop));
    assert!(said_by(&m.laptop, &m.phone).is_some());
    withdraw(&m);
    assert_eq!(said_by(&m.laptop, &m.phone), None);
}

/// A home put back from a copy, and a clock that was ahead: what the machine
/// says now goes over what the others kept. Sabotage: number from one again.
#[test]
fn red_team_a_machine_put_back_from_a_copy_says_its_figures_again() {
    let m = machines();
    let before = Counted {
        at_unix: *NOW + 9_000_000,
        ..row(&m.phone, 40, figures(50, 3))
    };
    m.laptop
        .take_totals(&[m.phone.seal_said(&before).expect("seal")])
        .expect("take");
    assert!(exchange(&m.laptop, &m.phone));
    let now = figures(50, 1);
    assert!(m.phone.say_totals(now, *NOW).expect("say"));
    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(said_by(&m.laptop, &m.phone), Some(now));
}
