//! Room asked for, which whoever asks least keeps.

use super::*;

const HOUR: u64 = 3_600;

/// Member 1 wants a terabyte for a month, at 4 000 tokens at most, within the
/// hour.
fn want(world: &mut World) -> Entry {
    world.nonce += 1;
    Entry::Want {
        copies: 1,
        bytes: TB,
        periods: 1,
        ceiling: 4 * KILO,
        fit: Fit::default(),
        closes_unix: START + HOUR,
        renews: false,
        nonce: world.nonce,
    }
}

/// An offer of each member, whose room it bids with.
fn offers(world: &mut World) -> [[u8; 32]; 4] {
    [0, 1, 2, 3].map(|who| world.offer_of(who, 13))
}

const fn bid(offer: [u8; 32], want: [u8; 32], price: Amount) -> Entry {
    Entry::Bid {
        want,
        offer,
        price,
        instead: None,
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
    let offers = offers(&mut world);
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
        let entry = bid(offers[who], id, price);
        let said = world.say(who, entry, START + 60);
        assert_eq!(said.is_ok(), fits, "{who} at {price}: {said:?}");
    }
    assert!(world.say(1, Entry::Withdraw { id }, START + 60).is_err());
    let close = Entry::Close { want: id };
    let over = START + HOUR;
    assert!(world.say(2, close.clone(), over - 1).is_err(), "early");
    assert!(world.say(0, close.clone(), over).is_err(), "outbid");
    let late = bid(offers[0], id, KILO);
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
    let offers = offers(&mut world);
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
        let who = [0, 2][turn % 2];
        let entry = bid(
            offers[who],
            id,
            want.under(world.members[who].user_id(), None).unwrap(),
        );
        if world.say(who, entry, at).is_err() {
            break;
        }
        bids += 1;
        if want.closes_unix == want.latest_unix {
            break;
        }
    }
    assert!((5..60).contains(&bids), "{bids}");
    let over = START + 3 * HOUR;
    let entry = bid(offers[3], id, KILO);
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

/// THE ATTACK: win what others want by asking nothing for it, or with room
/// that is not there, or sold to another. Sabotages: take a bid at any price;
/// bid with room already set apart; leave it set apart when somebody asks
/// less.
#[test]
fn red_team_a_bid_is_for_a_price_and_with_room_that_is_there() {
    let mut world = World::new();
    world.pay_in(1, 20 * KILO);
    let ids = [0; 2].map(|_| {
        let ask = want(&mut world);
        world.say(1, ask, START).unwrap()
    });
    let offers = offers(&mut world);
    let short = world.offer_of(3, 1);
    let left = |world: &World, who: usize| world.book().offer(&offers[who]).unwrap().unwrap().left;
    for (who, offer, price, why) in [
        (0, offers[0], 0, "for nothing"),
        (0, offers[0], LEAST_PRICE - 1, "for next to nothing"),
        (0, offers[2], KILO, "with the room of another"),
        (0, ids[1], KILO, "with no room"),
        (3, short, KILO, "with room that ends before"),
    ] {
        let said = world.say(who, bid(offer, ids[0], price), START);
        assert!(said.is_err(), "{why}");
    }
    let at = |price| bid(offers[0], ids[0], price);
    world.say(0, at(3 * KILO), START).unwrap();
    assert_eq!(left(&world, 0), 0, "not set apart");
    let again = bid(offers[0], ids[1], 3 * KILO);
    assert!(world.say(0, again.clone(), START).is_err(), "bid twice");
    world.say(0, at(2 * KILO), START).unwrap();
    // Somebody asks less: that room is free again.
    let less = bid(offers[2], ids[0], KILO);
    world.say(2, less, START).unwrap();
    assert_eq!((left(&world, 0), left(&world, 2)), (TB, 0));
    world.say(0, again, START).unwrap();
    let over = START + HOUR;
    for id in ids {
        world.say(1, Entry::Close { want: id }, over).unwrap();
    }
    let lease = world.book().lease(&ids[0]).unwrap().unwrap();
    assert_eq!((lease.offer, left(&world, 2)), (offers[2], 0));

    // Closed so late that the offer no longer covers it: all comes back.
    let ask = want(&mut world);
    let id = world.say(1, ask, START).unwrap();
    let free = world.free(1);
    world.say(3, bid(offers[3], id, KILO), START).unwrap();
    let late = START + 12 * PERIOD + 60;
    world.say(1, Entry::Close { want: id }, late).unwrap();
    assert!(world.book().lease(&id).unwrap().is_none());
    assert!(world.free(1) > free + 3 * KILO && left(&world, 3) == TB);
}

/// A machine found without the room it let wins nothing with what is left of
/// the same room. Sabotage: look at the end of the offer alone.
#[test]
fn red_team_room_found_missing_wins_no_bid() {
    let mut world = World::new();
    world.pay_in(1, 20 * KILO);
    world.nonce += 1;
    let offer = Entry::Offer {
        device: world.cashier.device_id(),
        bytes: 2 * TB,
        price: Price::Asked(4 * KILO),
        until_unix: START + 13 * PERIOD,
        nonce: world.nonce,
    };
    let offer = world.say(0, offer, START).unwrap();
    let take = world.take(offer, TB, 1);
    let lease = world.say(1, take, START).unwrap();
    let ask = want(&mut world);
    let id = world.say(1, ask, START).unwrap();
    world.say(0, bid(offer, id, KILO), START).unwrap();
    let failed = Entry::Failed {
        leases: vec![lease],
    };
    world.cashier(failed, START + 60).unwrap();
    let over = START + HOUR;
    world.say(1, Entry::Close { want: id }, over).unwrap();
    assert!(world.book().lease(&id).unwrap().is_none(), "it won");
    assert!(world.book().offer(&offer).unwrap().is_none(), "still kept");
    let end = Entry::End {
        lease,
        moves: false,
    };
    world.say(1, end, over).unwrap();
    assert_eq!(world.free(1), 20 * KILO);
}

/// THE ATTACK: somebody with nothing bids the usual price on all there is, wins
/// it all, and each ends with nothing for its buyer. What it may keep with
/// nothing at stake is counted as it bids. Sabotage: count what it keeps alone.
#[test]
fn red_team_a_newcomer_does_not_bid_for_more_than_it_may_keep() {
    let mut world = World::new();
    world.terms.stake_per_mille = 250;
    world.terms.unbacked = TB;
    let host = world.members[3].user_id();
    let bands = vec![Band {
        from: 0,
        price: 2 * KILO,
    }];
    let tariff = Tariff {
        host,
        bands,
        year_off_per_mille: 0,
    };
    let tariff = Entry::Tariff { tariff, turn: 0 };
    world.cashier(tariff, START).unwrap();
    world.pay_in(1, 8 * KILO);
    let wants = [(); 2].map(|()| {
        let ask = want(&mut world);
        world.say(1, ask, START).unwrap()
    });
    // Two terabytes to let, and one may be had with nothing behind it.
    let offers = [(); 2].map(|()| world.offer_of(0, 13));
    let bids = |world: &mut World, at: usize| {
        let entry = bid(offers[at], wants[at], 3 * KILO);
        world.say(0, entry, START + 60)
    };
    bids(&mut world, 0).unwrap();
    assert!(bids(&mut world, 1).is_err(), "for more than it may keep");
    world
        .say(0, Entry::Close { want: wants[0] }, START + 2 * HOUR)
        .unwrap();
    let lease = world.book().lease(&wants[0]).unwrap();
    assert!(lease.is_some(), "its own bid counts against it");
}
