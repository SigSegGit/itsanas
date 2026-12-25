//! Room taken: what both sides say of it, what is paid, and its end.

use itsanas_crypto::{DeviceId, UserId};
use serde::{Deserialize, Serialize};

use super::tokens::{Amount, TB, TOKEN};
use super::{
    Book, GRACE, KEPT_CLOSED, LEASE, MAX_OPEN, Moved, PERIOD, RECORD, RUNNING, Result, Rows,
    TOTALS, WALLET, add, key, no, take,
};
use crate::block::Hash;

/// How long before its end a lease that goes on is paid again.
pub const EXTENDS_WITHIN: u64 = 3 * 86_400;

/// How many times one side says, of one period, what was kept until then.
pub const SO_FAR_TIMES: u64 = 10;

/// Settled periods a lease still shows.
const SHOWN: usize = 12;

/// What a lease costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rent {
    /// A terabyte over a period, for what was really kept.
    ByUse(Amount),
    /// A period, whatever is kept.
    Flat {
        price: Amount,
        /// What was taken off each for paying a year ahead: owed again for
        /// those that ran, if the buyer ends it before.
        off: Amount,
    },
}

impl Rent {
    /// What `periods` of `bytes` come to at most.
    #[must_use]
    pub fn ahead(self, bytes: u64, periods: u8) -> Amount {
        let seconds = u64::from(periods) * PERIOD;
        match self {
            Self::ByUse(price) => cost(full(bytes, seconds), price),
            Self::Flat { price, .. } => price.saturating_mul(u64::from(periods)),
        }
    }
}

/// What was said of one period, and what came of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub period: u32,
    pub host: Option<u64>,
    pub buyer: Option<u64>,
    /// How much of it the machine was there, per mille, by the coordinators'
    /// probes.
    pub there: Option<u16>,
    pub paid: Option<Amount>,
    /// What the host, then the buyer, said while it ran.
    pub so_far: (u64, u64),
}

impl Said {
    /// What the buyer counted: no less at the end than it said on the way.
    fn by_buyer(&self) -> Option<u64> {
        self.buyer.map(|used| used.max(self.so_far.1))
    }
}

/// What a member's leases came to: what the ledger saw of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Periods it kept room for others and was paid for, there half of the
    /// time at least.
    pub kept: u32,
    /// Leases it left before their end, or whose last period it said nothing
    /// of.
    pub left: u32,
    /// Periods it rented, settled.
    pub rented: u32,
    /// Periods the two sides counted more than a tenth apart, on either side.
    pub disputed: u32,
}

/// Whether two counts are more than a tenth apart.
const fn far_apart(one: u64, other: u64) -> bool {
    let (less, more) = if one < other {
        (one, other)
    } else {
        (other, one)
    };
    less < more - more / 10
}

/// Room somebody took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// The offer it takes room of.
    pub offer: Hash,
    pub host: UserId,
    pub device: DeviceId,
    pub buyer: UserId,
    pub bytes: u64,
    pub rent: Rent,
    pub from_unix: u64,
    pub until_unix: u64,
    /// What is left of what was set aside.
    pub held: Amount,
    /// What of the rent the host waits for.
    pub caution: Amount,
    pub paid: Amount,
    /// The first period not forgotten: those before are settled.
    pub first: u32,
    pub said: Vec<Said>,
    /// For how many periods it is paid at once.
    pub ahead: u8,
    /// The buyer has it go on for as many at its end.
    pub renews: bool,
    /// The host will not have it go on.
    pub declined: bool,
    /// How many times the host, then the buyer, said whether it goes on.
    pub turns: (u32, u32),
    /// Who ended it before its time.
    pub ended_by: Option<UserId>,
    /// What the buyer owes for having ended a year before its time.
    pub owes: Amount,
    pub closed: bool,
}

impl Lease {
    pub(super) const fn new(
        (offer, host, device): (Hash, UserId, DeviceId),
        buyer: UserId,
        (bytes, rent): (u64, Rent),
        now: u64,
    ) -> Self {
        Self {
            offer,
            host,
            device,
            buyer,
            bytes,
            rent,
            from_unix: now,
            until_unix: now,
            held: 0,
            caution: 0,
            paid: 0,
            first: 0,
            said: Vec::new(),
            ahead: 0,
            renews: false,
            declined: false,
            turns: (0, 0),
            ended_by: None,
            owes: 0,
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

    /// The most that can be counted of `period`: the whole room, all along.
    #[must_use]
    pub fn most(&self, period: u32) -> u64 {
        full(self.bytes, self.span(period).1)
    }

    /// When `period` is over for this lease, and how long it lasted.
    #[must_use]
    pub fn span(&self, period: u32) -> (u64, u64) {
        let begins = (u64::from(period) * PERIOD).max(self.from_unix);
        let ends = ((u64::from(period) + 1) * PERIOD).min(self.until_unix);
        (ends, ends.saturating_sub(begins))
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
            && now < self.until_unix
            && self.until_unix - now <= EXTENDS_WITHIN
    }

    /// What is owed for `period`, if that can be known at `now`: the lesser of
    /// the two counts, or that of the one side that spoke in time, and
    /// `reserved` of the price for the time the machine was there; where nobody
    /// could measure that, what was kept is paid at the whole price. Room paid
    /// by time is owed for that time, once its host has spoken.
    fn due(&self, said: &Said, reserved: u16, now: u64) -> Option<Amount> {
        let (ends, lasted) = self.span(said.period);
        let late = now >= ends.saturating_add(GRACE);
        let measured = match said.there {
            _ if reserved == 0 => None,
            None if !late => return None,
            there => there,
        };
        match self.rent {
            Rent::ByUse(price) => {
                let used = match (said.host, said.by_buyer()) {
                    (Some(host), Some(buyer)) => host.min(buyer),
                    // Of nobody's count, what the buyer owned to on the way.
                    (one, other) if late => one.or(other).unwrap_or(said.so_far.1),
                    _ => return None,
                };
                // Nobody could measure it: all of the price is for what was kept.
                let Some(there) = measured else {
                    return Some(cost(used, price));
                };
                let reserved = reserved.min(1000);
                let whole = cost(self.most(said.period), price);
                let apart = part(part(whole, reserved), there);
                Some(apart + part(cost(used, price), 1000 - reserved))
            }
            Rent::Flat { price, .. } => match said.host {
                Some(_) => Some(part(over(price, lasted), measured.unwrap_or(1000))),
                None => late.then_some(0),
            },
        }
    }

    /// Whether the host counted much more than the buyer owns to, over the
    /// time that is paid for: a quarter of the room, when each says it by
    /// tenths. Such a lease is not extended.
    #[must_use]
    pub fn disagrees(&self) -> bool {
        if matches!(self.rent, Rent::Flat { .. }) {
            return false;
        }
        let paid_for = u64::from(self.ahead) * PERIOD;
        let since = period_of(self.until_unix.saturating_sub(paid_for));
        let mut said = self.said.iter().filter(|said| said.period >= since);
        said.any(|said| {
            let host = said.host.unwrap_or(said.so_far.0);
            let buyer = said.by_buyer().unwrap_or(said.so_far.1);
            host.saturating_sub(buyer) > self.most(said.period) / 4
        })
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

    fn row(&mut self, period: u32) -> usize {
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
fn over(price: Amount, seconds: u64) -> Amount {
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

    fn recall(&mut self, user: UserId, change: impl FnOnce(&mut Record)) -> Result<()> {
        let mut record = self.record(user)?;
        change(&mut record);
        self.write(&key(RECORD, user.as_bytes()), &record)
    }

    /// Set the price of `lease` aside, and have it run from now.
    pub(super) fn begin(&mut self, id: Hash, mut lease: Lease, now: u64) -> Result<()> {
        if self.lease(&id)?.is_some() {
            return no("that lease is already taken");
        }
        let held = lease.rent.ahead(lease.bytes, lease.ahead);
        let mut buyer = self.wallet(lease.buyer)?;
        let mut host = self.wallet(lease.host)?;
        let open = buyer.leases.len() + buyer.wants.len();
        if open >= MAX_OPEN || host.leases.len() >= MAX_OPEN * 16 {
            return no("too many leases at once: end one");
        }
        let Some(free) = buyer.free.checked_sub(held) else {
            return no("there is not that much on the account");
        };
        buyer.free = free;
        buyer.held = add(buyer.held, held)?;
        buyer.leases.push(id);
        host.leases.push(id);
        lease.held = held;
        lease.until_unix = now.saturating_add(u64::from(lease.ahead) * PERIOD);
        self.rows.put(&key(RUNNING, &id), &[])?;
        self.write(&key(LEASE, &id), &lease)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        self.note(lease.buyer, now, Moved::SetAside, held)
    }

    fn open_lease(&self, id: &Hash, user: UserId) -> Result<Lease> {
        match self.lease(id)? {
            Some(lease) if lease.closed => no("that lease is over"),
            Some(lease) if lease.host == user || lease.buyer == user => Ok(lease),
            _ => no("that is not a lease of yours"),
        }
    }

    /// One side's count of `period`, or its word that the other's is overdue.
    pub(super) fn count(
        &mut self,
        id: &Hash,
        side: UserId,
        (period, used): (u32, Option<u64>),
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, side)?;
        let at = lease.said_of(period, now)?;
        let most = lease.most(period);
        let said = &mut lease.said[at];
        if let Some(used) = used {
            if used > most {
                return no("more than the whole room over the whole period");
            }
            let mine = if lease.host == side {
                &mut said.host
            } else {
                &mut said.buyer
            };
            if mine.is_some() {
                return no("you already said what that period was");
            }
            *mine = Some(used);
        }
        let said = *said;
        match lease.due(&said, self.terms.reserved_per_mille, now) {
            Some(due) => self.settle(id, lease, (at, due), now),
            None if used.is_some() => self.write(&key(LEASE, id), &lease),
            None => no("the other side still has time to say"),
        }
    }

    /// What one side counted of `period` while it runs.
    pub(super) fn so_far(
        &mut self,
        id: &Hash,
        side: UserId,
        (period, used): (u32, u64),
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, side)?;
        if matches!(lease.rent, Rent::Flat { .. }) {
            return no("that lease is paid by time, whatever is kept");
        }
        let (ends, lasts) = lease.span(period);
        if !lease.periods().contains(&period) || now >= ends {
            return no("that period does not run");
        }
        let begins = ends - lasts;
        if used > full(lease.bytes, now.saturating_sub(begins)) {
            return no("more than the whole room until now");
        }
        let step = (lease.most(period) / SO_FAR_TIMES).max(1);
        let hosting = lease.host == side;
        let at = lease.row(period);
        let so_far = &mut lease.said[at].so_far;
        let mine = if hosting {
            &mut so_far.0
        } else {
            &mut so_far.1
        };
        if used < mine.saturating_add(step) {
            return no("hardly more than what was already said");
        }
        *mine = used;
        self.write(&key(LEASE, id), &lease)
    }

    /// How much of `period` the machines of `leases` were there.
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
            let at = match lease.said_of(period, now) {
                Ok(at) if lease.said[at].there.is_none() => at,
                _ => continue,
            };
            lease.said[at].there = Some(*there);
            news = true;
            let said = lease.said[at];
            match lease.due(&said, self.terms.reserved_per_mille, now) {
                Some(due) => self.settle(id, lease, (at, due), now)?,
                None => self.write(&key(LEASE, id), &lease)?,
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
        let paid = due.min(lease.held);
        // The house pays itself no commission, and is no stranger who leaves.
        let (kept, waits) = match lease.rent {
            Rent::Flat { .. } => (0, 0),
            Rent::ByUse(_) => {
                let kept = part(paid, self.terms.commission_per_mille).min(paid);
                (kept, part(paid - kept, self.terms.caution_per_mille))
            }
        };
        let earned = paid - kept - waits.min(paid - kept);
        let waits = paid - kept - earned;
        lease.said[at].paid = Some(paid);
        lease.held -= paid;
        let said = lease.said[at];
        let disputed = matches!((said.host, said.buyer), (Some(host), Some(buyer))
            if matches!(lease.rent, Rent::ByUse(_)) && far_apart(host, buyer));
        self.recall(lease.host, |record| {
            // Not one it was away most of, nor one of next to nothing.
            let was_there = said.there.is_none_or(|there| there >= 500);
            record.kept += u32::from(was_there && paid >= TOKEN);
            record.disputed += u32::from(disputed);
        })?;
        self.recall(lease.buyer, |record| {
            record.rented += 1;
            record.disputed += u32::from(disputed);
        })?;
        lease.paid = add(lease.paid, paid)?;
        lease.caution = add(lease.caution, waits)?;
        let mut buyer = self.wallet(lease.buyer)?;
        let mut host = self.wallet(lease.host)?;
        let mut totals = self.totals()?;
        buyer.held = take(buyer.held, paid)?;
        host.free = add(host.free, earned)?;
        host.caution = add(host.caution, waits)?;
        totals.pot = add(totals.pot, kept)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        self.write(TOTALS, &totals)?;
        self.note(lease.host, now, Moved::Earned, earned)?;
        self.note(lease.buyer, now, Moved::Rent, paid)?;
        lease.forget();
        self.close_if_over(id, lease, now)
    }

    pub(super) fn renew(
        &mut self,
        id: &Hash,
        user: UserId,
        (on, turn): (bool, u32),
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, user)?;
        if now >= lease.until_unix {
            return no("that lease has already ended");
        }
        if lease.turn(user) != turn {
            return no("something else was said of that lease since");
        }
        if lease.host == user {
            lease.declined = !on;
            lease.turns.0 = turn.saturating_add(1);
        } else {
            lease.renews = on;
            lease.turns.1 = turn.saturating_add(1);
        }
        self.write(&key(LEASE, id), &lease)
    }

    /// Pay a lease that goes on from `until_unix`, at the price it has and as
    /// long as its offer stands; what the host waited for so far is its own.
    pub(super) fn extend(
        &mut self,
        id: &Hash,
        user: UserId,
        until_unix: u64,
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, user)?;
        if !lease.may_extend(now) || lease.until_unix != until_unix {
            return no("that lease does not go on, or not yet");
        }
        if lease.disagrees() {
            return no("the two sides do not agree on what was kept: it does not go on");
        }
        let until_unix = until_unix.saturating_add(u64::from(lease.ahead) * PERIOD);
        let offered = self.offer(&lease.offer)?;
        if !offered.is_some_and(|offered| offered.open && until_unix <= offered.until_unix) {
            return no("the offer it takes room of ends before");
        }
        let more = lease.rent.ahead(lease.bytes, lease.ahead);
        let mut buyer = self.wallet(lease.buyer)?;
        let Some(free) = buyer.free.checked_sub(more) else {
            return no("there is not that much on the account");
        };
        buyer.free = free;
        buyer.held = add(buyer.held, more)?;
        lease.held = add(lease.held, more)?;
        lease.until_unix = until_unix;
        let waited = std::mem::take(&mut lease.caution);
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.write(&key(LEASE, id), &lease)?;
        self.note(lease.buyer, now, Moved::SetAside, more)?;
        self.release(lease.host, lease.host, waited, now)
    }

    /// What `host` waited for goes to `to`.
    fn release(&mut self, host: UserId, to: UserId, waited: Amount, now: u64) -> Result<()> {
        if waited == 0 {
            return Ok(());
        }
        let mut wallet = self.wallet(host)?;
        wallet.caution = take(wallet.caution, waited)?;
        self.write(&key(WALLET, host.as_bytes()), &wallet)?;
        let mut wallet = self.wallet(to)?;
        wallet.free = add(wallet.free, waited)?;
        self.write(&key(WALLET, to.as_bytes()), &wallet)?;
        self.note(to, now, Moved::Caution, waited)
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
        let mut host = self.wallet(lease.host)?;
        host.free = add(host.free, owes)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        self.note(lease.buyer, now, Moved::Rent, owes)?;
        self.note(lease.host, now, Moved::Earned, owes)
    }

    pub(super) fn end(&mut self, id: &Hash, user: UserId, now: u64) -> Result<()> {
        let mut lease = self.open_lease(id, user)?;
        if now >= lease.until_unix {
            return no("that lease has already ended; it closes once settled");
        }
        lease.ended_by = Some(user);
        if let Rent::Flat { off, .. } = lease.rent
            && lease.host != user
        {
            let paid_for = u64::from(lease.ahead) * PERIOD;
            let began = lease.until_unix.saturating_sub(paid_for);
            lease.owes = over(off, now.saturating_sub(began));
        }
        lease.until_unix = now.max(lease.from_unix);
        self.close_if_over(id, lease, now)
    }

    /// Keep `lease`; once every period of it is settled, give back what is
    /// left and the room it took.
    fn close_if_over(&mut self, id: &Hash, mut lease: Lease, now: u64) -> Result<()> {
        let settled = |period| {
            lease
                .said
                .iter()
                .any(|said| said.period == period && said.paid.is_some())
        };
        // One that may still go on is not over, though all of it is settled.
        if now < lease.until_unix || !lease.periods().all(settled) {
            return self.write(&key(LEASE, id), &lease);
        }
        self.make_up(&mut lease, now)?;
        let back = std::mem::take(&mut lease.held);
        let waited = std::mem::take(&mut lease.caution);
        // A host that left, or was no longer there to say, does not have it.
        let last = lease.said.iter().max_by_key(|said| said.period);
        let gone = last.is_some_and(|said| said.host.is_none());
        let to = if lease.ended_by == Some(lease.host) || gone {
            self.recall(lease.host, |record| record.left += 1)?;
            lease.buyer
        } else {
            lease.host
        };
        lease.closed = true;
        self.rows.remove(&key(RUNNING, id))?;
        self.write(&key(LEASE, id), &lease)?;
        self.release(lease.host, to, waited, now)?;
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
        self.give_room_back(&lease.offer, lease.bytes, now)
    }
}
