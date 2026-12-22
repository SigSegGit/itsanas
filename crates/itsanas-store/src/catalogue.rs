//! Every file this account has, including the ones this device has not
//! downloaded.
//!
//! # The gap this closes
//!
//! A metadata-only sync round fetches, verifies and keeps the signed log
//! segments without downloading any content. Every operation it cannot complete
//! comes back *deferred* — nothing half-written, local state untouched, ask
//! again later.
//!
//! Which means the file is not in the index. `Store::list` does not report it,
//! and a client can show only what it has already downloaded. That is not the
//! behaviour anybody expects from a phone: everything should be listed, and
//! tapping one should fetch it.
//!
//! # Derived, not recorded
//!
//! The obvious implementation is a table updated as segments arrive. It would
//! be faster to read and it would drift, because it would be a second copy of
//! something the vault already holds — and the day the two disagree, the one
//! the user sees is the wrong one.
//!
//! So this walks the vault instead. It is read-only, it cannot be stale, and
//! there is no repair path to write because there is nothing to repair. The
//! cost is decoding the segment chain on each call, which is CPU and no
//! network.
//!
//! **That cost is O(history) and will need attention.** It is the same walk
//! `session::pull` already does on every content round and the same one
//! `drain_vault` does every daemon loop, so it is not a new class of problem —
//! it joins the queue behind pack files. A phone listing a few thousand
//! operations will not notice; a phone listing a million will.
//!
//! # What it deliberately does not do
//!
//! It does not write an index entry for an absent file. That would be faster
//! still and it would break the invariant the rest of the store leans on: a
//! listed file is a readable file. The conflict and delete logic both assume
//! that `stat` returning `Some` means the content can be opened, and quietly
//! making that untrue is the kind of change that produces a bug nobody can
//! locate six months later.

use std::collections::{BTreeMap, BTreeSet};

/// Most segments read from one device's chain in a single walk.
///
/// Not a tuning knob — a memory bound. `segments_for` returns a `Vec`, so an
/// unlimited walk materialises an entire history in RAM, which is the property
/// the rest of this crate spends real effort protecting. The same mistake was
/// already found once, in `blobs().addresses()`, by a benchmark.
///
/// A listing that hits this bound is incomplete, and says so through
/// [`Catalogue::complete`] rather than silently showing fewer files than exist.
/// Two hundred and fifty-six matches the network layer's per-request limit,
/// which exists for the same reason.
pub const MAX_SEGMENTS_WALKED: usize = 256;

use itsanas_crypto::{ChunkId, UserId};

use crate::error::Result;
use crate::oplog::{FileEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;
use crate::version::{CausalOrder, VersionVector};

/// Whether this device can open the file right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Downloaded. `Store::read_file` will return it.
    Local,
    /// Known to exist from a peer's log, and not downloaded.
    ///
    /// A client shows these and fetches on demand. Reading one fails until a
    /// content-moving sync round completes it.
    Absent,
}

/// One file, wherever this device stands with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// The logical path.
    pub path: String,
    /// Size in bytes, as the writing device recorded it.
    pub size: u64,
    /// When the writing device last modified it. Advisory: clocks lie.
    pub modified_unix: u64,
    /// Whether the content is here.
    pub presence: Presence,
    /// The whole-file hash the writing device recorded.
    pub content_hash: [u8; 32],
}

/// What the log says about one path, while the walk is in progress.
struct Latest {
    version: VersionVector,
    /// `None` for a delete.
    ///
    /// The whole entry rather than its size and date, because the chunk list is
    /// what turns "you have a file you have not downloaded" into "here it is".
    /// Keeping two walks -- one for listing and one for fetching -- is how the
    /// listing and the fetch come to disagree about what a path is.
    file: Option<FileEntry>,
    /// The concurrent versions that lost the path to `file`, of another
    /// content: each is a conflict copy wherever both are applied.
    aside: Vec<FileEntry>,
}

/// A listing, and whether it is the whole story.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    /// The files, sorted by path.
    pub files: Vec<Known>,
    /// Whether every log segment was read.
    ///
    /// False when a device's chain is longer than [`MAX_SEGMENTS_WALKED`]. The
    /// listing is then a prefix rather than the whole account, and a caller
    /// showing it to a person should say so — a short list presented as
    /// complete is how somebody concludes their files are gone.
    ///
    /// False as well when a chain was left out, see [`Self::left_out`].
    pub complete: bool,
    /// Other devices whose chain was left out of this listing, in id order,
    /// because one of its segments does not open under this account's key.
    ///
    /// A forgery -- a free device key signing under this account's id, which
    /// a vault keeps because it checks a signature and not membership -- or a
    /// sibling's segment damaged on this disk. Leaving the chain out keeps one
    /// such segment from failing every listing for good; naming it keeps the
    /// sibling's files, and its deletes, from vanishing without a word.
    pub left_out: Vec<itsanas_crypto::DeviceId>,
    /// Other devices of the account whose chain this machine holds less of
    /// than they signed in their presence ([`Store::behind`]): their last
    /// files and deletes are not in this listing yet. Makes it incomplete.
    pub behind: Vec<itsanas_crypto::DeviceId>,
}

/// Every file this account has, downloaded or not, sorted by path.
///
/// Combines what the index holds — which is by definition downloaded — with
/// what this device's vault knows from other devices' logs but has not applied.
///
/// A path that is both is reported once, as [`Presence::Local`]: having the
/// content beats knowing about it.
pub fn catalogue(store: &Store, vault: &Vault) -> Result<Catalogue> {
    let mut listed = catalogue_with_reserved(store, vault)?;
    // The account's own files (its deletion rules, its trash) are no one's to
    // open or delete: no listing shows them.
    listed
        .files
        .retain(|known| !crate::deletion::is_reserved(&known.path));
    Ok(listed)
}

/// The account's own files ([`crate::deletion::RESERVED`]), whether their
/// content is here or not: their path is all they say.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn reserved(store: &Store, vault: &Vault) -> Result<Vec<String>> {
    Ok(catalogue_with_reserved(store, vault)?
        .files
        .into_iter()
        .map(|known| known.path)
        .filter(|path| crate::deletion::is_reserved(path))
        .collect())
}

/// Make `word` the account's only choice under `prefix`: an empty file whose
/// path says it, and none of the others.
pub(crate) fn choose(store: &Store, vault: &Vault, prefix: &str, word: &str) -> Result<()> {
    for path in reserved(store, vault)?
        .iter()
        .filter(|path| path.starts_with(prefix))
    {
        remove_known(store, vault, path)?;
    }
    store.write_file(&format!("{prefix}{word}"), b"")?;
    store.flush_segment()?;
    Ok(())
}

fn catalogue_with_reserved(store: &Store, vault: &Vault) -> Result<Catalogue> {
    let owner = store.owner();
    let mine = store.device_id();

    let mut out: BTreeMap<String, Known> = BTreeMap::new();
    for path in store.list()? {
        let Some(entry) = store.stat(&path)? else {
            // Listed and then gone: another process collected it between the
            // two calls. Not an error, and not something to show.
            continue;
        };
        out.insert(
            path.clone(),
            Known {
                path,
                size: entry.size,
                modified_unix: entry.modified_unix,
                presence: Presence::Local,
                content_hash: entry.content_hash,
            },
        );
    }

    let Walk {
        latest: from_log,
        complete,
        left_out,
    } = walk_vault(store, vault, owner, mine)?;
    for (path, latest) in from_log {
        // Downloaded already. The vault may hold an older or a newer version;
        // either way this device can open the file, and a content round is what
        // resolves the difference.
        if out.contains_key(&path) {
            continue;
        }

        // The log's last word on this path is a delete. Nothing to show.
        let Some(entry) = &latest.file else {
            continue;
        };
        let (size, modified_unix, content_hash) =
            (entry.size, entry.modified_unix, entry.content_hash);

        // A delete recorded *here* that the remote edit did not see. The
        // asymmetry is deliberate and documented in `sync`: a delete concurrent
        // with an edit loses, so only a delete that demonstrably saw this
        // version keeps the file hidden.
        if let Some(tombstone) = store.tombstone(&path)?
            && matches!(
                tombstone.version.compare(&latest.version),
                CausalOrder::After | CausalOrder::Equal
            )
        {
            continue;
        }

        out.insert(
            path.clone(),
            Known {
                path,
                size,
                modified_unix,
                presence: Presence::Absent,
                content_hash,
            },
        );
    }

    // A chain shorter here than its device signed: a host served only its
    // start, or the rest is on no host met yet. Either way the listing is not
    // the account's, and says so instead of reading as complete.
    let behind: Vec<itsanas_crypto::DeviceId> = store
        .behind(vault)?
        .into_iter()
        .map(|(device, _, _)| device)
        .collect();
    Ok(Catalogue {
        files: out.into_values().collect(),
        complete: complete && behind.is_empty(),
        left_out,
        behind,
    })
}

/// The chunks a known-but-absent file is made of.
///
/// `None` when the account has no such live file. `Some` with the chunk ids in
/// order, which is what a caller needs to go and fetch exactly that file rather
/// than syncing the whole account -- the difference between opening one
/// document on a phone and downloading somebody's photo library.
///
/// Read from the same walk that produces the listing, so a path that appears in
/// `catalogue` cannot fail to resolve here.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn chunks_for(store: &Store, vault: &Vault, path: &str) -> Result<Option<Vec<ChunkId>>> {
    let owner = store.owner();
    let mine = store.device_id();
    let from_log = walk_vault(store, vault, owner, mine)?.latest;

    let Some(latest) = from_log.get(path) else {
        return Ok(None);
    };

    Ok(still_a_file(store, path, latest)?.map(|entry| entry.chunks.clone()))
}

/// Keep `path` here from chunks this device already holds, under another name
/// of the same content: nothing is fetched. False when the account has no such
/// live file, or a chunk of it is missing.
///
/// Without it, deleting that other name would let the last chunks of `path`
/// go from the one machine that answers for them.
///
/// # Errors
///
/// When the store or the vault cannot be read or written.
pub fn keep_from_here(store: &Store, vault: &Vault, path: &str) -> Result<bool> {
    if store.stat(path)?.is_some() {
        return Ok(true);
    }
    let from_log = walk_vault(store, vault, store.owner(), store.device_id())?.latest;
    let Some(latest) = from_log.get(path) else {
        return Ok(false);
    };
    let Some(entry) = still_a_file(store, path, latest)? else {
        return Ok(false);
    };
    if !entry.chunks.iter().all(|chunk| store.has_chunk(chunk)) {
        return Ok(false);
    }
    store.adopt_entry(path, entry)?;
    Ok(true)
}

/// Delete a file from the account, whether or not its content is here.
///
/// A file only listed has no index entry (a listing never writes one), so
/// [`Store::remove_file`] alone answers "no such file" for what the person is
/// looking at. Answers whether anything was deleted.
///
/// # Errors
///
/// When the store or the vault cannot be read or written.
pub fn remove_known(store: &Store, vault: &Vault, path: &str) -> Result<bool> {
    Ok(remove_known_many(store, vault, [path])? == 1)
}

/// [`remove_known`] for many paths, the vault walked once for all of them and
/// nothing sealed: the caller flushes once. A path named twice is deleted
/// once. Answers how many were deleted.
///
/// # Errors
///
/// When the store or the vault cannot be read or written.
pub fn remove_known_many<'a>(
    store: &Store,
    vault: &Vault,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<usize> {
    let paths: std::collections::BTreeSet<&str> = paths.into_iter().collect();
    // Removing one path writes an entry for that path only, so one walk
    // answers for every other path of the batch.
    let mut walked: Option<BTreeMap<String, Latest>> = None;
    let mut removed = 0;
    for path in paths {
        if store.stat(path)?.is_some() {
            removed += usize::from(store.remove_file(path)?);
            continue;
        }
        if walked.is_none() {
            walked = Some(walk_vault(store, vault, store.owner(), store.device_id())?.latest);
        }
        let Some(latest) = walked.as_ref().and_then(|from_log| from_log.get(path)) else {
            continue;
        };
        if still_a_file(store, path, latest)?.is_some() {
            removed += usize::from(store.remove_unheld(path, &latest.version)?);
        }
    }
    Ok(removed)
}

/// One version of a file, as some device's log wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// When it was written in the account, by its writer's clock. Not the
    /// file's own date: an older file put back in its place is its last version.
    pub recorded_unix: u64,
    /// Its size in bytes.
    pub size: u64,
    /// The device that wrote it.
    pub author: itsanas_crypto::DeviceId,
    /// Whether every chunk of it is on this machine, so it can come back from
    /// here.
    pub here: bool,
    /// Whether it is what the account shows now. None is, for a deleted file.
    pub current: bool,
    entry: FileEntry,
}

impl Version {
    /// The chunks that make this version: what must be here before it can
    /// come back.
    #[must_use]
    pub fn chunks(&self) -> &[ChunkId] {
        &self.entry.chunks
    }

    /// What names this version wherever it is listed, and whatever is listed
    /// beside it: [`bring_back_version`] takes it.
    #[must_use]
    pub fn id(&self) -> String {
        self.entry.version.key()
    }
}

/// Every version of `path` the account's logs hold, newest first: what the
/// file was before each edit, and before it was deleted.
///
/// Read from every chain in the vault and this device's own, as the listing
/// is. A version stays *here* until `itsanas gc` collects chunks no current
/// file uses; nothing collects them on its own.
///
/// # Errors
///
/// When the path is not valid, or the vault or the store cannot be read.
pub fn versions(store: &Store, vault: &Vault, path: &str) -> Result<Vec<Version>> {
    crate::path::validate(path)?;
    let owner = store.owner();
    let mine = store.device_id();
    let current = walk_vault(store, vault, owner, mine)?
        .latest
        .remove(path)
        .and_then(|latest| latest.file.map(|file| file.version));
    let held = store
        .stat(path)?
        .map(|entry| (entry.version, entry.content_hash));
    // Kept as read, segment by segment: only this path's writes stay in
    // memory, not the account's whole history.
    let mut found: Vec<Version> = Vec::new();
    let mut keep = |entries: Vec<crate::oplog::LogEntry>| {
        for entry in entries {
            let recorded_unix = entry.recorded_unix;
            let Operation::Upsert {
                path: written,
                entry,
            } = entry.operation
            else {
                continue;
            };
            if written != path
                || found
                    .iter()
                    .any(|known| known.entry.version == entry.version)
            {
                continue;
            }
            found.push(Version {
                recorded_unix,
                size: entry.size,
                author: entry.author,
                here: entry.chunks.iter().all(|chunk| store.has_chunk(chunk)),
                current: false,
                entry,
            });
        }
    };
    for (device, _, _) in vault.heads_for(owner)? {
        if device == mine {
            continue;
        }
        // A chain with a body that does not open under the account's key is
        // left out whole, as the listing leaves it out: one of its segments was
        // not written by the account, so none of its versions is believed.
        let Ok(bodies) = vault
            .segments_for(owner, device, None, MAX_SEGMENTS_WALKED)?
            .iter()
            .map(|envelope| store.open_segment(envelope))
            .collect::<Result<Vec<_>>>()
        else {
            continue;
        };
        for body in bodies {
            keep(body.entries);
        }
    }
    for envelope in store.segments()? {
        keep(store.open_segment(&envelope)?.entries);
    }
    keep(store.unsealed_entries()?);
    found.sort_by_key(|version| std::cmp::Reverse(version.recorded_unix));
    let is = |now: &VersionVector| found.iter().position(|one| one.entry.version == *now);
    let now = match &held {
        // The same content written apart on two machines is one file, whose
        // version has seen both and is in no log: its newest writing is it.
        Some((version, hash)) => is(version).or_else(|| {
            found.iter().position(|one| {
                one.entry.content_hash == *hash && version.dominates(&one.entry.version)
            })
        }),
        None => current.as_ref().and_then(is),
    };
    if let Some(now) = now {
        found[now].current = true;
        found.sort_by_key(|version| (std::cmp::Reverse(version.recorded_unix), !version.current));
    }
    Ok(found)
}

/// Make the version named `id` ([`Version::id`]) the current one, on every
/// machine: the file's content as it was then, dated now. False when that
/// version's chunks are not all on this machine, or there is no such version.
/// A name, not a position: an edit arriving between the list and the choice
/// moves every position, and the wrong version would go to every machine.
///
/// It replaces what the account shows, an edit or a delete alike, so a file
/// deleted for good comes back from any machine that still holds it.
///
/// # Errors
///
/// When the store cannot be read or written.
pub fn bring_back_version(store: &Store, vault: &Vault, path: &str, id: &str) -> Result<bool> {
    if crate::deletion::is_reserved(path) {
        return Err(crate::StoreError::InvalidPath(
            path.to_owned(),
            "one of the account's own files, which no one brings back",
        ));
    }
    let Some(chosen) = versions(store, vault, path)?
        .into_iter()
        .find(|version| version.id() == id)
    else {
        return Ok(false);
    };
    if !chosen.here {
        return Ok(false);
    }
    let seen = walk_vault(store, vault, store.owner(), store.device_id())?
        .latest
        .remove(path)
        .map(|latest| latest.version)
        .unwrap_or_default();
    store.bring_back(path, &chosen.entry, &seen)?;
    store.flush_segment()?;
    Ok(true)
}

/// What [`rename_known`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renamed {
    /// So many files moved: one for a file, every file under it for a folder.
    Moved(usize),
    /// Nothing of the account is at the old name, as a file or as a folder.
    NoSuchFile,
    /// The account already has a file at this new name: nothing was moved,
    /// since a rename that replaced it would delete it without a word.
    Taken(String),
    /// The file waits in the account's trash: it is put back first, and then
    /// it has a name to change.
    InTrash(String),
}

/// Give a file of the account a new name, or a folder (every file under
/// `from/`) a new place, on every machine.
///
/// The same content under the new name and a delete of the old, written in one
/// segment so a machine that applies one applies the other: a rename seen half
/// done would show the file twice or not at all. Nothing is read or uploaded
/// again, so a phone renames a file it has not downloaded, and the date stays
/// the file's own.
///
/// Every new name is checked before anything is written: one taken name moves
/// nothing.
///
/// # Errors
///
/// When a name is not a valid path or is one of the account's own files, or the
/// store cannot be read or written.
pub fn rename_known(store: &Store, vault: &Vault, from: &str, to: &str) -> Result<Renamed> {
    let from = from.trim_end_matches('/');
    let to = to.trim_end_matches('/');
    movable(from)?;
    movable(to)?;
    let listed: BTreeSet<String> = catalogue(store, vault)?
        .files
        .into_iter()
        .map(|known| known.path)
        .collect();
    let under = format!("{from}/");
    let moves: Vec<(String, String)> = if listed.contains(from) {
        vec![(from.to_owned(), to.to_owned())]
    } else {
        listed
            .iter()
            .filter_map(|path| {
                path.strip_prefix(&under)
                    .map(|rest| (path.clone(), format!("{to}/{rest}")))
            })
            .collect()
    };
    if moves.is_empty() {
        return Ok(Renamed::NoSuchFile);
    }
    if to == from || to.starts_with(&under) {
        // Into itself: every new name is under the old one.
        return Err(crate::StoreError::InvalidPath(
            to.to_owned(),
            "a folder cannot move into itself",
        ));
    }
    let trashed = crate::deletion::shared(store, vault)?;
    for (old, new) in &moves {
        if trashed.contains_key(old) {
            return Ok(Renamed::InTrash(old.clone()));
        }
        if listed.contains(new) || trashed.contains_key(new) {
            return Ok(Renamed::Taken(new.clone()));
        }
        crate::path::validate(new)?;
    }

    move_all(store, vault, &moves)?;
    Ok(Renamed::Moved(moves.len()))
}

/// Move files, each `(old, new)`, onto names that may be taken, as a file
/// manager does once the person said yes: the file there gets this content as
/// its newest version and keeps the ones before. A new name leaves the trash,
/// where it would hide the file. An old name the account no longer has is
/// passed over. Otherwise as [`rename_known`]; answers how many moved.
///
/// # Errors
///
/// As [`rename_known`].
pub fn rename_over(store: &Store, vault: &Vault, moves: &[(String, String)]) -> Result<usize> {
    for (old, new) in moves {
        movable(old)?;
        movable(new)?;
    }
    let names = moves.iter().map(|(_, new)| new.as_str()).collect();
    crate::deletion::take_markers(store, vault, &names)?;
    move_all(store, vault, moves)
}

fn movable(path: &str) -> Result<()> {
    crate::path::validate(path)?;
    if crate::deletion::is_reserved(path) {
        return Err(crate::StoreError::InvalidPath(
            path.to_owned(),
            "one of the account's own files, which no one renames",
        ));
    }
    Ok(())
}

fn move_all(store: &Store, vault: &Vault, moves: &[(String, String)]) -> Result<usize> {
    let from_log = walk_vault(store, vault, store.owner(), store.device_id())?.latest;
    let mut done = 0;
    for (old, new) in moves.iter().filter(|(old, new)| old != new) {
        let seen = from_log.get(new).map(|latest| &latest.version);
        if let Some(entry) = store.stat(old)? {
            store.place(new, &entry, true, seen)?;
            store.remove_file(old)?;
        } else if let Some(latest) = from_log.get(old)
            && let Some(entry) = still_a_file(store, old, latest)?
        {
            // Held here, the replaced content would go on showing as the file.
            store.remove_file(new)?;
            store.place(new, entry, false, seen)?;
            store.remove_unheld(old, &latest.version)?;
        } else {
            continue;
        }
        done += 1;
    }
    store.flush_segment()?;
    Ok(done)
}

/// The chunks of many known-but-absent files, from a single walk.
///
/// Paths the account does not have are silently absent from the answer rather
/// than an error: the caller is naming what it would like, and a file deleted
/// between the listing and this call is an ordinary race.
///
/// # Why not `chunks_for` in a loop
///
/// Each call walks every segment of every other device's chain. A device
/// deciding what to fetch names as many files as its budget holds, so the loop
/// is O(files x history) on the one class of machine -- a phone -- least able to
/// afford it. This is O(history).
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn chunks_for_all(
    store: &Store,
    vault: &Vault,
    paths: &BTreeSet<String>,
) -> Result<BTreeSet<ChunkId>> {
    if paths.is_empty() {
        return Ok(BTreeSet::new());
    }

    let owner = store.owner();
    let mine = store.device_id();
    let from_log = walk_vault(store, vault, owner, mine)?.latest;

    let mut wanted = BTreeSet::new();
    for path in paths {
        let Some(latest) = from_log.get(path) else {
            continue;
        };
        if let Some(entry) = still_a_file(store, path, latest)? {
            wanted.extend(entry.chunks.iter().copied());
        }
    }
    Ok(wanted)
}

/// The chunks of every live file of the account that this device does not hold.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn chunks_not_held(store: &Store, vault: &Vault) -> Result<BTreeSet<ChunkId>> {
    let mut needed = BTreeSet::new();
    for (path, latest) in walk_vault(store, vault, store.owner(), store.device_id())?.latest {
        if store.stat(&path)?.is_none()
            && let Some(entry) = still_a_file(store, &path, &latest)?
        {
            needed.extend(entry.chunks.iter().copied());
        }
    }
    Ok(needed)
}

/// The log's last word on `path`, unless a local delete supersedes it.
///
/// A delete recorded here that the remote edit did not see loses, exactly as it
/// does in [`catalogue`] and in the merge engine: a delete concurrent with an
/// edit is resolved in favour of the edit, because an unexpected file costs a
/// second to remove again and a lost edit is unrecoverable. Written once and
/// called from each place that asks, because three copies of a rule is three
/// answers to one question.
fn still_a_file<'a>(
    store: &Store,
    path: &str,
    latest: &'a Latest,
) -> Result<Option<&'a FileEntry>> {
    let Some(entry) = &latest.file else {
        return Ok(None);
    };

    if let Some(tombstone) = store.tombstone(path)?
        && matches!(
            tombstone.version.compare(&latest.version),
            CausalOrder::After | CausalOrder::Equal
        )
    {
        return Ok(None);
    }

    Ok(Some(entry))
}

/// A conflict copy the account's logs imply and this machine does not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictCopy {
    /// Where the engine would put it ([`crate::conflict::sibling_path`]).
    pub path: String,
    /// The version that lost its path.
    pub entry: FileEntry,
}

/// The conflict copies applying the logs here would make, that are neither
/// here nor deleted or edited since.
///
/// No log names them, so no listing does: a machine with a limit that did not
/// count them made them again after each time it let them go (2026-12-13, a
/// phone set up again wrote every file a second time, and 830 files went
/// round for ever).
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn conflict_copies(store: &Store, vault: &Vault) -> Result<Vec<ConflictCopy>> {
    let latest = walk_vault(store, vault, store.owner(), store.device_id())?.latest;
    let mut copies = Vec::new();
    for (path, known) in &latest {
        for entry in &known.aside {
            let (author, sequence) = entry.authorship();
            let copy = crate::conflict::sibling_path(path, author, sequence);
            let settled = store
                .tombstone(&copy)?
                .is_some_and(|gone| gone.version.dominates(&entry.version));
            if settled || latest.contains_key(&copy) || store.stat(&copy)?.is_some() {
                continue;
            }
            copies.push(ConflictCopy {
                path: copy,
                entry: entry.clone(),
            });
        }
    }
    Ok(copies)
}

/// How many files are known but not downloaded.
///
/// For a status line, without building the whole list.
pub fn absent_count(store: &Store, vault: &Vault) -> Result<usize> {
    Ok(catalogue(store, vault)?
        .files
        .into_iter()
        .filter(|known| known.presence == Presence::Absent)
        .count())
}

/// The last word each path gets across every log this device can read.
///
/// # Including this device's own
///
/// The obvious version walked only *other* devices' chains, on the reasoning
/// that the index is the authority for anything this machine wrote. That stopped
/// being true the day a device could let go of content: a file this device
/// created and then released has no index entry and no entry in anybody else's
/// chain either, so it vanished from its own listing entirely and `itsanas get`
/// answered "no such file" for a file two other machines were holding.
///
/// Found by running it, not by reading it: a 200 KiB file put on a Raspberry Pi
/// with a 300 KiB limit, pushed to two hosts, released as designed, and then
/// absent from `itsanas ls` on the machine that had made it.
fn walk_vault(
    store: &Store,
    vault: &Vault,
    owner: UserId,
    mine: itsanas_crypto::DeviceId,
) -> Result<Walk> {
    let mut latest: BTreeMap<String, Latest> = BTreeMap::new();
    let mut complete = true;
    let mut left_out = Vec::new();

    for (device, _, _) in vault.heads_for(owner)? {
        if device == mine {
            continue;
        }

        let segments = vault.segments_for(owner, device, None, MAX_SEGMENTS_WALKED)?;
        if segments.len() == MAX_SEGMENTS_WALKED {
            // Possibly truncated. Reported rather than guessed at: the
            // alternative is a listing that is quietly short.
            complete = false;
        }

        // A body that does not open under the account's key was not written by
        // it: a free device key signing under this account id, which any vault
        // keeps because it checks a signature and not membership. That chain is
        // left out whole, as the pull leaves it out, or one forgery fails every
        // listing and every on-demand open for good. Left out *and said*: a
        // genuine sibling's segment damaged on this disk lands here too, and
        // its files and deletes must not vanish from a listing calling itself
        // complete.
        let Ok(bodies) = segments
            .iter()
            .map(|envelope| store.open_segment(envelope))
            .collect::<Result<Vec<_>>>()
        else {
            complete = false;
            left_out.push(device);
            continue;
        };
        fold(bodies, &mut latest);
    }

    // And this device's own chain, for the same reason and with the same bound.
    let mine = store.segments()?;
    let mine = if mine.len() > MAX_SEGMENTS_WALKED {
        complete = false;
        mine[mine.len() - MAX_SEGMENTS_WALKED..].to_vec()
    } else {
        mine
    };
    // Strict here: this device's own chain failing to open is its own disk or
    // key gone wrong, not a stranger's word, and a listing should say so.
    let mine = mine
        .iter()
        .map(|envelope| store.open_segment(envelope))
        .collect::<Result<Vec<_>>>()?;
    fold(mine, &mut latest);

    // Including what this device has written and not yet announced. A file
    // written and released before the next flush would otherwise be in no log
    // this walk reads, which is the same disappearance by a narrower door.
    for entry in store.unsealed_entries()? {
        let (path, file) = match &entry.operation {
            Operation::Upsert { path, entry } => (path.clone(), Some(entry.clone())),
            Operation::Remove { path, .. } => (path.clone(), None),
        };
        let version = entry.operation.version().clone();
        record(&mut latest, path, version, file);
    }

    left_out.sort_unstable();
    Ok(Walk {
        latest,
        complete,
        left_out,
    })
}

/// What one walk of the vault found.
struct Walk {
    /// The last word on each path.
    latest: BTreeMap<String, Latest>,
    /// Whether every segment was read: see [`Catalogue::complete`].
    complete: bool,
    /// Chains left out because a segment does not open: see [`Catalogue::left_out`].
    left_out: Vec<itsanas_crypto::DeviceId>,
}

/// Apply a run of opened segments to the running answer.
fn fold(bodies: Vec<crate::oplog::SegmentBody>, latest: &mut BTreeMap<String, Latest>) {
    for body in bodies {
        for entry in body.entries {
            let (path, file) = match &entry.operation {
                Operation::Upsert { path, entry } => (path.clone(), Some(entry.clone())),
                Operation::Remove { path, .. } => (path.clone(), None),
            };
            let version = entry.operation.version().clone();
            record(latest, path, version, file);
        }
    }
}

/// Keep the operation that should decide what a listing shows.
fn record(
    latest: &mut BTreeMap<String, Latest>,
    path: String,
    version: VersionVector,
    file: Option<FileEntry>,
) {
    match latest.get_mut(&path) {
        None => {
            latest.insert(
                path,
                Latest {
                    version,
                    file,
                    aside: Vec::new(),
                },
            );
        }
        Some(held) => {
            // A version another has seen is no conflict any more.
            held.aside
                .retain(|lost| version.compare(&lost.version) != CausalOrder::After);
            record_over(held, version, file);
        }
    }
}

/// [`record`], where the path is already known.
fn record_over(held: &mut Latest, version: VersionVector, file: Option<FileEntry>) {
    match version.compare(&held.version) {
        CausalOrder::After => {
            held.version = version;
            held.file = file;
        }
        CausalOrder::Before | CausalOrder::Equal => {}
        // Concurrent. A delete racing an edit loses, because an unexpected
        // file costs a second and a lost edit is unrecoverable — the same
        // asymmetry the merge engine applies. So if either side is a file,
        // the listing shows a file.
        CausalOrder::Concurrent => {
            let Some(incoming) = file else {
                return;
            };
            let Some(had) = held.file.as_ref() else {
                held.version = version;
                held.file = Some(incoming);
                return;
            };
            // Two edits: the one the engine puts at the path, or the
            // listing would name a version no machine shows there.
            let same = had.content_hash == incoming.content_hash;
            let wins = crate::conflict::wins_original_path(incoming.authorship(), had.authorship());
            let lost = if wins {
                held.file.replace(incoming)
            } else {
                Some(incoming)
            };
            if same {
                held.version.merge(&version);
            } else {
                if wins {
                    held.version = version;
                }
                held.aside.extend(lost);
            }
        }
    }
}
