//! What is said to the accounts, and by whom.

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, UserId, UserKeys, message_digest, verify};
use itsanas_placement::Country;
use serde::{Deserialize, Serialize};

use super::tokens::{Amount, Currency, Price, Rate, Rates, Tariff};
use crate::block::Hash;

const ENTRY_DOMAIN: &str = "itsanas v1 ledger entry";

/// The rules every coordinator of a chain applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// The key that says money came in or went out: the coordinator that
    /// speaks to the payment provider.
    pub cashier: DeviceId,
    /// What is kept of each settlement between members.
    pub commission_per_mille: u16,
    /// What of each settlement a host waits for until the lease ends, and
    /// loses if it leaves before.
    pub caution_per_mille: u16,
    /// What of the price is for the room being set apart, whatever is kept in
    /// it: owed for the time its machine was there. The rest is for what was
    /// kept.
    pub reserved_per_mille: u16,
    /// The least a member may have paid out at once.
    pub least_payout: Amount,
    /// What a token is worth until the cashier says otherwise.
    pub rates: Rates,
    /// A chain on which no money is real. Written where it was founded, so
    /// that it can never become one where it is.
    pub rehearsal: bool,
}

impl Terms {
    /// Those of a rehearsal, where `cashier` keeps the till.
    #[must_use]
    pub const fn rehearsed(cashier: DeviceId) -> Self {
        Self {
            cashier,
            commission_per_mille: 100,
            caution_per_mille: 100,
            reserved_per_mille: 500,
            // A provider's fixed fee would eat a smaller payment.
            least_payout: 25_000 * super::TOKEN,
            rates: Rates::rehearsed(),
            rehearsal: true,
        }
    }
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
    /// The cashier: money came in for `to`, who has tokens for it at the rate
    /// posted. `reference` is the provider's.
    Deposit {
        to: UserId,
        currency: Currency,
        cents: u64,
        reference: String,
    },
    /// The cashier: that was paid.
    Paid { cash: Hash, reference: String },
    /// The cashier: that could not be paid, the member has it back.
    Unpaid { cash: Hash },
    /// The cashier: what a token is sold for and bought back at from now.
    Rate {
        currency: Currency,
        rate: Rate,
        /// [`super::Posted::turn`]: the same rate may be posted again later.
        turn: u32,
    },
    /// The cashier: what the house asks for its own room.
    Tariff {
        tariff: Tariff,
        /// As for a rate.
        turn: u32,
    },
    /// The cashier: tokens of the commission, given to a member.
    Grant {
        to: UserId,
        amount: Amount,
        reference: String,
    },
    /// A member wants money paid out.
    Cash {
        amount: Amount,
        currency: Currency,
        nonce: u64,
    },
    /// A member offers room on one of its machines.
    Offer {
        device: DeviceId,
        bytes: u64,
        price: Price,
        until_unix: u64,
        nonce: u64,
    },
    /// The offer takes no new lease, those it has run on; or the member wants
    /// no room any more, while nobody has bid.
    Withdraw { id: Hash },
    /// A member takes room, paid ahead for `periods`.
    Take {
        offer: Hash,
        bytes: u64,
        periods: u8,
        /// The most it agrees to have set aside: what it was shown.
        most: Amount,
        renews: bool,
        nonce: u64,
    },
    /// A member wants room, for `ceiling` a terabyte at most: whoever asks
    /// least by the end has it.
    Want {
        bytes: u64,
        periods: u8,
        ceiling: Amount,
        /// Where it may be; anywhere when empty.
        countries: Vec<Country>,
        /// How much of the time its machine was found there at least, per
        /// mille; whatever it was when zero.
        least_there: u16,
        closes_unix: u64,
        renews: bool,
        nonce: u64,
    },
    /// A member would keep it for `price` a terabyte, in the room of an offer
    /// of its own.
    Bid {
        want: Hash,
        offer: Hash,
        price: Amount,
    },
    /// Either side, once the time to bid is over.
    Close { want: Hash },
    /// Either side of a lease: what was stored over a period that is over.
    Count {
        lease: Hash,
        period: u32,
        /// Mebibytes times seconds.
        used: u64,
    },
    /// Either side, once the other has let [`super::GRACE`] pass: settle
    /// without it.
    Settle { lease: Hash, period: u32 },
    /// The buyer: whether the lease goes on at its end. The host: whether it
    /// would.
    Renew {
        lease: Hash,
        on: bool,
        /// [`super::Lease::turn`]: what was said once may be said again.
        turn: u32,
    },
    /// Either side, in the last days of a lease that goes on.
    Extend {
        lease: Hash,
        /// The end it goes on from.
        until_unix: u64,
    },
    /// Either side: the lease ends now.
    End { lease: Hash },
    /// The cashier: how much of `period` the machines of some leases were
    /// there, by the coordinators' own probes. A lease already settled, or of
    /// which it was said, is passed over.
    There {
        period: u32,
        /// Each lease, and per mille.
        leases: Vec<(Hash, u16)>,
    },
    /// Either side, while `period` runs: what was stored of it until now. It
    /// only goes up, and whoever said it cannot say less at the end.
    SoFar {
        lease: Hash,
        period: u32,
        /// Mebibytes times seconds.
        used: u64,
    },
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
    pub fn verify(&self, chain: &Hash) -> Result<(), BookError> {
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
