//! Leases that go on, and hosts that leave.

use super::*;

/// Member 1 rents a terabyte of member 0 for `periods`, and goes on if asked.
fn rent(world: &mut World, periods: u8, renews: bool) -> [u8; 32] {
    let offer = world.offer_of(0, 40);
    let mut take = world.take(offer, TB, periods);
    if let Entry::Take { renews: on, .. } = &mut take {
        *on = renews;
    }
    world.say(1, take, START).unwrap()
}

/// From the end the lease has (`World::in_turn`).
const fn extend(lease: [u8; 32]) -> Entry {
    Entry::Extend {
        lease,
        until_unix: 0,
    }
}

fn counted(world: &mut World, lease: [u8; 32], period: u32, at: u64) {
    world.seen(lease, (period, 1000), at);
}

/// A subscription: paid again in its last days, by the machine of either side,
/// at the price it has, until one of them says no. Sabotages: let it be paid
/// again at any time; go on though the host declined.
#[test]
fn red_team_a_lease_goes_on_only_in_its_last_days_and_while_both_would() {
    let mut world = World::new();
    world.pay_in(1, 13 * KILO);
    let lease = rent(&mut world, 1, true);
    let ends = START + PERIOD;
    let extend = extend(lease);
    let last = ends - EXTENDS_WITHIN;
    assert!(world.say(0, extend.clone(), last - 1).is_err(), "early");
    assert!(world.say(2, extend.clone(), last).is_err(), "a stranger");
    let renew = |on| Entry::Renew { lease, on, turn: 0 };
    world.say(0, renew(false), last).unwrap();
    assert!(world.say(1, extend.clone(), last).is_err(), "declined");
    world.say(0, renew(true), last).unwrap();
    world.say(1, renew(false), last).unwrap();
    assert!(world.say(0, extend.clone(), last).is_err(), "stopped");
    world.say(1, renew(true), last).unwrap();
    world.say(0, extend.clone(), last).unwrap();
    assert!(world.say(0, extend.clone(), last).is_err(), "paid twice");
    let until = |world: &World| world.book().lease(&lease).unwrap().unwrap().until_unix;
    assert_eq!(until(&world), ends + PERIOD);
    world.say(1, extend.clone(), last + PERIOD).unwrap();
    // The account holds no fourth month: it ends there.
    let late = last + 2 * PERIOD;
    assert!(world.say(1, extend, late).is_err(), "on credit");
    for month in 0..3 {
        let period = period_of(START) + month;
        counted(
            &mut world,
            lease,
            period,
            START + u64::from(month + 1) * PERIOD,
        );
    }
    assert!(world.book().lease(&lease).unwrap().unwrap().closed);
}

/// THE ATTACK: say yes, no and yes again of one lease, without end, and have
/// every coordinator keep each for good. Sabotage: do not count them.
#[test]
fn red_team_a_lease_is_not_talked_about_without_end() {
    let mut world = World::new();
    world.pay_in(1, 13 * KILO);
    let lease = rent(&mut world, 1, true);
    let said = |world: &mut World, who, at| {
        let mut taken = 0;
        while taken <= u32::from(BEGUN_A_DAY) {
            let on = taken % 2 == 0;
            let entry = Entry::Renew { lease, on, turn: 0 };
            if world.say(who, entry, at).is_err() {
                break;
            }
            taken += 1;
        }
        taken
    };
    // Two of the day went to the payment and the lease itself.
    assert_eq!(said(&mut world, 1, START), u32::from(BEGUN_A_DAY) - 2);
    assert!(said(&mut world, 0, START) > 0, "the host has its own count");
    assert!(said(&mut world, 1, START + 86_400) > 0, "the next day");
}

/// Years of a lease that goes on are no longer than its last months.
/// Sabotage: keep every period.
#[test]
fn a_lease_that_goes_on_for_years_keeps_its_last_months() {
    let mut world = World::new();
    world.pay_in(1, 200 * KILO);
    let lease = rent(&mut world, 1, true);
    for month in 0..36 {
        let ends = START + u64::from(month + 1) * PERIOD;
        world.say(1, extend(lease), ends - 60).unwrap();
        counted(&mut world, lease, period_of(START) + month, ends);
    }
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert!(kept.said.len() <= 12, "{}", kept.said.len());
    assert!(kept.paid > 143 * KILO, "{} paid in all", kept.paid);
}

/// What a host waits for is its own at the end of the lease, and its buyer's
/// when it leaves before or is gone at the end. Sabotages: give it to the host
/// whoever ends the lease; give it back though the host was gone.
#[test]
fn red_team_a_host_that_leaves_loses_what_it_waited_for() {
    // Who ends the lease in its second month, or nobody, and whether the host
    // is still there then: what member 0 has at the end is its month whole.
    for (ended_by, there, whole_rent) in [
        (None, true, true),
        (Some(1), true, true),
        (Some(0), true, false),
        (None, false, false),
    ] {
        let mut world = World::new();
        world.terms.caution_per_mille = 200;
        world.pay_in(1, 8 * KILO);
        let lease = rent(&mut world, 2, false);
        let first = period_of(START);
        counted(&mut world, lease, first, START + PERIOD);
        let wallet = |world: &World| world.book().wallet(world.members[0].user_id()).unwrap();
        let waits = wallet(&world).caution;
        assert!((700 * TOKEN..=720 * TOKEN).contains(&waits), "{waits}");
        let free = world.free(0);
        let mut at = START + 2 * PERIOD;
        if let Some(who) = ended_by {
            at = START + PERIOD + 60;
            world
                .say(
                    who,
                    Entry::End {
                        lease,
                        moves: false,
                    },
                    at,
                )
                .unwrap();
        }
        let found = if there { 1000 } else { 0 };
        world.seen(lease, (first + 1, found), at);
        assert!(world.book().lease(&lease).unwrap().unwrap().closed);
        assert_eq!(wallet(&world).caution, 0);
        let has_it = world.free(0) >= free + waits;
        assert_eq!(has_it, whole_rent, "{ended_by:?} {there}");
    }
}

/// The same thing said again later is another entry, and one said late or
/// passed on again by somebody changes nothing. Sabotages: take a word out of
/// its turn; go on from another end than the one it was said of.
#[test]
fn red_team_what_is_said_of_a_lease_or_a_rate_is_said_in_its_turn() {
    let mut world = World::new();
    world.pay_in(1, 13 * KILO);
    let lease = rent(&mut world, 1, true);
    let me = 1;
    let mut said = Vec::new();
    for on in [false, true, false] {
        let turn = u32::try_from(said.len()).unwrap();
        let entry = Entry::Renew { lease, on, turn };
        let signed = SignedEntry::member(&CHAIN, &world.members[me], entry);
        world.put(&signed, START).unwrap();
        assert!(!said.contains(&signed.id(&CHAIN)), "one with an older");
        said.push(signed.id(&CHAIN));
        assert!(world.put(&signed, START).is_err(), "said twice");
        let kept = world.book().lease(&lease).unwrap().unwrap();
        assert_eq!(kept.renews, on);
    }
    let on = Entry::Renew {
        lease,
        on: true,
        turn: 0,
    };
    world.say(me, on, START).unwrap();
    let last = START + PERIOD - 60;
    let from = |until_unix| Entry::Extend { lease, until_unix };
    let signed = SignedEntry::member(&CHAIN, &world.members[me], from(START + PERIOD));
    world.put(&signed, last).unwrap();
    assert!(
        world.put(&signed, last + PERIOD).is_err(),
        "the last month's"
    );
    let next = SignedEntry::member(&CHAIN, &world.members[me], from(START + 2 * PERIOD));
    assert_ne!(next.id(&CHAIN), signed.id(&CHAIN));
    world.put(&next, last + PERIOD).unwrap();

    let rate = |sell, turn| Entry::Rate {
        currency: Currency::Eur,
        rate: Rate { sell, buy: 1_000 },
        turn,
    };
    for (day, sell) in [(0, 1_050), (1, 1_000), (2, 1_050)] {
        let signed = SignedEntry::cashier(&CHAIN, &world.cashier, rate(sell, day));
        let at = START + u64::from(day) * 86_400;
        world.put(&signed, at).unwrap();
        assert!(world.put(&signed, at + 86_400).is_err(), "posted twice");
    }
}

/// THE ATTACK: a buyer keeps a machine whose host takes its offer back, or
/// offered it for so long and no more. Sabotage: go on whatever the offer
/// says.
#[test]
fn red_team_a_lease_goes_on_no_longer_than_its_offer_stands() {
    let mut world = World::new();
    world.pay_in(1, 40 * KILO);
    let last = START + PERIOD - 60;
    let offer = world.offer_of(0, 2);
    let mut take = world.take(offer, TB / 2, 1);
    if let Entry::Take { renews, .. } = &mut take {
        *renews = true;
    }
    let lease = world.say(1, take, START).unwrap();
    world.say(1, extend(lease), last).unwrap();
    let after = world.say(1, extend(lease), last + PERIOD);
    assert!(after.is_err(), "past the end of the offer");

    let lease = rent(&mut world, 1, true);
    let offer = world.book().lease(&lease).unwrap().unwrap().offer;
    world.say(0, Entry::Withdraw { id: offer }, START).unwrap();
    assert!(world.say(1, extend(lease), last).is_err(), "withdrawn");
}
