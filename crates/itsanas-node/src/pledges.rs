//! What the other nodes on this disk have promised, so two of them cannot
//! promise the same free space.
//!
//! Found on the Freebox VM (ROADMAP, "Pledges are not reserved"): two
//! accounts each pledged 30 GB on a disk that could not hold 60, because each
//! compared its pledge with the free space alone. Free space only shrinks once
//! the chunks arrive, so both promises looked kept until one could not be.
//!
//! Every node publishes a small `pledge.state` (its pledge and what it holds
//! for others) in its home, and in a shared directory when
//! [`SHARED_DIR_ENV`] names one -- the Docker clients mount one directory into
//! every project, since one container cannot see another's home. A pledge is
//! then compared with the free space plus what this node holds, minus what the
//! others still owe. Reading a file, not the neighbour's store: the store is
//! locked by its daemon.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

/// The file, in a home and (as `<device>.state`) in the shared directory.
pub const STATE_FILE: &str = "pledge.state";

/// A directory the nodes on one disk share across containers.
pub const SHARED_DIR_ENV: &str = "ITSANAS_PLEDGES_DIR";

/// A shared entry older than this is not counted, and is named: a container
/// removed without its entry would otherwise hold the disk for ever.
pub const STALE_AFTER_SECS: u64 = 7 * 24 * 3600;

/// How old the stamp of an unchanged promise may get before it is written
/// again: an hour, against readers that call it stale after a week.
pub const PUBLISH_STEP: u64 = 3600;

/// What one node says it promised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promise {
    /// Where it was read, said back to the person when it is in the way.
    pub source: String,
    /// Bytes pledged.
    pub pledge: u64,
    /// Bytes already held for other accounts (already off the free space).
    pub held: u64,
    /// Unix seconds of the last write.
    pub updated: u64,
}

impl Promise {
    /// What this promise still needs from the free space.
    #[must_use]
    pub fn owed(&self) -> u64 {
        self.pledge.saturating_sub(self.held)
    }
}

fn render(pledge: u64, held: u64, now: u64) -> String {
    format!("pledge={pledge}\nheld={held}\nupdated={now}\n")
}

/// The most of a state file read: three short lines. A larger file, in the
/// shared directory any local process may write to, is not loaded whole.
const MAX_STATE_BYTES: u64 = 256;

fn read_state(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_STATE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn parse(text: &str, source: String) -> Option<Promise> {
    let mut pledge = None;
    let mut held = None;
    let mut updated = None;
    for line in text.lines() {
        let (key, value) = line.split_once('=')?;
        let value: u64 = value.trim().parse().ok()?;
        match key.trim() {
            "pledge" => pledge = Some(value),
            "held" => held = Some(value),
            "updated" => updated = Some(value),
            _ => {}
        }
    }
    Some(Promise {
        source,
        pledge: pledge?,
        held: held?,
        updated: updated?,
    })
}

/// This node's own last published promise, read without opening its store
/// (the tray asks while the daemon holds it).
#[must_use]
pub fn own(home: &Path) -> Option<Promise> {
    read_state(&home.join(STATE_FILE)).and_then(|text| parse(&text, "this node".to_owned()))
}

/// Whether the disk under `home` can no longer hold this node's pledge.
#[must_use]
pub fn short_of_pledge(home: &Path) -> bool {
    pledge_that_fits(home).is_some()
}

/// The pledge the disk under `home` can still hold, when below the one made.
#[must_use]
pub fn pledge_that_fits(home: &Path) -> Option<u64> {
    // The reserve file holds the pledge: free to it (red team 2026-12-06: with
    // the reserve on by default, every machine read as short of its pledge).
    let vault = vault_of(home);
    let free = fs4::available_space(crate::node::existing_ancestor(&vault))
        .ok()
        .map(|free| free.saturating_add(reserved(&vault)));
    own(home)
        .map(|promise| (keepable(promise.pledge, promise.held, free), promise.pledge))
        .and_then(|(fits, pledge)| (fits < pledge).then_some(fits))
}

/// Where the node at `home` keeps its vault, read from its configuration:
/// the disk its pledge is owed on.
#[must_use]
pub fn vault_of(home: &Path) -> PathBuf {
    crate::config::Config::load(&crate::Node::config_path(home)).map_or_else(
        |_| home.join("vault"),
        |config| crate::Node::vault_path(home, &config),
    )
}

/// The shared directory, if one is configured.
#[must_use]
pub fn shared_dir() -> Option<PathBuf> {
    std::env::var_os(SHARED_DIR_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Publish this node's promise. `device` names its shared entry.
///
/// # Errors
///
/// The filesystem's, for the home's copy; the shared copy is best effort.
pub fn publish(
    home: &Path,
    shared: Option<&Path>,
    device: &str,
    pledge: u64,
    held: u64,
    now: u64,
) -> std::io::Result<()> {
    // The same promise, stamped less than `PUBLISH_STEP` ago, is not
    // written again: readers judge the stamp in days (`STALE_AFTER_SECS`),
    // and the daemon publishes several times a round, each one a file
    // rewritten for nothing (ROADMAP, "An idle node's disk writes").
    let unchanged = own(home).is_some_and(|was| {
        was.pledge == pledge
            && was.held == held
            && was.updated <= now
            && now - was.updated < PUBLISH_STEP
    });
    let shared_entry = shared.map(|dir| dir.join(format!("{device}.state")));
    if unchanged && shared_entry.as_ref().is_none_or(|entry| entry.is_file()) {
        return Ok(());
    }
    let text = render(pledge, held, now);
    std::fs::write(home.join(STATE_FILE), &text)?;
    if let Some(dir) = shared {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(format!("{device}.state")), &text);
    }
    Ok(())
}

/// The others' promises on `home`'s disk, and the shared entries skipped as
/// stale (named, so the refusal can say why the space looks taken or not).
///
/// Siblings are the other homes beside this one ([`crate::config::node_homes`]
/// of its parent) on the same volume; an unknown volume counts as the same,
/// which errs towards refusing a promise, never towards a double one.
#[must_use]
pub fn others(
    home: &Path,
    shared: Option<&Path>,
    device: &str,
    now: u64,
) -> (Vec<Promise>, Vec<String>) {
    let mut found = Vec::new();
    let mut stale = Vec::new();
    let me = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_owned());
    if let Some(base) = home.parent() {
        for (name, sibling) in crate::config::node_homes(base) {
            let same = std::fs::canonicalize(&sibling).unwrap_or_else(|_| sibling.clone());
            if same == me
                || !crate::node::same_volume(&vault_of(home), &vault_of(&sibling)).unwrap_or(true)
            {
                continue;
            }
            if let Some(promise) = read_state(&sibling.join(STATE_FILE))
                .and_then(|text| parse(&text, format!("instance {name}")))
            {
                found.push(promise);
            }
        }
    }
    if let Some(dir) = shared {
        let mine = format!("{device}.state");
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file == mine
                || !Path::new(&file)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("state"))
            {
                continue;
            }
            let short: String = file.chars().take(8).collect();
            let Some(promise) = read_state(&entry.path())
                .and_then(|text| parse(&text, format!("node {short}... (shared)")))
            else {
                continue;
            };
            if now.saturating_sub(promise.updated) > STALE_AFTER_SECS {
                stale.push(promise.source);
            } else if !found.iter().any(|f| {
                f.pledge == promise.pledge && f.held == promise.held && f.updated == promise.updated
            }) {
                found.push(promise);
            }
        }
    }
    (found, stale)
}

/// The most this node may pledge: free space, plus what it already holds for
/// others (that is already off the free space), minus what the others still
/// owe.
#[must_use]
pub fn room(free: u64, my_held: u64, others: &[Promise]) -> u64 {
    let owed = others
        .iter()
        .fold(0u64, |total, p| total.saturating_add(p.owed()));
    free.saturating_add(my_held).saturating_sub(owed)
}

/// A promise of `bytes` this disk cannot keep, as a value each shell words
/// itself: from [`disk_refusal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskRefusal {
    /// The promise asked for.
    pub bytes: u64,
    /// What the disk has free.
    pub free: u64,
    /// What this node already stores for other accounts.
    pub held: u64,
    /// The most it could promise.
    pub room: u64,
    /// The other nodes on this disk whose promises are counted.
    pub others: Vec<Promise>,
    /// The ones skipped as stale.
    pub stale: Vec<String>,
}

/// Why this disk cannot take a promise of `bytes`, `held` being what the node
/// already stores for other accounts; `None` when it fits, or when `free` is
/// not known.
///
/// Refusing to promise a disk this machine has not got: a host that accepts
/// data and then runs out has failed the person who trusted it, and "I
/// offered more than I had" is not a failure anybody discovers until it
/// matters. And not the space another node on this disk already promised:
/// each one compared with the free space alone, and two accounts on the
/// Freebox VM promised the same 30 GB twice (ROADMAP, "Pledges are not
/// reserved").
#[must_use]
pub fn disk_refusal(
    bytes: u64,
    free: Option<u64>,
    held: u64,
    others: Vec<Promise>,
    stale: Vec<String>,
) -> Option<DiskRefusal> {
    let free = free?;
    let room = room(free, held, &others);
    (bytes > room).then_some(DiskRefusal {
        bytes,
        free,
        held,
        room,
        others,
        stale,
    })
}

/// What a pledge and a keep need together, when a disk cannot hold both: the
/// pledge is room for other people's data and the keep room for yours, and
/// neither setting knows about the other. `own` and `hosted` are what this
/// machine already holds of each, which is off the free space already. `None`
/// when they fit, or when `free` is not known.
#[must_use]
pub fn overcommitted(
    pledge: u64,
    keep: Option<u64>,
    free: Option<u64>,
    own: u64,
    hosted: u64,
) -> Option<u64> {
    let committed = pledge.saturating_add(keep.unwrap_or(0));
    (committed > free?.saturating_add(own).saturating_add(hosted)).then_some(committed)
}

/// What the disk under a path has, as far as its filesystem says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes this process could still write. Not 0 for unknown: a disk that
    /// is really full reads 0, and that is when the question matters most.
    pub free: Option<u64>,
    /// The size of the disk.
    pub total: Option<u64>,
}

/// [`DiskSpace`] under `path`, or under the nearest ancestor that exists: a
/// home not created yet still has a disk.
#[must_use]
pub fn disk_space(path: &Path) -> DiskSpace {
    let path = crate::node::existing_ancestor(path);
    DiskSpace {
        free: fs4::available_space(path).ok(),
        total: fs4::total_space(path).ok(),
    }
}

const GIB: u64 = 1 << 30;

/// Space to suggest offering: a fifth of what is free, in whole GiB, at most
/// 500 GiB. A suggestion the person can lower; integers, never a float.
#[must_use]
pub fn suggest_pledge(free: u64) -> u64 {
    (free / 5 / GIB * GIB).min(500 * GIB)
}

/// What a phone keeps free whatever else is asked of it, at least: below this
/// its own system starts failing, and a share of the disk alone is too little
/// on a small one.
pub const PHONE_HEADROOM_MIN: u64 = 2 * GIB;

/// What a phone keeps free whatever else is asked of it, as one part in this
/// many of the disk.
pub const PHONE_HEADROOM_SHARE: u64 = 10;

/// What the space slider on a phone leaves free, so the system keeps room.
pub const PHONE_SLIDER_ROOM: u64 = 10 * GIB;

/// The most a phone's space slider offers, in whole GiB.
#[must_use]
pub const fn slider_max_gb(free: u64) -> u64 {
    free.saturating_sub(PHONE_SLIDER_ROOM) / GIB
}

/// The other machines' pledge in whole GiB, when this phone has room for it.
#[must_use]
pub const fn same_as_others_gb(other: u64, free: u64) -> Option<u64> {
    let gb = other / GIB;
    if gb > 0 && gb <= slider_max_gb(free) {
        Some(gb)
    } else {
        None
    }
}

/// What a phone can give this account and the network, out of `free` and the
/// `local` bytes of its own files it already holds (they are off `free`, and a
/// budget can release them), less the headroom.
#[must_use]
pub fn phone_usable(total: u64, free: u64, local: u64) -> u64 {
    let headroom = (total / PHONE_HEADROOM_SHARE).max(PHONE_HEADROOM_MIN);
    free.saturating_add(local).saturating_sub(headroom)
}

/// How much of the account to keep on a phone with `usable` bytes
/// ([`phone_usable`]) at this `pledge`, `others` being what the account's other
/// machines pledge: what the disk holds, up to what the account earns, in whole
/// GiB. Set silently at login, with a pledge of 0, because without a budget a
/// restore of a large account downloads until the disk is full.
#[must_use]
pub fn phone_keep(config: &crate::config::Config, usable: u64, others: u64, pledge: u64) -> u64 {
    let allowed = crate::Node::allowed_for(config, others.saturating_add(pledge));
    usable.saturating_sub(pledge).min(allowed) / GIB * GIB
}

/// What the Space question offers, on every platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// The pledge to suggest; never set without the person seeing it.
    pub pledge: u64,
    /// The keep that goes with it.
    pub keep: u64,
    /// The pledge is the one the account's other machines already make.
    pub same_as_other_machines: bool,
}

/// The Space step's suggestion: the largest pledge of the account's other
/// machines when this phone has room for it (at most half of what it can use),
/// otherwise a fifth of what is free, bounded by that same half.
///
/// "Suggérer la même valeur que sur les autres machines si possible (si le
/// device a l'espace libre pour)" (Nicolas): a literal copy of a NAS's pledge
/// would otherwise take a phone's whole disk.
#[must_use]
pub fn suggest(
    config: &crate::config::Config,
    total: u64,
    free: u64,
    local: u64,
    others: u64,
    largest_other: u64,
) -> Suggestion {
    let usable = phone_usable(total, free, local);
    let half = usable / 2 / GIB * GIB;
    let same_as_other_machines = largest_other > 0 && largest_other <= half;
    let pledge = if same_as_other_machines {
        largest_other
    } else {
        suggest_pledge(free).min(half)
    };
    Suggestion {
        pledge,
        keep: phone_keep(config, usable, others, pledge),
        same_as_other_machines,
    }
}

/// Kept free on the disk whatever the pledge says: a disk filled to the last
/// byte breaks the node's own index writes, and everything else on the machine.
pub const RESERVE: u64 = 256 * 1024 * 1024;

/// What can still be honoured of `pledge` with `free` bytes left: a host that
/// takes chunks its disk cannot hold fails the person who trusted it, so it
/// stops taking them and says so (`status`), rather than failing a write.
/// An unknown free space keeps the pledge as it is.
#[must_use]
pub fn keepable(pledge: u64, held: u64, free: Option<u64>) -> u64 {
    match free {
        None => pledge,
        Some(free) => pledge.min(held.saturating_add(free.saturating_sub(RESERVE))),
    }
}

/// `free`, when it is below [`RESERVE`]. An unknown free space says nothing:
/// a disk nobody could measure is not a full one.
#[must_use]
pub fn below_reserve(free: Option<u64>) -> Option<u64> {
    free.filter(|free| *free < RESERVE)
}

/// The free bytes left on the fuller of this node's two disks, once one is
/// below [`RESERVE`]: the index lives under `home`, the vault may be on a NAS,
/// and either one filling stops the node writing.
#[must_use]
pub fn low_on_disk(home: &Path) -> Option<u64> {
    let free = |path: &Path| fs4::available_space(crate::node::existing_ancestor(path)).ok();
    [
        below_reserve(free(home)),
        below_reserve(free(&vault_of(home))),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// The file [`probe_write`] creates and removes at the vault's root.
pub const PROBE_FILE: &str = ".write-probe";

/// Whether the vault at `vault` still takes a write, by making one.
///
/// Written, flushed to the disk and removed: a read-only remount or a full
/// quota can accept the `open` and refuse the data, and only `sync_all`
/// reports some of them. A file left by a probe cut short is truncated by
/// the next one.
///
/// # Errors
///
/// Whatever the disk said when it refused the file, its bytes or the flush.
/// Not a refused removal: the disk took the write by then, and on Windows an
/// indexer, a backup agent or `OneDrive` opening the file as it closes makes
/// `DeleteFile` fail with a sharing violation -- a vault that keeps every
/// chunk would read CANNOT KEEP. The next probe truncates what is left.
pub fn probe_write(vault: &Path) -> std::io::Result<()> {
    probe_write_then(vault, |path| std::fs::remove_file(path))
}

/// [`probe_write`], removing the file with `remove`, so a test can refuse it.
fn probe_write_then(
    vault: &Path,
    remove: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write as _;
    let path = vault.join(PROBE_FILE);
    let mut file = std::fs::File::create(&path)?;
    file.write_all(b"itsanas")?;
    file.sync_all()?;
    drop(file);
    let _ = remove(&path);
    Ok(())
}

/// The others, one line each, for a refusal.
#[must_use]
pub fn describe(others: &[Promise], stale: &[String], size: impl Fn(u64) -> String) -> String {
    let mut out = String::new();
    for promise in others {
        let _ = write!(
            out,
            "\n  {} pledged {} and holds {}",
            promise.source,
            size(promise.pledge),
            size(promise.held)
        );
    }
    for source in stale {
        let _ = write!(out, "\n  {source} not counted: not updated for over 7 days");
    }
    out
}

/// The file that holds the pledge on disk, in the vault: see [`reserve`].
pub const RESERVE_FILE: &str = "reserved-space";

/// What [`reserve`] leaves unreserved of what is promised: room for the
/// chunks one round takes in before the next shrinks the file. Without it a
/// round's arrivals would come out of [`RESERVE`], the space kept for the
/// machine's own writes.
pub const RESERVE_INTAKE: u64 = 1 << 30;

/// The bytes set aside in `dir` for what is promised and not yet held: the
/// reserve file, and the spare copies kept there meanwhile, which go as soon as
/// the room is wanted ([`itsanas_store::spares`]). Free to the pledge: every
/// check of free space against it counts them back in.
#[must_use]
pub fn reserved(dir: &Path) -> u64 {
    held_back(dir).saturating_add(itsanas_store::spares::bytes_in(dir))
}

/// The size of `dir`'s reserve file.
fn held_back(dir: &Path) -> u64 {
    std::fs::metadata(dir.join(RESERVE_FILE)).map_or(0, |meta| meta.len())
}

/// Size `dir`'s reserve file to what is promised and not yet held,
/// `pledged - held` less [`RESERVE_INTAKE`], allocated on disk so another
/// program cannot take it (ROADMAP "Pledges are not reserved", step 2). It
/// grows only into what is free beyond [`RESERVE`], shrinks as chunks arrive,
/// and goes when nothing is left to hold. Answers its size now.
///
/// Copy-on-write and compressing filesystems may not keep an allocation
/// (ROADMAP): there the file holds less than its size says.
///
/// # Errors
///
/// When the file cannot be written.
pub fn reserve(dir: &Path, pledged: u64, held: u64, free: u64) -> std::io::Result<u64> {
    reserve_with(dir, pledged, held, free, (RESERVE_INTAKE, RESERVE))
}

/// [`reserve`] with its intake and the space kept free given: a test cannot
/// allocate gigabytes.
fn reserve_with(
    dir: &Path,
    pledged: u64,
    held: u64,
    free: u64,
    (intake, kept): (u64, u64),
) -> std::io::Result<u64> {
    use fs4::FileExt as _;
    let path = dir.join(RESERVE_FILE);
    let current = held_back(dir);
    // It gives back what is kept free, too, when others took it.
    let room = current.saturating_add(free).saturating_sub(kept);
    // Spare copies hold some of it already.
    let spares = itsanas_store::spares::bytes_in(dir);
    let size = pledged
        .saturating_sub(held)
        .saturating_sub(spares)
        .saturating_sub(intake)
        .min(room);
    if size == 0 {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => return Ok(0),
        }
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)?;
    if size < current {
        file.set_len(size)?;
    } else if size > current {
        file.allocate(size)?;
        if file.metadata()?.len() < size {
            file.set_len(size)?;
        }
    }
    Ok(size)
}

/// Take the reserve file away: `reserve = off`, or a pledge withdrawn.
pub fn unreserve(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RESERVE_FILE));
}

#[cfg(test)]
mod pledge_tests;
