//! What each side says of a period while it runs binds it at the end, and
//! shows early that the two do not agree.

use super::*;

const FIRST: u32 = 600;

fn so_far(lease: [u8; 32], used: u64) -> Entry {
    Entry::SoFar {
        lease,
        period: FIRST,
        used,
    }
}

const fn count(lease: [u8; 32], used: u64) -> Entry {
    Entry::Count {
        lease,
        period: FIRST,
        used,
    }
}

/// Member 1 rents the terabyte of member 0 for a period, all of it paid by
/// what is kept.
fn rented(renews: bool) -> (World, [u8; 32]) {
    let mut world = World::new();
    world.pay_in(1, 100 * KILO);
    let offer = world.offer();
    let mut take = world.take(offer, TB, 1);
    if let Entry::Take { renews: on, .. } = &mut take {
        *on = renews;
    }
    let lease = world.say(1, take, START).unwrap();
    (world, lease)
}

/// THE ATTACK: a buyer keeps a full terabyte, says so while it needs the
/// room, and at the end says it kept nothing. Sabotages: forget what it said
/// on the way; believe the host alone.
#[test]
fn red_team_a_buyer_cannot_take_back_what_it_said_on_the_way() {
    let ends = START + PERIOD;
    let most = whole(TB, PERIOD);
    for (said, at_the_end, paid) in [
        (most * 9 / 10, Some(0), 4 * KILO * 9 / 10),
        (0, Some(0), 0),
        (most / 2, Some(most * 3 / 4), 3 * KILO),
    ] {
        let (mut world, lease) = rented(false);
        if said > 0 {
            let when = START + PERIOD * 9 / 10;
            world.say(1, so_far(lease, said), when).unwrap();
        }
        world.say(0, count(lease, most), ends).unwrap();
        world
            .say(1, count(lease, at_the_end.unwrap()), ends)
            .unwrap();
        let spent = 100 * KILO - world.free(1);
        assert!(spent <= paid && spent + 20 >= paid, "{spent} for {paid}");
    }
}

/// Neither side speaks at the end: the host has what the buyer owned to, not
/// what the host said of itself. Sabotage: pay nothing.
#[test]
fn red_team_a_host_that_died_has_what_its_buyer_owned_to_and_no_more() {
    let (mut world, lease) = rented(false);
    let most = whole(TB, PERIOD);
    let half = START + PERIOD / 2;
    world.say(0, so_far(lease, most / 2), half).unwrap();
    world.say(1, so_far(lease, most / 4), half).unwrap();
    let settle = Entry::Settle {
        lease,
        period: FIRST,
    };
    world.say(1, settle, START + PERIOD + GRACE).unwrap();
    let spent = 100 * KILO - world.free(1);
    assert!(spent <= KILO && spent + 20 >= KILO, "{spent}");
}

/// Sabotages: let it go down; count more than the room until now; write one
/// for each hour; let a stranger say it; say it of a period that is over.
#[test]
fn red_team_what_is_said_on_the_way_only_goes_up_by_tenths_and_never_past_now() {
    let (mut world, lease) = rented(false);
    let most = whole(TB, PERIOD);
    let half = START + PERIOD / 2;
    assert!(world.say(1, so_far(lease, most / 2 + 1), half).is_err());
    assert!(world.say(2, so_far(lease, most / 4), half).is_err());
    assert!(world.say(1, so_far(lease, most / 10 - 1), half).is_err());
    world.say(1, so_far(lease, most / 4), half).unwrap();
    for hardly in [most / 5, most / 4, most / 4 + most / 10 - 1] {
        assert!(world.say(1, so_far(lease, hardly), half).is_err());
    }
    world.say(1, so_far(lease, most / 2), half).unwrap();
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert_eq!(kept.said[0].so_far, (0, most / 2));
    assert_eq!(kept.said[0].paid, None, "settled before its end");
    let ends = START + PERIOD;
    assert!(world.say(1, so_far(lease, most), ends).is_err());
}

/// THE ATTACK: a buyer that never owns to what it keeps, or a host that lost
/// it and counts it all the same, goes on month after month. Sabotages: let a
/// lease go on whatever they said; stop one where they nearly agree.
#[test]
fn red_team_a_lease_whose_two_sides_do_not_agree_does_not_go_on() {
    let most = whole(TB, PERIOD);
    let last = START + PERIOD - EXTENDS_WITHIN;
    for (host, buyer, goes_on) in [
        (most * 8 / 10, 0, false),
        (most * 8 / 10, most / 2, false),
        (most * 8 / 10, most * 6 / 10, true),
        (0, most * 8 / 10, true),
        (0, 0, true),
    ] {
        let (mut world, lease) = rented(true);
        for (who, used) in [(0, host), (1, buyer)] {
            if used > 0 {
                world.say(who, so_far(lease, used), last).unwrap();
            }
        }
        let extend = Entry::Extend {
            lease,
            until_unix: 0,
        };
        let extended = world.say(1, extend.clone(), last);
        assert_eq!(extended.is_ok(), goes_on, "{host} {buyer}: {extended:?}");
        if !goes_on && buyer > 0 {
            // It owns to it after all.
            let owns = so_far(lease, most * 7 / 10);
            world.say(1, owns, last).unwrap();
            world.say(1, extend, last).unwrap();
        }
    }
}
