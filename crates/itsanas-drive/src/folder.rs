//! The folder on the disk and the account behind it, kept as one another: what
//! is saved here goes in, what changes elsewhere shows.
//!
//! Windows keeps every file it was given and never asks whether it changed, so
//! both directions need to know what it was given: [`Served`].

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use itsanas_node::Node;
use itsanas_store::Presence;

use crate::names;
use crate::served::{Content, Forgotten, Left, Served, file_in, sets_aside, stamp_of};
use crate::writes::{self, Change, Target};

/// One file of the account.
#[derive(Debug)]
pub struct File {
    pub path: String,
    pub size: u64,
    pub modified_unix: u64,
    /// Whether its bytes are on this machine.
    pub here: bool,
    pub content: Content,
}

/// The listing, derived from the logs. Not kept here: the store keeps its walk
/// of them for as long as none has moved, so it cannot be stale.
///
/// # Errors
///
/// If the account cannot be read: not an empty one, which would empty the disk.
pub fn files(node: &Node) -> io::Result<Vec<File>> {
    let catalogue = itsanas_store::catalogue(&node.store, &node.vault).map_err(io::Error::other)?;
    // What a person deleted waits in the trash, this machine's or the
    // account's, out of sight: a folder renamed leaves it there.
    let trashed = itsanas_store::trash::list(node.store.root());
    let shared = itsanas_store::deletion::shared_known_here(&node.store).unwrap_or_default();
    Ok(catalogue
        .files
        .into_iter()
        .filter(|file| !trashed.contains_key(&file.path) && !shared.contains_key(&file.path))
        .map(|file| File {
            here: file.presence == Presence::Local,
            path: file.path,
            size: file.size,
            modified_unix: file.modified_unix,
            content: file.content_hash,
        })
        .collect())
}

/// The folder at `root`, showing the account of `node`.
pub struct Folder {
    root: PathBuf,
    node: Arc<Node>,
    served: Mutex<Served>,
    look: Mutex<Sender<()>>,
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Folder")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl Folder {
    /// `look` is told when [`Self::refresh`] is wanted before its time.
    #[must_use]
    pub fn new(root: PathBuf, node: Arc<Node>, look: Sender<()>) -> Self {
        let served = Served::open(&file_in(&node.home), &root);
        Self {
            root,
            node,
            served: Mutex::new(served),
            look: Mutex::new(look),
        }
    }

    /// What Windows was given.
    pub fn served(&self) -> MutexGuard<'_, Served> {
        self.served.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Have [`Self::refresh`] run now rather than after the next round.
    pub fn look_again(&self) {
        let look = self.look.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = look.send(());
    }

    /// The content the account has at `path`.
    ///
    /// # Errors
    ///
    /// If the account cannot be read.
    pub fn now_at(&self, path: &str) -> io::Result<Option<Content>> {
        // Not through the listing: Windows asks at each piece it reads.
        let store = &self.node.store;
        if itsanas_store::trash::list(store.root()).contains_key(path)
            || itsanas_store::deletion::shared_known_here(store)
                .is_ok_and(|shared| shared.contains_key(path))
        {
            return Ok(None);
        }
        let known = itsanas_store::known_at(store, &self.node.vault, path);
        Ok(known
            .map_err(io::Error::other)?
            .map(|known| known.content_hash))
    }

    /// Whether the file at `path` is no longer the one Windows was given. One
    /// nobody noted, as before this was kept, is taken for changed, once.
    ///
    /// # Errors
    ///
    /// If the account cannot be read.
    pub fn has_changed(&self, path: &str) -> io::Result<bool> {
        let now = self.now_at(path)?;
        let mut served = self.served();
        let base = served.base(path);
        if base.is_none() {
            served.deleted(path);
        }
        Ok(base.is_none() || base != now)
    }

    /// Have `forget` drop from the disk what changed in the account since
    /// Windows was given it. A file edited here stays until it is kept.
    pub fn refresh(&self, forget: impl Fn(&str, bool) -> io::Result<Forgotten>) {
        let now: BTreeMap<String, Content> = match files(&self.node) {
            Ok(files) => files.into_iter().map(|f| (f.path, f.content)).collect(),
            Err(error) => {
                println!("could not read the account: {error}");
                return;
            }
        };
        let stale = self.served().stale(&now);
        for (path, given) in stale {
            let gone = match forget(&path, false) {
                // Written here and kept since: on the disk as the account had it.
                Ok(Forgotten::Edited) => {
                    self.on_disk(&path).is_ok_and(|disk| disk == given)
                        && matches!(forget(&path, true), Ok(Forgotten::Yes))
                }
                Ok(Forgotten::Yes) => true,
                // Open in a program: after the next round.
                Err(_) => false,
            };
            let mut served = self.served();
            // Asked for again meanwhile, it is another content.
            if gone && served.base(&path) == Some(given) {
                served.forget(&path);
            }
        }
    }

    /// The files of the account Windows was given, and that nobody deleted here.
    #[must_use]
    pub fn shown(&self) -> Vec<String> {
        let Ok(files) = files(&self.node) else {
            return Vec::new();
        };
        let served = self.served();
        let shown = files.into_iter().map(|file| file.path);
        shown.filter(|path| served.is_shown(path)).collect()
    }

    /// The saves the account never heard of, `left` being what was on the disk
    /// when this program started: made while it was not running, or too shortly
    /// before it stopped. One changed on another machine as well goes in as any
    /// other save does, and both are kept ([`sets_aside`]). A file no longer
    /// there says nothing.
    ///
    /// # Errors
    ///
    /// If the account cannot be read.
    pub fn unsaid(&self, left: &[Left]) -> io::Result<Vec<Change>> {
        let known = self.known()?;
        let mut unsaid = Vec::new();
        for Left {
            path: disk,
            written,
        } in left
        {
            // Taken away since, for having been deleted on another machine.
            let there = std::fs::symlink_metadata(self.root.join(disk));
            let stamp = match there {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                there => there.ok().as_ref().and_then(stamp_of),
            };
            let path = names::placed(&known, disk);
            if !written {
                // As it was given, and not read here, which would download it.
                // Under a name nobody gave it, it was renamed at the last moment.
                if !self.served().is_shown(&path) && !known.contains(&path) {
                    unsaid.push(Change::Written(disk.clone()));
                }
                continue;
            }
            // Not read again: every file ever saved here was, at each start.
            if self.served().is_as_saved(&path, stamp) {
                continue;
            }
            if let Ok(content) = self.on_disk(disk) {
                if self.served().base(&path) == Some(content) {
                    self.served().is_like(&path, stamp);
                    continue;
                }
                if self.now_at(&path)? == Some(content) {
                    self.served().is(&path, content);
                    self.served().is_like(&path, stamp);
                    continue;
                }
            }
            // One that does not open now is asked for again by whoever applies it.
            unsaid.push(Change::Written(disk.clone()));
        }
        Ok(unsaid)
    }

    fn on_disk(&self, path: &str) -> io::Result<Content> {
        content_of(std::fs::File::open(self.root.join(path))?)
    }

    /// Put what the account has at `path` beside it, before `saved` takes its
    /// place, when whoever saved had not seen it.
    fn set_aside(&self, path: &str, saved: Content) -> io::Result<()> {
        let now = self.now_at(path)?;
        let base = self.served().base(path);
        if let Some(unseen) = now.filter(|_| sets_aside(base, now, saved)) {
            let copy = itsanas_store::conflict::beside(path, &unseen);
            let node = &self.node;
            if itsanas_store::keep_beside(&node.store, &node.vault, path, &copy)
                .map_err(io::Error::other)?
            {
                println!("{path} was changed on another machine too: that one is at {copy}");
            }
        }
        Ok(())
    }

    /// Into the store, within the bounds any other write has.
    fn store(&self, path: &str, size: u64, bytes: impl io::Read) -> io::Result<()> {
        let node = &self.node;
        node.bound_writes().map_err(io::Error::other)?;
        node.store
            .check_room(path, size)
            .map_err(io::Error::other)?;
        node.store
            .write_stream(path, bytes)
            .map_err(io::Error::other)?;
        // Saved again under a name deleted before: out of the trash, which
        // would hide it on every machine.
        itsanas_store::trash::take_out(node.store.root(), path)?;
        itsanas_store::deletion::restore_shared_known(&node.store, path)
            .map_err(io::Error::other)
            .map(|_| ())
    }

    /// The file the disk has at `disk`, kept as `path`: never a directory or a
    /// link ([`writes::files_to_keep`]).
    fn keep_file(&self, disk: &str, path: &str) -> io::Result<()> {
        let staged = self
            .node
            .home
            .join(format!("drive-staged-{}", std::process::id()));
        // Before the copy: written meanwhile, it is unlike this, and is read.
        let stamp = stamp_of(&std::fs::metadata(self.root.join(disk))?);
        std::fs::copy(self.root.join(disk), &staged)?;
        let kept = (|| {
            let saved = content_of(std::fs::File::open(&staged)?)?;
            self.set_aside(path, saved)?;
            let file = std::fs::File::open(&staged)?;
            let size = file.metadata()?.len();
            self.store(path, size, file)?;
            self.served().is(path, saved);
            self.served().is_like(path, stamp);
            Ok(())
        })();
        let _ = std::fs::remove_file(&staged);
        kept
    }
}

fn content_of(mut file: impl io::Read) -> io::Result<Content> {
    let mut hasher = blake3::Hasher::new();
    io::copy(&mut file, &mut hasher)?;
    Ok(*hasher.finalize().as_bytes())
}

impl Target for Folder {
    fn known(&self) -> io::Result<Vec<String>> {
        Ok(files(&self.node)?.into_iter().map(|f| f.path).collect())
    }

    fn keep(&self, path: &str) -> io::Result<()> {
        let known = self.known()?;
        let (files, unread) = writes::files_to_keep(&self.root, path);
        // One that cannot be read must not cost the folder it came with: all are
        // tried, and the first refusal is what is said.
        let mut refused = None;
        for file in files {
            let kept = self.keep_file(&file, &names::placed(&known, &file));
            refused = refused.or(kept.err().map(|error| (file, error)));
        }
        match refused.or_else(|| unread.into_iter().next()) {
            Some((file, error)) => Err(io::Error::new(error.kind(), format!("{file}: {error}"))),
            None => Ok(()),
        }
    }

    fn seal(&self) -> io::Result<()> {
        let sealed = self.node.store.flush_segment();
        sealed.map_err(io::Error::other).map(|_| ())
    }

    fn is_folder(&self, path: &str) -> bool {
        self.root.join(path).is_dir()
    }

    fn remove(&self, paths: &[String]) -> io::Result<()> {
        use itsanas_store::trash::{Deleted, delete_many};
        // Whether the content is here or not: the folder shows both. Into
        // the trash, as everywhere else; nothing deleted is not "kept", and
        // asking again will not change it.
        let became = delete_many(
            &self.node.store,
            &self.node.vault,
            paths,
            itsanas_store::now_unix(),
        )
        .map_err(io::Error::other)?;
        if became.iter().all(|one| *one == Deleted::Unknown) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("{} is no longer in your account", paths.join(", ")),
            ));
        }
        let mut served = self.served();
        for path in paths {
            served.deleted(path);
        }
        Ok(())
    }

    fn rename(&self, moves: &[(String, String)]) -> io::Result<()> {
        for (old, new) in moves {
            if let Some(moved) = self.now_at(old)? {
                self.set_aside(new, moved)?;
            }
        }
        itsanas_store::trash::take_out_many(
            self.node.store.root(),
            moves.iter().map(|(_, new)| new.as_str()),
        )?;
        itsanas_store::rename_over(&self.node.store, &self.node.vault, moves)
            .map_err(io::Error::other)?;
        let mut served = self.served();
        for (old, new) in moves {
            served.moved(old, new);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Home {
        dir: tempfile::TempDir,
        node: Arc<Node>,
        folder: Folder,
    }

    fn home() -> Home {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "nicolas").expect("create");
        let (node, root) = (Arc::new(node), dir.path().join("folder"));
        std::fs::create_dir(&root).expect("folder");
        let (look, _) = std::sync::mpsc::channel();
        let folder = Folder::new(root, Arc::clone(&node), look);
        Home { dir, node, folder }
    }

    impl Home {
        fn save(&self, path: &str, bytes: &str) {
            std::fs::write(self.dir.path().join("folder").join(path), bytes).expect("save");
            self.folder.keep(path).expect("keep");
        }

        /// As a sync round leaves it: the folder on the disk hears nothing.
        fn elsewhere(&self, path: &str, bytes: &str) {
            self.node
                .store
                .write_file(path, bytes.as_bytes())
                .expect("write");
        }

        fn account(&self) -> BTreeMap<String, String> {
            let read = |path: &str| {
                self.node
                    .store
                    .read_file(path)
                    .expect("read")
                    .expect("here")
            };
            let files = files(&self.node).expect("files").into_iter();
            files
                .map(|f| {
                    (
                        f.path.clone(),
                        String::from_utf8(read(&f.path)).expect("text"),
                    )
                })
                .collect()
        }
    }

    /// Sabotage: `sets_aside` that is never true.
    #[test]
    fn red_team_a_stale_file_saved_leaves_the_other_machines_edit_beside_it() {
        let home = home();
        home.save("notes.txt", "one");
        home.save("notes.txt", "one, two");
        assert_eq!(home.account().len(), 1, "a plain edit made a copy");

        home.elsewhere("notes.txt", "from the other machine");
        home.save("notes.txt", "one, two, three");
        let account = home.account();
        assert_eq!(account["notes.txt"], "one, two, three");
        assert!(
            account
                .values()
                .any(|text| text == "from the other machine"),
            "another machine's edit was replaced with no word said: {account:?}"
        );
        assert_eq!(account.len(), 2);

        // An editor that writes aside, then takes the name.
        home.save("draft", "one, two, three, four");
        home.elsewhere("notes.txt", "from the other machine again");
        let moves = [("draft".to_owned(), "notes.txt".to_owned())];
        home.folder.rename(&moves).expect("rename");
        let account = home.account();
        assert_eq!(account["notes.txt"], "one, two, three, four");
        assert!(
            account
                .values()
                .any(|t| t == "from the other machine again"),
            "a file renamed over it replaced it with no word said: {account:?}"
        );
    }

    /// Second audit, 2026-12-26: a file saved and renamed before the save was
    /// read kept its old content under the new name, for good, and the edit was
    /// on this disk alone. Sabotage: leave the write waiting at the old name.
    #[test]
    fn red_team_a_file_renamed_before_its_save_was_read_keeps_the_save() {
        let home = home();
        home.save("report.txt", "one");
        let root = home.dir.path().join("folder");
        std::fs::write(root.join("report.txt"), "one, two").expect("save");
        std::fs::create_dir(root.join("new")).expect("folder");
        std::fs::write(root.join("new/a.txt"), "in a new folder").expect("save");
        let mut settling = writes::Settling::default();
        for path in ["report.txt", "new/a.txt"] {
            settling.push(writes::Change::Written(path.to_owned()), 0);
        }
        for (from, to) in [("report.txt", "final.txt"), ("new", "trip")] {
            std::fs::rename(root.join(from), root.join(to)).expect("rename");
            let (from, to) = (from.to_owned(), to.to_owned());
            settling.push(writes::Change::Renamed { from, to }, 1);
        }
        for change in settling.due(60) {
            let known = home.folder.known().expect("known");
            writes::apply(&change, &known, &home.folder).expect("apply");
        }
        let account = home.account();
        assert_eq!(account["final.txt"], "one, two");
        assert_eq!(account["trip/a.txt"], "in a new folder");
        assert_eq!(account.len(), 2, "{account:?}");
    }

    /// Sabotage: a refresh that drops an edited file without looking at it.
    #[test]
    fn red_team_what_changed_elsewhere_shows_and_an_edit_not_kept_yet_stays() {
        let home = home();
        for path in ["same", "changed", "edited", "gone", "open"] {
            home.save(path, "one");
        }
        for path in ["changed", "edited", "open"] {
            home.elsewhere(path, "two");
        }
        home.node.store.remove_file("gone").expect("remove");
        for file in files(&home.node).expect("files") {
            let now = home.folder.now_at(&file.path).expect("read");
            assert_eq!(now, Some(file.content), "{}", file.path);
        }
        assert_eq!(home.folder.now_at("gone").expect("read"), None);
        let root = home.dir.path().join("folder");
        std::fs::write(root.join("edited"), "not kept yet").expect("edit");

        let asked = RefCell::new(Vec::new());
        home.folder.refresh(|path, edited| {
            if path == "open" {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if !edited {
                return Ok(Forgotten::Edited);
            }
            asked.borrow_mut().push(path.to_owned());
            Ok(Forgotten::Yes)
        });
        assert_eq!(asked.into_inner(), ["changed", "gone"]);
        let served = home.folder.served();
        assert_eq!(served.base("changed"), None);
        for path in ["same", "edited", "open"] {
            assert!(served.base(path).is_some(), "{path}: its base was lost");
        }
        drop(served);
        assert!(home.folder.has_changed("open").expect("read"));
        assert!(!home.folder.has_changed("same").expect("read"));
    }

    /// Third audit, 2026-12-27: Windows lets a file of the drive be saved while
    /// this program is not running, and what was saved then stayed on this disk
    /// alone. Looked at as it starts: the saves go in, another machine's edit
    /// is kept beside, and nothing else is written again. Sabotage: `unsaid`
    /// goes by the files it was given alone.
    #[test]
    fn red_team_a_save_made_while_the_drive_was_stopped_reaches_the_account() {
        let home = home();
        for path in ["same", "saved", "both", "again", "deleted", "elsewhere"] {
            home.save(path, "one");
        }
        let Home { dir, node, folder } = home;
        drop(folder);
        let root = dir.path().join("folder");
        std::fs::create_dir(root.join("new")).expect("folder");
        for path in ["saved", "both", "new/a.txt", "new/~$a.docx"] {
            std::fs::write(root.join(path), "saved here").expect("save");
        }
        std::fs::remove_file(root.join("deleted")).expect("delete");
        std::fs::write(root.join("again"), "the same edit").expect("save");
        let (look, _) = std::sync::mpsc::channel();
        let folder = Folder::new(root.clone(), Arc::clone(&node), look);
        let home = Home { dir, node, folder };
        home.elsewhere("both", "saved elsewhere");
        home.elsewhere("elsewhere", "saved elsewhere");
        home.elsewhere("again", "the same edit");

        let (found, unread) = writes::files_to_keep(&root, "");
        assert!(unread.is_empty(), "{unread:?}");
        // One renamed as the program stopped, and one as it was given.
        std::fs::write(root.join("renamed"), "given").expect("rename");
        let as_given = ["renamed", "elsewhere"];
        let mut found: Vec<Left> = found
            .into_iter()
            .chain(["renamed".to_owned()])
            .map(|path| Left {
                written: !as_given.contains(&path.as_str()),
                path,
            })
            .collect();
        found.sort_by(|one, other| one.path.cmp(&other.path));
        let mut unsaid = home.folder.unsaid(&found).expect("look");
        unsaid.sort_by_key(|change| format!("{change:?}"));
        let written = |path: &str| Change::Written(path.to_owned());
        assert_eq!(
            unsaid,
            ["both", "new/a.txt", "renamed", "saved"].map(written)
        );
        for change in &unsaid {
            let known = home.folder.known().expect("known");
            writes::apply(change, &known, &home.folder).expect("apply");
        }

        let mut account = home.account();
        for (path, content) in [
            ("same", "one"),
            ("saved", "saved here"),
            ("both", "saved here"),
            ("new/a.txt", "saved here"),
            ("again", "the same edit"),
            ("renamed", "given"),
            ("elsewhere", "saved elsewhere"),
            ("deleted", "one"),
        ] {
            assert_eq!(account.remove(path).as_deref(), Some(content), "{path}");
        }
        let beside: Vec<String> = account.into_values().collect();
        assert_eq!(beside, ["saved elsewhere"], "kept beside, once");
        let again = home.folder.unsaid(&found).expect("look");
        assert!(again.is_empty(), "said twice: {again:?}");
        // Deleted elsewhere, and gone from here before it was looked at.
        home.folder.served().forget("saved");
        std::fs::remove_file(root.join("saved")).expect("dropped");
        assert_eq!(home.folder.unsaid(&found).expect("look"), []);
    }

    /// Every file ever saved here was read whole at each start, hours on a large
    /// drive. One like it was is not; one written since is, whatever its size.
    /// Sabotages: read them all; go by the size alone.
    #[test]
    fn red_team_a_file_as_it_was_saved_is_not_read_again_and_an_edited_one_is() {
        let home = home();
        for path in ["same", "edited"] {
            home.save(path, "one");
        }
        let Home { dir, node, folder } = home;
        drop(folder);
        let root = dir.path().join("folder");
        let stamp = |path: &str| stamp_of(&std::fs::metadata(root.join(path)).expect("there"));
        let edited = std::fs::File::options()
            .write(true)
            .open(root.join("edited"));
        let mut edited = edited.expect("open");
        std::io::Write::write_all(&mut edited, b"two").expect("edit");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        edited.set_modified(later).expect("date");
        drop(edited);
        let (look, _) = std::sync::mpsc::channel();
        let folder = Folder::new(root.clone(), node, look);
        assert!(folder.served().is_as_saved("same", stamp("same")));
        assert!(!folder.served().is_as_saved("edited", stamp("edited")));
        let left = ["same", "edited"].map(|path| Left {
            path: path.to_owned(),
            written: true,
        });
        let unsaid = folder.unsaid(&left).expect("look");
        assert_eq!(unsaid, [Change::Written("edited".to_owned())]);
    }

    /// Files copied in by the thousand went one segment of the log each, which
    /// every machine fetches and reads. Sabotage: seal at each file.
    #[test]
    fn red_team_files_saved_together_are_one_segment_of_the_log() {
        let home = home();
        let mut keeper = crate::keeper::Keeper::default();
        for n in 0..9 {
            let name = format!("{n}.txt");
            std::fs::write(home.dir.path().join("folder").join(&name), "x").expect("save");
            keeper.push(Change::Written(name), 0);
        }
        let before = home.node.store.segments().expect("log").len();
        keeper.turn(&home.folder, 60, drop);
        assert_eq!(home.account().len(), 9);
        let after = home.node.store.segments().expect("log").len();
        assert_eq!(after - before, 1);
    }

    /// A folder moved into the drive with one file another program holds: the
    /// others were left out with it. Sabotage: stop at the first that fails.
    #[test]
    fn red_team_one_file_that_cannot_be_kept_does_not_cost_the_others() {
        let home = home();
        let root = home.dir.path().join("folder");
        std::fs::create_dir(root.join("in")).expect("folder");
        for name in ["a.txt", "held.txt", "z.txt"] {
            std::fs::write(root.join("in").join(name), "in").expect("save");
        }
        let held = root.join("in/held.txt");
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut open = std::fs::File::options();
            open.write(true).share_mode(0).open(&held).expect("held")
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let closed = std::fs::Permissions::from_mode(0o000);
            std::fs::set_permissions(&held, closed).expect("closed");
        }
        let error = home.folder.keep("in").expect_err("one was refused");
        assert!(error.to_string().contains("in/held.txt"), "{error}");
        let kept: Vec<String> = home.account().into_keys().collect();
        assert_eq!(kept, ["in/a.txt", "in/z.txt"]);
    }
}
