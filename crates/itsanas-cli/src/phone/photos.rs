//! The account's photos and films for a phone's Photos screen, and a file
//! found by its name.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use itsanas_node::Node;
use itsanas_store::catalogue::{Known, Presence};
use itsanas_store::{Layout, gallery, search::Names};

use super::account_files::shown;
use super::thumbs;
use crate::phone_folder::Originals;
use crate::sharing::albums::Shelves;
use crate::shell::{Answer, Failure, NO_MACHINE_YET};

/// The most files a search answers with; past it, how many there are is said.
pub const MOST_FOUND: usize = 200;

/// The most one read hands to the application: a larger photo is not drawn.
pub const MOST_READ: usize = 64 * 1024 * 1024;

/// Every photo and film of the account, newest first, for a clock `utc_offset`
/// seconds ahead of UTC.
///
/// One row a shot, without names for its fields: twenty thousand of them cross
/// into the application at once. In order: the path, the size, when it was
/// taken in seconds of the person's own clock, where it is (0 on other
/// machines only, 1 in the account's store here, 2 in this phone's own library),
/// 1 for a film, the name of its thumbnail, and where the original is in the
/// phone's folders when it is there.
///
/// Beside them, by their place in that list: the photos of these days some
/// years ago ([`gallery::memories`]), the albums, the copies a shared album
/// holds of a photo shown at another path (`also`: to delete the photo is to
/// delete them), and the moving parts of Live
/// Photos ([`gallery::pair`]), each its path, its size and whether it is here.
pub fn photos(node: &Node, utc_offset: i64) -> Answer {
    let _listing = node.store.hold_listing();
    let (files, complete) = shown(node)?;
    let shelves = Shelves::of(node, &files)?;
    let (once, copies) = shelves.once(files.clone());
    let mut shots = gallery::gallery(&once, utc_offset);
    let moving = gallery::pair(&mut shots);
    let originals = Originals::of(&node.home);
    let also = shots.iter().enumerate().filter_map(|(at, shot)| {
        let film = moving.get(&at).map(|film| &film.content_hash);
        let contents = std::iter::once(&shot.file.content_hash).chain(film);
        let paths: Vec<&String> = contents
            .filter_map(|one| copies.get(one))
            .flatten()
            .collect();
        (!paths.is_empty()).then(|| serde_json::json!([at, paths]))
    });
    let rows: Vec<serde_json::Value> = shots
        .iter()
        .map(|shot| shot_row(node, shot, &originals))
        .collect();
    let now = i64::try_from(super::unix_now()).unwrap_or(0) + utc_offset;
    Ok(serde_json::json!({
        "photos": rows,
        "months": gallery::months(&shots),
        "memories": gallery::memories(&shots, now),
        "albums": super::albums::rows(&shelves, &files, &shots),
        "also": also.collect::<Vec<_>>(),
        "moving": moving
            .iter()
            .map(|(at, film)| {
                let (path, size, here) = moving_row(film);
                serde_json::json!([at, path, size, here])
            })
            .collect::<Vec<_>>(),
        "complete": complete,
    })
    .to_string())
}

/// The film of a Live Photo: its path, its size, and 1 when it is here.
pub(super) fn moving_row(film: &Known) -> (&str, u64, u8) {
    let here = film.presence == Presence::Local;
    (&film.path, film.size, u8::from(here))
}

pub(super) fn shot_row(
    node: &Node,
    shot: &gallery::Shot<'_>,
    originals: &Originals,
) -> serde_json::Value {
    let file = shot.file;
    let is_film = u8::from(shot.kind == gallery::Kind::Film);
    let key = thumbs::key(node, &file.content_hash);
    let (path, size, taken) = (&file.path, file.size, shot.taken);
    // The store's own first; where the phone's folders have it is said all the
    // same: one that is there is not to be put back.
    let original = originals.at(file);
    let held = match (file.presence, original) {
        (Presence::Local, _) => 1,
        (_, Some(_)) => 2,
        (_, None) => 0,
    };
    let mut row = vec![
        serde_json::json!(path),
        size.into(),
        taken.into(),
        held.into(),
        is_film.into(),
        key.into(),
    ];
    row.extend(original.map(Into::into));
    row.into()
}

/// The account's names as the search under way reads them, and which files the
/// phone's own folders hold: listing fifty
/// thousand files at each letter is waited for, searching them is not.
static NAMES: Mutex<Option<(PathBuf, Names, Originals)>> = Mutex::new(None);

/// The files whose name or folders hold every word of `asked`
/// ([`Names::find`]), as a folder's files are listed.
///
/// The account is listed when `again` says so, which is when a search begins
/// and after anything changed, and once at least.
pub fn find(node: &Node, asked: &str, again: bool) -> Answer {
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if again || names.as_ref().is_none_or(|(home, ..)| *home != node.home) {
        let listed = Names::of(shown(node)?.0);
        *names = Some((node.home.clone(), listed, Originals::of(&node.home)));
    }
    let Some((_, names, originals)) = names.as_ref() else {
        return Ok(serde_json::json!({ "files": [], "found": 0 }).to_string());
    };
    let found = names.find(asked);
    let always = itsanas_store::always::list(node.store.root());
    let rows: Vec<_> = found
        .iter()
        .take(MOST_FOUND)
        .map(|file| row(file, originals, &always))
        .collect();
    Ok(serde_json::json!({ "files": rows, "found": found.len() }).to_string())
}

/// The search is over, or the account closed: its names leave the memory.
pub fn find_over() {
    *NAMES.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// A file as every list of a phone has it: `here` when the account's store
/// holds it, `onPhone` where the phone's own folders do, `always` the entry
/// that keeps it here whatever the limit: itself, or a folder above it.
pub(super) fn row(
    file: &Known,
    originals: &Originals,
    always: &BTreeSet<String>,
) -> serde_json::Value {
    serde_json::json!({
        "path": file.path,
        "size": file.size,
        "modified": file.modified_unix,
        "here": file.presence == Presence::Local,
        "onPhone": originals.holding(file),
        "always": itsanas_store::always::by(always, &file.path),
    })
}

/// The name of the small picture of `path` ([`thumbs`]), when it is a photo or
/// a film.
pub(super) fn look(node: &Node, path: &str, content_hash: &[u8; 32]) -> Option<String> {
    gallery::kind(path).map(|_| thumbs::key(node, content_hash))
}

/// Have `path` on this phone, fetched from another machine when it is not:
/// what looking at a photo does. Nothing is written in clear.
pub fn bring_here(node: &Node, path: &str) -> Answer {
    let bytes = crate::fetching::here(node, path, NO_MACHINE_YET)?.size;
    Ok(serde_json::json!({ "bytes": bytes }).to_string())
}

/// The file read last, so that the many small reads of one film look its
/// chunks up once.
static LAST: Mutex<Option<Last>> = Mutex::new(None);

struct Last {
    home: PathBuf,
    path: String,
    layout: Arc<Layout>,
}

/// At most `most` bytes of `path` from `offset` on, from what is here, never
/// fetched; none past its end.
///
/// # Errors
///
/// When the file is not on this phone or the store cannot be read.
pub fn read_part(node: &Node, path: &str, offset: u64, most: usize) -> Result<Vec<u8>, Failure> {
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    // The start of a file is asked for anew: it may be another version.
    let kept = last()
        .as_ref()
        .filter(|last| offset > 0 && last.home == node.home && last.path == path)
        .map(|last| Arc::clone(&last.layout));
    let layout = if let Some(layout) = kept {
        layout
    } else {
        let found = node.store.laid_out(path)?;
        let layout =
            Arc::new(found.ok_or_else(|| Failure::Usage(format!("{path} is not on this phone")))?);
        *last() = Some(Last {
            home: node.home.clone(),
            path: path.to_owned(),
            layout: Arc::clone(&layout),
        });
        layout
    };
    Ok(node.store.read_at(&layout, offset, most.min(MOST_READ))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        let (node, _) = Node::create(&home, "a passphrase", "camille").expect("node");
        (dir, node)
    }

    fn json(answer: Answer) -> serde_json::Value {
        serde_json::from_str(&answer.expect("answer")).expect("json")
    }

    /// Sabotage: list the trash; or say a photo let go of is here.
    #[test]
    fn the_photos_are_the_accounts_the_trash_and_the_documents_left_out() {
        let (_dir, node) = account();
        for path in [
            "a/IMG_20240229_101500.jpg",
            "a/IMG_20240301_101500.mp4",
            "a/notes.txt",
            "a/gone.jpg",
        ] {
            node.store.write_file(path, path.as_bytes()).expect("write");
        }
        node.store.flush_segment().expect("flush");
        super::super::trash_put(&node, "a/gone.jpg", 30).expect("trash");
        let listed = json(photos(&node, 0));
        let rows = listed["photos"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{listed}");
        assert_eq!(rows[0][0], "a/IMG_20240301_101500.mp4");
        assert_eq!((&rows[0][3], &rows[0][4]), (&1.into(), &1.into()));
        assert_eq!((&rows[1][3], &rows[1][4]), (&1.into(), &0.into()));
        assert_eq!(rows[1][2], 1_709_201_700, "2024-02-29 10:15, its own clock");
        assert_eq!(
            listed["months"],
            serde_json::json!([[202_403, 1], [202_402, 1]])
        );
        assert_eq!(rows[0].as_array().expect("row").len(), 6);
    }

    /// Sabotage: hand a part of the version read before; or fetch.
    #[test]
    fn a_photo_is_read_from_here_alone_and_as_it_is_now() {
        let (_dir, node) = account();
        node.store.write_file("a.jpg", b"first one").expect("write");
        assert_eq!(read_part(&node, "a.jpg", 0, 5).expect("read"), b"first");
        assert_eq!(read_part(&node, "a.jpg", 6, 50).expect("read"), b"one");
        node.store.write_file("a.jpg", b"second").expect("write");
        assert_eq!(read_part(&node, "a.jpg", 0, 50).expect("read"), b"second");
        assert!(read_part(&node, "b.jpg", 0, 5).is_err());
    }

    /// Sabotage: answer every file found, however many; or never list again.
    #[test]
    fn a_search_says_how_many_it_found_past_what_it_lists() {
        let (_dir, node) = account();
        for n in 0..=MOST_FOUND {
            node.store
                .write_file(&format!("Été/{n}.txt"), b"x")
                .expect("write");
        }
        node.store.write_file("hiver.txt", b"x").expect("write");
        let found = json(find(&node, "ete txt", true));
        assert_eq!(found["found"], MOST_FOUND + 1);
        assert_eq!(found["files"].as_array().expect("rows").len(), MOST_FOUND);
        assert_eq!(found["files"][0]["here"], true);
        assert_eq!(json(find(&node, " ", false))["found"], 0);
        node.store.write_file("été.md", b"x").expect("write");
        assert_eq!(json(find(&node, "ETE md", true))["found"], 1);
        find_over();
        node.store.write_file("printemps.md", b"x").expect("write");
        assert_eq!(json(find(&node, "printemps", false))["found"], 1);
    }
}
