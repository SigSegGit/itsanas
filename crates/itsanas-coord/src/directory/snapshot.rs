//! Everything the chain made, in one piece: what a coordinator that joins
//! starts from, instead of every block since the founding.

use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::Trust;
use redb::{ReadableTable, ReadableTableMetadata, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::chain::{BOOK, Chain, FACTS, NO_CHAIN, restart};
use super::places::{PLACES, SEEN_IN};
use super::{
    ACCOUNTS, AVAILABILITY, BY_ID, CLAIMS, CLAIMS_BY_OWNER, DECOY_KEY, DELETED, DELETED_DEVICES,
    DEPARTURES, Directory, ESCROW, INVITATIONS, INVITED, PRESENCE, RETIRED, SECRETS, SUSPENDED,
    email, feed, measure,
};
use crate::Account;
use crate::claim::SignedClaim;
use crate::error::{CoordError, Result};

type Rows = Vec<(Vec<u8>, Vec<u8>)>;
type Plain = TableDefinition<'static, &'static [u8], &'static [u8]>;

/// The tables whose rows are bytes to bytes. The order is the format.
const PLAIN: [Plain; 7] = [CLAIMS, INVITATIONS, INVITED, DELETED, PLACES, FACTS, BOOK];

#[derive(Debug, Serialize, Deserialize)]
struct Snapshot {
    chain: Chain,
    accounts: Vec<(String, Vec<u8>)>,
    by_id: Vec<(Vec<u8>, String)>,
    by_owner: Vec<Vec<u8>>,
    retired: Vec<(String, u64)>,
    deleted_devices: Vec<Vec<u8>>,
    suspended: Vec<(Vec<u8>, u64)>,
    plain: Vec<Rows>,
    /// What makes a decoy and an emailed code the same whichever coordinator
    /// answers. Empty between operators, who share no secret.
    secrets: Vec<(String, Vec<u8>)>,
}

impl Directory {
    /// Everything here that the chain made. Not in the middle of a block.
    pub(crate) fn snapshot(&self) -> Result<Vec<u8>> {
        let chain = self.chain()?.ok_or(NO_CHAIN)?;
        let txn = self.db.begin_write()?;
        // A write transaction only to see one state of every table; nothing
        // is written.
        let mut plain = Vec::new();
        for table in PLAIN {
            let mut rows = Rows::new();
            for row in txn.open_table(table)?.iter()? {
                let (key, value) = row?;
                rows.push((key.value().to_vec(), value.value().to_vec()));
            }
            plain.push(rows);
        }
        let mut out = Snapshot {
            accounts: Vec::new(),
            by_id: Vec::new(),
            by_owner: Vec::new(),
            retired: Vec::new(),
            deleted_devices: Vec::new(),
            suspended: Vec::new(),
            plain,
            secrets: Vec::new(),
            chain,
        };
        for row in txn.open_table(ACCOUNTS)?.iter()? {
            let (key, value) = row?;
            out.accounts
                .push((key.value().to_owned(), value.value().to_vec()));
        }
        for row in txn.open_table(BY_ID)?.iter()? {
            let (key, value) = row?;
            out.by_id
                .push((key.value().to_vec(), value.value().to_owned()));
        }
        for row in txn.open_table(CLAIMS_BY_OWNER)?.iter()? {
            out.by_owner.push(row?.0.value().to_vec());
        }
        for row in txn.open_table(RETIRED)?.iter()? {
            let (key, value) = row?;
            out.retired.push((key.value().to_owned(), value.value()));
        }
        for row in txn.open_table(DELETED_DEVICES)?.iter()? {
            out.deleted_devices.push(row?.0.value().to_vec());
        }
        for row in txn.open_table(SUSPENDED)?.iter()? {
            let (key, value) = row?;
            out.suspended.push((key.value().to_vec(), value.value()));
        }
        if out.chain.seats.trust() == Trust::OneOperator {
            let secrets = txn.open_table(SECRETS)?;
            for name in [DECOY_KEY, email::CODE_KEY] {
                if let Some(row) = secrets.get(name)? {
                    out.secrets.push((name.to_owned(), row.value().to_vec()));
                }
            }
        }
        txn.abort()?;
        Ok(postcard::to_stdvec(&out)?)
    }

    /// Take another coordinator's state for this one's, as `me`. Only into a
    /// directory of the same chain and behind it, or one with nobody in it: at
    /// one height, going back would let this seat say a second thing.
    pub(crate) fn install(&self, bytes: &[u8], me: DeviceId) -> Result<Chain> {
        let snapshot: Snapshot = postcard::from_bytes(bytes)?;
        if snapshot.plain.len() != PLAIN.len() || snapshot.chain.id != snapshot.chain.founding.id()
        {
            return Err(CoordError::Rejected("not a coordinator's state"));
        }
        let txn = self.db.begin_write()?;
        let here = self.chain()?;
        match &here {
            Some(here) if here.id != snapshot.chain.id => {
                return Err(CoordError::Rejected("this coordinator keeps another chain"));
            }
            Some(here) if snapshot.chain.height <= here.height => {
                return Err(CoordError::Rejected("that state is no newer than this one"));
            }
            None if !txn.open_table(ACCOUNTS)?.is_empty()? => {
                return Err(CoordError::Rejected(
                    "this coordinator already has members of its own; join with an empty state",
                ));
            }
            _ => {}
        }
        let recovers = who_recovers(&txn)?;
        write(&txn, &snapshot)?;
        // Not the chain's: this one may have been told since, alone.
        for (user, enabled) in recovers {
            super::accounts::set_escrow_flag(&txn, user, enabled)?;
        }
        forget_the_gone(&txn)?;
        restart(&txn, &snapshot.chain)?;
        // What members told this one while it was away is still to be passed
        // on; one that joins has nothing yet.
        if here.is_none() {
            feed::begin(&txn, me)?;
        }
        txn.commit()?;
        self.chain()?.ok_or(NO_CHAIN)
    }
}

/// Each account here, and whether its recovery blob may be asked for.
fn who_recovers(txn: &WriteTransaction) -> Result<Vec<(UserId, bool)>> {
    let accounts = txn.open_table(ACCOUNTS)?;
    let rows = accounts.iter()?.map(|row| {
        let account: Account = postcard::from_bytes(row?.1.value())?;
        Ok((account.user.id, account.escrow_enabled))
    });
    rows.collect()
}

/// What the feeds brought of accounts and machines that are no more: they left
/// while this coordinator was away, and no block of that time is read here.
fn forget_the_gone(txn: &WriteTransaction) -> Result<()> {
    let keys = |table: Plain| -> Result<Vec<Vec<u8>>> {
        let table = txn.open_table(table)?;
        let rows = table.iter()?;
        rows.map(|row| Ok(row?.0.value().to_vec())).collect()
    };
    for table in [ESCROW, email::EMAILS, email::RECOVERY_CODES] {
        for key in keys(table)? {
            let there = txn.open_table(BY_ID)?.get(key.as_slice())?.is_some();
            if there {
                continue;
            }
            txn.open_table(ESCROW)?.remove(key.as_slice())?;
            if let Ok(user) = key.try_into() {
                email::forget_rows(txn, UserId::from_bytes(user))?;
            }
        }
    }
    let machines = [
        PRESENCE,
        AVAILABILITY,
        DEPARTURES,
        measure::DECLARED,
        measure::PROBED,
        SEEN_IN,
    ];
    for table in machines {
        for key in keys(table)? {
            let enrolled = match txn.open_table(CLAIMS)?.get(key.as_slice())? {
                Some(row) => {
                    !postcard::from_bytes::<SignedClaim>(row.value())?
                        .claim
                        .revoked
                }
                None => false,
            };
            if !enrolled {
                txn.open_table(table)?.remove(key.as_slice())?;
            }
        }
    }
    Ok(())
}

fn write(txn: &WriteTransaction, from: &Snapshot) -> Result<()> {
    for (table, rows) in PLAIN.into_iter().zip(&from.plain) {
        txn.delete_table(table)?;
        let mut table = txn.open_table(table)?;
        for (key, value) in rows {
            table.insert(key.as_slice(), value.as_slice())?;
        }
    }
    txn.delete_table(ACCOUNTS)?;
    let mut accounts = txn.open_table(ACCOUNTS)?;
    for (name, row) in &from.accounts {
        accounts.insert(name.as_str(), row.as_slice())?;
    }
    txn.delete_table(BY_ID)?;
    let mut by_id = txn.open_table(BY_ID)?;
    for (id, name) in &from.by_id {
        by_id.insert(id.as_slice(), name.as_str())?;
    }
    txn.delete_table(CLAIMS_BY_OWNER)?;
    let mut by_owner = txn.open_table(CLAIMS_BY_OWNER)?;
    for key in &from.by_owner {
        by_owner.insert(key.as_slice(), ())?;
    }
    txn.delete_table(RETIRED)?;
    let mut retired = txn.open_table(RETIRED)?;
    for (name, until) in &from.retired {
        retired.insert(name.as_str(), until)?;
    }
    txn.delete_table(DELETED_DEVICES)?;
    let mut deleted = txn.open_table(DELETED_DEVICES)?;
    for device in &from.deleted_devices {
        deleted.insert(device.as_slice(), ())?;
    }
    txn.delete_table(SUSPENDED)?;
    let mut suspended = txn.open_table(SUSPENDED)?;
    for (user, since) in &from.suspended {
        suspended.insert(user.as_slice(), since)?;
    }
    let mut secrets = txn.open_table(SECRETS)?;
    for (name, key) in &from.secrets {
        if [DECOY_KEY, email::CODE_KEY].contains(&name.as_str()) {
            secrets.insert(name.as_str(), key.as_slice())?;
        }
    }
    Ok(())
}
