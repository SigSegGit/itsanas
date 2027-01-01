//! What only the latest word of matters for, passed between coordinators.
//!
//! Where a device answers, a sealed blob, a bound address, a declared level:
//! nobody disputes the order of these, so they do not go through the chain
//! ([`super::chain`]), which would have to agree on every heartbeat. Each
//! change is stamped with a time and the coordinator that took it, in the
//! same transaction as the change; the others ask for what changed since they
//! last asked, and the greater stamp stays.
//!
//! A directory that keeps no chain marks nothing.

use std::time::{SystemTime, UNIX_EPOCH};

use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::Trust;
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::email::{self, Kept};
use super::places::SEEN_IN;
use super::{
    AVAILABILITY, AvailabilityRecord, BY_ID, CLAIMS, DEPARTURES, DepartureRecord, Directory,
    ESCROW, PRESENCE, SUSPENDED, held, measure,
};
use crate::claim::{SignedClaim, SignedPresence};
use crate::error::{CoordError, Result};

const FEED: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("feed");
const FEED_ORDER: TableDefinition<'_, u64, &[u8]> = TableDefinition::new("feed_order");
const FEED_META: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("feed_meta");

const ME: &[u8] = b"me";
const EPOCH: &[u8] = b"epoch";
const NEXT: &[u8] = b"next";

/// Skipped at each start: heartbeats are written without waiting for the
/// disk, so a power cut may take back numbers another coordinator has read.
const LEAP: u64 = 1 << 20;

/// Rows, and bytes, in one page.
/// How far ahead another coordinator's clock may be.
const CLOCKS_WITHIN_MS: u64 = 120_000;

const PAGE_ROWS: usize = 2_000;
const PAGE_BYTES: usize = 1 << 20;

/// What a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Kind {
    Presence,
    Departure,
    Escrow,
    Email,
    Recovery,
    Declared,
    Probes,
    Seen,
    /// Keyed by a host, a buyer and a coordinator, hashed.
    Held,
}

impl Kind {
    const ALL: [Self; 9] = [
        Self::Presence,
        Self::Departure,
        Self::Escrow,
        Self::Email,
        Self::Recovery,
        Self::Declared,
        Self::Probes,
        Self::Seen,
        Self::Held,
    ];

    const fn code(self) -> u8 {
        self as u8
    }

    fn of(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    /// Whether the device itself signed it, so that another operator's
    /// coordinator cannot make it up.
    const fn signed(self) -> bool {
        matches!(self, Self::Presence | Self::Departure)
    }
}

/// When a row was last written, and where. The greater one stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Stamp {
    ms: u64,
    seat: DeviceId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    kind: Kind,
    key: [u8; 32],
    stamp: Stamp,
    /// `None`: taken away.
    value: Option<Vec<u8>>,
}

/// How far somebody has read a coordinator's feed. The epoch is that feed's:
/// another one means it began again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    epoch: u64,
    seq: u64,
}

/// What changed after a [`Cursor`], and the cursor after it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    rows: Vec<Row>,
    pub(crate) upto: Cursor,
}

impl Page {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

pub(super) fn open_tables(txn: &WriteTransaction) -> Result<()> {
    txn.open_table(FEED)?;
    txn.open_table(FEED_ORDER)?;
    let mut meta = txn.open_table(FEED_META)?;
    let next = number(&meta, NEXT)?;
    if next > 0 {
        meta.insert(NEXT, next.saturating_add(LEAP).to_le_bytes().as_slice())?;
    }
    Ok(())
}

fn number(meta: &impl ReadableTable<&'static [u8], &'static [u8]>, key: &[u8]) -> Result<u64> {
    Ok(meta
        .get(key)?
        .and_then(|row| row.value().try_into().ok())
        .map_or(0, u64::from_le_bytes))
}

fn row_key(kind: Kind, key: &[u8; 32]) -> [u8; 33] {
    let mut out = [0; 33];
    out[0] = kind.code();
    out[1..].copy_from_slice(key);
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Note, in the transaction that changes it, that a row changed here.
pub(super) fn mark(txn: &WriteTransaction, kind: Kind, key: &[u8; 32]) -> Result<()> {
    let me = match txn.open_table(FEED_META)?.get(ME)? {
        Some(row) => row.value().try_into().ok().map(DeviceId::from_bytes),
        None => None,
    };
    let Some(seat) = me else {
        return Ok(());
    };
    let after = stamp_of(txn, kind, key)?.map_or(0, |held| held.ms.saturating_add(1));
    let ms = now_ms().max(after);
    stamp(txn, kind, key, Stamp { ms, seat })
}

fn stamp_of(txn: &WriteTransaction, kind: Kind, key: &[u8; 32]) -> Result<Option<Stamp>> {
    let feed = txn.open_table(FEED)?;
    Ok(match feed.get(row_key(kind, key).as_slice())? {
        Some(row) => Some(postcard::from_bytes::<(Stamp, u64)>(row.value())?.0),
        None => None,
    })
}

fn stamp(txn: &WriteTransaction, kind: Kind, key: &[u8; 32], stamp: Stamp) -> Result<()> {
    let mut feed = txn.open_table(FEED)?;
    let mut order = txn.open_table(FEED_ORDER)?;
    let mut meta = txn.open_table(FEED_META)?;
    let seq = number(&meta, NEXT)?.max(1);
    let key = row_key(kind, key);
    if let Some(old) = feed.insert(
        key.as_slice(),
        postcard::to_stdvec(&(stamp, seq))?.as_slice(),
    )? {
        order.remove(postcard::from_bytes::<(Stamp, u64)>(old.value())?.1)?;
    }
    order.insert(seq, key.as_slice())?;
    meta.insert(NEXT, (seq + 1).to_le_bytes().as_slice())?;
    Ok(())
}

/// Begin a feed: this coordinator's own, with nothing in it yet.
pub(super) fn begin(txn: &WriteTransaction, me: DeviceId) -> Result<()> {
    txn.delete_table(FEED)?;
    txn.delete_table(FEED_ORDER)?;
    txn.delete_table(FEED_META)?;
    txn.open_table(FEED)?;
    txn.open_table(FEED_ORDER)?;
    let mut epoch = [0; 8];
    getrandom::fill(&mut epoch).map_err(|_| CoordError::Rejected("no randomness"))?;
    let mut meta = txn.open_table(FEED_META)?;
    meta.insert(ME, me.as_bytes().as_slice())?;
    meta.insert(EPOCH, epoch.as_slice())?;
    meta.insert(NEXT, 1u64.to_le_bytes().as_slice())?;
    Ok(())
}

/// Mark everything this directory already holds.
pub(super) fn mark_all(txn: &WriteTransaction) -> Result<()> {
    let mut found: Vec<(Kind, [u8; 32])> = Vec::new();
    for (kind, table) in [
        (Kind::Presence, PRESENCE),
        (Kind::Departure, DEPARTURES),
        (Kind::Escrow, ESCROW),
        (Kind::Email, email::EMAILS),
        (Kind::Declared, measure::DECLARED),
        (Kind::Probes, measure::PROBED),
        (Kind::Seen, SEEN_IN),
        (Kind::Held, held::HELD),
    ] {
        for row in txn.open_table(table)?.iter()? {
            if let Ok(key) = row?.0.value().try_into() {
                found.push((kind, key));
            }
        }
    }
    for (kind, key) in found {
        mark(txn, kind, &key)?;
    }
    Ok(())
}

impl Directory {
    /// How far this coordinator has read `seat`'s feed.
    pub(crate) fn cursor(&self, seat: DeviceId) -> Result<Cursor> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(FEED_META)?;
        Ok(match meta.get(seat.as_bytes().as_slice())? {
            Some(row) => postcard::from_bytes(row.value())?,
            None => Cursor::default(),
        })
    }

    /// What changed here after `cursor`.
    pub(crate) fn feed_after(&self, cursor: Cursor, trust: Trust) -> Result<Page> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(FEED_META)?;
        let epoch = number(&meta, EPOCH)?;
        let after = if cursor.epoch == epoch { cursor.seq } else { 0 };
        let mut page = Page {
            rows: Vec::new(),
            upto: Cursor { epoch, seq: after },
        };
        let feed = txn.open_table(FEED)?;
        let mut bytes = 0;
        for row in txn.open_table(FEED_ORDER)?.range(after + 1..)? {
            let (seq, key) = row?;
            page.upto.seq = seq.value();
            let key = key.value();
            let (Some(kind), Ok(id)) = (Kind::of(key[0]), <[u8; 32]>::try_from(&key[1..])) else {
                continue;
            };
            if trust == Trust::SeveralOperators && !kind.signed() {
                continue;
            }
            let Some(held) = feed.get(key)? else {
                continue;
            };
            let (stamp, _) = postcard::from_bytes::<(Stamp, u64)>(held.value())?;
            let value = self.feed_value(&txn, kind, &id)?;
            bytes += 128 + value.as_ref().map_or(0, Vec::len);
            page.rows.push(Row {
                kind,
                key: id,
                stamp,
                value,
            });
            if page.rows.len() >= PAGE_ROWS || bytes >= PAGE_BYTES {
                break;
            }
        }
        Ok(page)
    }

    fn feed_value(
        &self,
        txn: &redb::ReadTransaction,
        kind: Kind,
        key: &[u8; 32],
    ) -> Result<Option<Vec<u8>>> {
        let plain = |table| -> Result<Option<Vec<u8>>> {
            let table = txn.open_table::<&[u8], &[u8]>(table)?;
            let row = table.get(key.as_slice())?;
            Ok(row.map(|row| row.value().to_vec()))
        };
        Ok(match kind {
            Kind::Presence => match (plain(PRESENCE)?, plain(AVAILABILITY)?) {
                (Some(signed), Some(record)) => {
                    let signed: SignedPresence = postcard::from_bytes(&signed)?;
                    let record: AvailabilityRecord = postcard::from_bytes(&record)?;
                    Some(postcard::to_stdvec(&(signed, record.last_seen_unix))?)
                }
                _ => None,
            },
            Kind::Escrow => {
                let enabled = self
                    .account_of(UserId::from_bytes(*key))?
                    .is_some_and(|account| account.escrow_enabled);
                Some(postcard::to_stdvec(&(enabled, plain(ESCROW)?))?)
            }
            Kind::Departure => plain(DEPARTURES)?,
            Kind::Email => plain(email::EMAILS)?,
            Kind::Recovery => plain(email::RECOVERY_CODES)?,
            Kind::Declared => plain(measure::DECLARED)?,
            Kind::Probes => plain(measure::PROBED)?,
            Kind::Seen => plain(SEEN_IN)?,
            Kind::Held => plain(held::HELD)?,
        })
    }

    /// Take a page of `seat`'s feed: what is newer than here stays.
    pub(crate) fn take_page(&self, seat: DeviceId, page: &Page, trust: Trust) -> Result<()> {
        let mut txn = self.db.begin_write()?;
        // Read again from the same place if it is lost.
        txn.set_durability(redb::Durability::None);
        for row in &page.rows {
            // That a machine is nowhere is signed by nobody.
            if trust == Trust::SeveralOperators && (!row.kind.signed() || row.value.is_none()) {
                continue;
            }
            // One from far ahead would never be written over again.
            let ms = row.stamp.ms.min(now_ms().saturating_add(CLOCKS_WITHIN_MS));
            let new = Stamp { ms, ..row.stamp };
            // Nor does one written here while this clock was ahead keep out
            // what the others say since it was put right.
            let sound = now_ms().saturating_add(CLOCKS_WITHIN_MS);
            let held = stamp_of(&txn, row.kind, &row.key)?;
            if held.is_some_and(|held| held.ms <= sound && held >= new) {
                continue;
            }
            if take_row(&txn, row, trust)? {
                stamp(&txn, row.kind, &row.key, new)?;
            }
        }
        txn.open_table(FEED_META)?.insert(
            seat.as_bytes().as_slice(),
            postcard::to_stdvec(&page.upto)?.as_slice(),
        )?;
        txn.commit()?;
        Ok(())
    }
}

/// Whether the row was about somebody here, and is written.
fn take_row(txn: &WriteTransaction, row: &Row, trust: Trust) -> Result<bool> {
    let known = match row.kind {
        Kind::Presence | Kind::Departure | Kind::Declared | Kind::Probes | Kind::Seen => {
            live_owner(txn, &row.key)?.is_some()
        }
        // Its key is a name of all three: what goes is known by it alone.
        Kind::Held => match row.value.as_deref() {
            Some(value) => match held::sent(&row.key, value) {
                Some(sent) => live_owner(txn, sent.agreed.held().device.as_bytes())?.is_some(),
                None => false,
            },
            None => true,
        },
        Kind::Escrow | Kind::Email | Kind::Recovery => {
            txn.open_table(BY_ID)?.get(row.key.as_slice())?.is_some()
        }
    };
    if !known {
        return Ok(false);
    }
    let key = row.key.as_slice();
    let plain = |table| -> Result<()> {
        let mut table = txn.open_table::<&[u8], &[u8]>(table)?;
        match &row.value {
            Some(value) => table.insert(key, value.as_slice())?,
            None => table.remove(key)?,
        };
        Ok(())
    };
    match row.kind {
        Kind::Presence => return take_presence(txn, row, trust),
        Kind::Departure => {
            let Some(record) = read::<DepartureRecord>(row) else {
                return Ok(false);
            };
            // Signed long ago perhaps: only its signature counts.
            if record.notice.departure.device.as_bytes() != &row.key
                || record.notice.verify(u64::MAX).is_err()
            {
                return Ok(false);
            }
            plain(DEPARTURES)?;
        }
        Kind::Escrow => {
            let Some((enabled, blob)) = read::<(bool, Option<Vec<u8>>)>(row) else {
                return Ok(false);
            };
            super::accounts::set_escrow_flag(txn, UserId::from_bytes(row.key), enabled)?;
            let mut escrow = txn.open_table(ESCROW)?;
            match blob {
                Some(blob) => escrow.insert(key, blob.as_slice())?,
                None => escrow.remove(key)?,
            };
        }
        Kind::Email => {
            let kept = row.value.as_deref().and_then(|row| Kept::read(row).ok());
            if row.value.is_some() && kept.is_none() {
                return Ok(false);
            }
            email::replace(txn, UserId::from_bytes(row.key), kept.as_ref())?;
        }
        Kind::Recovery => plain(email::RECOVERY_CODES)?,
        Kind::Declared => plain(measure::DECLARED)?,
        Kind::Probes => plain(measure::PROBED)?,
        Kind::Seen => plain(SEEN_IN)?,
        Kind::Held => plain(held::HELD)?,
    }
    Ok(true)
}

fn read<T: for<'de> Deserialize<'de>>(row: &Row) -> Option<T> {
    postcard::from_bytes(row.value.as_deref()?).ok()
}

/// The account of a device enrolled and not withdrawn, unless suspended.
fn live_owner(txn: &WriteTransaction, device: &[u8; 32]) -> Result<Option<UserId>> {
    let claims = txn.open_table(CLAIMS)?;
    let Some(row) = claims.get(device.as_slice())? else {
        return Ok(None);
    };
    let claim: SignedClaim = postcard::from_bytes(row.value())?;
    let owner = claim.claim.owner;
    let suspended = txn
        .open_table(SUSPENDED)?
        .get(owner.as_bytes().as_slice())?
        .is_some();
    Ok((!claim.claim.revoked && !suspended).then_some(owner))
}

fn take_presence(txn: &WriteTransaction, row: &Row, trust: Trust) -> Result<bool> {
    let mut presence = txn.open_table(PRESENCE)?;
    let mut availability = txn.open_table(AVAILABILITY)?;
    let key = row.key.as_slice();
    if row.value.is_none() {
        presence.remove(key)?;
        availability.remove(key)?;
        return Ok(true);
    }
    let Some((signed, seen)) = read::<(SignedPresence, u64)>(row) else {
        return Ok(false);
    };
    if signed.presence.device.as_bytes() != &row.key || signed.verify_origin().is_err() {
        return Ok(false);
    }
    // Whoever hands it over says when it was heard; only the machine says when
    // it wrote it, so an old one of its own cannot be brought back.
    let older = match presence.get(key)? {
        Some(row) => {
            let held: SignedPresence = postcard::from_bytes(row.value())?;
            held.presence.at_unix > signed.presence.at_unix
        }
        None => false,
    };
    if older && trust == Trust::SeveralOperators {
        return Ok(false);
    }
    let seen = seen.min(now_ms() / 1000);
    let held = match availability.get(key)? {
        Some(row) => Some(postcard::from_bytes::<AvailabilityRecord>(row.value())?),
        None => None,
    };
    let record = AvailabilityRecord {
        last_seen_unix: held.map_or(seen, |held| held.last_seen_unix.max(seen)),
        ..held.unwrap_or(AvailabilityRecord {
            per_mille: crate::accounting::AVAILABILITY_FLOOR_PER_MILLE,
            last_tick_unix: seen,
            last_seen_unix: seen,
        })
    };
    presence.insert(key, postcard::to_stdvec(&signed)?.as_slice())?;
    availability.insert(key, postcard::to_stdvec(&record)?.as_slice())?;
    Ok(true)
}

#[cfg(test)]
mod tests;
