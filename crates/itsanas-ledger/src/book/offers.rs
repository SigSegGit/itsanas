//! Room looked for and room offered: at a price, at the house's tariff, or to
//! whoever asks least.

use itsanas_crypto::{DeviceId, UserId};
use serde::{Deserialize, Serialize};

use super::entry::Fit;
use super::leases::{Lease, Rent};
use super::tokens::{Amount, Price};
use super::{
    Book, ENDING, Entry, LEAST_BYTES, LEAST_PRICE, MAX_COPIES, MAX_OPEN, MAX_PERIODS, MAX_PRICE,
    MOST_BYTES, Moved, OFFER, PERIOD, PRICED, Result, Rows, WALLET, WANT, WANTED, add, key, named,
    no, take,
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

impl Offered {
    /// What it asks for a terabyte, when that is no tariff.
    #[must_use]
    pub const fn asks(&self) -> Option<Amount> {
        match self.price {
            Price::Asked(price) => Some(price),
            Price::House => None,
        }
    }
}

/// What a copy is to be, wherever it is had.
pub(super) struct Draft<'a> {
    pub buyer: UserId,
    pub set: Hash,
    pub copies: u8,
    pub bytes: u64,
    /// Paid at once each time.
    pub periods: u8,
    pub until_unix: u64,
    pub renews: bool,
    pub fit: &'a Fit,
}

/// Who asks least so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    pub host: UserId,
    pub device: DeviceId,
    /// Whose room is set apart for it.
    pub offer: Hash,
    pub price: Amount,
    /// What it has at stake if it has it.
    pub caution: Amount,
}

/// The name of the copy `at` of what is taken as `set`: the first has its own.
fn copy_name(set: &Hash, at: usize) -> Hash {
    if at == 0 {
        return *set;
    }
    let at = [u8::try_from(at).unwrap_or(u8::MAX)];
    itsanas_crypto::message_digest(
        "itsanas v1 copy of a lease",
        &[set.as_slice(), &at].concat(),
    )
}

/// Room somebody wants, in as many places as `copies`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub buyer: UserId,
    pub copies: u8,
    pub bytes: u64,
    pub periods: u8,
    pub ceiling: Amount,
    pub fit: Fit,
    pub renews: bool,
    pub closes_unix: u64,
    /// When it closes whatever is bid.
    pub latest_unix: u64,
    pub held: Amount,
    /// Who asks least so far, each another member; `copies` of them at most.
    pub best: Vec<Best>,
}

impl Wanted {
    /// The bid that the next one of `host` takes the place of: its own, the one
    /// of `instead`, or the dearest once there are as many as wanted.
    #[must_use]
    pub fn replaced(&self, host: UserId, instead: Option<UserId>) -> Option<usize> {
        let of = |host| self.best.iter().position(|best| best.host == host);
        let its_own = of(host).or_else(|| instead.and_then(of));
        let full = self.best.len() >= usize::from(self.copies);
        let dearest = || (0..self.best.len()).max_by_key(|at| self.best[*at].price);
        its_own.or_else(|| full.then(dearest).flatten())
    }

    /// The most the next bid of `host` may ask: a hundredth under the one it
    /// takes the place of.
    #[must_use]
    pub fn under(&self, host: UserId, instead: Option<UserId>) -> Option<Amount> {
        match self.replaced(host, instead).map(|at| self.best[at].price) {
            None => Some(self.ceiling),
            Some(price) => price.checked_sub((price / 100).max(1)),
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
        if let Price::Asked(price) = price {
            wallet.may_ask(*price, now)?;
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
            if !want.best.is_empty() {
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

    /// The lease that `draft` is in the room of `offer`, of which it leaves
    /// less. Nothing is paid yet.
    pub(super) fn lease_of(&mut self, offer: &Hash, draft: &Draft<'_>, now: u64) -> Result<Lease> {
        let Some(mut offered) = self.offer(offer)?.filter(|offered| offered.open) else {
            return no("that offer is gone");
        };
        if offered.host == draft.buyer {
            return no("room of your own needs no lease");
        }
        if draft.until_unix > offered.until_unix {
            return no("the offer ends before that lease would");
        }
        let Some(left) = offered.left.checked_sub(draft.bytes) else {
            return no("the offer has less room left than that");
        };
        let rent = match offered.price {
            Price::Asked(price) => {
                self.wallet(offered.host)?.may_ask(price, now)?;
                Rent::Asked(price)
            }
            Price::House => {
                let tariff = self.tariff()?.filter(|tariff| tariff.host == offered.host);
                let Some(tariff) = tariff else {
                    return no("the house has no tariff any more");
                };
                let copies = self.terms.copies;
                let price = tariff.a_place(draft.bytes, draft.periods, copies);
                Rent::Flat {
                    price,
                    off: tariff.a_place(draft.bytes, 1, copies) - price,
                }
            }
        };
        offered.left = left;
        self.keep_offer(offer, &offered, now)?;
        let mut lease = Lease::new(
            (*offer, offered.host, offered.device),
            (draft.set, draft.copies),
            draft.buyer,
            (draft.bytes, rent),
            (now, draft.until_unix),
        );
        (lease.ahead, lease.renews) = (draft.periods, draft.renews);
        lease.fit = draft.fit.clone();
        lease.pays = lease.a_period();
        lease.stake = self.terms.stake(lease.pays, self.usual(draft.bytes)?);
        Ok(lease)
    }

    pub(super) fn take(&mut self, id: Hash, buyer: UserId, entry: &Entry, now: u64) -> Result<()> {
        let Entry::Take {
            offers,
            bytes,
            periods,
            most,
            renews,
            fit,
            ..
        } = entry
        else {
            return no("not a lease");
        };
        if !(1..=MAX_PERIODS).contains(periods) || *bytes < LEAST_BYTES {
            return no("a lease is of 1 GB or more, for 1 to 12 periods");
        }
        if fit.countries.len() > 300 || fit.least_there > 1000 {
            return no("there are not that many countries, nor that much time");
        }
        let copies = u8::try_from(offers.len()).unwrap_or(u8::MAX);
        if !(self.terms.copies.max(1)..=MAX_COPIES).contains(&copies) {
            return no("room is rented in two places at least, and four at most");
        }
        let mut wallet = self.wallet(buyer)?;
        wallet.begins(now)?;
        self.write(&key(WALLET, buyer.as_bytes()), &wallet)?;
        let draft = Draft {
            buyer,
            set: id,
            copies,
            bytes: *bytes,
            periods: *periods,
            until_unix: now.saturating_add(u64::from(*periods) * PERIOD),
            renews: *renews,
            fit,
        };
        let mut taken: Vec<Lease> = Vec::new();
        for offer in offers {
            let lease = self.lease_of(offer, &draft, now)?;
            if !taken.iter().all(|other| lease.is_apart(other)) {
                return no("two copies with one member are one copy: take another");
            }
            taken.push(lease);
        }
        let costs = |lease: &Lease| lease.rent.ahead(*bytes, *periods);
        let mut asked: Amount = 0;
        let mut agreed: Amount = 0;
        for lease in &taken {
            asked = add(asked, costs(lease))?;
            agreed = add(agreed, lease.pays)?;
        }
        if asked > *most {
            return no("it costs more than what you agreed to");
        }
        for (at, mut lease) in taken.into_iter().enumerate() {
            lease.agreed = agreed;
            let held = costs(&lease);
            self.begin(copy_name(&id, at), lease, (held, 0), now)?;
        }
        Ok(())
    }

    pub(super) fn ask_for(
        &mut self,
        id: Hash,
        buyer: UserId,
        entry: &Entry,
        now: u64,
    ) -> Result<()> {
        let Entry::Want {
            copies,
            bytes,
            periods,
            ceiling,
            fit,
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
        if !(self.terms.copies.max(1)..=MAX_COPIES).contains(copies) {
            return no("room is rented in two places at least, and four at most");
        }
        if !BIDS_FOR.contains(&closes_unix.saturating_sub(now)) {
            return no("others have an hour to a week to bid");
        }
        if fit.countries.len() > 300 || fit.least_there > 1000 {
            return no("there are not that many countries, nor that much time");
        }
        if self.want(&id)?.is_some() || self.lease(&id)?.is_some() {
            return no("that is already asked for");
        }
        let held = Rent::Asked(*ceiling).ahead(*bytes, *periods);
        let held = held.saturating_mul(u64::from(*copies));
        let mut wallet = self.wallet(buyer)?;
        if self.open_of(&wallet)? + usize::from(*copies) > MAX_OPEN {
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
            copies: *copies,
            bytes: *bytes,
            periods: *periods,
            ceiling: *ceiling,
            fit: fit.clone(),
            renews: *renews,
            closes_unix: *closes_unix,
            latest_unix: closes_unix.saturating_add(LATEST),
            held,
            best: Vec::new(),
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
        instead: Option<UserId>,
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
        if price < LEAST_PRICE || want.under(host, instead).is_none_or(|under| price > under) {
            return no("somebody asks as little, or it is over what is offered");
        }
        if let Some(at) = want.replaced(host, instead) {
            let before = want.best.remove(at);
            let mut wallet = self.wallet(before.host)?;
            wallet.bids.retain(|bid| bid != id);
            wallet.caution = take(wallet.caution, before.caution)?;
            wallet.free = add(wallet.free, before.caution)?;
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
        wallet.may_ask(price, now)?;
        wallet.begins(now)?;
        let Some(caution) = self.may_bid(&want, (host, price), now)? else {
            return no("there is not enough on your account to stand by that price");
        };
        wallet.free = take(wallet.free, caution)?;
        wallet.caution = add(wallet.caution, caution)?;
        wallet.bids.push(*id);
        want.best.push(Best {
            host,
            device: offered.device,
            offer,
            price,
            caution,
        });
        want.closes_unix = want
            .closes_unix
            .max(now.saturating_add(ANSWER))
            .min(want.latest_unix);
        self.write(&key(WALLET, host.as_bytes()), &wallet)?;
        self.write(&key(WANT, id), &want)
    }

    /// What keeping `want` for `price` puts at stake.
    pub(super) fn bid_needs(&self, want: &Wanted, price: Amount) -> Result<Amount> {
        let asks = Rent::Asked(price).ahead(want.bytes, 1);
        let stake = self.terms.stake(asks, self.usual(want.bytes)?);
        Ok(stake.saturating_mul(u64::from(want.periods)))
    }

    /// What `host` has to lock to keep `want` for `price`; `None` when it has
    /// not enough.
    fn may_bid(
        &self,
        want: &Wanted,
        (host, price): (UserId, Amount),
        now: u64,
    ) -> Result<Option<Amount>> {
        let asks = Rent::Asked(price).ahead(want.bytes, 1);
        let usual = self.usual(want.bytes)?;
        let needs = self.bid_needs(want, price)?;
        let backs = self.backs(host, now)?;
        let bears = backs.bears((want.bytes, asks, usual), needs);
        Ok(bears.then(|| needs.min(backs.free)))
    }

    pub(super) fn close(&mut self, id: &Hash, user: UserId, now: u64) -> Result<()> {
        let Some(want) = self.want(id)? else {
            return no("nobody wants that any more");
        };
        if want.buyer != user && want.best.iter().all(|best| best.host != user) {
            return no("that is between its buyer and who asked least");
        }
        if now < want.closes_unix {
            return no("others may still bid");
        }
        self.give_up(id, &want)?;
        let ends = now.saturating_add(u64::from(want.periods) * PERIOD);
        // Fewer than wanted is none: one copy is not to pass for two.
        let mut had = want.best.len() == usize::from(want.copies);
        for best in &want.best {
            let mut host = self.wallet(best.host)?;
            host.bids.retain(|bid| bid != id);
            host.caution = take(host.caution, best.caution)?;
            host.free = add(host.free, best.caution)?;
            let full = host.leases.len() >= MAX_OPEN * 16;
            self.write(&key(WALLET, best.host.as_bytes()), &host)?;
            let stands = |offered: Offered| !offered.failed && ends <= offered.until_unix;
            had &= !full && self.offer(&best.offer)?.is_some_and(stands);
            let bid = (best.host, best.price);
            had &= self.may_bid(&want, bid, now)?.is_some();
            had &= self.wallet(best.host)?.may_ask(best.price, now).is_ok();
        }
        let rents = want.best.iter();
        let rents = rents.map(|best| Rent::Asked(best.price).ahead(want.bytes, 1));
        let agreed = rents.fold(0, Amount::saturating_add);
        if !had {
            // Said, or its buyer takes silence for a rent.
            self.note(want.buyer, now, Moved::Returned, want.held)?;
        }
        for (at, best) in want.best.iter().enumerate() {
            if !had {
                // One took others meanwhile, or nobody closed this for so long
                // that the room is gone: the buyer has its tokens back.
                self.give_room_back(&best.offer, want.bytes, now)?;
                continue;
            }
            let mut lease = Lease::new(
                (best.offer, best.host, best.device),
                (*id, want.copies),
                want.buyer,
                (want.bytes, Rent::Asked(best.price)),
                (now, ends),
            );
            (lease.ahead, lease.renews) = (want.periods, want.renews);
            lease.fit = want.fit.clone();
            (lease.pays, lease.agreed) = (lease.a_period(), agreed);
            lease.stake = self.terms.stake(lease.pays, self.usual(want.bytes)?);
            let held = lease.rent.ahead(want.bytes, want.periods);
            self.begin(copy_name(id, at), lease, (held, 0), now)?;
        }
        Ok(())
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
