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
//! cost is decoding the segment chains, O(history) of CPU and no network, once
//! for each change of a log: the last walk is kept in memory until then
//! (`catalogue/walk.rs`).
//!
//! # What it deliberately does not do
//!
//! It does not write an index entry for an absent file. That would be faster
//! still and it would break the invariant the rest of the store leans on: a
//! listed file is a readable file. The conflict and delete logic both assume
//! that `stat` returning `Some` means the content can be opened, and quietly
//! making that untrue is the kind of change that produces a bug nobody can
//! locate six months later.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use itsanas_crypto::ChunkId;

use crate::error::Result;
use crate::oplog::{FileEntry, LogEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;
use crate::version::{CausalOrder, VersionVector};

pub mod activity;
pub mod compared;
pub(crate) mod dating;
mod following;
mod leftovers;
pub(crate) mod past;
pub mod rewind;
pub mod sample;
pub mod taking_over;
pub mod waiting;
mod walk;

pub use following::follow_edits;
pub use leftovers::{Leftovers, settle_leftovers};
pub use walk::HeldListing;
pub(crate) use walk::Kept;
use walk::{Latest, Walk, each_body, walk_vault};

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

/// A listing, and whether it is the whole story.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalogue {
    /// The files, sorted by path.
    pub files: Vec<Known>,
    /// Whether every log segment was read.
    ///
    /// False when a chain was left out ([`Self::left_out`]) or is shorter here
    /// than its device signed ([`Self::behind`]). A caller showing the listing
    /// to a person should say so: a short list presented as complete is how
    /// somebody concludes their files are gone.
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

/// Those of [`reserved`] that start with `prefix`, without listing the whole
/// account: asked at every request about a shared folder.
pub(crate) fn reserved_under(store: &Store, vault: &Vault, prefix: &str) -> Result<Vec<String>> {
    let mut found: BTreeSet<String> = store.paths_under(prefix)?.into_iter().collect();
    let walk = walk_vault(store, vault)?;
    let named = walk.latest.range(prefix.to_owned()..);
    for (path, latest) in named.take_while(|(path, _)| path.starts_with(prefix)) {
        if !found.contains(path) && still_a_file(store, path, latest)?.is_some() {
            found.insert(path.clone());
        }
    }
    Ok(found.into_iter().collect())
}

/// Make `word` the account's only choice under `prefix`: an empty file whose
/// path says it, and none of the others.
pub(crate) fn choose(store: &Store, vault: &Vault, prefix: &str, word: &str) -> Result<()> {
    for path in reserved_under(store, vault, prefix)? {
        remove_known(store, vault, &path)?;
    }
    store.write_file(&format!("{prefix}{word}"), b"")?;
    store.flush_segment()?;
    Ok(())
}

fn catalogue_with_reserved(store: &Store, vault: &Vault) -> Result<Catalogue> {
    let mut out: BTreeMap<String, Known> = BTreeMap::new();
    for (path, entry) in store.entries()? {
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

    let walk = walk_vault(store, vault)?;
    for (path, latest) in &walk.latest {
        // Downloaded already. The vault may hold an older or a newer version;
        // either way this device can open the file, and a content round is what
        // resolves the difference.
        if out.contains_key(path) {
            continue;
        }

        let Some(entry) = still_a_file(store, path, latest)? else {
            continue;
        };
        let (size, modified_unix, content_hash) =
            (entry.size, entry.modified_unix, entry.content_hash);
        out.insert(
            path.clone(),
            Known {
                path: path.clone(),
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
        complete: walk.complete && behind.is_empty(),
        left_out: walk.left_out.clone(),
        behind,
    })
}

/// What [`catalogue`] says of `path` alone, without listing the account.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn known_at(store: &Store, vault: &Vault, path: &str) -> Result<Option<Known>> {
    if crate::deletion::is_reserved(path) {
        return Ok(None);
    }
    let known = |entry: &FileEntry, presence| Known {
        path: path.to_owned(),
        size: entry.size,
        modified_unix: entry.modified_unix,
        presence,
        content_hash: entry.content_hash,
    };
    if let Some(entry) = store.stat(path)? {
        return Ok(Some(known(&entry, Presence::Local)));
    }
    let walk = walk_vault(store, vault)?;
    let Some(latest) = walk.latest.get(path) else {
        return Ok(None);
    };
    Ok(still_a_file(store, path, latest)?.map(|entry| known(entry, Presence::Absent)))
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
    let from_log = &walk_vault(store, vault)?.latest;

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
    let seen = store.version_at(path)?;
    if store.stat(path)?.is_some() {
        return Ok(true);
    }
    let from_log = &walk_vault(store, vault)?.latest;
    let Some(latest) = from_log.get(path) else {
        return Ok(false);
    };
    let Some(entry) = still_a_file(store, path, latest)? else {
        return Ok(false);
    };
    if !entry.chunks.iter().all(|chunk| store.has_chunk(chunk)) {
        return Ok(false);
    }
    // Written here since it was looked for, it is here all the same.
    Ok(store.adopt(&[(path, &seen, entry)])? || store.stat(path)?.is_some())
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
    let mut walked: Option<Arc<Walk>> = None;
    let mut removed = 0;
    for path in paths {
        if store.stat(path)?.is_some() {
            removed += usize::from(store.remove_file(path)?);
            continue;
        }
        if walked.is_none() {
            walked = Some(walk_vault(store, vault)?);
        }
        let Some(latest) = walked.as_ref().and_then(|walk| walk.latest.get(path)) else {
            continue;
        };
        if still_a_file(store, path, latest)?.is_some() {
            after_what_lost(store, path, latest)?;
            removed += usize::from(store.remove_unheld(path, &latest.version)?);
        }
    }
    Ok(removed)
}

/// Have what is written next at `path`, which this device only lists, come
/// after the versions that lost the path too ([`Store::note_set_aside`]): it
/// never applied the conflict, so nothing noted them.
fn after_what_lost(store: &Store, path: &str, latest: &Latest) -> Result<()> {
    for lost in &latest.aside {
        store.note_set_aside(path, lost)?;
    }
    Ok(())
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
    let current = walk_vault(store, vault)?
        .latest
        .get(path)
        .and_then(|latest| latest.file.as_ref().map(|file| file.version.clone()));
    let held = store
        .stat(path)?
        .map(|entry| (entry.version, entry.content_hash));
    // Kept as read, segment by segment: only this path's writes stay in
    // memory, not the account's whole history.
    let mut found: Vec<Version> = Vec::new();
    each_chain(
        store,
        vault,
        |entries| {
            let mut here = Vec::new();
            keep_versions(store, path, entries, &mut here);
            here
        },
        &mut found,
    )?;
    found.sort_by_key(|version| std::cmp::Reverse(version.recorded_unix));
    // Two machines that named the same copy wrote one version of it.
    let mut seen = std::collections::BTreeSet::new();
    found.retain(|version| seen.insert(version.id()));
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

/// Add to `found` the versions of `path` that `entries` write, each once.
fn keep_versions(store: &Store, path: &str, entries: Vec<LogEntry>, found: &mut Vec<Version>) {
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
    let walk = walk_vault(store, vault)?;
    let latest = walk.latest.get(path);
    if let Some(latest) = latest {
        after_what_lost(store, path, latest)?;
    }
    let seen = latest
        .map(|latest| latest.version.clone())
        .unwrap_or_default();
    store.bring_back(path, &chosen.entry, &seen, crate::now_unix())?;
    store.flush_segment()?;
    Ok(true)
}

/// Read every log here, unsealed entries last, adding to `found` what `take`
/// makes of each run of entries.
///
/// A chain with a body that does not open under the account's key is left out
/// whole, as the listing leaves it out: one of its segments was not written by
/// the account, so nothing it says is believed.
fn each_chain<T>(
    store: &Store,
    vault: &Vault,
    mut take: impl FnMut(Vec<LogEntry>) -> Vec<T>,
    found: &mut Vec<T>,
) -> Result<()> {
    for (device, _, _) in vault.heads_for(store.owner())? {
        if device == store.device_id() {
            continue;
        }
        let before = found.len();
        if !each_body(store, vault, device, |entries| found.extend(take(entries)))? {
            found.truncate(before);
        }
    }
    store.each_segment(|envelope| {
        found.extend(take(store.open_segment(&envelope)?.entries));
        Ok(())
    })?;
    found.extend(take(store.unsealed_entries()?));
    Ok(())
}

/// Those of `sought`, a path with a date and a size, that some log here wrote
/// at that path, or that lost another path to become its copy.
pub(crate) fn written(
    store: &Store,
    vault: &Vault,
    sought: &BTreeSet<(String, u64, u64)>,
) -> Result<BTreeSet<(String, u64, u64)>> {
    let mut found = Vec::new();
    if sought.is_empty() {
        return Ok(BTreeSet::new());
    }
    each_chain(
        store,
        vault,
        |entries| {
            let written = entries
                .into_iter()
                .filter_map(|entry| match entry.operation {
                    Operation::Upsert { path, entry } => Some((path, entry)),
                    Operation::Remove { .. } => None,
                });
            written
                .flat_map(|(path, entry)| {
                    let (author, sequence) = entry.authorship();
                    let copy = crate::conflict::sibling_path(&path, author, sequence);
                    [path, copy].map(|path| (path, entry.modified_unix, entry.size))
                })
                .filter(|version| sought.contains(version))
                .collect()
        },
        &mut found,
    )?;
    Ok(found.into_iter().collect())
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

/// Name `copy` too the file at `path`, whatever is written there next; false
/// when there is none, or `copy` is taken. As [`rename_known`], a file this
/// machine does not hold is one elsewhere under its new name.
///
/// # Errors
///
/// As [`rename_known`].
pub fn keep_beside(store: &Store, vault: &Vault, path: &str, copy: &str) -> Result<bool> {
    let done = keep_beside_many(store, vault, &[(path, copy)])?;
    Ok(done.contains(copy))
}

/// [`keep_beside`] for many, each `(path, copy)`: the logs are read once, not
/// once a file. The copies that were named; one asked twice is the first.
///
/// # Errors
///
/// As [`keep_beside`].
pub fn keep_beside_many(
    store: &Store,
    vault: &Vault,
    pairs: &[(&str, &str)],
) -> Result<BTreeSet<String>> {
    for (_, copy) in pairs {
        movable(copy)?;
    }
    let mut named = BTreeSet::new();
    if pairs.is_empty() {
        return Ok(named);
    }
    let latest = &walk_vault(store, vault)?.latest;
    for (path, copy) in pairs {
        let taken = latest.get(*copy);
        if named.contains(*copy)
            || store.stat(copy)?.is_some()
            || taken.is_some_and(|taken| taken.file.is_some())
        {
            continue;
        }
        let seen = taken.map(|taken| &taken.version);
        if let Some(entry) = store.stat(path)? {
            store.place(copy, &entry, true, seen)?;
        } else if let Some(latest) = latest.get(*path)
            && let Some(entry) = still_a_file(store, path, latest)?
        {
            store.place(copy, entry, false, seen)?;
        } else {
            continue;
        }
        named.insert((*copy).to_owned());
    }
    Ok(named)
}

/// Write each of `paths` again as it is, as this device's newest version, the
/// content here or not. A path the account has no file at is passed over.
pub(crate) fn write_again(store: &Store, vault: &Vault, paths: &BTreeSet<&str>) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let from_log = &walk_vault(store, vault)?.latest;
    for path in paths {
        let latest = from_log.get(*path);
        let seen = latest.map(|latest| &latest.version);
        // The version here may be older than the one in the trash, whose log
        // came without its content.
        let newer = |here: &FileEntry| {
            let file = latest.and_then(|latest| latest.file.as_ref());
            file.filter(|file| file.version.compare(&here.version) == CausalOrder::After)
        };
        if let Some(entry) = store.stat(path)? {
            let newest = newer(&entry).unwrap_or(&entry);
            let is_here = newest.chunks.iter().all(|chunk| store.has_chunk(chunk));
            store.place(path, newest, is_here, seen)?;
        } else if let Some(latest) = latest
            && let Some(entry) = still_a_file(store, path, latest)?
        {
            after_what_lost(store, path, latest)?;
            store.place(path, entry, false, seen)?;
        }
    }
    Ok(())
}

/// What the account's newest version of `path` holds, whether that content came
/// here or not: [`known_at`] says what is here first.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn newest_content(store: &Store, vault: &Vault, path: &str) -> Result<Option<[u8; 32]>> {
    let from_log = &walk_vault(store, vault)?.latest;
    let latest = from_log.get(path).and_then(|latest| latest.file.as_ref());
    if let Some(file) = latest {
        return Ok(Some(file.content_hash));
    }
    Ok(store.stat(path)?.map(|entry| entry.content_hash))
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
    let from_log = &walk_vault(store, vault)?.latest;
    let mut done = 0;
    for (old, new) in moves.iter().filter(|(old, new)| old != new) {
        let seen = from_log.get(new).map(|latest| &latest.version);
        if let Some(latest) = from_log.get(new)
            && store.stat(new)?.is_none()
        {
            after_what_lost(store, new, latest)?;
        }
        if let Some(entry) = store.stat(old)? {
            store.place(new, &entry, true, seen)?;
            store.remove_file(old)?;
        } else if let Some(latest) = from_log.get(old)
            && let Some(entry) = still_a_file(store, old, latest)?
        {
            after_what_lost(store, old, latest)?;
            store.note_renamed(new, old, entry)?;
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

/// The date and size of the newest version of each file, as the logs say:
/// [`catalogue`] shows an older one while it is all this device has.
pub(crate) fn newest(store: &Store, vault: &Vault) -> Result<BTreeMap<String, (u64, u64)>> {
    Ok(walk_vault(store, vault)?
        .latest
        .iter()
        .filter_map(|(path, latest)| {
            let file = latest.file.as_ref()?;
            Some((path.clone(), (file.modified_unix, file.size)))
        })
        .collect())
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
    Ok(entries_for(store, vault, paths)?
        .into_values()
        .flat_map(|entry| entry.chunks)
        .collect())
}

/// Each of `paths` as the account has it now, here or elsewhere: one that is
/// no live file is left out.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn entries_for(
    store: &Store,
    vault: &Vault,
    paths: &BTreeSet<String>,
) -> Result<BTreeMap<String, FileEntry>> {
    let mut entries = BTreeMap::new();
    if paths.is_empty() {
        return Ok(entries);
    }
    let from_log = &walk_vault(store, vault)?.latest;
    for path in paths {
        let Some(latest) = from_log.get(path) else {
            continue;
        };
        if let Some(entry) = still_a_file(store, path, latest)? {
            entries.insert(path.clone(), entry.clone());
        }
    }
    Ok(entries)
}

/// The chunks of every live file of the account that this device does not hold.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn chunks_not_held(store: &Store, vault: &Vault) -> Result<BTreeSet<ChunkId>> {
    let mut needed = BTreeSet::new();
    for (path, latest) in &walk_vault(store, vault)?.latest {
        if store.stat(path)?.is_none()
            && let Some(entry) = still_a_file(store, path, latest)?
        {
            needed.extend(entry.chunks.iter().copied());
        }
    }
    Ok(needed)
}

/// Whether something no pull brings is not here, and not freed by hand either:
/// a pull applies the other devices' logs alone. A file whose newest version
/// this device wrote, let go of under a limit since lifted, or while keeping it
/// again found nobody to fetch it from; or the copy of a conflict with one,
/// which the edit that settled it may have named in this device's log alone.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn lacks_what_no_pull_brings(store: &Store, vault: &Vault) -> Result<bool> {
    let mine = store.device_id();
    let mut freed = None;
    for (path, latest) in &walk_vault(store, vault)?.latest {
        let Some(file) = &latest.file else { continue };
        if (file.author == mine || latest.copy || path.contains(crate::conflict::CONFLICT_MARKER))
            && store.stat(path)?.is_none_or(|here| {
                !here.version.dominates(&file.version) && here.content_hash != file.content_hash
            })
            && still_a_file(store, path, latest)?.is_some()
            && !freed
                .get_or_insert_with(|| crate::freed::list(store.root()))
                .contains(path)
        {
            return Ok(true);
        }
    }
    Ok(false)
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
