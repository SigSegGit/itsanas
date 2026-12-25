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

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, UserId, message_digest};
use itsanas_ledger::book::{Amount, BEGUN_A_DAY, CASHES, Currency, LEASES, TOKEN, named};
use itsanas_ledger::{BookError, Entry, Hash, SignedEntry};

use super::{Chain, Did, Fact, Many};
use crate::directory::Directory;
use crate::error::{CoordError, Result};

/// What one rehearsed payment brings at most, in cents.
pub const MOST_AT_ONCE: u64 = 100 * 100;

/// What an account of a rehearsal may have at most, set aside included.
pub const MOST_IN_ALL: Amount = 1_000_000 * TOKEN;

/// Leases one entry says something of: what fits in a fact.
const SAID_AT_ONCE: usize = 1_000;

/// How long after a period its last probes may come from other coordinators.
const LAST_PROBES: u64 = 3_600;

const NO_PROVIDER: CoordError =
    CoordError::Rejected("this ledger is no rehearsal, and nobody takes payments for it yet");

/// What the probes found of the machines of leases, for each of their periods
/// that is over and of which nothing was said.
pub(crate) fn who_was_there(directory: &Directory, chain: &Chain, now: u64) -> Result<Vec<Entry>> {
    if chain.terms.reserved_per_mille == 0 {
        return Ok(Vec::new());
    }
    let looked = directory.days_looked()?;
    let book = directory.book(chain)?;
    let mut found: BTreeMap<u32, Vec<(Hash, u16)>> = BTreeMap::new();
    for (key, _) in directory.book_rows((LEASES, LEASES), usize::MAX)? {
        let Some(id) = named(&key) else {
            continue;
        };
        let Some(lease) = book.lease(&id)? else {
            continue;
        };
        for period in lease.periods() {
            let (ends, lasted) = lease.span(period);
            if now < ends.saturating_add(LAST_PROBES) {
                break;
            }
            let said = lease.said.iter().find(|said| said.period == period);
            if said.is_some_and(|said| said.there.is_some() || said.paid.is_some()) {
                continue;
            }
            if let Some(there) =
                directory.there_between(lease.device, (ends - lasted, ends), &looked)?
            {
                found.entry(period).or_default().push((id, there));
            }
        }
    }
    let mut out = Vec::new();
    for (period, leases) in found {
        out.extend(leases.chunks(SAID_AT_ONCE).map(|leases| Entry::There {
            period,
            leases: leases.to_vec(),
        }));
    }
    Ok(out)
}

impl Many<'_> {
    fn rehearses(&self, chain: &Chain) -> Result<()> {
        let terms = &chain.terms;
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

    /// `to` pays `cents` in. The address to pay at, or `None` when there is
    /// nothing more to do.
    pub fn pay_in(&self, to: UserId, currency: Currency, cents: u64) -> Result<Option<String>> {
        let chain = self.chain();
        self.rehearses(&chain)?;
        if cents == 0 || cents > MOST_AT_ONCE {
            return Err(CoordError::Rejected(
                "a rehearsed payment is of a hundred euros or dollars at most",
            ));
        }
        let book = self.directory.book(&chain)?;
        let wallet = book.wallet(to)?;
        let brings = book.posted()?.rates.of(currency).sold(cents);
        let has = wallet.free + wallet.held + wallet.caution + wallet.leaving;
        if has.saturating_add(brings) > MOST_IN_ALL {
            return Err(CoordError::Rejected(
                "a rehearsal account holds a million tokens at most",
            ));
        }
        if wallet.begun_on(super::now_unix()) >= BEGUN_A_DAY {
            return Err(CoordError::Rejected(
                "too many offers, leases and payments in one day",
            ));
        }
        // The same payment asked again before it is in the accounts is one.
        let hour = super::now_unix() / 3_600;
        let asked = postcard::to_stdvec(&(to, currency, cents, &wallet, hour))?;
        let asked = DeviceId::from_bytes(message_digest("itsanas v1 rehearsed payment", &asked));
        let reference = format!("rehearsal in {}", asked.to_hex());
        self.book(
            &chain,
            Entry::Deposit {
                to,
                currency,
                cents,
                reference,
            },
        )?;
        Ok(None)
    }

    /// Say what the operator filed for the cashier while it was down.
    pub(super) fn as_filed(&self, say: &(dyn Fn(String) + Sync)) -> Result<()> {
        let chain = self.chain();
        let mut filed = self.directory.filed_entries()?;
        while let Some(entry) = filed.first().cloned() {
            if chain.terms.cashier == self.me() {
                let entry = self.in_turn(&chain, entry)?;
                match self.book(&chain, entry.clone()) {
                    Ok(_) => say(format!("said: {entry:?}")),
                    // The rules say no: it would be no again.
                    Err(CoordError::Ledger(BookError::Refused(why))) => {
                        say(format!("not said, {why}: {entry:?}"));
                    }
                    Err(error) => return Err(error),
                }
            } else {
                say("not said, another coordinator is the cashier".to_owned());
            }
            filed.remove(0);
            self.directory.keep_entries(&filed)?;
        }
        Ok(())
    }

    /// What was filed, as the next the cashier posts.
    fn in_turn(&self, chain: &Chain, mut entry: Entry) -> Result<Entry> {
        if let Entry::Rate { turn, .. } | Entry::Tariff { turn, .. } = &mut entry {
            *turn = self.directory.book(chain)?.posted()?.turn;
        }
        Ok(entry)
    }

    /// Say what this coordinator knows of who was there, if it is the cashier.
    pub(super) fn say_who_was_there(&self) -> Result<()> {
        let chain = self.chain();
        if chain.terms.cashier != self.me() {
            return Ok(());
        }
        for entry in who_was_there(self.directory, &chain, super::now_unix())? {
            match self.book(&chain, entry) {
                // Settled meanwhile.
                Ok(_) | Err(CoordError::Ledger(BookError::Refused(_))) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Pay out what members asked for.
    pub(super) fn pay_out(&self) -> Result<usize> {
        let chain = self.chain();
        if self.rehearses(&chain).is_err() {
            return Ok(0);
        }
        let mut done = 0;
        for (key, _) in self.directory.book_rows((CASHES, CASHES), usize::MAX)? {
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
