//! How every database of the store is opened: one cache size, and a word when
//! redb has to check a file that was not closed cleanly.
//!
//! redb's default cache is a gibibyte per database. A node holds several (its
//! index, its vault, its packs), and a small machine runs several nodes: on a
//! board with 4 GB the defaults alone promise more memory than it has. And a
//! file left open by a crash or a power cut is checked whole on the next open,
//! which on a large store takes long enough to look like a hang unless
//! something says why.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use redb::{Builder, Database, DatabaseError};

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
    let opened = builder.create_with_backend(reads::Counted::open(path)?);
    #[cfg(not(any(test, feature = "testing")))]
    let opened = builder.create(path);
    opened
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
    use std::sync::{Arc, Mutex};

    use redb::{StorageBackend, TableDefinition};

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
