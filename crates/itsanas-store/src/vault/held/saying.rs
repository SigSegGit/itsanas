//! How a statement is made, a little at a time, and shown again without
//! reading every leaf.
//!
//! A large vault on a small machine takes minutes to go through, and whoever
//! asks waits seconds: each call goes on from where the last one stopped. The
//! tree is kept above every [`GROUP`] leaves ([`GROUPS`]), so a piece is shown
//! with the leaves of its own group and those, whatever is held.

use std::time::{Duration, Instant};

use itsanas_crypto::held::{Held, SaidHeld, Span, Step, Tree};
use itsanas_crypto::{ChunkId, DeviceId, UserId};
use redb::{ReadableTable, TableDefinition};

use super::super::{
    CHUNKS, EVICTABLE, Vault, chunk_from_key, chunk_key, chunk_range_end, eviction::mark_stands,
};
use super::{LEAVES, Leaf, Stated, Statement, leaf_of_stored, read, written};
use crate::error::Result;

/// `owner ‖ statement` → the [`Span`] of each [`GROUP`] leaves it counts, in
/// order.
pub(in crate::vault) const GROUPS: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("vault_statement_groups");

/// Leaves under one kept span: a power of two, so that the tree is the same as
/// without.
const GROUP: usize = if cfg!(test) { 4 } else { 1024 };

/// How long one call goes on: whoever asks waits thirty seconds for a word,
/// and other owners wait behind.
pub(super) const SLICE: Duration = Duration::from_secs(2);

/// Bytes read at most by one call, to make the leaves of chunks that came
/// before the owner asked.
const READ_PER_CALL: u64 = 32 << 20;

/// Rows gone through between two looks at the clock.
const ROWS: usize = if cfg!(test) { 2 } else { 4096 };

/// The chunk that holds a byte looked for: its address, where in it that byte
/// is, and the way up from the chunk.
type Found = (ChunkId, u64, Vec<Step>);

/// A statement being made, after statement `last` was.
#[derive(Debug)]
pub(in crate::vault) struct Work {
    last: u32,
    /// The first chunk not looked at yet.
    from: ChunkId,
    doing: Doing,
}

#[derive(Debug)]
enum Doing {
    /// Putting the leaves right; whether any came or went.
    Comparing(bool),
    /// Making the tree of statement `last`.
    Climbing(Climb),
}

#[derive(Debug, Default)]
struct Climb {
    groups: Vec<Span>,
    group: Tree,
    leaves: usize,
}

impl Climb {
    fn push(&mut self, leaf: Span) {
        self.group.push(leaf);
        self.leaves += 1;
        if self.leaves == GROUP {
            self.close();
        }
    }

    fn close(&mut self) {
        self.leaves = 0;
        let group = std::mem::take(&mut self.group).finish();
        self.groups.extend(group.map(|(span, _)| span));
    }
}

const FIRST: ChunkId = ChunkId::from_bytes([0; 32]);

impl Work {
    fn after(statement: &Statement) -> Self {
        // One that was begun and never said, as after a crash, is finished.
        let begun = statement.last > 0 && statement.said.is_none();
        Self {
            last: statement.last,
            from: FIRST,
            doing: if begun {
                Doing::Climbing(Climb::default())
            } else {
                Doing::Comparing(false)
            },
        }
    }
}

/// What one stretch of an owner's chunks has to put right.
#[derive(Default)]
struct Wrong {
    /// Held or not, against what the leaf says.
    turned: Vec<ChunkId>,
    /// Leaves nothing needs any more.
    done: Vec<ChunkId>,
    /// Chunks without a leaf.
    unread: Vec<ChunkId>,
    /// Whether a leaf already says that its chunk came or went.
    changed: bool,
    /// Where the next stretch begins.
    next: Option<ChunkId>,
}

fn group_key(owner: UserId, epoch: u32) -> [u8; 36] {
    let mut key = [0; 36];
    key[..32].copy_from_slice(owner.as_bytes().as_slice());
    key[32..].copy_from_slice(&epoch.to_be_bytes());
    key
}

/// Forget the groups of every statement to `owner` but those of `kept`.
pub(super) fn forget_groups(
    txn: &redb::WriteTransaction,
    owner: UserId,
    kept: &[u32],
) -> Result<()> {
    let (low, high) = (group_key(owner, 0), group_key(owner, u32::MAX));
    txn.open_table(GROUPS)?
        .retain_in(low.as_slice()..=high.as_slice(), |key, _| {
            kept.iter().any(|epoch| key == group_key(owner, *epoch))
        })?;
    Ok(())
}

type Works<'a> = std::sync::MutexGuard<'a, std::collections::BTreeMap<UserId, Work>>;

impl Vault {
    pub(super) fn saying(&self) -> Works<'_> {
        self.works
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// [`Self::state_held`], for `slice` at most.
    pub(super) fn state_within(
        &self,
        slice: Duration,
        (owner, device, now): (UserId, DeviceId, u64),
        sign: impl FnOnce(Held) -> SaidHeld,
    ) -> Result<Stated> {
        let until = Instant::now() + slice;
        let mut works = self.saying();
        let mut statement = match self.statement(owner)? {
            Some(statement) => statement,
            None => self.restate(owner, |statement| statement.begun = now)?,
        };
        let mut work = works
            .remove(&owner)
            .filter(|work| work.last == statement.last)
            .unwrap_or_else(|| Work::after(&statement));
        let mut read = 0;
        loop {
            let next = match &mut work.doing {
                Doing::Comparing(changed) => {
                    let mut wrong = self.compare_leaves(owner, &statement, work.from, now)?;
                    if let Some(left) = self.read_leaves(owner, &wrong, &mut read)? {
                        wrong.next = Some(left);
                    }
                    self.put_right(owner, &wrong)?;
                    *changed |= wrong.changed;
                    wrong.next
                }
                Doing::Climbing(climb) => self.climb(owner, (work.last, work.from), climb)?,
            };
            if let Some(next) = next {
                work.from = next;
            } else {
                match work.doing {
                    // Nothing came or went since the last one said.
                    Doing::Comparing(false) => {
                        let agreed = statement.agreed();
                        return Ok(Stated {
                            said: statement.said.filter(|said| said.held.epoch != agreed),
                            agreed: statement.agreed,
                            reading: false,
                        });
                    }
                    Doing::Comparing(true) => {
                        // First the number, so that what comes from here on
                        // is of the next.
                        statement = self.restate(owner, |statement| {
                            statement.last += 1;
                            statement.said = None;
                        })?;
                        work = Work::after(&statement);
                    }
                    Doing::Climbing(climb) => {
                        let held = Held {
                            owner,
                            device,
                            epoch: work.last,
                            root: [0; 32],
                            bytes: 0,
                            begun_unix: statement.begun,
                        };
                        return self.say(held, climb, sign);
                    }
                }
            }
            if read >= READ_PER_CALL || Instant::now() >= until {
                works.insert(owner, work);
                return Ok(Stated {
                    agreed: statement.agreed,
                    said: None,
                    reading: true,
                });
            }
        }
    }

    /// Sign what was climbed, and keep what shows it.
    fn say(
        &self,
        held: Held,
        mut climb: Climb,
        sign: impl FnOnce(Held) -> SaidHeld,
    ) -> Result<Stated> {
        climb.close();
        let mut top = Tree::default();
        for group in &climb.groups {
            top.push(*group);
        }
        // Said of nothing too: signed, it is what lets go of the last chunks.
        let (root, bytes) = top
            .finish()
            .map_or(([0; 32], 0), |(whole, _)| (whole.hash, whole.bytes));
        let (owner, epoch) = (held.owner, held.epoch);
        let said = sign(Held {
            root,
            bytes,
            ..held
        });
        let agreed = self.statement(owner)?.map_or(0, |told| told.agreed());
        let txn = self.db.begin_write()?;
        forget_groups(&txn, owner, &[agreed])?;
        txn.open_table(GROUPS)?.insert(
            group_key(owner, epoch).as_slice(),
            written(&climb.groups)?.as_slice(),
        )?;
        txn.commit()?;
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

    /// Add to `climb` the leaves statement `epoch` counts, `from` one on;
    /// where to go on from.
    fn climb(
        &self,
        owner: UserId,
        (epoch, from): (u32, ChunkId),
        climb: &mut Climb,
    ) -> Result<Option<ChunkId>> {
        let txn = self.db.begin_read()?;
        let leaves = txn.open_table(LEAVES)?;
        let (low, high) = (chunk_key(owner, &from), chunk_range_end(owner));
        for (row, entry) in leaves.range(low.as_slice()..=high.as_slice())?.enumerate() {
            let (key, leaf) = entry?;
            let Some(address) = chunk_from_key(key.value()) else {
                continue;
            };
            if row == ROWS {
                return Ok(Some(address));
            }
            let leaf: Leaf = read(leaf.value())?;
            if leaf.in_at(epoch) {
                climb.push(Span::chunk(&address, leaf.bytes, &leaf.pieces));
            }
        }
        Ok(None)
    }

    /// The chunk that holds each of the bytes at `seek` in statement `epoch`,
    /// and the way up from it.
    pub(super) fn find_held(
        &self,
        owner: UserId,
        epoch: u32,
        seek: &[u64],
    ) -> Result<Vec<Option<Found>>> {
        let txn = self.db.begin_read()?;
        let mut found = vec![None; seek.len()];
        let groups: Vec<Span> = match txn
            .open_table(GROUPS)?
            .get(group_key(owner, epoch).as_slice())?
        {
            Some(groups) => read(groups.value())?,
            None => return Ok(found),
        };
        let leaves = txn.open_table(LEAVES)?;
        let mut top = Tree::seeking(seek);
        for group in groups {
            let hits = top.push(group);
            if hits.is_empty() {
                continue;
            }
            let inside: Vec<u64> = hits.iter().map(|(_, at)| *at).collect();
            let mut tree = Tree::seeking(&inside);
            let mut chunks = vec![None; hits.len()];
            let [low, high] = group
                .ends()
                .map(|end| chunk_key(owner, &ChunkId::from_bytes(end)));
            for row in leaves.range(low.as_slice()..=high.as_slice())? {
                let (key, leaf) = row?;
                let leaf: Leaf = read(leaf.value())?;
                let Some(address) = chunk_from_key(key.value()).filter(|_| leaf.in_at(epoch))
                else {
                    continue;
                };
                for (which, at) in tree.push(Span::chunk(&address, leaf.bytes, &leaf.pieces)) {
                    chunks[which] = Some((address, at));
                }
            }
            let ways = tree.finish().map(|(_, ways)| ways).unwrap_or_default();
            for (((which, _), chunk), way) in hits.into_iter().zip(chunks).zip(ways) {
                found[which] = chunk.map(|(address, at)| (address, at, way));
            }
        }
        let above = top.finish().map(|(_, ways)| ways).unwrap_or_default();
        for (found, above) in found.iter_mut().zip(above) {
            if let Some((_, _, way)) = found {
                way.extend(above);
            }
        }
        Ok(found)
    }

    /// Where the leaves and the chunks held differ, for a stretch of them
    /// `from` one on: both tables have the same keys in the same order.
    fn compare_leaves(
        &self,
        owner: UserId,
        statement: &Statement,
        from: ChunkId,
        now: u64,
    ) -> Result<Wrong> {
        let txn = self.db.begin_read()?;
        let (chunks, leaves) = (txn.open_table(CHUNKS)?, txn.open_table(LEAVES)?);
        let marks = txn.open_table(EVICTABLE)?;
        let (low, high) = (chunk_key(owner, &from), chunk_range_end(owner));
        let mut held = chunks.range(low.as_slice()..=high.as_slice())?;
        let mut told = leaves.range(low.as_slice()..=high.as_slice())?;
        let mut wrong = Wrong::default();
        let (mut chunk, mut leaf) = (held.next().transpose()?, told.next().transpose()?);
        let mut rows = 0;
        loop {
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
            if rows == ROWS {
                wrong.next = Some(address);
                break;
            }
            rows += 1;
            let is_here = here == Some(address);
            // One the owner released is as good as gone.
            let stays = is_here
                && !marks
                    .get(chunk_key(owner, &address).as_slice())?
                    .is_some_and(|at| mark_stands(at.value(), now));
            if there == Some(address) {
                if let Some((_, row)) = &leaf {
                    let row: Leaf = read(row.value())?;
                    let since = row.turns.last().is_some_and(|turn| *turn > statement.last);
                    if row.is_in() != stays {
                        wrong.turned.push(address);
                        // Turned back, it is as it was.
                        wrong.changed |= !since;
                    } else if !is_here && row.is_done(statement.agreed()) {
                        wrong.done.push(address);
                    } else {
                        wrong.changed |= since;
                    }
                }
                leaf = told.next().transpose()?;
            } else if stays {
                wrong.unread.push(address);
                wrong.changed = true;
            }
            if is_here {
                chunk = held.next().transpose()?;
            }
        }
        Ok(wrong)
    }

    /// Make the leaves of the chunks that have none, until `read` is what one
    /// call may read; the first one left for another.
    fn read_leaves(&self, owner: UserId, wrong: &Wrong, read: &mut u64) -> Result<Option<ChunkId>> {
        let mut made = Vec::new();
        let mut left = None;
        for address in &wrong.unread {
            if *read >= READ_PER_CALL {
                left = Some(*address);
                break;
            }
            if let Some(chunk) = self.get_chunk(owner, address)? {
                *read += chunk.len() as u64;
                made.push((address, chunk));
            }
        }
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
}
