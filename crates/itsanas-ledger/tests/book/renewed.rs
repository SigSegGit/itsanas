//! Leases that go on, and hosts that leave.

use super::*;

/// Member 1 rents a terabyte of member 0 for `periods`, and goes on if asked.
fn rent(world: &mut World, periods: u8, renews: bool) -> [u8; 32] {
    let offer = world.offer();
    let mut take = world.take(offer, TB, periods);
    if let Entry::Take { renews: on, .. } = &mut take {
        *on = renews;
    }
    world.say(1, take, START).unwrap()
}

fn counted(world: &mut World, lease: [u8; 32], period: u32, at: u64) {
    let used = world.book().lease(&lease).unwrap().unwrap().most(period);
    for who in [0, 1] {
        let count = Entry::Count {
            lease,
            period,
            used,
        };
        world.say(who, count, at).unwrap();
    }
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
    let extend = Entry::Extend { lease };
    let last = ends - EXTENDS_WITHIN;
    assert!(world.say(0, extend.clone(), last - 1).is_err(), "early");
    assert!(world.say(2, extend.clone(), last).is_err(), "a stranger");
    let renew = |on| Entry::Renew { lease, on };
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

/// Years of a lease that goes on are no longer than its last months.
/// Sabotage: keep every period.
#[test]
fn a_lease_that_goes_on_for_years_keeps_its_last_months() {
    let mut world = World::new();
    world.pay_in(1, 200 * KILO);
    let lease = rent(&mut world, 1, true);
    for month in 0..36 {
        let ends = START + u64::from(month + 1) * PERIOD;
        world.say(1, Entry::Extend { lease }, ends - 60).unwrap();
        counted(&mut world, lease, period_of(START) + month, ends);
    }
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert!(kept.said.len() <= 12, "{}", kept.said.len());
    assert!(kept.paid > 143 * KILO, "{} paid in all", kept.paid);
}

/// What a host waits for is its own at the end of the lease, and its buyer's
/// when it leaves before or says nothing any more. Sabotages: give it to the
/// host whoever ends the lease; give it back though the host went silent.
#[test]
fn red_team_a_host_that_leaves_loses_what_it_waited_for() {
    // Who ends the lease in its second month, or nobody, and whether the host
    // still counts then: what member 0 has at the end is its month whole.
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
            world.say(who, Entry::End { lease }, at).unwrap();
        }
        if there {
            counted(&mut world, lease, first + 1, at);
        } else {
            let count = Entry::Count {
                lease,
                period: first + 1,
                used: 0,
            };
            world.say(1, count, at).unwrap();
            let settle = Entry::Settle {
                lease,
                period: first + 1,
            };
            world.say(1, settle, at + GRACE).unwrap();
        }
        assert!(world.book().lease(&lease).unwrap().unwrap().closed);
        assert_eq!(wallet(&world).caution, 0);
        let has_it = world.free(0) >= free + waits;
        assert_eq!(has_it, whole_rent, "{ended_by:?} {there}");
    }
}
