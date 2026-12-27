//! Entries drawn at random, sensible or not, and what holds whatever they are.

use itsanas_ledger::book::Rent;

use super::*;

impl World {
    /// What only the cashier does, at random.
    fn till(&mut self, next: &mut impl FnMut(u64) -> u64, (who, step): (usize, u64), now: u64) {
        let to = self.members[who].user_id();
        let currency = Currency::ALL[usize::try_from(next(2)).unwrap()];
        let most = u32::try_from(900 + next(200)).unwrap();
        let entry = match next(5) {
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
            3 => Entry::Tariff {
                tariff: Tariff {
                    host: self.members[3].user_id(),
                    bands: vec![Band {
                        from: 0,
                        price: (4 + next(5)) * KILO,
                    }],
                    year_off_per_mille: u16::try_from(next(3) * 100).unwrap(),
                },
                turn: 0,
            },
            _ => Entry::Grant {
                to,
                amount: next(KILO),
                reference: format!("g{step}"),
            },
        };
        let _ = self.cashier(entry, now);
    }

    /// Room lost, had elsewhere or looked for in vain, whatever is true.
    fn random_loss(
        &mut self,
        next: &mut impl FnMut(u64) -> u64,
        ids: &[[u8; 32]],
        now: u64,
    ) -> Option<[u8; 32]> {
        let lease = any(next, ids);
        let offer = any(next, &self.listed(OFFERS));
        let leases = vec![lease];
        let entry = match next(4) {
            0 => Entry::Failed { leases },
            1 => Entry::Lapse { leases },
            _ => Entry::Replace { lease, offer },
        };
        let replaced = matches!(entry, Entry::Replace { .. });
        let before = self.book().lease(&lease).unwrap();
        let paid = before.filter(|it| {
            let sought = self.book().sought(&lease, it, now).unwrap();
            replaced && sought.is_some_and(|sought| sought.paid)
        });
        let buyer = |world: &Self| {
            let lease = paid.as_ref()?;
            let wallet = world.book().wallet(lease.buyer).unwrap();
            Some((wallet.free, wallet.free + wallet.held))
        };
        let had = buyer(self);
        let done = self.cashier(entry, now).ok()?;
        // Its host failed it: that costs its buyer nothing.
        assert!(had <= buyer(self), "{had:?} then {:?}", buyer(self));
        Some(done)
    }

    /// Whatever was said: a host that left lets nothing dearer, two copies are
    /// with two members, and what is not over is known to both sides.
    fn holds(&self, now: u64) {
        let book = self.book();
        let running = self.running();
        for id in &running {
            let lease = book.lease(id).unwrap().unwrap();
            assert!(!lease.closed, "over, and still said to run");
            for side in [lease.host, lease.buyer] {
                assert!(book.wallet(side).unwrap().leases.contains(id), "unknown");
            }
            // Checked as it begins: nothing but time changes it after.
            if now >= lease.until_unix || lease.from_unix != now {
                continue;
            }
            let host = book.wallet(lease.host).unwrap();
            if let Rent::Asked(price) = lease.rent {
                assert!(host.cap(now).is_none_or(|cap| price <= cap), "dearer");
            }
            for other in running.iter().filter(|other| *other != id) {
                let other = book.lease(other).unwrap().unwrap();
                let twin = other.buyer == lease.buyer && other.set == lease.set;
                assert!(
                    !twin || now >= other.until_unix || lease.is_apart(&other),
                    "two copies with one member"
                );
            }
        }
    }

    fn running(&self) -> Vec<[u8; 32]> {
        self.listed(LEASES)
    }

    fn listed(&self, among: &[u8]) -> Vec<[u8; 32]> {
        let rows = self.rows.range(among.to_vec()..);
        let running = rows.take_while(|(key, _)| key.starts_with(among));
        running.map(|(key, _)| named(key).unwrap()).collect()
    }

    /// Nobody begins anything more, and each does what it may to have its own
    /// back: nothing stays set aside for ever.
    fn winds_up(&mut self, now: u64) {
        let late = now + 40 * PERIOD;
        for who in 0..self.members.len() {
            let wallet = self.book().wallet(self.members[who].user_id()).unwrap();
            for want in wallet.wants {
                self.say(who, Entry::Close { want }, late).unwrap();
            }
            for cash in wallet.cashes {
                self.cashier(Entry::Unpaid { cash }, late).unwrap();
            }
        }
        for lease in self.running() {
            let known = self.book().lease(&lease).unwrap().unwrap();
            let mut members = self.members.iter();
            let who = members.position(|it| it.user_id() == known.host).unwrap();
            for period in known.periods() {
                let _ = self.say(who, Entry::Settle { lease, period }, late);
            }
            let leases = vec![lease];
            let _ = self.cashier(Entry::Lapse { leases }, late);
        }
        assert_eq!(self.running().len(), 0, "a lease is never over");
        for member in &self.members {
            let wallet = self.book().wallet(member.user_id()).unwrap();
            let aside = (wallet.held, wallet.caution, wallet.leaving);
            assert_eq!(aside, (0, 0, 0), "set aside for ever");
        }
        assert_eq!(self.book().totals().unwrap().backed, 0);
    }

    /// A bid for `id`, in one of its offers, for as little as it takes.
    fn random_bid(&self, next: &mut impl FnMut(u64) -> u64, (who, id): (usize, [u8; 32])) -> Entry {
        let want = self.book().want(&id).unwrap();
        let me = self.members[who].user_id();
        let other = self.members[usize::try_from(next(4)).unwrap()].user_id();
        let instead = (next(2) == 0).then_some(other);
        let under = want.and_then(|want| want.under(me, instead)).unwrap_or(0);
        let offers = self.book().wallet(me).unwrap().offers;
        let at = usize::try_from(next(offers.len().max(1) as u64)).unwrap();
        Entry::Bid {
            want: id,
            offer: offers.get(at).copied().unwrap_or(id),
            price: under.saturating_sub(next(1000)),
            instead,
        }
    }

    fn random_take(&self, next: &mut impl FnMut(u64) -> u64, step: u64) -> Entry {
        Entry::Take {
            offers: {
                let listed = self.listed(OFFERS);
                let copies = 1 + next(3);
                (0..copies).map(|_| any(next, &listed)).collect()
            },
            bytes: TB / (1 + next(20)),
            periods: u8::try_from(next(5)).unwrap(),
            most: Amount::MAX,
            renews: next(2) == 0,
            fit: Fit::default(),
            nonce: step,
        }
    }

    /// How much of a period some leases were there, whatever is true.
    fn random_there(&self, next: &mut impl FnMut(u64) -> u64, now: u64) -> Entry {
        let ago = u32::try_from(next(3)).unwrap();
        let leases = self.running().into_iter().map(|lease| {
            let there = u16::try_from(next(1001)).unwrap();
            (lease, there)
        });
        Entry::There {
            leases: leases.collect(),
            period: period_of(now).saturating_sub(ago),
        }
    }
}

fn any(next: &mut impl FnMut(u64) -> u64, ids: &[[u8; 32]]) -> [u8; 32] {
    let at = usize::try_from(next(ids.len().max(1) as u64)).unwrap();
    ids.get(at).copied().unwrap_or_default()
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

/// Thousands of entries, sensible or not: after each, every cent is where the
/// sums say (`World::put`) and [`World::holds`]; at the end nothing stays set
/// aside. `FROM=1000 DRAWS=500` for others. Sabotages: round a settlement up;
/// have a buyer pay what a host failed; let a host that left ask for more.
#[test]
fn red_team_no_sequence_of_entries_makes_or_loses_money() {
    let read = |name, or| std::env::var(name).map_or(or, |n| n.parse().unwrap());
    let (from, draws): (u64, u64) = (read("FROM", 1), read("DRAWS", 1));
    let moved = (from..from + draws).map(|seed| {
        println!("{seed}");
        drawn(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    });
    assert!(moved.sum::<usize>() > 0);
}

fn drawn(seed: u64) -> usize {
    let mut world = World::new();
    world.terms.copies = 1 + u8::try_from(seed % 2 * (seed >> 1) % 2).unwrap();
    world.with_stakes();
    let mut random = seed;
    let mut next = move |below: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % below
    };
    let (mut ids, mut now, mut taken, mut moved) = (vec![[0u8; 32]], START, 0, 0);
    for step in 0..2000 {
        world.holds(now);
        now += next(PERIOD / 20);
        let who = usize::try_from(next(4)).unwrap();
        let running = world.running();
        // A lease as often as whatever was named last.
        let id = any(&mut next, if step % 2 == 0 { &ids } else { &running });
        let period = period_of(now).saturating_sub(u32::try_from(next(3)).unwrap());
        let entry = match next(20) {
            0 => Entry::Offer {
                device: world.cashier.device_id(),
                bytes: TB * (1 + next(4)),
                price: Price::Asked(next(9) * KILO + next(1000)),
                until_unix: now + PERIOD * (1 + next(13)),
                nonce: step,
            },
            1 | 2 => world.random_take(&mut next, step),
            3 if who == 3 => Entry::Offer {
                device: world.cashier.device_id(),
                bytes: TB * (1 + next(4)),
                price: Price::House,
                until_unix: now + PERIOD * (1 + next(13)),
                nonce: step,
            },
            3..=6 => Entry::Settle { lease: id, period },
            7 => {
                let elsewhere = world.random_loss(&mut next, &running, now);
                moved += usize::from(elsewhere.is_some());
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
            12 | 13 => world.random_bid(&mut next, (who, id)),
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
                world.pay_in(who, 10 * TOKEN + next(90 * KILO));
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
    world.winds_up(now);
    let totals = world.book().totals().unwrap();
    println!("{taken} taken, {moved} had elsewhere");
    assert!(taken > 4 && totals.pot > 0, "{taken}: {totals:?}");
    moved
}
