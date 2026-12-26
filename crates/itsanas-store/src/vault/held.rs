//! What this vault answers to an owner that rents room here: which of its
//! chunks are held, said in one signed hash, and any piece of them shown.
//!
//! Each chunk has a leaf: its size, what its pieces make, and at which
//! statements it came in or went out ([`Leaf::turns`]). So the statement both
//! sides signed can be proven for as long as it stands, whatever came or went
//! since; and nothing it counts is let go of before the owner signed another
//! ([`Vault::agree_held`]).

use itsanas_crypto::held::{
    Agreed, Held, Proof, SOUGHT_AT_ONCE, SaidHeld, Span, Step, Tree, pieces_of,
};
use itsanas_crypto::{ChunkId, DeviceId, UserId};
use redb::{ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use super::{
    CHUNKS, EVICTABLE, Vault, chunk_from_key, chunk_key, chunk_range_end, chunk_range_start,
    eviction::mark_stands,
};
use crate::error::{Result, StoreError};

/// `owner ‖ chunk` → its [`Leaf`].
pub(super) const LEAVES: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("vault_leaves");

/// `owner` → its [`Statement`]: owners that asked, and nobody else.
pub(super) const STATEMENTS: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("vault_statements");

/// Bytes read at most by one call of [`Vault::state_held`], to make the leaves
/// of chunks that came before the owner asked: the owner calls again.
const READ_PER_CALL: u64 = 32 << 20;

/// Leaves put right in one transaction.
const LEAVES_PER_COMMIT: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Leaf {
    bytes: u64,
    pieces: [u8; 32],
    /// In from the first of these statements, out from the second, in again
    /// from the third.
    turns: Vec<u32>,
}

impl Leaf {
    fn in_at(&self, epoch: u32) -> bool {
        self.turns.iter().filter(|turn| **turn <= epoch).count() % 2 == 1
    }

    fn is_in(&self) -> bool {
        self.in_at(u32::MAX)
    }

    /// Out if it was in, in if it was out, from statement `next` on.
    fn turn(&mut self, next: u32) {
        if self.turns.last() == Some(&next) {
            self.turns.pop();
        } else {
            self.turns.push(next);
        }
    }

    /// Whether statement `agreed`, and every one after it, does without.
    fn is_done(&self, agreed: u32) -> bool {
        !self.in_at(agreed) && self.turns.iter().all(|turn| *turn <= agreed)
    }

    /// Forget what happened before statement `agreed`.
    fn settle(&mut self, agreed: u32) {
        let past = self.turns.iter().filter(|turn| **turn <= agreed).count();
        self.turns.drain(..past - past % 2);
    }
}

/// What was said to one owner.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Statement {
    /// When the first one was.
    begun: u64,
    /// The last one made.
    last: u32,
    said: Option<SaidHeld>,
    agreed: Option<Agreed>,
}

impl Statement {
    fn agreed(&self) -> u32 {
        self.agreed.as_ref().map_or(0, |agreed| agreed.held().epoch)
    }
}

/// What [`Vault::state_held`] answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated {
    /// What both signed last.
    pub agreed: Option<Agreed>,
    /// What is held now, for the owner to sign; `None` when that is what
    /// `agreed` says, or while chunks are still being read.
    pub said: Option<SaidHeld>,
    /// Whether chunks are still to be read: ask again.
    pub reading: bool,
}

/// The chunk that holds a byte looked for: its address, where in it that byte
/// is, and the way up from the chunk.
type Found = (ChunkId, u64, Vec<Step>);

fn read<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    postcard::from_bytes(bytes)
        .map_err(|_| StoreError::Corrupt("a leaf or a statement does not read".to_owned()))
}

fn written<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    postcard::to_allocvec(value)
        .map_err(|_| StoreError::Corrupt("a leaf or a statement does not write".to_owned()))
}

/// What one pass over an owner's chunks found to put right.
#[derive(Default)]
struct Wrong {
    /// Held or not, against what the leaf says.
    turned: Vec<ChunkId>,
    /// Leaves nothing needs any more.
    done: Vec<ChunkId>,
    /// Chunks without a leaf.
    unread: Vec<ChunkId>,
}

/// Whether `sealed` is not what was at `address` in a statement `owner` may
/// still ask this machine to prove. A chunk is always sealed the same, so an
/// owner that sends other bytes is after a proof that fails.
pub(super) fn is_another(
    db: &redb::Database,
    (owner, address): (UserId, &ChunkId),
    sealed: &[u8],
) -> Result<bool> {
    let txn = db.begin_read()?;
    let statements = txn.open_table(STATEMENTS)?;
    let Some(statement) = statements.get(owner.as_bytes().as_slice())? else {
        return Ok(false);
    };
    let agreed = read::<Statement>(statement.value())?.agreed();
    let leaves = txn.open_table(LEAVES)?;
    let Some(leaf) = leaves.get(chunk_key(owner, address).as_slice())? else {
        return Ok(false);
    };
    let leaf: Leaf = read(leaf.value())?;
    Ok(!leaf.is_done(agreed)
        && (leaf.bytes != sealed.len() as u64 || leaf.pieces != pieces_of(sealed)))
}

/// In `txn`: the leaf of a chunk just `stored`, for an owner that asks.
pub(super) fn leaf_of_stored(
    txn: &redb::WriteTransaction,
    (owner, address): (UserId, &ChunkId),
    sealed: Option<&[u8]>,
) -> Result<bool> {
    let key = owner.as_bytes().as_slice();
    let Some(statement) = txn
        .open_table(STATEMENTS)?
        .get(key)?
        .map(|row| read::<Statement>(row.value()))
        .transpose()?
    else {
        return Ok(false);
    };
    let next = statement.last + 1;
    let row = chunk_key(owner, address);
    let mut leaves = txn.open_table(LEAVES)?;
    let old = leaves
        .get(row.as_slice())?
        .map(|leaf| read::<Leaf>(leaf.value()))
        .transpose()?;
    let leaf = match (old, sealed) {
        (Some(leaf), _) if leaf.is_in() => return Ok(false),
        // Gone, and here again: it need not be what it was.
        (Some(leaf), Some(sealed)) if leaf.is_done(statement.agreed()) => Leaf {
            bytes: sealed.len() as u64,
            pieces: pieces_of(sealed),
            turns: vec![next],
        },
        (Some(mut leaf), _) => {
            leaf.turn(next);
            leaf
        }
        (None, Some(sealed)) => Leaf {
            bytes: sealed.len() as u64,
            pieces: pieces_of(sealed),
            turns: vec![next],
        },
        // Held from before: read when the owner asks.
        (None, None) => return Ok(false),
    };
    leaves.insert(row.as_slice(), written(&leaf)?.as_slice())?;
    Ok(true)
}

/// Whether `owner` signed that it does without `address`: always, for one that
/// never asked what is held.
pub(super) fn may_go(
    txn: &redb::ReadTransaction,
    owner: UserId,
    address: &ChunkId,
) -> Result<bool> {
    let statements = txn.open_table(STATEMENTS)?;
    let Some(row) = statements.get(owner.as_bytes().as_slice())? else {
        return Ok(true);
    };
    let agreed = read::<Statement>(row.value())?.agreed();
    let leaves = txn.open_table(LEAVES)?;
    leaves
        .get(chunk_key(owner, address).as_slice())?
        .map_or(Ok(true), |leaf| {
            Ok(read::<Leaf>(leaf.value())?.is_done(agreed))
        })
}

impl Vault {
    fn statement(&self, owner: UserId) -> Result<Option<Statement>> {
        let txn = self.db.begin_read()?;
        txn.open_table(STATEMENTS)?
            .get(owner.as_bytes().as_slice())?
            .map(|row| read(row.value()))
            .transpose()
    }

    /// Change what was said to `owner`, in one transaction.
    fn restate(&self, owner: UserId, change: impl FnOnce(&mut Statement)) -> Result<Statement> {
        let txn = self.db.begin_write()?;
        let statement = {
            let mut table = txn.open_table(STATEMENTS)?;
            let key = owner.as_bytes().as_slice();
            let mut statement = table
                .get(key)?
                .map(|row| read::<Statement>(row.value()))
                .transpose()?
                .unwrap_or_default();
            change(&mut statement);
            table.insert(key, written(&statement)?.as_slice())?;
            statement
        };
        txn.commit()?;
        Ok(statement)
    }

    /// What both signed last about `owner`'s chunks here.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn agreed_held(&self, owner: UserId) -> Result<Option<Agreed>> {
        Ok(self
            .statement(owner)?
            .and_then(|statement| statement.agreed))
    }

    /// Every owner that asks what is held for it, and what both signed last.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn owners_told(&self) -> Result<Vec<(UserId, Option<Agreed>)>> {
        let txn = self.db.begin_read()?;
        let mut out = Vec::new();
        for row in txn.open_table(STATEMENTS)?.iter()? {
            let (owner, statement) = row?;
            let owner = UserId::from_slice(owner.value())
                .map_err(|_| StoreError::Corrupt("a statement to nobody".to_owned()))?;
            out.push((owner, read::<Statement>(statement.value())?.agreed));
        }
        Ok(out)
    }

    /// What is held for `owner` now, signed by `device` with `sign`.
    ///
    /// The first call for an owner starts the record this is made from, and
    /// reads the chunks it already has here, 32 MiB a call.
    ///
    /// # Errors
    ///
    /// The database's or the filesystem's.
    pub fn state_held(
        &self,
        owner: UserId,
        device: DeviceId,
        now: u64,
        sign: impl FnOnce(Held) -> SaidHeld,
    ) -> Result<Stated> {
        let statement = match self.statement(owner)? {
            Some(statement) => statement,
            None => self.restate(owner, |statement| statement.begun = now)?,
        };
        let changed = loop {
            let wrong = self.compare_leaves(owner, statement.agreed(), now)?;
            let more = wrong.turned.len() + wrong.done.len() >= LEAVES_PER_COMMIT;
            if self.read_leaves(owner, &wrong.unread)? {
                return Ok(Stated {
                    agreed: statement.agreed,
                    said: None,
                    reading: true,
                });
            }
            self.put_right(owner, &wrong)?;
            if !more {
                break self.has_turned(owner, statement.last)?;
            }
        };
        // Nothing came or went since the last one said.
        if !changed {
            let agreed = statement.agreed();
            return Ok(Stated {
                said: statement.said.filter(|said| said.held.epoch != agreed),
                agreed: statement.agreed,
                reading: false,
            });
        }
        // First the number, so that what comes from here on is of the next.
        let statement = self.restate(owner, |statement| {
            statement.last += 1;
            statement.said = None;
        })?;
        let epoch = statement.last;
        let (whole, _) = self.climb_leaves(owner, epoch, &[])?;
        // Said of nothing too: signed, it is what lets go of the last chunks.
        let (root, bytes) = whole.map_or(([0; 32], 0), |whole| (whole.hash, whole.bytes));
        let said = sign(Held {
            owner,
            device,
            epoch,
            root,
            bytes,
            begun_unix: statement.begun,
        });
        let statement = self.restate(owner, |statement| {
            if statement.last == epoch {
                statement.said = Some(said);
            }
        })?;
        Ok(Stated {
            agreed: statement.agreed,
            said: statement.said,
            reading: false,
        })
    }

    /// Keep what `owner` signed of the last statement made to it, and let go
    /// of what it does without. Whether it was that statement.
    ///
    /// # Errors
    ///
    /// The database's or the filesystem's.
    pub fn agree_held(&self, agreed: &Agreed, now: u64) -> Result<bool> {
        let owner = agreed.held().owner;
        let last = self.statement(owner)?.and_then(|statement| statement.said);
        if last != Some(agreed.said) || agreed.verify().is_err() {
            return Ok(false);
        }
        let kept = self.restate(owner, |statement| {
            if statement.said == Some(agreed.said) {
                statement.agreed = Some(agreed.clone());
            }
        })?;
        if kept.agreed.as_ref() != Some(agreed) {
            return Ok(false);
        }
        self.evict_released(owner, now)?;
        Ok(true)
    }

    /// The pieces around `offsets` of what statement `epoch` counts; `None`
    /// for one whose chunk does not read as it was stored.
    ///
    /// # Errors
    ///
    /// The database's or the filesystem's.
    pub fn prove_held(
        &self,
        owner: UserId,
        epoch: u32,
        offsets: &[u64],
    ) -> Result<Vec<Option<Proof>>> {
        let known = self
            .statement(owner)?
            .is_some_and(|told| (told.agreed()..=told.last).contains(&epoch) && epoch > 0);
        if !known {
            return Ok(vec![None; offsets.len()]);
        }
        let mut proofs = Vec::with_capacity(offsets.len());
        for offsets in offsets.chunks(SOUGHT_AT_ONCE) {
            let (_, found) = self.climb_leaves(owner, epoch, offsets)?;
            proofs.extend(found.into_iter().map(|found| {
                let (address, inside, among) = found?;
                let chunk = self.get_chunk(owner, &address).ok().flatten()?;
                Proof::new(address, &chunk, inside, among)
            }));
        }
        Ok(proofs)
    }

    /// Forget what was said to `owner`: it rents nothing here any more, and
    /// its chunks go as anybody's do.
    ///
    /// # Errors
    ///
    /// The database's.
    pub fn forget_held(&self, owner: UserId) -> Result<()> {
        let txn = self.db.begin_write()?;
        txn.open_table(STATEMENTS)?
            .remove(owner.as_bytes().as_slice())?;
        txn.open_table(LEAVES)?.retain_in(
            chunk_range_start(owner).as_slice()..=chunk_range_end(owner).as_slice(),
            |_, _| false,
        )?;
        txn.commit()?;
        Ok(())
    }

    /// The tree of statement `epoch`, and the chunk that holds each of the
    /// bytes at `seek`. One pass for all of them: it reads every leaf.
    fn climb_leaves(
        &self,
        owner: UserId,
        epoch: u32,
        seek: &[u64],
    ) -> Result<(Option<Span>, Vec<Option<Found>>)> {
        let txn = self.db.begin_read()?;
        let leaves = txn.open_table(LEAVES)?;
        let mut tree = Tree::seeking(seek);
        let mut hits = vec![None; seek.len()];
        for row in
            leaves.range(chunk_range_start(owner).as_slice()..=chunk_range_end(owner).as_slice())?
        {
            let (key, leaf) = row?;
            let leaf: Leaf = read(leaf.value())?;
            let Some(address) = chunk_from_key(key.value()).filter(|_| leaf.in_at(epoch)) else {
                continue;
            };
            for (which, inside) in tree.push(Span::chunk(&address, leaf.bytes, &leaf.pieces)) {
                hits[which] = Some((address, inside));
            }
        }
        let Some((whole, ways)) = tree.finish() else {
            return Ok((None, vec![None; seek.len()]));
        };
        let found = hits
            .into_iter()
            .zip(ways)
            .map(|(hit, way)| hit.map(|(address, inside)| (address, inside, way)))
            .collect();
        Ok((Some(whole), found))
    }

    /// Where the leaves and the chunks held differ, up to one commit's worth:
    /// both tables have the same keys in the same order.
    fn compare_leaves(&self, owner: UserId, agreed: u32, now: u64) -> Result<Wrong> {
        let txn = self.db.begin_read()?;
        let (chunks, leaves) = (txn.open_table(CHUNKS)?, txn.open_table(LEAVES)?);
        let marks = txn.open_table(EVICTABLE)?;
        let (low, high) = (chunk_range_start(owner), chunk_range_end(owner));
        let mut held = chunks.range(low.as_slice()..=high.as_slice())?;
        let mut told = leaves.range(low.as_slice()..=high.as_slice())?;
        let mut wrong = Wrong::default();
        let (mut chunk, mut leaf) = (held.next().transpose()?, told.next().transpose()?);
        while wrong.turned.len() + wrong.done.len() < LEAVES_PER_COMMIT {
            let here = chunk
                .as_ref()
                .and_then(|(key, _)| chunk_from_key(key.value()));
            let there = leaf
                .as_ref()
                .and_then(|(key, _)| chunk_from_key(key.value()));
            let address = match (here, there) {
                (None, None) => break,
                (Some(one), None) | (None, Some(one)) => one,
                (Some(here), Some(there)) => here.min(there),
            };
            let is_here = here == Some(address);
            // One the owner released is as good as gone.
            let stays = is_here
                && !marks
                    .get(chunk_key(owner, &address).as_slice())?
                    .is_some_and(|at| mark_stands(at.value(), now));
            if there == Some(address) {
                if let Some((_, row)) = &leaf {
                    let row: Leaf = read(row.value())?;
                    if row.is_in() != stays {
                        wrong.turned.push(address);
                    } else if !is_here && row.is_done(agreed) {
                        wrong.done.push(address);
                    }
                }
                leaf = told.next().transpose()?;
            } else if stays && (wrong.unread.len() as u64) < READ_PER_CALL / 1024 {
                wrong.unread.push(address);
            }
            if is_here {
                chunk = held.next().transpose()?;
            }
        }
        Ok(wrong)
    }

    /// Make the leaves of `unread`; whether some are left for another call.
    fn read_leaves(&self, owner: UserId, unread: &[ChunkId]) -> Result<bool> {
        let mut read = 0u64;
        let mut made = Vec::new();
        for address in unread {
            if read >= READ_PER_CALL {
                break;
            }
            if let Some(chunk) = self.get_chunk(owner, address)? {
                read += chunk.len() as u64;
                made.push((address, chunk));
            }
        }
        let left = read >= READ_PER_CALL;
        if !made.is_empty() {
            // No store of the same chunk in between.
            let _writing = self.chunk_writes();
            let txn = self.db.begin_write()?;
            for (address, chunk) in &made {
                let held = txn
                    .open_table(CHUNKS)?
                    .get(chunk_key(owner, address).as_slice())?
                    .is_some();
                if held {
                    leaf_of_stored(&txn, (owner, address), Some(chunk))?;
                }
            }
            txn.commit()?;
        }
        Ok(left)
    }

    /// Write what [`Self::compare_leaves`] found.
    fn put_right(&self, owner: UserId, wrong: &Wrong) -> Result<()> {
        if wrong.turned.is_empty() && wrong.done.is_empty() {
            return Ok(());
        }
        let _writing = self.chunk_writes();
        let Some(statement) = self.statement(owner)? else {
            return Ok(());
        };
        let txn = self.db.begin_write()?;
        {
            let mut leaves = txn.open_table(LEAVES)?;
            for address in &wrong.turned {
                let row = chunk_key(owner, address);
                let old = leaves
                    .get(row.as_slice())?
                    .map(|leaf| read::<Leaf>(leaf.value()))
                    .transpose()?;
                if let Some(mut leaf) = old {
                    leaf.settle(statement.agreed());
                    leaf.turn(statement.last + 1);
                    leaves.insert(row.as_slice(), written(&leaf)?.as_slice())?;
                }
            }
            for address in &wrong.done {
                leaves.remove(chunk_key(owner, address).as_slice())?;
            }
        }
        txn.commit()?;
        Ok(())
    }

    /// Whether a chunk came or went after statement `last`.
    fn has_turned(&self, owner: UserId, last: u32) -> Result<bool> {
        let txn = self.db.begin_read()?;
        let leaves = txn.open_table(LEAVES)?;
        for row in
            leaves.range(chunk_range_start(owner).as_slice()..=chunk_range_end(owner).as_slice())?
        {
            let leaf: Leaf = read(row?.1.value())?;
            if leaf.turns.last().is_some_and(|turn| *turn > last) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::super::*;
    use super::Leaf;
    use itsanas_crypto::held::{Held, SaidHeld};

    const NOW: u64 = 1_800_000_000;

    fn chunk(byte: u8) -> ChunkId {
        ChunkId::from_bytes([byte; 32])
    }

    fn sign(held: Held) -> SaidHeld {
        held.sign(&device(7))
    }

    /// The owner asks, and signs what it is told.
    fn agree(vault: &Vault, byte: u8, now: u64) -> Held {
        let user = keys(byte);
        let owner = user.user_id();
        let stated = vault
            .state_held(owner, device(7).device_id(), now, sign)
            .unwrap();
        assert!(!stated.reading);
        let agreed = stated.said.unwrap().agree(&user, vec![9]);
        assert!(vault.agree_held(&agreed, now).unwrap());
        assert_eq!(vault.agreed_held(owner).unwrap(), Some(agreed.clone()));
        *agreed.held()
    }

    fn proves(vault: &Vault, held: &Held) -> bool {
        let offsets: Vec<u64> = (0..held.bytes).step_by(700).collect();
        vault
            .prove_held(held.owner, held.epoch, &offsets)
            .unwrap()
            .iter()
            .zip(&offsets)
            .all(|(proof, offset)| proof.as_ref().is_some_and(|p| p.proves(held, *offset)))
    }

    #[test]
    fn what_is_held_is_said_from_before_and_after_the_owner_asked() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=3 {
            vault.put_chunk(owner, &chunk(byte), &[byte; 5000]).unwrap();
        }
        vault
            .put_chunk(keys(2).user_id(), &chunk(4), &[4; 5000])
            .unwrap();
        let first = agree(&vault, 1, NOW);
        assert_eq!((first.epoch, first.bytes), (1, 15_000));
        assert!(proves(&vault, &first));
        // Nothing moved: nothing to sign.
        let again = vault
            .state_held(owner, first.device, NOW + 60, sign)
            .unwrap();
        assert_eq!(again.said, None);

        vault.put_chunk(owner, &chunk(9), &[9; 100]).unwrap();
        assert!(proves(&vault, &first), "what was agreed stays provable");
        let second = agree(&vault, 1, NOW + 120);
        assert_eq!((second.epoch, second.bytes), (2, 15_100));
        assert!(proves(&vault, &second));
        assert!(!proves(&vault, &first), "one agreement stands at a time");
    }

    /// THE ATTACK: an account releases chunks, stores others in their place,
    /// and has the machine tested on what it signed before. Sabotage: evict
    /// without asking what was signed.
    #[test]
    fn red_team_nothing_both_signed_for_is_let_go_before_the_owner_signs_again() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=4 {
            vault.put_chunk(owner, &chunk(byte), &[byte; 5000]).unwrap();
        }
        let first = agree(&vault, 1, NOW);
        vault
            .mark_evictable(owner, &[chunk(1), chunk(2)], NOW)
            .unwrap();
        assert_eq!(vault.evict_marked(owner, 5000, NOW).unwrap(), 0);
        assert!(proves(&vault, &first));
        // Said without them, but not signed yet.
        let said = vault
            .state_held(owner, first.device, NOW, sign)
            .unwrap()
            .said
            .unwrap();
        assert_eq!(said.held.bytes, 10_000);
        assert_eq!(vault.evict_marked(owner, 5000, NOW).unwrap(), 0);
        assert!(proves(&vault, &first) && proves(&vault, &said.held));
        // One wanted again in between is not lost.
        vault.put_chunk(owner, &chunk(2), &[2; 5000]).unwrap();
        assert!(
            vault
                .agree_held(&said.agree(&keys(1), vec![]), NOW)
                .unwrap()
        );
        assert!(!vault.has_chunk(owner, &chunk(1)).unwrap());
        assert!(vault.has_chunk(owner, &chunk(2)).unwrap());
        assert!(proves(&vault, &said.held));
        assert_eq!(agree(&vault, 1, NOW).bytes, 15_000);
    }

    /// THE ATTACK: the buyer signs, lets a chunk go, stores other bytes under
    /// its name, and has the host tested on them. Sabotages: say of the new
    /// bytes what the old ones were; take them while the old ones are proven.
    #[test]
    fn red_team_a_chunk_stored_again_with_other_bytes_is_still_proven() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=3 {
            vault.put_chunk(owner, &chunk(byte), &[byte; 5000]).unwrap();
        }
        let first = agree(&vault, 1, NOW);
        // Lost, and sent again: only as it was.
        vault.remove_chunk(owner, &chunk(1)).unwrap();
        assert!(!vault.put_chunk(owner, &chunk(1), &[7; 5000]).unwrap());
        assert!(!vault.has_chunk(owner, &chunk(1)).unwrap());
        assert!(vault.put_chunk(owner, &chunk(1), &[1; 5000]).unwrap());
        assert!(proves(&vault, &first));

        vault.mark_evictable(owner, &[chunk(1)], NOW).unwrap();
        agree(&vault, 1, NOW);
        assert!(!vault.has_chunk(owner, &chunk(1)).unwrap());
        vault.put_chunk(owner, &chunk(1), &[7; 9000]).unwrap();
        let last = agree(&vault, 1, NOW);
        assert_eq!(last.bytes, 19_000);
        assert!(proves(&vault, &last));
    }

    /// Sabotage: date what is said by a clock that goes back.
    #[test]
    fn red_team_a_clock_set_back_fails_nobody() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        vault.put_chunk(owner, &chunk(1), &[1; 5000]).unwrap();
        let first = agree(&vault, 1, NOW);
        vault.put_chunk(owner, &chunk(2), &[2; 5000]).unwrap();
        let second = agree(&vault, 1, NOW - 90 * 86_400);
        assert!(second.follows(&first) && !first.follows(&second));
        // Counted from one again, it is later all the same.
        vault.forget_held(owner).unwrap();
        assert!(agree(&vault, 1, NOW + 60).follows(&second));
    }

    /// Sabotage: keep an agreement nobody was told, or one of another account.
    #[test]
    fn red_team_only_the_last_statement_can_be_signed_and_only_by_its_owner() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        vault.put_chunk(owner, &chunk(1), &[1; 5000]).unwrap();
        let me = device(7).device_id();
        let said = vault.state_held(owner, me, NOW, sign).unwrap().said;
        let said = said.unwrap();
        let stranger = said.agree(&keys(2), vec![]);
        assert!(!vault.agree_held(&stranger, NOW).unwrap());
        let more = Held {
            bytes: 1 << 40,
            ..said.held
        };
        let made_up = more.sign(&device(7)).agree(&keys(1), vec![]);
        assert!(!vault.agree_held(&made_up, NOW).unwrap());
        vault.put_chunk(owner, &chunk(2), &[1; 5000]).unwrap();
        vault.state_held(owner, me, NOW, sign).unwrap();
        let old = said.agree(&keys(1), vec![]);
        assert!(!vault.agree_held(&old, NOW).unwrap());
        assert_eq!(vault.agreed_held(owner).unwrap(), None);
    }

    /// A chunk lost by the disk is not said to be held, and is not proven.
    #[test]
    fn a_lost_chunk_fails_its_proof_and_leaves_the_next_statement() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=2 {
            vault.put_chunk(owner, &chunk(byte), &[byte; 5000]).unwrap();
        }
        let first = agree(&vault, 1, NOW);
        vault.remove_chunk(owner, &chunk(1)).unwrap();
        let shown = vault.prove_held(owner, 1, &[10, 6000]).unwrap();
        assert!(shown[0].is_none());
        assert!(shown[1].as_ref().is_some_and(|p| p.proves(&first, 6000)));
        assert_eq!(agree(&vault, 1, NOW).bytes, 5000);
        vault.put_chunk(owner, &chunk(1), &[1; 5000]).unwrap();
        let back = agree(&vault, 1, NOW);
        assert!(back.bytes == 10_000 && proves(&vault, &back));

        vault.forget_held(owner).unwrap();
        assert_eq!(vault.agreed_held(owner).unwrap(), None);
        vault.mark_evictable(owner, &[chunk(1)], NOW).unwrap();
        assert_eq!(vault.evict_marked(owner, 5000, NOW).unwrap(), 5000);
    }

    /// A release that lapsed is held for good again, and said so.
    #[test]
    fn a_mark_that_lapses_puts_its_chunk_back_in_what_is_said() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=2 {
            vault.put_chunk(owner, &chunk(byte), &[byte; 5000]).unwrap();
        }
        agree(&vault, 1, NOW);
        vault.mark_evictable(owner, &[chunk(1)], NOW).unwrap();
        let me = device(7).device_id();
        let less = vault.state_held(owner, me, NOW, sign).unwrap().said;
        assert_eq!(less.unwrap().held.bytes, 5000);
        let later = NOW + MARK_EXPIRES;
        let held = agree(&vault, 1, later);
        assert!(held.bytes == 10_000 && proves(&vault, &held));
    }

    #[test]
    fn a_leaf_knows_which_statements_count_it() {
        let mut leaf = Leaf {
            bytes: 1,
            pieces: [0; 32],
            turns: vec![2],
        };
        assert!(!leaf.in_at(1) && leaf.in_at(2) && leaf.in_at(9));
        leaf.turn(5);
        assert!(leaf.in_at(4) && !leaf.in_at(5));
        assert!(!leaf.is_done(4) && leaf.is_done(5) && leaf.is_done(6));
        // Wanted again before statement 5 was made: as if nothing happened.
        leaf.turn(5);
        assert_eq!(leaf.turns, [2]);
        leaf.turn(5);
        leaf.turn(7);
        assert!(!leaf.in_at(6) && leaf.in_at(7) && !leaf.is_done(6));
        leaf.settle(6);
        assert_eq!(leaf.turns, [7]);
        leaf.settle(8);
        assert_eq!(leaf.turns, [7]);
    }

    /// Many places are looked at in one pass, in any order and several in one
    /// chunk, and each gets its own way up. Sabotages: give one the way of
    /// another; answer for the first ones only.
    #[test]
    fn red_team_many_places_at_once_are_each_proven() {
        let (_dir, vault) = vault();
        let owner = keys(1).user_id();
        for byte in 1..=7 {
            let chunk_bytes = vec![byte; 9_000 * usize::from(byte)];
            vault.put_chunk(owner, &chunk(byte), &chunk_bytes).unwrap();
        }
        let held = agree(&vault, 1, NOW);
        let mut offsets: Vec<u64> = (0..held.bytes).rev().step_by(1_500).collect();
        assert!(offsets.len() > 2 * super::SOUGHT_AT_ONCE);
        offsets.insert(3, held.bytes);
        let proofs = vault.prove_held(owner, held.epoch, &offsets).unwrap();
        assert_eq!(proofs.len(), offsets.len());
        for (which, (proof, offset)) in proofs.iter().zip(&offsets).enumerate() {
            let shown = proof.as_ref().is_some_and(|it| it.proves(&held, *offset));
            assert_eq!(shown, which != 3, "at {offset}");
        }
    }
}
