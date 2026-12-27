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
    /// What of its price, for the time it still has to keep, a host loses if
    /// it leaves before ([`super::stake`]).
    pub stake_per_mille: u16,
    /// How much a member who has kept nothing yet may keep without all of that
    /// set aside: what it earns fills it.
    pub unbacked: u64,
    /// The least a member may have paid out at once.
    pub least_payout: Amount,
    /// In how many places room is rented at least, each with somebody else:
    /// one copy with one member is gone the day that member is.
    pub copies: u8,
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
            stake_per_mille: 250,
            unbacked: 100_000_000_000,
            // A provider's fixed fee would eat a smaller payment.
            least_payout: 25_000 * super::TOKEN,
            copies: 2,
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

/// What the machine of a copy is to be like.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fit {
    /// Where it may be; anywhere when empty.
    pub countries: Vec<Country>,
    /// In no country where another copy of the same is.
    pub apart: bool,
    /// How much of the time it was found there at least, per mille; whatever
    /// it was when zero.
    pub least_there: u16,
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
    /// A member takes the same room in several places, paid ahead for
    /// `periods`: all of them, or none.
    Take {
        /// Each of another member: [`Terms::copies`] of them at least.
        offers: Vec<Hash>,
        /// What it has in each.
        bytes: u64,
        periods: u8,
        /// The most it agrees to have set aside for all of them: what it was
        /// shown.
        most: Amount,
        renews: bool,
        /// Where a copy may go on when its machine fails.
        fit: Fit,
        nonce: u64,
    },
    /// A member wants the same room in `copies` places, for `ceiling` a
    /// terabyte in each at most: who asks least by the end have it, if there
    /// are as many.
    Want {
        copies: u8,
        bytes: u64,
        periods: u8,
        ceiling: Amount,
        fit: Fit,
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
        /// The member whose bid it takes the place of, when that is not the
        /// dearest: one that keeps it out, being in the same country.
        instead: Option<UserId>,
    },
    /// Either side, once the time to bid is over.
    Close { want: Hash },
    /// Either side of a lease, once the cashier has let [`super::GRACE`] pass
    /// without a word of a period: settle it.
    Settle { lease: Hash, period: u32 },
    /// The buyer: whether the lease goes on at its end, and those taken with
    /// it. The host: whether it would.
    Renew {
        lease: Hash,
        on: bool,
        /// The most all copies may cost a period from then on; what it was
        /// when zero.
        agreed: Amount,
        /// [`super::Lease::turn`]: what was said once may be said again.
        turn: u32,
    },
    /// Either side, or the cashier, in the last days of a lease that goes on:
    /// it, and those taken with it, as far as what the buyer agreed to goes.
    Extend {
        lease: Hash,
        /// The end it goes on from.
        until_unix: u64,
    },
    /// Either side: the lease ends now; those taken with it too when it is the
    /// buyer who says it. A host that does leaves before its time.
    End {
        lease: Hash,
        /// The buyer no longer trusts this one machine: that copy alone ends,
        /// and is had elsewhere for the time that was paid.
        moves: bool,
    },
    /// The cashier: how much of `period` the room of some leases was there, by
    /// the coordinators' own tests. A lease already settled, or of which it
    /// was said, is passed over.
    There {
        period: u32,
        /// Each lease, and per mille.
        leases: Vec<(Hash, u16)>,
    },
    /// The cashier: the room of these leases is gone, the tests say.
    Failed { leases: Vec<Hash> },
    /// The cashier: the copy that `lease` was is had in the room of `offer`
    /// from now on, for the time that was paid. Neither side chooses where.
    Replace { lease: Hash, offer: Hash },
    /// The cashier: the time these copies were looked for is over.
    Lapse { leases: Vec<Hash> },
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
