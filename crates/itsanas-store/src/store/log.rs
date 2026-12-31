//! The log and the chunks it names: sealing pending entries into segments,
//! opening one, the chunks missing or lost on this disk, accepting a chunk,
//! and how far behind this device is on other devices' chains.

use itsanas_crypto::{ChunkId, DeviceId, ObjectId, SealContext, open_random, seal_random};

use super::Store;
use crate::{
    error::{Result, StoreError},
    index::now_unix,
    oplog::{LogEntry, SegmentBody, SegmentEnvelope},
};

/// Most bytes of entries one segment is filled with: half a frame, so a page
/// of segments still carries more than one.
pub const SEGMENT_FILL: usize = 4 << 20;

/// `entries` in order, in runs of at most [`SEGMENT_FILL`] bytes; an entry
/// larger than that has a run to itself.
fn filled(entries: Vec<LogEntry>) -> Result<Vec<Vec<LogEntry>>> {
    let mut runs = vec![Vec::new()];
    let mut bytes = 0;
    for entry in entries {
        let size = postcard::experimental::serialized_size(&entry)?;
        let current = runs.last_mut().expect("never empty");
        if !current.is_empty() && bytes + size > SEGMENT_FILL {
            runs.push(vec![entry]);
            bytes = size;
        } else {
            current.push(entry);
            bytes += size;
        }
    }
    Ok(runs)
}

impl Store {
    // ------------------------------------------------------------------- log

    /// Seal every pending entry, into one signed segment or, when they are
    /// more than one can carry ([`SEGMENT_FILL`]), as many as it takes.
    ///
    /// A segment travels in one frame of 8 MiB. Sealed whole, a first folder of
    /// some sixteen gigabytes made one no machine could be sent, and since a
    /// chain has no holes, nothing this device did afterwards left it either.
    ///
    /// Returns the last segment made, `None` when there is nothing to seal, or
    /// nothing may be yet ([`Self::hold_log`]).
    pub fn flush_segment(&self) -> Result<Option<SegmentEnvelope>> {
        // Read and appended in one turn: two flushes holding the same entries
        // would seal them twice, and no machine takes such a chain again.
        let _guard = self.turn()?;
        let pending = self.index.pending_entries()?;
        if pending.is_empty() || self.must_wait(&pending)? {
            return Ok(None);
        }
        self.note_counted(&pending)?;

        let mut previous = self.index.head_segment()?;
        let mut last = None;
        for entries in filled(pending)? {
            let envelope = self.sealed(previous, entries)?;
            self.index.append_segment(&envelope)?;
            previous = Some(envelope.segment_id);
            last = Some(envelope);
        }
        Ok(last)
    }

    /// Everything pending in one segment, whatever its size: what a flush did
    /// before [`SEGMENT_FILL`], kept for the tests of what it left behind.
    #[doc(hidden)]
    pub fn flush_unsplit(&self) -> Result<SegmentEnvelope> {
        let envelope = self.sealed(self.index.head_segment()?, self.index.pending_entries()?)?;
        self.index.append_segment(&envelope)?;
        Ok(envelope)
    }

    /// `bytes`, that are in no log, sealed so that this account alone reads them,
    /// on any of its machines, and as `purpose` only.
    pub(crate) fn seal_apart(&self, purpose: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        let root = self.user.oplog_root();
        Ok(seal_random(root, &self.apart(purpose), bytes)?)
    }

    /// What [`Self::seal_apart`] sealed.
    pub(crate) fn open_apart(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>> {
        let root = self.user.oplog_root();
        Ok(open_random(root, &self.apart(purpose), sealed)?)
    }

    fn apart<'a>(&self, purpose: &'a str) -> SealContext<'a> {
        SealContext {
            purpose,
            owner: self.owner(),
            address: &[],
        }
    }

    fn sealed(
        &self,
        previous: Option<ObjectId>,
        entries: Vec<LogEntry>,
    ) -> Result<SegmentEnvelope> {
        SegmentEnvelope::create(
            self.user.oplog_root(),
            self.user.user_id(),
            &self.device,
            previous,
            entries,
        )
    }

    /// Seal again, in parts of at most [`SEGMENT_FILL`], the segment at
    /// `position` when its body is over `limit`: one made whole before a flush
    /// was split, which no machine could be sent. Those after it are sealed
    /// again behind it, one for one, so the chain never gets shorter than the
    /// length this device has already signed. Whoever holds the chain up to
    /// `position` is served the new end.
    ///
    /// Nothing is done when that segment fits, as after another session did
    /// this, nor when one entry alone is over `limit`.
    ///
    /// # Errors
    ///
    /// If the chain cannot be read or written.
    pub fn reseal_from(&self, position: u64, limit: usize) -> Result<()> {
        let _guard = self.turn()?;
        let chain = self.index.segments()?;
        let at = usize::try_from(position).unwrap_or(usize::MAX);
        let Some((whole, rest)) = chain.get(at..).and_then(<[SegmentEnvelope]>::split_first) else {
            return Ok(());
        };
        if whole.sealed_body.len() <= limit {
            return Ok(());
        }
        let mut new = vec![];
        let mut previous = whole.previous;
        let parts = filled(self.open_segment(whole)?.entries)?;
        let rest = rest.iter().map(|envelope| self.open_segment(envelope));
        for entries in parts
            .into_iter()
            .map(Ok)
            .chain(rest.map(|body| body.map(|body| body.entries)))
        {
            let envelope = self.sealed(previous, entries?)?;
            previous = Some(envelope.segment_id);
            new.push(envelope);
        }
        if new[0].sealed_body.len() > limit {
            return Ok(());
        }
        self.index.replace_segments(position, &chain[at..], &new)
    }

    /// Whether this device sealed `segment` again and dropped it from its
    /// chain ([`Self::reseal_from`]). A machine restored from a backup may
    /// still hold it: that is no twin.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn sealed_again(&self, segment: &ObjectId) -> Result<bool> {
        self.index.sealed_again(segment)
    }

    /// The first segment of this device's chain, if it has one.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn first_segment(&self) -> Result<Option<SegmentEnvelope>> {
        self.index.first_segment()
    }

    /// This device's whole segment chain, oldest first.
    pub fn segments(&self) -> Result<Vec<SegmentEnvelope>> {
        self.index.segments()
    }

    /// This device's whole log to be read here: its chain, how long that is, and
    /// what waits to be sealed ([`Self::hold_log`]) behind it as one segment more.
    /// That one is in no chain, and must never leave this machine: another one
    /// sealed in its place would fork the log.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn log_to_read(&self) -> Result<(Vec<SegmentEnvelope>, usize)> {
        let _guard = self.writing()?;
        let mut log = self.index.segments()?;
        let length = log.len();
        let pending = self.index.pending_entries()?;
        if !pending.is_empty() {
            log.push(self.sealed(self.index.head_segment()?, pending)?);
        }
        Ok((log, length))
    }

    /// A page of this device's chain, as [`crate::Vault::segments_page`]: read
    /// whole for each page, a log of 20,000 segments cost its reader eighty
    /// times 168 MB here.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn segments_page(
        &self,
        after: Option<ObjectId>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<SegmentEnvelope>> {
        self.index.segments_page(after, limit, max_bytes)
    }

    /// [`Self::segments`], one in memory at a time.
    ///
    /// # Errors
    ///
    /// If the index cannot be read, or what `visit` answers.
    pub fn each_segment(&self, visit: impl FnMut(SegmentEnvelope) -> Result<()>) -> Result<()> {
        self.index.each_segment(visit)
    }

    /// Verify and open a segment belonging to this store's owner.
    ///
    /// Segments from a user's *other* devices open with the same key: the log
    /// root is derived from the master secret, which every device of that user
    /// holds. That is the whole reason a device can catch up on work done
    /// elsewhere.
    pub fn open_segment(&self, envelope: &SegmentEnvelope) -> Result<SegmentBody> {
        if envelope.owner != self.owner() {
            return Err(StoreError::Corrupt(format!(
                "segment {} belongs to {}, not to this store's owner {}",
                envelope.segment_id.short(),
                envelope.owner.short(),
                self.owner().short()
            )));
        }
        let mut body = envelope.open(self.user.oplog_root())?;
        // A version nothing can come after would end the file for good.
        body.entries
            .retain_mut(|entry| entry.operation.fit() && entry.operation.version().can_grow());
        Ok(body)
    }

    /// Chunks this node's own files need and whose bytes are not on this disk.
    ///
    /// # Why this is not what `doctor` does
    ///
    /// [`Self::verify_integrity`] answers the same question exhaustively and is
    /// a command somebody runs. This is for a daemon, so it is bounded: it
    /// examines at most `scan` live chunks, starting wherever `cursor` lands
    /// and wrapping. At a terabyte, stat-ing fourteen million blobs every round
    /// costs far more than the loss it is looking for, and a scan that is too
    /// expensive to run is a scan nobody runs.
    ///
    /// Successive rounds with fresh cursors cover the store. What that buys is
    /// eventual detection rather than immediate — which is the right shape,
    /// because the thing it detects is a disk quietly losing a file, and a disk
    /// quietly losing a file is not an emergency until you need the file.
    pub fn missing_locally(&self, cursor: &ChunkId, scan: usize) -> Result<Vec<ChunkId>> {
        // What is here may have been recorded as lost and then restored by a
        // filesystem repair or a backup underneath us; clearing it stops
        // repair asking peers for ever about something that came back on its
        // own. Settled in one transaction, and in none when nothing changed:
        // this runs every round, and it used to commit once per chunk it
        // looked at -- four of the eleven commits of an idle round, each
        // some twenty kilobytes on a copy-on-write engine (ROADMAP, "An idle
        // node's disk writes").
        let (present, found): (Vec<ChunkId>, Vec<ChunkId>) = self
            .index
            .live_chunks_from(cursor, scan)?
            .into_iter()
            .partition(|address| self.blobs.contains(address));
        self.index.settle_losses(&present, &found, now_unix())?;
        Ok(found)
    }

    /// Check up to `limit` live chunks against the disk, after `after`, and
    /// return how many were missing and where the next call should start
    /// (`None`: the pass reached the end, start again from the top; a slice
    /// that ends exactly on the last chunk still returns a cursor, and the next
    /// call finds nothing after it and returns `None`).
    ///
    /// The same test as [`Self::missing_locally`], recorded in the same loss
    /// queue, but walked in order from a cursor the caller keeps rather than
    /// drawn at random: the daemon has to cover every chunk once per
    /// `REFRESH_AFTER`, because since §8 4c a peer of this account believes
    /// this node's summary ([`Self::held_summary`]) without asking, and a
    /// random draw at a terabyte would take weeks to land on a given chunk.
    ///
    /// # Errors
    ///
    /// If the index cannot be read or written.
    pub fn check_disk(
        &self,
        after: Option<&ChunkId>,
        limit: usize,
    ) -> Result<(usize, Option<ChunkId>)> {
        let limit = limit.min(crate::vault::MAX_CHECK_BATCH);
        let (page, next) = self.index.live_chunks_page(after, limit)?;
        let (present, missing): (Vec<ChunkId>, Vec<ChunkId>) = page
            .into_iter()
            .partition(|address| self.blobs.contains(address));
        // One transaction for the slice: thousands of rows a round, on an SD
        // card, are not thousands of commits.
        self.index.settle_losses(&present, &missing, now_unix())?;
        Ok((missing.len(), next))
    }

    /// Chunks already known to be missing from this disk, worst problem first.
    ///
    /// Written by whoever found them — `doctor` in one exhaustive pass, the
    /// daemon's sampling scan a slice at a time — and drained by repair. A human
    /// running `doctor` because a file would not open is the fastest detector
    /// this system has, and until these shared a queue their answer had nowhere
    /// to go.
    pub fn known_losses_from(&self, cursor: &ChunkId, limit: usize) -> Result<Vec<ChunkId>> {
        self.index.known_losses_from(cursor, limit)
    }

    /// How many chunks this node is known to be missing.
    pub fn loss_count(&self) -> Result<u64> {
        self.index.loss_count()
    }

    /// Store a sealed chunk that came from a peer, if it is genuine.
    ///
    /// # The rule, and why there is only one method
    ///
    /// **Nothing may make [`Self::has_chunk`] true without proof.** It reads
    /// like belt and braces and it is not: a blob on disk under an address is
    /// how every other part of this system decides it does not need to go
    /// looking. Write noise under a missing chunk's address and the repair scan
    /// stops searching, no other peer is ever asked, the loss queue clears the
    /// entry `doctor` put there, and a file that was **recoverable** becomes
    /// permanently unreadable. A host cannot read what it stores, so that is
    /// its one route to destroying data: answer a request with rubbish.
    ///
    /// This existed as two methods with two different answers. `restore_chunk`
    /// verified, with the argument above written out above it. `put_sealed_chunk`
    /// did not, and argued that authentication could wait because "a chunk that
    /// fails to open is caught by `read_file`, the only place it could do harm"
    /// — which was already untrue when it was written, and stayed untrue
    /// through the commit that spelled out why. The unverified one was on the
    /// **ordinary** path: every chunk pulled from every peer, every round.
    ///
    /// So there is one method. The cost is decrypting each chunk as it arrives
    /// rather than when it is first read, which is work this node was going to
    /// do anyway, moved earlier.
    ///
    /// Returns whether the chunk was accepted.
    ///
    /// Several at once are taken by [`Arriving`](super::Arriving), which waits
    /// for the disk once.
    pub fn accept_chunk(&self, address: &ChunkId, sealed: &[u8]) -> Result<bool> {
        let mut alone = super::Arriving::new(self);
        let taken = alone.take(*address, sealed.to_vec())?;
        alone.finish()?;
        Ok(taken)
    }

    /// Whether `sealed` is the chunk `address` names, and one this account
    /// could have made.
    #[must_use]
    pub fn is_the_chunk(&self, address: &ChunkId, sealed: &[u8]) -> bool {
        // Length first, because it is free and decryption is not. The chunker
        // never emits more than its maximum, so anything larger is bogus by
        // construction — and the wire allows eight megabytes a frame, so a
        // peer answering every request at that size would have this node
        // decrypting a quarter of a gigabyte a round for a result known in
        // advance. On a Raspberry Pi that is seconds, every round, for free.
        if sealed.len() > self.chunker.max_size() + itsanas_crypto::seal::DETERMINISTIC_OVERHEAD {
            return false;
        }
        self.user
            .open_chunk(address, sealed)
            .is_ok_and(|plaintext| self.user.chunk_id(&plaintext) == *address)
    }

    /// Whether this store already holds the sealed bytes for `address`.
    #[must_use]
    pub fn has_chunk(&self, address: &ChunkId) -> bool {
        self.blobs.contains(address)
    }

    /// Have `done` told which of `chunks` this store keeps for a file: whole,
    /// looked at now, and nothing takes them away before it returns.
    ///
    /// # Errors
    ///
    /// When the index cannot be read, or `done` fails.
    pub fn with_those_kept(
        &self,
        chunks: &[ChunkId],
        done: impl FnOnce(&[ChunkId]) -> Result<()>,
    ) -> Result<()> {
        let _writing = self.writing()?;
        let mut kept = Vec::new();
        for chunk in chunks.iter().filter(|chunk| self.has_chunk(chunk)) {
            let live = self.index.live_chunk_near(chunk)? == Some(*chunk);
            if live
                && !self.is_letting_go(chunk)
                && let Ok(Some(sealed)) = self.blobs.get(chunk)
                && self.is_the_chunk(chunk, &sealed)
            {
                kept.push(*chunk);
            }
        }
        done(&kept)
    }

    /// The most recent segment this device wrote, if any.
    pub fn head_segment(&self) -> Result<Option<ObjectId>> {
        self.index.head_segment()
    }

    /// How many segments this device's chain holds.
    pub fn chain_length(&self) -> Result<u64> {
        self.index.chain_length()
    }

    /// Record that `device` signed a chain at least `length` segments long
    /// (its presence's `head`). Only grows.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_known_head(&self, device: &DeviceId, length: u64) -> Result<()> {
        self.index.note_known_head(device, length)
    }

    /// The account's devices whose chain this vault holds less of than they
    /// signed, with what is held and what they said, and those whose long log is
    /// still on its way ([`Self::still_reading`]): a host served only the
    /// start of the chain, or the rest has not reached any host this machine
    /// met yet. Never this device.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn behind(&self, vault: &crate::Vault) -> Result<Vec<(DeviceId, u64, u64)>> {
        let held = self.held_lengths(vault)?;
        let mine = self.device_id();
        let mut behind: Vec<_> = self
            .index
            .known_heads()?
            .into_iter()
            .filter(|(device, _)| *device != mine)
            .filter_map(|(device, said)| {
                let have = held.get(&device).copied().unwrap_or(0);
                (have < said).then_some((device, have, said))
            })
            .collect();
        for row in self.still_reading(vault, now_unix())? {
            if !behind.iter().any(|(device, _, _)| *device == row.0) {
                behind.push(row);
            }
        }
        Ok(behind)
    }
}
