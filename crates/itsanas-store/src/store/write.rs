//! Writes: a file chunked, sealed and logged, removed, placed back, brought
//! back from an earlier version, released, or adopted from a peer.

use std::sync::{MutexGuard, atomic::Ordering};

use itsanas_crypto::{ChunkId, DeviceId};

use super::{Release, ReleaseReport, Store, arriving::Handful};
use crate::{
    error::{Result, StoreError},
    index::now_unix,
    local::LocalState,
    oplog::{FileEntry, LogEntry, Operation, Tombstone},
    path as logical_path,
    version::VersionVector,
};

/// The largest file an account takes. Its list of chunks is one entry of the
/// log, and an entry has to fit a frame.
pub const MAX_FILE_SIZE: u64 = 32 << 30;

/// The most chunks one file is cut in, at 33 bytes each in its entry: what
/// [`MAX_FILE_SIZE`] comes to with room to spare, and the bound itself for a
/// file whose content makes unusually small chunks.
const MAX_FILE_CHUNKS: usize = 240_000;

/// A stream, stored as chunks and no file yet.
pub(super) struct Cut {
    pub(super) size: u64,
    pub(super) content_hash: [u8; 32],
    pub(super) chunks: Vec<ChunkId>,
    /// The blobs it brought into existence, and only those.
    created: Vec<ChunkId>,
}

impl Store {
    /// Chunk, seal and store everything `reader` produces, under `path`.
    ///
    /// **This is the real write path.** Memory use is bounded by the chunker's
    /// window and the few megabytes written to the disk at once, regardless of
    /// how large the file is. That matters more than it sounds: the deployment
    /// target is a 1 TB array on a Raspberry Pi with a few gigabytes of RAM, and
    /// a design that materialises each file before storing it does not fail
    /// slowly on a 6 GB video, it gets killed by the kernel.
    ///
    /// Returns the resulting entry. The write is recorded in the operation log
    /// as a pending entry; call [`Self::flush_segment`] to seal it into a
    /// segment that peers can replicate.
    ///
    /// # A refused write leaves nothing behind
    ///
    /// Under a [`WriteBudget`](crate::store::WriteBudget), the chunk that would take the account past it
    /// is never stored, and the blobs this call already created are removed
    /// again, with no index entry and nothing in the log. Every other failure
    /// part-way through does the same. Before, it left those blobs as orphans
    /// for `verify` to report: harmless one at a time, and a disk filling with
    /// the first 100 MB of a file refused once per folder pass.
    pub fn write_stream<R: std::io::Read>(&self, path: &str, reader: R) -> Result<FileEntry> {
        self.write_stream_dated(path, reader, None)
    }

    /// [`Self::write_stream`] for a file made at `made` (seconds since 1970):
    /// a photo a phone sends is as old as it is, not as old as its sending. A
    /// date of zero or yet to come is a clock that was wrong, and now is used.
    ///
    /// # Errors
    ///
    /// As [`Self::write_stream`].
    pub fn write_stream_dated<R: std::io::Read>(
        &self,
        path: &str,
        reader: R,
        made: Option<u64>,
    ) -> Result<FileEntry> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        self.write_in_turn(path, reader, made)
    }

    /// [`Self::write_stream_dated`] where no file is: `None`, with nothing read
    /// of `reader`, when one has come to `path` meanwhile. Written over it, a
    /// file another machine sent would be replaced as if somebody had edited it.
    ///
    /// # Errors
    ///
    /// As [`Self::write_stream`].
    pub fn write_stream_new<R: std::io::Read>(
        &self,
        path: &str,
        reader: R,
        made: Option<u64>,
    ) -> Result<Option<FileEntry>> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        if self.index.get_file(path)?.is_some() {
            return Ok(None);
        }
        self.write_in_turn(path, reader, made).map(Some)
    }

    fn write_in_turn<R: std::io::Read>(
        &self,
        path: &str,
        reader: R,
        made: Option<u64>,
    ) -> Result<FileEntry> {
        let cut = self.cut(path, reader)?;

        // Build on whatever this path's history already is: the live entry if
        // there is one, otherwise the tombstone left by a delete, otherwise
        // nothing. Skipping the tombstone would make re-creating a deleted file
        // look concurrent with the delete rather than after it.
        let base = self.base_of_content(path, Some((cut.content_hash, cut.size)))?;
        let sequence = self.index.next_sequence()?;
        let now = now_unix();

        let entry = FileEntry {
            size: cut.size,
            modified_unix: made.filter(|made| (1..=now).contains(made)).unwrap_or(now),
            content_hash: cut.content_hash,
            chunks: cut.chunks,
            version: base.advanced(self.device.device_id(), sequence),
            author: self.device.device_id(),
        };

        // The file and what the log says of it, in one transaction: neither
        // is ever there without the other.
        let said = said_at(
            sequence,
            now,
            Operation::Upsert {
                path: path.to_owned(),
                entry: entry.clone(),
            },
        );
        self.index.put_file_said(path, &entry, Some(&said))?;
        self.came_after(path)?;

        Ok(entry)
    }

    /// Chunk, seal and store what `reader` produces for `path`, within the
    /// budget: the blobs alone, which the caller, holding the store's turn,
    /// makes a file of or gives up ([`Self::uncut`]).
    pub(super) fn cut<R: std::io::Read>(&self, path: &str, reader: R) -> Result<Cut> {
        let mut chunks = Vec::new();
        let mut hasher = blake3::Hasher::new();
        let mut size: u64 = 0;

        // Read once, under the write lock: nothing else writing here can move
        // it, and a stream is refused against the account as it stood when the
        // write began.
        let budget = self.write_budget()?;
        let account = match budget {
            Some(budget) => self.account_besides(path, budget)?,
            None => 0,
        };
        // Blobs this call brought into existence, and only those. A chunk that
        // was already here belongs to some other file too, and removing it on
        // the way out would destroy that file.
        let mut created: Vec<ChunkId> = Vec::new();
        let mut handful = Handful::default();

        let streamed = crate::chunker::split_stream(&self.chunker, reader, |chunk| {
            // Hash as we go rather than over a reassembled copy, so the
            // whole-file digest costs no extra memory and no second pass.
            hasher.update(chunk);
            size += chunk.len() as u64;
            if size > MAX_FILE_SIZE || chunks.len() >= MAX_FILE_CHUNKS {
                return Err(StoreError::FileTooLarge(path.to_owned()));
            }

            if let Some(budget) = budget {
                Self::refuse_past(path, budget, account, account.saturating_add(size))?;
            }

            // `seal_chunk` derives the address from the content itself, so the
            // fixed-nonce construction's precondition cannot be violated here.
            let (address, sealed) = self.user.seal_chunk(chunk)?;
            handful.add(address, sealed);
            if handful.is_full(&self.blobs) {
                created.extend(handful.store(&self.blobs)?);
            }
            chunks.push(address);
            Ok(())
        });
        // What is left of a file that is refused is never written.
        let streamed = streamed.and_then(|done| {
            created.extend(handful.store(&self.blobs)?);
            Ok(done)
        });

        if let Err(error) = streamed {
            self.remove_blobs(&created);
            return Err(error);
        }
        Ok(Cut {
            size,
            content_hash: *hasher.finalize().as_bytes(),
            chunks,
            created,
        })
    }

    /// Read a file as [`Self::write_stream`] would and store nothing: `each`
    /// is told every chunk in order with its sealed bytes, and the hash of the
    /// whole content is the answer.
    ///
    /// # Errors
    ///
    /// When `reader` fails or a chunk cannot be sealed.
    pub fn sealed_as_written<R: std::io::Read>(
        &self,
        reader: R,
        mut each: impl FnMut(ChunkId, &[u8]),
    ) -> Result<[u8; 32]> {
        let mut hasher = blake3::Hasher::new();
        crate::chunker::split_stream(&self.chunker, reader, |chunk| {
            hasher.update(chunk);
            let (address, sealed) = self.user.seal_chunk(chunk)?;
            each(address, &sealed);
            Ok(())
        })?;
        Ok(*hasher.finalize().as_bytes())
    }

    /// Let go of what [`Self::cut`] stored: no file is made of it.
    pub(super) fn uncut(&self, cut: &Cut) {
        self.remove_blobs(&cut.created);
    }

    fn remove_blobs(&self, created: &[ChunkId]) {
        for address in created {
            // The refusal is what the caller needs to hear; a blob that
            // will not go is an orphan `verify` reports, as before.
            let _ = self.blobs.remove(address);
        }
    }

    /// Store a whole buffer under `path`.
    ///
    /// Convenience over [`Self::write_stream`] for content that is already in
    /// memory and small enough to belong there — a note, a config file, a test
    /// fixture. Anything read from a file should use `write_stream` and let the
    /// bytes flow past rather than pile up.
    pub fn write_file(&self, path: &str, plaintext: &[u8]) -> Result<FileEntry> {
        self.write_stream(path, plaintext)
    }

    /// Publish `kept` again under `path`, as a new version written here: a file
    /// another machine deleted, that this one protected
    /// ([`crate::deletion::restore_protected`]). Its chunks are the ones it had;
    /// those not here are fetched like any file's.
    ///
    /// # Errors
    ///
    /// When the path is not valid or the index cannot be written.
    pub fn republish(&self, path: &str, kept: &FileEntry) -> Result<FileEntry> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        let base = self.base_of_next(path)?;
        let sequence = self.index.next_sequence()?;
        let entry = FileEntry {
            version: base.advanced(self.device.device_id(), sequence),
            author: self.device.device_id(),
            modified_unix: now_unix(),
            ..kept.clone()
        };
        let said = said_at(
            sequence,
            entry.modified_unix,
            Operation::Upsert {
                path: path.to_owned(),
                entry: entry.clone(),
            },
        );
        self.index.put_file_said(path, &entry, Some(&said))?;
        self.came_after(path)?;
        Ok(entry)
    }

    /// The file at `from` is at `to`: the same content and date, nothing read or
    /// chunked again. Stopped half-way, done again it is ended. False, with
    /// nothing done, when `to` holds another content or neither is here.
    ///
    /// # Errors
    ///
    /// When a path is not valid or the index cannot be read or written.
    pub fn rename_held(&self, from: &str, to: &str) -> Result<bool> {
        let there = self.stat(to)?;
        let Some(entry) = self.stat(from)? else {
            return Ok(there.is_some());
        };
        match there {
            Some(there) if there.content_hash != entry.content_hash => return Ok(false),
            Some(_) => {}
            None => {
                self.place(to, &entry, true, None)?;
            }
        }
        self.remove_file(from)?;
        Ok(true)
    }

    /// Delete a file, leaving a tombstone behind and in the log.
    pub fn remove_file(&self, path: &str) -> Result<bool> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        self.remove_here(path)
    }

    /// [`Self::remove_file`] while it is still that `version`: an edit that came
    /// since is not deleted for what was asked of the one before.
    pub(crate) fn remove_file_at(&self, path: &str, version: &VersionVector) -> Result<bool> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        let now = self.index.get_file(path)?;
        if now.is_none_or(|now| now.version != *version) {
            return Ok(false);
        }
        self.remove_here(path)
    }

    /// [`Self::remove_file`], in the turn of the caller.
    pub(super) fn remove_here(&self, path: &str) -> Result<bool> {
        if self.index.get_file(path)?.is_none() {
            return Ok(false);
        }

        let base = self.base_of_next(path)?;
        let sequence = self.index.next_sequence()?;
        let tombstone = Tombstone {
            version: base.advanced(self.device.device_id(), sequence),
            removed_unix: now_unix(),
            author: self.device.device_id(),
        };

        let said = said_at(
            sequence,
            tombstone.removed_unix,
            Operation::Remove {
                path: path.to_owned(),
                version: tombstone.version.clone(),
            },
        );
        self.index.remove_file_said(path, &tombstone, Some(&said))?;
        self.came_after(path)?;

        Ok(true)
    }

    /// Delete a file this device knows only from the log: no index entry, no
    /// content, and `seen` the newest version it has read.
    ///
    /// The tombstone advances `seen`, so it beats exactly what this device saw.
    /// An edit it did not see is concurrent with it and wins: an unexpected file
    /// costs a second, a lost edit cannot be undone.
    pub(crate) fn remove_unheld(&self, path: &str, seen: &VersionVector) -> Result<bool> {
        logical_path::validate(path)?;

        let _guard = self.turn()?;

        let mut base = self.base_of_next(path)?;
        let sequence = self.index.next_sequence()?;
        base.merge(seen);
        let tombstone = Tombstone {
            version: base.advanced(self.device.device_id(), sequence),
            removed_unix: now_unix(),
            author: self.device.device_id(),
        };

        let said = said_at(
            sequence,
            tombstone.removed_unix,
            Operation::Remove {
                path: path.to_owned(),
                version: tombstone.version.clone(),
            },
        );
        self.index.remove_file_said(path, &tombstone, Some(&said))?;
        self.came_after(path)?;

        Ok(true)
    }

    /// Write `kept` under `path` as this device's newest version, keeping its
    /// date, size and chunks: what a rename writes under the new name. The
    /// content is the same, so it is not an edit, and nothing is read or
    /// chunked again.
    ///
    /// `held` says whether the content is on this device. When it is not, as on
    /// a phone that lists the account without downloading it, nothing enters
    /// the index (as [`Self::remove_unheld`]): the log alone carries the name,
    /// and the listing shows it as not here, which it is not.
    ///
    /// `seen` is the newest version the log shows at `path`, if any: this one
    /// comes after it on every machine, not beside it as a conflict.
    pub(crate) fn place(
        &self,
        path: &str,
        kept: &FileEntry,
        held: bool,
        seen: Option<&crate::VersionVector>,
    ) -> Result<FileEntry> {
        self.place_as(path, kept, held, seen, None)
    }

    /// [`Self::place`], as `writer` when there is one: what several machines
    /// write alike without having heard of each other is then one version.
    pub(super) fn place_as(
        &self,
        path: &str,
        kept: &FileEntry,
        held: bool,
        seen: Option<&crate::VersionVector>,
        writer: Option<DeviceId>,
    ) -> Result<FileEntry> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        let mut base = self.base_of_next(path)?;
        let sequence = self.index.next_sequence()?;
        if let Some(seen) = seen {
            base.merge(seen);
        }
        let (author, at) = match writer {
            Some(writer) => (writer, base.get(&writer).saturating_add(1)),
            None => (self.device.device_id(), sequence),
        };
        let entry = FileEntry {
            version: base.advanced(author, at),
            author,
            ..kept.clone()
        };
        let now = now_unix();
        let said = said_at(
            sequence,
            now,
            Operation::Upsert {
                path: path.to_owned(),
                entry: entry.clone(),
            },
        );
        if held {
            self.index.put_file_said(path, &entry, Some(&said))?;
        } else {
            self.index.push_pending(&said)?;
        }
        self.came_after(path)?;
        if !held && self.index.get_file(path)?.is_some() {
            // The content replaced would go on showing as the file. After the
            // log has the new one, and never in the log as a delete: stopped
            // between the two, no machine loses the name. The tombstone keeps
            // a sibling's old writing of it from coming back.
            let replaced = Tombstone {
                version: base,
                removed_unix: now,
                author: self.device.device_id(),
            };
            self.index.remove_file(path, &replaced)?;
        }
        Ok(entry)
    }

    /// Make `kept`, an earlier version of `path` whose chunks are all here, the
    /// newest, dated `modified_unix`: what bringing a version back writes. Its version
    /// advances both what this device holds and `seen`, the newest the log
    /// shows, so it replaces the current version on every machine rather than
    /// standing beside it as a conflict.
    pub(crate) fn bring_back(
        &self,
        path: &str,
        kept: &FileEntry,
        seen: &crate::VersionVector,
        modified_unix: u64,
    ) -> Result<FileEntry> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        let mut base = self.base_of_next(path)?;
        let sequence = self.index.next_sequence()?;
        base.merge(seen);
        let entry = FileEntry {
            version: base.advanced(self.device.device_id(), sequence),
            author: self.device.device_id(),
            modified_unix,
            ..kept.clone()
        };
        let said = said_at(
            sequence,
            now_unix(),
            Operation::Upsert {
                path: path.to_owned(),
                entry: entry.clone(),
            },
        );
        self.index.put_file_said(path, &entry, Some(&said))?;
        self.came_after(path)?;
        Ok(entry)
    }

    /// Stop holding the content of `path` on this device, without deleting it
    /// from the account.
    ///
    /// # Why a budget needs this to be a budget
    ///
    /// Refusing to download more is only half of a limit. A device that fills
    /// its allowance and can never let anything go is a ratchet: from that
    /// moment the file edited this morning never arrives, because the one from
    /// six years ago is still sitting there. Measured on the trial device --
    /// told to keep 200 KiB, holding 907 KiB of blobs after a single explicit
    /// fetch, with nothing in the system able to bring it back down.
    ///
    /// # The refusal is the important part
    ///
    /// This is the one operation in the store that destroys data if it is
    /// wrong, so it will not act on a memory. Every chunk that would actually
    /// be deleted -- a chunk another kept file still references is not deleted
    /// and does not need to qualify -- must clear two bars at once:
    ///
    /// * [`SAFE_TO_RELEASE`](crate::holders::SAFE_TO_RELEASE) holders whose
    ///   **machine** has been heard from within
    ///   [`CONFIRMED_FOR`](crate::holders::CONFIRMED_FOR), and
    /// * at least one holder whose record **for this chunk** was refreshed
    ///   inside the same window.
    ///
    /// The second bar is the one that was missing, and its absence was not
    /// theoretical: a per-machine rule cannot tell a peer that still has your
    /// data from one that emptied its disk and stayed online. A record from a
    /// machine nobody has seen in a fortnight is not a copy; a record nobody has
    /// re-confirmed about *this chunk* is not much better. One copy left
    /// standing is not a floor but the last one. If any chunk fails, nothing at
    /// all is released and the caller is told which chunk stopped it and what
    /// the evidence was.
    ///
    /// # What the rest of the system then sees
    ///
    /// The file leaves the index, so `stat` and `list` no longer report it, and
    /// [`catalogue`](mod@crate::catalogue) lists it as [`Presence::Absent`] because
    /// the log in the vault still describes it. `itsanas get` fetches it back on
    /// demand. If this device mirrors a real directory, the folder layer's next
    /// pass sees content in the ledger and none in the store and removes the
    /// file from disk -- which is the intended meaning of "this device keeps
    /// two gigabytes", and is safe precisely because of the refusal above.
    ///
    /// # The clock is an argument
    ///
    /// Like [`Store::coverage`], because the answer depends on it and a test
    /// that cannot move it cannot reach the case that matters: a holder
    /// recorded and then silent for a fortnight. Recording an acknowledgement
    /// *is* contact -- `record_holders` stamps `DEVICE_SEEN` -- so the stale
    /// case is unreachable at the current time by construction.
    ///
    /// # Errors
    ///
    /// If the index or the blob store cannot be read or written.
    ///
    /// [`Presence::Absent`]: crate::catalogue::Presence::Absent
    pub fn release(&self, path: &str, now: u64) -> Result<Release> {
        logical_path::validate(path)?;

        let _guard = self.writing()?;

        let Some(entry) = self.index.get_file(path)? else {
            return Ok(Release::NotHere);
        };

        // A chunk another file still references survives this release, so it is
        // not the release that would lose it and it does not have to qualify.
        for address in &self.going_with(&entry.chunks)? {
            // `proved`, not `live`. A live holder is one that has been heard
            // from; a proved one has answered a storage challenge. Anybody can
            // be heard from -- `Request::Hosted` takes a claim from any device
            // that completes a handshake, and a device that only ever dials in
            // is never audited, so its claim would have stayed unexamined for
            // ever. Releasing is the one operation that reduces the number of
            // copies on purpose, so it is the one that must not run on a claim.
            let evidence = self.index.holder_evidence(address, now)?;
            if !crate::holders::enough(&evidence) {
                return Ok(Release::NotSafeYet {
                    chunk: *address,
                    evidence,
                });
            }
        }

        // Proved, and named by no log another machine could have: lost with
        // this disk all the same.
        if let Some(chunk) = entry.chunks.first()
            && self.unsealed_paths()?.contains(path)
        {
            return Ok(Release::NotSafeYet {
                chunk: *chunk,
                evidence: self.index.holder_evidence(chunk, now)?,
            });
        }

        let dropped = self.index.release_file(path)?;
        // After the release, not before: a replay that read this count in
        // between saw the file still here, and would mark it as applied.
        self.releases.fetch_add(1, Ordering::Release);
        let mut report = ReleaseReport::default();
        for address in &dropped {
            if let Some(size) = self.blobs.size_of(address)?
                && self.blobs.remove(address)?
            {
                report.chunks += 1;
                report.bytes = report.bytes.saturating_add(size);
            }
            // `release_chunk`, not `forget_chunk`: the file is still in the
            // account and the copies elsewhere are what made this safe. Erasing
            // the ledger would leave this device unable to say how replicated
            // its own account is -- and unable ever to release that file again
            // after fetching it back, because the record of the second holder
            // would be gone.
            self.index.release_chunk(address)?;
        }

        Ok(Release::Gone(report))
    }

    /// The store's write lock. It is not reentrant: what holds it calls
    /// nothing that takes it.
    pub(super) fn writing(&self) -> Result<MutexGuard<'_, ()>> {
        self.write_lock.lock().map_err(|_| {
            StoreError::Corrupt("the store write lock was poisoned by a panic".to_owned())
        })
    }

    /// [`Self::writing`], for what this device says in its own log: refused
    /// when another disk writes under the same identity.
    pub(super) fn turn(&self) -> Result<MutexGuard<'_, ()>> {
        self.refuse_if_twin()?;
        self.writing()
    }

    /// Put `operation` in this device's log, for the next flush to seal.
    pub(super) fn announce(
        &self,
        sequence: u64,
        recorded_unix: u64,
        operation: Operation,
    ) -> Result<()> {
        self.index
            .push_pending(&said_at(sequence, recorded_unix, operation))
    }

    /// The version currently stamped on `path`, live or deleted; an empty one
    /// when this device has neither.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn version_at(&self, path: &str) -> Result<VersionVector> {
        if let Some(entry) = self.index.get_file(path)? {
            return Ok(entry.version);
        }
        if let Some(tombstone) = self.index.get_tombstone(path)? {
            return Ok(tombstone.version);
        }
        Ok(VersionVector::new())
    }

    /// This device's identity, as it appears in version vectors.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        self.device.device_id()
    }

    /// This device's word for what it holds for another account.
    #[must_use]
    pub fn sign_held(&self, held: itsanas_crypto::held::Held) -> itsanas_crypto::held::SaidHeld {
        held.sign(&self.device)
    }

    /// The tombstone at `path`, if it was deleted.
    pub fn tombstone(&self, path: &str) -> Result<Option<Tombstone>> {
        logical_path::validate(path)?;
        self.index.get_tombstone(path)
    }

    /// What this device last saw on disk at `path`.
    pub fn local_state(&self, path: &str) -> Result<Option<LocalState>> {
        self.index.get_local_state(path)
    }

    /// Record what this device just wrote to, or read from, disk.
    pub fn set_local_state(&self, path: &str, state: &LocalState) -> Result<()> {
        self.index.set_local_state(path, state)
    }

    /// Forget a path's disk state, after removing it from disk.
    pub fn clear_local_state(&self, path: &str) -> Result<()> {
        self.index.clear_local_state(path)
    }

    /// Forget what was on disk, all of it: the folder is another one now. What
    /// differs in it is then kept beside, and nothing missing is a delete.
    pub fn forget_local_states(&self) -> Result<()> {
        self.index.clear_local_states()
    }

    /// Every path this device believes it has on disk.
    pub fn local_states(&self) -> Result<Vec<(String, LocalState)>> {
        self.index.local_states()
    }

    /// Install entries that arrived from a peer, without logging them again:
    /// all of them, or none when a path of theirs is no longer at the version
    /// the decision was made on ([`Self::version_at`]), and then false.
    ///
    /// Chunks take minutes to fetch, and the drive and the page write
    /// meanwhile: put over a file saved since, an entry decided before it
    /// replaced the save, with no conflict copy, on every machine.
    ///
    /// The peer's own segment already announces this operation; re-logging it
    /// would attribute another device's write to this one and make the two
    /// devices' histories disagree about who did what.
    ///
    /// Conflict resolution is the sync engine's job — by the time this is
    /// called, the decision has been made.
    ///
    /// # Errors
    ///
    /// When a path is not valid or the index cannot be written.
    pub fn adopt(&self, entries: &[(&str, &VersionVector, &FileEntry)]) -> Result<bool> {
        let _guard = self.writing()?;
        for (path, seen, _) in entries {
            logical_path::validate(path)?;
            if self.version_at(path)? != **seen {
                return Ok(false);
            }
        }
        for (path, _, entry) in entries {
            self.index.put_file(path, entry)?;
        }
        Ok(true)
    }

    /// [`Self::adopt`] for a tombstone.
    ///
    /// # Errors
    ///
    /// As [`Self::adopt`].
    pub fn adopt_tombstone(
        &self,
        path: &str,
        seen: &VersionVector,
        tombstone: &Tombstone,
    ) -> Result<bool> {
        logical_path::validate(path)?;
        let _guard = self.writing()?;
        if self.version_at(path)? != *seen {
            return Ok(false);
        }
        self.index.remove_file(path, tombstone)?;
        Ok(true)
    }
}

/// What this device's log says at `sequence`.
pub(super) const fn said_at(sequence: u64, recorded_unix: u64, operation: Operation) -> LogEntry {
    LogEntry {
        sequence,
        recorded_unix,
        operation,
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    use crate::Store;

    /// Second audit, 2026-12-26: a file was put in the index, then named in the
    /// log, in two goes. Cut in between by the power or a full disk, it showed
    /// here as any other, no other machine ever heard of it, and the next pass
    /// of the folder found nothing to do. Sabotage: the index alone, then the
    /// log.
    #[test]
    fn red_team_a_file_the_log_does_not_name_is_not_here_either() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([8; 32]));
        let store = Store::open(dir.path(), user, device).expect("store");
        let kept = store.write_file("kept.txt", b"first").expect("write");
        store.index.break_the_log_for_testing();

        assert!(store.write_file("new.txt", b"new").is_err());
        assert!(store.write_file("kept.txt", b"second").is_err());
        assert!(store.remove_file("kept.txt").is_err());
        assert!(store.republish("again.txt", &kept).is_err());
        assert!(store.place("moved.txt", &kept, true, None).is_err());
        let seen = crate::VersionVector::new();
        assert!(store.bring_back("back.txt", &kept, &seen, 1).is_err());
        assert!(store.remove_unheld("gone.txt", &kept.version).is_err());

        let listed = store.entries().expect("entries");
        assert_eq!(listed, [("kept.txt".to_owned(), kept)]);
        assert_eq!(store.tombstone("gone.txt").expect("read"), None);
    }
}
