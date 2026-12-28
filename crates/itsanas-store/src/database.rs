//! How every database of the store is opened: one cache size, and a word when
//! redb has to check a file that was not closed cleanly.
//!
//! redb's default cache is a gibibyte per database. A node holds several (its
//! index, its vault, its packs), and a small machine runs several nodes: on a
//! board with 4 GB the defaults alone promise more memory than it has. And a
//! file left open by a crash or a power cut is checked whole on the next open,
//! which on a large store takes long enough to look like a hang unless
//! something says why.
//!
//! And redb never uses a file again once one write, read or flush of it has
//! failed: a disk full for a minute is an index that refuses everything until
//! the program opens it again. Which ones did is noted here, for whoever runs
//! the node to open it again ([`broken_under`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use redb::{Builder, Database, DatabaseError, StorageBackend};

#[cfg(any(test, feature = "testing"))]
pub mod reads;

/// The cache each database may use, read and write together.
pub(crate) const CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Open or create the database at `path`, with [`CACHE_BYTES`] of cache, and
/// one line on the standard error when redb checks it after an unclean close.
///
/// # Errors
///
/// What redb answers: held by another process, unreadable, or not a database.
pub(crate) fn open_db(path: &Path) -> Result<Database, DatabaseError> {
    let builder = builder(path, |line| eprintln!("{line}"));
    #[cfg(any(test, feature = "testing"))]
    let file = reads::Counted::open(path)?;
    #[cfg(not(any(test, feature = "testing")))]
    let file = opened(path)?;
    // Its lock is taken: no other opening of it is left to have failed.
    broken().remove(path);
    builder.create_with_backend(Watched {
        file,
        path: path.to_owned(),
    })
}

/// The file at `path` as redb opens it, locked.
fn opened(path: &Path) -> Result<redb::backends::FileBackend, DatabaseError> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(redb::StorageError::from)?;
    redb::backends::FileBackend::new(file)
}

/// The databases the disk failed, and what it said.
static BROKEN: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

fn broken() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, String>> {
    BROKEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A database under `root` that the disk failed since it was opened, and what
/// the disk said: it refuses everything until the node is opened again.
#[must_use]
pub fn broken_under(root: &Path) -> Option<(PathBuf, String)> {
    broken()
        .iter()
        .find(|(path, _)| path.starts_with(root))
        .map(|(path, why)| (path.clone(), why.clone()))
}

/// The file of a database, its failures noted ([`broken_under`]).
#[derive(Debug)]
struct Watched<F> {
    file: F,
    path: PathBuf,
}

impl<F> Watched<F> {
    fn noted<T>(&self, done: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(error) = &done {
            broken()
                .entry(self.path.clone())
                .or_insert_with(|| error.to_string());
        }
        done
    }
}

impl<F: StorageBackend> StorageBackend for Watched<F> {
    fn len(&self) -> std::io::Result<u64> {
        self.noted(self.file.len())
    }

    fn read(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        self.noted(self.file.read(offset, len))
    }

    fn set_len(&self, len: u64) -> std::io::Result<()> {
        self.noted(self.file.set_len(len))
    }

    fn sync_data(&self, eventual: bool) -> std::io::Result<()> {
        self.noted(self.file.sync_data(eventual))
    }

    fn write(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        self.noted(self.file.write(offset, data))
    }
}

/// The settings [`open_db`] opens with; `say` hears the line about a repair,
/// once per open.
pub(crate) fn builder(path: &Path, say: impl Fn(&str) + 'static) -> Builder {
    let line = format!(
        "{} was not closed cleanly; checking it (reads the whole file)",
        path.display()
    );
    // redb calls back at each step of one repair; the person needs one line.
    let said = AtomicBool::new(false);
    let mut builder = Builder::new();
    #[cfg(any(test, feature = "testing"))]
    let cache = reads::cache_bytes(CACHE_BYTES);
    #[cfg(not(any(test, feature = "testing")))]
    let cache = CACHE_BYTES;
    builder.set_cache_size(cache);
    builder.set_repair_callback(move |_| {
        if !said.swap(true, Ordering::Relaxed) {
            say(&line);
        }
    });
    builder
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use redb::TableDefinition;

    use super::*;

    const TABLE: TableDefinition<'_, u64, u64> = TableDefinition::new("t");

    /// Storage shared between two openings, as a file is between two runs.
    #[derive(Debug, Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Shared {
        fn bytes(&self) -> std::sync::MutexGuard<'_, Vec<u8>> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }

    impl StorageBackend for Shared {
        fn len(&self) -> std::io::Result<u64> {
            Ok(self.bytes().len() as u64)
        }

        fn read(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
            let start = usize::try_from(offset).map_err(std::io::Error::other)?;
            Ok(self.bytes()[start..start + len].to_vec())
        }

        fn set_len(&self, len: u64) -> std::io::Result<()> {
            let len = usize::try_from(len).map_err(std::io::Error::other)?;
            self.bytes().resize(len, 0);
            Ok(())
        }

        fn sync_data(&self, _: bool) -> std::io::Result<()> {
            Ok(())
        }

        fn write(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
            let start = usize::try_from(offset).map_err(std::io::Error::other)?;
            self.bytes()[start..start + data.len()].copy_from_slice(data);
            Ok(())
        }
    }

    /// Opens `storage` as [`open_db`] would, and counts the lines it says.
    fn open(storage: &Shared, said: &Arc<Mutex<Vec<String>>>) -> Database {
        let heard = Arc::clone(said);
        builder(Path::new("index.redb"), move |line| {
            heard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(line.to_owned());
        })
        .create_with_backend(storage.clone())
        .expect("open")
    }

    fn write_one(db: &Database) {
        let txn = db.begin_write().expect("write");
        txn.open_table(TABLE)
            .expect("table")
            .insert(1, 2)
            .expect("insert");
        txn.commit().expect("commit");
    }

    /// A disk full for a minute: redb refuses that file until it is opened
    /// again, room or not, and the index is named as such meanwhile. Opened
    /// again it has all that was committed. Sabotage: note no failure.
    #[test]
    fn red_team_a_database_the_disk_failed_is_named_until_it_is_opened_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("index.redb");
        let db = open_db(&path).expect("open");
        write_one(&db);
        assert_eq!(broken_under(dir.path()), None);

        reads::refuse_writes(dir.path(), true);
        let txn = db.begin_write().expect("write");
        txn.open_table(TABLE)
            .expect("table")
            .insert(3, 4)
            .expect("insert");
        assert!(txn.commit().is_err(), "a full disk took the commit");
        reads::refuse_writes(dir.path(), false);

        assert!(db.begin_write().is_err(), "redb goes on by itself now");
        let (named, _) = broken_under(dir.path()).expect("nobody would open it again");
        assert_eq!(named, path);
        assert_eq!(broken_under(&dir.path().join("vault")), None);

        drop(db);
        let db = open_db(&path).expect("open again");
        assert_eq!(broken_under(dir.path()), None, "named for ever");
        write_one(&db);
    }

    /// A database left open by a crash says, once, that it is checked on the
    /// next open; one closed cleanly says nothing.
    #[test]
    fn a_database_not_closed_cleanly_says_so_once_when_it_is_checked() {
        let said = Arc::new(Mutex::new(Vec::new()));
        let clean = Shared::default();
        write_one(&open(&clean, &said));
        drop(open(&clean, &said));
        assert!(
            said.lock().expect("lines").is_empty(),
            "a database closed cleanly was said to need a check"
        );

        let crashed = Shared::default();
        let db = open(&crashed, &said);
        write_one(&db);
        // What a crash leaves: the database never closed.
        std::mem::forget(db);
        let db = open(&crashed, &said);
        let lines = said.lock().expect("lines").clone();
        assert_eq!(
            lines,
            ["index.redb was not closed cleanly; checking it (reads the whole file)"],
            "the repair of a database left open was silent, or said more than once"
        );
        let txn = db.begin_read().expect("read");
        assert_eq!(
            txn.open_table(TABLE)
                .expect("table")
                .get(1)
                .expect("get")
                .map(|value| value.value()),
            Some(2),
            "the repaired database lost what was committed"
        );
    }
}
