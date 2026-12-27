//! The accounts of rented room, over a map in memory.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_ledger::book::{
    Amount, BEGUN_A_DAY, Band, Book, BookError, Currency, EXTENDS_WITHIN, Entry, Fit, GRACE,
    LEASES, LEAST_PRICE, MAX_PERIODS, OFFERS, PERIOD, Price, Rate, Rates, SignedEntry, TB, TOKEN,
    Tariff, Terms, WANTS, cost, named, period_of,
};

mod attacks;
mod bids;
mod copies;
mod renewed;
mod there;
mod tokens;
mod years;

const CHAIN: [u8; 32] = [7; 32];
/// A thousand tokens: a euro, at the rate here.
const KILO: Amount = 1_000 * TOKEN;
const PAR: Rate = Rate {
    sell: 1_000,
    buy: 1_000,
};
/// The first second of a period.
const START: u64 = 600 * PERIOD;

type Rows = BTreeMap<Vec<u8>, Vec<u8>>;

/// Rows that can be put back as they were: an entry refused changes nothing.
#[derive(Debug, Default)]
struct Undone {
    rows: Rows,
    before: Vec<(Vec<u8>, Option<Vec<u8>>)>,
}

impl Undone {
    /// Keep what was written since the last time, or put it all back.
    fn close(&mut self, keep: bool) {
        for (key, was) in std::mem::take(&mut self.before).into_iter().rev() {
            match was {
                _ if keep => {}
                Some(value) => drop(self.rows.insert(key, value)),
                None => drop(self.rows.remove(&key)),
            }
        }
    }
}

impl itsanas_ledger::book::Rows for &mut Undone {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        Ok(self.rows.get(key).cloned())
    }

    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), BookError> {
        let was = self.rows.insert(key.to_vec(), value.to_vec());
        self.before.push((key.to_vec(), was));
        Ok(())
    }

    fn remove(&mut self, key: &[u8]) -> Result<(), BookError> {
        let was = self.rows.remove(key);
        self.before.push((key.to_vec(), was));
        Ok(())
    }

    fn first(&self, prefix: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        itsanas_ledger::book::Rows::first(&self.rows, prefix)
    }
}

/// Rows that are only read: a copy of them for each look is most of the time
/// thousands of entries take.
struct Look<'a>(&'a Rows);

impl itsanas_ledger::book::Rows for Look<'_> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        Ok(self.0.get(key).cloned())
    }

    fn put(&mut self, _: &[u8], _: &[u8]) -> Result<(), BookError> {
        unreachable!("only looked at")
    }

    fn remove(&mut self, _: &[u8]) -> Result<(), BookError> {
        unreachable!("only looked at")
    }

    fn first(&self, prefix: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        itsanas_ledger::book::Rows::first(self.0, prefix)
    }
}

struct World {
    cashier: DeviceKeys,
    members: Vec<UserKeys>,
    terms: Terms,
    rows: Rows,
    nonce: u64,
}

impl World {
    fn new() -> Self {
        let cashier = DeviceKeys::from_seed(&SecretBytes::new([200; 32]));
        Self {
            terms: Terms {
                cashier: cashier.device_id(),
                commission_per_mille: 100,
                stake_per_mille: 0,
                unbacked: u64::MAX,
                // Most of these are of one lease; `copies` is of several.
                copies: 1,
                rates: Rates { eur: PAR, usd: PAR },
                least_payout: 25 * KILO,
                rehearsal: true,
            },
            cashier,
            members: (0..4)
                .map(|n| UserKeys::derive(&MasterSecret::from_bytes([n; 32])))
                .collect(),
            rows: Rows::new(),
            nonce: 0,
        }
    }

    fn book(&self) -> Book<'_, Look<'_>> {
        Book {
            chain: CHAIN,
            terms: &self.terms,
            rows: Look(&self.rows),
        }
    }

    /// Say `signed`. What is refused changes nothing, as in a coordinator, so
    /// only what is accepted is added up again.
    fn put(&mut self, signed: &SignedEntry, now: u64) -> Result<[u8; 32], BookError> {
        let mut kept = Undone {
            rows: std::mem::take(&mut self.rows),
            before: Vec::new(),
        };
        let outcome = Book {
            chain: CHAIN,
            terms: &self.terms,
            rows: &mut kept,
        }
        .apply(signed, now);
        kept.close(outcome.is_ok());
        self.rows = kept.rows;
        if outcome.is_ok() {
            self.adds_up();
        }
        outcome.map(|()| signed.id(&CHAIN))
    }

    fn say(&mut self, who: usize, entry: Entry, now: u64) -> Result<[u8; 32], BookError> {
        let entry = self.in_turn(who, entry);
        let signed = SignedEntry::member(&CHAIN, &self.members[who], entry);
        self.put(&signed, now)
    }

    /// `entry` as somebody says it who has just looked at the ledger.
    fn in_turn(&self, who: usize, mut entry: Entry) -> Entry {
        let book = self.book();
        let lease = |id: &[u8; 32]| book.lease(id).unwrap();
        match &mut entry {
            Entry::Rate { turn, .. } | Entry::Tariff { turn, .. } => {
                *turn = book.posted().unwrap().turn;
            }
            Entry::Renew {
                lease: id, turn, ..
            } => {
                let me = self.members[who].user_id();
                *turn = lease(id).map_or(0, |lease| lease.turn(me));
            }
            Entry::Extend {
                lease: id,
                until_unix,
            } => *until_unix = lease(id).map_or(0, |lease| lease.until_unix),
            _ => {}
        }
        entry
    }

    fn cashier(&mut self, entry: Entry, now: u64) -> Result<[u8; 32], BookError> {
        let entry = self.in_turn(0, entry);
        let signed = SignedEntry::cashier(&CHAIN, &self.cashier, entry);
        self.put(&signed, now)
    }

    /// Every token is somewhere, and nowhere twice; and there is the money to
    /// buy each of them back.
    fn adds_up(&self) {
        let book = self.book();
        let totals = book.totals().unwrap();
        let (mut had, mut leaving, mut backed) = (0, 0, 0);
        for member in &self.members {
            let me = member.user_id();
            let wallet = book.wallet(me).unwrap();
            had += wallet.free + wallet.held + wallet.caution;
            leaving += wallet.leaving;
            let ids = wallet.leases.iter();
            let leases: Vec<_> = ids.map(|id| book.lease(id).unwrap().unwrap()).collect();
            let bids = wallet.bids.iter();
            let bids: Vec<_> = bids.map(|id| book.want(id).unwrap().unwrap()).collect();
            let rented = leases.iter().filter(|lease| lease.buyer == me);
            let wants = wallet.wants.iter();
            let wanted = wants.map(|id| book.want(id).unwrap().unwrap().held);
            let held: Amount = rented.map(|lease| lease.held).chain(wanted).sum();
            assert_eq!(wallet.held, held, "held for no lease");
            let hosted = leases.iter().filter(|lease| lease.host == me);
            let caution: Amount = hosted.map(|lease| lease.caution).sum();
            let mine = |want: &itsanas_ledger::book::Wanted| {
                let mut best = want.best.iter();
                best.find(|best| best.host == me).unwrap().caution
            };
            let caution = caution + bids.iter().map(mine).sum::<Amount>();
            assert_eq!(wallet.caution, caution, "at stake for no lease");
            backed += rented_backed(&leases, me);
            for id in &wallet.offers {
                let offered = book.offer(id).unwrap().unwrap();
                let rented = leases.iter();
                let rented = rented.filter(|lease| {
                    // One ended before its time gave its room back then.
                    lease.host == me && lease.offer == *id && lease.ended.is_none()
                });
                let bids = bids.iter();
                let bids = bids.filter(|want| want.best.iter().any(|best| best.offer == *id));
                let bids = bids.map(|want| want.bytes);
                let gone: u64 = rented.map(|lease| lease.bytes).chain(bids).sum();
                assert_eq!(
                    offered.bytes - offered.left,
                    gone,
                    "room sold twice or lost"
                );
            }
        }
        assert_eq!(totals.backed, backed, "lost by nobody");
        let all = had + totals.pot + totals.backed;
        assert_eq!(totals.supply, all, "tokens appeared or went");
        assert_eq!(totals.supply, totals.minted - totals.burned);
        assert_eq!(totals.leaving, leaving);
        for currency in Currency::ALL {
            let money = totals.money(currency);
            assert_eq!(money.paid_in, money.paid_out + money.owed + money.reserve);
        }
        assert!(totals.covers(&book.posted().unwrap().rates), "not covered");
    }

    fn free(&self, who: usize) -> Amount {
        self.book()
            .wallet(self.members[who].user_id())
            .unwrap()
            .free
    }

    fn pay_in(&mut self, who: usize, amount: Amount) {
        self.nonce += 1;
        let entry = Entry::Deposit {
            to: self.members[who].user_id(),
            currency: Currency::Eur,
            cents: amount / (KILO / 100),
            reference: format!("p{}", self.nonce),
        };
        self.cashier(entry, START).unwrap();
    }

    /// Member 0 offers a terabyte at 4 euros a period, for a year.
    fn offer(&mut self) -> [u8; 32] {
        self.offer_of(0, 13)
    }

    /// The same of member `who`, for `periods`.
    fn offer_of(&mut self, who: usize, periods: u64) -> [u8; 32] {
        self.nonce += 1;
        let entry = Entry::Offer {
            device: self.cashier.device_id(),
            bytes: TB,
            price: Price::Asked(4 * KILO),
            until_unix: START + periods * PERIOD,
            nonce: self.nonce,
        };
        self.say(who, entry, START).unwrap()
    }

    /// The room of `lease` was there `per_mille` of the period that ends at
    /// `at`.
    fn seen(&mut self, lease: [u8; 32], (period, per_mille): (u32, u16), at: u64) {
        let leases = vec![(lease, per_mille)];
        let entry = Entry::There { period, leases };
        self.cashier(entry, at).unwrap();
    }

    /// What only the cashier does, at random.
    fn till(&mut self, next: &mut impl FnMut(u64) -> u64, (who, step): (usize, u64), now: u64) {
        let to = self.members[who].user_id();
        let currency = Currency::ALL[usize::try_from(next(2)).unwrap()];
        let most = u32::try_from(900 + next(200)).unwrap();
        let entry = match next(4) {
            0 => Entry::Rate {
                currency,
                rate: Rate {
                    sell: most,
                    buy: most - u32::try_from(next(60)).unwrap(),
                },
                turn: 0,
            },
            1 => Entry::Deposit {
                to,
                currency,
                cents: 1 + next(9_000),
                reference: format!("d{step}"),
            },
            2 => self.random_there(next, now),
            _ => Entry::Grant {
                to,
                amount: next(KILO),
                reference: format!("g{step}"),
            },
        };
        let _ = self.cashier(entry, now);
    }

    /// A usual price, and hosts that lose something by leaving.
    fn with_stakes(&mut self) {
        self.terms.stake_per_mille = 250;
        self.terms.unbacked = 3 * TB;
        let tariff = Tariff {
            host: self.members[3].user_id(),
            bands: vec![Band {
                from: 0,
                price: 6 * KILO,
            }],
            year_off_per_mille: 0,
        };
        let entry = Entry::Tariff { tariff, turn: 0 };
        self.cashier(entry, START).unwrap();
    }

    /// Room lost, had elsewhere or looked for in vain, whatever is true.
    fn random_loss(
        &mut self,
        next: &mut impl FnMut(u64) -> u64,
        ids: &[[u8; 32]],
        now: u64,
    ) -> Option<[u8; 32]> {
        let mut any = || ids[usize::try_from(next(ids.len() as u64)).unwrap()];
        let (lease, offer) = (any(), any());
        let leases = vec![lease];
        let entry = match next(4) {
            0 => Entry::Failed { leases },
            1 => Entry::Lapse { leases },
            _ => Entry::Replace { lease, offer },
        };
        self.cashier(entry, now).ok()
    }

    /// How much of a period some leases were there, whatever is true.
    fn random_there(&self, next: &mut impl FnMut(u64) -> u64, now: u64) -> Entry {
        let ago = u32::try_from(next(3)).unwrap();
        let rows = self.rows.range(LEASES.to_vec()..);
        let running = rows.take_while(|(key, _)| key.starts_with(LEASES));
        let leases = running.map(|(key, _)| {
            let there = u16::try_from(next(1001)).unwrap();
            (named(key).unwrap(), there)
        });
        Entry::There {
            leases: leases.collect(),
            period: period_of(now).saturating_sub(ago),
        }
    }

    fn take(&mut self, offer: [u8; 32], bytes: u64, periods: u8) -> Entry {
        self.nonce += 1;
        Entry::Take {
            offers: vec![offer],
            bytes,
            periods,
            most: 4 * KILO * u64::from(periods),
            renews: false,
            fit: Fit::default(),
            nonce: self.nonce,
        }
    }
}

/// What hosts before lost, on the leases that `me` rents.
fn rented_backed(leases: &[itsanas_ledger::book::Lease], me: itsanas_crypto::UserId) -> Amount {
    let mine = leases.iter().filter(|lease| lease.buyer == me);
    mine.map(|lease| lease.backed).sum()
}

/// One to three of the last named, which are offers or not.
fn some_of(next: &mut impl FnMut(u64) -> u64, ids: &[[u8; 32]]) -> Vec<[u8; 32]> {
    let any =
        |next: &mut dyn FnMut(u64) -> u64| ids[usize::try_from(next(ids.len() as u64)).unwrap()];
    (0..=next(3).min(2)).map(|_| any(next)).collect()
}

const fn renewed(lease: [u8; 32], on: bool, turn: u32) -> Entry {
    Entry::Renew {
        lease,
        on,
        agreed: 0,
        turn,
    }
}

fn random_want(next: &mut impl FnMut(u64) -> u64, (now, step): (u64, u64)) -> Entry {
    Entry::Want {
        copies: 1 + u8::try_from(next(3)).unwrap(),
        bytes: TB / (1 + next(20)),
        periods: u8::try_from(next(4)).unwrap(),
        ceiling: next(9) * KILO + next(1000),
        fit: Fit::default(),
        closes_unix: now + next(2 * 86_400),
        renews: next(2) == 0,
        nonce: step,
    }
}

const fn whole(bytes: u64, seconds: u64) -> u64 {
    (bytes >> 20) * seconds
}

/// Sabotage: keep no commission.
#[test]
fn a_lease_is_paid_its_price_less_the_commission_and_gives_back_the_rest() {
    let mut world = World::new();
    world.pay_in(1, 10 * KILO);
    let offer = world.offer();
    let take = world.take(offer, TB / 2, 2);
    let lease = world.say(1, take, START).unwrap();
    // Two periods of half a terabyte at 4 euros, to the last mebibyte.
    let ahead = 10 * KILO - world.free(1);
    assert!((3_999_990..=4 * KILO).contains(&ahead), "{ahead} set aside");
    let left = world.book().offer(&offer).unwrap().unwrap().left;
    assert_eq!(left, TB / 2);

    let first = period_of(START);
    world.seen(lease, (first, 1000), START + PERIOD);
    let paid = cost(whole(TB / 2, PERIOD), 4 * KILO);
    assert_eq!(world.free(0), paid - paid / 10);
    world.seen(lease, (first + 1, 500), START + 2 * PERIOD);
    let spent = 10 * KILO - world.free(1);
    assert!(spent.abs_diff(paid + paid / 2) < 2, "the rest came back");
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert!(kept.closed);
    assert_eq!(world.book().offer(&offer).unwrap().unwrap().left, TB);
}

/// Sabotage: let any device sign as the cashier; forget the reference.
#[test]
fn red_team_only_the_cashier_says_money_came_in_and_each_payment_once() {
    let mut world = World::new();
    let to = world.members[1].user_id();
    let deposit = |reference: &str| Entry::Deposit {
        to,
        currency: Currency::Eur,
        cents: 500,
        reference: reference.to_owned(),
    };
    assert!(world.say(1, deposit("a"), START).is_err());
    let stranger = DeviceKeys::from_seed(&SecretBytes::new([201; 32]));
    let forged = SignedEntry::cashier(&CHAIN, &stranger, deposit("a"));
    assert!(world.put(&forged, START).is_err());
    let mut forged = SignedEntry::cashier(&CHAIN, &world.cashier, deposit("a"));
    forged.entry = deposit("b");
    assert!(world.put(&forged, START).is_err(), "a changed entry");
    let elsewhere = SignedEntry::cashier(&[8; 32], &world.cashier, deposit("a"));
    assert!(world.put(&elsewhere, START).is_err(), "of another chain");

    world.cashier(deposit("a"), START).unwrap();
    assert!(world.cashier(deposit("a"), START).is_err());
    assert_eq!(world.free(1), 5 * KILO);
}

/// Sabotage: take the lease without looking at the balance.
#[test]
fn red_team_nobody_takes_room_they_cannot_pay_or_that_is_not_there() {
    let mut world = World::new();
    let offer = world.offer();
    let take = world.take(offer, TB, 3);
    assert!(world.say(1, take.clone(), START).is_err(), "with nothing");
    world.pay_in(1, 13 * KILO);
    world.pay_in(2, 13 * KILO);
    let own = world.take(offer, TB, 3);
    assert!(world.say(0, own, START).is_err(), "one's own room");
    let mut cheaper = world.take(offer, TB, 3);
    if let Entry::Take { most, .. } = &mut cheaper {
        *most = 1;
    }
    assert!(world.say(1, cheaper, START).is_err());
    world.say(1, take.clone(), START).unwrap();
    assert!(world.say(1, take, START).is_err(), "the same twice");
    let full = world.take(offer, TB, 3);
    assert!(world.say(2, full, START).is_err(), "sold twice");
}

/// Sabotage: accept a count of a period that still runs.
/// Room taken in the middle of a period is owed for half of it. Sabotage: pay
/// the whole period.
#[test]
fn red_team_a_period_is_paid_for_as_long_as_the_lease_ran_in_it() {
    let mut world = World::new();
    world.pay_in(1, 100 * KILO);
    let offer = world.offer();
    let take = world.take(offer, TB, 1);
    let half = START + PERIOD / 2;
    let lease = world.say(1, take, half).unwrap();
    let first = period_of(START);
    world.seen(lease, (first, 1000), START + PERIOD);
    let kept = world.book().lease(&lease).unwrap().unwrap();
    assert_eq!(kept.paid, cost(whole(TB, PERIOD / 2), 4 * KILO));
    let settle = |period| Entry::Settle { lease, period };
    let late = START + 3 * PERIOD;
    assert!(world.say(0, settle(first), late).is_err(), "settled");
    assert!(world.say(0, settle(first + 2), late).is_err(), "never ran");
}

/// Sabotage: end a lease without counting the period it ends in.
#[test]
fn its_buyer_ends_a_lease_and_its_time_until_then_is_paid() {
    let mut world = World::new();
    world.pay_in(1, 100 * KILO);
    let offer = world.offer();
    let take = world.take(offer, TB, 12);
    let lease = world.say(1, take, START).unwrap();
    let end = Entry::End {
        lease,
        moves: false,
    };
    assert!(world.say(2, end.clone(), START + 10).is_err());
    let ends = START + PERIOD / 4;
    world.say(1, end, ends).unwrap();
    assert!(
        world.free(1) < 60 * KILO,
        "given back before it was settled"
    );
    let used = whole(TB, PERIOD / 4);
    world.seen(lease, (period_of(START), 1000), ends);
    assert_eq!(world.free(1), 100 * KILO - cost(used, 4 * KILO));
    world.say(0, Entry::Withdraw { id: offer }, ends).unwrap();
    assert!(world.book().offer(&offer).unwrap().is_none());
}

/// Sabotages: give the money back without closing the request; pay one that is
/// done.
#[test]
fn red_team_a_payment_out_is_made_once_or_given_back_once() {
    let mut world = World::new();
    world.pay_in(1, 60 * KILO);
    let ask = |amount, nonce| Entry::Cash {
        amount,
        currency: Currency::Eur,
        nonce,
    };
    assert!(
        world.say(1, ask(24 * KILO, 1), START).is_err(),
        "too little"
    );
    assert!(world.say(1, ask(61 * KILO, 1), START).is_err(), "too much");
    let cash = world.say(1, ask(30 * KILO, 1), START).unwrap();
    assert!(world.say(1, ask(30 * KILO, 1), START).is_err());
    world.cashier(Entry::Unpaid { cash }, START).unwrap();
    assert!(world.cashier(Entry::Unpaid { cash }, START).is_err());
    assert_eq!(world.free(1), 60 * KILO);
    let cash = world.say(1, ask(30 * KILO, 2), START).unwrap();
    let paid = |reference: &str| Entry::Paid {
        cash,
        reference: reference.to_owned(),
    };
    assert!(world.say(1, paid("o1"), START).is_err());
    world.cashier(paid("o1"), START).unwrap();
    // It asks again: the sums alone would let the first be paid twice.
    world.say(1, ask(30 * KILO, 3), START).unwrap();
    for reference in ["o1", "o2"] {
        assert!(world.cashier(paid(reference), START).is_err());
    }
    assert!(world.cashier(Entry::Unpaid { cash }, START).is_err());
    assert_eq!(world.free(1), 0);
}

/// Thousands of entries, sensible or not: after each, every cent is where the
/// sums say (`World::put`). Sabotage: round a settlement up.
#[test]
fn red_team_no_sequence_of_entries_makes_or_loses_money() {
    let mut world = World::new();
    world.with_stakes();
    let mut random = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move |below: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % below
    };
    let (mut ids, mut now, mut taken) = (vec![[0u8; 32]], START, 0);
    for step in 0..4000 {
        now += next(PERIOD / 20);
        let who = usize::try_from(next(4)).unwrap();
        let id = ids[usize::try_from(next(ids.len() as u64)).unwrap()];
        let period = period_of(now).saturating_sub(u32::try_from(next(3)).unwrap());
        let entry = match next(20) {
            0 => Entry::Offer {
                device: world.cashier.device_id(),
                bytes: TB * (1 + next(4)),
                price: Price::Asked(next(9) * KILO + next(1000)),
                until_unix: now + PERIOD * (1 + next(13)),
                nonce: step,
            },
            1 | 2 => Entry::Take {
                offers: some_of(&mut next, &ids),
                bytes: TB / (1 + next(20)),
                periods: u8::try_from(next(5)).unwrap(),
                most: Amount::MAX,
                renews: next(2) == 0,
                fit: Fit::default(),
                nonce: step,
            },
            3..=6 => Entry::Settle { lease: id, period },
            7 => {
                ids.extend(world.random_loss(&mut next, &ids, now));
                continue;
            }
            8 => Entry::End {
                lease: id,
                moves: next(2) == 0,
            },
            9 => Entry::Cash {
                amount: next(60) * KILO + next(1000),
                currency: Currency::ALL[usize::try_from(next(2)).unwrap()],
                nonce: step,
            },
            10 => Entry::Withdraw { id },
            11 => random_want(&mut next, (now, step)),
            12 | 13 => {
                let want = world.book().want(&id).unwrap();
                let me = world.members[who].user_id();
                let under = want.and_then(|want| want.under(me)).unwrap_or(0);
                let offers = world.book().wallet(me).unwrap().offers;
                let at = usize::try_from(next(offers.len().max(1) as u64)).unwrap();
                Entry::Bid {
                    want: id,
                    offer: offers.get(at).copied().unwrap_or(id),
                    price: under.saturating_sub(next(1000)),
                }
            }
            14 | 15 => Entry::Close { want: id },
            16 => Entry::Renew {
                lease: id,
                on: next(4) != 0,
                agreed: next(2) * next(30) * KILO,
                turn: 0,
            },
            17 => Entry::Extend {
                lease: id,
                until_unix: 0,
            },
            18 => {
                world.till(&mut next, (who, step), now);
                continue;
            }
            _ => {
                world.pay_in(who, 1 + next(90 * KILO));
                let paid = Entry::Paid {
                    cash: id,
                    reference: format!("o{step}"),
                };
                let _ = world.cashier(paid, now);
                continue;
            }
        };
        let lease = matches!(entry, Entry::Take { .. } | Entry::Close { .. });
        if let Ok(id) = world.say(who, entry, now) {
            taken += usize::from(lease);
            ids.push(id);
            if ids.len() > 24 {
                ids.remove(0);
            }
        }
    }
    let totals = world.book().totals().unwrap();
    assert!(
        taken > 30 && totals.pot > 0 && totals.eur.paid_out > 0,
        "{taken}: {totals:?}"
    );
}

/// THE ATTACK: a member adds entries all day, each kept by every coordinator
/// for good. Sabotage: count none.
#[test]
fn red_team_a_member_begins_so_many_things_a_day_and_no_more() {
    let mut world = World::new();
    let mut began = 0;
    for _ in 0..200 {
        world.nonce += 1;
        let entry = Entry::Offer {
            device: world.cashier.device_id(),
            bytes: TB,
            price: Price::Asked(4 * KILO),
            until_unix: START + 5 * PERIOD,
            nonce: world.nonce,
        };
        let Ok(offer) = world.say(0, entry, START) else {
            break;
        };
        began += 1;
        world.say(0, Entry::Withdraw { id: offer }, START).unwrap();
    }
    assert_eq!(began, BEGUN_A_DAY);
    // Somebody else, and the day after.
    let entry = |nonce| Entry::Offer {
        device: DeviceKeys::from_seed(&SecretBytes::new([200; 32])).device_id(),
        bytes: TB,
        price: Price::Asked(4 * KILO),
        until_unix: START + 5 * PERIOD,
        nonce,
    };
    world.say(1, entry(1), START).unwrap();
    world.say(0, entry(2), START + 86_400).unwrap();
}

/// What is listed first is what costs least, whatever was put up before it,
/// and what nobody can take is not listed. Sabotage: list offers by name.
#[test]
fn offers_are_listed_by_price_and_only_while_they_can_be_taken() {
    let mut world = World::new();
    world.pay_in(1, 60 * KILO);
    let put_up = |world: &mut World, price| {
        world.nonce += 1;
        let entry = Entry::Offer {
            device: world.cashier.device_id(),
            bytes: TB,
            price: Price::Asked(price),
            until_unix: START + 5 * PERIOD,
            nonce: world.nonce,
        };
        world.say(0, entry, START).unwrap()
    };
    for price in 10..40 {
        put_up(&mut world, price * KILO);
    }
    let cheap = put_up(&mut world, 4 * KILO);
    let first = |world: &World| {
        let (key, _) = world.rows.range(OFFERS.to_vec()..).next().unwrap();
        named(key).unwrap()
    };
    assert_eq!(first(&world), cheap);
    let all = world.take(cheap, TB, 1);
    let lease = world.say(1, all, START).unwrap();
    assert_ne!(first(&world), cheap, "listed with no room left");
    let end = Entry::End {
        lease,
        moves: false,
    };
    world.say(1, end, START).unwrap();
    assert_eq!(first(&world), cheap, "its room came back");
    world.say(0, Entry::Withdraw { id: cheap }, START).unwrap();
    assert_ne!(first(&world), cheap, "listed though withdrawn");
}

/// THE ATTACK: offers for nothing come before all others, and those whose end
/// has passed stay in the way when their host is gone. Sabotages: take any
/// price; leave them listed.
#[test]
fn red_team_no_offer_is_for_nothing_nor_listed_past_its_end() {
    let mut world = World::new();
    let entry = |world: &mut World, price, until_unix| {
        world.nonce += 1;
        Entry::Offer {
            device: world.cashier.device_id(),
            bytes: TB,
            price: Price::Asked(price),
            until_unix,
            nonce: world.nonce,
        }
    };
    let ends = START + 86_400;
    for price in [0, LEAST_PRICE - 1] {
        let free = entry(&mut world, price, ends);
        assert!(world.say(0, free, START).is_err(), "at {price}");
    }
    for _ in 0..5 {
        let short = entry(&mut world, LEAST_PRICE, ends);
        world.say(0, short, START).unwrap();
    }
    let listed = |world: &World| {
        let rows = world.rows.range(OFFERS.to_vec()..);
        rows.take_while(|(key, _)| key.starts_with(OFFERS)).count()
    };
    assert_eq!(listed(&world), 5);
    for left in [2, 2] {
        let other = entry(&mut world, KILO, ends + 5 * PERIOD);
        world.say(1, other, ends).unwrap();
        assert_eq!(listed(&world), left);
    }
    let gone = world.members[0].user_id();
    assert_eq!(world.book().wallet(gone).unwrap().offers.len(), 0);
}

/// Money that came in counts among what is begun, and is never refused.
/// Sabotage: do not count it.
#[test]
fn red_team_payments_in_count_among_what_a_member_begins() {
    let mut world = World::new();
    for _ in 0..=BEGUN_A_DAY {
        world.pay_in(1, KILO);
    }
    assert_eq!(world.free(1), (u64::from(BEGUN_A_DAY) + 1) * KILO);
    let wallet = world.book().wallet(world.members[1].user_id()).unwrap();
    assert!(wallet.begun_on(START) >= BEGUN_A_DAY);
    assert_eq!(wallet.begun_on(START + 86_400), 0);
}
