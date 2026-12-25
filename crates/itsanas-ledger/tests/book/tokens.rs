//! What tokens are bought and paid out at, and the house's tariff.

use super::*;

fn rate(sell: u32, buy: u32) -> Entry {
    let currency = Currency::Eur;
    Entry::Rate {
        currency,
        rate: Rate { sell, buy },
        turn: 0,
    }
}

/// THE ATTACK: the cashier promises more than it has. A higher price to buy
/// tokens back at is refused while the money there does not cover it.
/// Sabotages: change the rate without looking at the money; let it move by
/// any amount; twice in a day.
#[test]
fn red_team_no_rate_promises_more_money_than_there_is() {
    let mut world = World::new();
    let member = world.members[1].user_id();
    assert!(world.say(1, rate(1_000, 1_000), START).is_err(), "a member");
    assert!(world.cashier(rate(1_000, 1_010), START).is_err(), "a loss");
    assert!(world.cashier(rate(1_200, 1_000), START).is_err(), "a leap");
    world.pay_in(1, 100 * KILO);
    assert!(world.cashier(rate(1_050, 1_050), START).is_err());
    world.cashier(rate(1_050, 1_000), START).unwrap();
    assert!(world.cashier(rate(1_100, 1_000), START).is_err(), "again");
    // Those who buy from now on pay more, so some can be promised to all.
    let (tomorrow, after) = (START + 86_400, START + 2 * 86_400);
    let mut paid = |cents, reference: &str| {
        let entry = Entry::Deposit {
            to: member,
            currency: Currency::Eur,
            cents,
            reference: reference.to_owned(),
        };
        world.cashier(entry, tomorrow).unwrap();
    };
    paid(105, "x1");
    paid(1_000_000, "x2");
    assert!(world.cashier(rate(1_050, 1_050), tomorrow).is_err());
    world.cashier(rate(1_050, 1_040), after).unwrap();
}

/// A thousandth of a euro each: 25 euros are 25 000 tokens, and those bring
/// 23.75 at the rate they are bought back at. Asked in the currency nobody
/// paid in, they bring nothing. Sabotage: pay out at the rate they are sold.
#[test]
fn tokens_are_sold_and_bought_back_at_the_rate_posted() {
    let mut world = World::new();
    world.terms.rates.eur.buy = 950;
    world.pay_in(1, 25 * KILO);
    assert_eq!(world.free(1), 25_000 * TOKEN);
    let ask = |currency| Entry::Cash {
        amount: 25 * KILO,
        currency,
        nonce: 1,
    };
    assert!(world.say(1, ask(Currency::Usd), START).is_err());
    let cash = world.say(1, ask(Currency::Eur), START).unwrap();
    assert_eq!(world.book().cash(&cash).unwrap().unwrap().cents, 2_375);
    let supply = |world: &World| world.book().totals().unwrap().supply;
    assert_eq!(supply(&world), 0, "there while they are paid out");
    world.cashier(Entry::Unpaid { cash }, START).unwrap();
    assert_eq!((supply(&world), world.free(1)), (25 * KILO, 25 * KILO));
}

/// Sabotage: make the tokens granted instead of taking them from the pot.
#[test]
fn red_team_what_the_cashier_gives_comes_from_the_commission() {
    let mut world = World::new();
    world.pay_in(1, 4 * KILO);
    let offer = world.offer();
    let take = world.take(offer, TB, 1);
    let lease = world.say(1, take, START).unwrap();
    let to = world.members[2].user_id();
    let grant = |amount, reference: &str| Entry::Grant {
        to,
        amount,
        reference: reference.to_owned(),
    };
    assert!(world.cashier(grant(1, "w"), START).is_err(), "from nothing");
    let after = START + PERIOD;
    for who in [0, 1] {
        let count = Entry::Count {
            lease,
            period: period_of(START),
            used: whole(TB, PERIOD),
        };
        world.say(who, count, after).unwrap();
    }
    let pot = world.book().totals().unwrap().pot;
    assert!(pot > KILO / 3, "{pot}");
    assert!(world.cashier(grant(pot + 1, "w"), after).is_err());
    assert!(world.say(1, grant(1, "w"), after).is_err(), "by a member");
    world.cashier(grant(pot, "w"), after).unwrap();
    assert!(world.cashier(grant(0, "v"), after).is_err());
    assert_eq!(world.free(2), pot);
}

const fn posted(tariff: Tariff) -> Entry {
    Entry::Tariff { tariff, turn: 0 }
}

fn tariff(world: &World, host: usize) -> Tariff {
    let band = |from, price| Band { from, price };
    Tariff {
        host: world.members[host].user_id(),
        bands: vec![
            band(0, 5 * KILO),
            band(TB, 4 * KILO),
            band(10 * TB, 3 * KILO),
        ],
        year_off_per_mille: 100,
    }
}

/// Each further terabyte costs its own band, so that asking for more never
/// costs less. Sabotage: charge the whole at the last band.
#[test]
fn the_tariff_goes_down_with_the_size_and_never_the_bill() {
    let world = World::new();
    let tariff = tariff(&world, 0);
    assert!(tariff.is_sound());
    assert_eq!(tariff.a_period(TB / 2, 1), 2_500 * TOKEN);
    assert_eq!(tariff.a_period(TB, 1), 5 * KILO);
    assert_eq!(tariff.a_period(12 * TB, 1), (5 + 9 * 4 + 2 * 3) * KILO);
    assert_eq!(tariff.a_period(TB, MAX_PERIODS), 4_500 * TOKEN);
    let mut last = 0;
    for step in 1..200 {
        let next = tariff.a_period(step * TB / 10, 1);
        assert!(next >= last, "{step}: more room for less");
        last = next;
    }
    for wrong in [
        vec![],
        vec![(1, 5)],
        vec![(0, 5), (0, 4)],
        vec![(0, 4), (9, 5)],
    ] {
        let bands = wrong.iter().map(|&(from, price)| Band { from, price });
        let wrong = Tariff {
            bands: bands.collect(),
            ..tariff.clone()
        };
        assert!(!wrong.is_sound(), "{wrong:?}");
    }
}

/// The house's room is reserved: it is paid by time, whatever is kept, once
/// its machine says it was there, with no commission. Sabotages: let anybody
/// offer at the tariff; pay it though its machine said nothing.
#[test]
fn red_team_room_of_the_house_is_paid_by_time_and_only_if_it_was_there() {
    let mut world = World::new();
    world.pay_in(1, 20 * KILO);
    let offer = |world: &World, nonce| Entry::Offer {
        device: world.cashier.device_id(),
        bytes: 20 * TB,
        price: Price::House,
        until_unix: START + 13 * PERIOD,
        nonce,
    };
    assert!(world.say(0, offer(&world, 1), START).is_err(), "no tariff");
    let set = posted(tariff(&world, 0));
    assert!(world.say(0, set.clone(), START).is_err(), "by a member");
    world.cashier(set, START).unwrap();
    assert!(world.say(2, offer(&world, 1), START).is_err(), "a stranger");
    let house = world.say(0, offer(&world, 1), START).unwrap();
    let mut take = world.take(house, 2 * TB, 2);
    assert!(
        world.say(1, take.clone(), START).is_err(),
        "more than agreed"
    );
    if let Entry::Take { most, .. } = &mut take {
        *most = 18 * KILO;
    }
    let lease = world.say(1, take, START).unwrap();
    assert_eq!(world.free(1), 2 * KILO);
    let first = period_of(START);
    let count = Entry::Count {
        lease,
        period: first,
        used: 0,
    };
    world.say(0, count, START + PERIOD).unwrap();
    assert_eq!(world.free(0), 9 * KILO, "the whole month, all of it");
    // Then its machine is gone.
    let settle = Entry::Settle {
        lease,
        period: first + 1,
    };
    let ends = START + 2 * PERIOD;
    assert!(world.say(1, settle.clone(), ends).is_err());
    world.say(1, settle, ends + GRACE).unwrap();
    assert_eq!((world.free(0), world.free(1)), (9 * KILO, 11 * KILO));
}

/// THE ATTACK: pay a year ahead for its price, and leave after a month.
/// Sabotage: give back what is left as if the year had been kept to.
#[test]
fn red_team_who_leaves_a_year_early_pays_the_months_at_their_price() {
    let mut world = World::new();
    world.pay_in(1, 60 * KILO);
    world.cashier(posted(tariff(&world, 0)), START).unwrap();
    let offer = Entry::Offer {
        device: world.cashier.device_id(),
        bytes: 20 * TB,
        price: Price::House,
        until_unix: START + 13 * PERIOD,
        nonce: 1,
    };
    let house = world.say(0, offer, START).unwrap();
    let mut take = world.take(house, TB, MAX_PERIODS);
    if let Entry::Take { most, .. } = &mut take {
        *most = 54 * KILO;
    }
    let lease = world.say(1, take, START).unwrap();
    let ends = START + PERIOD;
    world.say(1, Entry::End { lease }, ends).unwrap();
    let count = Entry::Count {
        lease,
        period: period_of(START),
        used: 0,
    };
    world.say(0, count, ends).unwrap();
    assert!(world.book().lease(&lease).unwrap().unwrap().closed);
    assert_eq!((world.free(0), world.free(1)), (5 * KILO, 55 * KILO));
}
