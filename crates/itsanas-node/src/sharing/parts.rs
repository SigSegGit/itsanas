//! A file of another account on its way here: its pieces, put down as they
//! come, sealed under this account's key, so a cut costs the piece under way
//! and not the file.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use itsanas_crypto::ChunkId;
use itsanas_store::Store;
use itsanas_store::sharing::ShareId;

use crate::{NodeError, Result};

/// The directory in the home, one inside for each share.
const DIR: &str = "shared-parts";

/// What comes before the sealed bytes of a piece: the address it was sealed
/// under.
const HEAD: usize = 32;

/// How long the pieces of a file no machine gives any more are kept: the one
/// that has the rest of it may be off for days.
const KEPT_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// The pieces of one file, a chunk of the other account's each.
pub(super) struct Parts<'a> {
    store: &'a Store,
    dir: PathBuf,
    /// The first that is not here.
    pub next: u32,
    /// How many there are.
    pub of: u32,
    pub bytes: u64,
}

fn share_dir(home: &Path, share: ShareId) -> PathBuf {
    home.join(DIR).join(share.to_string())
}

fn file_dir(home: &Path, share: ShareId, content: &[u8; 32], of: u32) -> PathBuf {
    let name = blake3::Hash::from_bytes(*content).to_hex();
    share_dir(home, share).join(format!("{name}-{of}"))
}

/// Let go of the pieces of one file of `share`.
pub(super) fn forget(home: &Path, share: ShareId, content: &[u8; 32], of: u32) {
    let _ = std::fs::remove_dir_all(file_dir(home, share, content, of));
    // Only when it holds nothing more.
    let _ = std::fs::remove_dir(share_dir(home, share));
}

/// Let go of the pieces of the files of `share` that are `held` whole, and of
/// those nothing was added to for long.
pub(super) fn tidy(home: &Path, share: ShareId, held: impl Fn(&[u8; 32]) -> bool) {
    let of_share = share_dir(home, share);
    let Ok(dirs) = std::fs::read_dir(&of_share) else {
        return;
    };
    for dir in dirs.flatten() {
        let name = dir.file_name();
        let content = (name.to_str())
            .and_then(|name| name.split('-').next())
            .and_then(|name| blake3::Hash::from_hex(name).ok());
        let old = (dir.metadata().and_then(|about| about.modified()))
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT_FOR));
        if old || content.is_none_or(|content| held(content.as_bytes())) {
            let _ = std::fs::remove_dir_all(dir.path());
        }
    }
    let _ = std::fs::remove_dir(of_share);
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
    /// Those of `content`, cut in `of`, that came already.
    pub fn open(
        store: &'a Store,
        home: &Path,
        share: ShareId,
        content: &[u8; 32],
        of: u32,
    ) -> Result<Self> {
        let mut parts = Self {
            store,
            dir: file_dir(home, share, content, of),
            next: 0,
            of,
            bytes: 0,
        };
        while parts.next < of
            && let Some(bytes) = parts.read(parts.next)?
        {
            parts.bytes += bytes.len() as u64;
            parts.next += 1;
        }
        Ok(parts)
    }

    /// Whether all of it is here.
    pub const fn whole(&self) -> bool {
        self.next >= self.of
    }

    /// Put down the piece at [`Self::next`].
    pub fn put(&mut self, bytes: &[u8]) -> Result<()> {
        let (address, sealed) = self.store.seal_piece(bytes)?;
        let whole = [address.as_bytes(), sealed.as_slice()].concat();
        if self.next == 0 {
            std::fs::create_dir_all(&self.dir).map_err(io(&self.dir))?;
        }
        crate::files::replace_quick(&self.dir.join(self.next.to_string()), whole)?;
        self.bytes += bytes.len() as u64;
        self.next += 1;
        Ok(())
    }

    /// The piece at `at`; `None` when it is not here, or is damaged and comes
    /// again.
    fn read(&self, at: u32) -> Result<Option<Vec<u8>>> {
        let path = self.dir.join(at.to_string());
        let whole = match std::fs::read(&path) {
            Ok(whole) => whole,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io(&path)(error)),
        };
        let Some((address, sealed)) = whole.split_first_chunk::<HEAD>() else {
            return Ok(None);
        };
        let address = ChunkId::from_bytes(*address);
        Ok(self.store.open_piece(&address, sealed).ok())
    }

    /// The file, one piece in memory at a time.
    pub fn reader(&self) -> impl Read + '_ {
        Pieces::new(self.of, move |at| {
            let piece = self.read(at).map_err(std::io::Error::other)?;
            piece.ok_or_else(|| std::io::ErrorKind::UnexpectedEof.into())
        })
    }
}

/// Reads `of` pieces one after the other, each given by `piece`.
pub(super) struct Pieces<F> {
    piece: F,
    next: u32,
    of: u32,
    bytes: std::io::Cursor<Vec<u8>>,
}

impl<F: FnMut(u32) -> std::io::Result<Vec<u8>>> Pieces<F> {
    pub const fn new(of: u32, piece: F) -> Self {
        Self {
            piece,
            next: 0,
            of,
            bytes: std::io::Cursor::new(Vec::new()),
        }
    }
}

impl<F: FnMut(u32) -> std::io::Result<Vec<u8>>> Read for Pieces<F> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let read = self.bytes.read(into)?;
            if read > 0 || into.is_empty() || self.next == self.of {
                return Ok(read);
            }
            self.bytes = std::io::Cursor::new((self.piece)(self.next)?);
            self.next += 1;
        }
    }
}
