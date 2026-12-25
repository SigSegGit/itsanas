//! The accounts of rented room.
//!
//! They are in tokens (`tokens`). A member has some once the cashier says
//! money came in (`till`); it offers room at a price, takes room somebody
//! offers, or asks for room and has it from whoever asks least (`offers`).
//! Taking sets the whole price aside at once, so a host is never owed what is
//! not there. After each period both sides say what was stored, and the cashier
//! how much of it the machine was there: a part of the price is for the room
//! set apart, the rest for the lesser of the two counts. What is left comes
//! back when the lease ends (`leases`).
//!
//! Tokens only move between a member and the lease it holds, and between a
//! member and the cashier. There is no message to send some to another member.
//!
//! Whole numbers throughout, rounded down at each settlement: every
//! coordinator reaches the same sums. The tokens there are are at all times
//! what members have, plus the pot of the commission ([`Totals`]).

use itsanas_crypto::UserId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::block::Hash;

mod entry;
mod leases;
mod offers;
mod till;
mod tokens;

pub use entry::{BookError, By, Entry, SignedEntry, Terms};
pub use leases::{EXTENDS_WITHIN, Lease, Record, Rent, SO_FAR_TIMES, Said, cost, period_of};
pub use offers::{ANSWER, BIDS_FOR, Best, LATEST, Offered, Wanted};
pub use till::{Cash, MAX_CENTS};
pub use tokens::{
    Amount, Band, Currency, MAX_BANDS, Money, Posted, Price, Rate, Rates, TB, TOKEN, Tariff, Totals,
};

const DAY: u64 = 86_400;
/// Seconds in a period, counted from 1970 like the meter's.
pub const PERIOD: u64 = 30 * DAY;
/// How long after a period one side may still say nothing.
pub const GRACE: u64 = 5 * DAY;
/// Most periods one lease is paid ahead for.
pub const MAX_PERIODS: u8 = 12;
/// Most tokens paid out at once: ten million.
pub const MAX_AMOUNT: Amount = 10_000_000 * TOKEN;
/// Least a terabyte is asked for, over a period: a token. Room for nothing
/// would come before all other, and cost who offers it no word to keep.
pub const LEAST_PRICE: Amount = TOKEN;
/// Most a terabyte is asked for, over a period: a million.
pub const MAX_PRICE: Amount = 1_000_000 * TOKEN;
/// Most leases a member holds at once, and most offers.
pub const MAX_OPEN: usize = 64;
/// Most offers, leases, bids and payments one member begins in a day: each
/// stays on every coordinator for good.
pub const BEGUN_A_DAY: u16 = 64;
/// Closed leases a member can still look at.
pub const KEPT_CLOSED: usize = 24;
/// Movements it can still look at.
pub const KEPT_MOVES: usize = 40;
/// The least room one lease takes: a gigabyte.
pub const LEAST_BYTES: u64 = 1_000_000_000;
/// The most: a petabyte.
pub const MOST_BYTES: u64 = 1_000 * TB;

type Result<T> = std::result::Result<T, BookError>;

const fn no<T>(why: &'static str) -> Result<T> {
    Err(BookError::Refused(why))
}

/// Where the accounts are kept.
pub trait Rows {
    /// # Errors
    ///
    /// [`BookError::Store`] when the store fails.
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>>;
    /// # Errors
    ///
    /// [`BookError::Store`] when the store fails.
    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()>;
    /// # Errors
    ///
    /// [`BookError::Store`] when the store fails.
    fn remove(&mut self, key: &[u8]) -> Result<()>;
    /// The first key that begins with `prefix`, in the order of their bytes.
    ///
    /// # Errors
    ///
    /// [`BookError::Store`] when the store fails.
    fn first(&self, prefix: &[u8]) -> Result<Option<Vec<u8>>>;
}

impl Rows for std::collections::BTreeMap<Vec<u8>, Vec<u8>> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        Ok(Self::get(self, key).cloned())
    }

    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<()> {
        self.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn remove(&mut self, key: &[u8]) -> Result<()> {
        Self::remove(self, key);
        Ok(())
    }

    fn first(&self, prefix: &[u8]) -> Result<Option<Vec<u8>>> {
        let first = self.range(prefix.to_vec()..).next();
        Ok(first
            .map(|(key, _)| key.clone())
            .filter(|key| key.starts_with(prefix)))
    }
}

/// What one member has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallet {
    /// Theirs to spend or be paid out.
    pub free: Amount,
    /// Set aside for the room they took or want.
    pub held: Amount,
    /// Earned, and theirs once the leases it comes from end as agreed.
    pub caution: Amount,
    /// Asked for, not yet paid out.
    pub leaving: Amount,
    pub offers: Vec<Hash>,
    pub wants: Vec<Hash>,
    /// What others want, where they ask least so far.
    pub bids: Vec<Hash>,
    /// Leases on either side, still open.
    pub leases: Vec<Hash>,
    pub closed: Vec<Hash>,
    pub cashes: Vec<Hash>,
    /// The last day it began something, and how many times.
    pub begun: (u32, u16),
}

impl Wallet {
    /// How many things it began on the day of `now`.
    #[must_use]
    pub fn begun_on(&self, now: u64) -> u16 {
        if self.begun.0 == day_of(now) {
            self.begun.1
        } else {
            0
        }
    }

    fn count_begun(&mut self, now: u64) {
        self.begun = (day_of(now), self.begun_on(now).saturating_add(1));
    }

    fn begins(&mut self, now: u64) -> Result<()> {
        if self.begun_on(now) >= BEGUN_A_DAY {
            return no("too many offers, leases and payments in one day");
        }
        self.count_begun(now);
        Ok(())
    }
}

fn day_of(now: u64) -> u32 {
    u32::try_from(now / DAY).unwrap_or(u32::MAX)
}

/// Why tokens moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moved {
    Bought,
    Granted,
    Cashed,
    /// Aside, for a lease.
    SetAside,
    /// Of what was set aside, to the host.
    Rent,
    /// Back from what was set aside, or from a payment that failed.
    Returned,
    Earned,
    /// What a host waited for: its own, or its buyer's if it left.
    Caution,
}

/// One line of what a member's account went through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub at_unix: u64,
    pub what: Moved,
    pub amount: Amount,
}

const WALLET: u8 = b'a';
const OFFER: u8 = b'o';
const LEASE: u8 = b'l';
const CASH: u8 = b'c';
const REFERENCE: u8 = b'r';
const WANT: u8 = b'q';
const MOVES: u8 = b'm';
const PRICED: u8 = b'p';
const ENDING: u8 = b'e';
const WANTED: u8 = b'd';
const WAITING: u8 = b'w';
const RUNNING: u8 = b'u';
const RECORD: u8 = b's';
const TOTALS: &[u8] = b"t";
const POSTED: &[u8] = b"x";
const TARIFF: &[u8] = b"h";

/// Where the offers that can be taken begin, the cheapest first, for whoever
/// lists them: their names are the ends of these keys.
pub const OFFERS: &[u8] = &[PRICED];

/// The same for the room wanted, what closes first before.
pub const WANTS: &[u8] = &[WANTED];

/// Where, among [`WANTS`], what still runs at `now` begins.
#[must_use]
pub fn wants_after(now: u64) -> Vec<u8> {
    [WANTS, now.to_be_bytes().as_slice()].concat()
}

/// The same for the payments out nobody has made yet.
pub const CASHES: &[u8] = &[WAITING];

/// The same for the leases not closed yet.
pub const LEASES: &[u8] = &[RUNNING];

/// The name at the end of a key that one of those begins.
#[must_use]
pub fn named(key: &[u8]) -> Option<Hash> {
    key.last_chunk().copied()
}

fn key(kind: u8, id: &[u8; 32]) -> [u8; 33] {
    let mut out = [kind; 33];
    out[1..].copy_from_slice(id);
    out
}

/// The accounts, over whatever keeps them.
#[derive(Debug)]
pub struct Book<'a, R> {
    pub chain: Hash,
    pub terms: &'a Terms,
    pub rows: R,
}

impl<R: Rows> Book<'_, R> {
    fn read<T: DeserializeOwned>(&self, key: &[u8]) -> Result<Option<T>> {
        self.rows
            .get(key)?
            .map(|bytes| {
                postcard::from_bytes(&bytes).map_err(|error| BookError::Store(error.to_string()))
            })
            .transpose()
    }

    fn write<T: Serialize>(&mut self, key: &[u8], value: &T) -> Result<()> {
        let bytes =
            postcard::to_stdvec(value).map_err(|error| BookError::Store(error.to_string()))?;
        self.rows.put(key, &bytes)
    }

    /// # Errors
    ///
    /// When the store fails.
    pub fn wallet(&self, user: UserId) -> Result<Wallet> {
        Ok(self
            .read(&key(WALLET, user.as_bytes()))?
            .unwrap_or_default())
    }

    /// The last things the account of `user` went through, the newest last.
    ///
    /// # Errors
    ///
    /// When the store fails.
    pub fn moves(&self, user: UserId) -> Result<Vec<Move>> {
        Ok(self.read(&key(MOVES, user.as_bytes()))?.unwrap_or_default())
    }

    fn note(&mut self, user: UserId, at_unix: u64, what: Moved, amount: Amount) -> Result<()> {
        let mut moves = self.moves(user)?;
        moves.push(Move {
            at_unix,
            what,
            amount,
        });
        if moves.len() > KEPT_MOVES {
            moves.remove(0);
        }
        self.write(&key(MOVES, user.as_bytes()), &moves)
    }

    /// # Errors
    ///
    /// When the store fails.
    pub fn totals(&self) -> Result<Totals> {
        Ok(self.read(TOTALS)?.unwrap_or_default())
    }

    /// Carry out `signed` at `now`, or change nothing.
    ///
    /// # Errors
    ///
    /// [`BookError::Refused`] when the rules say no; [`BookError::Store`] when
    /// the store failed. After either, what was written must not be kept.
    pub fn apply(&mut self, signed: &SignedEntry, now: u64) -> Result<()> {
        signed.verify(&self.chain)?;
        match signed.by {
            By::Cashier(device) if device != self.terms.cashier => {
                no("only the cashier says what was paid")
            }
            By::Cashier(_) => self.cashier_says(&signed.entry, now),
            By::Member(user) => {
                let id = signed.id(&self.chain);
                self.member_says(id, user, &signed.entry, now)
            }
        }
    }

    fn cashier_says(&mut self, entry: &Entry, now: u64) -> Result<()> {
        match entry {
            Entry::Deposit {
                to,
                currency,
                cents,
                reference,
            } => self.deposit(*to, (*currency, *cents), reference, now),
            Entry::Paid { cash, reference } => self.paid(cash, Some(reference), now),
            Entry::Unpaid { cash } => self.paid(cash, None, now),
            Entry::Rate {
                currency,
                rate,
                turn,
            } => self.set_rate(*currency, (*rate, *turn), now),
            Entry::Tariff { tariff, turn } => self.set_tariff(tariff, *turn),
            Entry::Grant {
                to,
                amount,
                reference,
            } => self.grant(*to, *amount, reference, now),
            Entry::There { period, leases } => self.there(*period, leases, now),
            _ => no("the cashier says only what is of the till"),
        }
    }

    fn member_says(&mut self, id: Hash, user: UserId, entry: &Entry, now: u64) -> Result<()> {
        match entry {
            Entry::Offer { .. } => self.put_up(id, user, entry, now),
            Entry::Withdraw { id } => self.withdraw(id, user, now),
            Entry::Take { .. } => self.take(id, user, entry, now),
            Entry::Want { .. } => self.ask_for(id, user, entry, now),
            Entry::Bid { want, offer, price } => self.bid(want, (user, *offer, *price), now),
            Entry::Close { want } => self.close(want, user, now),
            Entry::Count {
                lease,
                period,
                used,
            } => self.count(lease, user, (*period, Some(*used)), now),
            Entry::SoFar {
                lease,
                period,
                used,
            } => self.so_far(lease, user, (*period, *used), now),
            Entry::Settle { lease, period } => self.count(lease, user, (*period, None), now),
            Entry::Renew { lease, on, turn } => self.renew(lease, user, (*on, *turn), now),
            Entry::Extend { lease, until_unix } => self.extend(lease, user, *until_unix, now),
            Entry::End { lease } => self.end(lease, user, now),
            Entry::Cash {
                amount, currency, ..
            } => self.ask_cash(id, user, (*amount, *currency), now),
            Entry::Deposit { .. }
            | Entry::Paid { .. }
            | Entry::Unpaid { .. }
            | Entry::Rate { .. }
            | Entry::Tariff { .. }
            | Entry::There { .. }
            | Entry::Grant { .. } => no("only the cashier says that"),
        }
    }
}

fn add(to: Amount, amount: Amount) -> Result<Amount> {
    to.checked_add(amount)
        .ok_or(BookError::Refused("more than can be counted"))
}

/// Sums that do not agree are a store that failed, not a rule that says no.
fn take(from: Amount, amount: Amount) -> Result<Amount> {
    from.checked_sub(amount)
        .ok_or_else(|| BookError::Store("the accounts do not add up".to_owned()))
}
