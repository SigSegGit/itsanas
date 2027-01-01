//! An email address bound to an account: the code that proves it is the
//! member's, the code that a recovery from it needs, and the index that
//! answers "which account is this address's" for a reminder of the name.
//!
//! The address is the only thing here a person could be found by, so it is
//! kept no longer than the account and erased with it ([`forget_rows`]). A
//! code is never written in clear: a hash keyed by a secret of this
//! coordinator's is, for [`CODE_LIFETIME_SECS`] and [`CODE_TRIES`] tries. The
//! secret is in the same database, so what a code stands against is a guess
//! asked of the coordinator, not a copy of its database: that one holds the
//! sealed containers already, which only their passphrase opens.

use itsanas_crypto::{DeviceId, SecretBytes, UserId};
use redb::{ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use super::feed::{Kind, mark};
use super::{Directory, SECRETS};
use crate::error::{CoordError, Result};

/// An account's address, verified or waiting for its code.
pub(super) const EMAILS: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("emails");

/// A verified address, lower-cased, and the account it belongs to.
pub(super) const EMAIL_OWNERS: TableDefinition<'_, &str, &[u8]> =
    TableDefinition::new("email_owners");

/// A recovery code waiting to be used, by account.
pub(super) const RECOVERY_CODES: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("recovery_codes");

/// The key the codes are hashed under, in [`SECRETS`].
pub(super) const CODE_KEY: &str = "email-code";

/// How long a mailed code opens anything.
pub const CODE_LIFETIME_SECS: u64 = 15 * 60;

/// Wrong codes one mailed code survives. The ninth digit of chance an
/// attacker gets is this, out of a hundred million.
pub const CODE_TRIES: u32 = 5;

/// A code waiting, hashed, with its end and the wrong guesses it has had.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Pending {
    pub(super) hash: [u8; 32],
    pub(super) expires_unix: u64,
    pub(super) tries: u32,
}

/// An account's address as the coordinator keeps it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Bound {
    pub(super) address: String,
    pub(super) verified: bool,
    pub(super) pending: Option<Pending>,
}

/// What [`EMAILS`] keeps of an account: the address, and after it the one that
/// is to replace it, once its code is given back. A version that knows one
/// address reads the first and no further.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Kept {
    pub(super) bound: Bound,
    pub(super) next: Option<Bound>,
}

impl Kept {
    /// What `row` holds.
    pub(super) fn read(row: &[u8]) -> Result<Self> {
        let (bound, after) = postcard::take_from_bytes::<Bound>(row)?;
        let next = if after.is_empty() {
            None
        } else {
            Some(postcard::from_bytes(after)?)
        };
        Ok(Self { bound, next })
    }

    /// The row it is kept as.
    pub(super) fn row(&self) -> Result<Vec<u8>> {
        let mut row = postcard::to_stdvec(&self.bound)?;
        if let Some(next) = &self.next {
            row.extend(postcard::to_stdvec(next)?);
        }
        Ok(row)
    }
}

/// What a code given back does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeCheck {
    /// It was the code: it is spent.
    Accepted,
    /// Not the code, or none is waiting, or it is over.
    Refused,
}

impl Directory {
    /// The address bound to `owner`, and whether it is verified.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn email_of(&self, owner: UserId) -> Result<Option<(String, bool)>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(EMAILS)?;
        Ok(match table.get(owner.as_bytes().as_slice())? {
            Some(row) => {
                let Kept { bound, .. } = Kept::read(row.value())?;
                Some((bound.address, bound.verified))
            }
            None => None,
        })
    }

    /// Bind `address` to `owner`, waiting for `code`. A verified address stays,
    /// and is what a recovery asks, until that code is given back; one that
    /// was not is let go.
    ///
    /// # Errors
    ///
    /// The address is another account's verified one, or the database's.
    pub fn bind_email(&self, owner: UserId, address: &str, code: &str, now: u64) -> Result<()> {
        let folded = address.to_lowercase();
        if self
            .owner_of_email(&folded)?
            .is_some_and(|other| other != owner)
        {
            return Err(CoordError::Rejected(
                "this address is another account's; each address names one account",
            ));
        }
        let pending = Pending {
            hash: self.code_hash(owner, code)?,
            expires_unix: now.saturating_add(CODE_LIFETIME_SECS),
            tries: 0,
        };
        let txn = self.db.begin_write()?;
        {
            let mut emails = txn.open_table(EMAILS)?;
            let mut owners = txn.open_table(EMAIL_OWNERS)?;
            let asked = Bound {
                address: address.to_owned(),
                verified: false,
                pending: Some(pending),
            };
            let before = emails
                .get(owner.as_bytes().as_slice())?
                .and_then(|row| Kept::read(row.value()).ok())
                .filter(|kept| kept.bound.verified);
            let kept = if let Some(Kept { bound, .. }) = before {
                Kept {
                    bound,
                    next: Some(asked),
                }
            } else {
                let_go(&mut emails, &mut owners, owner)?;
                Kept {
                    bound: asked,
                    next: None,
                }
            };
            emails.insert(owner.as_bytes().as_slice(), kept.row()?.as_slice())?;
        }
        mark(&txn, Kind::Email, owner.as_bytes())?;
        txn.commit()?;
        Ok(())
    }

    /// Let `owner`'s address go: a recovery no longer needs a mailed code.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn unbind_email(&self, owner: UserId) -> Result<()> {
        let txn = self.db.begin_write()?;
        forget_rows(&txn, owner)?;
        mark(&txn, Kind::Email, owner.as_bytes())?;
        mark(&txn, Kind::Recovery, owner.as_bytes())?;
        txn.commit()?;
        Ok(())
    }

    /// Check the code a [`Directory::bind_email`] mailed; the right one
    /// verifies the address, which takes the place of the one before, unless
    /// another account has verified it since.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn confirm_email(&self, owner: UserId, code: &str, now: u64) -> Result<CodeCheck> {
        let hash = self.code_hash(owner, code)?;
        let txn = self.db.begin_write()?;
        let check = {
            let mut emails = txn.open_table(EMAILS)?;
            let Some(row) = emails.get(owner.as_bytes().as_slice())? else {
                return Ok(CodeCheck::Refused);
            };
            let Kept { bound, next } = Kept::read(row.value())?;
            drop(row);
            let (before, mut asked) = match next {
                Some(next) => (Some(bound), next),
                None => (None, bound),
            };
            let mut check = spend(&mut asked.pending, &hash, now);
            if check == CodeCheck::Accepted {
                let mut owners = txn.open_table(EMAIL_OWNERS)?;
                let folded = asked.address.to_lowercase();
                let taken = owners
                    .get(folded.as_str())?
                    .is_some_and(|holder| holder.value() != owner.as_bytes());
                if taken {
                    check = CodeCheck::Refused;
                } else {
                    let_go(&mut emails, &mut owners, owner)?;
                    asked.verified = true;
                    owners.insert(folded.as_str(), owner.as_bytes().as_slice())?;
                }
            }
            let kept = match before {
                Some(bound) if !asked.verified => Kept {
                    bound,
                    next: Some(asked),
                },
                _ => Kept {
                    bound: asked,
                    next: None,
                },
            };
            emails.insert(owner.as_bytes().as_slice(), kept.row()?.as_slice())?;
            check
        };
        mark(&txn, Kind::Email, owner.as_bytes())?;
        txn.commit()?;
        Ok(check)
    }

    /// The account whose verified address is `folded` (lower-cased).
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn owner_of_email(&self, folded: &str) -> Result<Option<UserId>> {
        let txn = self.db.begin_read()?;
        let owners = txn.open_table(EMAIL_OWNERS)?;
        Ok(match owners.get(folded)? {
            Some(row) => Some(user_id(row.value())?),
            None => None,
        })
    }

    /// Lodge `code` as the one a recovery of `owner` needs, replacing any.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn set_recovery_code(&self, owner: UserId, code: &str, now: u64) -> Result<()> {
        let pending = Pending {
            hash: self.code_hash(owner, code)?,
            expires_unix: now.saturating_add(CODE_LIFETIME_SECS),
            tries: 0,
        };
        let txn = self.db.begin_write()?;
        txn.open_table(RECOVERY_CODES)?.insert(
            owner.as_bytes().as_slice(),
            postcard::to_stdvec(&pending)?.as_slice(),
        )?;
        mark(&txn, Kind::Recovery, owner.as_bytes())?;
        txn.commit()?;
        Ok(())
    }

    /// Have the last recovery code of `owner` work for as long again, with the
    /// tries it has left: no more mail may be sent today, and its owner has it.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn renew_recovery_code(&self, owner: UserId, now: u64) -> Result<()> {
        let txn = self.db.begin_write()?;
        {
            let mut codes = txn.open_table(RECOVERY_CODES)?;
            let Some(mut pending) = codes
                .get(owner.as_bytes().as_slice())?
                .map(|row| postcard::from_bytes::<Pending>(row.value()))
                .transpose()?
            else {
                return Ok(());
            };
            // Of the day, no longer: one from months ago is in an old message.
            if pending.expires_unix.saturating_add(24 * 3600) < now {
                return Ok(());
            }
            let until = now.saturating_add(CODE_LIFETIME_SECS);
            pending.expires_unix = pending.expires_unix.max(until);
            let row = postcard::to_stdvec(&pending)?;
            codes.insert(owner.as_bytes().as_slice(), row.as_slice())?;
        }
        mark(&txn, Kind::Recovery, owner.as_bytes())?;
        txn.commit()?;
        Ok(())
    }

    /// Spend the recovery code of `owner` if `code` is it. A wrong one leaves it
    /// as it is: whoever knew the name would drop it with five guesses, and its
    /// owner, every machine lost, has no other. Who asks is what is counted
    /// (`CoordService::escrow_allowed`).
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn take_recovery_code(&self, owner: UserId, code: &str, now: u64) -> Result<CodeCheck> {
        let hash = self.code_hash(owner, code)?;
        let txn = self.db.begin_write()?;
        let check = {
            let mut codes = txn.open_table(RECOVERY_CODES)?;
            let pending = match codes.get(owner.as_bytes().as_slice())? {
                Some(row) => Some(postcard::from_bytes::<Pending>(row.value())?),
                None => None,
            };
            let right = pending.is_some_and(|pending| {
                now <= pending.expires_unix
                    && SecretBytes::new(pending.hash) == SecretBytes::new(hash)
            });
            if right {
                codes.remove(owner.as_bytes().as_slice())?;
                CodeCheck::Accepted
            } else {
                CodeCheck::Refused
            }
        };
        if check == CodeCheck::Refused {
            return Ok(check);
        }
        mark(&txn, Kind::Recovery, owner.as_bytes())?;
        txn.commit()?;
        Ok(check)
    }

    /// A point among the device ids, always the same for `device`, that only
    /// the coordinators of this directory can work out.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn point_for(&self, device: DeviceId) -> Result<DeviceId> {
        Ok(DeviceId::from_bytes(self.veiled(device.as_bytes())?))
    }

    /// `known` as only the coordinators of this directory can tell it again:
    /// how an address is counted without being kept.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn veiled(&self, known: &[u8]) -> Result<[u8; 32]> {
        let txn = self.db.begin_read()?;
        let secrets = txn.open_table(SECRETS)?;
        let mut material = secrets
            .get(CODE_KEY)?
            .map_or_else(Vec::new, |key| key.value().to_vec());
        material.extend_from_slice(known);
        let veiled = itsanas_crypto::kdf::derive("itsanas v1 known to coordinators", &material);
        Ok(*veiled.expose())
    }

    /// The hash a code of `owner` is kept as: keyed by this coordinator's
    /// secret, so no code is written in clear.
    fn code_hash(&self, owner: UserId, code: &str) -> Result<[u8; 32]> {
        let txn = self.db.begin_read()?;
        let secrets = txn.open_table(SECRETS)?;
        let stored = secrets
            .get(CODE_KEY)?
            .ok_or(CoordError::Rejected("the coordinator has no code key"))?;
        let mut material = stored.value().to_vec();
        material.extend_from_slice(owner.as_bytes());
        material.extend_from_slice(code.trim().as_bytes());
        let key = itsanas_crypto::kdf::derive("itsanas v1 email code", &material);
        Ok(*key.expose())
    }
}

/// Erase every email row of `owner` inside `txn`: what unbinding and
/// forgetting the account both do.
pub(super) fn forget_rows(txn: &redb::WriteTransaction, owner: UserId) -> Result<()> {
    let_go(
        &mut txn.open_table(EMAILS)?,
        &mut txn.open_table(EMAIL_OWNERS)?,
        owner,
    )?;
    txn.open_table(RECOVERY_CODES)?
        .remove(owner.as_bytes().as_slice())?;
    Ok(())
}

/// Take `kept` for what `owner` bound, as another coordinator has it.
pub(super) fn replace(
    txn: &redb::WriteTransaction,
    owner: UserId,
    kept: Option<&Kept>,
) -> Result<()> {
    let mut emails = txn.open_table(EMAILS)?;
    let mut owners = txn.open_table(EMAIL_OWNERS)?;
    let_go(&mut emails, &mut owners, owner)?;
    let Some(kept) = kept else {
        return Ok(());
    };
    if kept.bound.verified {
        owners.insert(
            kept.bound.address.to_lowercase().as_str(),
            owner.as_bytes().as_slice(),
        )?;
    }
    emails.insert(owner.as_bytes().as_slice(), kept.row()?.as_slice())?;
    Ok(())
}

/// Remove `owner`'s address, and the index row that names `owner` by it: an
/// address only typed may be the verified one of another account, whose row
/// stays. A row that does not decode goes too, its index entry found by the
/// account: it must not keep the account from being deleted.
fn let_go(
    emails: &mut redb::Table<'_, &[u8], &[u8]>,
    owners: &mut redb::Table<'_, &str, &[u8]>,
    owner: UserId,
) -> Result<()> {
    let Some(row) = emails.remove(owner.as_bytes().as_slice())? else {
        return Ok(());
    };
    if let Ok(Kept { bound, .. }) = Kept::read(row.value()) {
        let folded = bound.address.to_lowercase();
        let own = owners
            .get(folded.as_str())?
            .is_some_and(|holder| holder.value() == owner.as_bytes());
        if own {
            owners.remove(folded.as_str())?;
        }
    } else {
        owners.retain(|_, holder| holder != owner.as_bytes())?;
    }
    Ok(())
}

/// One guess at a waiting code: the right one before its end spends it; a
/// wrong one costs a try, and the last try, like the end, drops it.
fn spend(pending: &mut Option<Pending>, hash: &[u8; 32], now: u64) -> CodeCheck {
    let Some(waiting) = pending.as_mut() else {
        return CodeCheck::Refused;
    };
    if now > waiting.expires_unix {
        *pending = None;
        return CodeCheck::Refused;
    }
    if SecretBytes::new(waiting.hash) == SecretBytes::new(*hash) {
        *pending = None;
        return CodeCheck::Accepted;
    }
    waiting.tries += 1;
    if waiting.tries >= CODE_TRIES {
        *pending = None;
    }
    CodeCheck::Refused
}

fn user_id(bytes: &[u8]) -> Result<UserId> {
    let bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| CoordError::Rejected("a damaged account id"))?;
    Ok(UserId::from_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An address row this version cannot read must not keep an account from
    /// being deleted, nor its address from being let go. Sabotage: decode with
    /// `?` in `let_go`.
    #[test]
    fn red_team_an_unreadable_address_row_goes_with_its_account() {
        let dir = tempfile::tempdir().unwrap();
        let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
        let owner = UserId::from_bytes([9; 32]);
        let other = UserId::from_bytes([8; 32]);
        for (account, address) in [(owner, "a@mail.example"), (other, "b@mail.example")] {
            directory.bind_email(account, address, "1", 0).unwrap();
            assert_eq!(
                directory.confirm_email(account, "1", 0).unwrap(),
                CodeCheck::Accepted
            );
        }
        let txn = directory.db.begin_write().unwrap();
        txn.open_table(EMAILS)
            .unwrap()
            .insert(owner.as_bytes().as_slice(), [0xFF].as_slice())
            .unwrap();
        txn.commit().unwrap();

        directory.unbind_email(owner).unwrap();
        assert_eq!(directory.email_of(owner).unwrap(), None);
        assert_eq!(directory.owner_of_email("a@mail.example").unwrap(), None);
        assert_eq!(
            directory.owner_of_email("b@mail.example").unwrap(),
            Some(other),
            "another account's address went too"
        );
    }
}
