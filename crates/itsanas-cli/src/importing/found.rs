//! What a folder to import holds: its files, and those inside the `.zip` files
//! Google gives, read where they are. Nobody has room for fifty gigabytes
//! twice, and the parts of one archive only make sense together: an album in
//! one of them may have its dates in another.

use std::collections::BTreeMap;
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
/// unpacked beside itself.
#[derive(Debug, Default)]
pub(super) struct Found {
    pub(super) folders: BTreeMap<PathBuf, Vec<Entry>>,
    pub(super) left_out: usize,
    count: usize,
}

/// The archive open now: a list of tens of thousands of names is not read
/// again for each of them.
#[derive(Default)]
pub(super) struct Shelf(Option<(Arc<PathBuf>, ZipArchive<BufReader<File>>)>);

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

fn read(path: &Path) -> std::io::Result<ZipArchive<BufReader<File>>> {
    ZipArchive::new(BufReader::new(File::open(path)?)).map_err(Error::other)
}

/// `takeout-20260101T000000Z-1-002.zip` is one part of what comes before the
/// last number.
fn set(name: &str) -> Option<&str> {
    let (stem, ending) = name.rsplit_once('.')?;
    if !ending.eq_ignore_ascii_case("zip") {
        return None;
    }
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    Some(match stem.rsplit_once('-') {
        Some((set, part)) if digits(part) => set,
        _ => stem,
    })
}

/// The archives of Google in `folder`: those of the same export as `chosen`,
/// or all of them.
fn archives(folder: &Path, chosen: Option<&Path>) -> Vec<(PathBuf, ZipArchive<BufReader<File>>)> {
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let wanted = chosen.map(name);
    let wanted = wanted.as_deref().and_then(set);
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            let name = name(path);
            set(&name).is_some_and(|of| wanted.is_none_or(|wanted| wanted == of))
        })
        .filter_map(|path| Some((read(&path).ok()?, path)))
        .filter(|(archive, _)| {
            let mut names = archive.file_names();
            names.any(|name| name.is_ok_and(|name| name.starts_with(TOP)))
        })
        .map(|(archive, path)| (path, archive))
        .collect();
    found.sort_by(|one, other| one.0.cmp(&other.0));
    found
}

impl Found {
    /// Every file under `folder`; or, where archives of Google lie, what is in
    /// them and nothing of what is beside them: people download them among
    /// everything else. `chosen` is one of the archives.
    pub(super) fn read(folder: &Path, chosen: Option<&Path>) -> Result<Self, Failure> {
        let mut found = Self::default();
        let archives = archives(folder, chosen);
        if archives.is_empty() {
            if let Some(chosen) = chosen {
                return Err(refuse(format!(
                    "{} is not an archive of Google Photos: choose a folder.",
                    chosen.display()
                )));
            }
            found.walk(folder)?;
        }
        for (path, archive) in archives {
            found.unpacked(folder, &Arc::new(path), archive)?;
        }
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
                Err(_) => {
                    self.left_out += 1;
                    continue;
                }
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                // A link may lead out of what was chosen, or round and round.
                let Ok(kind) = entry.file_type() else {
                    self.left_out += 1;
                    continue;
                };
                if is_kept_out(&name) {
                    self.left_out += usize::from(kind.is_file());
                } else if kind.is_dir() && depth < DEEPEST && !holds_keys(&path) {
                    to_read.push((path, depth + 1));
                } else if let Some(about) = entry.metadata().ok().filter(|_| kind.is_file()) {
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
        mut archive: ZipArchive<BufReader<File>>,
    ) -> Result<(), Failure> {
        for at in 0..archive.len() {
            // What is in it is described without being unpacked.
            let Ok(file) = archive.by_index_raw(at) else {
                self.left_out += 1;
                continue;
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
