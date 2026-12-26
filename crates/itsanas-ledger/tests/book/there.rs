//! Room is paid for the time it was there, whatever is kept in it; who loses
//! it or leaves is known for that, and its buyer goes on elsewhere.

use super::*;

/// Member 1 rents the terabyte of member 0 for `periods`, and would go on.
fn rented(world: &mut World, periods: u8) -> ([u8; 32], [u8; 32]) {
    world.pay_in(1, 100 * KILO);
    let offer = world.offer();
    let mut take = world.take(offer, TB, periods);
    if let Entry::Take { renews, .. } = &mut take {
        *renews = true;
    }
    (world.say(1, take, START).unwrap(), offer)
}

fn there(period: u32, leases: &[([u8; 32], u16)]) -> Entry {
    Entry::There {
        period,
        leases: leases.to_vec(),
    }
}

/// THE ATTACK: a host is off half of the month and would have all of it.
/// Sabotage: pay it whatever the tests found.
#[test]
fn red_team_room_is_paid_for_the_time_it_was_there() {
    let first = period_of(START);
    let price = 4 * KILO;
    for found in [1000, 500, 1, 0] {
        let mut world = World::new();
        let lease = rented(&mut world, 1).0;
        let ends = START + PERIOD;
        assert_eq!(world.free(0), 0, "paid before anybody looked");
        world
            .cashier(there(first, &[(lease, found)]), ends)
            .unwrap();
        let earned = world.free(0);
        let earns = price / 1000 * u64::from(found);
        let net = earns - earns / 10;
        assert!(
            (net.saturating_sub(20)..=net).contains(&earned),
            "{earned} for {net}, there {found}"
        );
        assert!(world.book().lease(&lease).unwrap().unwrap().closed);
        let spent = 100 * KILO - world.free(1);
        assert!(spent <= earns && spent + 20 >= earns, "{spent}");
    }
}

/// THE ATTACK: whoever owes something hopes the cashier never speaks. That is
/// no fault of the host: all of it is owed, once the cashier had its time.
/// Sabotages: wait for ever for the cashier; settle before its time is up.
#[test]
fn red_team_a_cashier_that_says_nothing_keeps_nobody_unpaid() {
    let first = period_of(START);
    let ends = START + PERIOD;
    let mut world = World::new();
    let lease = rented(&mut world, 1).0;
    let settle = Entry::Settle {
        lease,
        period: first,
    };
    assert!(world.say(0, settle.clone(), ends + GRACE - 1).is_err());
    assert!(world.say(2, settle.clone(), ends + GRACE).is_err());
    world.say(0, settle.clone(), ends + GRACE).unwrap();
    assert!(world.free(0) > 3 * KILO, "{}", world.free(0));
    assert!(world.say(0, settle, ends + GRACE).is_err(), "twice");
}

/// Sabotages: let a member say it; have it said again; of a period that runs.
#[test]
fn red_team_only_the_cashier_says_who_was_there_and_once() {
    let mut world = World::new();
    let lease = rented(&mut world, 2).0;
    let first = period_of(START);
    let ends = START + PERIOD;
    let said = there(first, &[(lease, 400)]);
    assert!(world.say(0, said.clone(), ends).is_err(), "a member");
    assert!(world.cashier(said.clone(), ends - 1).is_err(), "it runs");
    let more = there(first, &[(lease, 1001)]);
    assert!(world.cashier(more, ends).is_err());
    // One it knows nothing of stops none of the others.
    let among = there(first, &[([9; 32], 10), (lease, 400)]);
    world.cashier(among, ends).unwrap();
    assert!(world.cashier(said, ends).is_err(), "twice");
    let better = there(first, &[(lease, 1000)]);
    assert!(world.cashier(better, ends).is_err(), "changed since");
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert_eq!(kept.said[0].there, Some(400));
    let failed = Entry::Failed {
        leases: vec![lease],
    };
    assert!(world.say(1, failed, ends).is_err(), "a member");
}

/// The house is held to it like anybody. Sabotage: pay it the whole month.
#[test]
fn red_team_the_house_is_not_paid_for_the_time_it_was_off() {
    let mut world = World::new();
    world.pay_in(1, 20 * KILO);
    let tariff = Tariff {
        host: world.members[0].user_id(),
        bands: vec![Band {
            from: 0,
            price: 5 * KILO,
        }],
        year_off_per_mille: 0,
    };
    let post = Entry::Tariff { tariff, turn: 0 };
    world.cashier(post, START).unwrap();
    let offer = Entry::Offer {
        device: world.cashier.device_id(),
        bytes: TB,
        price: Price::House,
        until_unix: START + 13 * PERIOD,
        nonce: 1,
    };
    let house = world.say(0, offer, START).unwrap();
    let mut take = world.take(house, TB, 1);
    if let Entry::Take { most, .. } = &mut take {
        *most = 5 * KILO;
    }
    let lease = world.say(1, take, START).unwrap();
    let (first, ends) = (period_of(START), START + PERIOD);
    world.cashier(there(first, &[(lease, 800)]), ends).unwrap();
    assert_eq!((world.free(0), world.free(1)), (4 * KILO, 16 * KILO));
}

/// What others see of a member before they deal with it. Sabotages: forget
/// that the host left; count as kept a month it was away, or a minute.
#[test]
fn red_team_a_host_that_leaves_is_known_for_it() {
    let mut world = World::new();
    let lease = rented(&mut world, 3).0;
    let running = |world: &World| {
        let row = world.rows.range(LEASES.to_vec()..).next();
        row.and_then(|(key, _)| key.starts_with(LEASES).then(|| named(key).unwrap()))
    };
    assert_eq!(running(&world), Some(lease));
    let first = period_of(START);
    // There all along, then most of the time away.
    for (month, found) in (0..).zip([1000, 499]) {
        let ends = START + (u64::from(month) + 1) * PERIOD;
        let said = there(first + month, &[(lease, found)]);
        world.cashier(said, ends).unwrap();
    }
    let ends = START + 2 * PERIOD + 60;
    let end = Entry::End {
        lease,
        moves: false,
    };
    world.say(0, end, ends).unwrap();
    world
        .cashier(there(first + 2, &[(lease, 1000)]), ends)
        .unwrap();
    let record = |who: usize| {
        let who = world.members[who].user_id();
        world.book().record(who).unwrap()
    };
    let (host, buyer) = (record(0), record(1));
    assert_eq!((host.kept, host.left, host.failed), (1, 1, 0));
    assert_eq!((buyer.rented, buyer.left, buyer.failed), (3, 0, 0));
    assert_eq!(running(&world), None, "listed though it is closed");
}

/// Room found missing: the month it is lost in is not paid, what the host
/// waited for is its buyer's, and nobody else falls for the same offer.
/// Sabotages: pay the month it was lost in; leave the host what it waited for;
/// leave its offer on the list.
#[test]
fn red_team_a_host_that_lost_the_room_is_not_paid_and_offers_it_no_more() {
    let mut world = World::new();
    world.terms.caution_per_mille = 200;
    let (lease, offer) = rented(&mut world, 3);
    let first = period_of(START);
    let ends = START + PERIOD;
    world.cashier(there(first, &[(lease, 1000)]), ends).unwrap();
    let had = world.free(0);
    let waits = world
        .book()
        .wallet(world.members[0].user_id())
        .unwrap()
        .caution;
    assert!(waits > 0);
    let failed = Entry::Failed {
        leases: vec![[9; 32], lease],
    };
    let at = ends + 20 * 86_400;
    world.cashier(failed.clone(), at).unwrap();
    assert!(world.cashier(failed, at).is_err(), "twice");
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert!(kept.closed, "{kept:?}");
    assert_eq!(world.free(0), had);
    // All of the price but the one month kept, and what the host waited for.
    let month = kept.paid;
    assert_eq!(world.free(1), 100 * KILO - month + waits);
    let host = world.book().record(world.members[0].user_id()).unwrap();
    assert_eq!((host.kept, host.left, host.failed), (1, 1, 1));
    assert!(world.book().offer(&offer).unwrap().is_none());
}

/// THE ATTACK: every machine of the account sees that its room is gone, and
/// each takes some elsewhere; or one does it for a lease that goes on well.
/// Sabotages: let a second one go on from the same lease; go on elsewhere from
/// one that is not over, from another account's, or in more room.
#[test]
fn red_team_a_lease_goes_on_elsewhere_once_and_only_when_it_is_over() {
    let mut world = World::new();
    let (lease, _) = rented(&mut world, 2);
    let other = world.offer_of(2, 13);
    let elsewhere = |world: &mut World, bytes| {
        let mut take = world.take(other, bytes, 1);
        if let Entry::Take { instead, .. } = &mut take {
            *instead = Some(lease);
        }
        take
    };
    let half = TB / 2;
    let early = elsewhere(&mut world, half);
    assert!(world.say(1, early, START).is_err(), "it still runs");
    let failed = Entry::Failed {
        leases: vec![lease],
    };
    world.cashier(failed, START + 60).unwrap();
    world.pay_in(3, 100 * KILO);
    let theirs = elsewhere(&mut world, half);
    assert!(world.say(3, theirs, START + 60).is_err(), "a stranger");
    let mut take = elsewhere(&mut world, half);
    if let Entry::Take { renews, .. } = &mut take {
        *renews = true;
    }
    let next = world.say(1, take, START + 60).unwrap();
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert_eq!(kept.instead, Some(next));
    let again = elsewhere(&mut world, half);
    assert!(world.say(1, again, START + 60).is_err(), "taken twice");
    // That one is lost too: it goes on in no more than it had.
    let failed = Entry::Failed { leases: vec![next] };
    world.cashier(failed, START + 120).unwrap();
    let third = world.offer_of(3, 13);
    for (bytes, goes_on) in [(half + KILO, false), (half, true)] {
        let mut take = world.take(third, bytes, 1);
        if let Entry::Take { instead, .. } = &mut take {
            *instead = Some(next);
        }
        assert_eq!(world.say(1, take, START + 120).is_ok(), goes_on);
    }
}

/// Who ends a lease by hand wants no other; who leaves a failing machine does.
/// Sabotage: go on whoever ended it and why.
#[test]
fn red_team_a_lease_its_buyer_ended_goes_on_nowhere_unless_it_moves() {
    for moves in [false, true] {
        let mut world = World::new();
        let (lease, _) = rented(&mut world, 2);
        world
            .say(1, Entry::End { lease, moves }, START + 60)
            .unwrap();
        let kept = world.book().lease(&lease).unwrap().unwrap();
        assert_eq!(kept.may_move(START + 60), moves);
        assert!(!kept.may_move(START + 60 + MOVES_WITHIN), "long over");
    }
}

/// Room that was away most of a month is not paid again, by the machine of
/// either side. Sabotage: go on whatever the tests found.
#[test]
fn red_team_a_lease_whose_room_is_mostly_away_does_not_go_on() {
    for (found, goes_on) in [(499, false), (500, true)] {
        let mut world = World::new();
        let (lease, _) = rented(&mut world, 2);
        let said = there(period_of(START), &[(lease, found)]);
        world.cashier(said, START + PERIOD).unwrap();
        let last = START + 2 * PERIOD - 60;
        let extend = Entry::Extend {
            lease,
            until_unix: 0,
        };
        assert_eq!(world.say(0, extend, last).is_ok(), goes_on);
        let kept = world.book().lease(&lease).unwrap().unwrap();
        assert_eq!(kept.may_move(last), !goes_on);
    }
}
