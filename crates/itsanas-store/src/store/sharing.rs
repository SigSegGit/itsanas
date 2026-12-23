//! Writing what another account has in a folder shared with it
//! ([`crate::sharing`]).

use super::Store;
use crate::{
    error::{Result, StoreError},
    index::now_unix,
    oplog::{FileEntry, Operation},
    path as logical_path,
    sharing::Shown,
    version::VersionVector,
};

impl Store {
    pub(crate) const fn shared(&self) -> &crate::catalogue::past::Kept {
        &self.shared
    }

    /// Write `reader` at `path` as `theirs`, over `seen`, the newest version
    /// the logs show there. False when what is here is newer than `seen`.
    ///
    /// The version is theirs as it is when it has seen all this account's
    /// have, and `whole` says none of it was left out: two machines of this
    /// account that take two versions of one file, one after the other, then
    /// agree on which came last, where versions of their own would read as two
    /// edits made apart. Otherwise it is one more of this device.
    pub(crate) fn take_shared<R: std::io::Read>(
        &self,
        path: &str,
        seen: &VersionVector,
        theirs: &Shown,
        whole: bool,
        reader: R,
    ) -> Result<bool> {
        logical_path::validate(path)?;
        let _guard = self.turn()?;
        if !seen.dominates(&self.version_at(path)?) {
            return Ok(false);
        }
        let cut = self.cut(path, reader)?;
        if cut.content_hash != theirs.content_hash || cut.size != theirs.size {
            self.uncut(&cut);
            return Err(StoreError::Corrupt(format!(
                "{path}: what the other account sent is not the file it said"
            )));
        }
        let mut base = self.base_of_next(path)?;
        base.merge(seen);
        let sequence = self.index.next_sequence()?;
        let as_theirs = whole && theirs.version.dominates(&base) && theirs.version != base;
        let mut version = base;
        version.merge(&theirs.version);
        let (version, author) = if as_theirs {
            (version, theirs.author)
        } else {
            let me = self.device.device_id();
            (version.advanced(me, sequence), me)
        };
        let entry = FileEntry {
            size: cut.size,
            modified_unix: theirs.modified_unix,
            content_hash: cut.content_hash,
            chunks: cut.chunks,
            version,
            author,
        };
        self.index.put_file(path, &entry)?;
        self.announce(
            sequence,
            now_unix(),
            Operation::Upsert {
                path: path.to_owned(),
                entry,
            },
        )?;
        self.came_after(path)?;
        Ok(true)
    }

    /// `bytes` sealed for this machine alone, to be put down in the home until
    /// the whole of a file is here.
    ///
    /// # Errors
    ///
    /// If they cannot be sealed.
    pub fn seal_piece(&self, bytes: &[u8]) -> Result<(itsanas_crypto::ChunkId, Vec<u8>)> {
        Ok(self.user.seal_chunk(bytes)?)
    }

    /// What [`Self::seal_piece`] sealed.
    ///
    /// # Errors
    ///
    /// If they are not those bytes.
    pub fn open_piece(&self, address: &itsanas_crypto::ChunkId, sealed: &[u8]) -> Result<Vec<u8>> {
        Ok(self.user.open_chunk(address, sealed)?)
    }

    /// The bytes of the chunks of the file at `path` from the `from`th on, up
    /// to `most` and at least one, when the file here is `content`: the bytes,
    /// the chunk to go on from and how many there are. `None` when it is not
    /// that content, or not here.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn read_piece(
        &self,
        path: &str,
        content: &[u8; 32],
        from: u32,
        most: usize,
    ) -> Result<Option<(Vec<u8>, u32, u32)>> {
        let Some(entry) = self.stat(path)?.filter(|had| had.content_hash == *content) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        let mut next = from;
        for address in entry.chunks.iter().skip(from as usize) {
            let Some(sealed) = self.blobs.get(address)? else {
                return Ok(None);
            };
            let chunk = self.user.open_chunk(address, &sealed)?;
            if !bytes.is_empty() && bytes.len() + chunk.len() > most {
                break;
            }
            bytes.extend_from_slice(&chunk);
            next += 1;
        }
        let of = u32::try_from(entry.chunks.len()).unwrap_or(u32::MAX);
        Ok(Some((bytes, next, of)))
    }
}
