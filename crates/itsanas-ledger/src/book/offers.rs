//! Room looked for and room offered: at a price, at the house's tariff, or to
//! whoever asks least.

use itsanas_crypto::{DeviceId, UserId};
use itsanas_placement::Country;
use serde::{Deserialize, Serialize};

use super::leases::{Lease, Rent};
use super::tokens::{Amount, Price};
use super::{
    Book, ENDING, Entry, LEAST_BYTES, LEAST_PRICE, MAX_OPEN, MAX_PERIODS, MAX_PRICE, MOST_BYTES,
    OFFER, PERIOD, PRICED, Result, Rows, WALLET, WANT, WANTED, add, key, named, no, take,
};
use crate::block::Hash;

/// The least time given to bid, and the most.
pub const BIDS_FOR: std::ops::RangeInclusive<u64> = 3_600..=7 * 86_400;
/// A bid in the last of it gives the others this long to answer,
pub const ANSWER: u64 = 600;
/// up to this long after the time first said.
pub const LATEST: u64 = 2 * 3_600;

/// Offers past their end taken off the list with each one made.
const SWEPT: usize = 4;

/// Room somebody offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub host: UserId,
    pub device: DeviceId,
    pub bytes: u64,
    pub left: u64,
    pub price: Price,
    pub until_unix: u64,
    pub open: bool,
    /// Room of it was found missing: nothing begins there any more, not even
    /// what its host had bid for.
    pub failed: bool,
}

/// Who asks least so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    pub host: UserId,
    pub device: DeviceId,
    /// Whose room is set apart for it.
    pub offer: Hash,
    pub price: Amount,
}

/// Room somebody wants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub buyer: UserId,
    pub bytes: u64,
    pub periods: u8,
    pub ceiling: Amount,
    pub countries: Vec<Country>,
    /// How much of the time the machine that keeps it was there, at least.
    pub least_there: u16,
    pub renews: bool,
    pub closes_unix: u64,
    /// When it closes whatever is bid.
    pub latest_unix: u64,
    pub held: Amount,
    pub best: Option<Best>,
}

impl Wanted {
    /// The most the next bid may ask: a hundredth under the best so far.
    #[must_use]
    pub fn under(&self) -> Option<Amount> {
        match self.best {
            None => Some(self.ceiling),
            Some(best) => best.price.checked_sub((best.price / 100).max(1)),
        }
        .filter(|under| *under >= LEAST_PRICE)
    }
}

fn priced(id: &Hash, price: Price) -> Vec<u8> {
    let price = match price {
        Price::Asked(price) => price,
        // The house first, whatever its tariff comes to.
        Price::House => 0,
    };
    [&[PRICED], price.to_be_bytes().as_slice(), id].concat()
}

fn wanted(id: &Hash, want: &Wanted) -> Vec<u8> {
    [&[WANTED], want.latest_unix.to_be_bytes().as_slice(), id].concat()
}

fn ending(id: &Hash, until_unix: u64) -> Vec<u8> {
    [&[ENDING], until_unix.to_be_bytes().as_slice(), id].concat()
}

const fn a_size(bytes: u64) -> bool {
    LEAST_BYTES <= bytes && bytes <= MOST_BYTES
}

impl<R: Rows> Book<'_, R> {
    /// # Errors
    ///
    /// When the store fails.
    pub fn offer(&self, id: &Hash) -> Result<Option<Offered>> {
        self.read(&key(OFFER, id))
    }

    /// # Errors
    ///
    /// When the store fails.
    pub fn want(&self, id: &Hash) -> Result<Option<Wanted>> {
        self.read(&key(WANT, id))
    }

    pub(super) fn put_up(&mut self, id: Hash, host: UserId, entry: &Entry, now: u64) -> Result<()> {
        let Entry::Offer {
            device,
            bytes,
            price,
            until_unix,
            ..
        } = entry
        else {
            return no("not an offer");
        };
        if !a_size(*bytes) {
            return no("an offer is of 1 GB to 1 PB");
        }
        match price {
            Price::Asked(price) if !(LEAST_PRICE..=MAX_PRICE).contains(price) => {
                return no("a terabyte is a token to a million a month");
            }
            Price::House if self.tariff()?.is_none_or(|tariff| tariff.host != host) => {
                return no("only the house offers room at its tariff");
            }
            _ => {}
        }
        if *until_unix <= now {
            return no("that offer is already over");
        }
        if self.offer(&id)?.is_some() {
            return no("that offer is already made");
        }
        let mut wallet = self.wallet(host)?;
        if wallet.offers.len() >= MAX_OPEN {
            return no("too many offers at once: withdraw one");
        }
        wallet.begins(now)?;
        wallet.offers.push(id);
        let offered = Offered {
            host,
            device: *device,
            bytes: *bytes,
            left: *bytes,
            price: *price,
            until_unix: *until_unix,
            open: true,
            failed: false,
        };
        self.rows.put(&ending(&id, *until_unix), &[])?;
        self.keep_offer(&id, &offered, now)?;
        self.write(&key(WALLET, host.as_bytes()), &wallet)?;
        self.sweep(now)
    }

    /// Withdraw offers whose end has passed, more of them than are made:
    /// nobody else does when their host is gone, and whoever lists offers would
    /// go through them all.
    fn sweep(&mut self, now: u64) -> Result<()> {
        for _ in 0..SWEPT {
            let first = self.rows.first(&[ENDING])?;
            let Some((id, row)) = first.and_then(|row| Some((named(&row)?, row))) else {
                break;
            };
            let Some(mut offered) = self.offer(&id)? else {
                self.rows.remove(&row)?;
                continue;
            };
            if now < offered.until_unix {
                break;
            }
            self.rows.remove(&row)?;
            offered.open = false;
            self.keep_offer(&id, &offered, now)?;
            self.drop_offer(&id, &offered)?;
        }
        Ok(())
    }

    pub(super) fn keep_offer(&mut self, id: &Hash, offered: &Offered, now: u64) -> Result<()> {
        let listed = priced(id, offered.price);
        if offered.open && offered.left >= LEAST_BYTES && now < offered.until_unix {
            self.rows.put(&listed, &[])?;
        } else {
            self.rows.remove(&listed)?;
        }
        self.write(&key(OFFER, id), offered)
    }

    /// `bytes` of the offer are free again.
    pub(super) fn give_room_back(&mut self, id: &Hash, bytes: u64, now: u64) -> Result<()> {
        let Some(mut offered) = self.offer(id)? else {
            return Ok(());
        };
        offered.left = offered.left.saturating_add(bytes).min(offered.bytes);
        self.keep_offer(id, &offered, now)?;
        self.drop_offer(id, &offered)
    }

    pub(super) fn withdraw(&mut self, id: &Hash, user: UserId, now: u64) -> Result<()> {
        if let Some(want) = self.want(id)?.filter(|want| want.buyer == user) {
            if want.best.is_some() {
                return no("somebody has already bid for it");
            }
            return self.give_up(id, &want);
        }
        let Some(mut offered) = self.offer(id)?.filter(|offered| offered.host == user) else {
            return no("that is not an offer of yours");
        };
        if !offered.open {
            return no("that offer is already withdrawn");
        }
        offered.open = false;
        self.keep_offer(id, &offered, now)?;
        self.drop_offer(id, &offered)
    }

    /// Forget a withdrawn offer once nobody rents from it.
    pub(super) fn drop_offer(&mut self, id: &Hash, offered: &Offered) -> Result<()> {
        if offered.open || offered.left < offered.bytes {
            return Ok(());
        }
        let mut wallet = self.wallet(offered.host)?;
        wallet.offers.retain(|offer| offer != id);
        self.rows.remove(&key(OFFER, id))?;
        self.rows.remove(&ending(id, offered.until_unix))?;
        self.write(&key(WALLET, offered.host.as_bytes()), &wallet)
    }

    pub(super) fn take(&mut self, id: Hash, buyer: UserId, entry: &Entry, now: u64) -> Result<()> {
        let Entry::Take {
            offer,
            bytes,
            periods,
            most,
            renews,
            countries,
            instead,
            ..
        } = entry
        else {
            return no("not a lease");
        };
        let Some(mut offered) = self.offer(offer)?.filter(|offered| offered.open) else {
            return no("that offer is gone");
        };
        if offered.host == buyer {
            return no("room of your own needs no lease");
        }
        if !(1..=MAX_PERIODS).contains(periods) || *bytes < LEAST_BYTES {
            return no("a lease is of 1 GB or more, for 1 to 12 periods");
        }
        let until_unix = now.saturating_add(u64::from(*periods) * PERIOD);
        if until_unix > offered.until_unix {
            return no("the offer ends before that lease would");
        }
        if offered.left < *bytes {
            return no("the offer has less room left than that");
        }
        let rent = match offered.price {
            Price::Asked(price) => Rent::Asked(price),
            Price::House => {
                let tariff = self.tariff()?.filter(|tariff| tariff.host == offered.host);
                let Some(tariff) = tariff else {
                    return no("the house has no tariff any more");
                };
                let price = tariff.a_period(*bytes, *periods);
                Rent::Flat {
                    price,
                    off: tariff.a_period(*bytes, 1) - price,
                }
            }
        };
        if rent.ahead(*bytes, *periods) > *most {
            return no("it costs more than what you agreed to");
        }
        if countries.len() > 300 {
            return no("there are not that many countries");
        }
        offered.left -= bytes;
        let lease = Lease {
            ahead: *periods,
            renews: *renews,
            countries: countries.clone(),
            ..Lease::new(
                (*offer, offered.host, offered.device),
                buyer,
                (*bytes, rent),
                now,
            )
        };
        let mut wallet = self.wallet(buyer)?;
        wallet.begins(now)?;
        self.write(&key(WALLET, buyer.as_bytes()), &wallet)?;
        if let Some(old) = instead {
            self.moved(old, &lease, id, now)?;
        }
        self.begin(id, lease, now)?;
        self.keep_offer(offer, &offered, now)
    }

    pub(super) fn ask_for(
        &mut self,
        id: Hash,
        buyer: UserId,
        entry: &Entry,
        now: u64,
    ) -> Result<()> {
        let Entry::Want {
            bytes,
            periods,
            ceiling,
            countries,
            least_there,
            closes_unix,
            renews,
            ..
        } = entry
        else {
            return no("not room wanted");
        };
        if !a_size(*bytes)
            || !(1..=MAX_PERIODS).contains(periods)
            || !(LEAST_PRICE..=MAX_PRICE).contains(ceiling)
        {
            return no("room is of 1 GB to 1 PB, for 1 to 12 periods, at a token to a million");
        }
        if !BIDS_FOR.contains(&closes_unix.saturating_sub(now)) {
            return no("others have an hour to a week to bid");
        }
        if countries.len() > 300 {
            return no("there are not that many countries");
        }
        if *least_there > 1000 {
            return no("no machine is there more than all the time");
        }
        if self.want(&id)?.is_some() || self.lease(&id)?.is_some() {
            return no("that is already asked for");
        }
        let held = Rent::Asked(*ceiling).ahead(*bytes, *periods);
        let mut wallet = self.wallet(buyer)?;
        if wallet.leases.len() + wallet.wants.len() >= MAX_OPEN {
            return no("too many leases at once: end one");
        }
        let Some(free) = wallet.free.checked_sub(held) else {
            return no("there is not that much on the account");
        };
        wallet.begins(now)?;
        wallet.free = free;
        wallet.held = add(wallet.held, held)?;
        wallet.wants.push(id);
        let want = Wanted {
            buyer,
            bytes: *bytes,
            periods: *periods,
            ceiling: *ceiling,
            countries: countries.clone(),
            least_there: *least_there,
            renews: *renews,
            closes_unix: *closes_unix,
            latest_unix: closes_unix.saturating_add(LATEST),
            held,
            best: None,
        };
        self.rows.put(&wanted(&id, &want), &[])?;
        self.write(&key(WANT, &id), &want)?;
        self.write(&key(WALLET, buyer.as_bytes()), &wallet)
    }

    /// Bid `price` for a want, in the room of `offer`, which is set apart
    /// until somebody asks less.
    pub(super) fn bid(
        &mut self,
        id: &Hash,
        (host, offer, price): (UserId, Hash, Amount),
        now: u64,
    ) -> Result<()> {
        let Some(mut want) = self.want(id)? else {
            return no("nobody wants that any more");
        };
        if want.buyer == host {
            return no("room of your own needs no lease");
        }
        if now >= want.closes_unix {
            return no("the time to bid is over");
        }
        if price < LEAST_PRICE || want.under().is_none_or(|under| price > under) {
            return no("somebody asks as little, or it is over what is offered");
        }
        if let Some(before) = want.best {
            let mut wallet = self.wallet(before.host)?;
            wallet.bids.retain(|bid| bid != id);
            self.write(&key(WALLET, before.host.as_bytes()), &wallet)?;
            self.give_room_back(&before.offer, want.bytes, now)?;
        }
        let Some(mut offered) = self.offer(&offer)?.filter(|offered| offered.host == host) else {
            return no("a bid is made with room you offer");
        };
        let ends = want
            .latest_unix
            .saturating_add(u64::from(want.periods) * PERIOD);
        if !offered.open || offered.until_unix < ends {
            return no("your offer ends before that lease would");
        }
        let Some(left) = offered.left.checked_sub(want.bytes) else {
            return no("your offer has less room left than that");
        };
        offered.left = left;
        self.keep_offer(&offer, &offered, now)?;
        let mut wallet = self.wallet(host)?;
        if wallet.leases.len() + wallet.bids.len() >= MAX_OPEN * 16 {
            return no("too many leases at once: end one");
        }
        wallet.begins(now)?;
        wallet.bids.push(*id);
        want.best = Some(Best {
            host,
            device: offered.device,
            offer,
            price,
        });
        want.closes_unix = want
            .closes_unix
            .max(now.saturating_add(ANSWER))
            .min(want.latest_unix);
        self.write(&key(WALLET, host.as_bytes()), &wallet)?;
        self.write(&key(WANT, id), &want)
    }

    pub(super) fn close(&mut self, id: &Hash, user: UserId, now: u64) -> Result<()> {
        let Some(want) = self.want(id)? else {
            return no("nobody wants that any more");
        };
        if want.buyer != user && want.best.is_none_or(|best| best.host != user) {
            return no("that is between its buyer and who asked least");
        }
        if now < want.closes_unix {
            return no("others may still bid");
        }
        self.give_up(id, &want)?;
        let Some(best) = want.best else {
            return Ok(());
        };
        let mut host = self.wallet(best.host)?;
        host.bids.retain(|bid| bid != id);
        let full = host.leases.len() >= MAX_OPEN * 16;
        self.write(&key(WALLET, best.host.as_bytes()), &host)?;
        let ends = now.saturating_add(u64::from(want.periods) * PERIOD);
        let stands = self
            .offer(&best.offer)?
            .is_some_and(|offered| !offered.failed && ends <= offered.until_unix);
        if full || !stands {
            // It took others meanwhile, or nobody closed this for so long that
            // the room is gone: the buyer has its tokens back.
            return self.give_room_back(&best.offer, want.bytes, now);
        }
        let lease = Lease {
            ahead: want.periods,
            renews: want.renews,
            countries: want.countries.clone(),
            ..Lease::new(
                (best.offer, best.host, best.device),
                want.buyer,
                (want.bytes, Rent::Asked(best.price)),
                now,
            )
        };
        self.begin(*id, lease, now)
    }

    /// The want is gone, and what was set aside for it is back.
    fn give_up(&mut self, id: &Hash, want: &Wanted) -> Result<()> {
        let mut wallet = self.wallet(want.buyer)?;
        wallet.held = take(wallet.held, want.held)?;
        wallet.free = add(wallet.free, want.held)?;
        wallet.wants.retain(|other| other != id);
        self.rows.remove(&wanted(id, want))?;
        self.rows.remove(&key(WANT, id))?;
        self.write(&key(WALLET, want.buyer.as_bytes()), &wallet)
    }
}
