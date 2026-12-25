//! The accounts of rented room.
//!
//! A member puts money in, offers room at a price, or takes room somebody
//! offers. Taking sets the whole price aside at once, so a host is never owed
//! what is not there. After each period both sides say what was stored, and the
//! lesser is paid; what is left comes back when the lease ends.
//!
//! Money only moves between a member and the lease it holds, and between a
//! member and the cashier. There is no message to send some to another member.
//!
//! Whole numbers throughout, in millionths of a euro ([`Micro`]), rounded down
//! at each settlement: every coordinator reaches the same sums. What was paid
//! in is at all times what members hold, plus the commission, plus what was
//! paid out ([`Totals`]).

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, UserId, UserKeys, message_digest, verify};
use itsanas_placement::Country;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::block::Hash;

const ENTRY_DOMAIN: &str = "itsanas v1 ledger entry";

/// Millionths of a euro.
pub type Micro = u64;
/// One euro.
pub const EURO: Micro = 1_000_000;
/// Seconds in a period, counted from 1970 like the meter's.
pub const PERIOD: u64 = 30 * 86_400;
/// How long after a period one side may still say nothing.
pub const GRACE: u64 = 5 * 86_400;
/// Most periods one lease is paid ahead for.
pub const MAX_PERIODS: u8 = 12;
/// Most money one entry moves: ten thousand euros.
pub const MAX_AMOUNT: Micro = 10_000 * EURO;
/// Most leases a member holds at once, and most offers.
pub const MAX_OPEN: usize = 64;
/// Most offers, leases and payments out one member begins in a day: each stays
/// on every coordinator for good.
pub const BEGUN_A_DAY: u16 = 64;
/// Closed leases a member can still look at.
pub const KEPT_CLOSED: usize = 24;
/// The least room one lease takes: a gigabyte.
pub const LEAST_BYTES: u64 = 1_000_000_000;
/// The most: a petabyte.
pub const MOST_BYTES: u64 = 1_000_000_000_000_000;

/// The rules every coordinator of a chain applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// The key that says money came in or went out: the coordinator that
    /// speaks to the payment provider.
    pub cashier: DeviceId,
    /// What is kept of each settlement.
    pub commission_per_mille: u16,
    /// The least a member may have paid out at once.
    pub least_payout: Micro,
    /// A chain on which no money is real. Written where it was founded, so
    /// that it can never become one where it is.
    pub rehearsal: bool,
}

/// Who says an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    Member(UserId),
    Cashier(DeviceId),
}

/// One movement. Appended only: postcard numbers variants by position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    /// The cashier: `amount` came in for `to`. `reference` is the provider's.
    Deposit {
        to: UserId,
        amount: Micro,
        reference: String,
    },
    /// A member offers room on one of its machines.
    Offer {
        device: DeviceId,
        bytes: u64,
        /// For a terabyte (10^12 bytes) over a period.
        price: Micro,
        until_unix: u64,
        country: Option<Country>,
        nonce: u64,
    },
    /// The offer takes no new lease; the ones it has run on.
    Withdraw { offer: Hash },
    /// A member takes room, paid ahead for `periods`.
    Take {
        offer: Hash,
        bytes: u64,
        periods: u8,
        /// The price it saw: an offer is never changed, so this only says that
        /// the member read the one it takes.
        price: Micro,
        nonce: u64,
    },
    /// Either side of a lease: what was stored over a period that is over.
    Count {
        lease: Hash,
        period: u32,
        /// Mebibytes times seconds.
        used: u64,
    },
    /// Either side, once the other has let [`GRACE`] pass: settle without it.
    Settle { lease: Hash, period: u32 },
    /// Either side: the lease ends now.
    End { lease: Hash },
    /// A member wants money paid out.
    Cash { amount: Micro, nonce: u64 },
    /// The cashier: that was paid.
    Paid { cash: Hash, reference: String },
    /// The cashier: that could not be paid, the member has it back.
    Unpaid { cash: Hash },
}

/// An entry and who says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEntry {
    pub by: By,
    pub entry: Entry,
    pub signature: Signature,
}

fn payload(chain: &Hash, by: By, entry: &Entry) -> Vec<u8> {
    // An entry holds nothing postcard could refuse.
    let body = postcard::to_stdvec(&(by, entry)).unwrap_or_default();
    [chain.as_slice(), &body].concat()
}

impl SignedEntry {
    #[must_use]
    pub fn member(chain: &Hash, keys: &UserKeys, entry: Entry) -> Self {
        let by = By::Member(keys.user_id());
        let signature = keys.sign(ENTRY_DOMAIN, &payload(chain, by, &entry));
        Self {
            by,
            entry,
            signature,
        }
    }

    #[must_use]
    pub fn cashier(chain: &Hash, keys: &DeviceKeys, entry: Entry) -> Self {
        let by = By::Cashier(keys.device_id());
        let signature = keys.sign(ENTRY_DOMAIN, &payload(chain, by, &entry));
        Self {
            by,
            entry,
            signature,
        }
    }

    /// Its name: the same entry signed twice is one entry.
    #[must_use]
    pub fn id(&self, chain: &Hash) -> Hash {
        message_digest(ENTRY_DOMAIN, &payload(chain, self.by, &self.entry))
    }

    /// Whether who it names signed it for this chain.
    ///
    /// # Errors
    ///
    /// When they did not.
    pub fn verify(&self, chain: &Hash) -> Result<()> {
        let key = match &self.by {
            By::Member(user) => user.as_bytes(),
            By::Cashier(device) => device.as_bytes(),
        };
        verify(
            key,
            ENTRY_DOMAIN,
            &payload(chain, self.by, &self.entry),
            self.signature,
        )
        .map_err(|_| BookError::Refused("nobody signed this for this ledger"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BookError {
    /// The rules say no, and nothing changed.
    #[error("{0}")]
    Refused(&'static str),
    /// What the accounts are kept in failed: nothing may be concluded.
    #[error("the ledger's store: {0}")]
    Store(String),
}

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
}

/// What one member has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallet {
    /// Theirs to spend or be paid out.
    pub free: Micro,
    /// Set aside for the room they took.
    pub held: Micro,
    /// Asked for, not yet paid out.
    pub leaving: Micro,
    pub offers: Vec<Hash>,
    /// Leases on either side, still open.
    pub leases: Vec<Hash>,
    pub closed: Vec<Hash>,
    pub cashes: Vec<Hash>,
    /// The last day it began something, and how many times.
    pub begun: (u32, u16),
}

impl Wallet {
    fn begins(&mut self, now: u64) -> Result<()> {
        let day = u32::try_from(now / 86_400).unwrap_or(u32::MAX);
        if self.begun.0 != day {
            self.begun = (day, 0);
        }
        if self.begun.1 >= BEGUN_A_DAY {
            return no("too many offers, leases and payments out in one day");
        }
        self.begun.1 += 1;
        Ok(())
    }
}

/// Room somebody offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    pub host: UserId,
    pub device: DeviceId,
    pub bytes: u64,
    pub left: u64,
    pub price: Micro,
    pub until_unix: u64,
    pub country: Option<Country>,
    pub open: bool,
}

/// What the two sides said of one period, and what came of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub period: u32,
    pub host: Option<u64>,
    pub buyer: Option<u64>,
    pub paid: Option<Micro>,
}

/// Room somebody took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub offer: Hash,
    pub host: UserId,
    pub device: DeviceId,
    pub buyer: UserId,
    pub bytes: u64,
    pub price: Micro,
    pub from_unix: u64,
    pub until_unix: u64,
    /// What is left of what was set aside.
    pub held: Micro,
    pub said: Vec<Said>,
    pub closed: bool,
}

impl Lease {
    /// The periods it ran in.
    #[must_use]
    pub fn periods(&self) -> std::ops::Range<u32> {
        if self.until_unix <= self.from_unix {
            return 0..0;
        }
        period_of(self.from_unix)..period_of(self.until_unix - 1) + 1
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cash {
    pub to: UserId,
    pub amount: Micro,
    pub done: Option<bool>,
}

/// The sums that must always agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub paid_in: Micro,
    pub paid_out: Micro,
    pub commission: Micro,
}

#[must_use]
pub fn period_of(unix: u64) -> u32 {
    u32::try_from(unix / PERIOD).unwrap_or(u32::MAX)
}

/// What `used` mebibyte-seconds cost at `price`, rounded down.
#[must_use]
pub fn cost(used: u64, price: Micro) -> Micro {
    let whole = u128::from(used) * (1 << 20) * u128::from(price);
    u64::try_from(whole / (1_000_000_000_000 * u128::from(PERIOD))).unwrap_or(u64::MAX)
}

/// Mebibytes, rounded down, times seconds.
fn full(bytes: u64, seconds: u64) -> u64 {
    (bytes >> 20).saturating_mul(seconds)
}

const WALLET: u8 = b'a';
const OFFER: u8 = b'o';
const LEASE: u8 = b'l';
const CASH: u8 = b'c';
const REFERENCE: u8 = b'r';
const PRICED: u8 = b'p';
const WAITING: u8 = b'w';
const TOTALS: &[u8] = b"t";
/// Where the offers that can be taken begin, the cheapest first, for whoever
/// lists them: their names are the ends of these keys.
pub const OFFERS: &[u8] = &[PRICED];

/// The same for the payments out nobody has made yet.
pub const CASHES: &[u8] = &[WAITING];

/// The name at the end of a key that [`OFFERS`] or [`CASHES`] begins.
#[must_use]
pub fn named(key: &[u8]) -> Option<Hash> {
    key.last_chunk().copied()
}

fn priced(id: &Hash, price: Micro) -> Vec<u8> {
    [&[PRICED], price.to_be_bytes().as_slice(), id].concat()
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

    /// # Errors
    ///
    /// When the store fails.
    pub fn offer(&self, id: &Hash) -> Result<Option<Offered>> {
        self.read(&key(OFFER, id))
    }

    /// # Errors
    ///
    /// When the store fails.
    pub fn lease(&self, id: &Hash) -> Result<Option<Lease>> {
        self.read(&key(LEASE, id))
    }

    /// # Errors
    ///
    /// When the store fails.
    pub fn cash(&self, id: &Hash) -> Result<Option<Cash>> {
        self.read(&key(CASH, id))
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
    /// the store failed, after which what was written must not be kept.
    pub fn apply(&mut self, signed: &SignedEntry, now: u64) -> Result<()> {
        signed.verify(&self.chain)?;
        let id = signed.id(&self.chain);
        match (signed.by, &signed.entry) {
            (By::Cashier(device), entry) => {
                if device != self.terms.cashier {
                    return no("only the cashier says what was paid");
                }
                match entry {
                    Entry::Deposit {
                        to,
                        amount,
                        reference,
                    } => self.deposit(*to, *amount, reference),
                    Entry::Paid { cash, reference } => self.paid(cash, Some(reference)),
                    Entry::Unpaid { cash } => self.paid(cash, None),
                    _ => no("the cashier says only what was paid"),
                }
            }
            (By::Member(user), entry) => match entry {
                Entry::Offer { .. } => self.put_up(id, user, entry, now),
                Entry::Withdraw { offer } => self.withdraw(offer, user),
                Entry::Take { .. } => self.take(id, user, entry, now),
                Entry::Count {
                    lease,
                    period,
                    used,
                } => self.count(lease, user, (*period, Some(*used)), now),
                Entry::Settle { lease, period } => self.count(lease, user, (*period, None), now),
                Entry::End { lease } => self.end(lease, user, now),
                Entry::Cash { amount, .. } => self.ask_cash(id, user, *amount, now),
                Entry::Deposit { .. } | Entry::Paid { .. } | Entry::Unpaid { .. } => {
                    no("only the cashier says what was paid")
                }
            },
        }
    }

    fn deposit(&mut self, to: UserId, amount: Micro, reference: &str) -> Result<()> {
        if amount == 0 || amount > MAX_AMOUNT {
            return no("between a millionth of a euro and ten thousand euros");
        }
        self.once(reference)?;
        let mut wallet = self.wallet(to)?;
        let mut totals = self.totals()?;
        wallet.free = add(wallet.free, amount)?;
        totals.paid_in = add(totals.paid_in, amount)?;
        self.write(&key(REFERENCE, &reference_id(reference)), &())?;
        self.write(&key(WALLET, to.as_bytes()), &wallet)?;
        self.write(TOTALS, &totals)
    }

    /// The provider names each payment once: a second entry for one is the
    /// same payment told twice.
    fn once(&self, reference: &str) -> Result<()> {
        if reference.is_empty() || reference.len() > 128 {
            return no("a payment has a reference");
        }
        if self
            .rows
            .get(&key(REFERENCE, &reference_id(reference)))?
            .is_some()
        {
            return no("that payment is already in the accounts");
        }
        Ok(())
    }

    fn put_up(&mut self, id: Hash, host: UserId, entry: &Entry, now: u64) -> Result<()> {
        let Entry::Offer {
            device,
            bytes,
            price,
            until_unix,
            country,
            ..
        } = entry
        else {
            return no("not an offer");
        };
        if !(LEAST_BYTES..=MOST_BYTES).contains(bytes) || *price > 1_000 * EURO {
            return no("an offer is of 1 GB to 1 PB, at 1000 euros a terabyte at most");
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
            country: *country,
            open: true,
        };
        self.keep_offer(&id, &offered)?;
        self.write(&key(WALLET, host.as_bytes()), &wallet)
    }

    fn keep_offer(&mut self, id: &Hash, offered: &Offered) -> Result<()> {
        let listed = priced(id, offered.price);
        if offered.open && offered.left >= LEAST_BYTES {
            self.rows.put(&listed, &[])?;
        } else {
            self.rows.remove(&listed)?;
        }
        self.write(&key(OFFER, id), offered)
    }

    fn withdraw(&mut self, id: &Hash, user: UserId) -> Result<()> {
        let Some(mut offered) = self.offer(id)?.filter(|offered| offered.host == user) else {
            return no("that is not an offer of yours");
        };
        if !offered.open {
            return no("that offer is already withdrawn");
        }
        offered.open = false;
        self.keep_offer(id, &offered)?;
        self.drop_offer(id, &offered)
    }

    /// Forget a withdrawn offer once nobody rents from it.
    fn drop_offer(&mut self, id: &Hash, offered: &Offered) -> Result<()> {
        if offered.open || offered.left < offered.bytes {
            return Ok(());
        }
        let mut wallet = self.wallet(offered.host)?;
        wallet.offers.retain(|offer| offer != id);
        self.rows.remove(&key(OFFER, id))?;
        self.write(&key(WALLET, offered.host.as_bytes()), &wallet)
    }

    fn take(&mut self, id: Hash, buyer: UserId, entry: &Entry, now: u64) -> Result<()> {
        let Entry::Take {
            offer,
            bytes,
            periods,
            price,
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
        if offered.price != *price {
            return no("that is not the price of this offer");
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
        if self.lease(&id)?.is_some() {
            return no("that lease is already taken");
        }
        let held = cost(full(*bytes, until_unix - now), offered.price);
        let mut wallet = self.wallet(buyer)?;
        let mut host = self.wallet(offered.host)?;
        if wallet.leases.len() >= MAX_OPEN || host.leases.len() >= MAX_OPEN * 16 {
            return no("too many leases at once: end one");
        }
        let Some(free) = wallet.free.checked_sub(held) else {
            return no("there is not that much on the account");
        };
        wallet.begins(now)?;
        wallet.free = free;
        wallet.held = add(wallet.held, held)?;
        wallet.leases.push(id);
        host.leases.push(id);
        offered.left -= bytes;
        let lease = Lease {
            offer: *offer,
            host: offered.host,
            device: offered.device,
            buyer,
            bytes: *bytes,
            price: offered.price,
            from_unix: now,
            until_unix,
            held,
            said: Vec::new(),
            closed: false,
        };
        self.write(&key(LEASE, &id), &lease)?;
        self.keep_offer(offer, &offered)?;
        self.write(&key(WALLET, buyer.as_bytes()), &wallet)?;
        self.write(&key(WALLET, offered.host.as_bytes()), &host)
    }

    fn open_lease(&self, id: &Hash, user: UserId) -> Result<Lease> {
        match self.lease(id)? {
            Some(lease) if lease.closed => no("that lease is over"),
            Some(lease) if lease.host == user || lease.buyer == user => Ok(lease),
            _ => no("that is not a lease of yours"),
        }
    }

    /// One side's count of `period`, or its word that the other's is overdue.
    fn count(
        &mut self,
        id: &Hash,
        side: UserId,
        (period, used): (u32, Option<u64>),
        now: u64,
    ) -> Result<()> {
        let mut lease = self.open_lease(id, side)?;
        if !lease.periods().contains(&period) {
            return no("that lease did not run then");
        }
        let (ends, _) = lease.span(period);
        if now < ends {
            return no("that period is not over");
        }
        let at = lease.said.iter().position(|said| said.period == period);
        let at = at.unwrap_or_else(|| {
            lease.said.push(Said {
                period,
                ..Said::default()
            });
            lease.said.len() - 1
        });
        let most = lease.most(period);
        let said = &mut lease.said[at];
        if said.paid.is_some() {
            return no("that period is settled");
        }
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
        let due = match (said.host, said.buyer) {
            (Some(host), Some(buyer)) => host.min(buyer),
            // The room was kept, and nobody said it was not.
            (one, other) if now >= ends.saturating_add(GRACE) => one.or(other).unwrap_or(0),
            _ if used.is_some() => return self.write(&key(LEASE, id), &lease),
            _ => return no("the other side still has time to say"),
        };
        self.settle(id, lease, at, due)
    }

    /// Pay `due` mebibyte-seconds for what was said at `at` of `lease`.
    fn settle(&mut self, id: &Hash, mut lease: Lease, at: usize, due: u64) -> Result<()> {
        let paid = cost(due, lease.price).min(lease.held);
        let kept = paid / 1000 * u64::from(self.terms.commission_per_mille)
            + paid % 1000 * u64::from(self.terms.commission_per_mille) / 1000;
        let kept = kept.min(paid);
        lease.said[at].paid = Some(paid);
        lease.held -= paid;
        let mut buyer = self.wallet(lease.buyer)?;
        let mut host = self.wallet(lease.host)?;
        let mut totals = self.totals()?;
        buyer.held = take(buyer.held, paid)?;
        host.free = add(host.free, paid - kept)?;
        totals.commission = add(totals.commission, kept)?;
        self.write(&key(WALLET, lease.buyer.as_bytes()), &buyer)?;
        self.write(&key(WALLET, lease.host.as_bytes()), &host)?;
        self.write(TOTALS, &totals)?;
        self.close_if_over(id, lease)
    }

    fn end(&mut self, id: &Hash, user: UserId, now: u64) -> Result<()> {
        let mut lease = self.open_lease(id, user)?;
        if now >= lease.until_unix {
            return no("that lease has already ended; it closes once settled");
        }
        lease.until_unix = now.max(lease.from_unix);
        self.close_if_over(id, lease)
    }

    /// Keep `lease`; once every period of it is settled, give back what is
    /// left and the room it took.
    fn close_if_over(&mut self, id: &Hash, mut lease: Lease) -> Result<()> {
        let settled = |period| {
            lease
                .said
                .iter()
                .any(|said| said.period == period && said.paid.is_some())
        };
        if !lease.periods().all(settled) {
            return self.write(&key(LEASE, id), &lease);
        }
        let back = std::mem::take(&mut lease.held);
        lease.closed = true;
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
        }
        if let Some(mut offered) = self.offer(&lease.offer)? {
            offered.left = (offered.left + lease.bytes).min(offered.bytes);
            self.keep_offer(&lease.offer, &offered)?;
            self.drop_offer(&lease.offer, &offered)?;
        }
        Ok(())
    }

    fn ask_cash(&mut self, id: Hash, user: UserId, amount: Micro, now: u64) -> Result<()> {
        if amount < self.terms.least_payout || amount > MAX_AMOUNT || amount == 0 {
            return no("less than the least that is paid out, or more than ten thousand euros");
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
        wallet.begins(now)?;
        wallet.free = free;
        wallet.leaving = add(wallet.leaving, amount)?;
        wallet.cashes.push(id);
        let cash = Cash {
            to: user,
            amount,
            done: None,
        };
        self.rows.put(&key(WAITING, &id), &[])?;
        self.write(&key(CASH, &id), &cash)?;
        self.write(&key(WALLET, user.as_bytes()), &wallet)
    }

    fn paid(&mut self, id: &Hash, reference: Option<&String>) -> Result<()> {
        let Some(mut cash) = self.cash(id)?.filter(|cash| cash.done.is_none()) else {
            return no("nobody waits for that payment");
        };
        if let Some(reference) = reference {
            self.once(reference)?;
            self.write(&key(REFERENCE, &reference_id(reference)), &())?;
            let mut totals = self.totals()?;
            totals.paid_out = add(totals.paid_out, cash.amount)?;
            self.write(TOTALS, &totals)?;
        }
        cash.done = Some(reference.is_some());
        let mut wallet = self.wallet(cash.to)?;
        wallet.leaving = take(wallet.leaving, cash.amount)?;
        if reference.is_none() {
            wallet.free = add(wallet.free, cash.amount)?;
        }
        wallet.cashes.retain(|waiting| waiting != id);
        self.rows.remove(&key(WAITING, id))?;
        self.write(&key(CASH, id), &cash)?;
        self.write(&key(WALLET, cash.to.as_bytes()), &wallet)
    }
}

fn reference_id(reference: &str) -> Hash {
    message_digest("itsanas v1 ledger reference", reference.as_bytes())
}

fn add(to: Micro, amount: Micro) -> Result<Micro> {
    to.checked_add(amount)
        .ok_or(BookError::Refused("more money than can be counted"))
}

/// Sums that do not agree are a store that failed, not a rule that says no.
fn take(from: Micro, amount: Micro) -> Result<Micro> {
    from.checked_sub(amount)
        .ok_or_else(|| BookError::Store("the accounts do not add up".to_owned()))
}
