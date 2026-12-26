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

use crate::served::{Content, Forgotten, Served, file_in, sets_aside};
use crate::writes::{self, Target};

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
            .map_err(io::Error::other)?;
        node.store
            .flush_segment()
            .map_err(io::Error::other)
            .map(|_| ())
    }

    /// One file, never a directory or a link ([`writes::files_to_keep`]).
    fn keep_file(&self, path: &str) -> io::Result<()> {
        let staged = self
            .node
            .home
            .join(format!("drive-staged-{}", std::process::id()));
        std::fs::copy(self.root.join(path), &staged)?;
        let kept = (|| {
            let saved = content_of(std::fs::File::open(&staged)?)?;
            self.set_aside(path, saved)?;
            let file = std::fs::File::open(&staged)?;
            let size = file.metadata()?.len();
            self.store(path, size, file)?;
            self.served().is(path, saved);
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
        for file in writes::files_to_keep(&self.root, path)? {
            self.keep_file(&file)?;
        }
        Ok(())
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
}
