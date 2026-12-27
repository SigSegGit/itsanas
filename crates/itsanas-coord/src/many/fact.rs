//! What the coordinators agree on, one by one and in one order.
//!
//! Everything whose order decides who is right is here: who has a name first,
//! which account a machine belongs to, how many places an invitation has left,
//! where the money is. What only the latest word of matters for (where a
//! machine answers) goes another way ([`crate::directory`]'s feed).

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, UserId, verify};
use itsanas_ledger::{Hash, Seat, Seats, SignedEntry};
use serde::{Deserialize, Serialize};

use crate::claim::{SignedClaim, SignedDeletion};
use crate::directory::{Admission, Directory, Pass, SignedRegistration};
use crate::error::{CoordError, Result};
use crate::invitation::{Secret, SignedInvitation};
use crate::place::SignedPlace;

const ORDER_DOMAIN: &str = "itsanas v1 coordinator order";

/// One change of what the coordinators hold together. Appended only: postcard
/// numbers variants by position, and blocks stay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fact {
    Register(Box<SignedRegistration>, Option<Secret>),
    Invite(Box<SignedInvitation>),
    Claim(Box<SignedClaim>),
    Delete(Box<SignedDeletion>),
    Place(Box<SignedPlace>),
    /// Of the accounts of rented room.
    Book(Box<SignedEntry>),
    /// By whoever runs the coordinators.
    Order(Box<SignedOrder>),
}

/// What an operator decides.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Suspend(UserId),
    Unsuspend(UserId),
    /// One more coordinator, which follows the chain and does not vote.
    Await(Seat),
    /// The coordinators that vote, from the next block on.
    Seats(Vec<Seat>),
    InviteOnly(bool),
    /// Which of the coordinators that vote takes the payments.
    Cashier(DeviceId),
    /// One that follows does no more: it was let in by mistake, or stolen.
    Dismiss(DeviceId),
}

impl std::fmt::Display for What {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Suspend(user) => write!(f, "{user} is suspended"),
            Self::Unsuspend(user) => write!(f, "{user} is no longer suspended"),
            Self::Await(seat) => write!(f, "{} at {} is let in", seat.device, seat.address),
            Self::Seats(seats) => {
                f.write_str("the coordinators that vote are now")?;
                seats
                    .iter()
                    .try_for_each(|seat| write!(f, " {} at {}", seat.device, seat.address))
            }
            Self::InviteOnly(true) => f.write_str("only who is invited may join"),
            Self::InviteOnly(false) => f.write_str("anybody may join"),
            Self::Cashier(device) => write!(f, "{device} takes the payments"),
            Self::Dismiss(device) => write!(f, "{device} is told nothing any more"),
        }
    }
}

/// A decision, numbered: the same one cannot be filed twice, nor an old one
/// brought back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub serial: u64,
    pub what: What,
}

/// An [`Order`] signed by a coordinator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOrder {
    pub order: Order,
    pub by: DeviceId,
    pub signature: Signature,
}

impl Order {
    fn payload(&self, chain: &Hash) -> Vec<u8> {
        // Nothing in an order that postcard could refuse.
        let body = postcard::to_stdvec(self).unwrap_or_default();
        [chain.as_slice(), &body].concat()
    }

    #[must_use]
    pub fn sign(self, chain: &Hash, seat: &DeviceKeys) -> SignedOrder {
        SignedOrder {
            signature: seat.sign(ORDER_DOMAIN, &self.payload(chain)),
            by: seat.device_id(),
            order: self,
        }
    }
}

impl SignedOrder {
    fn verify(&self, chain: &Hash, seats: &Seats) -> Result<()> {
        if !seats.holds(self.by) {
            return Err(CoordError::Rejected("an order by no coordinator"));
        }
        verify(
            self.by.as_bytes(),
            ORDER_DOMAIN,
            &self.order.payload(chain),
            self.signature,
        )
        .map_err(|_| CoordError::BadSignature("order"))
    }
}

/// Whether applying a fact changed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Changed,
    Nothing,
}

impl From<bool> for Did {
    fn from(changed: bool) -> Self {
        if changed {
            Self::Changed
        } else {
            Self::Nothing
        }
    }
}

impl Fact {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }

    /// The fact in `bytes`, if they are one, nothing more, and written the one
    /// way it is: written another, it would be another fact to whoever looks
    /// for what was already done.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        match postcard::take_from_bytes(bytes) {
            Ok((fact, [])) => Some(fact),
            _ => None,
        }
        .filter(|fact: &Self| fact.encode() == bytes)
    }

    /// Whether who it names signed it: what a coordinator checks of a fact
    /// another one puts forward, before it votes.
    pub fn genuine(&self, chain: &Hash, seats: &Seats, now: u64) -> Result<()> {
        match self {
            Self::Register(signed, _) => signed.verify(),
            Self::Invite(signed) => signed.verify(),
            Self::Claim(signed) => signed.verify(now),
            Self::Delete(signed) => signed.verify(now),
            Self::Place(signed) => signed.verify(now),
            Self::Book(signed) => Ok(signed.verify(chain)?),
            Self::Order(signed) => signed.verify(chain, seats),
        }
    }

    /// Whether it stays readable for good. The rest is a member's name and
    /// machines, and only their mark stays ([`crate::directory`]'s chain).
    #[must_use]
    pub const fn is_kept(&self) -> bool {
        matches!(self, Self::Book(_) | Self::Order(_))
    }

    /// Apply it to a directory; what the book and the orders say is the
    /// chain's own ([`Directory::seal`]).
    pub(crate) fn apply(
        &self,
        directory: &Directory,
        admission: Admission,
        (now, pass): (u64, Pass),
    ) -> Result<Did> {
        let when = (now, pass);
        match self {
            Self::Register(signed, secret) => {
                let before = directory.account_of(signed.registration.user.id)?;
                let after = directory.register_as(signed, secret.as_ref(), admission, when)?;
                Ok((before.as_ref() != Some(&after)).into())
            }
            Self::Invite(signed) => {
                let known = directory.invitation(&signed.invitation.code)?.is_some();
                directory.lodge_as(signed, when)?;
                Ok((!known).into())
            }
            Self::Claim(signed) => directory.claim_as(signed, when).map(Did::from),
            Self::Delete(signed) => directory.delete_as(signed, when).map(|()| Did::Changed),
            Self::Place(signed) => directory.place_as(signed, when).map(Did::from),
            Self::Book(_) | Self::Order(_) => {
                Err(CoordError::Rejected("this coordinator keeps no ledger"))
            }
        }
    }
}
