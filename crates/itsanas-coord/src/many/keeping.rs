//! What the cashier does for leases by itself: neither side has to be on for a
//! rent to go on, nor for a lost copy to be had elsewhere.

use std::collections::BTreeSet;

use itsanas_ledger::Entry;
use itsanas_ledger::Hash;
use itsanas_ledger::book::{LEASES, Lease, named};

use super::{Chain, Many, now_unix};
use crate::choosing::{Sought, choose};
use crate::directory::{Directory, OFFERS_SCANNED};
use crate::error::Result;

/// The leases to pay again, those looked for in vain, and the room each lost
/// copy goes on in. One of each rent at a time: the next is found knowing
/// where this one went.
pub(crate) fn to_keep(directory: &Directory, chain: &Chain, now: u64) -> Result<Vec<Entry>> {
    let book = directory.book(chain)?;
    let mut all: Vec<(Hash, Lease)> = Vec::new();
    let mut buyers = BTreeSet::new();
    for (key, _) in directory.book_rows((LEASES, LEASES), usize::MAX)? {
        if let Some(id) = named(&key)
            && let Some(lease) = book.lease(&id)?
        {
            // Those over and settled are kept for a while by their buyer.
            if buyers.insert(lease.buyer) {
                for id in book.wallet(lease.buyer)?.closed {
                    all.extend(book.lease(&id)?.map(|lease| (id, lease)));
                }
            }
            all.push((id, lease));
        }
    }
    let (mut out, mut lapsed, mut done) = (Vec::new(), Vec::new(), BTreeSet::new());
    let mut extends = Vec::new();
    // All of them: the first few may be anywhere, or of anybody.
    let offers = directory.offered(now, OFFERS_SCANNED)?;
    let tariff = book.tariff()?;
    for (id, lease) in &all {
        let sought = lease.ended.is_some_and(|ended| ended.sought);
        if sought && !lease.closed && now >= lease.agreed_end {
            lapsed.push(*id);
            continue;
        }
        if directory.is_suspended(lease.buyer)? {
            continue;
        }
        if lease.may_extend(now)
            && !directory.is_suspended(lease.host)?
            && book.going_on(lease, now)?.0.contains(id)
        {
            extends.push(Entry::Extend {
                lease: *id,
                until_unix: lease.until_unix,
            });
            continue;
        }
        let Some(sought) = book.sought(id, lease, now)? else {
            continue;
        };
        let mut beside = Vec::new();
        for (other, it) in &all {
            if other != id && it.set == lease.set && it.buyer == lease.buyer && now < it.until_unix
            {
                beside.push((it, directory.spot_of(it.device)?));
            }
        }
        let beside: Vec<_> = beside.iter().map(|(it, spot)| (*it, Some(spot))).collect();
        let chosen = choose(
            &offers,
            &Sought {
                me: lease.buyer,
                bytes: lease.bytes,
                periods: lease.ahead,
                copies: 1,
                fit: &lease.fit,
                terms: &chain.terms,
                tariff: tariff.as_ref(),
                within: Some((sought.until_unix, sought.most)),
                with: None,
                but: Some((lease.host, lease.device)),
                beside: &beside,
                now,
            },
        );
        if let Some(offer) = chosen.and_then(|chosen| chosen.names().first().copied())
            && done.insert(lease.set)
        {
            out.push(Entry::Replace { lease: *id, offer });
        }
    }
    if !lapsed.is_empty() {
        out.push(Entry::Lapse { leases: lapsed });
    }
    // What goes on is paid first: the rest is for those that do not.
    extends.extend(out);
    Ok(extends)
}

impl Many<'_> {
    /// Do so, if this coordinator is the cashier.
    pub(super) fn keep_leases(&self) -> Result<()> {
        let chain = self.chain();
        if chain.terms.cashier != self.me() {
            return Ok(());
        }
        self.say_all(&chain, to_keep(self.directory, &chain, now_unix())?)
    }
}
