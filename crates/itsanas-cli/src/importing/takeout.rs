//! What Google Photos gives back (Takeout): each photo beside a small file
//! that says when it was taken, whether it is a favourite or in the trash, and
//! each album a folder. The date of the photo itself is that of the archive.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use itsanas_store::gallery;
use serde_json::Value;

use super::found::{Entry, From, Shelf};

/// What the small files are called after the photo, cut short when the whole
/// name would be longer than Google allows.
const BESIDE: &str = ".supplemental-metadata";
/// The fewest letters of a name left by that cut.
const CUT: usize = 40;
/// The largest of them read.
const LARGEST: u64 = 1024 * 1024;
/// The folders that are a year and not an album, in the languages of most.
const YEARS: [&str; 9] = [
    "Photos from ",
    "Photos de ",
    "Photos of ",
    "Fotos von ",
    "Fotos aus ",
    "Fotos de ",
    "Fotos del ",
    "Foto del ",
    "Foto's uit ",
];

/// What is said of one photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Beside {
    pub(super) taken: u64,
    pub(super) favourite: bool,
    pub(super) trashed: bool,
}

/// The number between brackets of a name, then the name.
pub(super) type Key = (u32, String);

/// One folder of the archive.
#[derive(Debug, Default)]
pub(super) struct Folder {
    /// The album it is, unless it is a year.
    pub(super) album: Option<String>,
    pub(super) said: BTreeMap<Key, Beside>,
    /// The small files of Google in it, of no use once read. Another `.json`
    /// is somebody's file.
    read: BTreeSet<String>,
}

/// The folders of an archive.
#[derive(Debug)]
pub(super) struct Takeout(pub(super) BTreeMap<PathBuf, Folder>);

/// What Google writes of an album beside its name.
const OF_AN_ALBUM: [&str; 10] = [
    "title",
    "description",
    "access",
    "date",
    "location",
    "geoData",
    "enrichments",
    "sharedAlbumComments",
    "media",
    "status",
];

fn may_be_beside(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("json"))
}

/// `IMG(2).jpg` is `IMG.jpg` and 2; what has no number is 0. `ends`: the
/// number is the last thing of the name, as in `IMG.jpg(2)`.
fn numbered(name: &str, ends: bool) -> Key {
    let dot = if ends { None } else { name.rfind('.') };
    let (stem, ending) = name.split_at(dot.unwrap_or(name.len()));
    let number = stem
        .strip_suffix(')')
        .and_then(|stem| stem.rsplit_once('('))
        .and_then(|(stem, number)| Some((number.parse().ok()?, stem)));
    match number {
        Some((number, stem)) => (number, format!("{stem}{ending}")),
        None => (0, name.to_owned()),
    }
}

/// The name of the album `said` speaks of, when Google wrote it.
fn album(said: &Value) -> Option<&str> {
    let known = |key: &String| OF_AN_ALBUM.contains(&key.as_str());
    said.as_object()?.keys().all(known).then_some(())?;
    said["title"].as_str()
}

impl Folder {
    /// Whether `name` is one of the small files, read already.
    pub(super) fn is_read(&self, name: &str) -> bool {
        self.read.contains(name)
    }

    /// What is said of the photo called `name`.
    pub(super) fn of(&self, name: &str) -> Option<&Beside> {
        let (number, plain) = numbered(name, false);
        self.named(number, &plain)
            .or_else(|| {
                // Edited there: the photo it was made from says when.
                let (stem, ending) = plain.rsplit_once('.')?;
                let (made_from, _) = stem.rsplit_once('-')?;
                self.named(number, &format!("{made_from}.{ending}"))
            })
            .or_else(|| {
                // The film of a photo that moves has the photo's name; another
                // photo of that name is another photo.
                if gallery::kind(&plain) != Some(gallery::Kind::Film) {
                    return None;
                }
                let (stem, _) = plain.rsplit_once('.')?;
                let photo = format!("{stem}.");
                let ((of, said), beside) = self.said.range((number, photo.clone())..).next()?;
                (*of == number && said.starts_with(&photo)).then_some(beside)
            })
    }

    fn named(&self, number: u32, name: &str) -> Option<&Beside> {
        let whole = self
            .said
            .range((number, name.to_owned())..)
            .take_while(|((of, said), _)| *of == number && said.starts_with(name))
            .find(|((_, said), _)| BESIDE.starts_with(&said[name.len()..]));
        if let Some((_, beside)) = whole {
            return Some(beside);
        }
        (CUT..name.len())
            .rev()
            .filter(|at| name.is_char_boundary(*at))
            .find_map(|at| self.said.get(&(number, name[..at].to_owned())))
    }
}

impl Takeout {
    /// What the files `found` say, when Google Photos wrote some of them;
    /// `before` has what other parts of the same export said of a folder.
    pub(super) fn read(
        found: &BTreeMap<PathBuf, Vec<Entry>>,
        shelf: &mut Shelf,
        before: impl Fn(&Path) -> BTreeMap<Key, Beside>,
    ) -> Option<Self> {
        let mut folders: BTreeMap<PathBuf, Folder> = BTreeMap::new();
        for (dir, files) in found {
            let mut folder = Folder {
                said: before(dir),
                ..Folder::default()
            };
            let mut title = None;
            for file in files {
                let name = &file.name;
                if !may_be_beside(name) {
                    continue;
                }
                let Some(said) = read(file, shelf) else {
                    continue;
                };
                if let Some(beside) = beside(&said) {
                    let name = &name[..name.len() - ".json".len()];
                    folder.said.insert(numbered(name, true), beside);
                } else if let Some(name) = album(&said) {
                    title = Some(name.trim().to_owned());
                } else {
                    continue;
                }
                folder.read.insert(name.clone());
            }
            if folder.said.is_empty() && title.is_none() {
                continue;
            }
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            folder.album = title
                .filter(|title| !title.is_empty())
                .or_else(|| Some(name.clone().into_owned()))
                .filter(|title| !is_year(title) && !is_year(&name));
            folders.insert(dir.clone(), folder);
        }
        // A part may hold photos alone; in an archive, a folder that is a year
        // tells it from another's.
        let years = found.iter().filter(|(dir, files)| {
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            is_year(&name) && files.iter().any(|file| matches!(file.from, From::Zip(..)))
        });
        let years: Vec<&Path> = years.filter_map(|(dir, _)| dir.parent()).collect();
        if years.is_empty() && folders.values().all(|folder| folder.said.is_empty()) {
            return None;
        }
        // An album cut over two archives may have come without its small
        // files: it is beside those that have them, and holds photos alone.
        let places: BTreeSet<&Path> = folders
            .iter()
            .filter(|(_, folder)| !folder.said.is_empty())
            .filter_map(|(dir, _)| dir.parent())
            .chain(years)
            .collect();
        let shots = |files: &[Entry]| files.iter().all(|file| gallery::kind(&file.name).is_some());
        let alone: Vec<PathBuf> = found
            .iter()
            .filter(|(dir, _)| dir.parent().is_some_and(|dir| places.contains(dir)))
            .filter(|(dir, files)| !folders.contains_key(*dir) && shots(files))
            .map(|(dir, _)| dir.clone())
            .collect();
        for dir in alone {
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            let album = (!is_year(&name)).then(|| name.into_owned());
            folders.insert(
                dir,
                Folder {
                    album,
                    ..Folder::default()
                },
            );
        }
        Some(Self(folders))
    }

    pub(super) fn folder(&self, dir: &Path) -> Option<&Folder> {
        self.0.get(dir)
    }
}

fn is_year(name: &str) -> bool {
    YEARS.iter().any(|start| {
        name.strip_prefix(start)
            .is_some_and(|year| year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn read(file: &Entry, shelf: &mut Shelf) -> Option<Value> {
    // Past it whatever the archive says of its size.
    let mut text = Vec::new();
    let file = shelf.open(&file.from).ok()?;
    file.take(LARGEST).read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

fn beside(said: &Value) -> Option<Beside> {
    let taken = said["photoTakenTime"]["timestamp"].as_str()?;
    Some(Beside {
        // Before 1970, the store has no date for it: the first it has.
        taken: taken.parse::<i64>().ok()?.max(1).unsigned_abs(),
        favourite: said["favorited"] == true,
        trashed: said["trashed"] == true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names Google gives, of 2019 to today: with a number, cut short,
    /// edited, and the film of a photo that moves.
    #[test]
    fn a_photo_finds_the_file_that_speaks_of_it() {
        let mut folder = Folder::default();
        let long = "Screenshot_20190812-101112_A very long application name.jpg";
        for (at, name) in [
            "IMG_1.jpg",
            "IMG_1.jpg(1)",
            "IMG_2.jpg.supplemental-metadata",
            "IMG_2.jpg.supplemental-metadata(1)",
            "IMG_20190812_101112_a_name_of.jpg.suppl",
            &long[..46],
            "IMG_4.HEIC.supplemental-meta",
            "IMG_10.jpg",
        ]
        .iter()
        .enumerate()
        {
            let beside = Beside {
                taken: at as u64 + 1,
                favourite: false,
                trashed: false,
            };
            folder.said.insert(numbered(name, true), beside);
        }
        let at = |name: &str| folder.of(name).map(|beside| beside.taken);
        assert_eq!(at("IMG_1.jpg"), Some(1));
        assert_eq!(at("IMG_1(1).jpg"), Some(2));
        assert_eq!(at("IMG_2.jpg"), Some(3));
        assert_eq!(at("IMG_2(1).jpg"), Some(4));
        assert_eq!(at("IMG_1-edited.jpg"), Some(1));
        assert_eq!(at("IMG_2-modifié(1).jpg"), Some(4));
        assert_eq!(at("IMG_20190812_101112_a_name_of.jpg"), Some(5));
        assert_eq!(at(long), Some(6));
        assert_eq!(at("IMG_4.MP4"), Some(7), "the film of a photo that moves");
        assert_eq!(at("IMG_4.png"), None, "another photo of the same name");
        assert_eq!(at("IMG_3.jpg"), None);
        assert_eq!(at("IMG.jpg"), None);
    }

    #[test]
    fn a_year_is_no_album() {
        assert!(is_year("Photos from 2019") && is_year("Photos de 2019"));
        assert!(!is_year("Photos de Lisbonne") && !is_year("Corsica 2019"));
    }
}
