//! A file of another account on its way here: its pieces, put down as they
//! come, sealed under this account's key, so a cut costs the piece under way
//! and not the file.

use std::io::Read;
use std::path::{Path, PathBuf};

use itsanas_crypto::ChunkId;
use itsanas_store::Store;
use itsanas_store::sharing::ShareId;

use crate::{NodeError, Result};

/// The directory in the home, one inside for each share.
const DIR: &str = "shared-parts";

/// What comes before the sealed bytes of a piece: the chunk after it, how many
/// there are, and the address it was sealed under.
const HEAD: usize = 4 + 4 + 32;

/// The pieces of one file.
pub(super) struct Parts<'a> {
    store: &'a Store,
    dir: PathBuf,
    /// The chunk the next piece starts at.
    pub next: u32,
    /// How many there are, once a piece said it.
    pub of: Option<u32>,
    pub bytes: u64,
}

fn share_dir(home: &Path, share: ShareId) -> PathBuf {
    home.join(DIR).join(share.to_string())
}

/// Let go of what is left of the files of `share`.
pub(super) fn forget(home: &Path, share: ShareId) {
    let dir = share_dir(home, share);
    if dir.exists() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Let go of the pieces of every share `stands` does not hold for.
pub(super) fn forget_all_but(home: &Path, stands: impl Fn(ShareId) -> bool) {
    let Ok(dirs) = std::fs::read_dir(home.join(DIR)) else {
        return;
    };
    for dir in dirs.flatten() {
        let id = dir.file_name().to_str().and_then(|name| name.parse().ok());
        if !id.is_some_and(&stands) {
            let _ = std::fs::remove_dir_all(dir.path());
        }
    }
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> NodeError + '_ {
    move |source| NodeError::Io {
        path: path.to_owned(),
        source,
    }
}

impl<'a> Parts<'a> {
    /// Those of `content` that came already.
    pub fn open(store: &'a Store, home: &Path, share: ShareId, content: &[u8; 32]) -> Result<Self> {
        let name = blake3::Hash::from_bytes(*content).to_hex();
        let dir = share_dir(home, share).join(name.as_str());
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
        let mut parts = Self {
            store,
            dir,
            next: 0,
            of: None,
            bytes: 0,
        };
        while let Some((bytes, next, of)) = parts.read(parts.next)? {
            if next <= parts.next {
                break;
            }
            parts.bytes += bytes.len() as u64;
            (parts.next, parts.of) = (next, Some(of));
        }
        Ok(parts)
    }

    /// Whether all of it is here.
    pub fn whole(&self) -> bool {
        self.of.is_some_and(|of| self.next >= of)
    }

    /// Put down the piece that starts at [`Self::next`].
    pub fn put(&mut self, bytes: &[u8], next: u32, of: u32) -> Result<()> {
        let (address, sealed) = self.store.seal_piece(bytes)?;
        let mut whole = Vec::with_capacity(HEAD + sealed.len());
        whole.extend_from_slice(&next.to_le_bytes());
        whole.extend_from_slice(&of.to_le_bytes());
        whole.extend_from_slice(address.as_bytes());
        whole.extend_from_slice(&sealed);
        crate::files::replace_quick(&self.dir.join(self.next.to_string()), whole)?;
        self.bytes += bytes.len() as u64;
        (self.next, self.of) = (next, Some(of));
        Ok(())
    }

    /// The piece that starts at `at`; `None` when it is not here, or is
    /// damaged and comes again.
    fn read(&self, at: u32) -> Result<Option<(Vec<u8>, u32, u32)>> {
        let path = self.dir.join(at.to_string());
        let whole = match std::fs::read(&path) {
            Ok(whole) => whole,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io(&path)(error)),
        };
        let number = |from: usize| {
            let four = whole.get(from..from + 4)?;
            Some(u32::from_le_bytes(four.try_into().ok()?))
        };
        let (Some(next), Some(of), Some(address), Some(sealed)) =
            (number(0), number(4), whole.get(8..HEAD), whole.get(HEAD..))
        else {
            return Ok(None);
        };
        let Ok(address) = <[u8; 32]>::try_from(address) else {
            return Ok(None);
        };
        let opened = self.store.open_piece(&ChunkId::from_bytes(address), sealed);
        Ok(opened.ok().map(|bytes| (bytes, next, of)))
    }

    /// Let go of them.
    pub fn done(self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    /// The file, one piece in memory at a time.
    pub fn reader(&self) -> impl Read + '_ {
        let of = self.of.unwrap_or(0);
        Pieces::new(move |at| {
            if at >= of {
                return Ok(None);
            }
            let piece = self.read(at).map_err(std::io::Error::other)?;
            let (bytes, next, _) = piece.ok_or(std::io::ErrorKind::UnexpectedEof)?;
            Ok(Some((bytes, next)))
        })
    }
}

/// Reads pieces one after the other: `more` gives the one that starts at a
/// chunk, and the chunk after it.
pub(super) struct Pieces<F> {
    more: F,
    next: u32,
    bytes: std::io::Cursor<Vec<u8>>,
}

impl<F: FnMut(u32) -> std::io::Result<Option<(Vec<u8>, u32)>>> Pieces<F> {
    pub const fn new(more: F) -> Self {
        Self {
            more,
            next: 0,
            bytes: std::io::Cursor::new(Vec::new()),
        }
    }
}

impl<F: FnMut(u32) -> std::io::Result<Option<(Vec<u8>, u32)>>> Read for Pieces<F> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let read = self.bytes.read(into)?;
            if read > 0 || into.is_empty() {
                return Ok(read);
            }
            match (self.more)(self.next)? {
                Some((bytes, next)) if next > self.next => {
                    self.next = next;
                    self.bytes = std::io::Cursor::new(bytes);
                }
                _ => return Ok(0),
            }
        }
    }
}
