//! A cold copy of this account on a disk that goes in a drawer.
//!
//! `itsanas backup export DIR` writes everything another machine of the
//! account would need to rebuild it with no peer at all: every segment of
//! every device's chain, every live chunk, and the claims that put those
//! devices on the account's roster. `itsanas backup restore DIR` reads it into
//! this node's vault and applies it, as a push from a sibling would be.
//!
//! What this machine wrote and has not sealed into its log yet
//! ([`itsanas_store::Store::hold_log`]) is in a file of its own beside the logs.
//! A version that does not know that file reads the rest, the last sealed state,
//! so nothing is pruned while it is there.
//!
//! What this refuses to do:
//!
//! - **Write anything readable.** Segments and chunks are copied sealed, as a
//!   host holds them; what the copy says in clear is what a host already sees
//!   (chunk addresses and sizes, operation counts). The 24 words are not in
//!   it: losing the disk loses nothing, and restoring needs the account.
//! - **Restore into another account.** The copy names its owner, and a node
//!   of another account refuses it before touching anything.
//! - **Trust the copy.** Every segment is verified by the vault as it is
//!   stored, every chunk is opened against its address when applied, and a
//!   claim joins the roster only on the account's signature.
//! - **Say it is done before the disk has it.** Every file is on the disk
//!   before it has its name, and the marker comes last. A refresh changes the
//!   index only once every chunk it names is there, so one cut short leaves
//!   the copy before it whole.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use itsanas_crypto::{ChunkId, DeviceId, UserId};
use itsanas_node::Node;
use itsanas_store::catalogue::waiting;
use itsanas_store::{SegmentEnvelope, whole};

use crate::error::{CliError, Result, io_at};

mod waits;

use waits::Lists;

/// The file that says a directory is a backup, whole, and whose.
pub const MARKER: &str = "itsanas-backup";

/// Whose a backup is that was begun and not finished yet.
const UNFINISHED: &str = "itsanas-backup.unfinished";

const SEGMENTS: &str = "segments.bin";
const CLAIMS: &str = "claims.bin";
const CHUNKS: &str = "chunks";

/// What is in no sealed log yet; not there when there is nothing of the sort.
const WAITING: &str = "waiting.bin";

/// When every chunk of the copy was last read back, in unix seconds. Those it
/// had then are only looked at by size for a while: reading a terabyte at each
/// refresh takes hours.
const CHECKED: &str = "itsanas-backup.checked";
const CHECKED_FOR: u64 = 90 * 24 * 3600;

/// Asked at each chunk with how many are done: whether to stop there.
pub type Stops<'a> = &'a dyn Fn(u64) -> bool;

/// How many chunk ids are read from the index at a time.
const PAGE: usize = 4096;

/// How much is read before it is written to the backup together.
const AT_ONCE: usize = 16 << 20;

/// A chunk file's name back to its address; `None` for anything else in the
/// directory, which is skipped.
fn chunk_id_of(name: &str) -> Option<ChunkId> {
    if name.len() != 64 {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(ChunkId::from_bytes(bytes))
}

/// What an export or a restore moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub segments: usize,
    pub chunks: usize,
    pub bytes: u64,
    /// Chunks an earlier copy in the directory already held: not written again.
    pub kept: usize,
    /// Live chunks this machine holds nowhere (released here): not in the copy.
    pub left_out: usize,
    /// Chunks of an earlier copy no file uses any more: kept, unless pruned.
    pub stale: usize,
    /// Of those, deleted by `--prune`.
    pub pruned: usize,
    /// Of the chunks written, those that replace a damaged one.
    pub repaired: usize,
    /// Chunks of the copy a restore could not read, or that are not theirs.
    pub refused: usize,
    /// The copy a restore read was never finished.
    pub unfinished: bool,
    /// Segments of the earlier copy that this machine never received, and that
    /// stay in it.
    pub others: usize,
    /// Changes in no sealed log yet: in the copy, or brought back from it.
    pub waiting: usize,
    /// Of those, the ones a restore did not bring back: their content is not
    /// whole on the copy, and an older one is here.
    pub not_brought: usize,
    /// The list of those changes cannot be read.
    pub waiting_unread: bool,
}

/// When the copy was last written, in unix seconds, beside its marker.
const WRITTEN: &str = "written";

/// What `backup export` says it did, the same from a terminal and a job.
#[must_use]
pub fn export_summary(moved: &Moved, to: &str) -> String {
    use std::fmt::Write as _;
    let mut said = format!(
        "backed up {} segments and {} new chunks ({}) to {to}",
        moved.segments,
        moved.chunks,
        crate::config::format_size(moved.bytes)
    );
    if moved.kept > 0 {
        let _ = write!(
            said,
            "; {} chunks were already there from an earlier copy, refreshed in place",
            moved.kept
        );
    }
    if moved.repaired > 0 {
        let _ = write!(
            said,
            "; {} of the chunks written replace damaged ones",
            moved.repaired
        );
    }
    if moved.others > 0 {
        said.push_str(
            "; it also holds changes of other machines that this one has not received: they stay, and nothing was looked for to delete",
        );
    }
    if moved.waiting > 0 {
        let _ = write!(
            said,
            "; {} changes this machine has not announced to the others yet are in it too, and nothing was looked for to delete",
            moved.waiting
        );
    }
    if moved.waiting_unread {
        let _ = write!(
            said,
            "; a list of changes a machine had not announced yet cannot be read: it stays beside, as {}, and while it is there nothing is looked for to delete",
            waits::ASIDE
        );
    }
    if moved.left_out > 0 {
        let _ = write!(
            said,
            "; LEFT OUT: {} chunks this machine no longer holds (freed here): another machine of the account has them",
            moved.left_out
        );
    }
    if moved.pruned > 0 {
        let _ = write!(
            said,
            "; {} chunks no file uses any more were deleted (--prune)",
            moved.pruned
        );
    } else if moved.stale > 0 {
        let _ = write!(
            said,
            "; {} chunks no file uses any more are kept (`--prune` deletes them)",
            moved.stale
        );
    }
    said.push_str(". Sealed: the 24 words open it, keep them apart");
    said
}

/// What `backup restore` says when it is done, run in the foreground or
/// handed to the daemon as a disk job.
///
/// One function for both doors. The daemon's job once said only the counts,
/// so a restore from a disk carrying a forged chain read as done there, with
/// that device's changes left out and nothing on the job's line -- and with a
/// daemon running, the job is how every restore runs.
pub fn restore_summary(moved: &Moved, report: &itsanas_sync::SyncReport, from: &str) -> String {
    use std::fmt::Write as _;
    let mut said = format!(
        "read {} segments and {} chunks ({}) from {from}; {} file(s) adopted",
        moved.segments,
        moved.chunks,
        itsanas_node::config::format_size(moved.bytes),
        report.adopted
    );
    if moved.unfinished {
        said.push_str(
            "\n  this backup was never finished: what it lacks comes from another machine of the account",
        );
    }
    if moved.refused > 0 {
        let _ = write!(
            said,
            "\n  {} chunks are damaged on this backup and were left out: the files they belong to open once another machine of the account brings them, and an export onto this backup from such a machine repairs it",
            moved.refused
        );
    }
    if moved.waiting > 0 {
        let _ = write!(
            said,
            "\n  {} changes the machine that wrote it had not announced yet are back too",
            moved.waiting
        );
    }
    if moved.not_brought > 0 {
        let _ = write!(
            said,
            "\n  {} changes are not: their content is not whole on this backup, and the version before is what you have",
            moved.not_brought
        );
    }
    if moved.waiting_unread {
        said.push_str(
            "\n  the list of the last changes, not announced yet when it was written, is damaged: the files are as they were before them",
        );
    }
    // A backup disk anyone could write to may carry a forged chain; the rest
    // is restored, and the owner is told what was not.
    if let Some(refused) = crate::describe_refused_chains(report, crate::ChainSource::Backup) {
        said.push_str("\n  ");
        said.push_str(&refused);
    }
    said
}

/// Whose backup `dir` holds, and whether it was finished.
///
/// One cut short by an older version has neither marker: its chain says whose
/// it is.
fn named(dir: &Path) -> Option<(String, bool)> {
    let read = |name| {
        let text = std::fs::read_to_string(dir.join(name)).ok()?;
        let owner = text.trim().to_owned();
        (owner.len() == 64).then_some(owner)
    };
    if let Some(owner) = read(MARKER) {
        return Some((owner, true));
    }
    read(UNFINISHED)
        .or_else(|| Some(segments_in(dir).ok()?.first()?.owner.to_hex()))
        .map(|owner| (owner, false))
}

/// Why the list `name` of the backup in `dir` cannot be read, and what to do.
fn damaged(dir: &Path, name: &str, why: &dyn std::fmt::Display) -> CliError {
    CliError::Usage(format!(
        "{} is missing or damaged ({why}): an export onto this backup from a machine of the account writes it again",
        dir.join(name).display()
    ))
}

fn segments_in(dir: &Path) -> Result<Vec<SegmentEnvelope>> {
    let bytes = std::fs::read(dir.join(SEGMENTS)).map_err(|why| damaged(dir, SEGMENTS, &why))?;
    postcard::from_bytes(&bytes).map_err(|why| damaged(dir, SEGMENTS, &why))
}

fn claims_in(dir: &Path) -> Result<Vec<Vec<u8>>> {
    let bytes = std::fs::read(dir.join(CLAIMS)).map_err(|why| damaged(dir, CLAIMS, &why))?;
    postcard::from_bytes(&bytes).map_err(|why| damaged(dir, CLAIMS, &why))
}

/// Whether `dir`, that says nothing of whose it is, is a copy of this account
/// all the same: cut while its list was written, it holds nothing but what a
/// copy does, and chunks this account's key opens.
fn is_ours(node: &Node, dir: &Path) -> bool {
    let known = [
        MARKER, UNFINISHED, SEGMENTS, CLAIMS, CHUNKS, WAITING, WRITTEN, CHECKED,
    ];
    let only_ours = std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().all(|entry| {
            let name = entry.file_name();
            known.iter().any(|known| name == *known) || waits::is_aside(&name)
        })
    });
    let chunks = std::fs::read_dir(dir.join(CHUNKS)).into_iter().flatten();
    only_ours
        && chunks.flatten().take(64).any(|entry| {
            let address = entry.file_name().to_str().and_then(chunk_id_of);
            address.is_some_and(|address| {
                std::fs::read(entry.path())
                    .is_ok_and(|sealed| node.store.is_the_chunk(&address, &sealed))
            })
        })
}

/// [`export_with`] that is not stopped and deletes nothing.
#[cfg(test)]
pub fn export(node: &Node, dir: &Path) -> Result<Moved> {
    export_with(node, dir, false, &|_| false)
}

/// Write this account's cold copy into `dir`: empty, new, or holding an
/// earlier copy of this account, finished or not, which is refreshed in place
/// (HANDOVER §8 0e step 8): only the chunks it lacks, or holds damaged, are
/// written, and the copy is dated. Those no file uses any more are deleted
/// when `prune`, and none is otherwise. It `stops` when told to.
///
/// # Errors
///
/// If `dir` holds anything else, or another account's copy, or the store,
/// the vault or the disk fail. When it was stopped, an earlier copy is as it
/// was, and a first one goes on at the next.
pub fn export_with(node: &Node, dir: &Path, prune: bool, stops: Stops<'_>) -> Result<Moved> {
    // In the synced folder the sealed chunks would be uploaded as this
    // account's files; in the home or the vault, mixed with what they copy.
    let inside = |outer: &Path| dir.starts_with(outer);
    if inside(&node.home)
        || inside(&node.vault_dir())
        || node.config.folder.as_deref().is_some_and(inside)
    {
        return Err(CliError::Usage(format!(
            "{} is inside this node's home, vault or synced folder; a backup goes on a drive \
             of its own",
            dir.display()
        )));
    }
    let owner = node.store.owner();
    let chunks = dir.join(CHUNKS);
    whole::sweep(dir);
    whole::sweep(&chunks);
    let earlier = named(dir);
    let finished = match &earlier {
        Some((named, _)) if *named != owner.to_hex() => {
            return Err(CliError::Usage(format!(
                "{} holds a backup of another account; a backup goes into an empty or new directory, or one holding this account's",
                dir.display()
            )));
        }
        Some((_, finished)) => *finished,
        None if std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
            && !is_ours(node, dir) =>
        {
            return Err(CliError::Usage(format!(
                "{} is not empty and holds no backup of this account; a backup goes into an empty or new directory, or one holding this account's",
                dir.display()
            )));
        }
        None => false,
    };
    let put =
        |name: &str, bytes: &[u8]| whole::replace(dir, name, bytes).map_err(io_at(&dir.join(name)));
    // A list that cannot be read names nothing: then nothing is stale either.
    let listed = (segments_in(dir), claims_in(dir));
    let unread = earlier.is_some() && listed.0.is_err();
    let before = (listed.0.unwrap_or_default(), listed.1.unwrap_or_default());
    // Asked for before the logs are read.
    let mut lists = Lists::read(node, dir)?;
    let earlier = std::mem::take(&mut lists.waiting);
    let waits = waiting::waiting_for_copy(&node.store, &node.vault, earlier)?;
    let (waiting, waiting_unread) = (waits.len(), lists.unread);
    let Index {
        segments,
        claims,
        count,
        others,
    } = index_of(node, before)?;
    if !finished {
        // Before the chunks, so what came of them can be restored if this
        // ends half way too.
        put(UNFINISHED, owner.to_hex().as_bytes())?;
        put(CLAIMS, &claims)?;
        put(SEGMENTS, &segments)?;
        lists.replace(node, dir, &waits)?;
    }
    std::fs::create_dir_all(&chunks).map_err(io_at(&chunks))?;
    let mut moved = Moved {
        segments: count,
        others,
        waiting,
        waiting_unread,
        ..Moved::default()
    };
    let now = itsanas_discover::now_unix();
    let checked = std::fs::read_to_string(dir.join(CHECKED)).ok();
    let checked = checked.and_then(|at| at.trim().parse::<u64>().ok());
    let sure = finished && checked.is_some_and(|at| now.abs_diff(at) < CHECKED_FOR);
    let live = write_chunks(node, &chunks, (sure, stops), &mut moved)?;
    if finished {
        // Every chunk they name is there: from one whole copy to the next.
        put(CLAIMS, &claims)?;
        put(SEGMENTS, &segments)?;
        lists.replace(node, dir, &waits)?;
    }
    // While something waits the logs name the versions before it, which no file
    // here uses any more; and what waited on another machine names its own.
    if others == 0 && !unread && waiting == 0 && !waiting_unread {
        clear_stale(&chunks, &live, prune, &mut moved)?;
    }
    put(WRITTEN, now.to_string().as_bytes())?;
    if !sure {
        put(CHECKED, now.to_string().as_bytes())?;
    }
    if !finished {
        // Last, so a copy cut short is never taken for a whole one.
        put(MARKER, owner.to_hex().as_bytes())?;
    }
    // A finished copy has its marker, which is read first.
    let _ = std::fs::remove_file(dir.join(UNFINISHED));
    Ok(moved)
}

/// The account's chains and its roster as a copy lists them.
struct Index {
    segments: Vec<u8>,
    claims: Vec<u8>,
    count: usize,
    /// Of the segments, those only the earlier copy had.
    others: usize,
}

/// What this machine knows, and what `before`, the earlier copy, lists of
/// machines it has not heard as far: a laptop that wrote it and died is
/// nowhere else.
fn index_of(node: &Node, before: (Vec<SegmentEnvelope>, Vec<Vec<u8>>)) -> Result<Index> {
    let owner = node.store.owner();
    let mut chains = by_device(owner, node.store.segments()?);
    for (device, _, _) in node.vault.heads_for(owner)? {
        if device != node.store.device_id() {
            let chain = node.vault.segments_for(owner, device, None, usize::MAX)?;
            chains.insert(device, chain);
        }
    }
    let mut claims = node.vault.claims_for(owner)?;
    claims.push(node.claim_bytes(itsanas_discover::now_unix()));

    let mut others = 0;
    let mut kept = BTreeSet::new();
    for (device, theirs) in by_device(owner, before.0) {
        let mine = chains.entry(device).or_default();
        let goes_on = mine
            .last()
            .is_none_or(|last| theirs.iter().any(|it| it.segment_id == last.segment_id));
        if goes_on && theirs.len() > mine.len() {
            others += theirs.len() - mine.len();
            *mine = theirs;
            kept.insert(device);
        }
    }
    claims.extend(before.1.into_iter().filter(|claim| {
        postcard::from_bytes::<itsanas_coord::claim::SignedClaim>(claim)
            .is_ok_and(|signed| kept.contains(&signed.claim.device))
    }));
    let segments: Vec<SegmentEnvelope> = chains.into_values().flatten().collect();
    Ok(Index {
        count: segments.len(),
        segments: postcard::to_stdvec(&segments)?,
        claims: postcard::to_stdvec(&claims)?,
        others,
    })
}

/// The chains of `owner` among `segments`, each in its order.
fn by_device(
    owner: UserId,
    segments: Vec<SegmentEnvelope>,
) -> BTreeMap<DeviceId, Vec<SegmentEnvelope>> {
    let mut chains: BTreeMap<DeviceId, Vec<SegmentEnvelope>> = BTreeMap::new();
    for segment in segments {
        if segment.owner == owner {
            chains.entry(segment.device).or_default().push(segment);
        }
    }
    chains
}

/// Write in `chunks` every live chunk it lacks or holds damaged; their names.
/// When `sure`, one that has its size is not read.
fn write_chunks(
    node: &Node,
    chunks: &Path,
    (sure, stops): (bool, Stops<'_>),
    moved: &mut Moved,
) -> Result<BTreeSet<String>> {
    let mut live = BTreeSet::new();
    // What the account's files need and this machine let go of: the earlier
    // copy's may be the last.
    for address in itsanas_store::catalogue::chunks_not_held(&node.store, &node.vault)? {
        let is_it = |sealed: &Vec<u8>| node.store.is_the_chunk(&address, sealed);
        let name = address.to_hex();
        let there = std::fs::read(chunks.join(&name)).is_ok_and(|sealed| is_it(&sealed));
        if there {
            moved.kept += 1;
        } else if let Some(sealed) = local_copy(node, &address)? {
            moved.chunks += 1;
            moved.bytes += sealed.len() as u64;
            whole::replace_many(chunks, &[(name.clone(), sealed)]).map_err(io_at(chunks))?;
        } else {
            moved.left_out += 1;
        }
        live.insert(name);
    }
    let mut after = None;
    let mut batch: Vec<(String, Vec<u8>)> = Vec::new();
    let mut waiting = 0;
    loop {
        let (page, next) = node.store.live_chunks_page(after.as_ref(), PAGE)?;
        for address in &page {
            if stops(live.len() as u64) {
                return Err(CliError::Usage(
                    "stopped before the end: an earlier copy is as it was, and the next export goes on from here".to_owned(),
                ));
            }
            let is_it = |sealed: &Vec<u8>| node.store.is_the_chunk(address, sealed);
            let name = address.to_hex();
            let path = chunks.join(&name);
            // Read, not only seen: one written by a version that did not wait
            // for the disk may be empty, or full of zeros, under its name.
            let size = std::fs::metadata(&path)
                .ok()
                .filter(std::fs::Metadata::is_file);
            let there = size.is_some();
            let whole = |size: std::fs::Metadata| -> Result<bool> {
                if !sure {
                    return Ok(std::fs::read(&path).is_ok_and(|sealed| is_it(&sealed)));
                }
                let here = node.store.blobs().size_of(address)?;
                Ok(here.map_or(size.len() > 0, |here| here == size.len()))
            };
            if size.map(whole).transpose()? == Some(true) {
                moved.kept += 1;
                live.insert(name);
                continue;
            }
            let sealed = local_copy(node, address)?;
            live.insert(name.clone());
            // A chunk this device released and holds nowhere: counted and
            // said, and a restore fetches it from a peer later.
            let Some(sealed) = sealed else {
                moved.left_out += 1;
                continue;
            };
            moved.chunks += 1;
            moved.repaired += usize::from(there);
            moved.bytes += sealed.len() as u64;
            waiting += sealed.len();
            batch.push((name, sealed));
            if waiting >= AT_ONCE {
                whole::replace_many(chunks, &batch).map_err(io_at(chunks))?;
                batch.clear();
                waiting = 0;
            }
        }
        match next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    whole::replace_many(chunks, &batch).map_err(io_at(chunks))?;
    Ok(live)
}

/// The chunk `address` as this machine has it, among its own files or for others.
fn local_copy(node: &Node, address: &itsanas_crypto::ChunkId) -> Result<Option<Vec<u8>>> {
    let is_it = |sealed: &Vec<u8>| node.store.is_the_chunk(address, sealed);
    Ok(match node.store.sound_chunk(address)?.filter(is_it) {
        Some(sealed) => Some(sealed),
        None => (node.vault)
            .get_chunk(node.store.owner(), address)?
            .filter(is_it),
    })
}

/// Count the chunks of an earlier copy that are not `live` any more, and
/// delete them when `prune`.
fn clear_stale(
    chunks: &Path,
    live: &BTreeSet<String>,
    prune: bool,
    moved: &mut Moved,
) -> Result<()> {
    for entry in std::fs::read_dir(chunks).map_err(io_at(chunks))? {
        let entry = entry.map_err(io_at(chunks))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if chunk_id_of(&name).is_none() || live.contains(&name) {
            continue;
        }
        moved.stale += 1;
        if prune {
            let path = entry.path();
            std::fs::remove_file(&path).map_err(io_at(&path))?;
            moved.pruned += 1;
        }
    }
    Ok(())
}

/// Read the cold copy in `dir` into this node and apply it. One never
/// finished gives what it holds, and says so.
///
/// # Errors
///
/// If `dir` is no backup, or another account's, or the store, the vault or
/// the disk fail.
pub fn restore(node: &Node, dir: &Path) -> Result<(Moved, itsanas_sync::SyncReport)> {
    let owner = node.store.owner();
    let (named, finished) = named(dir).ok_or_else(|| {
        if is_ours(node, dir) {
            return damaged(dir, SEGMENTS, &"it lists nothing");
        }
        CliError::Usage(format!(
            "{} is no ITSaNAS backup, or one that stopped before it held anything (no {MARKER})",
            dir.display()
        ))
    })?;
    if named != owner.to_hex() {
        return Err(CliError::Usage(format!(
            "{} is a backup of another account; this node is {owner}",
            dir.display()
        )));
    }

    let segments = segments_in(dir)?;
    node.admit_roster(&claims_in(dir)?)?;
    let mut moved = Moved {
        unfinished: !finished,
        ..Moved::default()
    };
    let heads: BTreeMap<_, _> = node
        .vault
        .heads_for(owner)?
        .into_iter()
        .map(|(device, head, _)| (device, head))
        .collect();
    for (device, chain) in by_device(owner, segments) {
        // From where this machine stands: restored once already, or ahead of
        // the backup, it has the beginning.
        let from = match heads.get(&device) {
            None => 0,
            Some(head) => chain
                .iter()
                .position(|segment| segment.segment_id == *head)
                .map_or(chain.len(), |at| at + 1),
        };
        for envelope in &chain[from..] {
            if node.vault.put_segment(envelope)? {
                moved.segments += 1;
            }
        }
    }

    let chunks = dir.join(CHUNKS);
    let mut arriving = itsanas_store::Arriving::new(&node.store);
    for entry in std::fs::read_dir(&chunks).map_err(io_at(&chunks))? {
        let entry = entry.map_err(io_at(&chunks))?;
        let Some(address) = entry.file_name().to_str().and_then(chunk_id_of) else {
            continue;
        };
        let path: PathBuf = entry.path();
        let sealed = match std::fs::read(&path) {
            Ok(sealed) => sealed,
            // One bad place on a disk that is there costs what was in it.
            Err(_) if dir.join(SEGMENTS).is_file() => {
                moved.refused += 1;
                continue;
            }
            Err(error) => return Err(io_at(&path)(error)),
        };
        // Into the store, verified against its address as any pulled chunk
        // is: a chunk swapped on the backup disk is refused here and never
        // kept, let alone served to a sibling.
        let len = sealed.len() as u64;
        if arriving.take(address, sealed)? {
            moved.chunks += 1;
            moved.bytes += len;
        } else {
            moved.refused += 1;
        }
    }
    arriving.finish()?;
    if moved.refused > 0 {
        // Read whole again by the next export, which repairs it.
        let _ = std::fs::remove_file(dir.join(CHECKED));
    }

    let report = itsanas_net::session::drain_vault(&node.store, &node.vault)?;
    // One that cannot be read refuses nothing: the rest is back, and is worth
    // more than the word for what is not.
    let lists = Lists::read(node, dir)?;
    moved.waiting_unread = lists.unread;
    let brought = waiting::bring_waiting(&node.store, &node.vault, lists.waiting)?;
    (moved.waiting, moved.not_brought) = (brought.said, brought.left);
    Ok((moved, report))
}

#[cfg(test)]
mod tests;
