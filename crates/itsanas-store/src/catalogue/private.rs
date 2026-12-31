//! The private folders of the account (`docs/PRIVATE-FOLDERS.md`): where their
//! locks and their files are. Everything here is sealed under a key this crate
//! never sees: a file is an identifier and a sealed name.

use std::collections::BTreeMap;
use std::io::Read;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use itsanas_crypto::folder::RandomId;

use super::{Known, Presence, known_under, move_all, remove_known_many};
use crate::{FileEntry, Store, StoreError, error::Result, vault::Vault, version::VersionVector};

/// What the path of everything of theirs starts with.
pub const UNDER: &str = ".itsanas/private/";

/// Under it, one empty file for each path whose content went into a private
/// folder: what the account was called and held there before is shown no more.
const GONE: &str = ".itsanas/private/gone/";

/// What a folder made from now on is, hidden or shown.
const NEW: &str = ".itsanas/private/new/";

const LOCK: &str = "lock";
const FILE: &str = "file";

/// How long one part of a sealed name is: a path is cut where a name of a file
/// ends on every system.
const PART: usize = 200;

/// The most bytes a title takes: written in a path, in one part of it.
pub const MOST_TITLE: usize = 120;

/// What a folder is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    /// For whoever has the account open to read.
    Shown(String),
    /// Sealed under the folder's key: no screen says that the folder is there
    /// before its password is typed.
    Hidden(Vec<u8>),
}

/// The start of the title of a hidden folder, in no base64url.
const HIDDEN: char = '~';

/// One private folder, as anybody who has the account open can know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Its identifier.
    pub id: RandomId,
    /// Its title, and its key under its password: the newest first. More than
    /// one when two machines changed it apart, and each opens. None for a
    /// folder deleted on a machine while another put files in it: they are
    /// still there, and nothing opens them.
    pub locks: Vec<(Title, Vec<u8>)>,
    /// How many files are in it, its trash included.
    pub files: usize,
    /// What they take, sealed.
    pub bytes: u64,
}

/// One file of a private folder, as the account knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// Where it is in the account.
    pub path: String,
    /// Its identifier in the folder.
    pub file: RandomId,
    /// Its name, sealed.
    pub name: Vec<u8>,
    /// Its size, sealed.
    pub size: u64,
    /// The date of the content.
    pub modified_unix: u64,
    /// Whether it is on this machine.
    pub here: bool,
}

/// `id` as paths and pages write it.
#[must_use]
pub fn id_text(id: &RandomId) -> String {
    use std::fmt::Write as _;
    id.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// What [`id_text`] wrote.
#[must_use]
pub fn id_from(text: &str) -> Option<RandomId> {
    let digits = text.as_bytes();
    if digits.len() != 32 || digits.iter().any(u8::is_ascii_uppercase) {
        return None;
    }
    let mut id = [0; 16];
    for (byte, pair) in id.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(id)
}

fn refused(path: &str, why: &'static str) -> StoreError {
    StoreError::InvalidPath(path.to_owned(), why)
}

/// `title` as a folder may be called.
///
/// # Errors
///
/// When it is empty, too long, or more than a line.
pub fn check_title(title: &str) -> Result<&str> {
    let shown = title.trim();
    if shown.is_empty() || shown.len() > MOST_TITLE {
        return Err(refused(title, "a title is short, and not empty"));
    }
    if shown.chars().any(char::is_control) {
        return Err(refused(title, "a title is one line"));
    }
    Ok(shown)
}

fn lock_path(id: &RandomId, title: &Title, lock: &[u8]) -> Result<String> {
    let title = match title {
        Title::Shown(title) => BASE64.encode(check_title(title)?),
        Title::Hidden(sealed) => format!("{HIDDEN}{}", BASE64.encode(sealed)),
    };
    let (id, lock) = (id_text(id), BASE64.encode(lock));
    let path = format!("{UNDER}{id}/{LOCK}/{title}/{lock}");
    crate::path::validate(&path)?;
    Ok(path)
}

/// Where the file `file` of the folder `id` is under its sealed name.
///
/// # Errors
///
/// When the name is too long for a path.
pub fn object_path(id: &RandomId, file: &RandomId, name: &[u8]) -> Result<String> {
    let mut path = format!("{UNDER}{}/{FILE}/{}", id_text(id), id_text(file));
    let name = BASE64.encode(name);
    for part in name.as_bytes().chunks(PART) {
        path.push('/');
        path.push_str(std::str::from_utf8(part).unwrap_or_default());
    }
    crate::path::validate(&path)
        .map_err(|_| refused("", "that name is too long for a private folder"))?;
    Ok(path)
}

/// The folder and what is after it, of a path of a private folder.
fn split(path: &str) -> Option<(RandomId, &str, &str)> {
    let (id, rest) = path.strip_prefix(UNDER)?.split_once('/')?;
    let (kind, rest) = rest.split_once('/')?;
    Some((id_from(id)?, kind, rest))
}

/// The folder, the file and the sealed name `path` is, when it is a file of a
/// private folder.
#[must_use]
pub fn object_at(path: &str) -> Option<(RandomId, RandomId, Vec<u8>)> {
    let (id, kind, rest) = split(path)?;
    let (file, name) = rest.split_once('/')?;
    let name = BASE64.decode(name.replace('/', "")).ok()?;
    (kind == FILE).then_some((id, id_from(file)?, name))
}

fn lock_at(path: &str) -> Option<(RandomId, Title, Vec<u8>)> {
    let (id, kind, rest) = split(path)?;
    let (title, lock) = rest.split_once('/')?;
    let title = match title.strip_prefix(HIDDEN) {
        Some(sealed) => Title::Hidden(BASE64.decode(sealed).ok()?),
        None => Title::Shown(String::from_utf8(BASE64.decode(title).ok()?).ok()?),
    };
    let lock = BASE64.decode(lock).ok()?;
    (kind == LOCK).then_some((id, title, lock))
}

/// The private folders of the account, hidden ones among them.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn folders(store: &Store, vault: &Vault) -> Result<Vec<Folder>> {
    let mut known = known_under(store, vault, UNDER)?;
    // The newest lock first, and the same order on every machine.
    known.sort_by(|a, b| (b.modified_unix, &b.path).cmp(&(a.modified_unix, &a.path)));
    let mut found: BTreeMap<RandomId, Folder> = BTreeMap::new();
    for (id, title, lock) in known.iter().filter_map(|known| lock_at(&known.path)) {
        let folder = found.entry(id).or_insert_with(|| Folder {
            id,
            locks: Vec::new(),
            files: 0,
            bytes: 0,
        });
        folder.locks.push((title, lock));
    }
    for file in &known {
        if let Some((id, _, _)) = object_at(&file.path) {
            let folder = found.entry(id).or_insert_with(|| Folder {
                id,
                locks: Vec::new(),
                files: 0,
                bytes: 0,
            });
            folder.files += 1;
            folder.bytes += file.size;
        }
    }
    Ok(found.into_values().collect())
}

/// The files of the folder `id`: one twice where two machines renamed it apart.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn objects(store: &Store, vault: &Vault, id: &RandomId) -> Result<Vec<Object>> {
    let under = format!("{UNDER}{}/{FILE}/", id_text(id));
    let known = known_under(store, vault, &under)?;
    let object = |known: Known| {
        let (_, file, name) = object_at(&known.path)?;
        Some(Object {
            file,
            name,
            size: known.size,
            modified_unix: known.modified_unix,
            here: known.presence == Presence::Local,
            path: known.path,
        })
    };
    Ok(known.into_iter().filter_map(object).collect())
}

/// Whether a folder made from now on is hidden, when nobody says.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn hides_new(store: &Store, vault: &Vault) -> Result<bool> {
    let chosen = super::reserved_under(store, vault, NEW)?;
    Ok(chosen.iter().any(|path| path.ends_with("/hidden")))
}

/// Choose [`hides_new`], for every machine of the account.
///
/// # Errors
///
/// When the store cannot be written.
pub fn hide_new(store: &Store, vault: &Vault, hidden: bool) -> Result<()> {
    let word = if hidden { "hidden" } else { "shown" };
    super::choose(store, vault, NEW, word)
}

/// Make the folder `id`, or give it another title or another password: `lock`
/// is what opens it from now on, and no other does.
///
/// # Errors
///
/// When the title is none, or the store cannot be written.
pub fn set_lock(
    store: &Store,
    vault: &Vault,
    id: &RandomId,
    title: &Title,
    lock: &[u8],
) -> Result<()> {
    let path = lock_path(id, title, lock)?;
    let under = format!("{UNDER}{}/{LOCK}/", id_text(id));
    let before = super::reserved_under(store, vault, &under)?;
    // The new one first: stopped between the two, the folder still opens.
    store.write_file(&path, b"")?;
    let old = before.iter().map(String::as_str).filter(|old| *old != path);
    remove_known_many(store, vault, old)?;
    store.flush_segment()?;
    Ok(())
}

/// Those files of every private folder whose content is on this machine, and
/// those whose content is not.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn here_and_elsewhere(store: &Store, vault: &Vault) -> Result<(Vec<String>, Vec<String>)> {
    let mut here = Vec::new();
    let mut elsewhere = Vec::new();
    for path in super::reserved_under(store, vault, UNDER)? {
        if object_at(&path).is_none() {
            continue;
        }
        match store.stat(&path)? {
            Some(_) => here.push(path),
            None => elsewhere.push(path),
        }
    }
    Ok((here, elsewhere))
}

pub(super) fn gone_at(path: &str) -> String {
    let name = blake3::hash(path.as_bytes()).to_hex();
    format!("{GONE}{}", &name[..32])
}

/// Whether the delete `version` is the one that moved a file into a private
/// folder, `mark` being the record of it: the entry just after, in the log of
/// the machine that wrote both ([`Store::remove_marked`]).
pub(super) fn is_the_move(mark: &VersionVector, version: &VersionVector) -> bool {
    mark.iter()
        .any(|(device, sequence)| version.get(device) == sequence.saturating_add(1))
}

/// The record of each path that went into a private folder.
pub(super) fn marks(store: &Store, vault: &Vault) -> Result<BTreeMap<String, VersionVector>> {
    let walk = super::walk_vault(store, vault)?;
    let mut marks = BTreeMap::new();
    for path in super::reserved_under(store, vault, GONE)? {
        let elsewhere = || {
            let file = walk.latest.get(&path).and_then(|it| it.file.as_ref());
            file.map(|file| file.version.clone())
        };
        let here = store.stat(&path)?.map(|entry| entry.version);
        if let Some(version) = here.or_else(elsewhere) {
            marks.insert(path, version);
        }
    }
    Ok(marks)
}

/// Whether deleting `path` at `version` was moving it into a private folder: an
/// ordinary delete, of an edit the move never saw too, is protected as any.
pub(crate) fn was_moved_in(store: &Store, path: &str, version: &VersionVector) -> Result<bool> {
    let gone = store.stat(&gone_at(path))?;
    Ok(gone.is_some_and(|gone| is_the_move(&gone.version, version)))
}

/// The paths whose content went into a private folder, and when.
pub(super) struct Gone(BTreeMap<String, u64>);

impl Gone {
    pub(super) fn of(store: &Store, vault: &Vault) -> Result<Self> {
        let gone = known_under(store, vault, GONE)?;
        let when = gone.into_iter().map(|gone| (gone.path, gone.modified_unix));
        Ok(Self(when.collect()))
    }

    /// Whether what `path` was at `at` is not to be shown.
    pub(super) fn hides(&self, path: &str, at: u64) -> bool {
        !self.0.is_empty() && self.0.get(&gone_at(path)).is_some_and(|gone| at <= *gone)
    }
}

/// Delete `path`, whose content as `sealed` has it is in a private folder now,
/// and have no machine show what it was. False, with nothing deleted, when it
/// is another version by now.
///
/// # Errors
///
/// When the store cannot be written.
pub fn went(store: &Store, path: &str, sealed: &FileEntry) -> Result<bool> {
    if crate::deletion::is_reserved(path) {
        return Err(refused(path, "one of the account's own files"));
    }
    store.remove_marked(path, &sealed.version, &gone_at(path))
}

/// Put the sealed content `sealed` holds at `path`, an object of a folder.
///
/// # Errors
///
/// When `path` is none or taken, or the store cannot be written.
pub fn put(store: &Store, path: &str, sealed: impl Read, made: Option<u64>) -> Result<FileEntry> {
    if object_at(path).is_none() {
        return Err(refused(path, "not a file of a private folder"));
    }
    let entry = store.write_stream_new(path, sealed, made)?;
    entry.ok_or_else(|| refused(path, "a private file is never written over"))
}

/// Give files of private folders another sealed name, each `(old, new)`: a
/// move, a rename, the trash and the way back. Answers how many.
///
/// # Errors
///
/// When one would become another file or go to another folder, and then nothing
/// is done; or the store cannot be written.
pub fn rename(store: &Store, vault: &Vault, moves: &[(String, String)]) -> Result<usize> {
    for (old, new) in moves {
        let same = |path: &str| object_at(path).map(|(id, file, _)| (id, file));
        if same(old).is_none() || same(old) != same(new) {
            return Err(refused(new, "not the same file of the same private folder"));
        }
    }
    move_all(store, vault, moves)
}

/// Delete files of private folders for good. Answers how many.
///
/// # Errors
///
/// When a path is not one, and then nothing is done; or the store cannot be
/// written.
pub fn delete(store: &Store, vault: &Vault, paths: &[String]) -> Result<usize> {
    if let Some(stray) = paths.iter().find(|path| object_at(path).is_none()) {
        return Err(refused(stray, "not a file of a private folder"));
    }
    let gone = remove_known_many(store, vault, paths.iter().map(String::as_str))?;
    store.flush_segment()?;
    Ok(gone)
}

/// Delete the whole folder `id`, its files and its locks. Answers how many
/// files went.
///
/// # Errors
///
/// When the store cannot be written.
pub fn delete_folder(store: &Store, vault: &Vault, id: &RandomId) -> Result<usize> {
    let all = super::reserved_under(store, vault, &format!("{UNDER}{}/", id_text(id)))?;
    let files = all.iter().filter(|path| object_at(path).is_some()).count();
    // The locks last: stopped before the end, the folder is still there to
    // delete again.
    let (locks, files_first): (Vec<&String>, Vec<&String>) =
        all.iter().partition(|path| lock_at(path).is_some());
    remove_known_many(store, vault, files_first.into_iter().map(String::as_str))?;
    remove_known_many(store, vault, locks.into_iter().map(String::as_str))?;
    store.flush_segment()?;
    Ok(files)
}

#[cfg(test)]
mod tests;
