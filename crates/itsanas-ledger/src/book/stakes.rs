//! What a host sets aside for the time it still has to keep a copy.
//!
//! An offer far under the usual price costs its host the difference if it does
//! not keep to it: that is what the copy costs elsewhere. Whoever offers for
//! nothing, rents from itself and vanishes, has paid for its own replacement.

use itsanas_crypto::UserId;
use serde::{Deserialize, Serialize};

use super::leases::{Lease, Rent, over};
use super::tokens::{Amount, Tariff};
use super::{Book, Result, Rows, Terms, WALLET, Wallet, add, key, no, take};

/// What a host that asks `price` a period loses for each period it leaves
/// early: what a copy costs elsewhere, a quarter over the price `usual` of a
/// place, less what its buyer goes on paying; and some of the price at least.
#[must_use]
pub fn stake(price: Amount, usual: Amount, per_mille: u16) -> Amount {
    let elsewhere = usual.saturating_add(usual / 4);
    let least = u128::from(price.max(usual)) * u128::from(per_mille) / 1000;
    let least = u64::try_from(least).unwrap_or(u64::MAX);
    elsewhere.saturating_sub(price).max(least)
}

/// What a member has to back what it keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backs {
    /// Tokens.
    pub free: Amount,
    /// The room it may still let without them, at the usual price or over.
    pub unbacked: u64,
}

impl Backs {
    /// Whether that is enough for `bytes` at `price` a period, the usual being
    /// `usual`, when `needs` is at stake.
    #[must_use]
    pub const fn bears(&self, (bytes, price, usual): (u64, Amount, Amount), needs: Amount) -> bool {
        // A price is of whole mebibytes, the usual one is not.
        let fair = price.saturating_add(usual / 1000) >= usual;
        self.free >= needs || (fair && self.unbacked >= bytes)
    }
}

impl Lease {
    /// What its host is to have at stake at `at`.
    #[must_use]
    pub fn needs(&self, at: u64) -> Amount {
        over(self.stake, self.agreed_end.saturating_sub(at))
    }

    /// What it costs over a period.
    #[must_use]
    pub fn a_period(&self) -> Amount {
        self.rent.ahead(self.bytes, 1)
    }
}

impl<R: Rows> Book<'_, R> {
    /// What one place of `bytes` usually costs a period: the tariff of the
    /// house, and no average of what is asked, which anybody can bend.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn usual(&self, bytes: u64) -> Result<Amount> {
        let place = |tariff: Tariff| tariff.a_place(bytes, 1, self.terms.copies);
        Ok(self.tariff()?.map_or(0, place))
    }

    /// What `user` has to back new room with.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn backs(&self, user: UserId, now: u64) -> Result<Backs> {
        let wallet = self.wallet(user)?;
        let mut taken: u64 = 0;
        for id in &wallet.leases {
            let lease = self.lease(id)?.filter(|lease| lease.host == user);
            if let Some(lease) = lease
                && now < lease.until_unix
                && lease.caution < lease.needs(now)
            {
                taken = taken.saturating_add(lease.bytes);
            }
        }
        for id in &wallet.bids {
            let Some(want) = self.want(id)? else {
                continue;
            };
            let mine = want.best.iter().find(|best| best.host == user);
            if let Some(mine) = mine
                && mine.caution < self.bid_needs(&want, mine.price)?
            {
                taken = taken.saturating_add(want.bytes);
            }
        }
        let kept = u64::from(self.record(user)?.kept);
        let may = self.terms.unbacked.saturating_mul(kept + 1);
        Ok(Backs {
            free: wallet.free,
            unbacked: may.saturating_sub(taken),
        })
    }

    /// What the host of `lease` has to lock for it to run from `now`; `None`
    /// when it has not enough.
    pub(super) fn may_stake(&self, lease: &Lease, now: u64) -> Result<Option<Amount>> {
        let more = lease.needs(now).saturating_sub(lease.caution);
        let backs = self.backs(lease.host, now)?;
        let asks = (lease.bytes, lease.a_period(), self.usual(lease.bytes)?);
        let house = matches!(lease.rent, Rent::Flat { .. });
        Ok((house || backs.bears(asks, more)).then(|| more.min(backs.free)))
    }

    /// Have the host of `lease` set its stake aside.
    pub(super) fn lock(&mut self, lease: &mut Lease, now: u64) -> Result<()> {
        let Some(locks) = self.may_stake(lease, now)? else {
            return no("its host has not enough on its account to stand by that price");
        };
        let mut host = self.wallet(lease.host)?;
        host.free = take(host.free, locks)?;
        host.caution = add(host.caution, locks)?;
        lease.caution = add(lease.caution, locks)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)
    }

    /// `amount` of what the host of `lease` had at stake is its own again.
    pub(super) fn unlock(&mut self, lease: &mut Lease, amount: Amount) -> Result<()> {
        let mut host = self.wallet(lease.host)?;
        lease.caution = take(lease.caution, amount)?;
        host.caution = take(host.caution, amount)?;
        host.free = add(host.free, amount)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)
    }
}

impl Wallet {
    /// The most it may ask at `now`, while a lease it left was to run.
    #[must_use]
    pub fn cap(&self, now: u64) -> Option<Amount> {
        let running = self.capped.iter().filter(|(_, until)| now < *until);
        running.map(|(price, _)| *price).min()
    }

    pub(super) fn may_ask(&self, price: Amount, now: u64) -> Result<()> {
        if self.cap(now).is_some_and(|cap| price > cap) {
            return no("you left a lease before its end: until then, you let nothing for more");
        }
        Ok(())
    }

    /// It left a lease at `price` that was to run until `until`.
    pub(super) fn left_at(&mut self, price: Amount, until: u64, now: u64) {
        self.capped.retain(|(_, until)| now < *until);
        // Those that say no more than another are of no use.
        self.capped
            .retain(|(other, ends)| *other < price || *ends > until);
        let said = self.capped.iter();
        if !said
            .clone()
            .any(|(other, ends)| *other <= price && *ends >= until)
        {
            self.capped.push((price, until));
        }
    }
}

impl Terms {
    pub(super) fn stake(&self, price: Amount, usual: Amount) -> Amount {
        stake(price, usual, self.stake_per_mille)
    }
}
