//! A new device of the account takes over what the store of the one it
//! replaces holds: the files that are nowhere else come whole, and those the
//! replaced one wrote are said again, since no machine reads the log of a
//! device withdrawn from the account.

use std::collections::BTreeSet;

use itsanas_crypto::{ChunkId, DeviceId};

use super::{walk::walk_vault, write_again};
use crate::{
    error::{Result, StoreError},
    oplog::{FileEntry, LogEntry, Operation, SegmentEnvelope},
    store::Store,
    vault::Vault,
};

/// What came of [`take_over`], in files that were on that disk alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakenOver {
    /// Here now, whole.
    pub brought: usize,
    /// Still in the old store alone: no room here, or not read there.
    pub left: usize,
}

/// Take over `old`, the store of a device this one replaces, opened with the
/// account's keys and any device key. Done again, it goes on with what was
/// left. A file is not brought where `room`, the bytes free here, is short.
///
/// # Errors
///
/// When `old` is another account's, or a store cannot be read or written:
/// `old` is never written, and what is in it alone is still there.
pub fn take_over(
    store: &Store,
    vault: &Vault,
    old: &Store,
    room: impl Fn() -> Option<u64>,
    now: u64,
) -> Result<TakenOver> {
    let chain = old.segments()?;
    if chain.iter().any(|segment| segment.owner != store.owner()) {
        return Err(StoreError::Corrupt(
            "the store to take over is another account's".to_owned(),
        ));
    }
    vault.put_segments(&chain)?;

    let alone: BTreeSet<ChunkId> = old
        .under_replicated(2, now)?
        .into_iter()
        .map(|risk| risk.chunk)
        .collect();
    let unsaid = old.unsealed_entries()?;
    let mut over = Over {
        store,
        old,
        room: &room,
        taken: TakenOver::default(),
    };
    let tried = over.bring_files(&alone, &unsaid)?;
    say_unsealed_deletes(store, old, &unsaid)?;
    over.bring_renamed(vault, &alone, &tried)?;
    over.bring_protected(now)?;
    if let Some(author) = chain.first().map(|segment| segment.device) {
        crate::deletion::carry_rules(store, vault, &author)?;
        say_deletes(store, vault, &chain)?;
        say_files(store, vault, author)?;
    }
    store.flush_segment()?;
    Ok(over.taken)
}

/// One store taken over by another.
struct Over<'a> {
    store: &'a Store,
    old: &'a Store,
    room: &'a dyn Fn() -> Option<u64>,
    taken: TakenOver,
}

impl Over<'_> {
    /// Bring the files at the names they have in the old store; answers those
    /// brought or left.
    fn bring_files(
        &mut self,
        alone: &BTreeSet<ChunkId>,
        unsaid: &[LogEntry],
    ) -> Result<BTreeSet<String>> {
        let unsent: BTreeSet<&str> = unsaid.iter().map(|entry| entry.operation.path()).collect();
        let mut tried = BTreeSet::new();
        for (path, entry) in self.old.entries()? {
            let only_there = unsent.contains(path.as_str())
                || entry.chunks.iter().any(|chunk| alone.contains(chunk));
            if !only_there || self.store.version_at(&path)?.dominates(&entry.version) {
                continue;
            }
            self.bring_one(&path, &entry);
            tried.insert(path);
        }
        Ok(tried)
    }

    /// Bring what is there alone under a name it was given since, here or on
    /// another machine: the old name is gone, and the content is a file still.
    fn bring_renamed(
        &mut self,
        vault: &Vault,
        alone: &BTreeSet<ChunkId>,
        tried: &BTreeSet<String>,
    ) -> Result<()> {
        if alone.iter().all(|chunk| self.store.has_chunk(chunk)) {
            return Ok(());
        }
        let walk = walk_vault(self.store, vault)?;
        for (path, latest) in &walk.latest {
            let Some(file) = &latest.file else {
                continue;
            };
            let is_there = |chunk| alone.contains(chunk) && !self.store.has_chunk(chunk);
            if !tried.contains(path) && file.chunks.iter().any(is_there) {
                self.bring_one(path, file);
            }
        }
        Ok(())
    }

    fn bring_one(&mut self, path: &str, entry: &FileEntry) {
        let brought = self.fits(entry) && self.bring(path, entry).unwrap_or(false);
        // The account's own files go with the others, and are nobody's to count.
        let counted = usize::from(!crate::deletion::is_reserved(path) || !brought);
        if brought {
            self.taken.brought += counted;
        } else {
            self.taken.left += counted;
        }
    }

    /// Bring what the old device protected from a delete made elsewhere
    /// ([`crate::deletion::protect`]): it is in no list of files.
    fn bring_protected(&mut self, now: u64) -> Result<()> {
        let record = crate::deletion::read_protected(self.old.root());
        let kept = record.map_err(|error| StoreError::io(self.old.root(), error))?;
        for (path, (due, entry)) in kept {
            // One brought back since is a file again.
            if due <= now || self.store.stat(&path)?.is_some() {
                continue;
            }
            if self.fits(&entry) && self.bring_chunks(&entry).unwrap_or(false) {
                crate::deletion::keep_protected(self.store, &path, due, entry)?;
            } else {
                self.taken.left += 1;
            }
        }
        Ok(())
    }

    fn fits(&self, entry: &FileEntry) -> bool {
        (self.room)().is_none_or(|room| room > entry.size)
    }

    /// Bring the file the old store has the content of to `path`, whole or not
    /// at all.
    fn bring(&self, path: &str, entry: &FileEntry) -> Result<bool> {
        if !self.bring_chunks(entry)? {
            return Ok(false);
        }
        self.store.place(path, entry, true, Some(&entry.version))?;
        Ok(true)
    }

    fn bring_chunks(&self, entry: &FileEntry) -> Result<bool> {
        for chunk in &entry.chunks {
            if self.store.has_chunk(chunk) {
                continue;
            }
            let Some(sealed) = self.old.blobs().get(chunk)? else {
                return Ok(false);
            };
            if !self.store.accept_chunk(chunk, &sealed)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Say again the deletes the old device had not sealed.
fn say_unsealed_deletes(store: &Store, old: &Store, unsaid: &[LogEntry]) -> Result<()> {
    for entry in unsaid {
        if let Operation::Remove { path, version } = &entry.operation
            && old.stat(path)?.is_none()
            && store.stat(path)?.is_none()
            && !store.version_at(path)?.dominates(version)
        {
            store.remove_unheld(path, version)?;
        }
    }
    Ok(())
}

/// Say again the deletes of `chain` that are still the last word on their
/// path: a phone seals them at once, and one made with no network is in that
/// log alone.
fn say_deletes(store: &Store, vault: &Vault, chain: &[SegmentEnvelope]) -> Result<()> {
    let walk = walk_vault(store, vault)?;
    for segment in chain {
        for entry in store.open_segment(segment)?.entries {
            if let Operation::Remove { path, version } = &entry.operation
                && let Some(latest) = walk.latest.get(path)
                && latest.file.is_none()
                && version.dominates(&latest.version)
                && !store.version_at(path)?.dominates(version)
            {
                store.remove_unheld(path, version)?;
            }
        }
    }
    Ok(())
}

/// Say again the files whose last version `author` wrote.
fn say_files(store: &Store, vault: &Vault, author: DeviceId) -> Result<()> {
    let walk = walk_vault(store, vault)?;
    let mut paths: BTreeSet<&str> = BTreeSet::new();
    for (path, latest) in &walk.latest {
        let its = latest
            .file
            .as_ref()
            .is_some_and(|file| file.author == author);
        if its && store.stat(path)?.is_none() {
            paths.insert(path);
        }
    }
    write_again(store, vault, &paths)
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, UserKeys};

    use super::*;
    use crate::{Presence, catalogue, known_at};

    const NOW: u64 = 1_800_000_000;

    struct Two {
        dir: tempfile::TempDir,
        master: MasterSecret,
        old: Store,
        new: Store,
        vault: Vault,
    }

    fn two() -> Two {
        let dir = tempfile::tempdir().expect("tempdir");
        let master = MasterSecret::generate().expect("master");
        let open = |name: &str| {
            let device = DeviceKeys::generate().expect("device");
            Store::open(dir.path().join(name), UserKeys::derive(&master), device).expect("store")
        };
        let (old, new) = (open("old"), open("new"));
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        Two {
            dir,
            master,
            old,
            new,
            vault,
        }
    }

    fn at(store: &Store, vault: &Vault, path: &str) -> Option<Presence> {
        known_at(store, vault, path)
            .expect("listing")
            .map(|known| known.presence)
    }

    /// Nobody applies the log of a withdrawn device: a photo it had sent was
    /// safe on a host and in no list any more. The new device says it again.
    /// Sabotage: leave out what the old device wrote.
    #[test]
    fn red_team_what_a_replaced_device_wrote_is_said_again_by_the_new_one() {
        let two = two();
        two.old.write_file("sent.jpg", b"a photo").expect("write");
        two.old.flush_segment().expect("flush");
        let host = DeviceKeys::generate().expect("host").device_id();
        let chunks = two
            .old
            .stat("sent.jpg")
            .expect("stat")
            .expect("file")
            .chunks;
        two.old.note_seen_at(&host, NOW).expect("seen");
        two.old.record_stored_at(&chunks, &host, NOW).expect("held");

        let taken = take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!(taken, TakenOver::default(), "it is on a host too");
        assert_eq!(at(&two.new, &two.vault, "sent.jpg"), Some(Presence::Absent));
        let elsewhere = Vault::open(two.dir.path().join("elsewhere")).expect("vault");
        for segment in two.new.segments().expect("chain") {
            elsewhere.put_segment(&segment).expect("put");
        }
        let device = DeviceKeys::generate().expect("device");
        let third = Store::open(
            two.dir.path().join("third"),
            UserKeys::derive(&two.master),
            device,
        )
        .expect("store");
        assert_eq!(
            catalogue(&third, &elsewhere).expect("listing").files.len(),
            1,
            "a machine that reads the new device's log alone does not know the photo"
        );
    }

    /// What nobody else holds comes whole, once; what has no room stays in the
    /// old store and comes when there is some; a delete not sent yet stays one.
    /// Sabotage: count what did not fit as brought; or bring back a file edited
    /// here since.
    #[test]
    fn red_team_what_only_the_replaced_device_held_comes_whole_or_stays_counted() {
        let two = two();
        two.old
            .write_file("kept.txt", b"nowhere else")
            .expect("write");
        two.old.write_file("gone.txt", b"deleted").expect("write");
        two.old.flush_segment().expect("flush");
        two.old.write_file("unsaid.txt", b"").expect("write");
        two.old.remove_file("gone.txt").expect("delete");

        let none = take_over(&two.new, &two.vault, &two.old, || Some(0), NOW).expect("over");
        assert_eq!((none.brought, none.left), (0, 2), "nothing fits");
        let all = take_over(&two.new, &two.vault, &two.old, || Some(1 << 30), NOW).expect("over");
        assert_eq!((all.brought, all.left), (2, 0));
        assert_eq!(
            two.new.read_file("kept.txt").expect("read").as_deref(),
            Some(b"nowhere else".as_slice())
        );
        assert_eq!(at(&two.new, &two.vault, "gone.txt"), None);

        two.new
            .write_file("kept.txt", b"edited here")
            .expect("write");
        let again = take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!(again, TakenOver::default());
        assert_eq!(
            two.new.read_file("kept.txt").expect("read").as_deref(),
            Some(b"edited here".as_slice()),
            "the old store came back over what was written since"
        );
    }

    /// A file left in the old store for want of room, then renamed, was taken for
    /// dealt with: its old name was gone, and the store that alone had its
    /// content was deleted. Sabotage: look at the names it had there alone.
    #[test]
    fn red_team_a_file_left_in_the_old_store_and_renamed_since_still_comes() {
        let two = two();
        two.old.write_file("trip.mp4", b"a video").expect("write");
        two.old.flush_segment().expect("flush");
        let none = take_over(&two.new, &two.vault, &two.old, || Some(0), NOW).expect("over");
        assert_eq!((none.brought, none.left), (0, 1));
        crate::rename_known(&two.new, &two.vault, "trip.mp4", "2026/trip.mp4").expect("rename");
        let none = take_over(&two.new, &two.vault, &two.old, || Some(0), NOW).expect("over");
        assert_eq!((none.brought, none.left), (0, 1), "the only copy is there");
        let all = take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!((all.brought, all.left), (1, 0));
        let read = two.new.read_file("2026/trip.mp4").expect("read");
        assert_eq!(read.as_deref(), Some(b"a video".as_slice()));
        assert_eq!(at(&two.new, &two.vault, "trip.mp4"), None);
    }

    /// What the replaced device protected from a delete made elsewhere was in no
    /// list of files: neither brought nor counted, it went with the old store.
    /// It is protected here, and so is what is deleted next. Sabotage: leave the
    /// record out; or the machine's own rules.
    #[test]
    fn red_team_what_the_replaced_device_protected_is_protected_here() {
        use crate::deletion::{Receive, Rules, protected, restore_protected, rules_here};
        let two = two();
        let rules = Rules {
            receive: Receive::Protect,
            days: 90,
            ..Rules::default()
        };
        crate::deletion::set_rules_here(&two.old, &two.vault, Some(&rules)).expect("rules");
        two.old.write_file("photo.jpg", b"a photo").expect("write");
        two.old.flush_segment().expect("flush");
        let entry = two.old.stat("photo.jpg").expect("stat").expect("file");
        let sibling = DeviceKeys::generate().expect("device").device_id();
        let gone = Operation::Remove {
            path: "photo.jpg".to_owned(),
            version: entry.version.advanced(sibling, 1),
        };
        crate::deletion::protect(&two.old, &sibling, &gone, NOW).expect("protect");
        two.old.remove_file("photo.jpg").expect("applied");
        two.old.flush_segment().expect("flush");

        let none = take_over(&two.new, &two.vault, &two.old, || Some(0), NOW).expect("over");
        assert_eq!(none.left, 1, "the last copy counts for nothing");
        let all = take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!(all.left, 0);
        assert_eq!(protected(two.new.root()).len(), 1);
        assert_eq!(rules_here(&two.new, &two.vault).expect("rules"), rules);
        assert!(restore_protected(&two.new, "photo.jpg").expect("restore"));
        let read = two.new.read_file("photo.jpg").expect("read");
        assert_eq!(read.as_deref(), Some(b"a photo".as_slice()));
        // Brought back, it is no deleted file any more; its rules may go too.
        crate::deletion::set_rules_here(&two.new, &two.vault, None).expect("rules");
        take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!(protected(two.new.root()).len(), 0);
        assert_eq!(
            rules_here(&two.new, &two.vault).expect("rules"),
            Rules::default()
        );
    }

    /// A phone seals its deletes at once: made with no network, they were in the
    /// old log, which nobody reads once its device is withdrawn, and the other
    /// machines kept the files for good. Sabotage: say again only what was not
    /// sealed.
    #[test]
    fn red_team_a_delete_sealed_before_the_keys_were_replaced_is_said_again() {
        let two = two();
        two.old.write_file("gone.txt", b"deleted").expect("write");
        let sent = two.old.flush_segment().expect("flush").expect("segment");
        two.old.remove_file("gone.txt").expect("delete");
        two.old.flush_segment().expect("flush");
        take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");

        let device = DeviceKeys::generate().expect("device");
        let master = UserKeys::derive(&two.master);
        let third = Store::open(two.dir.path().join("third"), master, device).expect("store");
        let elsewhere = Vault::open(two.dir.path().join("elsewhere")).expect("vault");
        elsewhere.put_segment(&sent).expect("put");
        assert!(at(&third, &elsewhere, "gone.txt").is_some());
        for segment in two.new.segments().expect("chain") {
            elsewhere.put_segment(&segment).expect("put");
        }
        assert_eq!(at(&third, &elsewhere, "gone.txt"), None);
        let said = two.new.next_sequence().expect("sequence");
        take_over(&two.new, &two.vault, &two.old, || None, NOW).expect("over");
        assert_eq!(two.new.next_sequence().expect("sequence"), said, "again");
    }

    /// A store of another account gives nothing and says so. Sabotage: leave
    /// out the owner.
    #[test]
    fn red_team_the_store_of_another_account_is_not_taken_over() {
        let (mine, theirs) = (two(), two());
        theirs.old.write_file("theirs.txt", b"x").expect("write");
        theirs.old.flush_segment().expect("flush");
        assert!(take_over(&mine.new, &mine.vault, &theirs.old, || None, NOW).is_err());
        assert_eq!(mine.new.list().expect("list"), [] as [String; 0]);
    }
}
