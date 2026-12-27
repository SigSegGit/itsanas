//! The same room in several places at once: one word of the buyer, copies with
//! as many members, or nothing at all.

use super::*;
use itsanas_ledger::book::Lease;

const HOUR: u64 = 3_600;

/// Two places at least, and the offers of members 0, 2 and 3.
fn world() -> (World, [[u8; 32]; 3]) {
    let mut world = World::new();
    world.terms.copies = 2;
    world.pay_in(1, 100 * KILO);
    let offers = [0, 2, 3].map(|who| world.offer_of(who, 13));
    (world, offers)
}

fn taking(world: &mut World, places: &[[u8; 32]]) -> Entry {
    let mut take = world.take(places[0], TB, 2);
    if let Entry::Take {
        offers,
        most,
        renews,
        ..
    } = &mut take
    {
        *offers = places.to_vec();
        *most *= places.len() as u64;
        *renews = true;
    }
    take
}

/// The leases of member 1 that run at `now`, by who hosts them.
fn running(world: &World, now: u64) -> Vec<(usize, [u8; 32], Lease)> {
    let book = world.book();
    let wallet = book.wallet(world.members[1].user_id()).unwrap();
    let mut out: Vec<_> = wallet
        .leases
        .iter()
        .map(|id| (*id, book.lease(id).unwrap().unwrap()))
        .filter(|(_, lease)| now < lease.until_unix)
        .map(|(id, lease)| {
            let mut members = world.members.iter();
            let host = members.position(|it| it.user_id() == lease.host);
            (host.unwrap(), id, lease)
        })
        .collect();
    out.sort_unstable_by_key(|(host, _, _)| *host);
    out
}

fn hosts(world: &World, now: u64) -> Vec<usize> {
    let running = running(world, now).into_iter();
    running.map(|(host, _, _)| host).collect()
}

/// THE ATTACK: one copy, or two with the same member, sold as two. Sabotages:
/// take one place; look at nobody twice; keep the first when the second fails;
/// agree to the price of one.
#[test]
fn red_team_room_is_rented_with_two_members_or_with_none() {
    let (mut world, offers) = world();
    let again = world.offer_of(0, 13);
    let before = world.free(1);
    let left = |world: &World, id: &[u8; 32]| world.book().offer(id).unwrap().unwrap().left;
    for (places, why) in [
        (vec![offers[0]], "one place"),
        (vec![offers[0], again], "twice with one member"),
        (vec![offers[0], offers[0]], "twice in one place"),
        (vec![offers[0], [9; 32]], "one of the two is gone"),
        (vec![offers[0]; 5], "five"),
    ] {
        let take = taking(&mut world, &places);
        assert!(world.say(1, take, START).is_err(), "{why}");
        assert_eq!((world.free(1), left(&world, &offers[0])), (before, TB));
    }
    let mut cheap = taking(&mut world, &offers[..2]);
    if let Entry::Take { most, .. } = &mut cheap {
        *most /= 2;
    }
    assert!(world.say(1, cheap, START).is_err(), "at the price of one");

    let take = taking(&mut world, &offers[..2]);
    let id = world.say(1, take, START).unwrap();
    let paid = before - world.free(1);
    assert!((16 * KILO - 100..=16 * KILO).contains(&paid), "{paid}");
    let had = running(&world, START);
    assert_eq!(hosts(&world, START), [0, 2]);
    assert!(
        had.iter()
            .all(|(_, _, lease)| lease.set == id && lease.copies == 2)
    );
}

/// One word of the buyer is for all its copies; that of a host is for its own.
/// Sabotages: stop or end the one named; let a host end the other's.
#[test]
fn red_team_the_buyer_says_once_what_is_for_every_copy() {
    let (mut world, offers) = world();
    let take = taking(&mut world, &offers[..2]);
    let id = world.say(1, take, START).unwrap();
    let renews = |world: &World| {
        let all = running(world, START).into_iter();
        all.map(|(_, _, lease)| (lease.renews, lease.declined))
            .collect::<Vec<_>>()
    };
    let other = running(&world, START)[1].1;
    let say = |lease, on| renewed(lease, on, 0);
    world.say(1, say(other, false), START).unwrap();
    assert_eq!(renews(&world), [(false, false); 2]);
    world.say(1, say(id, true), START).unwrap();
    world.say(2, say(other, false), START).unwrap();
    assert_eq!(renews(&world), [(true, false), (true, true)]);

    let end = |lease| Entry::End {
        lease,
        moves: false,
    };
    assert!(world.say(2, end(id), START + 60).is_err(), "not its own");
    world.say(2, end(other), START + 60).unwrap();
    assert_eq!(hosts(&world, START + 60), [0]);
    // The buyer wants no more: nor of the copy that was to be had elsewhere.
    let gone = |world: &World| world.book().lease(&other).unwrap().unwrap();
    let looked = |world: &World, at| {
        let gone = gone(world);
        world.book().sought(&other, &gone, at).unwrap().is_some()
    };
    assert!(looked(&world, START + 60));
    world.say(1, end(id), START + 120).unwrap();
    assert_eq!(hosts(&world, START + 120), [] as [usize; 0]);
    assert!(!looked(&world, START + 120), "it is rented again");
    let (mut world, offers) = self::world();
    let take = taking(&mut world, &offers[..2]);
    let id = world.say(1, take, START).unwrap();
    world.say(1, end(id), START + 60).unwrap();
    assert_eq!(
        hosts(&world, START + 60),
        [] as [usize; 0],
        "one is paid on"
    );
}

/// A copy lost goes on with a third member, never with the one that has the
/// other, whether or not the rent was to go on at its end: its time was paid.
/// Sabotages: take it anywhere; only when it was to go on at its end.
#[test]
fn red_team_a_lost_copy_goes_on_with_somebody_who_has_none() {
    for renewed in [true, false] {
        let (mut world, offers) = world();
        let beside = world.offer_of(0, 13);
        let mut take = taking(&mut world, &offers[..2]);
        if let Entry::Take { renews, .. } = &mut take {
            *renews = renewed;
        }
        let id = world.say(1, take, START).unwrap();
        let lost = running(&world, START)[1].1;
        let at = START + 86_400;
        let failed = Entry::Failed { leases: vec![lost] };
        world.cashier(failed, at).unwrap();
        assert_eq!(hosts(&world, at), [0]);
        let replace = |offer| Entry::Replace { lease: lost, offer };
        assert!(world.cashier(replace(beside), at).is_err(), "both with 0");
        // Nobody else for weeks: it is still to be had while its time runs.
        let at = at + 40 * 86_400;
        world.cashier(replace(offers[2]), at).unwrap();
        assert_eq!(hosts(&world, at), [0, 3]);
        let had = running(&world, at);
        assert!(
            had.iter()
                .all(|(_, _, lease)| lease.set == id && lease.copies == 2)
        );
    }
}

/// A copy is lost, the buyer stops the rent and lets it go on again: what
/// replaces the copy goes on like the other. Sabotage: change those that run
/// alone.
#[test]
fn red_team_a_copy_had_again_goes_on_like_the_one_beside_it() {
    let (mut world, offers) = world();
    let take = taking(&mut world, &offers[..2]);
    let id = world.say(1, take, START).unwrap();
    let lost = running(&world, START)[1].1;
    let failed = Entry::Failed { leases: vec![lost] };
    world.cashier(failed, START + 60).unwrap();
    for on in [false, true] {
        let renew = renewed(id, on, 0);
        world.say(1, renew, START + 60).unwrap();
        let gone = world.book().lease(&lost).unwrap().unwrap();
        assert_eq!(gone.renews, on);
        let sought = world.book().sought(&lost, &gone, START + 60).unwrap();
        assert!(sought.is_some(), "its time was paid");
    }
}

/// Asked for in two places, it is kept by the two members that ask least, or by
/// nobody. Sabotages: let one bid be enough; keep two bids of one member; put
/// out the best bid and not the dearest.
#[test]
fn red_team_two_members_win_or_nobody_does() {
    let ask = |world: &mut World| {
        world.nonce += 1;
        let want = Entry::Want {
            copies: 2,
            bytes: TB,
            periods: 1,
            ceiling: 4 * KILO,
            fit: Fit::default(),
            closes_unix: START + HOUR,
            renews: false,
            nonce: world.nonce,
        };
        world.say(1, want, START).unwrap()
    };
    let (mut world, offers) = world();
    let before = world.free(1);
    let want = ask(&mut world);
    let aside = before - world.free(1);
    assert!((8 * KILO - 100..=8 * KILO).contains(&aside), "{aside}");
    let bid = |at: usize, price| Entry::Bid {
        want,
        offer: offers[at],
        price,
        instead: None,
    };
    world.say(0, bid(0, 3 * KILO), START).unwrap();
    world.say(0, bid(0, 2 * KILO), START).unwrap();
    let close = Entry::Close { want };
    world.say(1, close, START + HOUR).unwrap();
    assert_eq!(
        hosts(&world, START + HOUR),
        [] as [usize; 0],
        "one copy for two"
    );
    assert_eq!(world.free(1), before);
    let left = |world: &World, at: usize| world.book().offer(&offers[at]).unwrap().unwrap().left;
    assert_eq!(left(&world, 0), TB, "its room is still set apart");

    let want = ask(&mut world);
    let bid = |at: usize, price| Entry::Bid {
        want,
        offer: offers[at],
        price,
        instead: None,
    };
    world.say(0, bid(0, KILO), START).unwrap();
    // There is room for a second, at the price of the ceiling.
    world.say(2, bid(1, 4 * KILO), START).unwrap();
    assert!(world.say(3, bid(2, 4 * KILO), START).is_err(), "no less");
    world.say(3, bid(2, 3 * KILO), START).unwrap();
    assert_eq!([0, 1, 2].map(|at| left(&world, at)), [0, TB, 0]);
    world.say(3, Entry::Close { want }, START + HOUR).unwrap();
    assert_eq!(hosts(&world, START + HOUR), [0, 3]);
    let paid = before - world.free(1);
    assert!(
        (4 * KILO - 100..=4 * KILO).contains(&paid),
        "each its price: {paid}"
    );
}

/// The house, which is one member, keeps two copies on two machines.
/// Sabotage: take two of its machines for one.
#[test]
fn the_house_keeps_two_copies_on_two_machines_and_never_on_one() {
    let (mut world, _) = world();
    let tariff = Tariff {
        host: world.members[0].user_id(),
        bands: vec![Band {
            from: 0,
            price: 5 * KILO,
        }],
        year_off_per_mille: 0,
    };
    world
        .cashier(Entry::Tariff { tariff, turn: 0 }, START)
        .unwrap();
    let mut house = |machine: u8| {
        world.nonce += 1;
        let entry = Entry::Offer {
            device: DeviceKeys::from_seed(&SecretBytes::new([machine; 32])).device_id(),
            bytes: 5 * TB,
            price: Price::House,
            until_unix: START + 13 * PERIOD,
            nonce: world.nonce,
        };
        world.say(0, entry, START).unwrap()
    };
    let [one, same, other] = [70, 70, 71].map(&mut house);
    for (places, fits) in [([one, same], false), ([one, other], true)] {
        let mut take = taking(&mut world, &places);
        if let Entry::Take { most, .. } = &mut take {
            *most = 20 * KILO;
        }
        assert_eq!(world.say(1, take, START).is_ok(), fits);
    }
}
