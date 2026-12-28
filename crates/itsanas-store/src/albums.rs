//! Albums of photos, and the favourites, which are one album.
//!
//! An album is empty files of the account whose paths say it, as
//! [`crate::copies`] does: one for its name, one for each photo. So albums
//! filled apart on two machines join, and nothing of a photo is written twice.
//!
//! A photo is known by its content: renamed or moved, it stays in its albums;
//! taken back from the trash, it is in them again; edited, it is another photo.
//!
//! An album shared with another account is a folder: `@<folder>` under the album
//! says which, and its photos are the files there. A release that does not know
//! that word passes over it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::{Result, StoreError, catalogue, store::Store, vault::Vault};

/// `<album>/=<name>=`, and `<album>/<photo>` for each of its photos.
const PREFIX: &str = ".itsanas/album/";

/// Under an album, before the folder that holds its photos.
const LINK: char = '@';
/// Under the album of a folder ([`of_folder`]): a person wants none for it.
const HIDDEN: &str = "-";

/// The album of the favourites: always there, and without a name of its own.
pub const FAVOURITES: &str = "favourites";

/// Most albums one makes.
pub const MOST: usize = 500;
/// Most photos added in one go.
pub const MOST_AT_ONCE: usize = 2_000;
/// The longest name, in letters: written, each may take four bytes of a path.
pub const LONGEST: usize = 60;

/// The start of a photo's content hash: enough to tell it from any other.
pub type Print = u128;

/// What a photo of that content is called in an album.
#[must_use]
pub fn print(content_hash: &[u8; 32]) -> Print {
    let mut start = [0; 16];
    start.copy_from_slice(&content_hash[..16]);
    u128::from_be_bytes(start)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    pub id: String,
    /// Empty for the favourites.
    pub name: String,
    pub photos: BTreeSet<Print>,
    /// The folder of the account that holds its photos, once it was shared.
    pub folder: Option<String>,
}

/// The account's albums by name, the favourites first when there are any.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn read(store: &Store, vault: &Vault) -> Result<Vec<Album>> {
    Ok(among(&catalogue::reserved_under(store, vault, PREFIX)?))
}

fn among(listed: &[String]) -> Vec<Album> {
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    let mut photos: BTreeMap<&str, BTreeSet<Print>> = BTreeMap::new();
    let mut folders: BTreeMap<&str, &str> = BTreeMap::new();
    for path in listed {
        let Some((id, word)) = path
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once('/'))
        else {
            continue;
        };
        if let Some(name) = word
            .strip_prefix('=')
            .and_then(|word| word.strip_suffix('='))
        {
            // Named twice apart: every machine reads the same one.
            let name = plain(name);
            let kept = names.entry(id).or_insert_with(|| name.clone());
            if name < *kept {
                *kept = name;
            }
        } else if let Some(folder) = word.strip_prefix(LINK) {
            // As for two names.
            let kept = folders.entry(id).or_insert(folder);
            *kept = folder.min(kept);
        } else if word.len() == 32
            && let Ok(photo) = Print::from_str_radix(word, 16)
        {
            photos.entry(id).or_default().insert(photo);
        }
    }
    let mut albums: Vec<Album> = names
        .into_iter()
        .filter(|(id, _)| *id != FAVOURITES)
        // An album deleted while another machine added to it has photos and
        // no name: it stays deleted.
        .map(|(id, name)| Album {
            id: id.to_owned(),
            name,
            photos: photos.get(id).cloned().unwrap_or_default(),
            folder: folders.get(id).map(|folder| (*folder).to_owned()),
        })
        .collect();
    albums.sort_by_cached_key(|album| (album.name.to_lowercase(), album.id.clone()));
    if let Some(starred) = photos.remove(FAVOURITES) {
        let starred = Album {
            id: FAVOURITES.to_owned(),
            name: String::new(),
            photos: starred,
            folder: None,
        };
        albums.insert(0, starred);
    }
    albums
}

/// Make an album called `name` and say which it is; the one of that name when
/// there is one already.
///
/// # Errors
///
/// When the name is empty or there are [`MOST`] already, and when the store
/// cannot be written.
pub fn create(store: &Store, vault: &Vault, name: &str) -> Result<String> {
    let name = tidy(name)?;
    let albums = read(store, vault)?;
    if let Some(there) = albums.iter().find(|album| same(&album.name, &name)) {
        return Ok(there.id.clone());
    }
    if albums.len() >= MOST {
        return Err(refused(&name, "as many albums as an account may have"));
    }
    // From the name: two phones that make "Lisbon" apart make one album.
    let id = (0..=MOST)
        .map(|turn| {
            let seed = format!("itsanas album {turn} {}", name.to_lowercase());
            blake3::hash(seed.as_bytes()).to_hex()[..16].to_owned()
        })
        .find(|id| albums.iter().all(|album| album.id != *id))
        .unwrap_or_default();
    // What an album deleted under that name was still given stays out of it.
    clear(store, vault, &id)?;
    call(store, vault, &id, &name)?;
    Ok(id)
}

/// Call the album `id` another name.
///
/// # Errors
///
/// When there is no such album, or another of that name, and when the store
/// cannot be written.
pub fn rename(store: &Store, vault: &Vault, id: &str, name: &str) -> Result<()> {
    let name = tidy(name)?;
    let albums = read(store, vault)?;
    named(&albums, id)?;
    if albums
        .iter()
        .any(|album| album.id != id && same(&album.name, &name))
    {
        return Err(refused(&name, "another album has that name"));
    }
    call(store, vault, id, &name)
}

/// Delete the album `id`, never its photos.
///
/// # Errors
///
/// When there is no such album, and when the store cannot be written.
pub fn delete(store: &Store, vault: &Vault, id: &str) -> Result<()> {
    named(&read(store, vault)?, id)?;
    clear(store, vault, id)
}

/// Put `photos` in the album `id`; how many were not in it.
///
/// # Errors
///
/// When there is no such album, for more than [`MOST_AT_ONCE`] photos, and
/// when the store cannot be written.
pub fn add(store: &Store, vault: &Vault, id: &str, photos: &BTreeSet<Print>) -> Result<usize> {
    if photos.len() > MOST_AT_ONCE {
        return Err(refused(id, "too many photos in one go"));
    }
    let albums = read(store, vault)?;
    let had = if id == FAVOURITES {
        albums.iter().find(|album| album.id == id)
    } else {
        Some(named(&albums, id)?)
    };
    let mut added = 0;
    for photo in photos {
        if had.is_none_or(|album| !album.photos.contains(photo)) {
            store.write_file(&place(id, *photo), b"")?;
            added += 1;
        }
    }
    store.flush_segment()?;
    Ok(added)
}

/// Take `photos` out of the album `id`; how many were in it.
///
/// # Errors
///
/// When the store cannot be written.
pub fn take_out(store: &Store, vault: &Vault, id: &str, photos: &BTreeSet<Print>) -> Result<usize> {
    if id != FAVOURITES {
        named(&read(store, vault)?, id)?;
    }
    let paths: Vec<String> = photos.iter().map(|photo| place(id, *photo)).collect();
    let gone = catalogue::remove_known_many(store, vault, paths.iter().map(String::as_str))?;
    store.flush_segment()?;
    Ok(gone)
}

/// The photos of the album `id` are the files of `folder` from now on.
///
/// # Errors
///
/// When there is no such album, and when the store cannot be written.
pub fn link(store: &Store, vault: &Vault, id: &str, folder: &str) -> Result<()> {
    named(&read(store, vault)?, id)?;
    catalogue::choose(store, vault, &format!("{PREFIX}{id}/{LINK}"), folder)
}

/// Which album a shared folder is by itself, without one that says it holds
/// its photos there: the same on every machine.
#[must_use]
pub fn of_folder(folder: &str) -> String {
    let seed = format!("itsanas album of the folder {folder}");
    blake3::hash(seed.as_bytes()).to_hex()[..16].to_owned()
}

/// Give the album a shared folder is by itself a name of its own.
///
/// # Errors
///
/// As [`rename`].
pub fn name_folder(store: &Store, vault: &Vault, folder: &str, name: &str) -> Result<()> {
    let (id, name) = (of_folder(folder), tidy(name)?);
    let mut others = read(store, vault)?.into_iter();
    if others.any(|album| album.id != id && same(&album.name, &name)) {
        return Err(refused(&name, "another album has that name"));
    }
    call(store, vault, &id, &name)?;
    catalogue::choose(store, vault, &format!("{PREFIX}{id}/{LINK}"), folder)
}

/// Show no album for `folder`, or show it again. The files stay.
///
/// # Errors
///
/// When the store cannot be written.
pub fn hide_folder(store: &Store, vault: &Vault, folder: &str, hidden: bool) -> Result<()> {
    let id = of_folder(folder);
    if hidden {
        clear(store, vault, &id)?;
        return catalogue::choose(store, vault, &format!("{PREFIX}{id}/"), HIDDEN);
    }
    catalogue::remove_known(store, vault, &format!("{PREFIX}{id}/{HIDDEN}"))?;
    store.flush_segment()?;
    Ok(())
}

/// The albums of folders ([`of_folder`]) a person deleted.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn hidden(store: &Store, vault: &Vault) -> Result<BTreeSet<String>> {
    let listed = catalogue::reserved_under(store, vault, PREFIX)?;
    let id = |path: &String| {
        let (id, word) = path.strip_prefix(PREFIX)?.split_once('/')?;
        (word == HIDDEN).then(|| id.to_owned())
    };
    Ok(listed.iter().filter_map(id).collect())
}

fn place(id: &str, photo: Print) -> String {
    format!("{PREFIX}{id}/{photo:032x}")
}

fn named<'a>(albums: &'a [Album], id: &str) -> Result<&'a Album> {
    albums
        .iter()
        .find(|album| album.id == id && id != FAVOURITES)
        .ok_or_else(|| refused(id, "no such album"))
}

fn call(store: &Store, vault: &Vault, id: &str, name: &str) -> Result<()> {
    let word = format!("{}=", holdable(name));
    catalogue::choose(store, vault, &format!("{PREFIX}{id}/="), &word)
}

fn clear(store: &Store, vault: &Vault, id: &str) -> Result<()> {
    let paths = catalogue::reserved_under(store, vault, &format!("{PREFIX}{id}/"))?;
    catalogue::remove_known_many(store, vault, paths.iter().map(String::as_str))?;
    store.flush_segment()?;
    Ok(())
}

fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

fn refused(what: &str, why: &'static str) -> StoreError {
    StoreError::InvalidPath(what.to_owned(), why)
}

/// `name` as a person reads it: one line, no space around it, not too long.
fn tidy(name: &str) -> Result<String> {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c.is_control())
        .collect();
    let words: Vec<&str> = words.into_iter().filter(|word| !word.is_empty()).collect();
    let name: String = words.join(" ").chars().take(LONGEST).collect();
    let name = name.trim_end().to_owned();
    if name.is_empty() {
        return Err(refused("", "an album needs a name"));
    }
    Ok(name)
}

/// `name` in one part of a path any system holds; [`plain`] is the way back.
fn holdable(name: &str) -> String {
    let mut held = String::with_capacity(name.len());
    for letter in name.chars() {
        if "%/\\:*?\"<>|".contains(letter) {
            let _ = write!(held, "%{:02x}", u32::from(letter));
        } else {
            held.push(letter);
        }
    }
    held
}

fn plain(held: &str) -> String {
    let mut parts = held.split('%');
    let mut name = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let letter = part
            .get(..2)
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        if let Some(letter) = letter {
            name.push(char::from(letter));
            name.push_str(&part[2..]);
        } else {
            name.push('%');
            name.push_str(part);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sabotage: write the name as it is.
    #[test]
    fn a_name_is_kept_as_typed_whatever_a_path_may_hold() {
        let long = "\u{1f3d6}".repeat(200);
        for typed in [
            "con",
            "AC/DC 100%",
            "Fin.",
            "a:b*c?",
            "%41",
            "\u{91cc}\u{65af}",
            &long,
        ] {
            let name = tidy(typed).expect(typed);
            let path = format!("{PREFIX}0123456789abcdef/={}=", holdable(&name));
            crate::path::validate(&path).expect(typed);
            let part = &path[PREFIX.len() + 17..];
            assert!(
                !part.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']),
                "{part}"
            );
            let read = among(&[path]);
            assert_eq!(read[0].name, name);
            assert!(typed.starts_with(&name), "{typed} became {name}");
        }
        assert_eq!(tidy("  Short \n one ").expect("name"), "Short one");
        assert!(tidy(" \n ").is_err(), "an album without a name");
        // What nothing here writes changes nothing.
        let odd = [
            "x",
            "x/",
            "x/12",
            "x/=half",
            "/=a=",
            "x/+0000000000000000000000000000001",
        ];
        let read = among(&odd.map(|rest| format!("{PREFIX}{rest}")));
        assert!(read.iter().all(|album| album.photos.is_empty()), "{read:?}");
        // Linked twice apart, every machine reads the same folder.
        let linked = ["x/=a=", "x/@Albums/b", "x/@Albums/a", "y/-", "y/@Albums/c"];
        let read = among(&linked.map(|rest| format!("{PREFIX}{rest}")));
        assert_eq!(read.len(), 1, "{read:?}");
        assert_eq!(read[0].folder.as_deref(), Some("Albums/a"));
    }
}
