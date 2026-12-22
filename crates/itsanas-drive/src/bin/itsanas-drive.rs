//! Show an ITSaNAS account as a folder, and keep syncing while it is showing.
//!
//! # Why this is its own program
//!
//! It links `ProjectedFSLib.dll`, which does not exist until somebody turns the
//! Windows optional feature on. A binary that links a missing DLL does not fail
//! gracefully — it does not start at all, `STATUS_DLL_NOT_FOUND`, before
//! `main`. Measured by wiring this into `itsanas.exe` and watching the command
//! line stop working on a machine where the feature was off. So the daemon and
//! the command line link none of it, and this program is the only thing that
//! can be broken by a missing feature.
//!
//! # One process, because the store admits one writer
//!
//! The projection answers the file manager from several Windows threads while a
//! sync round runs, on one node they share: no lock is held for a round or a
//! download, or a listing would wait for the network. Two processes cannot share
//! a node: the second is refused at the door. So this syncs too, on the
//! interval `itsanas-policy` chooses, exactly as the daemon does — and while it
//! is running, the daemon must not be.

fn main() {
    #[cfg(windows)]
    {
        if let Err(complaint) = windows::run() {
            eprintln!("itsanas-drive: {complaint}");
            std::process::exit(1);
        }
    }

    #[cfg(not(windows))]
    eprintln!(
        "itsanas-drive: showing an account as a folder needs the Windows \
         Projected File System. On Linux the equivalent is FUSE and it is not \
         built; `itsanas folder <path>` keeps a real directory in step, which \
         is what the Pi and the VM use."
    );
}

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use itsanas_drive::writes::{self, Change, Deletions, Settling, Target};
    use itsanas_drive::{Entry, Known, listing, logical, projfs};
    use itsanas_node::Node;
    use itsanas_store::Presence;

    /// Everything the account knows, as the projection needs it.
    struct Account {
        node: Arc<Node>,
        changes: Mutex<Sender<Change>>,
        /// One download at a time: Windows reads a file in several calls, each
        /// of which would fetch the whole of it.
        fetching: Mutex<()>,
    }

    /// How many times a change is tried: a file an editor still holds open
    /// refuses a read for a moment, and one that always refuses is reported.
    const TRIES: u32 = 5;

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs())
    }

    /// The folder's side of [`Target`]: the bytes on the disk, the account's node.
    struct Folder {
        root: PathBuf,
        node: Arc<Node>,
    }

    impl Folder {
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
            let real = self.root.join(path.replace('/', "\\"));
            let staged = self
                .node
                .home
                .join(format!("drive-staged-{}", std::process::id()));
            std::fs::copy(&real, &staged)?;
            let kept = (|| {
                let file = std::fs::File::open(&staged)?;
                let size = file.metadata()?.len();
                self.store(path, size, file)
            })();
            let _ = std::fs::remove_file(&staged);
            kept
        }
    }

    impl Target for Folder {
        fn known(&self) -> io::Result<Vec<String>> {
            Ok(files(&self.node).into_iter().map(|file| file.0).collect())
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
            Ok(())
        }

        fn rename(&self, moves: &[(String, String)]) -> io::Result<()> {
            itsanas_store::trash::take_out_many(
                self.node.store.root(),
                moves.iter().map(|(_, new)| new.as_str()),
            )?;
            itsanas_store::rename_over(&self.node.store, &self.node.vault, moves)
                .map(|_| ())
                .map_err(io::Error::other)
        }
    }

    /// Apply what the folder reports, once each path has gone quiet. Its own
    /// thread: the callback must not wait for a file to be read and stored.
    fn keep_changes(changes: &Receiver<Change>, folder: &Folder) {
        let mut settling = Settling::default();
        let mut deletions = Deletions::default();
        let mut tries: HashMap<Change, u32> = HashMap::new();
        loop {
            match changes.recv_timeout(Duration::from_secs(1)) {
                Ok(change) => settling.push(change, now()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            for change in settling.due(now()) {
                let known = match folder.known() {
                    Ok(known) => known,
                    Err(error) => {
                        println!("could not read the account: {error}");
                        continue;
                    }
                };
                let count = writes::deleted_by(&change, &known);
                let is_rename = matches!(change, Change::Renamed { .. });
                if !is_rename && !deletions.allow(count, known.len(), now()) {
                    println!(
                        "refused: {change:?} would make too many deletions in an hour. The \
                         account keeps these files; stop this program if that is not you."
                    );
                    continue;
                }
                match writes::apply(&change, &known, folder) {
                    Ok(()) => {
                        tries.remove(&change);
                        // Said only of what went in: a scratch file was not kept.
                        if !matches!(&change, Change::Written(p) if !writes::may_keep(p)) {
                            println!("kept: {change:?}");
                        }
                    }
                    Err(error) => {
                        let attempts = tries.entry(change.clone()).or_insert(0);
                        *attempts += 1;
                        if *attempts < TRIES && writes::worth_retrying(&error) {
                            settling.push(change, now());
                        } else {
                            println!("NOT KEPT in your account: {change:?}: {error}");
                            tries.remove(&change);
                        }
                    }
                }
            }
        }
    }

    /// The listing, derived from the logs. Not kept here: the store keeps its
    /// walk of them for as long as none has moved, so it cannot be stale.
    fn files(node: &Node) -> Vec<(String, u64, u64, bool)> {
        let Ok(catalogue) = itsanas_store::catalogue(&node.store, &node.vault) else {
            return Vec::new();
        };
        // What a person deleted waits in the trash, this machine's or the
        // account's, out of sight: a folder renamed leaves it there.
        let trashed = itsanas_store::trash::list(node.store.root());
        let shared = itsanas_store::deletion::shared_known_here(&node.store).unwrap_or_default();
        catalogue
            .files
            .into_iter()
            .filter(|file| !trashed.contains_key(&file.path) && !shared.contains_key(&file.path))
            .map(|file| {
                (
                    file.path,
                    file.size,
                    file.modified_unix,
                    file.presence == Presence::Local,
                )
            })
            .collect()
    }

    impl Account {
        fn entries(&self, directory: &str) -> Vec<Entry> {
            let files = files(&self.node);
            listing(
                files.iter().map(|(path, size, modified, here)| Known {
                    path,
                    size: *size,
                    modified_unix: *modified,
                    here: *here,
                }),
                directory,
            )
        }

        /// The bytes of one file, fetching it first if this machine does not
        /// hold it.
        ///
        /// Blocking, and that is the honest limit of this version: opening a
        /// file that is not here takes as long as downloading it, and the file
        /// manager shows its ordinary "opening" state throughout. Fine for a
        /// document; unpleasant for a film over a slow link.
        fn content(&self, path: &str) -> io::Result<Vec<u8>> {
            let node = &self.node;
            if let Ok(Some(bytes)) = node.store.read_file(path) {
                return Ok(bytes);
            }
            let _turn = self
                .fetching
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // The call before this one may have fetched it.
            if let Ok(Some(bytes)) = node.store.read_file(path) {
                return Ok(bytes);
            }

            let chunks = itsanas_store::chunks_for(&node.store, &node.vault, path)
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.to_owned()))?;
            let wanted: std::collections::BTreeSet<_> = chunks.into_iter().collect();

            for target in &node.config.peers {
                let Ok(mut client) = itsanas_net::PeerClient::connect(
                    itsanas_net::AddressList(target.as_str()),
                    &node.device,
                    node.store.owner(),
                    None,
                ) else {
                    continue;
                };
                if itsanas_net::session::fetch_only(&node.store, &node.vault, &mut client, &wanted)
                    .is_err()
                {
                    continue;
                }
                if let Ok(Some(bytes)) = node.store.read_file(path) {
                    return Ok(bytes);
                }
            }

            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                format!("no machine that is up would serve {path}"),
            ))
        }
    }

    /// Windows file times are hundreds of nanoseconds since 1601; the account
    /// keeps seconds since 1970.
    fn to_filetime(unix: u64) -> i64 {
        const EPOCH_DIFFERENCE: i64 = 11_644_473_600;
        // Saturating throughout: a date the account cannot represent should
        // show as a strange date in a file manager, not wrap into 1601.
        i64::try_from(unix)
            .unwrap_or(i64::MAX)
            .saturating_add(EPOCH_DIFFERENCE)
            .saturating_mul(10_000_000)
    }

    fn to_info(entry: &Entry) -> projfs::Info {
        match entry {
            // A directory here is a prefix several paths share rather than
            // something the account stores, so it has no date of its own. Zero
            // shows as an absent time; a clock reading would show as a fact.
            Entry::Directory(name) => projfs::Info {
                name: name.clone(),
                is_dir: true,
                size: 0,
                written: 0,
            },
            Entry::File {
                name,
                size,
                modified_unix,
                ..
            } => projfs::Info {
                name: name.clone(),
                is_dir: false,
                size: *size,
                written: to_filetime(*modified_unix),
            },
        }
    }

    // One trait now, instead of two plus a blanket implementation plus a
    // global cache. `src/projfs.rs` owns the enumeration cursors, so this is
    // three questions and no state.
    impl projfs::Source for Account {
        fn changed(&self, change: Change) {
            if let Ok(changes) = self.changes.lock() {
                let _ = changes.send(change);
            }
        }

        fn list(&self, directory: &str) -> io::Result<Vec<projfs::Info>> {
            let directory = logical(directory);
            Ok(self.entries(&directory).iter().map(to_info).collect())
        }

        fn stat(&self, path: &str) -> io::Result<projfs::Info> {
            let wanted = logical(path);
            let name = wanted.rsplit('/').next().unwrap_or(&wanted).to_owned();
            let parent = match wanted.rfind('/') {
                Some(at) => wanted[..at].to_owned(),
                None => String::new(),
            };

            self.entries(&parent)
                .iter()
                .find(|entry| entry.name() == name)
                .map(to_info)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, wanted))
        }

        fn read(&self, path: &str, offset: u64, into: &mut [u8]) -> io::Result<usize> {
            let wanted = logical(path);
            let content = self.content(&wanted)?;

            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(content.len());
            let end = start.saturating_add(into.len()).min(content.len());
            let slice = &content[start..end];
            into[..slice.len()].copy_from_slice(slice);
            // The count, not `()`. The caller cannot otherwise tell a full
            // answer from a partial one, and the version that could not tell
            // served the difference out of uninitialised memory.
            Ok(slice.len())
        }
    }

    pub fn run() -> Result<(), String> {
        let mut args = std::env::args().skip(1);
        let mut home: Option<PathBuf> = None;
        let mut at: Option<PathBuf> = None;
        let mut interval = 300u64;

        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--home" => home = args.next().map(PathBuf::from),
                "--interval" => {
                    interval = args
                        .next()
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(300);
                }
                "-h" | "--help" => {
                    println!(
                        "itsanas-drive [--home <dir>] [--interval <seconds>] <folder>\n\n\
                         Shows the whole account at <folder>. Files that are not on this\n\
                         machine appear with their name, size and date, and download when\n\
                         opened. A file saved, renamed or deleted here is, on every machine.\n\
                         Syncs while it is showing, so the daemon must not be running."
                    );
                    return Ok(());
                }
                other => at = Some(PathBuf::from(other)),
            }
        }

        let at = at.ok_or_else(|| {
            "give a folder to show the account at, e.g. `itsanas-drive C:\\ITSaNAS`".to_owned()
        })?;

        // The CLI's rule, not a copy of it: once only named instances exist,
        // ~/.itsanas is refused rather than opened.
        let home = match home {
            Some(home) => home,
            None => itsanas_node::config::default_home().map_err(|error| error.to_string())?,
        };

        let passphrase = passphrase()?;
        let node = Node::open(&home, &passphrase).map_err(|error| error.to_string())?;

        std::fs::create_dir_all(&at).map_err(|error| format!("{}: {error}", at.display()))?;

        let keeping = node.config.keeping();
        let node = Arc::new(node);

        let (changes, reported) = channel();
        let account = Account {
            node: Arc::clone(&node),
            changes: Mutex::new(changes),
            fetching: Mutex::new(()),
        };
        let folder = Folder {
            root: at.clone(),
            node: Arc::clone(&node),
        };
        std::thread::spawn(move || keep_changes(&reported, &folder));

        let _mount = projfs::mount(&at, account).map_err(|why| {
            format!(
                "{why}.\n  \
                 The projected file system is an optional Windows feature. In an\n  \
                 Administrator PowerShell:\n    \
                 Enable-WindowsOptionalFeature -Online -FeatureName Client-ProjFS -All"
            )
        })?;

        println!("showing your account at {}", at.display());
        println!("  every file is listed; opening one that is not here downloads it");
        println!("  a file saved, renamed or deleted here is, on every machine");
        if node.config.peers.is_empty() {
            println!("  no machine is configured, so nothing can be downloaded yet");
        }
        println!();
        println!("Ctrl-C to stop showing it.");
        let _ = io::stdout().flush();

        loop {
            std::thread::sleep(std::time::Duration::from_secs(interval));
            for target in &node.config.peers {
                let Ok(mut client) = itsanas_net::PeerClient::connect(
                    itsanas_net::AddressList(target.as_str()),
                    &node.device,
                    node.store.owner(),
                    None,
                ) else {
                    continue;
                };
                match itsanas_node::round(
                    &node.store,
                    &node.vault,
                    &keeping,
                    &mut client,
                    itsanas_net::session::Scope::Everything,
                ) {
                    Ok((report, _)) if report.changed_anything() => {
                        println!("{target}: received {} file(s)", report.pull.adopted);
                    }
                    Ok(_) => {}
                    Err(error) => println!("{target}: failed ({error})"),
                }
            }
        }
    }

    /// The passphrase, from the environment or from the file the installer
    /// leaves for the daemon.
    ///
    /// Never prompted: this program is started the same way the daemon is, and
    /// a prompt would be a thing nobody is there to answer.
    fn passphrase() -> Result<String, String> {
        if let Ok(value) = std::env::var("ITSANAS_PASSPHRASE") {
            return Ok(value);
        }

        let path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|local| local.join("itsanas").join("passphrase.txt"))
            .ok_or_else(|| "no ITSANAS_PASSPHRASE and no LOCALAPPDATA".to_owned())?;

        std::fs::read_to_string(&path)
            .map(|text| text.trim().to_owned())
            .map_err(|error| {
                format!(
                    "set ITSANAS_PASSPHRASE, or leave it in {} ({error})",
                    Path::new(&path).display()
                )
            })
    }
}
