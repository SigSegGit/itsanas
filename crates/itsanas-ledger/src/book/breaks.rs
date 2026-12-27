//! A copy whose host left or lost it, and where it goes on.
//!
//! The rent not served and what the host had at stake wait on the lease. The
//! cashier says who keeps the copy from then on, neither side does: a buyer
//! that chose could have it at its own second account, and be paid by the
//! first host. What is left of the rent is the buyer's; nothing of the host's
//! ever is, nor is anybody else's money ever added.

use itsanas_crypto::UserId;

use super::leases::{EXTENDS_WITHIN, Ended, Lease, Rent, over, period_of};
use super::offers::Draft;
use super::tokens::Amount;
use super::{Book, LEASE, Moved, PERIOD, Result, Rows, TOTALS, WALLET, add, key, no, take};
use crate::block::Hash;

/// For less time than that, no copy is worth moving.
const LEAST_LEFT: u64 = 86_400;

/// What there is to have a copy elsewhere with, until when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sought {
    pub until_unix: u64,
    /// The most it may cost until then.
    pub most: Amount,
    /// That was paid already: its buyer adds nothing.
    pub paid: bool,
}

/// What is left on a lease that ended before its time, once what may still be
/// said to be owed for it is set apart.
struct Left {
    held: Amount,
    backed: Amount,
    owing: (Amount, Amount),
}

impl Lease {
    fn left(&self, now: u64) -> Left {
        // Of each period in turn, from what the ones before leave.
        let mut rest = self.clone();
        for (due, ran) in self.unsettled(now) {
            let (held, backed) = rest.split(due.min(rest.held.saturating_add(rest.backed)), ran);
            rest.held -= held;
            rest.backed -= backed;
        }
        Left {
            held: rest.held,
            backed: rest.backed,
            owing: (self.held - rest.held, self.backed - rest.backed),
        }
    }

    /// What its buyer has paid of the time from `now` to its end, as far as it
    /// is there: rounded down at each period.
    fn unserved(&self, now: u64) -> Amount {
        let time = over(self.pays, self.agreed_end.saturating_sub(now));
        let time = time.saturating_add(u64::from(self.ahead) + 1);
        time.min(self.left(now).held)
    }
}

impl<R: Rows> Book<'_, R> {
    /// The room of `leases` is not there any more.
    pub(super) fn failed(&mut self, leases: &[Hash], now: u64) -> Result<()> {
        let mut news = false;
        for id in leases {
            let runs = |lease: &Lease| !lease.closed && now < lease.until_unix;
            if let Some(lease) = self.lease(id)?.filter(runs) {
                news = true;
                self.broken(id, lease, true, now)?;
            }
        }
        if news {
            Ok(())
        } else {
            no("none of those runs")
        }
    }

    /// The host of `lease` leaves it before its end, or `lost` what it kept:
    /// what it meant to does not matter. The period that runs is not paid.
    pub(super) fn broken(
        &mut self,
        id: &Hash,
        mut lease: Lease,
        lost: bool,
        now: u64,
    ) -> Result<()> {
        lease.ended = Some(Ended {
            by: lease.host,
            sought: true,
        });
        lease.until_unix = now.max(lease.from_unix);
        if !lease.periods().is_empty() {
            let at = lease.row(period_of(lease.until_unix - 1));
            if lease.said[at].paid.is_none() {
                (lease.said[at].there, lease.said[at].paid) = (Some(0), Some(0));
            }
        }
        self.recall(lease.host, |record| {
            record.left += 1;
            record.failed += u32::from(lost);
        })?;
        let lost_by_host = std::mem::take(&mut lease.caution);
        let mut host = self.wallet(lease.host)?;
        host.caution = take(host.caution, lost_by_host)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        let mut totals = self.totals()?;
        totals.backed = add(totals.backed, lost_by_host)?;
        self.write(TOTALS, &totals)?;
        lease.backed = add(lease.backed, lost_by_host)?;
        self.note(lease.host, now, Moved::Lost, lost_by_host)?;
        self.no_dearer(&lease, now)?;
        if let Some(mut offered) = self.offer(&lease.offer)? {
            offered.open = false;
            offered.failed |= lost;
            self.keep_offer(&lease.offer, &offered, now)?;
        }
        self.give_room_back(&lease.offer, lease.bytes, now)?;
        self.close_if_over(id, lease, now)
    }

    /// Until `lease` was to end, its host lets nothing for more than it: what
    /// it left is not to be let again to somebody who pays better.
    pub(super) fn no_dearer(&mut self, lease: &Lease, now: u64) -> Result<()> {
        let Rent::Asked(price) = lease.rent else {
            return Ok(());
        };
        let mut host = self.wallet(lease.host)?;
        host.left_at(price, lease.agreed_end, now);
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        for id in host.offers {
            if let Some(mut offered) = self.offer(&id)?
                && offered.open
                && offered.asks().is_some_and(|asked| asked > price)
            {
                offered.open = false;
                self.keep_offer(&id, &offered, now)?;
                self.drop_offer(&id, &offered)?;
            }
        }
        Ok(())
    }

    /// Whether the copy that `lease` was is to be had elsewhere at `now`, and
    /// with what: for the time that was paid, the rent not served and what its
    /// host lost; after, when its buyer would go on and this one does not, what
    /// it agreed to pay beyond the others.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn sought(&self, id: &Hash, lease: &Lease, now: u64) -> Result<Option<Sought>> {
        if lease.instead.is_some() || lease.ended.is_some_and(|ended| !ended.sought) {
            return Ok(None);
        }
        if lease.ended.is_some() && !lease.closed && now + LEAST_LEFT <= lease.agreed_end {
            return Ok(Some(Sought {
                until_unix: lease.agreed_end,
                most: add(lease.unserved(now), lease.left(now).backed)?,
                paid: true,
            }));
        }
        let near = now.saturating_add(EXTENDS_WITHIN) >= lease.agreed_end;
        if !lease.renews || !near {
            return Ok(None);
        }
        let (going, spent) = self.going_on(lease, now)?;
        if going.contains(id) {
            return Ok(None);
        }
        let on = self.together(lease.buyer, &lease.set, now)?;
        let on = on.iter().map(|(_, it)| it.agreed_end).max().unwrap_or(0);
        // A rent of which nothing runs any more is over: it does not come back
        // by itself, whatever its buyer has rented since.
        if on == 0 {
            return Ok(None);
        }
        let ahead = u64::from(lease.ahead) * PERIOD;
        let until_unix = if on > lease.agreed_end {
            on
        } else {
            lease.agreed_end.saturating_add(ahead)
        };
        if now + LEAST_LEFT > until_unix {
            return Ok(None);
        }
        let budget = over(lease.agreed.saturating_sub(spent), until_unix - now);
        let most = budget.min(self.wallet(lease.buyer)?.free);
        Ok(Some(Sought {
            until_unix,
            most,
            paid: false,
        }))
    }

    /// The copy that `old` was goes on in the room of `offer`, by the name
    /// `id`.
    pub(super) fn replace(&mut self, id: Hash, old: &Hash, offer: &Hash, now: u64) -> Result<()> {
        let Some(mut before) = self.lease(old)? else {
            return no("there is no such lease");
        };
        let Some(sought) = self.sought(old, &before, now)? else {
            return no("that copy is not to be had elsewhere");
        };
        let left = sought.until_unix - now;
        let draft = Draft {
            buyer: before.buyer,
            set: before.set,
            copies: before.copies,
            bytes: before.bytes,
            periods: before.ahead,
            until_unix: sought.until_unix,
            renews: before.renews,
            fit: &before.fit,
        };
        let mut lease = self.lease_of(offer, &draft, now)?;
        let doubted = sought.paid && before.ended.is_some_and(|ended| ended.by == before.buyer);
        if doubted {
            // The year goes on, and what cutting it short costs with it.
            lease.owes_house = before.owed_again(before.until_unix);
        }
        let of_a_year = doubted && matches!(before.rent, Rent::Flat { off, .. } if off > 0);
        if sought.paid
            && !of_a_year
            && let Rent::Flat { off, .. } = &mut lease.rent
        {
            // Its buyer bought no year of the house: the cashier put it there.
            *off = 0;
        }
        let others = self.together(before.buyer, &before.set, now)?;
        let mut others = others.iter().filter(|(other, _)| other != old);
        if !lease.is_apart(&before) || !others.all(|(_, other)| lease.is_apart(other)) {
            return no("two copies with one member are one copy: take another");
        }
        let cost = lease.rent.over(lease.bytes, left);
        if cost > sought.most {
            return no("it costs more than there is for it");
        }
        lease.agreed = before.agreed;
        let (mut held, mut backed) = (cost, 0);
        if sought.paid {
            lease.pays = before.pays;
            let left = before.left(now);
            held = cost.min(before.unserved(now));
            backed = cost - held;
            let mut buyer = self.wallet(before.buyer)?;
            buyer.held = take(buyer.held, left.held)?;
            buyer.free = add(buyer.free, left.held)?;
            self.write(&key(WALLET, before.buyer.as_bytes()), &buyer)?;
            self.note(before.buyer, now, Moved::Returned, left.held)?;
            (before.held, before.backed) = left.owing;
            self.keep_in_pot(take(left.backed, backed)?)?;
        }
        before.instead = Some(id);
        if before.closed {
            self.write(&key(LEASE, old), &before)?;
        } else {
            self.close_if_over(old, before, now)?;
        }
        self.begin(id, lease, (held, backed), now)
    }

    /// `spare` of what hosts lost is not needed.
    pub(super) fn keep_in_pot(&mut self, spare: Amount) -> Result<()> {
        let mut totals = self.totals()?;
        totals.backed = take(totals.backed, spare)?;
        totals.pot = add(totals.pot, spare)?;
        self.write(TOTALS, &totals)
    }

    /// Nobody could be found for `leases` until they were to end.
    pub(super) fn lapse(&mut self, leases: &[Hash], now: u64) -> Result<()> {
        let mut news = false;
        for id in leases {
            let over = |lease: &Lease| !lease.closed && now >= lease.agreed_end;
            if let Some(lease) = self.lease(id)?.filter(over) {
                self.close_if_over(id, lease, now)?;
                news |= self.lease(id)?.is_some_and(|lease| lease.closed);
            }
        }
        if news {
            Ok(())
        } else {
            no("none of those is over")
        }
    }

    /// The buyer ends what it rents as `set`: what is looked for elsewhere is
    /// not any more.
    pub(super) fn stop_looking(&mut self, buyer: UserId, set: &Hash, now: u64) -> Result<()> {
        let wallet = self.wallet(buyer)?;
        for id in wallet.leases.iter().chain(&wallet.closed) {
            let over = |lease: &Lease| lease.set == *set && now >= lease.until_unix;
            let Some(mut lease) = self.lease(id)?.filter(over) else {
                continue;
            };
            lease.renews = false;
            if let Some(ended) = lease.ended.filter(|ended| ended.sought) {
                // Nothing goes on of a year its buyer cut short.
                if ended.by == lease.buyer && lease.instead.is_none() {
                    lease.owes = lease.owed_again(lease.until_unix);
                }
                lease.ended = Some(Ended {
                    sought: false,
                    ..ended
                });
            }
            if lease.closed {
                self.write(&key(LEASE, id), &lease)?;
            } else {
                self.close_if_over(id, lease, now)?;
            }
        }
        Ok(())
    }
}
