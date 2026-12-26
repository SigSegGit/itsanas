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

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::held::{Agreed, Proof};
use itsanas_crypto::{DeviceId, UserId, message_digest};
use itsanas_ledger::book::{Amount, BEGUN_A_DAY, CASHES, Currency, LEASES, Lease, TOKEN, named};
use itsanas_ledger::{BookError, Entry, Hash, SignedEntry};

use super::{Chain, Did, Fact, Many};
use crate::directory::{Directory, Kept, LOOKED_AT};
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

/// Days looked at in a row without a proof after which a host that is there
/// has lost what it held.
const MISSED_THERE: usize = 4;

/// The same for one that is not there either, and for one that was never told
/// what it holds.
const MISSED: usize = 7;

fn day_of(unix: u64) -> u32 {
    crate::service::today(unix)
}

/// Every lease that is not closed.
fn leases(directory: &Directory, chain: &Chain) -> Result<Vec<(Hash, Lease)>> {
    let book = directory.book(chain)?;
    let mut out = Vec::new();
    for (key, _) in directory.book_rows((LEASES, LEASES), usize::MAX)? {
        if let Some(id) = named(&key)
            && let Some(lease) = book.lease(&id)?
        {
            out.push((id, lease));
        }
    }
    Ok(out)
}

/// What all coordinators saw.
struct Seen {
    /// The days any machine was probed.
    probed: BTreeSet<u32>,
    /// The days any was probed, or showed what it holds.
    looked: BTreeSet<u32>,
    kept: BTreeMap<(DeviceId, UserId), Kept>,
}

impl Seen {
    fn read(directory: &Directory) -> Result<Self> {
        let probed = directory.days_looked()?;
        let kept = directory.kept_for_buyers()?;
        let mut looked = probed.clone();
        looked.extend(kept.values().flat_map(|kept| &kept.proven));
        Ok(Self {
            probed,
            looked,
            kept,
        })
    }
}

/// Whether `kept` says something of `lease`, and not only of one before between
/// the same two: a host whose buyer has sent it nothing yet has nothing to
/// show.
fn is_of(kept: &Kept, lease: &Lease) -> bool {
    let begun = day_of(lease.from_unix);
    kept.is_of(begun) && kept.last_day() >= begun
}

/// How much of the time from `from` to `until` the room of `lease` was there,
/// per mille: what the probes found, and no more than what its host proved it
/// holds. `None` when neither says anything.
fn there_in(
    directory: &Directory,
    lease: &Lease,
    (from, until): (u64, u64),
    seen: &Seen,
) -> Result<Option<u16>> {
    let probed = directory.there_between(lease.device, (from, until), &seen.probed)?;
    let shown = seen
        .kept
        .get(&(lease.device, lease.buyer))
        .filter(|kept| is_of(kept, lease))
        .and_then(|kept| kept.share((day_of(from), day_of(until)), &seen.looked));
    Ok(match (probed, shown) {
        (Some(probed), Some(shown)) => Some(probed.min(shown)),
        (one, other) => one.or(other),
    })
}

/// What was found of the machines of leases, for each of their periods that is
/// over and of which nothing was said.
pub(crate) fn who_was_there(directory: &Directory, chain: &Chain, now: u64) -> Result<Vec<Entry>> {
    let seen = Seen::read(directory)?;
    let mut found: BTreeMap<u32, Vec<(Hash, u16)>> = BTreeMap::new();
    for (id, lease) in leases(directory, chain)? {
        for period in lease.periods() {
            let (ends, lasted) = lease.span(period);
            if now < ends.saturating_add(LAST_PROBES) {
                break;
            }
            let said = lease.said.iter().find(|said| said.period == period);
            if said.is_some_and(|said| said.paid.is_some()) {
                continue;
            }
            if let Some(there) = there_in(directory, &lease, (ends - lasted, ends), &seen)? {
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

/// The leases whose room is not there any more. Only whole days on which
/// coordinators looked at somebody count: a host does not pay for theirs.
pub(crate) fn who_failed(directory: &Directory, chain: &Chain, now: u64) -> Result<Vec<Entry>> {
    let seen = Seen::read(directory)?;
    let mut out = Vec::new();
    for (id, lease) in leases(directory, chain)? {
        if now >= lease.until_unix {
            continue;
        }
        let found = directory.days_found(lease.device)?;
        let kept = seen.kept.get(&(lease.device, lease.buyer));
        let kept = kept.filter(|kept| is_of(kept, &lease));
        let good = if let Some(kept) = kept {
            kept.last_day()
        } else {
            let heard = directory.last_seen(lease.device)?.unwrap_or(0);
            found.last().map_or(0, |day| *day).max(day_of(heard))
        };
        let since = good.max(day_of(lease.from_unix)) + 1;
        let today = day_of(now);
        if since >= today {
            continue;
        }
        let missed: Vec<_> = seen.looked.range(since..today).collect();
        let was_there = missed.iter().filter(|day| found.contains(day)).count();
        let lost = kept.is_some() && missed.len() >= MISSED_THERE && was_there >= MISSED_THERE - 1;
        if lost || missed.len() >= MISSED {
            out.push(id);
        }
    }
    Ok(out
        .chunks(SAID_AT_ONCE)
        .map(|leases| Entry::Failed {
            leases: leases.to_vec(),
        })
        .collect())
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
        let now = super::now_unix();
        let mut found = who_failed(self.directory, &chain, now)?;
        found.extend(who_was_there(self.directory, &chain, now)?);
        self.say_all(&chain, found)
    }

    pub(super) fn say_all(&self, chain: &Chain, entries: Vec<Entry>) -> Result<()> {
        for entry in entries {
            match self.book(chain, entry) {
                // Done meanwhile.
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

    /// Take what a host and its buyer both signed, if room is let between
    /// them, and say which of what they signed to look at today, and where:
    /// nowhere once that was shown.
    pub(crate) fn watch(&self, agreed: &Agreed, now: u64) -> Result<(u32, Vec<u64>)> {
        let held = agreed.held();
        let chain = self.chain();
        let book = self.directory.book(&chain)?;
        let mut from = None;
        for id in book.wallet(held.owner)?.leases {
            let lease = book.lease(&id)?;
            let lease = lease.filter(|lease| {
                lease.device == held.device && lease.buyer == held.owner && !lease.closed
            });
            from = from.into_iter().chain(lease.map(|it| it.from_unix)).min();
        }
        let Some(from) = from else {
            return Err(CoordError::Rejected("no room is let between these two"));
        };
        if held.bytes == 0
            || held.begun_unix > now.saturating_add(LAST_PROBES)
            || agreed.verify().is_err()
        {
            return Err(CoordError::Rejected("not signed by both, or not yet"));
        }
        let today = day_of(now);
        let days = (day_of(from), today);
        let (known, looks) = self.directory.keep_held(self.me(), agreed, days)?;
        let offsets = if looks {
            self.looks_at(&known, today).to_vec()
        } else {
            Vec::new()
        };
        Ok((known.held().epoch, offsets))
    }

    /// Whether `device` showed all it was asked for today.
    pub(crate) fn seen_held(
        &self,
        device: DeviceId,
        owner: UserId,
        proofs: &[Proof],
        now: u64,
    ) -> Result<bool> {
        let today = day_of(now);
        let looks = |agreed: &Agreed| self.looks_at(agreed, today);
        self.directory
            .see_held(self.me(), (device, owner), proofs, (looks, today))
    }

    /// Where this coordinator looks on `today`: nobody else can tell before it
    /// says so, and it says the same all day.
    fn looks_at(&self, agreed: &Agreed, today: u32) -> [u64; LOOKED_AT] {
        let held = agreed.held();
        let what = [held.root.as_slice(), held.device.as_bytes()].concat();
        let what = [what.as_slice(), &today.to_le_bytes()].concat();
        let drawn = self.keys.sign("itsanas v1 where to look", &what);
        let drawn = postcard::to_stdvec(&drawn).unwrap_or_default();
        let mut out = [0; LOOKED_AT];
        for (at, offset) in (0u8..).zip(&mut out) {
            let drawn = [drawn.as_slice(), &[at]].concat();
            let drawn = message_digest("itsanas v1 where to look, each", &drawn);
            let (words, _) = drawn.as_chunks::<8>();
            *offset = u64::from_le_bytes(words[0]) % held.bytes.max(1);
        }
        out
    }

    fn book(&self, chain: &Chain, entry: Entry) -> Result<Did> {
        let entry = SignedEntry::cashier(&chain.id, self.keys, entry);
        self.submit(&Fact::Book(Box::new(entry)))
    }
}
