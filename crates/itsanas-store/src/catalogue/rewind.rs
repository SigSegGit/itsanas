//! The account, or one folder of it, as it was at a time: what changed since,
//! and putting it back.
//!
//! The logs say every version a file had and when it was written, so nothing is
//! recorded for this. Putting back writes each file's version of then as a new
//! one, as [`bring_back_version`](super::bring_back_version) does for a single
//! file: what is replaced stays a version, and going back to a minute ago
//! undoes it.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::{ChunkId, DeviceId};

use super::walk::{Cut, Walk, walk_cut, walk_until, walk_vault};
use super::{Known, after_what_lost, catalogue};
use crate::deletion::{self, Trashed};
use crate::error::{Result, StoreError};
use crate::oplog::{FileEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;
use crate::version::CausalOrder;

/// What became of a file since the time gone back to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Since {
    /// It holds something else now.
    Edited,
    /// It is in the trash, or gone.
    Deleted,
    /// It is under this name now, and the name it had is listed as deleted.
    Moved,
    /// It was not in the account.
    Added,
}

impl Since {
    /// Its name in a list a program reads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Edited => "edited",
            Self::Deleted => "deleted",
            Self::Moved => "moved",
            Self::Added => "added",
        }
    }
}

/// A file that is not as it was.
#[derive(Clone, Debug)]
pub struct Changed {
    /// Its path.
    pub path: String,
    /// What became of it.
    pub since: Since,
    /// Its size then; now, for one that was not there.
    pub size: u64,
    /// What it was, to write again. None for one that was not there.
    then: Option<FileEntry>,
    /// It is the same file, waiting in the trash: nothing has to be written.
    waits: bool,
    now: Option<Known>,
}

impl Changed {
    /// Whether all there is to do is take it out of the trash, where it waits.
    #[must_use]
    pub const fn is_waiting(&self) -> bool {
        self.waits
    }

    /// The chunks of what it was that are not on this machine.
    pub fn lacking<'a>(&'a self, store: &'a Store) -> impl Iterator<Item = ChunkId> + 'a {
        let written = self.then.iter().filter(|_| !self.waits);
        written
            .flat_map(|entry| &entry.chunks)
            .filter(|chunk| !store.has_chunk(chunk))
            .copied()
    }
}

/// What going back to a time would do.
#[derive(Clone, Debug, Default)]
pub struct Rewind {
    /// How many files there were then.
    pub had: usize,
    /// Those that are not as they were, by path.
    pub changed: Vec<Changed>,
}

/// What [`go_back`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Returned {
    /// Files as they were again.
    pub back: usize,
    /// Files that were not there, or not under that name, now in the trash.
    pub trashed: usize,
    /// Files left as they are: what they were is not on this machine, or the
    /// trash has no name for them.
    pub left: usize,
}

/// Whether the trash hides a file of this date and size.
fn hidden(trashed: Option<&Trashed>, modified: u64, size: u64) -> bool {
    trashed.is_some_and(|trashed| {
        let tag = deletion::version_tag(modified, size);
        trashed.version.as_ref().is_none_or(|gone| *gone == tag)
    })
}

/// What is not, among the paths `covers` says, as it was at `at`, by the clocks
/// of the machines that wrote it.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn changed_since(
    store: &Store,
    vault: &Vault,
    at: u64,
    covers: impl Fn(&str) -> bool,
) -> Result<Rewind> {
    let was = walk_until(store, vault, at)?;
    changed_from(store, vault, &was, at, covers)
}

/// How many of `device`'s segments were here at `since`; `None` when this
/// machine has nothing from that long ago, and can only go by their dates, and
/// for its own.
fn here_by(store: &Store, vault: &Vault, device: DeviceId, since: u64) -> Result<Option<u64>> {
    let owner = store.owner();
    if device == store.device_id() {
        return Ok(None);
    }
    for (other, _, _) in vault.heads_for(owner)? {
        if vault.length_as_of(owner, other, since)? > 0 {
            return vault.length_as_of(owner, device, since).map(Some);
        }
    }
    Ok(None)
}

/// What `device` alone changed since `since`, among the paths `covers` says: a
/// file another machine wrote after it is that one's, and left out.
///
/// Counted from when its log came here and not by the dates in it, which are
/// its own word: whoever holds a stolen machine writes those it likes. So what
/// it did while it was away counts from when it was heard.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn changed_by(
    store: &Store,
    vault: &Vault,
    device: DeviceId,
    since: u64,
    covers: impl Fn(&str) -> bool,
) -> Result<Rewind> {
    let kept = here_by(store, vault, device, since)?;
    let cut = Cut::Of {
        device,
        kept,
        since,
    };
    let was = walk_cut(store, vault, &cut)?;
    changed_from(store, vault, &was, since, covers)
}

/// What the log of another machine names in what came of it lately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Named {
    /// How many files: the most [`changed_by`] can find.
    pub files: usize,
    /// The most of them it wrote within `span` seconds.
    pub at_once: usize,
}

/// What the log of `device`, another machine, names in what came since `since`,
/// for the cost of what came. Weeks of work heard at once were not done at once:
/// how close together they were is by its own dates, none of them before the
/// rest of its log came here, which it cannot have written later.
///
/// # Errors
///
/// When the vault cannot be read.
pub fn named_by(
    store: &Store,
    vault: &Vault,
    device: DeviceId,
    since: u64,
    span: u64,
) -> Result<Named> {
    let Some(kept) = here_by(store, vault, device, since)? else {
        return Ok(Named::default());
    };
    let owner = store.owner();
    let earliest = match kept.checked_sub(1) {
        Some(last) => vault.came_at(owner, device, last)?,
        None => 0,
    };
    let mut left = store.admitted(vault, &device)?.saturating_sub(kept);
    let mut written: Vec<(u64, String)> = Vec::new();
    vault.each_segment_from(owner, device, kept, |envelope| {
        if left == 0 {
            return false;
        }
        left -= 1;
        let Ok(body) = store.open_segment(&envelope) else {
            return false;
        };
        for entry in body.entries {
            let (Operation::Upsert { path, .. } | Operation::Remove { path, .. }) = entry.operation;
            if !deletion::is_reserved(&path) {
                written.push((entry.recorded_unix.max(earliest), path));
            }
        }
        true
    })?;
    written.sort_unstable();
    let mut within: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut first, mut at_once) = (0, 0);
    for (at, path) in &written {
        *within.entry(path).or_default() += 1;
        while written[first].0.saturating_add(span) < *at {
            let gone = written[first].1.as_str();
            if let Some(times) = within.get_mut(gone) {
                *times -= 1;
                if *times == 0 {
                    within.remove(gone);
                }
            }
            first += 1;
        }
        at_once = at_once.max(within.len());
    }
    let files: BTreeSet<&str> = written.iter().map(|(_, path)| path.as_str()).collect();
    Ok(Named {
        files: files.len(),
        at_once,
    })
}

/// [`changed_since`], from `was`, what the account was at `at`.
fn changed_from(
    store: &Store,
    vault: &Vault,
    was: &Walk,
    at: u64,
    covers: impl Fn(&str) -> bool,
) -> Result<Rewind> {
    let mut then: BTreeMap<&str, &FileEntry> = BTreeMap::new();
    let mut trashed_then: BTreeMap<String, Trashed> = BTreeMap::new();
    for (path, latest) in &was.latest {
        let Some(entry) = &latest.file else { continue };
        if let Some(trashed) = deletion::parse_marker(path) {
            trashed_then.insert(trashed.path.clone(), trashed);
        } else if !deletion::is_reserved(path) && covers(path) {
            then.insert(path, entry);
        }
    }
    let gone = super::private::Gone::of(store, vault)?;
    then.retain(|path, _| !gone.hides(path, at));
    then.retain(|path, entry| !hidden(trashed_then.get(*path), entry.modified_unix, entry.size));

    let trashed = deletion::shared(store, vault)?;
    let walk = walk_vault(store, vault)?;
    let mut listed: BTreeMap<String, Known> = catalogue(store, vault)?
        .files
        .into_iter()
        .filter(|known| covers(&known.path))
        .map(|known| (known.path.clone(), known))
        .collect();
    // A version written elsewhere and not yet applied here is what the file is
    // now: this machine's own is as it was, and nothing seemed to have changed.
    for (path, latest) in &walk.latest {
        let Some(known) = listed.get_mut(path) else {
            continue;
        };
        let behind = store.stat(path)?.is_some_and(|mine| {
            matches!(latest.version.compare(&mine.version), CausalOrder::After)
        });
        match &latest.file {
            Some(entry) if behind => {
                known.size = entry.size;
                known.modified_unix = entry.modified_unix;
                known.content_hash = entry.content_hash;
            }
            None if behind => drop(listed.remove(path)),
            _ => {}
        }
    }
    let (waiting, now): (BTreeMap<_, _>, BTreeMap<_, _>) = listed
        .into_iter()
        .partition(|(path, known)| hidden(trashed.get(path), known.modified_unix, known.size));

    let mut changed = Vec::new();
    let mut gone: BTreeMap<[u8; 32], usize> = BTreeMap::new();
    for (path, entry) in &then {
        let known = now.get(*path);
        if known.is_some_and(|known| known.content_hash == entry.content_hash) {
            // Back already, by a call before this one that had no time for the
            // name it had moved to.
            let again = walk.latest.get(*path);
            if again.is_some_and(|latest| latest.version != entry.version) {
                *gone.entry(entry.content_hash).or_default() += 1;
            }
            continue;
        }
        let since = if known.is_some() {
            Since::Edited
        } else {
            *gone.entry(entry.content_hash).or_default() += 1;
            Since::Deleted
        };
        changed.push(Changed {
            path: (*path).to_owned(),
            since,
            size: entry.size,
            then: Some((*entry).clone()),
            waits: waiting
                .get(*path)
                .is_some_and(|known| known.content_hash == entry.content_hash),
            now: None,
        });
    }
    for (path, known) in now {
        if then.contains_key(path.as_str()) {
            continue;
        }
        // Empty files are all alike, and none of them moved for that.
        let left = gone.get_mut(&known.content_hash).filter(|_| known.size > 0);
        let since = match left {
            Some(left) if *left > 0 => {
                *left -= 1;
                Since::Moved
            }
            _ => Since::Added,
        };
        changed.push(Changed {
            path,
            since,
            size: known.size,
            then: None,
            waits: false,
            now: Some(known),
        });
    }
    changed.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Rewind {
        had: then.len(),
        changed,
    })
}

/// Make `chosen` what they were, on every machine. A file that was not there
/// goes to the account's trash for `days`; nothing is deleted for good.
///
/// # Errors
///
/// When the store cannot be written. What was done before stays done, and
/// [`changed_since`] lists what is left.
pub fn go_back(store: &Store, vault: &Vault, chosen: &[&Changed], days: u64) -> Result<Returned> {
    let mut done = Returned::default();
    let ended = write_back(store, vault, chosen, days, &mut done);
    // Even when it ended early: what was written did happen.
    store.flush_segment()?;
    ended.map(|()| done)
}

fn write_back(
    store: &Store,
    vault: &Vault,
    chosen: &[&Changed],
    days: u64,
    done: &mut Returned,
) -> Result<()> {
    let walk = walk_vault(store, vault)?;
    let now = crate::now_unix();
    let mut out_of_trash = BTreeSet::new();
    for one in chosen {
        let path = one.path.as_str();
        if let Some(known) = &one.now {
            match deletion::trash_shared_known(store, known, now, days) {
                Ok(()) => done.trashed += 1,
                // A path too long for the trash's own entry: the others go on.
                Err(StoreError::InvalidPath(..)) => done.left += 1,
                Err(error) => return Err(error),
            }
            continue;
        }
        let Some(then) = &one.then else { continue };
        if !one.waits {
            if one.lacking(store).next().is_some() {
                done.left += 1;
                continue;
            }
            let latest = walk.latest.get(path);
            if let Some(latest) = latest {
                after_what_lost(store, path, latest)?;
            }
            let seen = latest.map(|latest| latest.version.clone());
            store.bring_back(path, then, &seen.unwrap_or_default(), then.modified_unix)?;
        }
        out_of_trash.insert(path);
        done.back += 1;
    }
    deletion::put_back(store, vault, &out_of_trash)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn opened() -> (tempfile::TempDir, Store, Vault) {
        opened_as(1)
    }

    fn opened_as(device: u8) -> (tempfile::TempDir, Store, Vault) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([device; 32])),
            crate::ChunkerConfig::default(),
        )
        .expect("store");
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        (dir, store, vault)
    }

    /// The second after this one: what is written from now on is after `at`.
    fn next_second() -> u64 {
        let at = crate::now_unix();
        while crate::now_unix() == at {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        at
    }

    /// What a person sees, and the content of each.
    fn seen(store: &Store, vault: &Vault) -> BTreeMap<String, Vec<u8>> {
        let trashed = deletion::shared(store, vault).expect("trash");
        let listed = catalogue(store, vault).expect("list").files;
        listed
            .into_iter()
            .filter(|known| !hidden(trashed.get(&known.path), known.modified_unix, known.size))
            .map(|known| {
                let content = store.read_file(&known.path).expect("read").expect("there");
                (known.path, content)
            })
            .collect()
    }

    /// Whatever became of the files of a folder, it is as it was at the time
    /// asked, dates included, and nothing outside it moved; and going back to
    /// just before undoes that. Sabotages: `walk_until` reads everything;
    /// the trash of then is not looked at; the marker of a file brought back
    /// stays; a file moved since is left under both names.
    #[test]
    fn red_team_a_folder_goes_back_whole_and_forward_again() {
        let (_dir, store, vault) = opened();
        let put = |path: &str, text: &[u8]| {
            store.write_file(path, text).expect("write");
        };
        let trash = |path: &str| {
            deletion::trash_shared(&store, path, crate::now_unix(), 30).expect("trash");
        };
        for name in ["edited", "trashed", "gone", "moved", "same", "old", "empty"] {
            let text = if name == "empty" { "" } else { name };
            put(&format!("photos/{name}"), text.as_bytes());
        }
        put("other/edited", b"before");
        trash("photos/old");
        let before = seen(&store, &vault);
        let dated = store.stat("photos/edited").expect("stat").expect("there");
        let at = next_second();

        put("photos/edited", b"scrambled");
        put("other/edited", b"after");
        trash("photos/trashed");
        crate::remove_known(&store, &vault, "photos/gone").expect("remove");
        crate::remove_known(&store, &vault, "photos/empty").expect("remove");
        crate::rename_known(&store, &vault, "photos/moved", "photos/new/moved").expect("move");
        put("photos/added", b"added");
        put("photos/added-empty", b"");
        let after = seen(&store, &vault);
        let then = next_second();

        let photos = |path: &str| path.starts_with("photos/");
        let found = changed_since(&store, &vault, at, photos).expect("look");
        let named: Vec<_> = found
            .changed
            .iter()
            .map(|one| (one.path.as_str(), one.since))
            .collect();
        assert_eq!(
            named,
            [
                ("photos/added", Since::Added),
                ("photos/added-empty", Since::Added),
                ("photos/edited", Since::Edited),
                ("photos/empty", Since::Deleted),
                ("photos/gone", Since::Deleted),
                ("photos/moved", Since::Deleted),
                ("photos/new/moved", Since::Moved),
                ("photos/trashed", Since::Deleted),
            ]
        );
        assert_eq!(found.had, 6);
        let all = |found: &Rewind| {
            let chosen: Vec<_> = found.changed.iter().collect();
            go_back(&store, &vault, &chosen, 30).expect("back")
        };
        let done = all(&found);
        assert_eq!((done.back, done.trashed, done.left), (5, 3, 0));
        let mut expected = before;
        expected.insert("other/edited".to_owned(), b"after".to_vec());
        assert_eq!(seen(&store, &vault), expected);
        let now = store.stat("photos/edited").expect("stat").expect("there");
        assert_eq!(now.modified_unix, dated.modified_unix, "dated today");
        let again = changed_since(&store, &vault, at, photos).expect("look");
        assert!(again.changed.is_empty(), "{:?}", again.changed);

        all(&changed_since(&store, &vault, then, |_| true).expect("look"));
        assert_eq!(seen(&store, &vault), after, "going back is not undone");
    }

    /// Cut after the old names are back, going on takes the new ones away all the
    /// same. Sabotage: a file written again since is not counted as gone.
    #[test]
    fn red_team_a_move_half_undone_is_undone_by_the_next_call() {
        let (_dir, store, vault) = opened();
        for n in 0..5 {
            let text = format!("photo {n}");
            store
                .write_file(&format!("a/{n}"), text.as_bytes())
                .expect("write");
        }
        let at = next_second();
        for n in 0..5 {
            crate::rename_known(&store, &vault, &format!("a/{n}"), &format!("b/{n}"))
                .expect("move");
        }
        let found = changed_since(&store, &vault, at, |_| true).expect("look");
        let old = found
            .changed
            .iter()
            .filter(|one| one.since == Since::Deleted);
        let done = go_back(&store, &vault, &old.collect::<Vec<_>>(), 30).expect("back");
        assert_eq!(done.back, 5);
        let left = changed_since(&store, &vault, at, |_| true).expect("look");
        assert_eq!(left.changed.len(), 5);
        assert!(left.changed.iter().all(|one| one.since == Since::Moved));
    }

    /// An edit made on another machine, here in its log and not applied yet, is
    /// a change. Sabotage: the newer version of the log is not looked at.
    #[test]
    fn red_team_an_edit_not_applied_here_yet_is_seen_to_have_changed() {
        let (_dir, store, vault) = opened();
        let (_there, other, theirs) = opened_as(2);
        store.write_file("letter", b"first").expect("write");
        let pass = |from: &Store, to: &Store, kept: &Vault| {
            from.flush_segment().expect("flush");
            for envelope in from.segments().expect("segments") {
                kept.put_segment(&envelope).expect("put");
            }
            for (_, entry) in from.entries().expect("entries") {
                for chunk in &entry.chunks {
                    let sealed = from.blobs().get(chunk).expect("read").expect("here");
                    to.blobs().put(chunk, &sealed).expect("put");
                }
            }
        };
        pass(&store, &other, &theirs);
        let listed = catalogue(&other, &theirs).expect("list");
        assert_eq!(listed.files.len(), 1);
        crate::keep_from_here(&other, &theirs, "letter").expect("keep");
        let at = next_second();
        other.write_file("letter", b"second").expect("write");
        pass(&other, &store, &vault);
        let found = changed_since(&store, &vault, at, |_| true).expect("look");
        assert_eq!(found.changed.len(), 1, "nothing seems to have changed");
        assert_eq!(found.changed[0].since, Since::Edited);
    }

    /// THE ATTACK: a stolen machine rewrites and deletes the files of the account,
    /// and dates it all long ago. What it did since its log last came is undone,
    /// whatever it wrote, and nothing another machine did meanwhile: an edit made
    /// after its own, a new file, a file it never touched. Sabotages: go by its
    /// dates; leave out what every machine did.
    #[test]
    fn red_team_what_one_machine_did_is_undone_and_nothing_of_the_others() {
        let (_dir, store, vault) = opened();
        let (_there, thief, theirs) = opened_as(2);
        for name in ["edited", "gone", "mine", "same"] {
            store.write_file(name, name.as_bytes()).expect("write");
        }
        store.flush_segment().expect("flush");
        for envelope in store.segments().expect("segments") {
            theirs.put_segment(&envelope).expect("put");
        }
        let hand = |from: &Store, to: &Vault| {
            from.flush_segment().expect("flush");
            for envelope in from.segments().expect("segments") {
                to.put_segment(&envelope).expect("put");
            }
        };
        thief.write_file("first", b"before").expect("write");
        hand(&thief, &vault);
        for name in ["edited", "mine", "gone"] {
            let seen = walk_vault(&thief, &theirs).expect("walk").latest[name]
                .version
                .clone();
            if name == "gone" {
                crate::remove_known(&thief, &theirs, name).expect("remove");
                continue;
            }
            let made = thief.write_file("scrambled", b"scrambled").expect("write");
            thief.place(name, &made, true, Some(&seen)).expect("edit");
        }
        // Every date in its log says it was done before.
        let at = next_second();
        hand(&thief, &vault);
        let none = changed_since(&store, &vault, at, |_| true).expect("look");
        assert!(none.changed.is_empty(), "{:?}", none.changed);
        let latest = walk_vault(&store, &vault).expect("walk").latest["mine"]
            .version
            .clone();
        let made = store.write_file("new", b"new").expect("write");
        store
            .place("mine", &made, true, Some(&latest))
            .expect("edit");

        let by = |device| changed_by(&store, &vault, device, at, |_| true).expect("look");
        let found = by(thief.device_id());
        let named = |found: &Rewind| -> Vec<(String, Since)> {
            let changed = found.changed.iter();
            changed.map(|one| (one.path.clone(), one.since)).collect()
        };
        let of = |path: &str, since| (path.to_owned(), since);
        assert_eq!(
            named(&found),
            [
                of("edited", Since::Edited),
                of("gone", Since::Deleted),
                of("scrambled", Since::Added),
            ]
        );
        let many = named_by(&store, &vault, thief.device_id(), at, 3600).expect("count");
        assert_eq!((many.files, many.at_once), (4, 4));
        assert_eq!(
            named(&by(store.device_id())).len(),
            2,
            "its own, by its clock"
        );
        let chosen: Vec<_> = found.changed.iter().collect();
        go_back(&store, &vault, &chosen, 30).expect("back");
        let read = |path: &str| store.read_file(path).expect("read").expect("there");
        assert_eq!(
            (read("edited"), read("gone")),
            (b"edited".into(), b"gone".into())
        );
        assert_eq!((read("mine"), read("new")), (b"new".into(), b"new".into()));
        assert!(by(thief.device_id()).changed.is_empty());
    }

    /// A laptop away for weeks comes back with its work, heard at once and not
    /// done at once. One whose log came here lately cannot say that what follows
    /// was written before. Sabotages: go by when it came; believe its dates.
    #[test]
    fn red_team_weeks_of_work_heard_at_once_were_not_done_at_once() {
        let (_dir, store, vault) = opened();
        let (_there, away, _) = opened_as(2);
        store.write_file("here", b"here").expect("write");
        let hand = || {
            away.flush_segment().expect("flush");
            for envelope in away.segments().expect("segments") {
                // Those it has already are refused.
                let _ = vault.put_segment(&envelope);
            }
        };
        let write = |names: &[&str]| {
            for name in names {
                away.write_file(name, name.as_bytes()).expect("write");
            }
            next_second();
            next_second()
        };
        let named = |since| {
            let of = |span| named_by(&store, &vault, away.device_id(), since, span);
            (of(1).expect("count"), of(3600).expect("count"))
        };
        let all = |files, at_once| Named { files, at_once };
        write(&["first"]);
        hand();
        let gone = next_second();
        write(&["a", "b"]);
        write(&["c"]);
        hand();
        assert_eq!(named(gone), (all(3, 2), all(3, 3)));

        // Sealed apart, and the first of the two comes alone.
        write(&["d"]);
        let sealed = away.flush_segment().expect("flush").expect("sealed");
        write(&["e"]);
        write(&["f"]);
        vault.put_segment(&sealed).expect("put");
        let heard = next_second();
        hand();
        assert_eq!(named(heard), (all(2, 2), all(2, 2)));
    }

    /// What a file was and nobody here holds is left as it is, and said, never
    /// written as a file that opens nowhere. Sabotage: `lacking` says nothing.
    #[test]
    fn red_team_a_version_whose_content_is_gone_is_not_written_back() {
        let (_dir, store, vault) = opened();
        store.write_file("letter", b"first").expect("write");
        let at = next_second();
        store.write_file("letter", b"second").expect("write");
        store
            .collect_garbage(std::time::Duration::ZERO)
            .expect("collect");
        let found = changed_since(&store, &vault, at, |_| true).expect("look");
        let chosen: Vec<_> = found.changed.iter().collect();
        assert_eq!(chosen[0].lacking(&store).count(), 1);
        let done = go_back(&store, &vault, &chosen, 30).expect("back");
        assert_eq!((done.back, done.left), (0, 1));
        let kept = store.read_file("letter").expect("read").expect("there");
        assert_eq!(kept, b"second");
    }
}
