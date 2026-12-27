//! The chain several coordinators keep: its blocks, and how each is applied.
//!
//! The tables of accounts, claims, invitations, suspensions and places are
//! what every coordinator of a chain has alike, since each applies the same
//! facts in the same order at the same times. A block is applied fact by
//! fact, in order and off the disk, with how far it got; the last write puts
//! the whole on it. A crash in the middle leaves the first facts of the block
//! and that number, and the next start goes on from there.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, message_digest};
use itsanas_ledger::{
    Block, Book, BookError, Country, Entry, Hash, Header, Rows, Seal, Seat, Seats, SignedEntry,
    Terms, Trust, Vow, fact_id,
};
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::{Admission, Directory, Pass};
use crate::error::{CoordError, Result};
use crate::many::fact::{Did, Fact, Order, SignedOrder, What};

const CHAIN: TableDefinition<'_, &str, &[u8]> = TableDefinition::new("chain");
const BLOCKS: TableDefinition<'_, u64, &[u8]> = TableDefinition::new("chain_blocks");
/// A fact's name -> where it is in the chain, and what came of it.
pub(super) const FACTS: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("chain_facts");
/// The accounts of rented room ([`itsanas_ledger::Book`]).
pub(super) const BOOK: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("book");

const HERE: &str = "here";
const VOW: &str = "vow";
const ORDERS: &str = "orders";
const ENTRIES: &str = "entries";
const FOUNDING_DOMAIN: &str = "itsanas v1 coordinators' founding";

/// How long a block says who registered, enrolled or left. After it only the
/// mark of each such fact stays: enough to check the chain, and nothing about
/// anybody. A coordinator away for longer starts again from another's state.
pub const FACTS_KEPT_FOR: u64 = 30 * 86_400;

/// Blocks looked at for that at each new one.
const FORGOTTEN_AT_ONCE: u64 = 64;

/// What a chain was begun with. Its digest is the chain's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Founding {
    pub seats: Seats,
    pub terms: Terms,
    pub at_unix: u64,
    /// Told apart from another begun alike in the same second.
    pub salt: [u8; 16],
}

impl Founding {
    #[must_use]
    pub fn id(&self) -> Hash {
        message_digest(
            FOUNDING_DOMAIN,
            &postcard::to_stdvec(self).unwrap_or_default(),
        )
    }
}

/// Where this coordinator is on the chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub founding: Founding,
    pub id: Hash,
    pub seats: Seats,
    /// The last block applied whole; 0 is the founding.
    pub height: u64,
    pub head: Hash,
    pub at_unix: u64,
    /// Facts applied of the block after it.
    applied: u32,
    /// The number the next order bears.
    pub serial: u64,
    /// What each coordinator last asked for under that number.
    asked: BTreeMap<DeviceId, Order>,
    /// Coordinators that follow the chain and do not vote yet.
    pub awaited: Vec<Seat>,
    pub invite_only: bool,
    /// Those of the founding, but for who the cashier is now.
    pub terms: Terms,
    /// The first block not looked at yet for [`FACTS_KEPT_FOR`].
    kept_from: u64,
}

impl Chain {
    #[must_use]
    pub const fn admission(&self) -> Admission {
        if self.invite_only {
            Admission::ByInvitation
        } else {
            Admission::Open
        }
    }

    /// Every other coordinator to be in touch with, voting or not yet.
    #[must_use]
    pub fn others(&self, me: DeviceId) -> Vec<Seat> {
        let all = self.seats.all().iter().chain(&self.awaited);
        all.filter(|seat| seat.device != me).cloned().collect()
    }
}

/// A fact in a block, or its mark once erased.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Piece {
    Fact(Vec<u8>),
    Erased(Hash),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    header: Header,
    seal: Seal,
    pieces: Vec<Piece>,
}

/// Where a fact is, and why it was refused if it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub height: u64,
    pub index: u32,
    pub refused: Option<String>,
}

pub(super) fn open_tables(txn: &WriteTransaction) -> Result<()> {
    txn.open_table(CHAIN)?;
    txn.open_table(BLOCKS)?;
    txn.open_table(FACTS)?;
    txn.open_table(BOOK)?;
    Ok(())
}

/// The book's rows in a transaction.
struct InTable<'a>(redb::Table<'a, &'static [u8], &'static [u8]>);

fn store(error: impl std::fmt::Display) -> BookError {
    BookError::Store(error.to_string())
}

impl Rows for InTable<'_> {
    fn get(&self, key: &[u8]) -> std::result::Result<Option<Vec<u8>>, BookError> {
        let row = self.0.get(key).map_err(store)?;
        Ok(row.map(|row| row.value().to_vec()))
    }
    fn put(&mut self, key: &[u8], value: &[u8]) -> std::result::Result<(), BookError> {
        self.0.insert(key, value).map_err(store)?;
        Ok(())
    }
    fn remove(&mut self, key: &[u8]) -> std::result::Result<(), BookError> {
        self.0.remove(key).map_err(store)?;
        Ok(())
    }
    fn first(&self, prefix: &[u8]) -> std::result::Result<Option<Vec<u8>>, BookError> {
        first_of(&self.0, prefix)
    }
}

fn first_of(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    prefix: &[u8],
) -> std::result::Result<Option<Vec<u8>>, BookError> {
    let row = table.range(prefix..).map_err(store)?.next();
    let key = row.transpose().map_err(store)?;
    Ok(key
        .map(|(key, _)| key.value().to_vec())
        .filter(|key| key.starts_with(prefix)))
}

/// The same, to read only.
#[derive(Debug)]
pub struct Reading(redb::ReadOnlyTable<&'static [u8], &'static [u8]>);

impl Rows for Reading {
    fn get(&self, key: &[u8]) -> std::result::Result<Option<Vec<u8>>, BookError> {
        let row = self.0.get(key).map_err(store)?;
        Ok(row.map(|row| row.value().to_vec()))
    }
    fn put(&mut self, _: &[u8], _: &[u8]) -> std::result::Result<(), BookError> {
        Err(store("read only"))
    }
    fn remove(&mut self, _: &[u8]) -> std::result::Result<(), BookError> {
        Err(store("read only"))
    }
    fn first(&self, prefix: &[u8]) -> std::result::Result<Option<Vec<u8>>, BookError> {
        first_of(&self.0, prefix)
    }
}

/// What a fact came to: applied, or refused and why. A store that fails is
/// neither, and nothing may be concluded from it.
fn settled(done: Result<Did>) -> Result<Option<String>> {
    match done {
        Ok(_) => Ok(None),
        Err(
            error @ (CoordError::Database(_)
            | CoordError::Encoding(_)
            | CoordError::Io(_)
            | CoordError::Wire(_)
            | CoordError::Ledger(BookError::Store(_))),
        ) => Err(error),
        Err(refused) => Ok(Some(refused.to_string())),
    }
}

impl Directory {
    /// Where this coordinator is on its chain, if it keeps one.
    pub fn chain(&self) -> Result<Option<Chain>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CHAIN)?;
        Ok(match table.get(HERE)? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// Begin a chain from what this directory holds now.
    pub fn found(&self, founding: Founding, invite_only: bool, me: DeviceId) -> Result<Chain> {
        if self.chain()?.is_some() {
            return Err(CoordError::Rejected(
                "this coordinator already keeps a chain",
            ));
        }
        let id = founding.id();
        let chain = Chain {
            id,
            seats: founding.seats.clone(),
            height: 0,
            head: id,
            at_unix: founding.at_unix,
            applied: 0,
            serial: 0,
            asked: BTreeMap::new(),
            awaited: Vec::new(),
            invite_only,
            kept_from: 1,
            terms: founding.terms.clone(),
            founding,
        };
        let txn = self.db.begin_write()?;
        put_chain(&txn, &chain)?;
        super::feed::begin(&txn, me)?;
        super::feed::mark_all(&txn)?;
        txn.commit()?;
        Ok(chain)
    }

    /// What this seat may not forget of the block being agreed on.
    pub(crate) fn vow(&self) -> Result<Option<Vow>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CHAIN)?;
        Ok(match table.get(VOW)? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// On disk before it returns: only then may it be said.
    pub(crate) fn keep_vow(&self, vow: &Vow) -> Result<()> {
        let txn = self.db.begin_write()?;
        txn.open_table(CHAIN)?
            .insert(VOW, postcard::to_stdvec(vow)?.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    /// What came of a fact, once it is in a block.
    pub fn outcome(&self, fact: &Hash) -> Result<Option<Outcome>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(FACTS)?;
        Ok(match table.get(fact.as_slice())? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// Finish the block a crash interrupted, if one did.
    pub(crate) fn finish_block(&self) -> Result<()> {
        if let Some(chain) = self.chain()?
            && let Some(kept) = self.kept(chain.height + 1)?
        {
            self.apply_from(chain, &kept, usize::MAX)?;
        }
        Ok(())
    }

    /// Take a sealed block as the next one, and apply it.
    pub(crate) fn seal(&self, block: &Block, seal: &Seal) -> Result<Chain> {
        let chain = self.chain()?.ok_or(NO_CHAIN)?;
        block.check()?;
        let header = &block.header;
        if (header.chain, header.height, header.previous)
            != (chain.id, chain.height + 1, chain.head)
            || header.at_unix < chain.at_unix
        {
            return Err(CoordError::Rejected(
                "not the block after the last one here",
            ));
        }
        seal.check(&chain.seats, header)?;
        let kept = Kept {
            header: header.clone(),
            seal: seal.clone(),
            pieces: block.facts.iter().cloned().map(Piece::Fact).collect(),
        };
        let txn = Pass::Block.open(&self.db)?;
        txn.open_table(BLOCKS)?
            .insert(header.height, postcard::to_stdvec(&kept)?.as_slice())?;
        txn.commit()?;
        self.apply_from(chain, &kept, usize::MAX)
    }

    /// Apply what is left of a block, or no more than `most` of its facts, as
    /// if stopped there.
    fn apply_from(&self, mut chain: Chain, kept: &Kept, most: usize) -> Result<Chain> {
        let at = kept.header.at_unix;
        let from = chain.applied;
        for (index, piece) in (0u32..).zip(&kept.pieces).skip(from as usize) {
            if index as usize >= most {
                return Ok(chain);
            }
            let Piece::Fact(bytes) = piece else {
                return Err(CoordError::Rejected("a block whose facts are gone"));
            };
            let fact = Fact::decode(bytes).ok_or(CoordError::Rejected("not a fact"))?;
            // The members' tables first, each on its own; then, together,
            // what the chain keeps itself and how far it is.
            let mut refused = match &fact {
                Fact::Book(_) | Fact::Order(_) => None,
                fact => settled(self.apply_in(&chain, fact, (at, Pass::Block)))?,
            };
            if let Fact::Order(signed) = &fact {
                refused = settled(self.obey(&mut chain, signed, at))?;
            }
            chain.applied = index + 1;
            let txn = match &fact {
                Fact::Book(entry) => {
                    let (txn, why) = self.book_in(&chain, entry, at)?;
                    refused = why;
                    txn
                }
                _ => Pass::Block.open(&self.db)?,
            };
            let outcome = Outcome {
                height: kept.header.height,
                index,
                refused,
            };
            txn.open_table(FACTS)?.insert(
                fact_id(bytes).as_slice(),
                postcard::to_stdvec(&outcome)?.as_slice(),
            )?;
            put_chain(&txn, &chain)?;
            txn.commit()?;
        }
        chain.height = kept.header.height;
        chain.head = kept.header.id();
        chain.at_unix = at;
        chain.applied = 0;
        let txn = self.db.begin_write()?;
        forget_facts(&txn, &mut chain)?;
        put_chain(&txn, &chain)?;
        txn.open_table(CHAIN)?.remove(VOW)?;
        txn.commit()?;
        Ok(chain)
    }

    /// Apply a fact of the members' tables, if the book lets it be: an account
    /// that others rent from, or that has tokens, does not disappear.
    pub(crate) fn apply_in(&self, chain: &Chain, fact: &Fact, when: (u64, Pass)) -> Result<Did> {
        if let Fact::Delete(signed) = fact {
            let wallet = self.book(chain)?.wallet(signed.deletion.user)?;
            let open = [&wallet.leases, &wallet.wants, &wallet.bids, &wallet.offers];
            if open.iter().any(|some| !some.is_empty()) {
                return Err(CoordError::Rejected(
                    "end what you rent and let first, and withdraw what you offer and ask for",
                ));
            }
            if wallet.leaving > 0 || wallet.free >= chain.terms.least_payout {
                return Err(CoordError::Rejected(
                    "there are tokens on this account: have them paid out first",
                ));
            }
        }
        fact.apply(self, chain.admission(), when)
    }

    /// An entry applied in a transaction still open, or one that holds
    /// nothing of it and why.
    fn book_in(
        &self,
        chain: &Chain,
        entry: &SignedEntry,
        at: u64,
    ) -> Result<(WriteTransaction, Option<String>)> {
        let txn = Pass::Block.open(&self.db)?;
        let done = match self.may_book(chain, entry) {
            Ok(()) => {
                let mut book = Book {
                    chain: chain.id,
                    terms: &chain.terms,
                    rows: InTable(txn.open_table(BOOK)?),
                };
                book.apply(entry, at).map_err(CoordError::from)
            }
            Err(refused) => Err(refused),
        };
        match settled(done.map(|()| Did::Changed))? {
            None => Ok((txn, None)),
            refused => {
                txn.abort()?;
                Ok((Pass::Block.open(&self.db)?, refused))
            }
        }
    }

    /// Whether `entry` is by a member in good standing, about a machine of
    /// theirs: what the book itself does not know.
    fn may_book(&self, chain: &Chain, entry: &SignedEntry) -> Result<()> {
        let itsanas_ledger::By::Member(user) = entry.by else {
            return self.are_in_good_standing(&self.sides(chain, &entry.entry)?);
        };
        if self.account_of(user)?.is_none() {
            return Err(CoordError::NoSuchAccount(user.short()));
        }
        // It may settle, end and be paid what it has; it begins nothing new.
        let begins = matches!(
            entry.entry,
            Entry::Offer { .. } | Entry::Take { .. } | Entry::Want { .. } | Entry::Bid { .. }
        );
        if begins && self.is_suspended(user)? {
            return Err(CoordError::Suspended);
        }
        if let Entry::Offer { device, .. } = &entry.entry {
            let own = self
                .claim_for(*device)?
                .is_some_and(|claim| claim.claim.owner == user && !claim.claim.revoked);
            if !own {
                return Err(CoordError::Rejected("that machine is not one of yours"));
            }
        }
        // Nor does anything begin or go on with somebody cut off, or gone.
        self.are_in_good_standing(&self.sides(chain, &entry.entry)?)
    }

    /// Who `entry` begins something with, or has go on.
    fn sides(&self, chain: &Chain, entry: &Entry) -> Result<Vec<itsanas_crypto::UserId>> {
        let book = self.book(chain)?;
        let mut out = Vec::new();
        match entry {
            Entry::Take { offers, .. } => {
                let most = usize::from(itsanas_ledger::book::MAX_COPIES);
                for offer in offers.iter().take(most) {
                    out.extend(book.offer(offer)?.map(|offered| offered.host));
                }
            }
            Entry::Extend { lease, .. } => {
                let lease = book.lease(lease)?;
                out.extend(lease.into_iter().flat_map(|it| [it.host, it.buyer]));
            }
            Entry::Replace { lease, offer } => {
                out.extend(book.lease(lease)?.map(|lease| lease.buyer));
                out.extend(book.offer(offer)?.map(|offered| offered.host));
            }
            _ => {}
        }
        Ok(out)
    }

    fn are_in_good_standing(&self, users: &[itsanas_crypto::UserId]) -> Result<()> {
        for user in users {
            if self.account_of(*user)?.is_none() || self.is_suspended(*user)? {
                return Err(CoordError::Rejected(
                    "one side of that lease is suspended, or has no account any more",
                ));
            }
        }
        Ok(())
    }

    /// Whether a machine that bids is where the room is wanted, seen nowhere
    /// else, and was found there as much as is wanted. Asked where the
    /// bid is made and not again in a block: where a machine is travels beside
    /// the ledger, so coordinators may not know the same at the same block.
    fn is_as_wanted(&self, chain: &Chain, entry: &SignedEntry, now: u64) -> Result<()> {
        let Entry::Bid {
            want,
            offer,
            instead,
            ..
        } = &entry.entry
        else {
            return Ok(());
        };
        let book = self.book(chain)?;
        let (Some(want), Some(offered)) = (book.want(want)?, book.offer(offer)?) else {
            return Ok(());
        };
        // As seen from here: what a machine says would let it bar another.
        let network = self.seen_network(offered.device)?;
        let country = |device| -> Result<Option<Country>> {
            Ok(self
                .place_of(device)?
                .and_then(|signed| signed.place.country))
        };
        // The bid it takes the place of, which it may name, bars nothing:
        // whoever came first in each country would keep everybody there from
        // asking less.
        let replaced = want.replaced(offered.host, *instead);
        let stay = want.best.iter().enumerate();
        for (_, best) in stay.filter(|(at, _)| Some(*at) != replaced) {
            let its_own = country(best.device)?;
            if want.fit.apart && (its_own.is_none() || its_own == country(offered.device)?) {
                return Err(CoordError::Rejected(
                    "copies are wanted in as many countries, and one is already bid for there",
                ));
            }
            if network.is_some() && self.seen_network(best.device)? == network {
                return Err(CoordError::Rejected(
                    "another machine behind the same address already bids for that: copies are kept apart",
                ));
            }
        }
        if want.fit.least_there > 0 {
            let measure = self.fresh_measure_of(offered.device, now)?;
            if measure.lower_bound().unwrap_or(0) < want.fit.least_there {
                return Err(CoordError::Rejected(
                    "that machine was not found there as much as is wanted, or not looked for long enough yet",
                ));
            }
        }
        if !want.fit.countries.is_empty() {
            let within = |country| want.fit.countries.contains(&country);
            let said = country(offered.device)?;
            let seen = self.seen_in(offered.device)?;
            if !said.is_some_and(within) || !seen.is_none_or(within) {
                return Err(CoordError::Rejected(
                    "that machine is in none of the countries wanted",
                ));
            }
        }
        Ok(())
    }

    /// Whether the book would take `entry` now; nothing is kept.
    pub(crate) fn would_book(&self, chain: &Chain, entry: &SignedEntry, now: u64) -> Result<()> {
        entry.verify(&chain.id)?;
        self.may_book(chain, entry)?;
        self.is_as_wanted(chain, entry, now)?;
        let txn = Pass::Try.open(&self.db)?;
        let done = Book {
            chain: chain.id,
            terms: &chain.terms,
            rows: InTable(txn.open_table(BOOK)?),
        }
        .apply(entry, now);
        Pass::Try.close(txn)?;
        Ok(done?)
    }

    /// One coordinator's word on an order. Under one operator it is enough;
    /// between several, as many as seal a block have to ask for the same.
    fn obey(&self, chain: &mut Chain, signed: &SignedOrder, at: u64) -> Result<Did> {
        if !chain.seats.holds(signed.by) {
            return Err(CoordError::Rejected("an order by no coordinator"));
        }
        if signed.order.serial != chain.serial {
            return Err(CoordError::Rejected(OUT_OF_TURN));
        }
        chain.asked.insert(signed.by, signed.order.clone());
        let same = chain.asked.values().filter(|held| **held == signed.order);
        if chain.seats.trust() == Trust::SeveralOperators && same.count() < chain.seats.quorum() {
            return Ok(Did::Changed);
        }
        chain.asked.clear();
        chain.serial += 1;
        match &signed.order.what {
            What::Suspend(user) => self.suspend_as(*user, (at, Pass::Block)).map(Did::from),
            What::Unsuspend(user) => self.unsuspend_as(*user, Pass::Block).map(Did::from),
            What::Await(seat) => {
                if chain.seats.holds(seat.device) {
                    return Err(CoordError::Rejected("this coordinator votes already"));
                }
                chain.awaited.retain(|held| held.device != seat.device);
                chain.awaited.push(seat.clone());
                Ok(Did::Changed)
            }
            What::Seats(list) => {
                let seats = Seats::new(list.clone(), chain.seats.trust())?;
                if !seats.holds(chain.terms.cashier) {
                    return Err(CoordError::Rejected(
                        "the cashier stays: move the till first",
                    ));
                }
                chain.seats = seats;
                let seats = &chain.seats;
                chain.awaited.retain(|held| !seats.holds(held.device));
                Ok(Did::Changed)
            }
            What::Dismiss(device) => {
                let before = chain.awaited.len();
                chain.awaited.retain(|held| held.device != *device);
                if chain.awaited.len() == before {
                    return Err(CoordError::Rejected("no such coordinator follows"));
                }
                Ok(Did::Changed)
            }
            What::InviteOnly(only) => {
                chain.invite_only = *only;
                Ok(Did::Changed)
            }
            What::Cashier(device) => {
                if !chain.seats.holds(*device) {
                    return Err(CoordError::Rejected("the cashier is one that votes"));
                }
                chain.terms.cashier = *device;
                Ok(Did::Changed)
            }
        }
    }

    /// Ask, at the next start, for something to be ordered.
    pub fn file_order(&self, what: What) -> Result<()> {
        if self.chain()?.is_none() {
            return Err(NO_CHAIN);
        }
        let mut orders = self.filed_orders()?;
        orders.push(what);
        self.keep_orders(&orders)
    }

    /// Have the cashier say something at the next start: a rate, a tariff.
    pub fn file_entry(&self, entry: Entry) -> Result<()> {
        if self.chain()?.is_none() {
            return Err(NO_CHAIN);
        }
        let mut entries = self.filed_entries()?;
        entries.push(entry);
        self.keep_entries(&entries)
    }

    pub(crate) fn filed_entries(&self) -> Result<Vec<Entry>> {
        self.filed(ENTRIES)
    }

    pub(crate) fn keep_entries(&self, entries: &[Entry]) -> Result<()> {
        self.keep(ENTRIES, entries)
    }

    pub(crate) fn filed_orders(&self) -> Result<Vec<What>> {
        self.filed(ORDERS)
    }

    pub(crate) fn keep_orders(&self, orders: &[What]) -> Result<()> {
        self.keep(ORDERS, orders)
    }

    fn filed<T: serde::de::DeserializeOwned>(&self, under: &str) -> Result<Vec<T>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CHAIN)?;
        Ok(match table.get(under)? {
            Some(row) => postcard::from_bytes(row.value())?,
            None => Vec::new(),
        })
    }

    fn keep<T: Serialize>(&self, under: &str, what: &[T]) -> Result<()> {
        let txn = self.db.begin_write()?;
        txn.open_table(CHAIN)?
            .insert(under, postcard::to_stdvec(what)?.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    fn kept(&self, height: u64) -> Result<Option<Kept>> {
        let txn = self.db.begin_read()?;
        let blocks = txn.open_table(BLOCKS)?;
        Ok(match blocks.get(height)? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// The block at `height`, whole, or `None` when it is not here or some of
    /// its facts are erased.
    pub(crate) fn block(&self, height: u64) -> Result<Option<(Block, Seal)>> {
        let Some(kept) = self.kept(height)? else {
            return Ok(None);
        };
        let mut facts = Vec::with_capacity(kept.pieces.len());
        for piece in kept.pieces {
            match piece {
                Piece::Fact(bytes) => facts.push(bytes),
                Piece::Erased(_) => return Ok(None),
            }
        }
        let block = Block {
            header: kept.header,
            facts,
        };
        Ok(Some((block, kept.seal)))
    }

    /// The book as it is now.
    pub fn book<'a>(&self, chain: &'a Chain) -> Result<Book<'a, Reading>> {
        let txn = self.db.begin_read()?;
        Ok(Book {
            chain: chain.id,
            terms: &chain.terms,
            rows: Reading(txn.open_table(BOOK)?),
        })
    }

    /// The rows of the book whose key begins with `prefix`, at most `most`,
    /// from `from`.
    pub(crate) fn book_rows(
        &self,
        (prefix, from): (&[u8], &[u8]),
        most: usize,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(BOOK)?;
        let mut out = Vec::new();
        for row in table.range(from..)?.take(most) {
            let (key, value) = row?;
            if !key.value().starts_with(prefix) {
                break;
            }
            out.push((key.value().to_vec(), value.value().to_vec()));
        }
        Ok(out)
    }
}

/// Why an order numbered before another went through is refused.
pub(crate) const OUT_OF_TURN: &str = "an order out of its turn";

pub(crate) const NO_CHAIN: CoordError =
    CoordError::Rejected("this coordinator keeps no ledger with others");

fn put_chain(txn: &WriteTransaction, chain: &Chain) -> Result<()> {
    txn.open_table(CHAIN)?
        .insert(HERE, postcard::to_stdvec(chain)?.as_slice())?;
    Ok(())
}

/// Start again from `chain`, another coordinator's place on it.
pub(super) fn restart(txn: &WriteTransaction, chain: &Chain) -> Result<()> {
    txn.delete_table(BLOCKS)?;
    txn.open_table(BLOCKS)?;
    txn.open_table(CHAIN)?.remove(VOW)?;
    let mut chain = chain.clone();
    chain.kept_from = chain.height + 1;
    put_chain(txn, &chain)
}

/// Erase, in blocks past [`FACTS_KEPT_FOR`], the facts that are about members.
/// Which ones is the same for every coordinator: it goes by the blocks' times.
fn forget_facts(txn: &WriteTransaction, chain: &mut Chain) -> Result<()> {
    let mut blocks = txn.open_table(BLOCKS)?;
    let mut facts = txn.open_table(FACTS)?;
    let until = (chain.kept_from + FORGOTTEN_AT_ONCE).min(chain.height);
    while chain.kept_from < until {
        let height = chain.kept_from;
        let kept: Option<Kept> = match blocks.get(height)? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        };
        if let Some(mut kept) = kept {
            if kept.header.at_unix.saturating_add(FACTS_KEPT_FOR) > chain.at_unix {
                break;
            }
            for piece in &mut kept.pieces {
                if let Piece::Fact(bytes) = piece
                    && !Fact::decode(bytes).is_some_and(|fact| fact.is_kept())
                {
                    let mark = fact_id(bytes);
                    facts.remove(mark.as_slice())?;
                    *piece = Piece::Erased(mark);
                }
            }
            blocks.insert(height, postcard::to_stdvec(&kept)?.as_slice())?;
        }
        chain.kept_from += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
