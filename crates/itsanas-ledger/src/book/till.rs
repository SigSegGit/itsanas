//! Money in and out, the rates and the tariff: what the cashier says.

use itsanas_crypto::{UserId, message_digest};
use serde::{Deserialize, Serialize};

use super::tokens::{Amount, Currency, Posted, Rate, Tariff};
use super::{
    Book, CASH, DAY, MAX_AMOUNT, Moved, POSTED, REFERENCE, Result, Rows, TARIFF, TOTALS, WAITING,
    WALLET, add, key, no, take,
};
use crate::block::Hash;

/// Most cents one entry moves: ten thousand euros.
pub const MAX_CENTS: u64 = 1_000_000;

/// A payment out a member asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cash {
    pub to: UserId,
    pub amount: Amount,
    pub currency: Currency,
    /// What it brings, at the rate of when it was asked.
    pub cents: u64,
    pub done: Option<bool>,
}

fn reference_id(reference: &str) -> Hash {
    message_digest("itsanas v1 ledger reference", reference.as_bytes())
}

impl<R: Rows> Book<'_, R> {
    /// # Errors
    ///
    /// When the store fails.
    pub fn cash(&self, id: &Hash) -> Result<Option<Cash>> {
        self.read(&key(CASH, id))
    }

    /// The rates in force.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn posted(&self) -> Result<Posted> {
        let posted = self.read(POSTED)?;
        Ok(posted.unwrap_or_else(|| Posted::first(self.terms.rates)))
    }

    /// What the house asks for its own room, if it has any.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn tariff(&self) -> Result<Option<Tariff>> {
        self.read(TARIFF)
    }

    pub(super) fn deposit(
        &mut self,
        to: UserId,
        (currency, cents): (Currency, u64),
        reference: &str,
        now: u64,
    ) -> Result<()> {
        if cents == 0 || cents > MAX_CENTS {
            return no("a payment is of a cent to ten thousand euros");
        }
        self.once(reference)?;
        let amount = self.posted()?.rates.of(currency).sold(cents);
        let mut wallet = self.wallet(to)?;
        // Money that came in is never refused: who takes it looks before.
        wallet.count_begun(now);
        let mut totals = self.totals()?;
        wallet.free = add(wallet.free, amount)?;
        totals.supply = add(totals.supply, amount)?;
        totals.minted = add(totals.minted, amount)?;
        let money = totals.money_mut(currency);
        money.paid_in = add(money.paid_in, cents)?;
        money.reserve = add(money.reserve, cents)?;
        self.write(&key(REFERENCE, &reference_id(reference)), &())?;
        self.write(&key(WALLET, to.as_bytes()), &wallet)?;
        self.write(TOTALS, &totals)?;
        self.note(to, now, Moved::Bought, amount)
    }

    /// The provider names each payment once: a second entry for one is the
    /// same payment told twice.
    fn once(&self, reference: &str) -> Result<()> {
        if reference.is_empty() || reference.len() > 128 {
            return no("a payment has a reference");
        }
        let known = self.rows.get(&key(REFERENCE, &reference_id(reference)))?;
        if known.is_some() {
            return no("that payment is already in the accounts");
        }
        Ok(())
    }

    /// The next of what the cashier posts, if `turn` is its own.
    fn next_posted(&self, turn: u32) -> Result<Posted> {
        let mut posted = self.posted()?;
        if posted.turn != turn {
            return no("another rate or tariff was posted since");
        }
        posted.turn = turn.saturating_add(1);
        Ok(posted)
    }

    pub(super) fn set_rate(
        &mut self,
        currency: Currency,
        (rate, turn): (Rate, u32),
        now: u64,
    ) -> Result<()> {
        let mut posted = self.next_posted(turn)?;
        let was = posted.rates.of(currency);
        if !rate.is_sound() {
            return no("a token is bought back for what it is sold for or less");
        }
        if !was.is_near(rate) {
            return no("a rate moves by a tenth at most at once");
        }
        let today = now / DAY;
        if *posted.day(currency) >= today {
            return no("a rate changes once a day at most");
        }
        *posted.day(currency) = today;
        posted.rates.set(currency, rate);
        if !self.totals()?.covers(&posted.rates) {
            return no("there is not enough money to buy every token back at that rate");
        }
        self.write(POSTED, &posted)
    }

    pub(super) fn set_tariff(&mut self, tariff: &Tariff, turn: u32) -> Result<()> {
        let posted = self.next_posted(turn)?;
        if !tariff.is_sound() {
            return no("a tariff begins at zero and never goes up with the size");
        }
        self.write(POSTED, &posted)?;
        self.write(TARIFF, tariff)
    }

    pub(super) fn grant(
        &mut self,
        to: UserId,
        amount: Amount,
        reference: &str,
        now: u64,
    ) -> Result<()> {
        self.once(reference)?;
        let mut totals = self.totals()?;
        let Some(pot) = totals.pot.checked_sub(amount).filter(|_| amount > 0) else {
            return no("the commission kept does not hold that much");
        };
        totals.pot = pot;
        let mut wallet = self.wallet(to)?;
        wallet.free = add(wallet.free, amount)?;
        self.write(&key(REFERENCE, &reference_id(reference)), &())?;
        self.write(&key(WALLET, to.as_bytes()), &wallet)?;
        self.write(TOTALS, &totals)?;
        self.note(to, now, Moved::Granted, amount)
    }

    /// The tokens are gone at once and the money put apart at the rate of
    /// now; both come back if it cannot be paid.
    pub(super) fn ask_cash(
        &mut self,
        id: Hash,
        user: UserId,
        (amount, currency): (Amount, Currency),
        now: u64,
    ) -> Result<()> {
        if amount < self.terms.least_payout || amount > MAX_AMOUNT || amount == 0 {
            return no("less than the least that is paid out, or more than the most");
        }
        if self.cash(&id)?.is_some() {
            return no("that was already asked");
        }
        let mut wallet = self.wallet(user)?;
        if !wallet.cashes.is_empty() {
            return no("one payment out at a time: the last is not done");
        }
        let Some(free) = wallet.free.checked_sub(amount) else {
            return no("there is not that much on the account");
        };
        let cents = self.posted()?.rates.of(currency).bought(amount);
        let mut totals = self.totals()?;
        let money = totals.money_mut(currency);
        let Some(reserve) = money.reserve.checked_sub(cents).filter(|_| cents > 0) else {
            return no("there is not that much money in that currency: ask in the other");
        };
        money.reserve = reserve;
        money.owed = add(money.owed, cents)?;
        totals.supply = take(totals.supply, amount)?;
        totals.burned = add(totals.burned, amount)?;
        totals.leaving = add(totals.leaving, amount)?;
        wallet.begins(now)?;
        wallet.free = free;
        wallet.leaving = add(wallet.leaving, amount)?;
        wallet.cashes.push(id);
        let cash = Cash {
            to: user,
            amount,
            currency,
            cents,
            done: None,
        };
        self.rows.put(&key(WAITING, &id), &[])?;
        self.write(&key(CASH, &id), &cash)?;
        self.write(TOTALS, &totals)?;
        self.write(&key(WALLET, user.as_bytes()), &wallet)?;
        self.note(user, now, Moved::Cashed, amount)
    }

    pub(super) fn paid(&mut self, id: &Hash, reference: Option<&String>, now: u64) -> Result<()> {
        let Some(mut cash) = self.cash(id)?.filter(|cash| cash.done.is_none()) else {
            return no("nobody waits for that payment");
        };
        if let Some(reference) = reference {
            self.once(reference)?;
            self.write(&key(REFERENCE, &reference_id(reference)), &())?;
        }
        let mut totals = self.totals()?;
        let mut wallet = self.wallet(cash.to)?;
        totals.leaving = take(totals.leaving, cash.amount)?;
        wallet.leaving = take(wallet.leaving, cash.amount)?;
        let money = totals.money_mut(cash.currency);
        money.owed = take(money.owed, cash.cents)?;
        if reference.is_some() {
            money.paid_out = add(money.paid_out, cash.cents)?;
        } else {
            money.reserve = add(money.reserve, cash.cents)?;
            totals.burned = take(totals.burned, cash.amount)?;
            totals.supply = add(totals.supply, cash.amount)?;
            wallet.free = add(wallet.free, cash.amount)?;
        }
        cash.done = Some(reference.is_some());
        wallet.cashes.retain(|waiting| waiting != id);
        self.rows.remove(&key(WAITING, id))?;
        self.write(&key(CASH, id), &cash)?;
        self.write(TOTALS, &totals)?;
        self.write(&key(WALLET, cash.to.as_bytes()), &wallet)?;
        if reference.is_none() {
            self.note(cash.to, now, Moved::Returned, cash.amount)?;
        }
        Ok(())
    }
}
