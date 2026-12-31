//! Who changed what, and when: each write and delete of the account's logs, by
//! the machine that signed it.
//!
//! Nothing is recorded for this either. The times are those of each machine's
//! own clock, as [`rewind`](super::rewind) reads them; a clock that was wrong
//! puts its changes at the wrong time, and none is left out for it.

use std::collections::{BTreeMap, HashMap};

use itsanas_crypto::DeviceId;

use super::each_body;
use crate::deletion;
use crate::error::Result;
use crate::oplog::{LogEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;

/// How far apart, in seconds, the two halves of a move are written.
pub(super) const ONE_MOVE: u64 = 120;
/// And what the end of a wait in the trash writes: the file and its marker.
const ONE_END: u64 = 5;

/// What was done to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Did {
    /// It is new, or back under a name that was free.
    Added,
    /// It holds something else.
    Edited,
    /// It has another name, or another folder.
    Moved,
    /// It waits in the trash.
    Trashed,
    /// It came back from the trash.
    Restored,
    /// It is gone from every machine.
    Deleted,
}

impl Did {
    /// Its name in a list a program reads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Edited => "edited",
            Self::Moved => "moved",
            Self::Trashed => "trashed",
            Self::Restored => "restored",
            Self::Deleted => "deleted",
        }
    }
}

/// One change of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    /// When, by the clock of the machine that did it.
    pub at: u64,
    /// Which machine.
    pub by: DeviceId,
    pub did: Did,
    pub path: String,
    /// The name it had, for one that moved.
    pub from: Option<String>,
    pub size: u64,
}

/// What a log says of a file, before it is known what that did.
struct Word {
    at: u64,
    by: DeviceId,
    sequence: u64,
    path: String,
    /// The content and its size, or `None` when it leaves.
    holds: Option<([u8; 32], u64)>,
    /// Whether this is about its wait in the trash.
    waits: bool,
}

/// Every change made since `since`, the newest first.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn activity(store: &Store, vault: &Vault, since: u64) -> Result<Vec<Act>> {
    let mut acts = acts(words(store, vault)?);
    acts.retain(|act| act.at >= since);
    acts.reverse();
    Ok(acts)
}

fn words(store: &Store, vault: &Vault) -> Result<Vec<Word>> {
    let mut said = Vec::new();
    for (device, _, _) in vault.heads_for(store.owner())? {
        if device == store.device_id() {
            continue;
        }
        // One that does not open is left out whole, as every listing does.
        let before = said.len();
        if !each_body(store, vault, device, |entries| {
            read(device, entries, &mut said);
        })? {
            said.truncate(before);
        }
    }
    let mine = store.device_id();
    store.each_segment(|envelope| {
        read(mine, store.open_segment(&envelope)?.entries, &mut said);
        Ok(())
    })?;
    read(mine, store.unsealed_entries()?, &mut said);
    let gone = super::private::Gone::of(store, vault)?;
    said.retain(|word| !gone.hides(&word.path, word.at));
    said.sort_by_key(|word| (word.at, word.by, word.sequence));
    Ok(said)
}

fn read(by: DeviceId, entries: Vec<LogEntry>, said: &mut Vec<Word>) {
    for entry in entries {
        let (path, holds) = match entry.operation {
            Operation::Upsert { path, entry } => (path, Some((entry.content_hash, entry.size))),
            Operation::Remove { path, .. } => (path, None),
        };
        let waiting = deletion::parse_marker(&path).map(|trashed| trashed.path);
        if waiting.is_none() && deletion::is_reserved(&path) {
            continue;
        }
        said.push(Word {
            at: entry.recorded_unix,
            by,
            sequence: entry.sequence,
            waits: waiting.is_some(),
            path: waiting.unwrap_or(path),
            holds,
        });
    }
}

/// Where a content left: which act says so, and which had brought it there.
type Left = BTreeMap<(DeviceId, [u8; 32]), Vec<(usize, usize)>>;

/// What `said` did, in its order.
fn acts(said: Vec<Word>) -> Vec<Act> {
    let mut there: HashMap<String, ([u8; 32], u64, usize)> = HashMap::new();
    let mut done: Vec<(Act, [u8; 32])> = Vec::new();
    let mut left = Left::new();
    let mut came: Vec<usize> = Vec::new();
    for word in said {
        let was = there.get(&word.path).copied();
        let brought = was.map_or(0, |(.., act)| act);
        let was = was.map(|(content, size, _)| (content, size));
        let (did, (content, size)) = match (word.waits, word.holds, was) {
            (true, Some(_), Some(was)) => (Did::Trashed, was),
            (true, None, Some(was)) => (Did::Restored, was),
            (false, Some(holds), None) => (Did::Added, holds),
            (false, Some(holds), Some(was)) if holds.0 != was.0 => (Did::Edited, holds),
            (false, None, Some(was)) => (Did::Deleted, was),
            // Written again as it was, or deleted by two machines.
            _ => continue,
        };
        match did {
            Did::Added | Did::Edited => {
                there.insert(word.path.clone(), (content, size, done.len()));
            }
            Did::Deleted => drop(there.remove(&word.path)),
            Did::Moved | Did::Trashed | Did::Restored => {}
        }
        match did {
            Did::Added => came.push(done.len()),
            Did::Deleted | Did::Trashed => {
                let of = left.entry((word.by, content)).or_default();
                of.push((done.len(), brought));
            }
            _ => {}
        }
        let act = Act {
            at: word.at,
            by: word.by,
            did,
            path: word.path,
            from: None,
            size,
        };
        done.push((act, content));
    }
    let mut dropped = join_moves(&mut done, &mut left, &came);
    drop_ends(&done, &mut dropped);
    done.into_iter()
        .zip(dropped)
        .filter_map(|((act, _), dropped)| (!dropped).then_some(act))
        .collect()
}

/// A content that leaves one name and comes under another, by one machine in
/// one go, moved. Which acts are said by another now.
fn join_moves(done: &mut [(Act, [u8; 32])], left: &mut Left, came: &[usize]) -> Vec<bool> {
    let mut dropped = vec![false; done.len()];
    for &at in came {
        let (act, content) = &done[at];
        // Empty files are all alike, and none of them moved for that.
        if act.size == 0 {
            continue;
        }
        let Some(from) = left.get_mut(&(act.by, *content)) else {
            continue;
        };
        // What left was there first, or it is this one that left later.
        let one = |(other, brought): &(usize, usize)| {
            *brought < at && done[*other].0.at.abs_diff(act.at) <= ONE_MOVE
        };
        let Some(found) = from.iter().position(one) else {
            continue;
        };
        let (other, _) = from.remove(found);
        let name = done[other].0.path.clone();
        dropped[other] = true;
        done[at].0.did = Did::Moved;
        done[at].0.from = Some(name);
    }
    dropped
}

/// The end of a wait in the trash takes the marker away with the file: nothing
/// came back then.
fn drop_ends(done: &[(Act, [u8; 32])], dropped: &mut [bool]) {
    let mut ended: HashMap<&str, Vec<u64>> = HashMap::new();
    for (act, _) in done {
        if act.did == Did::Deleted {
            ended.entry(&act.path).or_default().push(act.at);
        }
    }
    for ((act, _), dropped) in done.iter().zip(dropped) {
        let with = |at: &u64| at.abs_diff(act.at) <= ONE_END;
        if act.did == Did::Restored
            && ended
                .get(act.path.as_str())
                .is_some_and(|at| at.iter().any(with))
        {
            *dropped = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: u8 = 1;
    const PHONE: u8 = 2;

    fn device(which: u8) -> DeviceId {
        itsanas_crypto::DeviceKeys::from_seed(&itsanas_crypto::SecretBytes::new([which; 32]))
            .device_id()
    }

    fn word(at: u64, by: u8, path: &str, holds: Option<u8>) -> Word {
        Word {
            at,
            by: device(by),
            sequence: at,
            path: path.to_owned(),
            holds: holds.map(|content| ([content; 32], u64::from(content))),
            waits: false,
        }
    }

    fn waits(at: u64, by: u8, path: &str, into: bool) -> Word {
        Word {
            waits: true,
            ..word(at, by, path, into.then_some(0))
        }
    }

    fn said(words: Vec<Word>) -> Vec<(u64, Did, String)> {
        let acts = acts(words).into_iter();
        acts.map(|act| (act.at, act.did, act.path)).collect()
    }

    /// Each word by what the file was before it, not by what the log calls it:
    /// a file written again as it was is no change.
    #[test]
    fn a_change_is_told_by_what_was_there_before() {
        let acts = said(vec![
            word(10, LAPTOP, "a", Some(1)),
            word(20, PHONE, "a", Some(2)),
            word(30, LAPTOP, "a", Some(2)),
            waits(40, LAPTOP, "a", true),
            waits(50, PHONE, "a", false),
            word(400, PHONE, "a", None),
            word(410, LAPTOP, "a", None),
            word(900, LAPTOP, "a", Some(2)),
        ]);
        let acts: Vec<_> = acts.into_iter().map(|(at, did, _)| (at, did)).collect();
        assert_eq!(
            acts,
            [
                (10, Did::Added),
                (20, Did::Edited),
                (40, Did::Trashed),
                (50, Did::Restored),
                (400, Did::Deleted),
                (900, Did::Added),
            ]
        );
    }

    /// A move is one line, whichever half is written first, and only by one
    /// machine in one go; moved twice, it is two. The trash that ends says one
    /// thing.
    #[test]
    fn a_move_and_the_end_of_the_trash_are_one_line_each() {
        let moved = acts(vec![
            word(10, LAPTOP, "old", Some(1)),
            word(10, LAPTOP, "other", Some(3)),
            word(200, LAPTOP, "new", Some(1)),
            waits(201, LAPTOP, "old", true),
            word(500, PHONE, "copied", Some(3)),
            word(501, LAPTOP, "other", None),
        ]);
        let lines: Vec<_> = moved
            .iter()
            .map(|act| (act.did, act.path.as_str(), act.from.as_deref()))
            .collect();
        assert_eq!(
            lines[2..],
            [
                (Did::Moved, "new", Some("old")),
                (Did::Added, "copied", None),
                (Did::Deleted, "other", None),
            ]
        );
        let twice = acts(vec![
            word(10, LAPTOP, "a", Some(1)),
            word(11, LAPTOP, "b", Some(1)),
            word(12, LAPTOP, "a", None),
            word(13, LAPTOP, "c", Some(1)),
            word(14, LAPTOP, "b", None),
        ]);
        let from: Vec<_> = twice.iter().map(|act| act.from.as_deref()).collect();
        assert_eq!(from, [None, Some("a"), Some("b")]);
        let ended = said(vec![
            word(10, LAPTOP, "a", Some(1)),
            waits(20, LAPTOP, "a", true),
            waits(900, PHONE, "a", false),
            word(901, PHONE, "a", None),
        ]);
        let last: Vec<_> = ended.into_iter().map(|(_, did, _)| did).collect();
        assert_eq!(last, [Did::Added, Did::Trashed, Did::Deleted]);
    }
}
