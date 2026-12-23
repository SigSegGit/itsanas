//! A part of a file, without the rest: what a phone needs to draw one frame of
//! a film it holds.

use itsanas_crypto::ChunkId;

use super::Store;
use crate::error::{Result, StoreError};

/// Where the chunks of one file begin in it ([`Store::laid_out`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The file's size in bytes.
    pub size: u64,
    chunks: Vec<(u64, ChunkId)>,
}

impl Store {
    /// Where each chunk of `path` begins in the file, for [`Self::read_at`];
    /// `None` unless all of it is here.
    ///
    /// # Errors
    ///
    /// When the store cannot be read.
    pub fn laid_out(&self, path: &str) -> Result<Option<Layout>> {
        let Some(entry) = self.stat(path)? else {
            return Ok(None);
        };
        let mut chunks = Vec::with_capacity(entry.chunks.len());
        let mut at = 0;
        for address in entry.chunks {
            let Some(sealed) = self.blobs.size_of(&address)? else {
                return Ok(None);
            };
            chunks.push((at, address));
            at += sealed.saturating_sub(itsanas_crypto::seal::DETERMINISTIC_OVERHEAD as u64);
        }
        Ok((at == entry.size).then_some(Layout { size: at, chunks }))
    }

    /// At most `most` bytes of a file from `offset` on, opening only the chunks
    /// they are in: a frame of a film without the film. Fewer at its end.
    ///
    /// Each chunk is proved by its own tag. The whole-file hash is not looked
    /// at, so this is for showing, never for writing a file out.
    ///
    /// # Errors
    ///
    /// When a chunk is gone or does not open.
    pub fn read_at(&self, layout: &Layout, offset: u64, most: usize) -> Result<Vec<u8>> {
        let end = layout.size.min(offset.saturating_add(most as u64));
        let mut out = Vec::new();
        let first = layout.chunks.partition_point(|(at, _)| *at <= offset);
        for (at, address) in &layout.chunks[first.saturating_sub(1)..] {
            if *at >= end {
                break;
            }
            let sealed = self
                .blobs
                .get(address)?
                .ok_or_else(|| StoreError::MissingChunk(address.short()))?;
            let chunk = self.user.open_chunk(address, &sealed)?;
            // Within the chunk, so both fit in memory as it does.
            let from = usize::try_from(offset.saturating_sub(*at)).unwrap_or(usize::MAX);
            let to = usize::try_from(end - at).unwrap_or(usize::MAX);
            out.extend_from_slice(chunk.get(from..to.min(chunk.len())).unwrap_or_default());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, UserKeys};

    use super::*;

    /// Sabotage: begin at the chunk after the offset; or never cut the last one.
    #[test]
    fn any_part_of_a_file_is_the_same_bytes_as_in_the_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32]));
        let device = DeviceKeys::generate().expect("device");
        let config = crate::ChunkerConfig::default();
        let store = Store::open_for_testing(dir.path(), user, device, config).expect("store");
        let whole: Vec<u8> = (0_u32..200_000).flat_map(u32::to_le_bytes).collect();
        store.write_file("film.mp4", &whole).expect("write");

        let layout = store.laid_out("film.mp4").expect("read").expect("here");
        assert!(layout.chunks.len() > 2, "one chunk proves nothing");
        assert_eq!(layout.size, whole.len() as u64);
        let second = usize::try_from(layout.chunks[1].0).expect("small");
        for (from, most) in [
            (0, 10),
            (0, whole.len()),
            (second - 3, 7),
            (second, 1),
            (second - 1, whole.len()),
            (whole.len() - 4, 100),
            (whole.len(), 10),
            (whole.len() + 5, 10),
        ] {
            let read = store.read_at(&layout, from as u64, most).expect("read");
            let end = whole.len().min(from + most);
            assert_eq!(
                read,
                whole.get(from..end).unwrap_or_default(),
                "{from}+{most}"
            );
        }
        assert_eq!(store.laid_out("none.mp4").expect("read"), None);
    }
}
