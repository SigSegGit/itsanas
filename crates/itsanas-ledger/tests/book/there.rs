//! Room set apart is paid for the time its machine was there, and what the
//! leases of a member came to is kept.

use super::*;

/// Member 1 rents the terabyte of member 0 for `periods`, a quarter of the
/// price being for the room itself.
fn rented(world: &mut World, periods: u8) -> [u8; 32] {
    world.terms.reserved_per_mille = 250;
    world.pay_in(1, 100 * KILO);
    let offer = world.offer();
    let take = world.take(offer, TB, periods);
    world.say(1, take, START).unwrap()
}

const fn count(lease: [u8; 32], period: u32, used: u64) -> Entry {
    Entry::Count {
        lease,
        period,
        used,
    }
}

fn there(period: u32, leases: &[([u8; 32], u16)]) -> Entry {
    Entry::There {
        period,
        leases: leases.to_vec(),
    }
}

/// THE ATTACK: a buyer has a terabyte kept for it and says it used nothing;
/// a host is off half the month and says it was full. Sabotages: leave the
/// room itself out of the price; pay it whatever the probes found.
#[test]
fn red_team_room_set_apart_is_paid_for_the_time_its_machine_was_there() {
    let first = period_of(START);
    let full = whole(TB, PERIOD);
    let price = 4 * KILO;
    for (found, buyer_says, earns) in [
        (1000, full, price),
        (1000, 0, price / 4),
        (500, full / 2, price / 8 + price * 3 / 8),
        (0, 0, 0),
    ] {
        let mut world = World::new();
        let lease = rented(&mut world, 1);
        let ends = START + PERIOD;
        world.say(0, count(lease, first, full), ends).unwrap();
        world.say(1, count(lease, first, buyer_says), ends).unwrap();
        assert_eq!(world.free(0), 0, "paid before anybody looked");
        world
            .cashier(there(first, &[(lease, found)]), ends)
            .unwrap();
        let earned = world.free(0);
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

/// THE ATTACK: a host makes sure nobody can probe it, is off, and says its
/// room was full. It is paid for what was kept and nothing else, once those
/// who probe had their time. Sabotages: take its word for the room itself;
/// wait for ever for those who probe.
#[test]
fn red_team_a_host_nobody_could_probe_is_not_paid_for_room_set_apart() {
    let first = period_of(START);
    let ends = START + PERIOD;
    let most = whole(TB, PERIOD);
    for (buyer_says, earns) in [(0, 0), (most / 2, 2 * KILO), (most, 4 * KILO)] {
        let mut world = World::new();
        let lease = rented(&mut world, 1);
        world.say(0, count(lease, first, most), ends).unwrap();
        world.say(1, count(lease, first, buyer_says), ends).unwrap();
        let settle = Entry::Settle {
            lease,
            period: first,
        };
        assert!(world.say(0, settle.clone(), ends + GRACE - 1).is_err());
        world.say(0, settle, ends + GRACE).unwrap();
        let net = earns - earns / 10;
        let earned = world.free(0);
        assert!((net.saturating_sub(20)..=net).contains(&earned), "{earned}");
    }
}

/// Sabotages: let a member say it; have it said again; of a period that runs.
#[test]
fn red_team_only_the_cashier_says_who_was_there_and_once() {
    let mut world = World::new();
    let lease = rented(&mut world, 2);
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
}

/// The house is held to it like anybody. Sabotage: pay it the whole month.
#[test]
fn red_team_the_house_is_not_paid_for_the_time_it_was_off() {
    let mut world = World::new();
    world.terms.reserved_per_mille = 250;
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
    world.say(0, count(lease, first, 0), ends).unwrap();
    world.cashier(there(first, &[(lease, 800)]), ends).unwrap();
    assert_eq!((world.free(0), world.free(1)), (4 * KILO, 16 * KILO));
}

/// What others see of a member before they deal with it. Sabotages: forget
/// that the host left; that the two sides did not agree; count as kept a month
/// it was away, or a minute.
#[test]
fn red_team_a_host_that_leaves_or_is_disputed_is_known_for_it() {
    let mut world = World::new();
    let lease = rented(&mut world, 3);
    let running = |world: &World| {
        let row = world.rows.range(LEASES.to_vec()..).next();
        row.and_then(|(key, _)| key.starts_with(LEASES).then(|| named(key).unwrap()))
    };
    assert_eq!(running(&world), Some(lease));
    let first = period_of(START);
    let full = whole(TB, PERIOD);
    // There all along, then most of the time away.
    for (month, (buyer_says, found)) in (0..).zip([(full, 1000), (full / 2, 499)]) {
        let ends = START + (u64::from(month) + 1) * PERIOD;
        let period = first + month;
        world.say(0, count(lease, period, full), ends).unwrap();
        world
            .say(1, count(lease, period, buyer_says), ends)
            .unwrap();
        world
            .cashier(there(period, &[(lease, found)]), ends)
            .unwrap();
    }
    let ends = START + 2 * PERIOD + 60;
    world.say(0, Entry::End { lease }, ends).unwrap();
    for who in [0, 1] {
        world.say(who, count(lease, first + 2, 0), ends).unwrap();
    }
    world
        .cashier(there(first + 2, &[(lease, 1000)]), ends)
        .unwrap();
    let record = |who: usize| {
        let who = world.members[who].user_id();
        world.book().record(who).unwrap()
    };
    let (host, buyer) = (record(0), record(1));
    assert_eq!((host.kept, host.left, host.disputed), (1, 1, 1));
    assert_eq!((buyer.rented, buyer.left, buyer.disputed), (3, 0, 1));
    assert_eq!(running(&world), None, "listed though it is closed");
}
