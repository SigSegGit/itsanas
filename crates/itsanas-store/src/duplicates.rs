//! Exact duplicates: the same content at two paths or more of one account (a
//! photo saved by the camera and by a messaging app, an export, a copy),
//! listed with the space removing all but one would free (PHONE-LIBRARY.md,
//! part B). The whole-file hash every entry records is the only test: two
//! files are duplicates when their bytes are, never by name or size alone.
//!
//! Identical chunks are already stored once per account, so removing a
//! duplicate frees the space on the device that holds the original, not on
//! the network: the gain stated is the device's.

use std::collections::BTreeMap;

use crate::catalogue::Known;

/// One content held at several paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    /// The whole-file hash the paths share.
    pub content_hash: [u8; 32],
    /// The size of one copy.
    pub size: u64,
    /// The paths, the one to keep first: the oldest, then by path.
    pub paths: Vec<String>,
}

impl Duplicate {
    /// What removing every path but the first would free on a device that
    /// holds them all.
    #[must_use]
    pub fn freed(&self) -> u64 {
        self.size * (self.paths.len() as u64 - 1)
    }
}

/// Names that end a photo, a film or a recording, and nothing a project is
/// built from: a logo, a texture or a sound (png, gif, webp, wav) is there
/// twice on purpose as often as not.
pub(crate) const MEDIA: [&str; 25] = [
    "jpg", "jpeg", "heic", "heif", "avif", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf",
    "mp4", "mov", "m4v", "3gp", "mkv", "avi", "webm", "mts", "mp3", "m4a", "opus", "flac",
];

/// Whether `path` is a photo, a film or a recording by its name: the files
/// whose exact copies may go all at once. Others are often meant to be there
/// twice (a licence in every project), so their copies go group by group.
#[must_use]
pub fn is_media(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(_, ending)| MEDIA.contains(&ending.to_ascii_lowercase().as_str()))
}

/// The account's exact duplicates, the largest gain first. Empty files are
/// left out: they all share one hash and free nothing.
#[must_use]
pub fn duplicates(files: &[Known]) -> Vec<Duplicate> {
    let mut by_hash: BTreeMap<[u8; 32], Vec<&Known>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.size > 0) {
        by_hash.entry(file.content_hash).or_default().push(file);
    }
    let mut found: Vec<Duplicate> = by_hash
        .into_iter()
        .filter(|(_, same)| same.len() > 1)
        .map(|(content_hash, mut same)| {
            same.sort_by(|a, b| (a.modified_unix, &a.path).cmp(&(b.modified_unix, &b.path)));
            Duplicate {
                content_hash,
                size: same[0].size,
                paths: same.into_iter().map(|file| file.path.clone()).collect(),
            }
        })
        .collect();
    found.sort_by(|a, b| {
        b.freed()
            .cmp(&a.freed())
            .then_with(|| a.paths.cmp(&b.paths))
    });
    found
}

#[cfg(test)]
mod tests {
    use super::{Duplicate, duplicates, is_media};
    use crate::catalogue::{Known, Presence};

    fn file(path: &str, hash: u8, size: u64, modified_unix: u64) -> Known {
        Known {
            path: path.to_owned(),
            size,
            modified_unix,
            presence: Presence::Local,
            content_hash: [hash; 32],
        }
    }

    #[test]
    fn the_same_content_at_two_paths_is_one_duplicate_and_the_oldest_is_kept() {
        let files = [
            file("WhatsApp/IMG-1.jpg", 1, 3_000_000, 200),
            file("DCIM/IMG_1.jpg", 1, 3_000_000, 100),
            file("DCIM/IMG_2.jpg", 2, 3_000_000, 100),
        ];
        assert_eq!(
            duplicates(&files),
            [Duplicate {
                content_hash: [1; 32],
                size: 3_000_000,
                paths: vec!["DCIM/IMG_1.jpg".into(), "WhatsApp/IMG-1.jpg".into()],
            }]
        );
        assert_eq!(duplicates(&files)[0].freed(), 3_000_000);
    }

    #[test]
    fn only_photos_films_and_recordings_go_all_at_once() {
        for media in ["DCIM/IMG_1.JPG", "Camera/a.heic", "b.mp4", "Voice/c.opus"] {
            assert!(is_media(media), "{media}");
        }
        for other in [
            "project/LICENSE",
            "a.jpg/readme",
            "notes.txt",
            "jpg",
            "x.jpg.bak",
        ] {
            assert!(!is_media(other), "{other} would go with the photos");
        }
    }

    #[test]
    fn the_largest_gain_comes_first_and_empty_files_are_no_duplicates() {
        let files = [
            file("a.txt", 1, 10, 1),
            file("b.txt", 1, 10, 1),
            file("c.txt", 1, 10, 1),
            file("film.mp4", 2, 1_000, 1),
            file("film copy.mp4", 2, 1_000, 2),
            file("empty-1", 3, 0, 1),
            file("empty-2", 3, 0, 1),
        ];
        let found = duplicates(&files);
        assert_eq!(found.len(), 2, "empty files free nothing: {found:?}");
        assert_eq!(found[0].paths, ["film.mp4", "film copy.mp4"]);
        assert_eq!(found[1].freed(), 20, "three copies free two");
    }
}
