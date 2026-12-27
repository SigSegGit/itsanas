//! People who would gain from a promise they do not keep: a price nobody can
//! hold, a contract left for a dearer one, a fault that is none. Each does its
//! worst here, and has less at the end than if it had been honest.

use super::*;
use itsanas_ledger::book::Lease;

const DAY: u64 = 86_400;

/// Two copies, 5 000 tokens for both of a terabyte: 2 500 a place. Member 1
/// buys; the others host, and all have tokens.
fn world() -> World {
    let mut world = World::new();
    world.terms.copies = 2;
    world.terms.stake_per_mille = 250;
    world.terms.unbacked = 0;
    let more = (4..8).map(|n| UserKeys::derive(&MasterSecret::from_bytes([n; 32])));
    world.members.extend(more);
    for who in 0..8 {
        world.pay_in(who, 100 * KILO);
    }
    let tariff = Tariff {
        host: world.members[7].user_id(),
        bands: vec![Band {
            from: 0,
            price: 5 * KILO,
        }],
        year_off_per_mille: 0,
    };
    world
        .cashier(Entry::Tariff { tariff, turn: 0 }, START)
        .unwrap();
    world
}

fn offer(world: &mut World, who: usize, price: Amount, now: u64) -> Result<[u8; 32], BookError> {
    world.nonce += 1;
    let entry = Entry::Offer {
        device: DeviceKeys::from_seed(&SecretBytes::new([u8::try_from(who).unwrap() + 40; 32]))
            .device_id(),
        bytes: TB,
        price: Price::Asked(price),
        until_unix: now + 40 * PERIOD,
        nonce: world.nonce,
    };
    world.say(who, entry, now)
}

fn rent(world: &mut World, offers: [[u8; 32]; 2], periods: u8) -> Result<[u8; 32], BookError> {
    let mut take = world.take(offers[0], TB, periods);
    if let Entry::Take {
        offers: places,
        most,
        renews,
        ..
    } = &mut take
    {
        *places = offers.to_vec();
        *most = Amount::MAX;
        *renews = true;
    }
    world.say(1, take, START)
}

/// All that member `who` has, whatever it is set aside for.
fn has(world: &World, who: usize) -> Amount {
    let wallet = world.book().wallet(world.members[who].user_id()).unwrap();
    wallet.free + wallet.held + wallet.caution
}

fn free(world: &World, who: usize) -> Amount {
    world.free(who)
}

fn lease(world: &World, id: &[u8; 32]) -> Lease {
    world.book().lease(id).unwrap().unwrap()
}

/// The leases of the buyer that run, and who hosts each.
fn copies(world: &World, now: u64) -> Vec<(usize, [u8; 32])> {
    let wallet = world.book().wallet(world.members[1].user_id()).unwrap();
    let all = wallet.leases.iter().map(|id| (*id, lease(world, id)));
    let mut all: Vec<_> = all
        .filter(|(_, lease)| now < lease.until_unix)
        .map(|(id, lease)| {
            let mut members = world.members.iter();
            let host = members.position(|it| it.user_id() == lease.host);
            (host.unwrap(), id)
        })
        .collect();
    all.sort_unstable();
    all
}

fn failed(world: &mut World, id: [u8; 32], now: u64) {
    let entry = Entry::Failed { leases: vec![id] };
    world.cashier(entry, now).unwrap();
}

fn replaced(
    world: &mut World,
    lease: [u8; 32],
    offer: [u8; 32],
    now: u64,
) -> Result<[u8; 32], BookError> {
    world.cashier(Entry::Replace { lease, offer }, now)
}

/// THE ATTACK (Nicolas, 2026-12-26): somebody offers room for next to nothing,
/// rents it under another name for a year, vanishes, and asks for a real host
/// at that price. It has paid for that host itself, before it began; one that
/// cannot is not rented from. Whatever becomes of it, nobody else pays.
/// Sabotages: ask nothing at stake; have the pot pay what is missing.
#[test]
fn red_team_a_false_offer_pays_for_its_own_replacement() {
    // Member 0 is false, and so is the buyer; 2 and 3 are honest.
    let mut world = world();
    let false_one = offer(&mut world, 0, KILO / 10, START).unwrap();
    let honest = [2, 3].map(|who| offer(&mut world, who, 2_500 * TOKEN, START).unwrap());
    let before = has(&world, 0) + has(&world, 1);
    let id = rent(&mut world, [false_one, honest[0]], 12).unwrap();
    let staked = lease(&world, &id);
    // What a year elsewhere costs beyond its price: 1.25 of the usual, less it.
    assert!(
        staked.caution + 100 >= 12 * (3_125 - 100) * TOKEN,
        "{staked:?}"
    );
    let gone = START + 2 * DAY;
    failed(&mut world, id, gone);
    let paid = free(&world, 1);
    replaced(&mut world, id, honest[1], gone).unwrap();
    assert!(
        free(&world, 1) >= paid,
        "the buyer paid for a host that left"
    );
    let hosts: Vec<_> = copies(&world, gone).iter().map(|(host, _)| *host).collect();
    assert_eq!(hosts, [2, 3]);
    // To the end of the year: the two of them had two real copies, and paid
    // more than an honest buyer would have.
    settle_all(&mut world, 12);
    let spent = before - has(&world, 0) - has(&world, 1);
    assert!(
        spent >= 2 * 12 * 2_500 * TOKEN - 200 * KILO / 100,
        "{spent}"
    );

    // With nothing to lose it is not rented from.
    let mut world = self::world();
    let poor = offer(&mut world, 0, KILO / 10, START).unwrap();
    let honest = offer(&mut world, 2, 2_500 * TOKEN, START).unwrap();
    let ask = Entry::Cash {
        amount: 90 * KILO,
        currency: Currency::Eur,
        nonce: 1,
    };
    world.say(0, ask, START).unwrap();
    assert!(rent(&mut world, [poor, honest], 12).is_err(), "on its word");
}

/// Say of every period up to `months` that every room was there.
fn settle_all(world: &mut World, months: u32) {
    for month in 0..months {
        let period = period_of(START) + month;
        let ends = START + u64::from(month + 1) * PERIOD;
        let rows = world.rows.range(LEASES.to_vec()..);
        let all = rows.take_while(|(key, _)| key.starts_with(LEASES));
        let leases = all.map(|(key, _)| (named(key).unwrap(), 1000)).collect();
        let _ = world.cashier(Entry::There { period, leases }, ends);
    }
}

/// THE ATTACK: the buyer takes what an honest host whose disk died had at
/// stake: it ends the rent the day after, or before anybody is found.
/// Sabotage: give the buyer all that is left on the lease.
#[test]
fn red_team_no_buyer_ever_gets_what_a_host_lost() {
    for replace in [false, true] {
        let mut world = world();
        let cheap = offer(&mut world, 0, KILO, START).unwrap();
        let others = [2, 3].map(|who| offer(&mut world, who, 2_500 * TOKEN, START).unwrap());
        let before = free(&world, 1);
        let id = rent(&mut world, [cheap, others[0]], 12).unwrap();
        let at = START + 8 * DAY;
        failed(&mut world, id, at);
        if replace {
            replaced(&mut world, id, others[1], at).unwrap();
        }
        let named = copies(&world, at)[0].1;
        let end = Entry::End {
            lease: named,
            moves: false,
        };
        world.say(1, end, at + DAY).unwrap();
        settle_all(&mut world, 1);
        assert_eq!(copies(&world, at + 2 * DAY), []);
        assert!(free(&world, 1) <= before, "it was paid to rent: {replace}");
        assert_eq!(world.book().totals().unwrap().backed, 0);
        assert!(world.book().totals().unwrap().pot > 10 * KILO, "{replace}");
    }
}

/// THE ATTACK: a host in a cheap contract says it has a fault, or leaves, or is
/// there a day in four, and lets the same room to somebody who pays more.
/// Whatever it does it has less than by staying, and until the day it had
/// agreed to, it lets nothing for more. Sabotages: let it offer at once; take
/// it for there; give it back what it had at stake.
#[test]
fn red_team_leaving_a_cheap_contract_brings_nothing() {
    let own = KILO;
    let honest = {
        let mut world = world();
        let places = [
            offer(&mut world, 0, own, START),
            offer(&mut world, 2, own, START),
        ];
        rent(&mut world, places.map(Result::unwrap), 6).unwrap();
        settle_all(&mut world, 6);
        has(&world, 0)
    };
    for way in ["says it", "is lost", "is seldom there", "is doubted"] {
        let mut world = world();
        let dear = offer(&mut world, 0, 3 * KILO, START).unwrap();
        let places = [
            offer(&mut world, 0, own, START),
            offer(&mut world, 2, own, START),
        ];
        let id = rent(&mut world, places.map(Result::unwrap), 6).unwrap();
        let mut at = START + 10 * DAY;
        let moves = way == "is doubted";
        match way {
            "is lost" => failed(&mut world, id, at),
            "is seldom there" => {
                at = START + PERIOD;
                world.seen(id, (period_of(START), 250), at);
            }
            _ => {
                let end = Entry::End { lease: id, moves };
                world.say(usize::from(moves), end, at).unwrap();
            }
        }
        assert_eq!(copies(&world, at).len(), 1, "{way}");
        // Its other offer is gone, a new one is refused, nor may it bid.
        assert!(world.book().offer(&dear).unwrap().is_none(), "{way}");
        assert!(offer(&mut world, 0, own + TOKEN, at).is_err(), "{way}");
        let same = offer(&mut world, 0, own, at);
        assert!(same.is_ok(), "{way}: it may keep others at that price");
        if !moves {
            assert!(
                has(&world, 0) < honest - 8 * KILO,
                "{way}: {}",
                has(&world, 0)
            );
        }
        let over = START + 6 * PERIOD;
        assert!(
            offer(&mut world, 0, 3 * KILO, over).is_ok(),
            "{way}: for ever"
        );
    }
}

/// THE ATTACK: the buyer says a host cannot be trusted, to have what it had at
/// stake, or a dearer host for nothing. Sabotage: take its word for a failure.
#[test]
fn red_team_a_buyers_word_costs_its_host_nothing_and_brings_it_nothing() {
    let mut world = world();
    let cheap = offer(&mut world, 0, KILO, START).unwrap();
    let others = [2, 3].map(|who| offer(&mut world, who, 2_500 * TOKEN, START).unwrap());
    let same = offer(&mut world, 4, KILO, START).unwrap();
    let host = has(&world, 0);
    let id = rent(&mut world, [cheap, others[0]], 12).unwrap();
    let doubt = Entry::End {
        lease: id,
        moves: true,
    };
    world.say(1, doubt, START + 60).unwrap();
    assert_eq!(has(&world, 0), host);
    assert_eq!(
        world
            .book()
            .wallet(world.members[0].user_id())
            .unwrap()
            .caution,
        0
    );
    let dearer = replaced(&mut world, id, others[1], START + 60);
    assert!(dearer.is_err(), "a dearer host, and nobody pays");
    replaced(&mut world, id, same, START + 60).unwrap();
}

/// Neither side says where a lost copy goes: one that could would have it at
/// its own second account, paid by the first host. Sabotage: take a member's
/// word for it.
#[test]
fn red_team_only_the_cashier_says_where_a_lost_copy_goes() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let its_own = offer(&mut world, 3, KILO, START).unwrap();
    let beside = offer(&mut world, 2, KILO, START).unwrap();
    let again = offer(&mut world, 0, KILO, START).unwrap();
    let id = rent(&mut world, places, 12).unwrap();
    let at = START + DAY;
    let entry = Entry::Replace {
        lease: id,
        offer: its_own,
    };
    assert!(world.cashier(entry.clone(), at).is_err(), "it runs");
    failed(&mut world, id, at);
    for who in 0..4 {
        assert!(world.say(who, entry.clone(), at).is_err(), "{who}");
    }
    let twice = replaced(&mut world, id, beside, at);
    assert!(twice.is_err(), "with the member that has the other");
    assert!(replaced(&mut world, id, again, at).is_err(), "back to it");
    replaced(&mut world, id, its_own, at).unwrap();
    assert!(world.cashier(entry, at).is_err(), "twice");
}

/// Hosts one after the other take a copy and lose it, each a little dearer:
/// their buyer pays the price of the first day all along. Sabotage: have the
/// buyer pay the difference.
#[test]
fn red_team_hosts_that_fail_one_after_the_other_cost_their_buyer_nothing() {
    let mut world = world();
    let prices = [1_000, 1_250, 1_600, 2_000, 2_500];
    let who = [0, 3, 4, 5, 6];
    let offers: Vec<_> = (0..5)
        .map(|at| offer(&mut world, who[at], prices[at] * TOKEN, START).unwrap())
        .collect();
    let beside = offer(&mut world, 2, 1_000 * TOKEN, START).unwrap();
    let before = has(&world, 1);
    let mut id = rent(&mut world, [offers[0], beside], 12).unwrap();
    for (month, next) in (1..).zip(&offers[1..]) {
        let period = period_of(START) + month - 1;
        let ends = START + u64::from(month) * PERIOD;
        let all = copies(&world, ends - 1);
        let leases = all.iter().map(|(_, id)| (*id, 1000)).collect();
        world
            .cashier(Entry::There { period, leases }, ends)
            .unwrap();
        failed(&mut world, id, ends + DAY);
        id = replaced(&mut world, id, *next, ends + 2 * DAY).unwrap();
        assert_eq!(lease(&world, &id).agreed_end, START + 12 * PERIOD);
    }
    settle_all(&mut world, 12);
    let paid = before - has(&world, 1);
    assert!(paid <= 24 * KILO, "{paid} for 24 000");
    assert!(paid > 22 * KILO, "{paid}: the days without are given back");
}

/// A copy nobody takes for what there is: its buyer has the rent not served
/// back, at once if it ends it, or at the end; the host's never. Sabotages:
/// look for ever; give the buyer what the host lost.
#[test]
fn red_team_a_copy_nobody_takes_is_given_back_its_rent() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let before = has(&world, 1);
    let id = rent(&mut world, places, 2).unwrap();
    failed(&mut world, id, START + DAY);
    let lapse = Entry::Lapse { leases: vec![id] };
    let ends = START + 2 * PERIOD;
    assert!(world.cashier(lapse.clone(), ends - 1).is_err(), "early");
    settle_all(&mut world, 2);
    if !lease(&world, &id).closed {
        world.cashier(lapse, ends).unwrap();
    }
    let paid = before - has(&world, 1);
    assert!((1_990 * TOKEN..=2 * KILO).contains(&paid), "{paid}");
    assert_eq!(world.book().totals().unwrap().backed, 0);
}

/// What its buyer agreed to a month is for all copies, and no renewal goes
/// past it: neither with a dearer host found meanwhile nor with another.
/// Sabotages: go on at whatever it costs; have one alone go on for ever.
#[test]
fn red_team_no_renewal_costs_more_than_was_agreed_to() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let dear = offer(&mut world, 3, 2_500 * TOKEN, START).unwrap();
    let cheap = offer(&mut world, 4, KILO, START).unwrap();
    let id = rent(&mut world, places, 1).unwrap();
    failed(&mut world, id, START + DAY);
    let next = replaced(&mut world, id, dear, START + DAY).unwrap();
    let ends = START + PERIOD;
    let last = ends - DAY;
    let extend = |lease| Entry::Extend {
        lease,
        until_unix: 0,
    };
    let twin = copies(&world, last)[0].1;
    assert_ne!(twin, next);
    world.cashier(extend(twin), last).unwrap();
    let beyond = world.cashier(extend(next), last);
    assert!(beyond.is_err(), "with the one that is too dear");
    let until = |world: &World| copies(world, ends).len();
    assert_eq!(until(&world), 1, "past what was agreed to");
    let paid = free(&world, 1);
    let over = replaced(&mut world, next, dear, last);
    assert!(over.is_err(), "back to the one that is too dear");
    // Another within it is found, before the first is gone.
    replaced(&mut world, next, cheap, last).unwrap();
    assert_eq!(until(&world), 2);
    assert!(paid - free(&world, 1) <= 1_040 * TOKEN);

    // Agreed to, the dearer one goes on.
    let mut world = self::world();
    let places = [0, 3].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let dear = offer(&mut world, 4, 2_500 * TOKEN, START).unwrap();
    let id = rent(&mut world, places, 1).unwrap();
    failed(&mut world, id, START + DAY);
    let next = replaced(&mut world, id, dear, START + DAY).unwrap();
    let yes = Entry::Renew {
        lease: next,
        on: true,
        agreed: 3_500 * TOKEN,
        turn: 0,
    };
    world.say(1, yes, last).unwrap();
    for (_, copy) in copies(&world, last) {
        world.cashier(extend(copy), last).unwrap();
    }
    assert_eq!(copies(&world, ends).len(), 2);
}

/// A member with no tokens hosts from its first day, at the usual price and a
/// little; what it earns is what it has at stake. Under that price, or for
/// more room, it shows what it would lose. Sabotages: let anything unbacked;
/// nothing at all.
#[test]
fn red_team_a_newcomer_hosts_a_little_and_no_more() {
    let mut world = world();
    world.terms.unbacked = TB / 10;
    let ask = |amount| Entry::Cash {
        amount,
        currency: Currency::Eur,
        nonce: 1,
    };
    world.say(0, ask(100 * KILO), START).unwrap();
    assert_eq!(world.free(0), 0);
    let fair = offer(&mut world, 0, 2_500 * TOKEN, START).unwrap();
    let under = offer(&mut world, 0, 2_400 * TOKEN, START).unwrap();
    let beside = offer(&mut world, 2, 2_500 * TOKEN, START).unwrap();
    let rent = |world: &mut World, place, bytes| {
        let mut take = world.take(place, bytes, 3);
        if let Entry::Take { offers, most, .. } = &mut take {
            offers.push(beside);
            *most = Amount::MAX;
        }
        world.say(1, take, START)
    };
    assert!(rent(&mut world, fair, TB / 5).is_err(), "too much at once");
    assert!(rent(&mut world, under, TB / 10).is_err(), "for less");
    let id = rent(&mut world, fair, TB / 10).unwrap();
    assert!(rent(&mut world, fair, TB / 10).is_err(), "a second time");
    let ends = START + PERIOD;
    world.seen(id, (period_of(START), 1000), ends);
    let kept = lease(&world, &id);
    assert_eq!(world.free(0) + kept.caution, 225 * TOKEN - 1, "its month");
    assert!(kept.caution >= 124 * TOKEN, "{kept:?}");
    // It has kept its word a month: twice as much from then on.
    assert_eq!(
        world
            .book()
            .record(world.members[0].user_id())
            .unwrap()
            .kept,
        1
    );
}

/// THE ATTACK: win what is asked for with a price nobody can hold. A bid is as
/// good as what stands behind it, which comes back when somebody asks less.
/// Sabotages: take a bid on its word; keep what an outbid one had at stake.
#[test]
fn red_team_a_bid_stands_on_what_its_host_would_lose() {
    let mut world = world();
    world.nonce += 1;
    let want = Entry::Want {
        copies: 2,
        bytes: TB,
        periods: 12,
        ceiling: 4 * KILO,
        fit: Fit::default(),
        closes_unix: START + 3_600,
        renews: false,
        nonce: world.nonce,
    };
    let want = world.say(1, want, START).unwrap();
    let who = [0, 2, 3];
    let offers = who.map(|who| offer(&mut world, who, 4 * KILO, START).unwrap());
    let bid = |world: &mut World, at: usize, price| {
        let offer = offers[at];
        world.say(
            who[at],
            Entry::Bid {
                want,
                offer,
                price,
                instead: None,
            },
            START,
        )
    };
    let staked = |world: &World, at: usize| 100 * KILO - world.free(who[at]);
    bid(&mut world, 0, KILO / 10).unwrap();
    assert!(staked(&world, 0) > 36 * KILO);
    bid(&mut world, 1, 3 * KILO).unwrap();
    assert!(staked(&world, 1) > 0);
    bid(&mut world, 2, 2 * KILO).unwrap();
    assert_eq!(staked(&world, 1), 0, "outbid, and still held to it");
    let ask = Entry::Cash {
        amount: 99 * KILO,
        currency: Currency::Eur,
        nonce: 1,
    };
    world.say(2, ask, START).unwrap();
    assert!(bid(&mut world, 1, KILO).is_err(), "on its word");
    world.say(1, Entry::Close { want }, START + 3_600).unwrap();
    assert_eq!(copies(&world, START + 3_600).len(), 2);
    assert!(staked(&world, 0) > 36 * KILO, "bound by nothing");
}

/// A copy lost and found by nobody while its time was paid is looked for again
/// once the rent goes on: two were agreed to, and one is not two. Sabotage:
/// forget it at the end of what was paid.
#[test]
fn red_team_a_rent_never_settles_for_one_copy() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let id = rent(&mut world, places, 1).unwrap();
    failed(&mut world, id, START + 10 * DAY);
    let ends = START + PERIOD;
    let other = copies(&world, ends - 1)[0].1;
    let extend = Entry::Extend {
        lease: other,
        until_unix: 0,
    };
    world.cashier(extend, ends - DAY).unwrap();
    let lapse = Entry::Lapse { leases: vec![id] };
    world.cashier(lapse, ends).unwrap();
    let late = ends + 5 * DAY;
    let sought = world.book().sought(&id, &lease(&world, &id), late).unwrap();
    let sought = sought.expect("one copy for ever");
    assert!(!sought.paid && sought.until_unix == ends + PERIOD);
    assert!(sought.most <= KILO * 25 / 30 + 1, "{sought:?}");
    let found = offer(&mut world, 3, 900 * TOKEN, late).unwrap();
    replaced(&mut world, id, found, late).unwrap();
    assert_eq!(copies(&world, late).len(), 2);
}

/// Both hosts say they stop at the end: a rent that was to go on does, with
/// others, within what was agreed to; one that was not does not. Sabotage:
/// look only while another goes on.
#[test]
fn red_team_two_hosts_that_stop_do_not_end_a_rent_that_goes_on() {
    for goes_on in [true, false] {
        let mut world = world();
        let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
        let others = [3, 4].map(|who| offer(&mut world, who, KILO, START).unwrap());
        rent(&mut world, places, 1).unwrap();
        let last = START + PERIOD - DAY;
        let all = copies(&world, last);
        for (host, id) in &all {
            world.say(*host, renewed(*id, false, 0), last).unwrap();
        }
        if !goes_on {
            world.say(1, renewed(all[0].1, false, 0), last).unwrap();
        }
        for ((_, id), other) in all.iter().zip(others) {
            assert_eq!(replaced(&mut world, *id, other, last).is_ok(), goes_on);
        }
        let next = copies(&world, START + PERIOD);
        let next: Vec<_> = next.iter().map(|(host, _)| *host).collect();
        assert_eq!(next, if goes_on { vec![3, 4] } else { vec![] });
    }
}

/// What a host is due is the same whoever speaks first of its month: its
/// buyer's rent, never what it lost. Nor does a buyer that doubts a host take
/// what that one has earned. Sabotages: pay it from what is left of both; let
/// the next one have what is owed.
#[test]
fn red_team_a_month_served_is_paid_by_who_was_served() {
    let ends = START + PERIOD;
    let paid = [true, false].map(|first| {
        let mut world = world();
        let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
        let id = rent(&mut world, places, 12).unwrap();
        let there = Entry::There {
            period: period_of(START),
            leases: vec![(id, 1000)],
        };
        if first {
            world.cashier(there.clone(), ends).unwrap();
        }
        failed(&mut world, id, ends + 60);
        if !first {
            world.cashier(there, ends + 60).unwrap();
        }
        let left = lease(&world, &id);
        assert_eq!(left.paid, lease(&world, &id).a_period());
        left.held
    });
    assert_eq!(paid[0], paid[1], "the buyer pays less when it is said late");

    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let dear = offer(&mut world, 3, 2_500 * TOKEN, START).unwrap();
    let cheap = offer(&mut world, 4, KILO, START).unwrap();
    let id = rent(&mut world, places, 2).unwrap();
    failed(&mut world, id, START + DAY);
    let honest = replaced(&mut world, id, dear, START + DAY).unwrap();
    world.seen(honest, (period_of(START), 1000), ends);
    let had = has(&world, 3);
    let at = ends + 20 * DAY;
    let doubt = Entry::End {
        lease: honest,
        moves: true,
    };
    world.say(1, doubt, at).unwrap();
    replaced(&mut world, honest, cheap, at).unwrap();
    world.seen(honest, (period_of(START) + 1, 1000), at);
    let earned = has(&world, 3) - had;
    let due = 2_500 * TOKEN * 20 / 30 * 9 / 10;
    assert!(earned.abs_diff(due) < 10, "{earned} of {due}");
}

/// THE ATTACK: pay a year of the house's for its price, doubt each copy and end
/// the rent: a year cut short costs what its months do, however it is said; and
/// a copy of the house that stands in for another host never had that year.
/// Sabotages: ask it of a plain end alone; count the months before it came.
#[test]
fn red_team_a_year_cut_short_costs_its_months_however_it_is_said() {
    let house = |world: &mut World, machine: u8| {
        world.nonce += 1;
        let entry = Entry::Offer {
            device: DeviceKeys::from_seed(&SecretBytes::new([machine; 32])).device_id(),
            bytes: TB,
            price: Price::House,
            until_unix: START + 40 * PERIOD,
            nonce: world.nonce,
        };
        world.say(7, entry, START).unwrap()
    };
    let yearly = || {
        let mut world = world();
        let tariff = Tariff {
            host: world.members[7].user_id(),
            bands: vec![Band {
                from: 0,
                price: 5 * KILO,
            }],
            year_off_per_mille: 200,
        };
        world
            .cashier(Entry::Tariff { tariff, turn: 0 }, START)
            .unwrap();
        world
    };
    let at = START + 6 * PERIOD;
    // Whether it doubts them, whether they are had elsewhere, and for how many
    // months it goes on then.
    let ways = [
        (false, false, 0),
        (true, false, 0),
        (true, true, 0),
        (false, false, 2),
        (true, true, 2),
    ];
    let spent = ways.map(|(doubts, moved, later)| {
        let mut world = yearly();
        let places = [90, 91].map(|machine| house(&mut world, machine));
        let others = [92, 93].map(|machine| house(&mut world, machine));
        let id = rent(&mut world, places, 12).unwrap();
        let end = |lease, moves| Entry::End { lease, moves };
        settle_all(&mut world, 6);
        let mut last = id;
        if doubts {
            for ((_, id), other) in copies(&world, at).into_iter().zip(others) {
                world.say(1, end(id, true), at).unwrap();
                if moved {
                    last = replaced(&mut world, id, other, at).unwrap();
                }
            }
        }
        settle_all(&mut world, 6 + later);
        let at = at + u64::from(later) * PERIOD;
        world.say(1, end(last, false), at).unwrap();
        100 * KILO - world.free(1)
    });
    assert_eq!(spent[0], spent[1]);
    assert!(spent[0].abs_diff(spent[2]) < 10, "{spent:?}");
    assert!(spent[3].abs_diff(spent[4]) < 10, "{spent:?}");
    assert!(spent[0] >= 2 * 6 * 2_500 * TOKEN - 100, "{spent:?}");

    // The year over, one copy lapsed and is had again for the next: what the
    // first year came to is not asked in the second.
    let mut world = yearly();
    let places = [90, 91].map(|machine| house(&mut world, machine));
    let other = house(&mut world, 92);
    let id = rent(&mut world, places, 12).unwrap();
    settle_all(&mut world, 6);
    let doubt = Entry::End {
        lease: id,
        moves: true,
    };
    world.say(1, doubt, at).unwrap();
    let last = START + 12 * PERIOD - DAY / 2;
    let (_, twin) = copies(&world, last)[0];
    let extend = Entry::Extend {
        lease: twin,
        until_unix: 0,
    };
    world.cashier(extend, last).unwrap();
    let next = replaced(&mut world, id, other, last).unwrap();
    assert_eq!(lease(&world, &next).owes_house, 0, "asked for again");

    let mut world = yearly();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let stands_in = house(&mut world, 90);
    let id = rent(&mut world, places, 12).unwrap();
    settle_all(&mut world, 9);
    let at = START + 9 * PERIOD;
    failed(&mut world, id, at);
    let next = replaced(&mut world, id, stands_in, at).unwrap();
    let before = world.free(1);
    let end = Entry::End {
        lease: next,
        moves: false,
    };
    world.say(1, end, at + 60).unwrap();
    settle_all(&mut world, 10);
    let back = world.free(1) - before;
    assert!(back > 5_990 * TOKEN, "{back} of the 6 000 of both");
}

/// THE ATTACK: a bid made before leaving a cheaper lease, or won over the price
/// of the offer it is in, goes on under the cap. Sabotage: look at the cap only
/// when something is offered.
#[test]
fn red_team_no_bid_made_before_gets_round_the_cap() {
    let mut world = world();
    let cheap = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let id = rent(&mut world, cheap, 6).unwrap();
    world.nonce += 1;
    let want = Entry::Want {
        copies: 2,
        bytes: TB,
        periods: 1,
        ceiling: 4 * KILO,
        fit: Fit::default(),
        closes_unix: START + 3_600,
        renews: false,
        nonce: world.nonce,
    };
    let want = world.say(1, want, START).unwrap();
    for who in [0, 3] {
        let offer = offer(&mut world, who, KILO, START).unwrap();
        let price = 3 * KILO;
        world
            .say(
                who,
                Entry::Bid {
                    want,
                    offer,
                    price,
                    instead: None,
                },
                START,
            )
            .unwrap();
    }
    let leave = Entry::End {
        lease: id,
        moves: false,
    };
    world.say(0, leave, START + 60).unwrap();
    world.say(1, Entry::Close { want }, START + 3_600).unwrap();
    let hosts: Vec<_> = copies(&world, START + 3_600)
        .iter()
        .map(|(host, _)| *host)
        .collect();
    assert_eq!(hosts, [2], "it lets dearer than what it left");
}

/// THE ATTACK: a hundred leases of crumbs with oneself, and terabytes are let
/// on one's word the month after. A month kept is one. Sabotage: count leases.
#[test]
fn red_team_a_month_kept_is_one_however_many_leases() {
    let mut world = world();
    world.terms.unbacked = TB / 10;
    let places = [0, 2].map(|who| offer(&mut world, who, 2_500 * TOKEN, START).unwrap());
    for _ in 0..10 {
        let mut take = world.take(places[0], TB / 100, 1);
        if let Entry::Take { offers, most, .. } = &mut take {
            offers.push(places[1]);
            *most = Amount::MAX;
        }
        world.say(1, take, START).unwrap();
    }
    settle_all(&mut world, 1);
    let kept = world.book().record(world.members[0].user_id()).unwrap();
    assert_eq!(kept.kept, 1);
}

/// THE ATTACK (on nobody's part): a rent whose hosts all stopped is over, and
/// comes back by itself when its buyer has rented elsewhere: it pays for two.
/// Sabotage: look for one that is over.
#[test]
fn red_team_a_rent_that_is_over_does_not_come_back() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let other = offer(&mut world, 3, KILO, START).unwrap();
    rent(&mut world, places, 1).unwrap();
    let ends = START + PERIOD;
    let had = copies(&world, START);
    let stop = |world: &mut World, (host, lease)| {
        let no = Entry::Renew {
            lease,
            on: false,
            agreed: 0,
            turn: 0,
        };
        world.say(host, no, START + DAY).unwrap();
    };
    for copy in &had {
        stop(&mut world, *copy);
    }
    let sought = |world: &World, now| {
        let book = world.book();
        let found = had.iter().map(|(_, id)| {
            let lease = book.lease(id).unwrap().unwrap();
            book.sought(id, &lease, now).unwrap().is_some()
        });
        found.filter(|found| *found).count()
    };
    assert_eq!(
        sought(&world, ends - DAY),
        2,
        "in time, it goes on elsewhere"
    );
    settle_all(&mut world, 1);
    let paid = free(&world, 1);
    for now in [ends, ends + DAY, ends + 20 * DAY] {
        assert_eq!(sought(&world, now), 0, "it is looked for again");
        for (_, id) in &had {
            assert!(replaced(&mut world, *id, other, now).is_err());
        }
    }
    assert_eq!(free(&world, 1), paid);
}

/// One copy stops and its twin would go on: what is looked for is within what
/// the twin leaves, whichever is asked about first, and the twin goes on after
/// as before. Sabotage: count only the copies that went on already.
#[test]
fn red_team_a_copy_that_stops_does_not_take_the_price_of_its_twin() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let dear = offer(&mut world, 3, 1_900 * TOKEN, START).unwrap();
    let fair = offer(&mut world, 4, 900 * TOKEN, START).unwrap();
    rent(&mut world, places, 1).unwrap();
    let last = START + PERIOD - DAY;
    let [(_, stays), (host, stops)] = copies(&world, START)[..] else {
        panic!("two copies")
    };
    let no = Entry::Renew {
        lease: stops,
        on: false,
        agreed: 0,
        turn: 0,
    };
    world.say(host, no, last).unwrap();
    assert!(replaced(&mut world, stops, dear, last).is_err());
    assert!(
        replaced(&mut world, stays, fair, last).is_err(),
        "it stands"
    );
    replaced(&mut world, stops, fair, last).unwrap();
    let extend = Entry::Extend {
        lease: stays,
        until_unix: 0,
    };
    world.cashier(extend, last).unwrap();
    assert_eq!(copies(&world, START + PERIOD).len(), 2);
}

/// A host fails, a dearer one takes over, and its buyer agrees to that price
/// for later: the month the first was to pay is still paid by the first.
/// Sabotage: pay the whole of it at the new price once it goes on.
#[test]
fn red_team_agreeing_to_more_later_costs_nothing_now() {
    let mut world = world();
    let places = [0, 2].map(|who| offer(&mut world, who, KILO, START).unwrap());
    let dear = offer(&mut world, 3, 2_500 * TOKEN, START).unwrap();
    let before = has(&world, 1);
    let id = rent(&mut world, places, 1).unwrap();
    failed(&mut world, id, START + DAY);
    let next = replaced(&mut world, id, dear, START + DAY).unwrap();
    let ends = START + PERIOD;
    let yes = Entry::Renew {
        lease: next,
        on: true,
        agreed: 3_500 * TOKEN,
        turn: 0,
    };
    world.say(1, yes, ends - DAY).unwrap();
    for (_, lease) in copies(&world, ends - DAY) {
        let extend = Entry::Extend {
            lease,
            until_unix: 0,
        };
        world.cashier(extend, ends - DAY).unwrap();
    }
    settle_all(&mut world, 1);
    let end = Entry::End {
        lease: next,
        moves: false,
    };
    world.say(1, end, ends).unwrap();
    settle_all(&mut world, 2);
    let paid = before - has(&world, 1);
    assert!(paid <= 2 * KILO + TOKEN, "{paid} for a month at 2 000");
    assert!(paid > 1_900 * TOKEN, "{paid}");
}

/// The cashier put a copy with the house, which its buyer never chose: ending
/// the rent gives back all that was not served. And one machine of the house
/// that fails leaves its others to go on with. Sabotages: ask the discount of
/// a year back; take the house for one machine.
#[test]
fn red_team_the_house_asks_nothing_back_for_a_year_nobody_bought() {
    const HOUSE: usize = 7;
    let mut world = world();
    let turn = world.book().posted().unwrap().turn;
    let tariff = Tariff {
        host: world.members[HOUSE].user_id(),
        bands: vec![Band {
            from: 0,
            price: 5 * KILO,
        }],
        year_off_per_mille: 200,
    };
    world
        .cashier(Entry::Tariff { tariff, turn }, START)
        .unwrap();
    let places = [0, 2].map(|who| offer(&mut world, who, 2 * KILO, START).unwrap());
    let of_house = [50, 51].map(|device| {
        world.nonce += 1;
        let entry = Entry::Offer {
            device: DeviceKeys::from_seed(&SecretBytes::new([device; 32])).device_id(),
            bytes: TB,
            price: Price::House,
            until_unix: START + 40 * PERIOD,
            nonce: world.nonce,
        };
        world.say(HOUSE, entry, START).unwrap()
    });
    let id = rent(&mut world, places, 12).unwrap();
    failed(&mut world, id, START + DAY);
    let first = replaced(&mut world, id, of_house[0], START + DAY).unwrap();
    let owed = |world: &World, id| lease(world, id).owed_if_ended(START + 150 * DAY);
    assert_eq!(owed(&world, &first), 0, "a year it did not buy");
    failed(&mut world, first, START + 2 * DAY);
    let second = replaced(&mut world, first, of_house[1], START + 2 * DAY);
    assert_eq!(owed(&world, &second.unwrap()), 0);
}
