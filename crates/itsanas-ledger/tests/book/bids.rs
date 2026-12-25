//! Room asked for, which whoever asks least keeps.

use super::*;

const HOUR: u64 = 3_600;

/// Member 1 wants a terabyte for a month, at 4 000 tokens at most, within the
/// hour.
fn want(world: &mut World) -> Entry {
    world.nonce += 1;
    Entry::Want {
        bytes: TB,
        periods: 1,
        ceiling: 4 * KILO,
        countries: Vec::new(),
        closes_unix: START + HOUR,
        renews: false,
        nonce: world.nonce,
    }
}

fn bid(world: &World, want: [u8; 32], price: Amount) -> Entry {
    Entry::Bid {
        want,
        device: world.cashier.device_id(),
        price,
    }
}

/// Sabotages: close before the time; keep the first bid; take a bid that is no
/// lower; leave the difference aside.
#[test]
fn red_team_room_wanted_goes_to_who_asks_least_once_the_time_is_over() {
    let mut world = World::new();
    let ask = want(&mut world);
    assert!(world.say(1, ask, START).is_err(), "with nothing");
    world.pay_in(1, 4 * KILO);
    let ask = want(&mut world);
    let id = world.say(1, ask, START).unwrap();
    assert!(world.free(1) < 10, "not set aside");
    let listed = |world: &World| {
        let row = world.rows.range(WANTS.to_vec()..).next();
        row.and_then(|(key, _)| key.starts_with(WANTS).then(|| named(key).unwrap()))
    };
    assert_eq!(listed(&world), Some(id));
    for (who, price, fits) in [
        (1, KILO, false),
        (0, 5 * KILO, false),
        (0, 3 * KILO, true),
        (2, 3 * KILO, false),
        (2, 3 * KILO - 1, false),
        (2, 2 * KILO, true),
    ] {
        let entry = bid(&world, id, price);
        let said = world.say(who, entry, START + 60);
        assert_eq!(said.is_ok(), fits, "{who} at {price}: {said:?}");
    }
    assert!(world.say(1, Entry::Withdraw { id }, START + 60).is_err());
    let close = Entry::Close { want: id };
    let over = START + HOUR;
    assert!(world.say(2, close.clone(), over - 1).is_err(), "early");
    assert!(world.say(0, close.clone(), over).is_err(), "outbid");
    let late = bid(&world, id, KILO);
    assert!(world.say(0, late, over).is_err(), "a bid after the end");
    world.say(2, close.clone(), over).unwrap();
    assert!(world.say(1, close, over).is_err(), "twice");
    let lease = world.book().lease(&id).unwrap().unwrap();
    assert_eq!(lease.host, world.members[2].user_id());
    assert!((2 * KILO..2 * KILO + 10).contains(&world.free(1)));
    assert_eq!(listed(&world), None);
}

/// THE ATTACK: bid one less in the last second, and nobody can answer. Each
/// late bid gives time, up to an hour nobody can move. Sabotages: leave the
/// end where it is; move it for ever.
#[test]
fn red_team_a_bid_at_the_last_second_leaves_time_to_answer_and_not_for_ever() {
    let mut world = World::new();
    world.pay_in(1, 4 * KILO);
    let ask = want(&mut world);
    let id = world.say(1, ask, START).unwrap();
    let mut at = START + HOUR - 1;
    let mut bids = 0;
    for turn in 0..60 {
        let want = world.book().want(&id).unwrap().unwrap();
        if turn == 1 {
            assert!(want.closes_unix >= at + 600, "no time to answer");
        }
        if turn > 0 {
            at = want.closes_unix - 1;
        }
        let entry = bid(&world, id, want.under().unwrap());
        if world.say([0, 2][turn % 2], entry, at).is_err() {
            break;
        }
        bids += 1;
        if want.closes_unix == want.latest_unix {
            break;
        }
    }
    assert!((5..60).contains(&bids), "{bids}");
    let over = START + 3 * HOUR;
    let entry = bid(&world, id, 1);
    assert!(world.say(3, entry, over).is_err(), "it never ends");
    world.say(1, Entry::Close { want: id }, over).unwrap();
}

/// Nobody bids: all of it comes back, at the end or before.
#[test]
fn room_nobody_bids_for_gives_everything_back() {
    let mut world = World::new();
    world.pay_in(1, 4 * KILO);
    for closed in [true, false] {
        let ask = want(&mut world);
        let id = world.say(1, ask, START).unwrap();
        if closed {
            let close = Entry::Close { want: id };
            world.say(1, close, START + HOUR).unwrap();
        } else {
            world.say(1, Entry::Withdraw { id }, START).unwrap();
        }
        assert_eq!(world.free(1), 4 * KILO);
        assert!(world.book().lease(&id).unwrap().is_none());
    }
}
