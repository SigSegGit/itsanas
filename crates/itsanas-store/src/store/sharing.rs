//! Writing what another account has in a folder shared with it
//! ([`crate::sharing`]).

use itsanas_crypto::{ChunkId, DeviceId, UserId};

use super::Store;
use crate::{
    error::{Result, StoreError},
    index::now_unix,
    oplog::{FileEntry, Operation},
    path as logical_path,
    sharing::Shown,
    version::VersionVector,
};

/// Who wrote a version that comes after both accounts' in this one, or a
/// conflict of its own settled for the other: no device, and the same on every
/// machine that does it.
fn writer(owner: UserId, content: &[u8; 32]) -> DeviceId {
    let mut hasher = blake3::Hasher::new_derive_key("itsanas v1 shared folder writer");
    hasher.update(owner.as_bytes());
    hasher.update(content);
    DeviceId::from_bytes(*hasher.finalize().as_bytes())
}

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
    /// edits made apart. Otherwise it comes after both, the same on every
    /// machine that takes it over the same ones ([`writer`]).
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
        let as_theirs = whole
            && theirs.version.get(&theirs.author) > 0
            && theirs.version.dominates(&base)
            && theirs.version != base;
        let mut version = base;
        version.merge(&theirs.version);
        let mut author = theirs.author;
        if !as_theirs {
            author = writer(self.owner(), &cut.content_hash);
            version.observe(author, version.get(&author).saturating_add(1));
        }
        let entry = FileEntry {
            size: cut.size,
            modified_unix: theirs.modified_unix,
            content_hash: cut.content_hash,
            chunks: cut.chunks,
            version,
            author,
        };
        let operation = Operation::Upsert {
            path: path.to_owned(),
            entry: entry.clone(),
        };
        let said = super::write::said_at(sequence, now_unix(), operation);
        self.index.put_file_said(path, &entry, Some(&said))?;
        self.came_after(path)?;
        Ok(true)
    }

    /// Delete the files at `paths`, if `unmoved` once nothing else can write.
    pub(crate) fn remove_while(
        &self,
        paths: &[&String],
        unmoved: impl Fn() -> Result<bool>,
    ) -> Result<bool> {
        let _guard = self.turn()?;
        if !unmoved()? {
            return Ok(false);
        }
        for path in paths {
            self.remove_here(path)?;
        }
        Ok(true)
    }

    /// Name `kept`, a file of this account, `path` too, as any other machine of
    /// the account that settles the same conflict does.
    pub(crate) fn place_beside(
        &self,
        path: &str,
        kept: &FileEntry,
        held: bool,
        seen: Option<&VersionVector>,
    ) -> Result<()> {
        let writer = writer(self.owner(), &kept.content_hash);
        self.place_as(path, kept, held, seen, Some(writer))?;
        Ok(())
    }

    /// `bytes` sealed for this machine alone, to be put down in the home until
    /// the whole of a file is here.
    ///
    /// # Errors
    ///
    /// If they cannot be sealed.
    pub fn seal_piece(&self, bytes: &[u8]) -> Result<(ChunkId, Vec<u8>)> {
        Ok(self.user.seal_chunk(bytes)?)
    }

    /// What [`Self::seal_piece`] sealed.
    ///
    /// # Errors
    ///
    /// If they are not those bytes.
    pub fn open_piece(&self, address: &ChunkId, sealed: &[u8]) -> Result<Vec<u8>> {
        Ok(self.user.open_chunk(address, sealed)?)
    }

    /// The bytes of the `at`th chunk of the file at `path`, when the file here
    /// is `content`. `None` when it is not, or that chunk is not here.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn read_piece(&self, path: &str, content: &[u8; 32], at: u32) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.stat(path)?.filter(|had| had.content_hash == *content) else {
            return Ok(None);
        };
        let Some(address) = entry.chunks.get(at as usize) else {
            return Ok(None);
        };
        let Some(sealed) = self.blobs.get(address)? else {
            return Ok(None);
        };
        Ok(Some(self.user.open_chunk(address, &sealed)?))
    }
}
