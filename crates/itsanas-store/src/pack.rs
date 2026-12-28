//! Pack files: sealed chunks appended into large files, found through an index.
//!
//! One file per chunk is 14.7 million files a terabyte, and creating a file is
//! the operation NTFS is slow at (ROADMAP M9, M10). Here a chunk is a record
//! appended to the current pack, and a redb index maps its address to
//! `(pack, offset, length)`. Removing a chunk drops its index row; the bytes
//! stay until [`Packs::compact`] rewrites a pack that is mostly dead.
//!
//! # Layout
//!
//! ```text
//! <root>/packs/index.redb
//! <root>/packs/00000001.pack   records: [address 32][length u32 LE][sealed bytes]
//! ```
//!
//! # Durability
//!
//! The record is appended and flushed to the disk *before* its index row is
//! committed, so a row never names bytes that are not there. A crash between
//! the two leaves bytes no row names: dead space, reclaimed by compaction, the
//! pack-file equivalent of the stray temp file the file layout leaves.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

use itsanas_crypto::ChunkId;
use redb::{Database, ReadableTable as _, ReadableTableMetadata as _, TableDefinition};

use crate::error::{Result, StoreError};

mod compaction;
mod replay;

/// Address -> pack (u32 LE), offset of the sealed bytes (u64 LE), length (u32 LE).
const CHUNKS: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("pack_chunks");
/// (pack u32 BE, address) -> (): which chunks a pack holds, for compaction.
const BY_PACK: TableDefinition<'_, &[u8], ()> = TableDefinition::new("pack_members");
/// Pack -> bytes still named by a row (u64 LE).
const LIVE: TableDefinition<'_, u32, u64> = TableDefinition::new("pack_live");

/// `"mark"` -> (pack u32 LE, offset u64 LE): every record before it has its
/// row in a *durable* commit. Rows after it may have been committed without
/// waiting for the disk, and are rebuilt from the records at open.
const META: TableDefinition<'_, &str, &[u8]> = TableDefinition::new("pack_meta");

/// A durable commit, and a new mark, every this many puts...
const DURABLE_EVERY_PUTS: u32 = 256;
/// ...or this many bytes, whichever comes first: bounds the replay at open.
const DURABLE_EVERY_BYTES: u64 = 64 << 20;

/// No record is longer: a sealed chunk is at most 256 KiB, and the wire caps
/// a frame at 8 MiB. A row claiming more is damaged, and is never allocated.
const MAX_RECORD: u32 = 8 << 20;

/// A pack is closed, and a new one started, past this size.
pub const PACK_TARGET: u64 = 256 << 20;

/// Record header: address and length.
const HEADER_LEN: usize = 32 + 4;
/// The same, as a file offset.
const HEADER: u64 = HEADER_LEN as u64;

/// One open index per directory in this process: redb refuses a second
/// `Database` on one file, and the vault opens a store per call.
fn registry() -> &'static Mutex<HashMap<PathBuf, Weak<Packs>>> {
    static OPEN: OnceLock<Mutex<HashMap<PathBuf, Weak<Packs>>>> = OnceLock::new();
    OPEN.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Where one chunk's bytes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    pack: u32,
    offset: u64,
    len: u32,
}

impl Place {
    fn encode(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..4].copy_from_slice(&self.pack.to_le_bytes());
        out[4..12].copy_from_slice(&self.offset.to_le_bytes());
        out[12..].copy_from_slice(&self.len.to_le_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let field = |range: std::ops::Range<usize>| {
            bytes
                .get(range)
                .ok_or_else(|| StoreError::Corrupt("a pack index row is too short".to_owned()))
        };
        Ok(Self {
            pack: u32::from_le_bytes(field(0..4)?.try_into().unwrap_or_default()),
            offset: u64::from_le_bytes(field(4..12)?.try_into().unwrap_or_default()),
            len: u32::from_le_bytes(field(12..16)?.try_into().unwrap_or_default()),
        })
    }
}

fn member_key(pack: u32, address: &ChunkId) -> [u8; 36] {
    let mut key = [0u8; 36];
    key[..4].copy_from_slice(&pack.to_be_bytes());
    key[4..].copy_from_slice(address.as_bytes());
    key
}

/// The pack store of one directory.
#[derive(Debug)]
pub struct Packs {
    dir: PathBuf,
    db: Database,
    /// The pack being appended to, and its length; one writer at a time.
    current: Mutex<(u32, u64)>,
    /// Puts and bytes since the last durable commit.
    pending: Mutex<(u32, u64)>,
    /// The addresses given a row again by the replay at open.
    recovered: Mutex<Vec<ChunkId>>,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread really opened a pack index (a database and
    /// a replay), not handed back one already open.
    pub(crate) static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times this thread waited for a pack to be on the disk.
    pub(crate) static SYNCED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The room this thread's compactions find, `None` for the disk's own.
    pub(crate) static ROOM: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn has_room(bytes: usize) -> std::io::Result<()> {
    if ROOM.get().is_some_and(|room| bytes > room) {
        return Err(std::io::ErrorKind::StorageFull.into());
    }
    Ok(())
}

impl Packs {
    /// Open (creating if needed) the packs under `root/packs`, shared with any
    /// other open of the same directory in this process.
    pub fn open(root: &Path) -> Result<Arc<Self>> {
        let dir = root.join("packs");
        fs::create_dir_all(&dir).map_err(|error| StoreError::io(dir.clone(), error))?;
        let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        let mut open = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(packs) = open.get(&key).and_then(Weak::upgrade) {
            return Ok(packs);
        }
        #[cfg(test)]
        OPENED.with(|opened| opened.set(opened.get() + 1));
        let db = crate::database::open_db(&dir.join("index.redb"))?;
        let txn = db.begin_write()?;
        {
            let _ = txn.open_table(CHUNKS)?;
            let _ = txn.open_table(BY_PACK)?;
            let _ = txn.open_table(LIVE)?;
            let _ = txn.open_table(META)?;
        }
        txn.commit()?;
        let numbers = Self::pack_numbers(&dir)?;
        let mut last = numbers.iter().copied().max().unwrap_or(1);
        // Compaction can remove the newest pack. Its number is never written
        // to again: the mark may still name it, and the replay starts there,
        // so records appended to a lower pack would never be read back.
        let mark = Self::read_mark(&db)?;
        if !numbers.contains(&mark.0) && mark.0 >= last && mark != (1, 0) {
            last = mark.0 + 1;
        }
        let len = fs::metadata(Self::pack_path_in(&dir, last)).map_or(0, |meta| meta.len());
        let packs = Arc::new(Self {
            dir,
            db,
            current: Mutex::new((last, len)),
            pending: Mutex::new((0, 0)),
            recovered: Mutex::new(Vec::new()),
        });
        packs.replay()?;
        open.retain(|_, weak| weak.strong_count() > 0);
        open.insert(key, Arc::downgrade(&packs));
        Ok(packs)
    }

    /// Whether `root` holds packs already.
    #[must_use]
    pub fn present(root: &Path) -> bool {
        root.join("packs").join("index.redb").is_file()
    }

    fn pack_path_in(dir: &Path, pack: u32) -> PathBuf {
        dir.join(format!("{pack:08}.pack"))
    }

    /// Where pack `pack` is on disk: public so a test can damage one.
    #[must_use]
    pub fn pack_path(&self, pack: u32) -> PathBuf {
        Self::pack_path_in(&self.dir, pack)
    }

    fn pack_numbers(dir: &Path) -> Result<Vec<u32>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).map_err(|error| StoreError::io(dir.to_owned(), error))? {
            let entry = entry.map_err(|error| StoreError::io(dir.to_owned(), error))?;
            let name = entry.file_name();
            if let Some(number) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".pack"))
                .and_then(|stem| stem.parse::<u32>().ok())
            {
                found.push(number);
            }
        }
        Ok(found)
    }

    fn place(&self, address: &ChunkId) -> Result<Option<Place>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CHUNKS)?;
        let place = table
            .get(address.as_bytes().as_slice())?
            .map(|row| Place::decode(row.value()))
            .transpose()?;
        // A damaged row (an index that is not ours, a bit flipped): a length
        // past any record or an offset before any header would allocate
        // gigabytes, or underflow the seek. It reads as no record at all.
        Ok(place.filter(|place| place.len <= MAX_RECORD && place.offset >= HEADER))
    }

    /// Whether `address` has a row whose record is there: its header read
    /// back, as the file layout stats the file. A row whose record is gone
    /// or names another address is dropped, as [`Self::get`] does, so the
    /// disk check and repair see a lost chunk as lost.
    #[must_use]
    pub fn contains(&self, address: &ChunkId) -> bool {
        let Ok(Some(place)) = self.place(address) else {
            return false;
        };
        match self.header_at(address, place) {
            Some(true) => true,
            // An I/O failure is not evidence of loss: say no, keep the row.
            None => false,
            // Dropped only if the row still names what was read: a compaction
            // may have moved it meanwhile, and then the record is where it is now.
            Some(false) => {
                matches!(self.remove_row(address, Some(place)), Ok(false))
                    && matches!(self.place(address), Ok(Some(now))
                        if now != place && self.header_at(address, now) == Some(true))
            }
        }
    }

    /// Whether `address`'s record header is at `place`: `None` for an I/O
    /// failure that says nothing of the record.
    fn header_at(&self, address: &ChunkId, place: Place) -> Option<bool> {
        let mut header = [0u8; HEADER_LEN];
        let read = File::open(self.pack_path(place.pack)).and_then(|mut file| {
            file.seek(SeekFrom::Start(place.offset - HEADER))?;
            file.read_exact(&mut header)
        });
        match read {
            Ok(()) => Some(
                header[..32] == address.as_bytes()[..] && header[32..] == place.len.to_le_bytes(),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Some(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        }
    }

    /// Damage `address`'s record the way a disk does, behind the index: a
    /// test hook, as [`crate::BlobStore::damage`] is for every layout.
    pub fn damage(&self, address: &ChunkId) -> Result<()> {
        let Some(place) = self.place(address)? else {
            return Ok(());
        };
        let path = self.pack_path(place.pack);
        let mut file = OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|error| StoreError::io(path.clone(), error))?;
        file.seek(SeekFrom::Start(place.offset - HEADER))
            .and_then(|_| file.write_all(&[0u8; 32]))
            .map_err(|error| StoreError::io(path, error))
    }

    /// Change bytes of `address`'s record and leave its header: a sector gone
    /// bad, as [`crate::BlobStore::spoil`].
    pub fn spoil(&self, address: &ChunkId) -> Result<()> {
        let Some(place) = self.place(address)? else {
            return Ok(());
        };
        let path = self.pack_path(place.pack);
        crate::blob::flip(&path, place.offset + u64::from(place.len / 2))
            .map_err(|error| StoreError::io(path, error))
    }

    /// The addresses the replay at open gave a row again, once: a crash may
    /// have left their bytes half written.
    pub fn recovered(&self) -> Vec<ChunkId> {
        let recovered = self.recovered.lock();
        std::mem::take(&mut *recovered.unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Put `sealed` in the place of what is under `address`: the row names the
    /// new copy in one commit, and the old one until then.
    pub fn replace(&self, address: &ChunkId, sealed: &[u8]) -> Result<()> {
        match self.place(address)? {
            Some(place) => self.relocate(address, place, sealed),
            None => self.put(address, sealed).map(drop),
        }
    }

    /// Drop the row of `address` unless its bytes, read now, are `good`:
    /// whether it went.
    pub fn remove_unless(&self, address: &ChunkId, good: &dyn Fn(&[u8]) -> bool) -> Result<bool> {
        let Some(place) = self.place(address)? else {
            return Ok(false);
        };
        match self.read_at(address, place)? {
            Some(sealed) if good(&sealed) => Ok(false),
            _ => self.remove_row(address, Some(place)),
        }
    }

    /// Append `sealed` under `address`; `false` when already present.
    pub fn put(&self, address: &ChunkId, sealed: &[u8]) -> Result<bool> {
        Ok(self.put_many(&[(address, sealed)])? == [true])
    }

    /// Append each of `chunks` that is not there yet, waiting for the disk
    /// once: which were new, in order.
    pub fn put_many(&self, chunks: &[(&ChunkId, &[u8])]) -> Result<Vec<bool>> {
        let mut current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Checked under the writer's lock, so two puts of one address cannot
        // both append.
        let mut news = std::collections::BTreeSet::new();
        let mut taken = Vec::with_capacity(chunks.len());
        let mut records = Vec::new();
        let mut places = Vec::new();
        for (address, sealed) in chunks {
            let len = u32::try_from(sealed.len())
                .ok()
                .filter(|&len| len <= MAX_RECORD)
                .ok_or_else(|| {
                    StoreError::Corrupt("a chunk too large for a pack record".to_owned())
                })?;
            let new = self.place(address)?.is_none() && news.insert(**address);
            taken.push(new);
            if new {
                records.extend_from_slice(address.as_bytes());
                records.extend_from_slice(&len.to_le_bytes());
                places.push((*address, records.len() as u64, len));
                records.extend_from_slice(sealed);
            }
        }
        if places.is_empty() {
            return Ok(taken);
        }
        if current.1 >= PACK_TARGET {
            *current = (current.0 + 1, 0);
        }
        let (pack, start) = *current;
        let path = self.pack_path(pack);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| StoreError::io(path.clone(), error))?;
        // A torn earlier append may have left the file longer than we think:
        // write where the file ends, and say so in the row.
        let end = file
            .seek(SeekFrom::End(0))
            .map_err(|error| StoreError::io(path.clone(), error))?;
        // Bytes past what we wrote are a torn append: the replay must never
        // parse them, so this record's commit waits for the disk and moves
        // the mark past them.
        let torn = end > start;
        let start = end.max(start);
        #[cfg(test)]
        SYNCED.with(|synced| synced.set(synced.get() + 1));
        file.write_all(&records)
            .and_then(|()| file.sync_data())
            .map_err(|error| Self::cut_back(&path, start, error))?;
        current.1 = start + records.len() as u64;

        // The records are on the disk; their rows need not be yet. A row is
        // only waited for every so often, and the replay at open rebuilds
        // those a crash took: two waits per chunk made packs slower than files.
        let durable = self.is_due(places.iter().map(|place| place.2)) || torn;
        let mut txn = self.db.begin_write()?;
        if !durable {
            txn.set_durability(redb::Durability::None);
        }
        for (address, at, len) in places {
            let offset = start + at;
            Self::index_record(&txn, address, Place { pack, offset, len })?;
        }
        if durable {
            Self::write_mark(&txn, pack, current.1)?;
        }
        txn.commit()?;
        Ok(taken)
    }

    /// Count records of `lengths` as put: whether a durable commit is due.
    fn is_due(&self, lengths: impl Iterator<Item = u32>) -> bool {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for len in lengths {
            pending.0 += 1;
            pending.1 += u64::from(len);
        }
        let due = pending.0 >= DURABLE_EVERY_PUTS || pending.1 >= DURABLE_EVERY_BYTES;
        if due {
            *pending = (0, 0);
        }
        due
    }

    fn index_record(txn: &redb::WriteTransaction, address: &ChunkId, place: Place) -> Result<()> {
        txn.open_table(CHUNKS)?
            .insert(address.as_bytes().as_slice(), place.encode().as_slice())?;
        txn.open_table(BY_PACK)?
            .insert(member_key(place.pack, address).as_slice(), ())?;
        let mut live = txn.open_table(LIVE)?;
        let was = live.get(place.pack)?.map_or(0, |v| v.value());
        live.insert(place.pack, was + u64::from(place.len))?;
        Ok(())
    }

    fn write_mark(txn: &redb::WriteTransaction, pack: u32, offset: u64) -> Result<()> {
        let mut mark = pack.to_le_bytes().to_vec();
        mark.extend_from_slice(&offset.to_le_bytes());
        txn.open_table(META)?.insert("mark", mark.as_slice())?;
        Ok(())
    }

    /// Make every row durable now, and move the mark to the end: what a
    /// conversion does before the rename that switches a store to packs.
    pub fn flush(&self) -> Result<()> {
        let current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let txn = self.db.begin_write()?;
        Self::write_mark(&txn, current.0, current.1)?;
        txn.commit()?;
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (0, 0);
        Ok(())
    }

    /// Read the sealed bytes stored under `address`.
    ///
    /// A record that is not there to read -- cut short, or naming another
    /// address -- is treated as the file layout treats a lost blob file: its
    /// row is dropped and the chunk reads as missing, so repair fetches it
    /// from a holder and `put` can store it again. An error here would
    /// instead have left a row that `contains` believes and nothing ever
    /// replaces (Rodin, 2026-10-13). Other I/O errors stay errors.
    pub fn get(&self, address: &ChunkId) -> Result<Option<Vec<u8>>> {
        let Some(place) = self.place(address)? else {
            return Ok(None);
        };
        self.get_at(address, place)
    }

    /// [`Self::get`] from `place`, read a moment before. A record not there
    /// drops the row only if it still names `place`: a compaction may have
    /// moved it to a good copy meanwhile, which is then read where it is.
    fn get_at(&self, address: &ChunkId, place: Place) -> Result<Option<Vec<u8>>> {
        if let Some(bytes) = self.read_at(address, place)? {
            return Ok(Some(bytes));
        }
        if self.remove_row(address, Some(place))? {
            return Ok(None);
        }
        match self.place(address)? {
            Some(now) if now != place => self.read_at(address, now),
            _ => Ok(None),
        }
    }

    /// `address`'s record at `place`, or `None` when it is cut short, gone or
    /// names another address. Other I/O errors stay errors.
    fn read_at(&self, address: &ChunkId, place: Place) -> Result<Option<Vec<u8>>> {
        let path = self.pack_path(place.pack);
        let mut header = [0u8; HEADER_LEN];
        let mut bytes = vec![0u8; place.len as usize];
        let read = File::open(&path).and_then(|mut file| {
            file.seek(SeekFrom::Start(place.offset - HEADER))?;
            file.read_exact(&mut header)?;
            file.read_exact(&mut bytes)
        });
        match read {
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::NotFound
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(StoreError::io(path, error)),
        }
        // The record names its own address: a row pointing at the wrong bytes
        // (a damaged pack, a pack rewritten under it) is caught here rather
        // than handed on as somebody else's chunk.
        if header[..32] != address.as_bytes()[..] || header[32..] != place.len.to_le_bytes() {
            return Ok(None);
        }
        Ok(Some(bytes))
    }

    /// Drop `address`'s row; its bytes become dead until compaction.
    ///
    /// Durable, and it moves the mark to the end of the pack: the replay at
    /// open must never cover a removed record, or it would bring it back.
    /// (A durable commit in redb also makes every earlier one durable, so
    /// every record before the new mark has its row on the disk.)
    pub fn remove(&self, address: &ChunkId) -> Result<bool> {
        self.remove_row(address, None)
    }

    /// [`Self::remove`], or, given `seen`, only while the row still names
    /// that place: a reader that found its record gone must not drop the row
    /// a compaction has moved since to a good copy.
    fn remove_row(&self, address: &ChunkId, seen: Option<Place>) -> Result<bool> {
        let writer = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let txn = self.db.begin_write()?;
        Self::write_mark(&txn, writer.0, writer.1)?;
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (0, 0);
        let removed = {
            let mut chunks = txn.open_table(CHUNKS)?;
            let now = chunks
                .get(address.as_bytes().as_slice())?
                .map(|row| Place::decode(row.value()))
                .transpose()?;
            // Still committed when the row moved: the mark is written.
            let place = if seen.is_none_or(|seen| now == Some(seen)) {
                chunks.remove(address.as_bytes().as_slice())?;
                now
            } else {
                None
            };
            if let Some(place) = place {
                txn.open_table(BY_PACK)?
                    .remove(member_key(place.pack, address).as_slice())?;
                let mut live = txn.open_table(LIVE)?;
                let was = live.get(place.pack)?.map_or(0, |v| v.value());
                live.insert(place.pack, was.saturating_sub(u64::from(place.len)))?;
                true
            } else {
                false
            }
        };
        txn.commit()?;
        Ok(removed)
    }

    /// Length of `address`'s sealed bytes.
    pub fn size_of(&self, address: &ChunkId) -> Result<Option<u64>> {
        Ok(self.place(address)?.map(|place| u64::from(place.len)))
    }

    /// Every address with a row, handed to `visit` one at a time.
    pub fn for_each_address(&self, visit: &mut dyn FnMut(ChunkId) -> Result<()>) -> Result<()> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CHUNKS)?;
        for row in table.iter()? {
            let (key, _) = row?;
            let bytes: [u8; 32] = key.value().try_into().map_err(|_| {
                StoreError::Corrupt("a pack index key is not an address".to_owned())
            })?;
            visit(ChunkId::from_bytes(bytes))?;
        }
        Ok(())
    }

    /// Bytes named by a row, across every pack.
    pub fn total_bytes(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let live = txn.open_table(LIVE)?;
        let mut total = 0u64;
        for row in live.iter()? {
            total = total.saturating_add(row?.1.value());
        }
        Ok(total)
    }

    /// How many chunks have a row.
    pub fn count(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        Ok(txn.open_table(CHUNKS)?.len()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn address(byte: u8) -> ChunkId {
        ChunkId::from_bytes([byte; 32])
    }

    #[test]
    fn chunks_round_trip_deduplicate_and_survive_a_reopen() {
        let dir = tempfile::tempdir().expect("temp dir");
        {
            let packs = Packs::open(dir.path()).expect("open");
            assert!(packs.put(&address(1), b"one").unwrap());
            assert!(packs.put(&address(2), b"two two").unwrap());
            assert!(
                !packs.put(&address(1), b"one").unwrap(),
                "a second copy was appended"
            );
            assert_eq!(packs.total_bytes().unwrap(), 10);
            assert!(packs.remove(&address(2)).unwrap());
            assert!(!packs.contains(&address(2)));
        }
        let packs = Packs::open(dir.path()).expect("reopen");
        assert_eq!(
            packs.get(&address(1)).unwrap().as_deref(),
            Some(&b"one"[..])
        );
        assert_eq!(packs.get(&address(2)).unwrap(), None);
        assert_eq!(packs.count().unwrap(), 1);
    }

    #[test]
    fn red_team_a_damaged_record_reads_as_missing_so_repair_can_replace_it() {
        // A damaged pack, or a row left pointing where another record now is,
        // must never hand one chunk's bytes out as another's.
        let dir = tempfile::tempdir().expect("temp dir");
        let packs = Packs::open(dir.path()).expect("open");
        packs.put(&address(1), b"first").unwrap();
        packs.put(&address(2), b"secnd").unwrap();
        let path = packs.pack_path(1);
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] ^= 0xff; // the first record's address
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            packs.get(&address(1)).unwrap(),
            None,
            "bytes whose header names another address were served"
        );
        // Missing, as a lost blob file is: repair can store it again.
        assert!(
            !packs.contains(&address(1)),
            "the row of a damaged record was kept"
        );
        assert!(
            packs.put(&address(1), b"first").unwrap(),
            "the repair could not store it again"
        );
        assert_eq!(
            packs.get(&address(1)).unwrap().as_deref(),
            Some(&b"first"[..])
        );
        assert_eq!(
            packs.get(&address(2)).unwrap().as_deref(),
            Some(&b"secnd"[..])
        );
    }

    #[test]
    fn red_team_a_damaged_row_never_allocates_what_it_claims() {
        // An index row claiming a 4 GiB record (or an offset before any
        // header) is damage: allocating it took the node down, and the
        // offset underflowed the seek.
        let dir = tempfile::tempdir().expect("temp dir");
        let packs = Packs::open(dir.path()).expect("open");
        packs.put(&address(1), b"real").unwrap();
        for bad in [
            Place {
                pack: 1,
                offset: HEADER,
                len: u32::MAX,
            },
            Place {
                pack: 1,
                offset: 3,
                len: 4,
            },
        ] {
            let txn = packs.db.begin_write().unwrap();
            txn.open_table(CHUNKS)
                .unwrap()
                .insert(address(1).as_bytes().as_slice(), bad.encode().as_slice())
                .unwrap();
            txn.commit().unwrap();
            assert_eq!(
                packs.get(&address(1)).unwrap(),
                None,
                "a damaged row was read: {bad:?}"
            );
            assert!(!packs.contains(&address(1)));
        }
    }

    #[test]
    fn two_opens_of_one_directory_share_one_index() {
        // redb refuses a second Database on one file; the vault opens a
        // store per call.
        let dir = tempfile::tempdir().expect("temp dir");
        let first = Packs::open(dir.path()).expect("open");
        let second = Packs::open(dir.path()).expect("a second open was refused");
        first.put(&address(3), b"seen").unwrap();
        assert!(second.contains(&address(3)));
    }
}
