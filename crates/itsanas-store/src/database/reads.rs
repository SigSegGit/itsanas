//! What the databases of a process read, counted where redb asks for a page:
//! a round that walks an index again for each machine it meets costs nothing
//! on a small account and loads the disk on a large one, and only the bytes
//! say which it was. For tests.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use redb::StorageBackend;
use redb::backends::FileBackend;

/// The cache the databases opened from now on get; 0 leaves them the shipped
/// one ([`super::CACHE_BYTES`]).
static CACHE: AtomicUsize = AtomicUsize::new(0);
/// Whether [`by_function`] is being filled.
static NAMING: AtomicBool = AtomicBool::new(false);
/// One read in this many is named.
const NAMED_ONE_IN: u64 = 64;

/// Reads and bytes of one file.
type Count = Arc<(AtomicU64, AtomicU64)>;
static FILES: Mutex<BTreeMap<PathBuf, Count>> = Mutex::new(BTreeMap::new());
static NAMES: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// Where every write to a database is refused, as by a full disk.
static FULL: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Refuse every write to the databases under `root`, or take them again.
pub fn refuse_writes(root: &Path, refused: bool) {
    let mut full = FULL.lock().unwrap_or_else(PoisonError::into_inner);
    if refused {
        full.insert(root.to_owned());
    } else {
        full.remove(root);
    }
}

fn files() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Count>> {
    FILES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Open every database after this with `bytes` of cache: with next to none,
/// each page asked for is one read, whatever the machine and its load.
pub fn cache(bytes: usize) {
    CACHE.store(bytes, Ordering::Relaxed);
}

pub(super) fn cache_bytes(shipped: usize) -> usize {
    match CACHE.load(Ordering::Relaxed) {
        0 => shipped,
        bytes => bytes,
    }
}

/// Bytes read so far from the databases under `root`.
#[must_use]
pub fn under(root: &Path) -> u64 {
    files()
        .iter()
        .filter(|(path, _)| path.starts_with(root))
        .map(|(_, count)| count.1.load(Ordering::Relaxed))
        .sum()
}

/// Name who reads, from now on (slow: a stack is walked for some reads), or
/// stop.
pub fn name_readers(on: bool) {
    NAMES.lock().unwrap_or_else(PoisonError::into_inner).clear();
    NAMING.store(on, Ordering::Relaxed);
}

/// About how many bytes each function of this crate read while they were
/// named, the largest first.
#[must_use]
pub fn by_function() -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = NAMES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|(name, bytes)| (name.clone(), *bytes))
        .collect();
    out.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    out
}

/// The innermost functions of this workspace on the stack, innermost first.
fn reader() -> String {
    let stack = std::backtrace::Backtrace::force_capture().to_string();
    let ours: Vec<&str> = stack
        .lines()
        .filter_map(|line| line.split_once(": ").map(|(_, name)| name.trim()))
        .filter(|name| name.contains("itsanas_") && !name.contains("::database::"))
        .filter(|name| !name.contains("closure"))
        .take(3)
        .collect();
    ours.join(" < ")
}

/// A file as redb opens it, its reads counted.
#[derive(Debug)]
pub(super) struct Counted {
    file: FileBackend,
    count: Count,
    path: PathBuf,
}

impl Counted {
    pub(super) fn open(path: &Path) -> Result<Self, redb::DatabaseError> {
        Ok(Self {
            file: super::opened(path)?,
            count: Arc::clone(files().entry(path.to_owned()).or_default()),
            path: path.to_owned(),
        })
    }

    fn has_room(&self) -> std::io::Result<()> {
        let full = FULL.lock().unwrap_or_else(PoisonError::into_inner);
        if full.iter().any(|root| self.path.starts_with(root)) {
            return Err(std::io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }
}

impl StorageBackend for Counted {
    fn len(&self) -> std::io::Result<u64> {
        self.file.len()
    }

    fn read(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        let reads = self.count.0.fetch_add(1, Ordering::Relaxed);
        self.count.1.fetch_add(len as u64, Ordering::Relaxed);
        if NAMING.load(Ordering::Relaxed) && reads.is_multiple_of(NAMED_ONE_IN) {
            *NAMES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(reader())
                .or_default() += len as u64 * NAMED_ONE_IN;
        }
        self.file.read(offset, len)
    }

    fn set_len(&self, len: u64) -> std::io::Result<()> {
        self.has_room()?;
        self.file.set_len(len)
    }

    fn sync_data(&self, eventual: bool) -> std::io::Result<()> {
        self.file.sync_data(eventual)
    }

    fn write(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        self.has_room()?;
        self.file.write(offset, data)
    }
}
