//! The walk of every log this device can read, and the last one kept: what
//! [`catalogue`](super::catalogue) and its neighbours answer from.
//!
//! Every folder a file manager opens, every page a phone shows and every round
//! asks for it, several times over, and it opens every segment of the account:
//! about a second for twenty thousand (ROADMAP, M11). So the last one is kept,
//! with what the logs were when it was made, and made again when they moved.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use itsanas_crypto::{ChunkId, DeviceId, ObjectId};

#[cfg(doc)]
use super::Catalogue;
use crate::error::Result;
use crate::oplog::{FileEntry, LogEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;
use crate::version::{CausalOrder, VersionVector};

/// The most a kept walk may hold, about: twenty thousand photos of 3 MB. A
/// larger one is made each time, or once for a question that says it asks
/// several times ([`Store::hold_listing`]): held for good, it would fill a
/// small machine's memory.
const KEPT_BYTES: usize = 64 << 20;

/// What a path of the walk takes beside its chunk ids, about, measured: the
/// name, the entry and its version vectors.
const PATH_BYTES: usize = 1_300;

/// What the logs were when a walk was made. Any segment taken in, sealed or
/// sealed again, and any entry written here, makes another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Logs {
    /// The end of each chain the vault holds for the account, as far as it is
    /// applied ([`Store::log_ends`]).
    heads: Vec<(DeviceId, ObjectId, u64)>,
    /// The end of this device's own.
    mine: Option<ObjectId>,
    /// Past the last entry written here, sealed or not.
    next: u64,
}

impl Logs {
    pub(super) fn now(store: &Store, vault: &Vault) -> Result<Self> {
        Ok(Self {
            heads: store.log_ends(vault)?,
            mine: store.head_segment()?,
            next: store.next_sequence()?,
        })
    }
}

/// The last walk of a store's logs. One, whatever is asked.
#[derive(Debug, Default)]
pub(crate) struct Kept(Mutex<Last>);

#[derive(Debug, Default)]
struct Last {
    walk: Option<(Logs, Arc<Walk>)>,
    /// How many questions under way hold it, whatever its size.
    held: usize,
}

impl Kept {
    fn last(&self) -> MutexGuard<'_, Last> {
        // Only a cache: a panic while it was held left it whole or empty.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// While this lives, the listing of the account is made once for each change of
/// a log, however large ([`Store::hold_listing`]).
#[derive(Debug)]
pub struct HeldListing<'a>(&'a Store);

impl Drop for HeldListing<'_> {
    fn drop(&mut self) {
        let mut last = self.0.walked().last();
        last.held -= 1;
        let large = |(_, walk): &(Logs, Arc<Walk>)| walk.bytes() > most();
        if last.held == 0 && last.walk.as_ref().is_some_and(large) {
            last.walk = None;
        }
    }
}

impl Store {
    /// Keep the listing of the account in memory until what this gives is
    /// dropped. A screen or a report asks for it several times over, and that
    /// of a large account, too large to keep for good, was made again each
    /// time: the photos of sixty thousand files read every log nine times.
    ///
    /// For one question, not for a round: a transfer lasts hours.
    #[must_use]
    pub fn hold_listing(&self) -> HeldListing<'_> {
        self.walked().last().held += 1;
        HeldListing(self)
    }
}

/// The last word each path gets across every log this device can read: the
/// walk kept, or a new one when a log moved since.
///
/// Two threads that ask at once make one walk: the second waits for it, as
/// long as its own would have taken.
pub(super) fn walk_vault(store: &Store, vault: &Vault) -> Result<Arc<Walk>> {
    let mut kept = store.walked().last();
    // Read before the logs are. One that moves meanwhile leaves a walk kept
    // under what they no longer are, which the next call makes again.
    let logs = Logs::now(store, vault)?;
    if let Some((of, walk)) = kept.walk.as_ref()
        && *of == logs
    {
        return Ok(Arc::clone(walk));
    }
    // Let go of before the next is made, or both are in memory at once.
    kept.walk = None;
    #[cfg(test)]
    MADE.with(|made| made.set(made.get() + 1));
    let walk = Arc::new(walk_until(store, vault, u64::MAX)?);
    if kept.held > 0 || walk.bytes() <= most() {
        kept.walk = Some((logs, Arc::clone(&walk)));
    }
    Ok(walk)
}

/// [`KEPT_BYTES`], or what a test says.
fn most() -> usize {
    #[cfg(test)]
    return MOST.get();
    #[cfg(not(test))]
    KEPT_BYTES
}

#[cfg(test)]
thread_local! {
    /// How many walks this thread made: what a call costs a large account.
    pub(super) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MOST: std::cell::Cell<usize> = const { std::cell::Cell::new(KEPT_BYTES) };
}

/// What the log says about one path, while the walk is in progress.
#[derive(Debug)]
pub(super) struct Latest {
    pub(super) version: VersionVector,
    /// `None` for a delete.
    ///
    /// The whole entry rather than its size and date, because the chunk list is
    /// what turns "you have a file you have not downloaded" into "here it is".
    /// Keeping two walks -- one for listing and one for fetching -- is how the
    /// listing and the fetch come to disagree about what a path is.
    pub(super) file: Option<FileEntry>,
    /// The concurrent versions that lost the path to `file`, of another
    /// content: each is a conflict copy wherever both are applied.
    pub(super) aside: Vec<FileEntry>,
    /// The name of a copy no log gives ([`name_the_copies`]).
    pub(super) copy: bool,
}

/// What the logs read so far say of one path, whatever order they come in.
#[derive(Debug, Default)]
struct Said {
    /// The versions no other has seen the end of.
    latest: Vec<FileEntry>,
    /// The latest deletes of the path, whatever was written there since: a
    /// version one of them saw is gone, even next to a file written anew once
    /// the delete's trace was let go, which does not say it comes after.
    deletes: Vec<VersionVector>,
}

impl Said {
    fn delete(&mut self, version: VersionVector) {
        if self.deletes.iter().any(|gone| gone.dominates(&version)) {
            return;
        }
        self.deletes.retain(|earlier| !version.dominates(earlier));
        self.latest.retain(|one| !version.dominates(&one.version));
        self.deletes.push(version);
    }

    fn write(&mut self, entry: FileEntry) {
        let seen = |by: &VersionVector| by.dominates(&entry.version);
        if self.deletes.iter().any(seen) || self.latest.iter().any(|one| seen(&one.version)) {
            return;
        }
        self.latest
            .retain(|one| !entry.version.dominates(&one.version));
        self.latest.push(entry);
    }

    /// Whether something came after `version`: an edit, or a delete.
    fn is_after(&self, version: &VersionVector) -> bool {
        let edits = self.latest.iter().map(|one| &one.version);
        edits
            .chain(&self.deletes)
            .any(|later| later.compare(version) == CausalOrder::After)
    }

    /// Where each version stands ([`crate::conflict::standing`]).
    fn stands(self) -> Latest {
        match crate::conflict::standing(&self.latest) {
            Some(standing) => Latest {
                version: standing.at_path.version.clone(),
                file: Some(standing.at_path),
                aside: standing.copies,
                copy: false,
            },
            None => Latest {
                version: self
                    .deletes
                    .iter()
                    .fold(VersionVector::new(), |mut all, gone| {
                        all.merge(gone);
                        all
                    }),
                file: None,
                aside: Vec::new(),
                copy: false,
            },
        }
    }
}

/// Every path of `said`, as every machine shows it. A version whose copy was
/// edited or deleted since is over, and what holds the same with it, as the
/// engine has it.
fn stand(mut said: BTreeMap<String, Said>) -> BTreeMap<String, Latest> {
    let marker = format!(".{}-", crate::conflict::CONFLICT_MARKER);
    let mut over: Vec<(String, FileEntry)> = Vec::new();
    if said.keys().any(|path| path.contains(&marker)) {
        for (path, known) in &said {
            for one in &known.latest {
                let (author, sequence) = one.authorship();
                let copy = crate::conflict::sibling_path(path, author, sequence);
                if said
                    .get(&copy)
                    .is_some_and(|copy| copy.is_after(&one.version))
                {
                    over.push((path.clone(), one.clone()));
                }
            }
        }
    }
    for (path, gone) in &over {
        if let Some(known) = said.get_mut(path) {
            known
                .latest
                .retain(|one| !crate::conflict::alike(one, gone));
        }
    }
    let stood = said.into_iter();
    stood.map(|(path, said)| (path, said.stands())).collect()
}

/// The last word each path gets across every log this device can read, of what
/// was written by `until` as each writer's clock had it.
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
pub(super) fn walk_until(store: &Store, vault: &Vault, until: u64) -> Result<Walk> {
    walk_cut(store, vault, &Cut::After(until))
}

/// What a walk leaves out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Cut {
    /// What was written after this, by the clock of whoever wrote it.
    After(u64),
    /// What one machine wrote: past its first `kept` segments when that is
    /// known, else after `since` by its own clock.
    Of {
        device: DeviceId,
        kept: Option<u64>,
        since: u64,
    },
}

impl Cut {
    /// Up to when the entries of `device`'s segment at `at` are read; `None`
    /// for none of them.
    fn reads(&self, device: DeviceId, at: u64) -> Option<u64> {
        match *self {
            Self::After(until) => Some(until),
            Self::Of { device: cut, .. } if cut != device => Some(u64::MAX),
            Self::Of {
                kept: Some(kept), ..
            } => (at < kept).then_some(u64::MAX),
            Self::Of { since, .. } => Some(since),
        }
    }
}

/// [`walk_until`], of what `cut` leaves.
pub(super) fn walk_cut(store: &Store, vault: &Vault, cut: &Cut) -> Result<Walk> {
    let mut said: BTreeMap<String, Said> = BTreeMap::new();
    let mut complete = true;
    let mut left_out = Vec::new();

    for (device, _, _) in vault.heads_for(store.owner())? {
        if device == store.device_id() {
            continue;
        }

        // A body that does not open under the account's key was not written by
        // it: a free device key signing under this account id, which any vault
        // keeps because it checks a signature and not membership. That chain is
        // left out whole, as the pull leaves it out, or one forgery fails every
        // listing and every on-demand open for good. Left out *and said*: a
        // genuine sibling's segment damaged on this disk lands here too, and
        // its files and deletes must not vanish from a listing calling itself
        // complete.
        //
        // Folded apart for that, and whole: cut at its first 256 segments, a
        // sibling's newer files, deletes and rules were never listed.
        let mut chain = BTreeMap::new();
        let mut at = 0;
        if !each_body(store, vault, device, |entries| {
            if let Some(until) = cut.reads(device, at) {
                fold(entries, until, &mut chain);
            }
            at += 1;
        })? {
            complete = false;
            left_out.push(device);
            continue;
        }
        merge(chain, &mut said);
    }

    let until = cut.reads(store.device_id(), 0).unwrap_or(0);
    // And this device's own chain. Strict here: it failing to open is its own
    // disk or key gone wrong, not a stranger's word, and a listing should say so.
    store.each_segment(|envelope| {
        fold(store.open_segment(&envelope)?.entries, until, &mut said);
        Ok(())
    })?;

    // Including what this device has written and not yet announced. A file
    // written and released before the next flush would otherwise be in no log
    // this walk reads, which is the same disappearance by a narrower door.
    fold(store.unsealed_entries()?, until, &mut said);
    let mut latest = stand(said);
    name_the_copies(&mut latest);

    left_out.sort_unstable();
    Ok(Walk {
        latest,
        complete,
        left_out,
    })
}

/// Give each version that lost its path the name of its copy, where the engine
/// puts it ([`crate::conflict::sibling_path`]): no log names a copy before it
/// is edited, deleted or left behind by an edit, and it is a file of the
/// account like any other. A machine with a limit, or that only lists, did not
/// show it; and before its limit counted it, made it again at every round.
fn name_the_copies(latest: &mut BTreeMap<String, Latest>) {
    let mut copies = Vec::new();
    for (path, known) in &*latest {
        for lost in &known.aside {
            let (author, sequence) = lost.authorship();
            let copy = crate::conflict::sibling_path(path, author, sequence);
            if !latest.contains_key(&copy) {
                copies.push((copy, lost.clone()));
            }
        }
    }
    for (copy, lost) in copies {
        let named = Latest {
            version: lost.version.clone(),
            file: Some(lost),
            aside: Vec::new(),
            copy: true,
        };
        latest.insert(copy, named);
    }
}

/// What one walk of the vault found.
#[derive(Debug)]
pub(crate) struct Walk {
    /// The last word on each path.
    pub(super) latest: BTreeMap<String, Latest>,
    /// Whether every segment was read: see [`Catalogue::complete`].
    pub(super) complete: bool,
    /// Chains left out because a segment does not open: see [`Catalogue::left_out`].
    pub(super) left_out: Vec<DeviceId>,
}

impl Walk {
    /// What it takes in memory, about.
    fn bytes(&self) -> usize {
        let files = self.latest.values();
        let chunks: usize = files
            .flat_map(|latest| latest.file.iter().chain(&latest.aside))
            .map(|file| file.chunks.len())
            .sum();
        self.latest.len() * PATH_BYTES + chunks * size_of::<ChunkId>()
    }
}

/// Read `device`'s chain from the vault, a segment at a time: a whole history
/// is never in memory. False, and no further, when a segment does not open
/// under the account's key; the caller then drops what it took of the chain.
///
/// Of a device withdrawn, what it wrote before: a delete it signs afterwards
/// hides nothing.
pub(super) fn each_body(
    store: &Store,
    vault: &Vault,
    device: DeviceId,
    mut take: impl FnMut(Vec<LogEntry>),
) -> Result<bool> {
    let mut opens = true;
    // One applied to nothing yet is listed all the same.
    let mut left = match store.admitted(vault, &device)? {
        0 => u64::MAX,
        admitted => admitted,
    };
    vault.each_segment(store.owner(), device, |envelope| {
        if left == 0 {
            return false;
        }
        left -= 1;
        match store.open_segment(&envelope) {
            Ok(body) => take(body.entries),
            Err(_) => opens = false,
        }
        opens
    })?;
    Ok(opens)
}

/// Apply those of a run of log entries written by `until` to the running answer.
fn fold(entries: Vec<LogEntry>, until: u64, said: &mut BTreeMap<String, Said>) {
    for entry in entries {
        if entry.recorded_unix > until {
            continue;
        }
        match entry.operation {
            Operation::Upsert { path, entry } => said.entry(path).or_default().write(entry),
            Operation::Remove { path, version } => said.entry(path).or_default().delete(version),
        }
    }
}

/// Add what one whole chain said to the running answer.
fn merge(chain: BTreeMap<String, Said>, said: &mut BTreeMap<String, Said>) {
    for (path, one) in chain {
        let known = said.entry(path).or_default();
        for version in one.deletes {
            known.delete(version);
        }
        for entry in one.latest {
            known.write(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn store(root: &std::path::Path, seed: u8) -> Store {
        Store::open_for_testing(
            root,
            UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
            crate::ChunkerConfig::default(),
        )
        .expect("store")
    }

    /// A listing with nothing changed opens no segment again, and any change of
    /// a log is in the next one: an entry not sealed yet, a segment of this
    /// device, one of another. Sabotage: keep no walk; or answer the kept one
    /// whatever the logs are.
    #[test]
    fn red_team_the_logs_are_walked_again_when_they_moved_and_only_then() {
        let dir = tempfile::tempdir().expect("temp dir");
        let here = store(&dir.path().join("here"), 1);
        let sibling = store(&dir.path().join("sibling"), 2);
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let walked = || walk_vault(&here, &vault).expect("walk");
        let mut last = walked();
        let mut moved = |paths: usize, why: &str| {
            let now = walked();
            assert!(!Arc::ptr_eq(&last, &now), "{why}: the old walk answers");
            assert_eq!(now.latest.len(), paths, "{why}");
            assert!(Arc::ptr_eq(&now, &walked()), "{why}: walked for nothing");
            last = now;
        };

        here.write_file("a.txt", b"a").expect("write");
        moved(1, "written, not sealed");
        here.flush_segment().expect("flush");
        moved(1, "sealed");
        sibling.write_file("b.txt", b"b").expect("write");
        let segment = sibling.flush_segment().expect("flush").expect("one");
        vault.put_segment(&segment).expect("put");
        moved(2, "a sibling's segment");
    }

    /// A question about a large account reads its logs once, sees what changes
    /// meanwhile, and leaves nothing of it in memory. Sabotages: hold nothing;
    /// answer the listing held whatever the logs are; keep it afterwards.
    #[test]
    fn red_team_a_large_account_is_read_once_a_question_and_not_kept_after() {
        let dir = tempfile::tempdir().expect("temp dir");
        let here = store(&dir.path().join("here"), 1);
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        here.write_file("a.txt", b"a").expect("write");
        MOST.set(PATH_BYTES);
        let made = |of: &dyn Fn()| {
            let before = MADE.get();
            of();
            MADE.get() - before
        };
        let ask = || drop(walk_vault(&here, &vault).expect("walk"));
        let is_kept = || here.walked().last().walk.is_some();
        assert!(made(&|| (0..3).for_each(|_| ask())) == 3, "kept for good");

        let first = here.hold_listing();
        let within = here.hold_listing();
        assert_eq!(made(&|| (0..3).for_each(|_| ask())), 1);
        drop(within);
        assert_eq!(made(&ask), 0, "the end of one question ended another's");
        here.write_file("b.txt", b"b").expect("write");
        assert_eq!(made(&ask), 1);
        assert_eq!(walk_vault(&here, &vault).expect("walk").latest.len(), 2);
        drop(first);
        assert!(!is_kept(), "a large listing stays in memory");
        let offer = crate::sharing::Share {
            id: crate::sharing::ShareId::from_bytes([1; 16]),
            side: crate::sharing::Side::Takes,
            account: here.owner(),
            name: "alice".to_owned(),
            folder: "trip".to_owned(),
            may_edit: false,
            stands: true,
        };
        crate::sharing::tell_offered(&here, &vault, offer.id, Some(&offer)).expect("tell");
        let offers = || {
            let told = crate::sharing::offered(&here, &vault).expect("offers");
            assert_eq!(told.len(), 1);
        };
        assert_eq!(made(&offers), 1, "read once for each part of a question");

        MOST.set(KEPT_BYTES);
        drop(here.hold_listing());
        ask();
        assert!(is_kept(), "a small one is kept");
    }

    /// An album of many photos named a second time reads the logs once, however
    /// many it has. Two asked under one name are one file, and a name that is
    /// taken stays as it is. Sabotage: walk them for each.
    #[test]
    fn red_team_many_files_named_again_read_the_logs_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let here = store(&dir.path().join("here"), 1);
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let both: Vec<_> = (0..40)
            .map(|at| (format!("own/{at}"), format!("album/{at}")))
            .collect();
        for (own, _) in &both {
            here.write_file(own, own.as_bytes()).expect("write");
        }
        here.write_file("album/taken", b"mine").expect("write");
        let mut pairs: Vec<(&str, &str)> = both.iter().map(|(a, b)| (&**a, &**b)).collect();
        pairs.extend([
            ("own/1", "album/taken"),
            ("own/1", "album/0"),
            ("no", "album/no"),
        ]);
        let before = MADE.get();
        let named = crate::keep_beside_many(&here, &vault, &pairs).expect("named");
        assert_eq!(MADE.get() - before, 1, "the logs were read for each file");
        assert_eq!(named, both.iter().map(|(_, copy)| copy.clone()).collect());
        for (path, holds) in [("album/0", "own/0"), ("album/taken", "mine")] {
            let now = here.read_file(path).expect("read").expect("there");
            assert_eq!(now, holds.as_bytes(), "{path}");
        }
    }

    /// A file edited on another machine, whose log came before its content, is
    /// copied as it is now, not as this machine still holds it. Sabotage: copy
    /// the version held here.
    #[test]
    fn red_team_a_copy_is_of_the_newest_version_whatever_is_held_here() {
        let dir = tempfile::tempdir().expect("temp dir");
        let here = store(&dir.path().join("here"), 1);
        let sibling = store(&dir.path().join("sibling"), 2);
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let theirs = Vault::open(dir.path().join("theirs")).expect("vault");
        here.write_file("a.txt", b"first").expect("write");
        let segment = here.flush_segment().expect("flush").expect("one");
        theirs.put_segment(&segment).expect("put");
        let known = walk_vault(&sibling, &theirs).expect("walk");
        let seen = &known.latest["a.txt"].version;
        let edited = sibling.write_file("edited", b"second").expect("write");
        sibling
            .place("a.txt", &edited, true, Some(seen))
            .expect("edit");
        let segment = sibling.flush_segment().expect("flush").expect("one");
        vault.put_segment(&segment).expect("put");

        crate::keep_beside_many(&here, &vault, &[("a.txt", "copy.txt")]).expect("copied");
        let latest = &walk_vault(&here, &vault).expect("walk").latest;
        let copied = latest["copy.txt"].file.as_ref().expect("a file");
        assert_eq!(copied.content_hash, edited.content_hash);
    }

    /// Whatever order the logs are read in, one version keeps the name and the
    /// same ones are set aside: a delete, an edit that saw the version it lost
    /// to, a file written anew once a delete's trace was gone. Sabotages: no
    /// contest once the winner was edited; a version one set aside has seen
    /// taken for another; a delete forgotten once something was written since.
    #[test]
    fn red_team_a_path_reads_the_same_in_whatever_order_the_logs_come() {
        use itsanas_crypto::DeviceId;
        let device = |byte: u8| DeviceId::from_bytes([byte; 32]);
        let after = |seen: &VersionVector, byte: u8, at: u64| seen.advanced(device(byte), at);
        let base = after(&VersionVector::new(), 5, 1);
        for authors in [
            [1, 2, 3],
            [1, 3, 2],
            [2, 1, 3],
            [2, 3, 1],
            [3, 1, 2],
            [3, 2, 1],
        ] {
            let [one, two, three] = authors;
            let apart = after(&base, one, 10);
            let first = after(&base, two, 10);
            let second = after(&first, three, 20);
            let gone = after(&base, one, 30);
            let anew = after(&VersionVector::new(), two, 40);
            let histories: [&[(&VersionVector, u8)]; 3] = [
                &[(&base, 5), (&apart, one), (&first, two), (&second, three)],
                &[(&base, 5), (&gone, 0), (&anew, two)],
                &[(&apart, one), (&first, two), (&gone, 0), (&second, three)],
            ];
            for history in histories {
                let mut answers = std::collections::BTreeSet::new();
                for order in orders(history.len()) {
                    let mut said = Said::default();
                    for at in order {
                        let (version, author) = history[at];
                        if author == 0 {
                            said.delete(version.clone());
                            continue;
                        }
                        said.write(FileEntry {
                            size: at as u64,
                            modified_unix: 0,
                            content_hash: *blake3::hash(format!("{author} {at}").as_bytes())
                                .as_bytes(),
                            chunks: Vec::new(),
                            version: version.clone(),
                            author: device(author),
                        });
                    }
                    let known = said.stands();
                    let name = |file: &FileEntry| file.version.key();
                    let mut aside: Vec<String> = known.aside.iter().map(name).collect();
                    aside.sort();
                    answers.insert((known.file.as_ref().map(name), aside));
                }
                assert_eq!(answers.len(), 1, "{authors:?}: {answers:#?}");
            }
        }
    }

    /// Every order of `count` things.
    fn orders(count: usize) -> Vec<Vec<usize>> {
        (0..count).fold(vec![Vec::new()], |orders, next| {
            let put = |order: &Vec<usize>, at: usize| {
                let mut order = order.clone();
                order.insert(at, next);
                order
            };
            orders
                .iter()
                .flat_map(|order| {
                    (0..=order.len())
                        .map(|at| put(order, at))
                        .collect::<Vec<_>>()
                })
                .collect()
        })
    }
}
