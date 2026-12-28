//! What a folder to import holds: its files, and those inside the `.zip` files
//! Google gives, read where they are. Nobody has room for fifty gigabytes
//! twice, and the parts of one archive only make sense together: an album in
//! one of them may have its dates in another.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Error, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use itsanas_store::gallery;
use zip::ZipArchive;

use super::{DEEPEST, MOST, holds_keys, refuse};
use crate::failure::Failure;

/// The folder at the top of every archive Google gives, in any language.
const TOP: &str = "Takeout/";
/// Where Linux and macOS keep what kind of file an entry is: a link leads out.
const KIND: u32 = 0o170_000;
const PLAIN: u32 = 0o100_000;

/// Where the bytes of a file are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum From {
    File(PathBuf),
    /// The archive, and the place in it.
    Zip(Arc<PathBuf>, usize),
}

/// One file found.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) size: u64,
    pub(super) made: Option<u64>,
    pub(super) from: From,
}

/// The files, by the folder they are in; those of an archive as if it had been
/// unpacked beside itself ([`Self::exports`]).
#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) folders: BTreeMap<PathBuf, Vec<Entry>>,
    pub(super) left_out: usize,
    /// How many things of the folder lie beside the archives read, unread.
    pub(super) beside: usize,
    /// Each export of Google read in archives, as if unpacked in a folder of its
    /// own: two of them have the same names for other photos.
    pub(super) exports: BTreeSet<PathBuf>,
    /// The parts of them whose number is passed over.
    pub(super) missing: Vec<String>,
    /// What could not be read, and why: a card about to be wiped has it still.
    pub(super) unread: Vec<String>,
    count: usize,
}

/// The archive open now: a list of tens of thousands of names is not read
/// again for each of them.
#[derive(Default)]
pub(super) struct Shelf(Option<(Arc<PathBuf>, Archive)>);

type Archive = ZipArchive<BufReader<File>>;

impl Shelf {
    pub(super) fn open<'a>(&'a mut self, from: &From) -> std::io::Result<Box<dyn Read + 'a>> {
        let (path, at) = match from {
            From::File(path) => return Ok(Box::new(File::open(path)?)),
            From::Zip(path, at) => (path, *at),
        };
        if self.0.as_ref().is_none_or(|(open, _)| open != path) {
            self.0 = Some((Arc::clone(path), read(path)?));
        }
        let (_, archive) = self.0.as_mut().ok_or_else(|| Error::other("closed"))?;
        Ok(Box::new(archive.by_index(at).map_err(Error::other)?))
    }
}

fn read(path: &Path) -> std::io::Result<Archive> {
    ZipArchive::new(BufReader::new(File::open(path)?)).map_err(Error::other)
}

/// `takeout-20260101T000000Z-1-002.zip` is one part of what comes before the
/// last number.
fn set(name: &str) -> Option<&str> {
    part(name).map(|(set, _)| set)
}

/// The same, with that number. ` (1)` is what a browser adds to a name that
/// was there already.
fn part(name: &str) -> Option<(&str, Option<usize>)> {
    let (stem, ending) = name.rsplit_once('.')?;
    if !ending.eq_ignore_ascii_case("zip") {
        return None;
    }
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let again = stem
        .strip_suffix(')')
        .and_then(|stem| stem.rsplit_once('('));
    let stem = match again {
        Some((stem, again)) if digits(again) => stem.trim_end(),
        _ => stem,
    };
    Some(match stem.rsplit_once('-') {
        Some((set, part)) if digits(part) => (set, part.parse().ok()),
        _ => (stem, None),
    })
}

/// The export of Google the archive `name` is a part of, when it has the name
/// Google gave it: one named otherwise may be a part of any.
fn export(name: &str) -> &str {
    set(name).filter(|_| is_google_s(name)).unwrap_or_default()
}

fn is_google_s(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("takeout-")
}

/// The parts whose number is passed over among `names`. That the last ones are
/// there is not known.
fn missing(names: &[String]) -> Vec<String> {
    let mut parts: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for name in names.iter().filter(|name| is_google_s(name)) {
        if let Some((set, Some(at))) = part(name).filter(|(_, at)| at.is_some_and(|at| at < 1_000))
        {
            parts.entry(set).or_default().insert(at);
        }
    }
    let of = |(set, there): (&str, BTreeSet<usize>)| {
        let last = there.last().copied().unwrap_or(0);
        let gone = (1..last).filter(move |at| !there.contains(at));
        gone.map(move |at| format!("{set}-{at:03}.zip"))
            .collect::<Vec<_>>()
    };
    parts.into_iter().flat_map(of).collect()
}

/// The archives of Google in `folder`: those of the same export as `chosen`,
/// or all of them. A part of an export that does not open refuses the whole:
/// skipped, its photos would be missed by nobody until the others were gone.
fn archives(folder: &Path, chosen: Option<&Path>) -> Result<Vec<(PathBuf, Archive)>, Failure> {
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let wanted = chosen.map(name);
    let wanted = wanted.as_deref().and_then(set);
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            let name = name(path);
            set(&name).is_some_and(|of| wanted.is_none_or(|wanted| wanted == of))
        })
        .collect();
    candidates.sort();
    let (mut found, mut broken) = (Vec::new(), Vec::new());
    for path in candidates {
        match read(&path) {
            Ok(archive) => {
                let mut names = archive.file_names();
                if names.any(|name| name.is_ok_and(|name| name.starts_with(TOP))) {
                    drop(names);
                    found.push((path, archive));
                }
            }
            Err(_) => broken.push(path),
        }
    }
    let exports: BTreeSet<String> = found
        .iter()
        .filter_map(|(path, _)| set(&name(path)).map(str::to_owned))
        .collect();
    let part = broken.into_iter().find(|path| {
        let name = name(path);
        chosen == Some(path)
            || is_google_s(&name)
            || set(&name).is_some_and(|of| exports.contains(of))
    });
    match part {
        Some(path) => Err(refuse(format!(
            "{} is damaged, or not all of it is there: download it again.",
            name(&path)
        ))),
        None => Ok(found),
    }
}

impl Found {
    /// Every file under `folder`; or, where archives of Google lie, what is in
    /// them and nothing of what is beside them: people download them among
    /// everything else. `chosen` is one of the archives.
    pub(super) fn read(folder: &Path, chosen: Option<&Path>) -> Result<Self, Failure> {
        let mut found = Self::default();
        let archives = archives(folder, chosen)?;
        if archives.is_empty() {
            if let Some(chosen) = chosen {
                return Err(refuse(format!(
                    "{} is not an archive of Google Photos: choose a folder.",
                    chosen.display()
                )));
            }
            found.walk(folder)?;
        } else if chosen.is_none() {
            let shown =
                |entry: &std::fs::DirEntry| !is_kept_out(&entry.file_name().to_string_lossy());
            let there = std::fs::read_dir(folder).into_iter().flatten().flatten();
            found.beside = there.filter(shown).count().saturating_sub(archives.len());
        }
        let mut names = Vec::new();
        for (path, archive) in archives {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let root = folder.join(export(&name));
            names.push(name.into_owned());
            found.unpacked(&root, &Arc::new(path), archive)?;
            found.exports.insert(root);
        }
        found.missing = missing(&names);
        for files in found.folders.values_mut() {
            files.sort_by(|one, other| one.name.cmp(&other.name));
        }
        Ok(found)
    }

    fn put(&mut self, folder: PathBuf, entry: Entry) -> Result<(), Failure> {
        self.count += 1;
        if self.count > MOST {
            return Err(refuse(format!(
                "There are more than {MOST} files there: import one folder of it at a time."
            )));
        }
        self.folders.entry(folder).or_default().push(entry);
        Ok(())
    }

    fn miss(&mut self, what: &Path, why: impl std::fmt::Display) {
        self.unread.push(format!("{}: {why}", what.display()));
    }

    fn walk(&mut self, folder: &Path) -> Result<(), Failure> {
        let mut to_read = vec![(folder.to_owned(), 0)];
        while let Some((at, depth)) = to_read.pop() {
            let entries = match std::fs::read_dir(&at) {
                Ok(entries) => entries,
                Err(error) if depth == 0 => {
                    return Err(refuse(format!(
                        "{} could not be read: {error}",
                        at.display()
                    )));
                }
                Err(error) => {
                    self.miss(&at, error);
                    continue;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    // The rest of the list is not known.
                    Err(error) => {
                        self.miss(&at, error);
                        break;
                    }
                };
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                // A link may lead out of what was chosen, or round and round.
                let kind = match entry.file_type() {
                    Ok(kind) => kind,
                    Err(error) => {
                        self.miss(&path, error);
                        continue;
                    }
                };
                if is_kept_out(&name) {
                    self.left_out += usize::from(kind.is_file());
                } else if kind.is_dir() && depth < DEEPEST && !holds_keys(&path) {
                    to_read.push((path, depth + 1));
                } else if kind.is_dir() && depth >= DEEPEST {
                    self.miss(&path, "too deep");
                } else if kind.is_file() {
                    let about = match entry.metadata() {
                        Ok(about) => about,
                        Err(error) => {
                            self.miss(&path, error);
                            continue;
                        }
                    };
                    let made = about
                        .modified()
                        .ok()
                        .and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|made| made.as_secs());
                    let entry = Entry {
                        name,
                        size: about.len(),
                        made,
                        from: From::File(path),
                    };
                    self.put(at.clone(), entry)?;
                } else {
                    self.left_out += 1;
                }
            }
        }
        Ok(())
    }

    /// The files of one archive.
    fn unpacked(
        &mut self,
        beside: &Path,
        path: &Arc<PathBuf>,
        mut archive: Archive,
    ) -> Result<(), Failure> {
        for at in 0..archive.len() {
            // What is in it is described without being unpacked.
            let file = match archive.by_index_raw(at) {
                Ok(file) => file,
                Err(error) => {
                    self.miss(path, error);
                    continue;
                }
            };
            if file.is_dir() {
                continue;
            }
            let plain = file
                .unix_mode()
                .is_none_or(|mode| matches!(mode & KIND, 0 | PLAIN));
            // A name that leads out of the archive is no name.
            let inside = file.enclosed_name().filter(|name| {
                let parts = name.components();
                let named = |part: Component<'_>| {
                    matches!(part, Component::Normal(part) if !is_kept_out(&part.to_string_lossy()))
                };
                plain && name.components().count() <= DEEPEST && parts.into_iter().all(named)
            });
            let Some(inside) = inside else {
                self.left_out += 1;
                continue;
            };
            let made = file.last_modified().and_then(|at| {
                let (month, day) = (i64::from(at.month()), i64::from(at.day()));
                let days = gallery::day_of(i64::from(at.year()), month, day)?;
                u64::try_from(days * 86_400 + i64::from(at.hour()) * 3600).ok()
            });
            let name = inside.file_name().unwrap_or_default().to_string_lossy();
            let entry = Entry {
                name: name.into_owned(),
                size: file.size(),
                made,
                from: From::Zip(Arc::clone(path), at),
            };
            drop(file);
            let folder = beside.join(inside.parent().unwrap_or(Path::new("")));
            self.put(folder, entry)?;
        }
        Ok(())
    }
}

/// Hidden, or what a machine keeps for itself.
fn is_kept_out(name: &str) -> bool {
    name.starts_with('.') || itsanas_folder::scan::is_ignored(name)
}
