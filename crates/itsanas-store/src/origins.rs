//! What is not the owner's own: media a messaging application received,
//! screenshots and downloads, told apart from the camera's by the path
//! alone and shown with their size (PHONE-LIBRARY.md, part B, "What is not
//! hers"). Nothing is removed or left out here; the totals let a person
//! decide what to keep backed up.

use crate::catalogue::Known;

/// Where a file came from, when it was not taken by its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Received through a messaging application (WhatsApp, Telegram, Signal).
    Forwarded,
    /// A screenshot or a screen recording.
    Screenshot,
    /// Saved from a browser or another application's download.
    Download,
}

impl Origin {
    /// Every variant, in the order they are shown.
    pub const ALL: [Self; 3] = [Self::Forwarded, Self::Screenshot, Self::Download];

    /// Its name in `/api/duplicates` and `itsanas duplicates --json`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Forwarded => "forwarded",
            Self::Screenshot => "screenshots",
            Self::Download => "downloads",
        }
    }
}

/// How many files of one [`Origin`], and their bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OriginTotal {
    /// Where they came from.
    pub origin: Origin,
    /// How many files.
    pub files: u64,
    /// Their size together.
    pub bytes: u64,
}

const MESSAGING: [&str; 3] = ["whatsapp", "telegram", "signal"];
const SCREENSHOTS: [&str; 2] = ["screenshots", "screenrecorder"];
const DOWNLOADS: [&str; 2] = ["download", "downloads"];

/// Where `path` came from, read from its folders and its name, case ignored;
/// `None` for anything else, the camera's included.
#[must_use]
pub fn origin(path: &str) -> Option<Origin> {
    let lower = path.to_lowercase();
    let mut parts = lower.split(['/', '\\']).filter(|part| !part.is_empty());
    let name = parts.next_back()?;
    let folders: Vec<&str> = parts.collect();
    let has = |names: &[&str]| {
        folders.iter().any(|folder| {
            names.iter().any(|wanted| {
                folder == wanted || folder.split(' ').next() == Some(*wanted)
            })
        })
    };
    if has(&MESSAGING) {
        Some(Origin::Forwarded)
    } else if has(&SCREENSHOTS) || name.starts_with("screenshot") {
        Some(Origin::Screenshot)
    } else if has(&DOWNLOADS) {
        Some(Origin::Download)
    } else {
        None
    }
}

/// The account's files that are not its owner's own, one total per
/// [`Origin`] that has any, in [`Origin::ALL`]'s order.
#[must_use]
pub fn not_taken(files: &[Known]) -> Vec<OriginTotal> {
    Origin::ALL
        .into_iter()
        .filter_map(|wanted| {
            let (files, bytes) = files
                .iter()
                .filter(|file| origin(&file.path) == Some(wanted))
                .fold((0, 0), |(count, bytes), file| (count + 1, bytes + file.size));
            (files > 0).then_some(OriginTotal {
                origin: wanted,
                files,
                bytes,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Origin, OriginTotal, not_taken, origin};
    use crate::catalogue::{Known, Presence};

    fn file(path: &str, size: u64) -> Known {
        Known {
            path: path.to_owned(),
            size,
            modified_unix: 1,
            presence: Presence::Local,
            content_hash: [1; 32],
        }
    }

    /// Sabotage: drop the `MESSAGING` row, or match the camera's folder.
    #[test]
    fn messaging_screenshots_and_downloads_are_told_from_the_camera_by_their_path() {
        let cases = [
            ("WhatsApp/Media/WhatsApp Images/IMG-1.jpg", Some(Origin::Forwarded)),
            ("Android/media/org.telegram.messenger/Telegram/Telegram Images/1.jpg", Some(Origin::Forwarded)),
            ("Pictures/Signal/signal-2026.jpg", Some(Origin::Forwarded)),
            ("DCIM/Screenshots/Screenshot_20261208.png", Some(Origin::Screenshot)),
            ("Pictures/Screenshot 2026-12-08.png", Some(Origin::Screenshot)),
            ("Download/report.pdf", Some(Origin::Download)),
            ("Users/camille/Downloads/setup.exe", Some(Origin::Download)),
            ("DCIM/Camera/IMG_20261208.jpg", None),
            ("Documents/whatsapp-export-notes.txt", None),
        ];
        for (path, want) in cases {
            assert_eq!(origin(path), want, "{path}");
        }
    }

    #[test]
    fn the_totals_count_each_origin_and_leave_out_the_owners_own() {
        let files = [
            file("WhatsApp/Media/a.jpg", 100),
            file("WhatsApp/Media/b.mp4", 900),
            file("Download/c.pdf", 50),
            file("DCIM/Camera/d.jpg", 4_000),
        ];
        assert_eq!(
            not_taken(&files),
            [
                OriginTotal {
                    origin: Origin::Forwarded,
                    files: 2,
                    bytes: 1_000
                },
                OriginTotal {
                    origin: Origin::Download,
                    files: 1,
                    bytes: 50
                },
            ]
        );
    }
}
