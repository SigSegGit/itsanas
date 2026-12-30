//! What a file is by the ending of its name, for a person who asks what takes
//! the space: six kinds, and no content is read.

/// A kind of file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A still picture.
    Photo,
    /// A film.
    Video,
    /// Music, or a recording.
    Sound,
    /// Something to read, write or count in.
    Document,
    /// Files packed in one, a disk image, an installer.
    Archive,
    /// Anything else.
    Other,
}

const ENDINGS: [(Kind, &[&str]); 5] = [
    (
        Kind::Photo,
        &[
            "jpg", "jpeg", "heic", "heif", "avif", "png", "gif", "webp", "bmp", "tif", "tiff",
            "svg", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "psd",
        ],
    ),
    (
        Kind::Video,
        &[
            "mp4", "mov", "m4v", "3gp", "mkv", "avi", "webm", "mts", "m2ts", "mpg", "mpeg", "wmv",
            "flv",
        ],
    ),
    (
        Kind::Sound,
        &[
            "mp3", "m4a", "aac", "opus", "ogg", "flac", "wav", "aiff", "aif", "wma", "amr", "mid",
        ],
    ),
    (
        Kind::Document,
        &[
            "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt",
            "pptx", "odp", "key", "pages", "numbers", "epub", "mobi", "djvu", "html", "tex",
        ],
    ),
    (
        Kind::Archive,
        &[
            "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "iso", "img", "dmg", "vhd",
            "vhdx", "vmdk", "exe", "msi", "apk", "deb", "rpm", "pkg", "jar",
        ],
    ),
];

impl Kind {
    /// Every kind, in the order above.
    pub const ALL: [Self; 6] = [
        Self::Photo,
        Self::Video,
        Self::Sound,
        Self::Document,
        Self::Archive,
        Self::Other,
    ];

    /// The kind of the file at `path`.
    #[must_use]
    pub fn of(path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        let Some((_, ending)) = name.rsplit_once('.') else {
            return Self::Other;
        };
        let ending = ending.to_ascii_lowercase();
        ENDINGS
            .iter()
            .find(|(_, endings)| endings.contains(&ending.as_str()))
            .map_or(Self::Other, |(kind, _)| *kind)
    }

    /// Its name in a list a program reads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photos",
            Self::Video => "videos",
            Self::Sound => "sounds",
            Self::Document => "documents",
            Self::Archive => "archives",
            Self::Other => "others",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ending of the name alone decides, whatever its case, and a folder's
    /// name never does. Every photo, film and recording the duplicates know is
    /// one here too.
    #[test]
    fn a_file_is_of_the_kind_its_name_ends_with() {
        assert_eq!(Kind::of("Trip/IMG_1.JPG"), Kind::Photo);
        assert_eq!(Kind::of("a.b/film.final.mkv"), Kind::Video);
        assert_eq!(Kind::of("taxes 2025.pdf"), Kind::Document);
        assert_eq!(Kind::of("holiday.zip/readme"), Kind::Other);
        assert_eq!(Kind::of(".zip/x"), Kind::Other);
        assert_eq!(Kind::of("no ending"), Kind::Other);
        for ending in crate::duplicates::MEDIA {
            let kind = Kind::of(&format!("a.{ending}"));
            assert!(
                [Kind::Photo, Kind::Video, Kind::Sound].contains(&kind),
                "{ending} is {kind:?}"
            );
        }
    }
}
