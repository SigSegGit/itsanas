//! Money that comes in and goes out, at the cashier.
//!
//! The ledger only says who has what. What was paid from outside, or to it, is
//! the word of one coordinator, the cashier its founding names, which is the
//! one that speaks to a payment provider.
//!
//! There is no provider yet. On a ledger founded as a rehearsal the till takes
//! what a member says it pays for paid, and pays out by saying so; on any
//! other it refuses both. What a provider brings goes in the two functions
//! here, and changes nothing of the ledger, the protocol or the members.

use itsanas_crypto::{DeviceId, UserId, message_digest};
use itsanas_ledger::book::{CASHES, EURO, Micro, named};
use itsanas_ledger::{Entry, SignedEntry};

use super::{Chain, Did, Fact, Many};
use crate::error::{CoordError, Result};

/// What one rehearsed payment brings at most.
pub const MOST_AT_ONCE: Micro = 100 * EURO;

/// What an account of a rehearsal may have at most, set aside included.
pub const MOST_IN_ALL: Micro = 1_000 * EURO;

const NO_PROVIDER: CoordError =
    CoordError::Rejected("this ledger is no rehearsal, and nobody takes payments for it yet");

impl Many<'_> {
    fn rehearses(&self, chain: &Chain) -> Result<()> {
        let terms = &chain.founding.terms;
        if terms.cashier != self.me() {
            return Err(CoordError::Rejected(
                "another coordinator takes the payments",
            ));
        }
        if !terms.rehearsal {
            return Err(NO_PROVIDER);
        }
        Ok(())
    }

    /// `to` pays `amount` in. The address to pay at, or `None` when there is
    /// nothing more to do.
    pub fn pay_in(&self, to: UserId, amount: Micro) -> Result<Option<String>> {
        let chain = self.chain();
        self.rehearses(&chain)?;
        if amount == 0 || amount > MOST_AT_ONCE {
            return Err(CoordError::Rejected(
                "a rehearsed payment is of a hundred euros at most",
            ));
        }
        let wallet = self.directory.book(&chain)?.wallet(to)?;
        if wallet.free + wallet.held + wallet.leaving + amount > MOST_IN_ALL {
            return Err(CoordError::Rejected(
                "a rehearsal account holds a thousand euros at most",
            ));
        }
        // The same payment asked again before it is in the accounts is one.
        let hour = super::now_unix() / 3_600;
        let asked = postcard::to_stdvec(&(to, amount, &wallet, hour))?;
        let asked = DeviceId::from_bytes(message_digest("itsanas v1 rehearsed payment", &asked));
        let reference = format!("rehearsal in {}", asked.to_hex());
        self.book(
            &chain,
            Entry::Deposit {
                to,
                amount,
                reference,
            },
        )?;
        Ok(None)
    }

    /// Pay out what members asked for.
    pub(super) fn pay_out(&self) -> Result<usize> {
        let chain = self.chain();
        if self.rehearses(&chain).is_err() {
            return Ok(0);
        }
        let mut done = 0;
        for (key, _) in self.directory.book_rows(CASHES, usize::MAX)? {
            let Some(cash) = named(&key) else {
                continue;
            };
            let asked = self.directory.book(&chain)?.cash(&cash)?;
            if asked.is_none_or(|asked| asked.done.is_some()) {
                continue;
            }
            let reference = format!("rehearsal out {}", DeviceId::from_bytes(cash).to_hex());
            self.book(&chain, Entry::Paid { cash, reference })?;
            done += 1;
        }
        Ok(done)
    }

    fn book(&self, chain: &Chain, entry: Entry) -> Result<Did> {
        let entry = SignedEntry::cashier(&chain.id, self.keys, entry);
        self.submit(&Fact::Book(Box::new(entry)))
    }
}
