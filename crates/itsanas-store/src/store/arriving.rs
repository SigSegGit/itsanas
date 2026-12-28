//! Chunks taken in by the handful: the disk is waited for once for several.
//!
//! A disk that turns, or one several programs use, answers some twenty times a
//! second. Asked after each chunk of 64 KiB, it took in one or two megabytes a
//! second of a file it could write at fifty.

use std::time::{Duration, Instant};

use itsanas_crypto::ChunkId;

use super::Store;
use crate::blob::BlobStore;
use crate::error::Result;

/// What is kept in memory before the disk is asked to have it.
const AT_ONCE: usize = 16 << 20;

/// How long what arrived is kept off the disk: on a slow line, a crash takes
/// this much of the way, not a handful.
const FOR: Duration = Duration::from_secs(1);

/// A chunk's address and its sealed bytes.
type Sealed = (ChunkId, Vec<u8>);

/// Sealed chunks not yet on the disk.
#[derive(Default)]
pub(super) struct Handful {
    chunks: Vec<Sealed>,
    bytes: usize,
}

impl Handful {
    pub(super) fn add(&mut self, address: ChunkId, sealed: Vec<u8>) {
        self.bytes += sealed.len();
        self.chunks.push((address, sealed));
    }

    /// Whether it is time to write them. One file per chunk waits for each
    /// whatever is asked, so nothing is gained by keeping them.
    pub(super) fn is_full(&self, blobs: &BlobStore) -> bool {
        self.bytes >= AT_ONCE || blobs.packs().is_none()
    }

    /// Write them; the addresses that were new.
    pub(super) fn store(&mut self, blobs: &BlobStore) -> Result<Vec<ChunkId>> {
        let (new, _) = self.write(blobs)?;
        Ok(new.into_iter().map(|(address, _)| address).collect())
    }

    /// Write them; those that were new, and those already there.
    fn write(&mut self, blobs: &BlobStore) -> Result<(Vec<Sealed>, Vec<Sealed>)> {
        let chunks = std::mem::take(self).chunks;
        let batch: Vec<(&ChunkId, &[u8])> = chunks
            .iter()
            .map(|(address, sealed)| (address, sealed.as_slice()))
            .collect();
        let mut new = blobs.put_many(&batch)?.into_iter();
        Ok(chunks
            .into_iter()
            .partition(|_| new.next().unwrap_or_default()))
    }
}

/// Chunks that come from another machine or a backup, each checked as it comes
/// ([`Store::accept_chunk`]) and written with those around it.
///
/// [`Self::finish`] has to be called, also when what brought them failed: what
/// came is not to be asked for again.
pub struct Arriving<'a> {
    store: &'a Store,
    handful: Handful,
    since: Instant,
}

impl std::fmt::Debug for Arriving<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Arriving")
            .field("bytes", &self.handful.bytes)
            .finish_non_exhaustive()
    }
}

impl<'a> Arriving<'a> {
    /// Nothing yet, for `store`.
    #[must_use]
    pub fn new(store: &'a Store) -> Self {
        Self {
            store,
            handful: Handful::default(),
            since: Instant::now(),
        }
    }

    /// Take `sealed`; `false`, and nothing of it kept, when it is not the
    /// chunk `address` names.
    ///
    /// # Errors
    ///
    /// When the store cannot be written.
    pub fn take(&mut self, address: ChunkId, sealed: Vec<u8>) -> Result<bool> {
        if !self.store.is_the_chunk(&address, &sealed) {
            return Ok(false);
        }
        if self.handful.chunks.is_empty() {
            self.since = Instant::now();
        }
        self.handful.add(address, sealed);
        if self.handful.is_full(&self.store.blobs) || self.since.elapsed() >= FOR {
            self.finish()?;
        }
        Ok(true)
    }

    /// Write what is still in memory.
    ///
    /// # Errors
    ///
    /// When the store cannot be written.
    pub fn finish(&mut self) -> Result<()> {
        if self.handful.chunks.is_empty() {
            return Ok(());
        }
        let addresses: Vec<ChunkId> = self.handful.chunks.iter().map(|(id, _)| *id).collect();
        // Under the write lock: a refused `write_stream` removes the chunks it
        // created, and one it created that repair restores meanwhile would go
        // with them after its loss had been cleared.
        let _guard = self.store.writing()?;
        let (_, there) = self.handful.write(&self.store.blobs)?;
        // One already here was asked for all the same: what is here may be
        // spoilt, or be where the disk no longer reads.
        for (address, sealed) in &there {
            let sound = matches!(self.store.blobs.get(address), Ok(Some(here)) if self.store.opens(address, &here));
            if !sound {
                self.store.blobs.replace(address, sealed)?;
            }
        }
        // They are here, so they are not lost. The queue must shrink on success
        // or repair would keep asking about chunks it has already recovered.
        for address in &addresses {
            self.store.index.clear_loss(address)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChunkerConfig;
    use crate::pack::SYNCED;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            ChunkerConfig::default(),
        )
        .expect("store");
        (dir, store)
    }

    /// Bytes that do not repeat, so that every chunk is another.
    fn content(len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        blake3::Hasher::new().finalize_xof().fill(&mut bytes);
        bytes
    }

    /// A gigabyte saved in the folder of a machine whose disk turns waited for
    /// it sixteen thousand times: five minutes before any of it was sent.
    /// Sabotage: write each chunk as it is cut.
    #[test]
    fn a_large_file_waits_for_the_disk_a_few_times_not_once_a_chunk() {
        let (_dir, store) = store();
        let bytes = content(10 << 20);
        let synced = SYNCED.get();
        let entry = store.write_file("film.mkv", &bytes).expect("write");
        let synced = SYNCED.get() - synced;
        assert!(entry.chunks.len() > 100, "{} chunks", entry.chunks.len());
        assert!(synced <= 6, "the disk was waited for {synced} times");
        let read = store.read_file("film.mkv").expect("read").expect("here");
        assert_eq!(blake3::hash(&read), blake3::hash(&bytes));
    }

    /// What other machines send is checked one by one and written together, and
    /// none is said to be here before it is. Sabotages: write each as it comes;
    /// leave the last ones in memory.
    #[test]
    fn red_team_chunks_that_arrive_are_checked_alone_and_written_together() {
        let (_from, from) = store();
        let entry = from.write_file("a", &content(6 << 20)).expect("write");
        let (_to, to) = store();
        let synced = SYNCED.get();
        let mut arriving = Arriving::new(&to);
        for chunk in &entry.chunks {
            let sealed = from.blobs().get(chunk).expect("get").expect("here");
            let noise = vec![7; sealed.len()];
            assert!(!arriving.take(*chunk, noise).expect("noise"), "noise taken");
            assert!(arriving.take(*chunk, sealed).expect("take"));
        }
        arriving.finish().expect("finish");
        let synced = SYNCED.get() - synced;
        assert!(entry.chunks.len() > 30);
        // Those of a second that passes on a slow machine too.
        assert!(synced < entry.chunks.len() / 3, "{synced} waits");
        assert!(entry.chunks.iter().all(|chunk| to.has_chunk(chunk)));
    }
}
