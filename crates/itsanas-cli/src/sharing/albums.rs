//! Albums and chosen files shared with another account.
//!
//! Each is a folder of this account, shared as any folder is
//! (`docs/SHARED-FOLDERS.md`): `Albums/<name>` for an album, `Sent/<who>/<what>`
//! for files. What is put there is named a second time, and its content stored
//! once. The photos of a shared album are the files of its folder, so what the
//! other account adds, or takes out, is in the album here by itself; a folder
//! received that holds photos is an album without anybody making one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use itsanas_store::albums::{self, Album, FAVOURITES, MOST_AT_ONCE, Print};
use itsanas_store::catalogue::{self, Known};
use itsanas_store::sharing::{ALBUMS, SENT, SHARED_WITH_ME, Share, Shares, Side};
use itsanas_store::{deletion, gallery, path};
use serde_json::{Value, json};

use super::{chosen, given, member_named, offer, room_for_one, usage};
use crate::failure::Failure;
use crate::node::Node;
use crate::phone::account_files::shown;

/// An album as a person sees it, and where its photos are when it is a folder.
#[derive(Clone, Debug)]
pub(crate) struct Shelf {
    pub id: String,
    pub name: String,
    /// The photos put in it one by one.
    pub picked: BTreeSet<Print>,
    pub folder: Option<String>,
}

/// The albums, and the folders whose files stand beside the account's own.
#[derive(Debug)]
pub(crate) struct Shelves {
    pub all: Vec<Shelf>,
    pub shares: Shares,
    /// Each with a `/` after it.
    apart: Vec<String>,
}

/// Whether `folder` is one an album or a sending made, or one received.
fn is_made(folder: &str) -> bool {
    let top = folder.split('/').next().unwrap_or_default();
    [ALBUMS, SENT, SHARED_WITH_ME].contains(&top) && folder.contains('/')
}

fn last(folder: &str) -> &str {
    folder.rsplit('/').next().unwrap_or(folder)
}

/// Whether the folder at `place` (a `/` after it) is one of photos: more of
/// them than of anything else.
fn is_of_photos(files: &[Known], place: &str) -> bool {
    let (mut photos, mut others) = (0, 0);
    for file in files.iter().filter(|file| file.path.starts_with(place)) {
        if gallery::kind(&file.path).is_some() {
            photos += 1;
        } else {
            others += 1;
        }
    }
    photos > others
}

/// Whether `path` is in `folder`, or in one below it.
pub(crate) fn is_under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl Shelves {
    /// Those of the account, whose files are `files`.
    ///
    /// # Errors
    ///
    /// When the store or the vault cannot be read.
    pub(crate) fn of(node: &Node, files: &[Known]) -> Result<Self, Failure> {
        let (store, vault) = (&node.store, &node.vault);
        let shares = Shares::read(store, vault)?;
        let shelf = |album: Album| Shelf {
            id: album.id,
            name: album.name,
            picked: album.photos,
            folder: album.folder,
        };
        let mut all: Vec<Shelf> = albums::read(store, vault)?.into_iter().map(shelf).collect();
        let mut folders: BTreeSet<&str> = shares
            .all()
            .filter(|share| share.stands || is_made(&share.folder))
            .map(|share| &*share.folder)
            .collect();
        let linked: Vec<String> = all
            .iter()
            .filter_map(|shelf| shelf.folder.clone())
            .collect();
        let hidden = albums::hidden(store, vault)?;
        for folder in &folders {
            let received = shares
                .all()
                .any(|share| share.side == Side::Takes && share.folder == *folder);
            let is_album = received || folder.starts_with(&format!("{ALBUMS}/"));
            let id = albums::of_folder(folder);
            if is_album
                && !linked.iter().any(|known| known == folder)
                && !hidden.contains(&id)
                && is_of_photos(files, &format!("{folder}/"))
            {
                all.push(Shelf {
                    id,
                    name: last(folder).to_owned(),
                    picked: BTreeSet::new(),
                    folder: Some((*folder).to_owned()),
                });
            }
        }
        folders.extend(linked.iter().map(String::as_str));
        let apart = folders.iter().map(|folder| format!("{folder}/")).collect();
        all.sort_by_cached_key(|shelf| {
            let first = shelf.id != FAVOURITES;
            (first, shelf.name.to_lowercase(), shelf.id.clone())
        });
        Ok(Self { all, shares, apart })
    }

    /// Whether `path` is in a folder that is shared, or was made to be.
    pub(crate) fn is_apart(&self, path: &str) -> bool {
        self.apart.iter().any(|place| path.starts_with(place))
    }

    /// Whether `path` is a photo's second name in an album this account made:
    /// it goes with the photo. What was sent, a folder shared as it is and one
    /// received are somebody else's too, and stay.
    pub(crate) fn follows(&self, path: &str) -> bool {
        path.starts_with(&format!("{ALBUMS}/")) && self.is_apart(path)
    }

    /// The accounts that have, or had, a folder `path` is in.
    pub(crate) fn known_to(&self, path: &str) -> impl Iterator<Item = &str> {
        self.shares
            .all()
            .filter(move |share| is_under(path, &share.folder))
            .map(|share| &*share.name)
    }

    /// `files` with each photo once: the copy an album shares goes when the
    /// photo is somewhere else too. The paths left out that are to be deleted
    /// with the photo, by content ([`Self::follows`]).
    pub(crate) fn once(&self, files: Vec<Known>) -> (Vec<Known>, Copies) {
        if self.apart.is_empty() {
            return (files, Copies::new());
        }
        let photo = |file: &Known| gallery::kind(&file.path).is_some();
        let mut own: HashSet<[u8; 32]> = files
            .iter()
            .filter(|file| photo(file) && !self.is_apart(&file.path))
            .map(|file| file.content_hash)
            .collect();
        let mut copies = Copies::new();
        let mut kept = Vec::with_capacity(files.len());
        for file in files {
            if photo(&file) && self.is_apart(&file.path) && !own.insert(file.content_hash) {
                if self.follows(&file.path) {
                    copies.entry(file.content_hash).or_default().push(file.path);
                }
            } else {
                kept.push(file);
            }
        }
        (kept, copies)
    }

    /// The photos of `shelf`, among `files`: those put in it, and those its
    /// folder holds.
    pub(crate) fn photos(shelf: &Shelf, files: &[Known]) -> BTreeSet<Print> {
        let mut photos = shelf.picked.clone();
        if let Some(folder) = &shelf.folder {
            let place = format!("{folder}/");
            let there = files.iter().filter(|file| {
                file.path.starts_with(&place) && gallery::kind(&file.path).is_some()
            });
            photos.extend(there.map(|file| albums::print(&file.content_hash)));
        }
        photos
    }

    /// The share this account was given `folder` by, while it goes on.
    fn from(&self, folder: &str) -> Option<&Share> {
        let mut standing = self.shares.standing();
        standing.find(|share| share.side == Side::Takes && share.folder == folder)
    }

    /// Who an album is shared with, for a screen; nothing for one that is not.
    pub(crate) fn told(&self, album: &Shelf) -> Option<Value> {
        let folder = album.folder.as_deref()?;
        let with: Vec<Value> = self
            .shares
            .standing()
            .filter(|share| share.folder == folder)
            .map(|share| {
                json!({
                    "id": share.id.to_string(),
                    "name": share.name,
                    "gives": share.side == Side::Gives,
                    "may_edit": share.may_edit,
                })
            })
            .collect();
        let from = self.from(folder);
        Some(json!({ "with": with, "add": from.is_none_or(|share| share.may_edit) }))
    }

    /// The album called or named `asked`: a person types a name, a page sends
    /// an id.
    fn find(&self, asked: &str) -> Result<&Shelf, Failure> {
        let asked = asked.trim();
        if let Some(shelf) = self.all.iter().find(|shelf| shelf.id == asked) {
            return Ok(shelf);
        }
        let called = |shelf: &&Shelf| shelf.name.to_lowercase() == asked.to_lowercase();
        let mut found = self
            .all
            .iter()
            .filter(called)
            .filter(|s| !s.name.is_empty());
        match (found.next(), found.next()) {
            (Some(one), None) => Ok(one),
            (None, _) => Err(usage(format!("no album is called {asked:?}"))),
            _ => Err(usage(format!(
                "two albums are called {asked:?}: rename one first"
            ))),
        }
    }

    /// Refuse what this account may only look at.
    fn writable(&self, album: &Shelf) -> Result<(), Failure> {
        let from = album.folder.as_deref().and_then(|folder| self.from(folder));
        match from.filter(|share| !share.may_edit) {
            None => Ok(()),
            Some(share) => Err(usage(format!(
                "{} shares this album to look at: only they change it",
                share.name
            ))),
        }
    }
}

/// Paths by content.
pub(crate) type Copies = BTreeMap<[u8; 32], Vec<String>>;

/// `name` as one folder any system holds.
fn folder_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|letter| {
            let odd = letter.is_control() || "/\\:*?\"<>|".contains(letter);
            if odd { '_' } else { letter }
        })
        .collect();
    // Never the first part of a path: what `x:` means there is not asked.
    path::holdable(&format!("x/{}", plain.trim()))[2..].to_owned()
}

/// A folder under `parent` for `name`, that holds nothing and can be shared.
fn free_folder(
    shares: &Shares,
    files: &[Known],
    parent: &str,
    name: &str,
) -> Result<String, Failure> {
    let name = folder_name(name);
    let under = |place: &str| files.iter().any(|file| file.path.starts_with(place));
    (1..1_000)
        .map(|turn| match turn {
            1 => format!("{parent}/{name}"),
            turn => format!("{parent}/{name} ({turn})"),
        })
        .find(|folder| {
            shares.refuses(folder, Side::Gives).is_none()
                && !shares.all().any(|share| share.folder == *folder)
                && !under(&format!("{folder}/"))
        })
        .ok_or_else(|| usage(format!("there is no free place for {name:?}")))
}

/// One file to put in a folder, and the name it has there.
struct Item<'a> {
    file: &'a Known,
    name: String,
    /// The moving part of a Live Photo: it keeps its photo's name.
    film: Option<&'a Known>,
}

fn ending(path: &str) -> &str {
    let name = last(path);
    name.rfind('.')
        .filter(|dot| *dot > 0)
        .map_or("", |dot| &name[dot..])
}

/// Name `items` in `folder` too. One whose content is there already stays as it
/// is; one of another content is never written over; one that waits in the
/// trash comes out of it. The contents of `items` the folder holds then: one
/// that found no name there is not among them.
fn put(node: &Node, folder: &str, items: &[Item<'_>]) -> Result<HashSet<[u8; 32]>, Failure> {
    let (store, vault) = (&node.store, &node.vault);
    let place = format!("{folder}/");
    let listed = catalogue::catalogue(store, vault)?.files;
    let trash = crate::phone::purged_trash(node)?;
    let mut contents: HashMap<[u8; 32], String> = HashMap::new();
    let mut names: HashSet<String> = HashSet::new();
    for file in listed.iter().filter(|file| file.path.starts_with(&place)) {
        names.insert(file.path[place.len()..].to_lowercase());
        let there = contents
            .entry(file.content_hash)
            .or_insert_with(|| file.path.clone());
        if trash.contains_key(&*there) && !trash.contains_key(&file.path) {
            there.clone_from(&file.path);
        }
    }
    let mut back = Vec::new();
    let mut new: Vec<(&str, String)> = Vec::new();
    for item in items {
        let film = item.film.map(|film| (film, ending(&film.path)));
        let stem = &item.name[..item.name.len() - ending(&item.name).len()];
        let code = &blake3::Hash::from_bytes(item.file.content_hash).to_hex()[..6];
        let parts = [Some((item.file, ending(&item.name))), film];
        let free = |stem: &str| {
            parts.iter().flatten().all(|(file, end)| {
                contents.contains_key(&file.content_hash)
                    || !names.contains(&format!("{stem}{end}").to_lowercase())
            })
        };
        let stem = if free(stem) {
            stem.to_owned()
        } else {
            format!("{stem} ({code})")
        };
        for (file, end) in parts.into_iter().flatten() {
            if let Some(there) = contents.get(&file.content_hash) {
                if trash.contains_key(there) {
                    back.push(there.clone());
                }
                continue;
            }
            let name = format!("{stem}{end}");
            let copy = path::holdable(&format!("{place}{name}"));
            // Two long names may be cut to one: the second has no place.
            if new.iter().any(|(_, taken)| *taken == copy) {
                continue;
            }
            names.insert(name.to_lowercase());
            contents.insert(file.content_hash, copy.clone());
            new.push((&file.path, copy));
        }
    }
    let pairs: Vec<(&str, &str)> = new.iter().map(|(from, copy)| (*from, &**copy)).collect();
    let placed = catalogue::keep_beside_many(store, vault, &pairs)?;
    for (_, copy) in new.iter().filter(|(_, copy)| !placed.contains(copy)) {
        contents.retain(|_, there| there != copy);
    }
    if !back.is_empty() {
        deletion::take_out(store, vault, &back)?;
        let record = crate::trash::record_dir(&node.home);
        itsanas_store::trash::take_out_many(&record, back.iter().map(String::as_str))
            .map_err(|error| usage(error.to_string()))?;
    }
    store.flush_segment()?;
    let asked = items
        .iter()
        .flat_map(|item| [Some(item.file), item.film])
        .flatten()
        .map(|file| file.content_hash);
    Ok(asked
        .filter(|content| contents.contains_key(content))
        .collect())
}

/// The files of `prints`, each once, the account's own rather than a copy, with
/// the film of a Live Photo.
fn items_of<'a>(shelves: &Shelves, files: &'a [Known], prints: &BTreeSet<Print>) -> Vec<Item<'a>> {
    let mut shots = gallery::gallery(files, 0);
    let moving = gallery::pair(&mut shots);
    let mut found: BTreeMap<Print, (bool, Item<'a>)> = BTreeMap::new();
    for (at, shot) in shots.iter().enumerate() {
        let print = albums::print(&shot.file.content_hash);
        let apart = shelves.is_apart(&shot.file.path);
        let better = |known: &(bool, Item<'_>)| known.0 && !apart;
        if prints.contains(&print) && found.get(&print).is_none_or(better) {
            let item = Item {
                file: shot.file,
                name: last(&shot.file.path).to_owned(),
                film: moving.get(&at).copied(),
            };
            found.insert(print, (apart, item));
        }
    }
    found.into_values().map(|(_, item)| item).collect()
}

/// Turn the photos put one by one in an album that is a folder into files of
/// that folder: what a machine that knows no shared album adds, an import, or
/// two machines at once. One the account has no file of waits.
fn settle_one(
    node: &Node,
    shelves: &Shelves,
    files: &[Known],
    shelf: &Shelf,
) -> Result<(), Failure> {
    let Some(folder) = shelf.folder.as_deref().filter(|_| !shelf.picked.is_empty()) else {
        return Ok(());
    };
    if shelves.writable(shelf).is_err() {
        return Ok(());
    }
    let items = items_of(shelves, files, &shelf.picked);
    let there = put(node, folder, &items)?;
    let done = items
        .iter()
        .filter(|item| there.contains(&item.file.content_hash))
        .map(|item| albums::print(&item.file.content_hash))
        .collect();
    albums::take_out(&node.store, &node.vault, &shelf.id, &done)?;
    Ok(())
}

/// [`settle_one`] for every album: when another machine's log moved.
///
/// # Errors
///
/// When the store cannot be read or written.
pub(crate) fn settle(node: &Node) -> Result<(), Failure> {
    let albums = albums::read(&node.store, &node.vault)?;
    let waits = |album: &Album| album.folder.is_some() && !album.photos.is_empty();
    if !albums.iter().any(waits) {
        return Ok(());
    }
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let mut each = shelves.all.iter();
    each.try_for_each(|shelf| settle_one(node, &shelves, &files, shelf))
}

/// Share the album `asked` (its id, or its name) with the account called
/// `with`, who may add to it, and take out of it, at `may_edit`.
///
/// # Errors
///
/// If there is no such album or no such account, or nothing to share.
pub(crate) fn share(
    node: &Node,
    asked: &str,
    with: &str,
    may_edit: bool,
) -> Result<String, Failure> {
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let shelf = shelves.find(asked)?;
    if shelf.id == FAVOURITES {
        return Err(usage(
            "the favourites are yours alone: make an album of what you share",
        ));
    }
    let photos = Shelves::photos(shelf, &files);
    let items = items_of(&shelves, &files, &photos);
    if items.is_empty() {
        return Err(usage("this album is empty: add a photo to it first"));
    }
    // Everything that may refuse comes before anything is written.
    let folder = match &shelf.folder {
        Some(folder) => {
            if let Some(why) = shelves.shares.refuses(folder, Side::Gives) {
                return Err(usage(why));
            }
            folder.clone()
        }
        None => free_folder(&shelves.shares, &files, ALBUMS, &shelf.name)?,
    };
    let to = member_named(node, with, &shelves.shares)?;
    if given(&shelves.shares, &folder, to.0).is_none() {
        room_for_one(&shelves.shares)?;
    }
    if shelf.folder.is_none() {
        put(node, &folder, &items)?;
        albums::link(&node.store, &node.vault, &shelf.id, &folder)?;
    }
    let shelf = Shelf {
        folder: Some(folder.clone()),
        ..shelf.clone()
    };
    settle_one(node, &shelves, &files, &shelf)?;
    offer(node, &shelves.shares, &folder, &to, may_edit)
}

/// The files `asked` names: each path, and all of a folder under its name.
fn chosen_files<'a>(files: &'a [Known], asked: &[String]) -> Result<Vec<Item<'a>>, Failure> {
    let mut shots = gallery::gallery(files, 0);
    let moving = gallery::pair(&mut shots);
    let moves: HashMap<&str, &Known> = moving
        .iter()
        .map(|(at, film)| (shots[*at].file.path.as_str(), *film))
        .collect();
    let mut items = Vec::new();
    let mut taken = HashSet::new();
    for path in asked {
        let path = path.trim().trim_matches('/');
        let above = path.len() - last(path).len();
        let under = format!("{path}/");
        let is_meant = |file: &&Known| file.path == path || file.path.starts_with(&under);
        let before = items.len();
        for file in files.iter().filter(is_meant) {
            if taken.insert(&*file.path) {
                items.push(Item {
                    file,
                    name: file.path[above..].to_owned(),
                    film: moves.get(&*file.path).copied(),
                });
            }
        }
        if path.is_empty() || (items.len() == before && !taken.contains(path)) {
            return Err(usage(format!("the account has no file {path:?}")));
        }
    }
    Ok(items)
}

/// Send the files `asked` to the account called `with`: a small folder made for
/// them, to read only, called `title` or after the first of them.
///
/// # Errors
///
/// If one of them is not in the account, or nobody has that name.
pub(crate) fn send(
    node: &Node,
    asked: &[String],
    with: &str,
    title: &str,
) -> Result<String, Failure> {
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let items = chosen_files(&files, asked)?;
    let first = items.first().ok_or_else(|| usage("no file is chosen"))?;
    if items.len() > MOST_AT_ONCE {
        return Err(usage(format!(
            "{MOST_AT_ONCE} files are sent at once at most: share their folder instead"
        )));
    }
    let to = member_named(node, with, &shelves.shares)?;
    let parent = format!("{SENT}/{}", folder_name(&to.1));
    if let Some(folder) = sent_already(&shelves, &files, &items, &to) {
        return Ok(format!(
            "{} is offered these files already, as {folder:?}.",
            to.1
        ));
    }
    room_for_one(&shelves.shares)?;
    let title = match title.trim() {
        "" => {
            let name = last(&first.name);
            let stem = &name[..name.len() - ending(name).len()];
            match items.len() {
                1 => stem.to_owned(),
                many => format!("{stem} +{}", many - 1),
            }
        }
        title => title.to_owned(),
    };
    let folder = free_folder(&shelves.shares, &files, &parent, &title)?;
    put(node, &folder, &items)?;
    offer(node, &shelves.shares, &folder, &to, false)
}

/// The folder made for that account that holds these very files.
fn sent_already<'a>(
    shelves: &'a Shelves,
    files: &[Known],
    items: &[Item<'_>],
    to: &(itsanas_crypto::UserId, String),
) -> Option<&'a str> {
    let of = |all: Vec<&Known>| {
        all.iter()
            .map(|file| file.content_hash)
            .collect::<BTreeSet<_>>()
    };
    let mut asked = of(items.iter().map(|item| item.file).collect());
    asked.extend(
        items
            .iter()
            .filter_map(|item| Some(item.film?.content_hash)),
    );
    let folders = shelves.shares.standing().filter(|share| {
        share.account == to.0
            && share.side == Side::Gives
            && share.folder.starts_with(&format!("{SENT}/"))
    });
    folders.map(|share| &*share.folder).find(|folder| {
        let place = format!("{folder}/");
        of(files
            .iter()
            .filter(|file| file.path.starts_with(&place))
            .collect())
            == asked
    })
}

/// Put the photos at `paths` in the album `id`; how many were not in it.
///
/// # Errors
///
/// If there is no such album, or another account alone changes it.
pub(crate) fn add(node: &Node, id: &str, photos: &BTreeSet<Print>) -> Result<usize, Failure> {
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let shelf = shelves.all.iter().find(|shelf| shelf.id == id);
    let Some((shelf, folder)) = shelf.and_then(|shelf| Some((shelf, shelf.folder.as_deref()?)))
    else {
        return Ok(albums::add(&node.store, &node.vault, id, photos)?);
    };
    shelves.writable(shelf)?;
    if photos.len() > MOST_AT_ONCE {
        return Err(usage("too many photos in one go"));
    }
    let had = Shelves::photos(shelf, &files);
    let new: BTreeSet<Print> = photos.difference(&had).copied().collect();
    put(node, folder, &items_of(&shelves, &files, &new))?;
    Ok(new.len())
}

/// A folder of this account alone for photos that lose the one place they had.
fn own_place(shelves: &Shelves) -> String {
    (1..1_000)
        .map(|turn| match turn {
            1 => "Photos".to_owned(),
            turn => format!("Photos ({turn})"),
        })
        .find(|folder| !shelves.is_apart(&format!("{folder}/")))
        .unwrap_or_default()
}

/// Take `photos` out of the album `id`; how many were in it. The copies a
/// shared album holds go to the trash, there and at the other account; the
/// photo stays wherever else the account has it, and one that is nowhere else
/// is first kept among the account's own ([`own_place`]).
///
/// # Errors
///
/// As [`add`].
pub(crate) fn take_out(node: &Node, id: &str, photos: &BTreeSet<Print>) -> Result<usize, Failure> {
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let shelf = shelves.all.iter().find(|shelf| shelf.id == id);
    let Some((shelf, folder)) = shelf.and_then(|shelf| Some((shelf, shelf.folder.as_deref()?)))
    else {
        return Ok(albums::take_out(&node.store, &node.vault, id, photos)?);
    };
    shelves.writable(shelf)?;
    let gone: BTreeSet<Print> = Shelves::photos(shelf, &files)
        .intersection(photos)
        .copied()
        .collect();
    let picked: BTreeSet<Print> = shelf.picked.intersection(photos).copied().collect();
    if !picked.is_empty() {
        albums::take_out(&node.store, &node.vault, id, &picked)?;
    }
    let place = format!("{folder}/");
    let own: HashSet<[u8; 32]> = files
        .iter()
        .filter(|file| !shelves.is_apart(&file.path))
        .map(|file| file.content_hash)
        .collect();
    let there: Vec<Known> = files
        .into_iter()
        .filter(|file| file.path.starts_with(&place))
        .collect();
    let mut shots = gallery::gallery(&there, 0);
    let moving = gallery::pair(&mut shots);
    let mut leaving: Vec<&Known> = Vec::new();
    let mut only_here = Vec::new();
    for (at, shot) in shots.iter().enumerate() {
        if gone.contains(&albums::print(&shot.file.content_hash)) {
            let film = moving.get(&at).copied();
            leaving.push(shot.file);
            leaving.extend(film);
            if [Some(shot.file), film]
                .iter()
                .flatten()
                .any(|file| !own.contains(&file.content_hash))
            {
                only_here.push(Item {
                    file: shot.file,
                    name: last(&shot.file.path).to_owned(),
                    film,
                });
            }
        }
    }
    let kept = if only_here.is_empty() {
        HashSet::new()
    } else {
        put(node, &own_place(&shelves), &only_here)?
    };
    let paths: Vec<String> = leaving
        .into_iter()
        .filter(|file| own.contains(&file.content_hash) || kept.contains(&file.content_hash))
        .map(|file| file.path.clone())
        .collect();
    crate::freeing::delete_everywhere_all(node, &paths)?;
    Ok(gone.len())
}

/// Call the album `id` another name; its folder keeps the one it has, since a
/// folder that moved is one emptied for whoever shares it.
///
/// # Errors
///
/// If there is no such album, or another has that name.
pub(crate) fn rename(node: &Node, id: &str, name: &str) -> Result<(), Failure> {
    let (store, vault) = (&node.store, &node.vault);
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let shelf = shelves.all.iter().find(|shelf| shelf.id == id);
    match shelf.and_then(|shelf| shelf.folder.as_deref()) {
        Some(folder) if albums::of_folder(folder) == id => {
            albums::name_folder(store, vault, folder, name)?;
        }
        _ => albums::rename(store, vault, id, name)?,
    }
    Ok(())
}

/// Delete the album `id`, never a photo that is nowhere else: it is shared no
/// more, and both accounts keep what they have.
///
/// # Errors
///
/// If there is no such album.
pub(crate) fn delete(node: &Node, id: &str) -> Result<(), Failure> {
    let (store, vault) = (&node.store, &node.vault);
    let (files, _) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let shelf = shelves.all.iter().find(|shelf| shelf.id == id);
    let Some(folder) = shelf.and_then(|shelf| shelf.folder.clone()) else {
        return Ok(albums::delete(store, vault, id)?);
    };
    let standing = shelves.shares.standing();
    let ended: Vec<Share> = standing
        .filter(|share| share.folder == folder)
        .map(|share| Share {
            stands: false,
            ..share.clone()
        })
        .collect();
    for share in &ended {
        itsanas_store::sharing::agree(store, vault, share)?;
    }
    if albums::of_folder(&folder) != id {
        albums::delete(store, vault, id)?;
    }
    albums::hide_folder(store, vault, &folder, true)?;
    if folder.starts_with(&format!("{ALBUMS}/")) {
        // The second names of photos the account has elsewhere served the
        // album alone; one that is only there is a photo of the account.
        let place = format!("{folder}/");
        let own: HashSet<[u8; 32]> = files
            .iter()
            .filter(|file| !shelves.is_apart(&file.path))
            .map(|file| file.content_hash)
            .collect();
        let copies: Vec<String> = files
            .iter()
            .filter(|file| file.path.starts_with(&place) && own.contains(&file.content_hash))
            .map(|file| file.path.clone())
            .collect();
        crate::freeing::delete_everywhere_all(node, &copies)?;
    }
    if !ended.is_empty() {
        chosen(node)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
