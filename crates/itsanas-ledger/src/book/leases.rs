//! Room taken: whether it was there, what is paid for it, and its end.

use itsanas_crypto::{DeviceId, UserId};
use serde::{Deserialize, Serialize};

use super::entry::Fit;
use super::tokens::{Amount, TB, TOKEN};
use super::{
    Book, GRACE, KEPT_CLOSED, LEASE, MAX_OPEN, Moved, PERIOD, RECORD, RUNNING, Result, Rows,
    TOTALS, WALLET, add, key, no, take,
};
use crate::block::Hash;

/// How long before its end a lease that goes on is paid again.
pub const EXTENDS_WITHIN: u64 = 3 * 86_400;

/// Settled periods a lease still shows.
const SHOWN: usize = 12;

/// What a lease costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rent {
    /// A terabyte over a period, as its host asked.
    Asked(Amount),
    /// The whole of it over a period, by the house's tariff.
    Flat {
        price: Amount,
        /// What was taken off each for paying a year ahead: owed again for
        /// those that ran, if the buyer ends it before.
        off: Amount,
    },
}

impl Rent {
    /// What `seconds` of `bytes` come to at most.
    #[must_use]
    pub fn over(self, bytes: u64, seconds: u64) -> Amount {
        match self {
            Self::Asked(price) => cost(full(bytes, seconds), price),
            Self::Flat { price, .. } => over(price, seconds),
        }
    }

    /// What `periods` of `bytes` come to at most.
    #[must_use]
    pub fn ahead(self, bytes: u64, periods: u8) -> Amount {
        let seconds = u64::from(periods) * PERIOD;
        match self {
            Self::Asked(price) => cost(full(bytes, seconds), price),
            Self::Flat { price, .. } => price.saturating_mul(u64::from(periods)),
        }
    }
}

/// What was said of one period, and what came of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub period: u32,
    /// How much of it the room was there, per mille, by the coordinators'
    /// tests.
    pub there: Option<u16>,
    pub paid: Option<Amount>,
}

/// What a member's leases came to: what the ledger saw of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Periods it kept room for others and was paid for, there half of the
    /// time at least.
    pub kept: u32,
    /// Leases it left before their end, or was no longer there at the end of.
    pub left: u32,
    /// Periods it rented, settled.
    pub rented: u32,
    /// Of the leases it left, those whose room was found missing.
    pub failed: u32,
    /// The last period counted in `kept`: one is one, however many leases.
    pub last: u32,
}

/// A lease ended before its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub by: UserId,
    /// The copy is to be had elsewhere, for the time that was paid.
    pub sought: bool,
}

/// Room somebody took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// The offer it takes room of.
    pub offer: Hash,
    /// Those taken together, each a copy of the same, have the same here.
    pub set: Hash,
    /// How many they were.
    pub copies: u8,
    pub host: UserId,
    pub device: DeviceId,
    pub buyer: UserId,
    pub bytes: u64,
    pub rent: Rent,
    pub from_unix: u64,
    /// When it ends, or did.
    pub until_unix: u64,
    /// Until when its host agreed to keep it.
    pub agreed_end: u64,
    /// What is left of what its buyer set aside.
    pub held: Amount,
    /// What is left of what a host before it lost, and pays for this copy.
    pub backed: Amount,
    /// What its host has at stake, and what that is to be for each period
    /// still to come ([`super::stake`]).
    pub caution: Amount,
    pub stake: Amount,
    /// What its buyer pays for it a period, whatever its host asks; and what it
    /// paid until then, when it went on at another price.
    pub pays: Amount,
    pub paid_before: Option<(u64, Amount)>,
    /// The most all copies may cost their buyer a period, to go on.
    pub agreed: Amount,
    pub paid: Amount,
    /// The first period not forgotten: those before are settled.
    pub first: u32,
    pub said: Vec<Said>,
    /// For how many periods it is paid at once.
    pub ahead: u8,
    /// The buyer has it go on for as many at its end.
    pub renews: bool,
    /// Where it may go on when its machine fails.
    pub fit: Fit,
    /// The host will not have it go on.
    pub declined: bool,
    /// How many times the host, then the buyer, said whether it goes on.
    pub turns: (u32, u32),
    /// Who ended it before its time.
    pub ended: Option<Ended>,
    /// What the buyer owes for having ended a year before its time.
    pub owes: Amount,
    /// What it would owe the house for the months it had there, of the same
    /// year, before it had the copy moved here.
    pub owes_house: Amount,
    /// The lease this copy goes on in.
    pub instead: Option<Hash>,
    pub closed: bool,
}

impl Lease {
    pub(super) const fn new(
        (offer, host, device): (Hash, UserId, DeviceId),
        (set, copies): (Hash, u8),
        buyer: UserId,
        (bytes, rent): (u64, Rent),
        (from_unix, until_unix): (u64, u64),
    ) -> Self {
        Self {
            offer,
            set,
            copies,
            host,
            device,
            buyer,
            bytes,
            rent,
            from_unix,
            until_unix,
            agreed_end: until_unix,
            held: 0,
            backed: 0,
            caution: 0,
            stake: 0,
            pays: 0,
            paid_before: None,
            agreed: 0,
            paid: 0,
            first: 0,
            said: Vec::new(),
            ahead: 0,
            renews: false,
            fit: Fit {
                countries: Vec::new(),
                apart: false,
                least_there: 0,
            },
            declined: false,
            turns: (0, 0),
            ended: None,
            owes: 0,
            owes_house: 0,
            instead: None,
            closed: false,
        }
    }

    /// The periods it ran in, but those long settled.
    #[must_use]
    pub fn periods(&self) -> std::ops::Range<u32> {
        if self.until_unix <= self.from_unix {
            return 0..0;
        }
        period_of(self.from_unix).max(self.first)..period_of(self.until_unix - 1) + 1
    }

    /// When `period` is over for this lease, and how long it lasted.
    #[must_use]
    pub fn span(&self, period: u32) -> (u64, u64) {
        let begins = (u64::from(period) * PERIOD).max(self.from_unix);
        let ends = ((u64::from(period) + 1) * PERIOD).min(self.until_unix);
        (ends, ends.saturating_sub(begins))
    }

    /// Whether a copy here and one in `other` are two: with two members, or on
    /// two machines of the house.
    #[must_use]
    pub fn is_apart(&self, other: &Self) -> bool {
        let house = |lease: &Self| matches!(lease.rent, Rent::Flat { .. });
        self.host != other.host || (house(self) && house(other) && self.device != other.device)
    }

    /// How many times `user` said whether it goes on: the next says it.
    #[must_use]
    pub fn turn(&self, user: UserId) -> u32 {
        if self.host == user {
            self.turns.0
        } else {
            self.turns.1
        }
    }

    /// Whether it may be paid again now, to go on.
    #[must_use]
    pub const fn may_extend(&self, now: u64) -> bool {
        !self.closed
            && !self.declined
            && self.renews
            && self.instead.is_none()
            && now < self.until_unix
            && self.until_unix - now <= EXTENDS_WITHIN
    }

    /// What is owed for `period`, if that can be known at `now`: its price,
    /// for the time the room was there. What was kept in it does not count,
    /// and nobody says it. A cashier that said nothing in time is not the
    /// host's fault: all of it is owed.
    fn due(&self, said: &Said, now: u64) -> Option<Amount> {
        let (ends, lasted) = self.span(said.period);
        let late = now >= ends.saturating_add(GRACE);
        let there = said.there.or_else(|| late.then_some(1000))?;
        Some(part(self.rent.over(self.bytes, lasted), there))
    }

    /// Of `amount` that its host is due for the time from `begins` to `ends`,
    /// what comes from its buyer, who pays the price of the first host as long
    /// as that was paid for, and from what that one lost.
    pub(super) fn split(&self, amount: Amount, (begins, ends): (u64, u64)) -> (Amount, Amount) {
        let (until, before) = self.paid_before.unwrap_or((0, 0));
        let first = u128::from(until.clamp(begins, ends) - begins);
        let then = u128::from(ends - begins) - first;
        let pays = u128::from(before) * first + u128::from(self.pays) * then;
        let whole = u128::from(self.a_period()) * (first + then);
        let share = u128::from(amount) * pays / whole.max(1);
        let share = u64::try_from(share).unwrap_or(u64::MAX).min(amount);
        let held = share.max(amount.saturating_sub(self.backed)).min(self.held);
        (held, amount.saturating_sub(held).min(self.backed))
    }

    /// What of the year's discount is owed again when it ends at `at`: it was
    /// for a year with this host.
    #[must_use]
    pub fn owed_again(&self, at: u64) -> Amount {
        self.owed_here(at).saturating_add(self.owes_house)
    }

    /// The part of it for the time with this host.
    fn owed_here(&self, at: u64) -> Amount {
        let Rent::Flat { off, .. } = self.rent else {
            return 0;
        };
        let paid_for = u64::from(self.ahead) * PERIOD;
        let began = self.agreed_end.saturating_sub(paid_for).max(self.from_unix);
        over(off, at.saturating_sub(began))
    }

    /// What ending it at `now` costs its buyer beyond the time served: as much
    /// as [`Self::owed_again`], and no more than is left on it.
    #[must_use]
    pub fn owed_if_ended(&self, now: u64) -> Amount {
        let doubted = self
            .ended
            .is_some_and(|it| it.sought && it.by == self.buyer);
        let runs = now < self.until_unix;
        if self.closed || self.instead.is_some() || !(runs || doubted) {
            return 0;
        }
        let left = self.held.saturating_sub(self.owing(now));
        self.owed_again(now.min(self.until_unix)).min(left)
    }

    /// The most that may still be said to be owed at `now` for what is over.
    #[must_use]
    pub fn owing(&self, now: u64) -> Amount {
        let each = self.unsettled(now);
        each.fold(0, |sum, (due, _)| sum.saturating_add(due))
    }

    /// What may still be owed for each period not settled, and from when to
    /// when it ran by `now`.
    pub(super) fn unsettled(&self, now: u64) -> impl Iterator<Item = (Amount, (u64, u64))> {
        let paid = |period| {
            let mut said = self.said.iter();
            said.any(|said| said.period == period && said.paid.is_some())
        };
        let open = self.periods().filter(move |period| !paid(*period));
        open.map(move |period| {
            let (ends, lasted) = self.span(period);
            let begins = ends - lasted;
            let ran = ends.min(now).max(begins);
            (self.rent.over(self.bytes, ran - begins), (begins, ran))
        })
    }

    /// Whether what was said of `period` is that its host was away more than
    /// half of it. Of less than half a period nothing is concluded.
    fn was_away(&self, at: usize) -> bool {
        let said = self.said[at];
        said.there.is_some_and(|there| there < 500) && self.span(said.period).1 >= PERIOD / 2
    }

    /// Where what was said of `period` is, if anything more may be.
    fn said_of(&mut self, period: u32, now: u64) -> Result<usize> {
        if !self.periods().contains(&period) {
            return no("that lease did not run then");
        }
        if now < self.span(period).0 {
            return no("that period is not over");
        }
        let at = self.row(period);
        if self.said[at].paid.is_some() {
            return no("that period is settled");
        }
        Ok(at)
    }

    pub(super) fn row(&mut self, period: u32) -> usize {
        let at = self.said.iter().position(|said| said.period == period);
        at.unwrap_or_else(|| {
            self.said.push(Said {
                period,
                ..Said::default()
            });
            self.said.len() - 1
        })
    }

    /// Forget what is settled and long past.
    fn forget(&mut self) {
        self.said.sort_unstable_by_key(|said| said.period);
        while self.said.len() > SHOWN
            && self.said[0].paid.is_some()
            && self.said[0].period == self.periods().start
        {
            self.first = self.said.remove(0).period + 1;
        }
    }
}

#[must_use]
pub fn period_of(unix: u64) -> u32 {
    u32::try_from(unix / PERIOD).unwrap_or(u32::MAX)
}

/// What `used` mebibyte-seconds cost at `price` a terabyte, rounded down.
#[must_use]
pub fn cost(used: u64, price: Amount) -> Amount {
    let whole = u128::from(used) * (1 << 20) * u128::from(price);
    u64::try_from(whole / (u128::from(TB) * u128::from(PERIOD))).unwrap_or(u64::MAX)
}

/// What `seconds` of a period at `price` come to.
pub(super) fn over(price: Amount, seconds: u64) -> Amount {
    let whole = u128::from(price) * u128::from(seconds) / u128::from(PERIOD);
    u64::try_from(whole).unwrap_or(u64::MAX)
}

/// Mebibytes, rounded down, times seconds.
fn full(bytes: u64, seconds: u64) -> u64 {
    (bytes >> 20).saturating_mul(seconds)
}

const fn part(amount: Amount, per_mille: u16) -> Amount {
    let share = per_mille as u64;
    amount / 1000 * share + amount % 1000 * share / 1000
}

impl<R: Rows> Book<'_, R> {
    /// # Errors
    ///
    /// When the store fails.
    pub fn lease(&self, id: &Hash) -> Result<Option<Lease>> {
        self.read(&key(LEASE, id))
    }

    /// What the leases of `user` came to so far.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn record(&self, user: UserId) -> Result<Record> {
        Ok(self
            .read(&key(RECORD, user.as_bytes()))?
            .unwrap_or_default())
    }

    pub(super) fn recall(&mut self, user: UserId, change: impl FnOnce(&mut Record)) -> Result<()> {
        let mut record = self.record(user)?;
        change(&mut record);
        self.write(&key(RECORD, user.as_bytes()), &record)
    }

    /// Have `lease` run, paid with `held` of its buyer's and `backed` of what a
    /// host before it lost.
    pub(super) fn begin(
        &mut self,
        id: Hash,
        mut lease: Lease,
        (held, backed): (Amount, Amount),
        now: u64,
    ) -> Result<()> {
        if self.lease(&id)?.is_some() {
            return no("that lease is already taken");
        }
        let mut buyer = self.wallet(lease.buyer)?;
        let host = self.wallet(lease.host)?;
        let open = self.open_of(&buyer)?;
        if open >= MAX_OPEN || host.leases.len() >= MAX_OPEN * 16 {
            return no("too many leases at once: end one");
        }
        let Some(free) = buyer.free.checked_sub(held) else {
            return no("there is not that much on the account");
        };
        buyer.free = free;
        buyer.held = add(buyer.held, held)?;
        buyer.leases.push(id);
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        (lease.held, lease.backed) = (held, backed);
        self.lock(&mut lease, now)?;
        let mut host = self.wallet(lease.host)?;
        host.leases.push(id);
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        self.rows.put(&key(RUNNING, &id), &[])?;
        self.write(&key(LEASE, &id), &lease)?;
        self.note(lease.buyer, now, Moved::SetAside, held)
    }

    /// The leases that run at `now` of those `buyer` took as `set`.
    pub(super) fn together(
        &self,
        buyer: UserId,
        set: &Hash,
        now: u64,
    ) -> Result<Vec<(Hash, Lease)>> {
        let mut out = Vec::new();
        for id in self.wallet(buyer)?.leases {
            let lease = self.lease(&id)?;
            let lease = lease.filter(|it| it.buyer == buyer && it.set == *set);
            out.extend(
                lease
                    .filter(|it| now < it.until_unix)
                    .map(|lease| (id, lease)),
            );
        }
        Ok(out)
    }

    fn open_lease(&self, id: &Hash, user: UserId) -> Result<Lease> {
        match self.lease(id)? {
            Some(lease) if lease.closed => no("that lease is over"),
            Some(lease) if lease.host == user || lease.buyer == user => Ok(lease),
            _ => no("that is not a lease of yours"),
        }
    }

    /// Settle `period` though the cashier said nothing of it.
    pub(super) fn settle_late(
        &mut self,
        id: &Hash,
        side: UserId,
        period: u32,
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, side)?;
        let at = lease.said_of(period, now)?;
        match lease.due(&lease.said[at], now) {
            Some(due) => self.settle(id, lease, (at, due), now),
            None => no("the cashier still has time to say how much of it was there"),
        }
    }

    /// How much of `period` the room of `leases` was there.
    pub(super) fn there(&mut self, period: u32, leases: &[(Hash, u16)], now: u64) -> Result<()> {
        let mut news = false;
        for (id, there) in leases {
            if *there > 1000 {
                return no("no machine is there more than all the time");
            }
            let lease = self.lease(id)?.filter(|lease| !lease.closed);
            let Some(mut lease) = lease else {
                continue;
            };
            // Said twice, it is settled the first time.
            let Ok(at) = lease.said_of(period, now) else {
                continue;
            };
            lease.said[at].there = Some(*there);
            news = true;
            let away = lease.was_away(at);
            if let Some(due) = lease.due(&lease.said[at], now) {
                self.settle(id, lease, (at, due), now)?;
            }
            // Gone for a while or for good, it is no copy to count on.
            let runs = |lease: &Lease| away && !lease.closed && now < lease.until_unix;
            if let Some(lease) = self.lease(id)?.filter(runs) {
                self.broken(id, lease, false, now)?;
            }
        }
        if news {
            Ok(())
        } else {
            no("all of that is already known")
        }
    }

    /// Pay `due` for what was said at `at` of `lease`.
    fn settle(
        &mut self,
        id: &Hash,
        mut lease: Lease,
        (at, due): (usize, Amount),
        now: u64,
    ) -> Result<()> {
        let there_is = add(lease.held, lease.backed)?;
        let paid = due.min(there_is);
        let (ends, lasted) = lease.span(lease.said[at].period);
        let (held, _) = lease.split(paid, (ends - lasted, ends));
        // The house pays itself no commission.
        let kept = match lease.rent {
            Rent::Flat { .. } => 0,
            Rent::Asked(_) => part(paid, self.terms.commission_per_mille).min(paid),
        };
        let earned = paid - kept;
        lease.said[at].paid = Some(paid);
        lease.held -= held;
        lease.backed = take(lease.backed, paid - held)?;
        lease.paid = add(lease.paid, paid)?;
        let said = lease.said[at];
        // Not one it was away most of, nor one of next to nothing.
        let was_there = said.there.is_none_or(|there| there >= 500);
        let long = lease.span(said.period).1 >= PERIOD / 2;
        self.recall(lease.host, |record| {
            if was_there && long && paid >= TOKEN && said.period > record.last {
                record.kept += 1;
                record.last = said.period;
            }
        })?;
        self.recall(lease.buyer, |record| record.rented += 1)?;
        let mut buyer = self.wallet(lease.buyer)?;
        buyer.held = take(buyer.held, held)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        let mut host = self.wallet(lease.host)?;
        host.free = add(host.free, earned)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        let mut totals = self.totals()?;
        totals.backed = take(totals.backed, paid - held)?;
        totals.pot = add(totals.pot, kept)?;
        self.write(TOTALS, &totals)?;
        self.note(lease.host, now, Moved::Earned, earned)?;
        self.note(lease.buyer, now, Moved::Rent, held)?;
        // The less there is left to keep, the less is at stake; and what it
        // earns makes up what it had not.
        if lease.ended.is_none() && now < lease.until_unix {
            let needs = lease.needs(now);
            let most = needs.saturating_sub(lease.caution).min(earned);
            if most > 0 {
                let mut host = self.wallet(lease.host)?;
                host.free = take(host.free, most)?;
                host.caution = add(host.caution, most)?;
                lease.caution = add(lease.caution, most)?;
                self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
            }
            let spare = lease.caution.saturating_sub(needs);
            self.unlock(&mut lease, spare)?;
        }
        lease.forget();
        self.close_if_over(id, lease, now)
    }

    /// Whether a lease goes on at its end, and those taken with it when its
    /// buyer says so: they cost `agreed` a period together at most.
    pub(super) fn renew(
        &mut self,
        id: &Hash,
        user: UserId,
        (on, agreed, turn): (bool, Amount, u32),
        now: u64,
    ) -> Result<()> {
        let named = self.open_lease(id, user)?;
        if now >= named.agreed_end {
            return no("that lease has already ended");
        }
        if named.turn(user) != turn {
            return no("something else was said of that lease since");
        }
        // Said again and again, each stays at every coordinator.
        let mut wallet = self.wallet(user)?;
        wallet.begins(now)?;
        self.write(&key(WALLET, user.as_bytes()), &wallet)?;
        if named.host == user {
            let mut lease = named;
            lease.declined = !on;
            lease.turns.0 = turn.saturating_add(1);
            return self.write(&key(LEASE, id), &lease);
        }
        for id in wallet.leases.iter().chain(&wallet.closed) {
            let same = |it: &Lease| it.buyer == user && it.set == named.set;
            let Some(mut lease) = self.lease(id)?.filter(same) else {
                continue;
            };
            lease.renews = on;
            if agreed > 0 {
                lease.agreed = agreed;
            }
            lease.turns.1 = lease.turns.1.saturating_add(1);
            self.write(&key(LEASE, id), &lease)?;
        }
        Ok(())
    }

    /// `lease` as it would be if it went on for as long again.
    fn renewed(&self, mut lease: Lease) -> Result<Lease> {
        let ends = lease
            .agreed_end
            .saturating_add(u64::from(lease.ahead) * PERIOD);
        // The time that was paid goes on at what was paid for it.
        lease.paid_before = Some((lease.agreed_end, lease.pays));
        (lease.until_unix, lease.agreed_end) = (ends, ends);
        lease.pays = lease.a_period();
        // The year it was for is served.
        lease.owes_house = 0;
        lease.stake = self.terms.stake(lease.pays, self.usual(lease.bytes)?);
        Ok(lease)
    }

    /// Whether the host of `lease` keeps it for as long again once it ends, as
    /// things are at `now`: it did not decline, its offer stands and so does
    /// what is behind it.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn stands(&self, lease: &Lease, now: u64) -> Result<bool> {
        if lease.declined || lease.ended.is_some() || lease.instead.is_some() {
            return Ok(false);
        }
        if let Rent::Asked(price) = lease.rent
            && self.wallet(lease.host)?.may_ask(price, now).is_err()
        {
            return Ok(false);
        }
        let next = self.renewed(lease.clone())?;
        let offered = self.offer(&lease.offer)?;
        Ok(
            offered.is_some_and(|it| it.open && next.agreed_end <= it.until_unix)
                && self.may_stake(&next, now)?.is_some(),
        )
    }

    /// Which of the leases taken with `lease` go on past its end at `now`, as
    /// things are, and what they cost a period: those that did, then the
    /// cheapest first, as far as what their buyer agreed to for all of them.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn going_on(&self, lease: &Lease, now: u64) -> Result<(Vec<Hash>, Amount)> {
        let mut all = self.together(lease.buyer, &lease.set, now)?;
        all.sort_by_key(|(id, it)| (it.agreed_end <= lease.agreed_end, it.a_period(), *id));
        let (mut out, mut spent) = (Vec::new(), 0);
        for (id, it) in all {
            let costs = add(spent, it.a_period())?;
            let went = it.agreed_end > lease.agreed_end;
            if went || (it.renews && costs <= it.agreed && self.stands(&it, now)?) {
                out.push(id);
                spent = costs;
            }
        }
        Ok((out, spent))
    }

    /// Pay the lease `id` again from `until_unix`, for as long as it was and at
    /// what its host asks, if its buyer agreed to that much for all copies.
    pub(super) fn extend(
        &mut self,
        id: &Hash,
        user: Option<UserId>,
        until_unix: u64,
        now: u64,
    ) -> Result<()> {
        let Some(lease) = self.lease(id)?.filter(|lease| !lease.closed) else {
            return no("that lease is over");
        };
        if user.is_some_and(|user| user != lease.host && user != lease.buyer) {
            return no("that is not a lease of yours");
        }
        if lease.until_unix != until_unix || !lease.may_extend(now) {
            return no("that lease does not go on, or not yet");
        }
        if !self.going_on(&lease, now)?.0.contains(id) {
            return no("its host does not keep it on, or it is past what was agreed to");
        }
        let more = lease.rent.ahead(lease.bytes, lease.ahead);
        let mut buyer = self.wallet(lease.buyer)?;
        let Some(free) = buyer.free.checked_sub(more) else {
            return no("there is not that much on the account");
        };
        let mut lease = self.renewed(lease)?;
        buyer.free = free;
        buyer.held = add(buyer.held, more)?;
        lease.held = add(lease.held, more)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.lock(&mut lease, now)?;
        self.write(&key(LEASE, id), &lease)?;
        self.note(lease.buyer, now, Moved::SetAside, more)
    }

    /// Pay the host what its buyer owes for having left before the year.
    fn make_up(&mut self, lease: &mut Lease, now: u64) -> Result<()> {
        let owes = std::mem::take(&mut lease.owes).min(lease.held);
        if owes == 0 {
            return Ok(());
        }
        lease.held -= owes;
        lease.paid = add(lease.paid, owes)?;
        let mut buyer = self.wallet(lease.buyer)?;
        buyer.held = take(buyer.held, owes)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.note(lease.buyer, now, Moved::Rent, owes)?;
        let here = lease.owed_here(lease.until_unix).min(owes);
        let house = self.tariff()?.map_or(lease.host, |tariff| tariff.host);
        for (to, owed) in [(lease.host, here), (house, owes - here)] {
            if owed > 0 {
                let mut host = self.wallet(to)?;
                host.free = add(host.free, owed)?;
                self.write(&key(WALLET, to.as_bytes()), &host)?;
                self.note(to, now, Moved::Earned, owed)?;
            }
        }
        Ok(())
    }

    pub(super) fn end(&mut self, id: &Hash, user: UserId, moves: bool, now: u64) -> Result<()> {
        let named = self.open_lease(id, user)?;
        let runs = now < named.until_unix;
        if named.host == user {
            return if runs {
                self.broken(id, named, false, now)
            } else {
                no("that lease has already ended; it closes once settled")
            };
        }
        if moves {
            return if runs {
                self.ended_by_buyer((id, named), true, now)
            } else {
                no("that lease has already ended; it closes once settled")
            };
        }
        let mut news = !runs && named.ended.is_some_and(|ended| ended.sought);
        self.stop_looking(user, &named.set, now)?;
        for (id, lease) in self.together(user, &named.set, now)? {
            news = true;
            self.ended_by_buyer((&id, lease), false, now)?;
        }
        if news {
            Ok(())
        } else {
            no("that lease has already ended; it closes once settled")
        }
    }

    /// The buyer has no more use for `lease`, or no trust in its machine: then
    /// the copy is `sought` elsewhere. Its word costs the host nothing it has;
    /// but one that made itself doubted lets that room for no more.
    fn ended_by_buyer(
        &mut self,
        (id, mut lease): (&Hash, Lease),
        sought: bool,
        now: u64,
    ) -> Result<()> {
        let by = lease.buyer;
        lease.ended = Some(Ended { by, sought });
        lease.until_unix = now.max(lease.from_unix);
        if !sought {
            lease.owes = lease.owed_again(lease.until_unix);
        }
        let caution = lease.caution;
        self.unlock(&mut lease, caution)?;
        if sought {
            self.no_dearer(&lease, now)?;
        }
        self.give_room_back(&lease.offer, lease.bytes, now)?;
        self.close_if_over(id, lease, now)
    }

    /// Keep `lease`; once every period of it is settled, give back what is
    /// left and the room it took.
    pub(super) fn close_if_over(&mut self, id: &Hash, mut lease: Lease, now: u64) -> Result<()> {
        let settled = |period| {
            lease
                .said
                .iter()
                .any(|said| said.period == period && said.paid.is_some())
        };
        let looked_for = lease.ended.is_some_and(|ended| ended.sought)
            && lease.instead.is_none()
            && now < lease.agreed_end;
        // One that may still go on is not over, though all of it is settled.
        if now < lease.until_unix || looked_for || !lease.periods().all(settled) {
            return self.write(&key(LEASE, id), &lease);
        }
        self.make_up(&mut lease, now)?;
        // A host no longer there at the end does not have what it had at stake.
        let last = lease.said.iter().max_by_key(|said| said.period);
        let gone = last.is_some_and(|said| said.there == Some(0));
        let caution = lease.caution;
        if gone && lease.ended.is_none() {
            self.recall(lease.host, |record| record.left += 1)?;
            let mut host = self.wallet(lease.host)?;
            host.caution = take(host.caution, std::mem::take(&mut lease.caution))?;
            self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
            let mut totals = self.totals()?;
            totals.pot = add(totals.pot, caution)?;
            self.write(TOTALS, &totals)?;
        } else if caution > 0 {
            self.unlock(&mut lease, caution)?;
            self.note(lease.host, now, Moved::Caution, caution)?;
        }
        let spare = std::mem::take(&mut lease.backed);
        self.keep_in_pot(spare)?;
        let back = std::mem::take(&mut lease.held);
        lease.closed = true;
        self.rows.remove(&key(RUNNING, id))?;
        self.write(&key(LEASE, id), &lease)?;
        for (user, back) in [(lease.buyer, back), (lease.host, 0)] {
            let mut wallet = self.wallet(user)?;
            wallet.held = take(wallet.held, back)?;
            wallet.free = add(wallet.free, back)?;
            wallet.leases.retain(|lease| lease != id);
            wallet.closed.push(*id);
            if wallet.closed.len() > KEPT_CLOSED {
                wallet.closed.remove(0);
            }
            self.write(&key(WALLET, user.as_bytes()), &wallet)?;
            if back > 0 {
                self.note(user, now, Moved::Returned, back)?;
            }
        }
        // One ended before its time gave its room back then.
        if lease.ended.is_some() {
            return Ok(());
        }
        self.give_room_back(&lease.offer, lease.bytes, now)
    }
}
