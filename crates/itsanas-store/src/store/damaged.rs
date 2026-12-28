//! Chunks this disk spoilt: a sector gone bad, or the end of a file that a
//! power cut left as zeros.
//!
//! Such a chunk is there by its name and its length, so nothing went looking
//! for a good one: the file no longer opened, other machines were sent the
//! bytes as they are, and a host was judged by them. Nobody but the account can
//! tell, so it is told wherever the bytes are read anyway: they are then no
//! longer here, and the chunk is a loss like any other. It comes back from a
//! machine that holds it ([`Store::known_losses_from`]) or from the file, if it
//! is still in the folder ([`Store::take_back`]).

use std::collections::BTreeSet;

use itsanas_crypto::ChunkId;

use super::{Arriving, Store};
use crate::error::{Result, StoreError};
use crate::index::now_unix;

/// How many other chunks are tried to prove the key ([`Store::key_opens_here`]).
const TRIED: usize = 8;

impl Store {
    /// The sealed bytes of `address`, proved to open here: what is sent, and
    /// what a host is judged by. `None` when they are not here, are damaged, or
    /// the disk cannot read them.
    ///
    /// # Errors
    ///
    /// If the index cannot be read or written.
    pub fn sound_chunk(&self, address: &ChunkId) -> Result<Option<Vec<u8>>> {
        match self.blobs.get(address) {
            Ok(Some(sealed)) if self.opens(address, &sealed) => Ok(Some(sealed)),
            Ok(None) => Ok(None),
            Ok(Some(_)) => {
                self.drop_damaged(address)?;
                Ok(None)
            }
            // Its row stays: read once more it may be there, and it is put in
            // its place if a good one comes ([`Arriving`]).
            Err(StoreError::Io { .. }) => {
                self.note_unreadable(address)?;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// The content of `address`, or why it cannot be read; damaged, it is a loss
    /// from now on.
    pub(super) fn open_here(&self, address: &ChunkId) -> Result<Vec<u8>> {
        let sealed = match self.blobs.get(address) {
            Err(error @ StoreError::Io { .. }) => {
                self.note_unreadable(address)?;
                return Err(error);
            }
            read => read?.ok_or_else(|| StoreError::MissingChunk(address.short()))?,
        };
        match self.user.open_chunk(address, &sealed) {
            Ok(chunk) => Ok(chunk),
            Err(error) => {
                self.drop_damaged(address)?;
                Err(error.into())
            }
        }
    }

    pub(super) fn opens(&self, address: &ChunkId, sealed: &[u8]) -> bool {
        self.user.open_chunk(address, sealed).is_ok()
    }

    /// Look at the chunks a crash left without a row, found again in the packs
    /// when they were opened: those whose bytes never reached the disk go.
    pub(super) fn look_at_recovered(&self) -> Result<()> {
        for address in self.blobs.recovered() {
            if let Ok(Some(sealed)) = self.blobs.get(&address)
                && !self.opens(&address, &sealed)
            {
                self.drop_if_damaged(&address)?;
            }
        }
        Ok(())
    }

    /// Let go of the bytes of `address`, which did not open. Not while
    /// something writes here: what it takes for present would go from under it,
    /// and the next reader does it. Nor under a key nothing here opens with,
    /// where the fault is not the disk's.
    fn drop_damaged(&self, address: &ChunkId) -> Result<()> {
        if !self.key_opens_here(address)? {
            return Ok(());
        }
        let Ok(_writing) = self.write_lock.try_lock() else {
            return Ok(());
        };
        self.drop_if_damaged(address)
    }

    fn drop_if_damaged(&self, address: &ChunkId) -> Result<()> {
        // Read again: what memory or a cable spoilt once is whole on the disk.
        if self
            .blobs
            .remove_unless(address, &|sealed| self.opens(address, sealed))?
        {
            self.note_unreadable(address)?;
        }
        Ok(())
    }

    /// `address` is a loss, if a file here needs it.
    fn note_unreadable(&self, address: &ChunkId) -> Result<()> {
        if self.index.reference_count(address)? > 0 {
            self.index.note_loss(address, now_unix())?;
        }
        Ok(())
    }

    /// Whether this store is this account's: its log, or another chunk than
    /// `but`, opens.
    fn key_opens_here(&self, but: &ChunkId) -> Result<bool> {
        if let Some(first) = self.first_segment()?
            && self.open_segment(&first).is_ok()
        {
            return Ok(true);
        }
        let others = self.index.live_chunks_from(but, TRIED)?;
        Ok(others.iter().filter(|other| *other != but).any(
            |other| matches!(self.blobs.get(other), Ok(Some(sealed)) if self.opens(other, &sealed)),
        ))
    }

    /// The files here some chunks of which are lost, and which.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn files_with_losses(&self) -> Result<Vec<(String, BTreeSet<ChunkId>)>> {
        if self.index.loss_count()? == 0 {
            return Ok(Vec::new());
        }
        self.index.files_with_losses()
    }

    /// Take from `content`, read as a file is written, those of `lost` that are
    /// in it: how many. Whatever else it holds is left.
    ///
    /// # Errors
    ///
    /// When `content` cannot be read or the store cannot be written.
    pub fn take_back<R: std::io::Read>(
        &self,
        content: R,
        lost: &BTreeSet<ChunkId>,
    ) -> Result<usize> {
        let mut left = lost.clone();
        let mut arriving = Arriving::new(self);
        let mut refused = None;
        self.sealed_as_written(content, |address, sealed| {
            if refused.is_none()
                && left.remove(&address)
                && let Err(error) = arriving.take(address, sealed.to_vec())
            {
                refused = Some(error);
            }
        })?;
        arriving.finish()?;
        refused.map_or(Ok(lost.len() - left.len()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlobStore, ChunkerConfig};
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn open(root: &std::path::Path, account: u8) -> Store {
        Store::open_for_testing(
            root,
            UserKeys::derive(&MasterSecret::from_bytes([account; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            ChunkerConfig::default(),
        )
        .expect("store")
    }

    fn content(len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len];
        blake3::Hasher::new().finalize_xof().fill(&mut bytes);
        bytes
    }

    /// Both layouts a store may have, packs and one file per chunk.
    fn each_layout(test: impl Fn(&std::path::Path, &Store)) {
        for packed in [true, false] {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path().join("store");
            if !packed {
                BlobStore::open_files(&root).expect("files");
                std::fs::create_dir_all(root.join("blobs").join("zz")).expect("not fresh");
            }
            let store = open(&root, 0xD1);
            assert_eq!(store.blobs.packs().is_some(), packed, "fixture");
            test(&root, &store);
        }
    }

    /// Fourth audit, 2026-12-27: a few bytes of a chunk gone bad on this disk,
    /// and it stayed here for ever, by its name: never asked for, sent as it
    /// was, and the measure of every host. Read once, it is a loss; a good one
    /// takes its place, and the file opens. Sabotage: leave the row of a chunk
    /// that does not open.
    #[test]
    fn red_team_a_chunk_this_disk_spoilt_is_a_loss_until_a_good_one_comes() {
        each_layout(|_, store| {
            let entry = store.write_file("film", &content(1 << 20)).expect("write");
            let bad = entry.chunks[1];
            let good = store.sound_chunk(&bad).expect("read").expect("here");
            store.blobs.spoil(&bad).expect("spoil");
            assert!(store.has_chunk(&bad), "fixture: gone, not spoilt");

            assert!(store.read_file("film").is_err());
            assert!(!store.has_chunk(&bad), "still taken for present");
            assert_eq!(store.loss_count().expect("losses"), 1);
            assert_eq!(store.sound_chunk(&bad).expect("read"), None);

            assert!(store.accept_chunk(&bad, &good).expect("accept"));
            assert_eq!(store.loss_count().expect("losses"), 0);
            assert!(store.read_file("film").expect("read").is_some());
        });
    }

    /// `doctor --deep` finds every spoilt chunk of a file, not the first, and
    /// what came for one still here by its name replaces it. Sabotages: stop at
    /// the first; keep the bytes that are here when better ones come.
    #[test]
    fn red_team_every_spoilt_chunk_of_a_file_is_found_and_replaced() {
        each_layout(|_, store| {
            let entry = store.write_file("film", &content(1 << 20)).expect("write");
            let good: Vec<_> = entry.chunks[..2]
                .iter()
                .map(|chunk| store.sound_chunk(chunk).expect("read").expect("here"))
                .collect();
            for chunk in &entry.chunks[..2] {
                store.blobs.spoil(chunk).expect("spoil");
            }
            // Before anything here has read it.
            assert!(
                store
                    .accept_chunk(&entry.chunks[0], &good[0])
                    .expect("take")
            );
            assert!(store.sound_chunk(&entry.chunks[0]).expect("read").is_some());

            store.blobs.spoil(&entry.chunks[0]).expect("spoil");
            let report = store.verify_integrity(true).expect("doctor");
            assert_eq!(report.corrupt_files, ["film"]);
            assert_eq!(store.loss_count().expect("losses"), 2);
            assert!(store.write_file("film", &content(1 << 20)).is_ok());
            assert!(
                store.read_file("film").expect("read").is_some(),
                "saved again, it still does not open"
            );
        });
    }

    /// Opened with the keys of another account, nothing opens: that is no
    /// damage, and nothing goes. Sabotage: drop what does not open whatever the
    /// key.
    #[test]
    fn red_team_a_store_under_the_wrong_key_loses_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = open(dir.path(), 0xD1);
        let entry = store.write_file("a", b"mine").expect("write");
        store.flush_segment().expect("flush");
        drop(store);
        let other = open(dir.path(), 0xD2);
        assert_eq!(other.sound_chunk(&entry.chunks[0]).expect("read"), None);
        assert!(other.has_chunk(&entry.chunks[0]), "another's key let it go");
        drop(other);
        let store = open(dir.path(), 0xD1);
        assert!(store.read_file("a").expect("read").is_some());
    }

    /// A power cut while a file is saved: the pack has its new length, and the
    /// end of what was written reads as zeros, or as what the disk had there.
    /// Found again at the next start, those chunks were taken for present: the
    /// folder saved the file again and stored nothing. Sabotage: look at none
    /// of what was found again.
    #[test]
    fn red_team_what_a_power_cut_left_half_written_is_not_taken_for_present() {
        for zeros in [true, false] {
            let dir = tempfile::tempdir().expect("tempdir");
            let store = open(dir.path(), 0xD1);
            let bytes = content(300_000);
            let sealed: Vec<_> = {
                let mut all = Vec::new();
                store
                    .sealed_as_written(&bytes[..], |address, sealed| {
                        all.push((address, sealed.to_vec()));
                    })
                    .expect("seal");
                all
            };
            let (half, whole) = sealed.split_last().expect("chunks");
            assert!(!whole.is_empty(), "fixture: one chunk");
            let pack = dir.path().join("packs").join("00000001.pack");
            drop(store);
            // Records past the mark, none with a row, the last half written.
            let mut raw = Vec::new();
            for (at, (address, sealed)) in sealed.iter().enumerate() {
                let mut body = sealed.clone();
                if at + 1 == whole.len() + 1 {
                    let half = body.len() / 2;
                    for byte in &mut body[half..] {
                        *byte = if zeros { 0 } else { !*byte };
                    }
                }
                raw.extend_from_slice(address.as_bytes());
                raw.extend_from_slice(&u32::try_from(body.len()).expect("len").to_le_bytes());
                raw.extend_from_slice(&body);
            }
            std::fs::write(&pack, raw).expect("pack");

            let store = open(dir.path(), 0xD1);
            for (address, _) in whole {
                assert!(store.has_chunk(address), "a whole one was lost");
            }
            assert!(!store.has_chunk(&half.0), "taken for present ({zeros})");
            store.write_file("film", &bytes).expect("write");
            assert!(store.read_file("film").expect("read").is_some());
        }
    }
}
