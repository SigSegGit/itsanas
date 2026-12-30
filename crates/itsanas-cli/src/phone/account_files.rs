//! A phone's files: fetched, added, renamed, an earlier version brought back,
//! and listed, the trash hidden.

use std::collections::BTreeSet;

use itsanas_node::Node;
use itsanas_store::catalogue::Known;

use super::photos::row;
use super::purged_trash;
use crate::phone_folder::Originals;
use crate::shell::{Answer, Failure, NO_MACHINE_YET};
use crate::trash;

/// What a phone's `get` answers, for every phone shell.
pub fn get_file(node: &Node, path: &str, destination: &str) -> Answer {
    let bytes = crate::fetching::get_into(node, path, destination.as_ref(), NO_MACHINE_YET)?;
    Ok(serde_json::json!({ "bytes": bytes }).to_string())
}

/// How old the account's other pledges may be before a write asks again. So a
/// file added offline waits on a connect timeout once an hour, not every time.
pub const PLEDGES_FRESH_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// Bring what the account's other machines pledge up to date, if it is old:
/// without it a phone is held to the joining allowance for the whole account,
/// however much the owner's other machines lend. Written back unchanged when the
/// coordinator could not say, so the file's age is when this last asked.
pub fn refresh_old_pledges(node: &Node, now: std::time::SystemTime) {
    if Node::others_pledged_age(&node.home, now).is_some_and(|age| age < PLEDGES_FRESH_FOR) {
        return;
    }
    if !matches!(
        itsanas_node::coordinator::refresh_others_pledged(node),
        Ok(Some(_))
    ) {
        let _ = node.remember_others_pledged(Node::others_pledged(&node.home));
    }
}

/// What a phone's `put` answers, for every phone shell. The name is the one the
/// file had in whatever application it came from, and goes in as every machine
/// can hold it.
pub fn put_file(node: &Node, path: &str, source: &str) -> Answer {
    let path = itsanas_store::path::holdable(path);
    let entry = write_file(node, &path, source, None)?;
    node.store.flush_segment()?;

    Ok(serde_json::json!({
        "path": path,
        "bytes": entry.size,
        "chunks": entry.chunks.len(),
    })
    .to_string())
}

/// [`put_file`] at the top of the account for a file another application gave,
/// under a name no file has: it was picked nowhere near the one of the same
/// name, and took its place on every machine.
pub fn put_beside(node: &Node, name: &str, source: &str) -> Answer {
    // One at a time: two of one name shared together are two files.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    put_file(node, &free_path(node, "", name)?, source)
}

/// Where `name` goes in `folder`, the top of the account when it is empty, for
/// something new there: under a name every machine can hold, and none a file or
/// a folder has, in the trash or not. "name (2)" beside "name".
///
/// # Errors
///
/// When the store cannot be read.
pub fn free_path(node: &Node, folder: &str, name: &str) -> Result<String, Failure> {
    let folder = folder.trim_matches('/');
    Ok(free_among(&mut names_in(node, folder)?, folder, name))
}

/// The names the files and the folders of `folder` have, in small letters, in
/// the trash or not.
fn names_in(node: &Node, folder: &str) -> Result<BTreeSet<String>, Failure> {
    let inside = |path: &str| match folder {
        "" => format!("/{path}"),
        folder => path.strip_prefix(folder).unwrap_or_default().to_owned(),
    };
    let known = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let made = itsanas_store::made::list(node.store.root());
    let paths = known.iter().map(|known| &known.path).chain(&made);
    Ok(paths
        .filter_map(|path| {
            let within = inside(path);
            let name = within.strip_prefix('/')?.split('/').next()?;
            Some(name.to_lowercase())
        })
        .collect())
}

/// [`free_path`] among the names `taken` in `folder`, one of them from now on.
fn free_among(taken: &mut BTreeSet<String>, folder: &str, name: &str) -> String {
    let place = |name: &str| match folder {
        "" => itsanas_store::path::holdable(name),
        folder => itsanas_store::path::holdable(&format!("{folder}/{name}")),
    };
    // As it will be there: a name Windows cannot hold is given another.
    let whole = place(name.rsplit(['/', '\\']).next().unwrap_or(name));
    let name = whole.rsplit('/').next().unwrap_or(&whole);
    let dot = name.rfind('.').filter(|dot| *dot > 0).unwrap_or(name.len());
    let others = (2..).map(|n| format!("{} ({n}){}", &name[..dot], &name[dot..]));
    let free = std::iter::once(name.to_owned())
        .chain(others)
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_else(|| name.to_owned());
    taken.insert(free.to_lowercase());
    place(&free)
}

/// Make the folder `path` on this phone, empty until a file is in it: what is
/// there already is opened, and a file of that name refused.
pub fn new_folder(node: &Node, path: &str) -> Answer {
    let path = itsanas_store::path::holdable(path.trim().trim_matches('/'));
    let same = |other: &str| other.to_lowercase() == path.to_lowercase();
    let files = shown(node)?.0;
    let made = itsanas_store::made::list(node.store.root());
    if let Some(file) = files.iter().find(|file| same(&file.path)) {
        return Err(Failure::Usage(format!(
            "{} is already a file of the account",
            file.path
        )));
    }
    // One a file goes through, or made here: whatever its letters, it is that one.
    let folders = files
        .iter()
        .map(|file| &file.path)
        .flat_map(|path| path.match_indices('/').map(|(at, _)| &path[..at]));
    let there = folders
        .chain(made.iter().map(String::as_str))
        .find(|folder| same(folder));
    if let Some(folder) = there {
        return Ok(serde_json::json!({ "path": folder }).to_string());
    }
    itsanas_store::made::add(node.store.root(), &path)?;
    Ok(serde_json::json!({ "path": path }).to_string())
}

/// Write `source` at `path`, without sealing the segment: a caller that writes
/// many files seals once, so a first run of thousands of photos is not
/// thousands of segments (issue 93). A file written again under a path in the
/// trash leaves the trash: the person just put it back.
///
/// `made` is when the file was made, when that is known
/// ([`itsanas_store::Store::write_stream_dated`]).
///
/// # Errors
///
/// When `source` cannot be read, the account has no room, or the store or the
/// trash cannot be written.
pub fn write_file(
    node: &Node,
    path: &str,
    source: &str,
    made: Option<u64>,
) -> Result<itsanas_store::FileEntry, Failure> {
    let file = std::fs::File::open(source)
        .map_err(|error| Failure::Usage(format!("could not read {source}: {error}")))?;
    let incoming = file
        .metadata()
        .map_err(|error| Failure::Usage(format!("could not read {source}: {error}")))?
        .len();
    refresh_old_pledges(node, std::time::SystemTime::now());
    node.bound_writes()?;
    node.store.check_room(path, incoming)?;
    let entry = node.store.write_stream_dated(path, file, made)?;
    trash::put_again(node, path)?;
    Ok(entry)
}

/// Give a file a new name, or a folder a new place, on every machine: what a
/// phone's Rename does. A file the phone has not downloaded moves too. A name
/// taken, a file in the trash or nothing at the old name is a sentence for the
/// person, and nothing moved.
pub fn rename(node: &Node, from: &str, to: &str) -> Answer {
    use itsanas_store::{Renamed, made};
    let failed = |error: std::io::Error| Failure::Usage(error.to_string());
    let renamed = itsanas_store::rename_known(&node.store, &node.vault, from, to)?;
    let is_made = made::list(node.store.root()).contains(from.trim_matches('/'));
    let answer = match renamed {
        // Made here and empty still: its name alone changes, to one nothing has.
        Renamed::NoSuchFile if is_made => {
            itsanas_store::path::validate(to)?;
            let (folder, name) = to.rsplit_once('/').unwrap_or(("", to));
            // The same letters in another case are its own name still.
            if to.to_lowercase() != from.to_lowercase() && free_path(node, folder, name)? != to {
                return Err(Failure::Usage(format!(
                    "{to} is taken, or no machine could hold that name"
                )));
            }
            itsanas_store::always::renamed(node.store.root(), from, to).map_err(failed)?;
            Ok(serde_json::json!({ "moved": 0 }).to_string())
        }
        renamed => moved(renamed, from),
    }?;
    made::renamed(node.store.root(), from, to).map_err(failed)?;
    Ok(answer)
}

/// Move several files into `folder`, the top of the account when it is empty,
/// on every machine: all of them, or none and why.
pub fn move_into(node: &Node, paths: &[String], folder: &str) -> Answer {
    let folder = folder.trim().trim_matches('/');
    let answer = moved(
        itsanas_store::move_into(&node.store, &node.vault, paths, folder)?,
        paths.first().map_or("", String::as_str),
    )?;
    for path in paths {
        let name = path.rsplit('/').next().unwrap_or(path);
        let to = format!("{folder}/{name}");
        itsanas_store::always::renamed(node.store.root(), path, &to)
            .map_err(|error| Failure::Usage(error.to_string()))?;
    }
    Ok(answer)
}

/// Copy files, and folders with all that is below them, into `folder`, the top
/// of the account when it is empty: each under its own name, or "name (2)"
/// where that one is taken. Nothing is read or sent again, so a file that is
/// not on this phone is copied too.
pub fn copy_into(node: &Node, paths: &[String], folder: &str) -> Answer {
    let folder = folder.trim().trim_matches('/');
    let files = shown(node)?.0;
    let made = itsanas_store::made::list(node.store.root());
    let mut taken = names_in(node, folder)?;
    let (mut pairs, mut folders, mut bytes) = (Vec::new(), Vec::new(), 0u64);
    for path in paths.iter().map(|path| path.trim_matches('/')) {
        let below = format!("{path}/");
        let under = |other: &str| other == path || other.starts_with(&below);
        let copied: Vec<&Known> = files.iter().filter(|file| under(&file.path)).collect();
        let empty: Vec<&String> = made.iter().filter(|made| under(made)).collect();
        if copied.is_empty() && empty.is_empty() {
            return Err(Failure::Usage(format!("{path} is not in the account")));
        }
        let to = free_among(&mut taken, folder, path);
        let new = |old: &str| format!("{to}{}", &old[path.len()..]);
        bytes = copied
            .iter()
            .fold(bytes, |sum, file| sum.saturating_add(file.size));
        pairs.extend(
            copied
                .iter()
                .map(|file| (file.path.clone(), new(&file.path))),
        );
        folders.extend(empty.into_iter().map(|made| new(made)));
    }
    if let Some((_, first)) = pairs.first() {
        refresh_old_pledges(node, std::time::SystemTime::now());
        node.bound_writes()?;
        node.store.check_room(first, bytes)?;
    }
    let asked: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(old, new)| (old.as_str(), new.as_str()))
        .collect();
    let named = itsanas_store::catalogue::keep_beside_many(&node.store, &node.vault, &asked)?;
    node.store.flush_segment()?;
    for folder in &folders {
        itsanas_store::made::add(node.store.root(), folder)?;
    }
    if named.len() < pairs.len() {
        return Err(Failure::Usage(format!(
            "{} of {} files were copied; the others changed meanwhile",
            named.len(),
            pairs.len()
        )));
    }
    Ok(serde_json::json!({ "copied": named.len() }).to_string())
}

fn moved(renamed: itsanas_store::Renamed, from: &str) -> Answer {
    use itsanas_store::Renamed;
    match renamed {
        Renamed::Moved(count) => Ok(serde_json::json!({ "moved": count }).to_string()),
        Renamed::NoSuchFile => Err(Failure::Usage(format!("{from} is not in the account"))),
        Renamed::Taken(name) => Err(Failure::Usage(format!(
            "{name} is already a file of the account; nothing moved"
        ))),
        Renamed::InTrash(name) => Err(Failure::Usage(format!(
            "{name} is in the trash; put it back first"
        ))),
    }
}

/// Every version of `path` the account knows, newest first, for a phone's
/// Versions list: when, how big, whether it is the file now, whether this phone
/// can bring it back, and whether this phone wrote it.
pub fn versions_of(node: &Node, path: &str) -> Answer {
    let mine = node.store.device_id();
    let listed: Vec<serde_json::Value> = itsanas_store::versions(&node.store, &node.vault, path)?
        .into_iter()
        .map(|version| {
            serde_json::json!({
                "modified": version.recorded_unix,
                "size": version.size,
                "current": version.current,
                "here": version.here,
                "mine": version.author == mine,
                "id": version.id(),
            })
        })
        .collect();
    Ok(serde_json::json!({ "versions": listed }).to_string())
}

/// Make the version of `path` named `id` (its `id` in [`versions_of`]) the
/// file again, on every machine. One not on this phone is fetched first from a
/// machine of the account that holds it; none answering, or no version of that
/// name any more, is a sentence.
pub fn bring_back(node: &Node, path: &str, id: &str) -> Answer {
    let Some(here) = itsanas_store::versions(&node.store, &node.vault, path)?
        .iter()
        .find(|version| version.id() == id)
        .map(|version| version.here)
    else {
        return Err(Failure::Usage(
            "that version is no longer listed; look at the versions again".to_owned(),
        ));
    };
    if !here {
        crate::fetch_version_here(node, path, id);
    }
    if itsanas_store::bring_back_version(&node.store, &node.vault, path, id)? {
        Ok("{}".to_owned())
    } else {
        Err(Failure::Usage(
            "no machine of this account that answered holds that version; try again when the one that wrote it is up"
                .to_owned(),
        ))
    }
}

/// The account's files as a phone lists them, the trash hidden, and whether
/// they are all known.
pub(crate) fn shown(node: &Node) -> Result<(Vec<Known>, bool), Failure> {
    let hidden = purged_trash(node)?;
    let mut listing = itsanas_store::catalogue(&node.store, &node.vault)?;
    listing
        .files
        .retain(|file| !hidden.contains_key(&file.path));
    Ok((listing.files, listing.complete))
}

/// Every file of the account, the trash hidden: what a phone's `list` answers.
pub fn list_all(node: &Node) -> Answer {
    let (files, complete) = shown(node)?;
    let originals = Originals::of(&node.home);
    let always = itsanas_store::always::list(node.store.root());
    let row = |file| row(file, &originals, &always);
    let files: Vec<_> = files.iter().map(row).collect();
    Ok(serde_json::json!({ "files": files, "complete": complete }).to_string())
}

/// One file as [`list_at`] says it: `{"files": [row]}`, none when the account
/// has none there. What another application asks about a file must not cost the
/// reading of the whole account.
pub fn file_at(node: &Node, path: &str) -> Answer {
    let known = itsanas_store::known_at(&node.store, &node.vault, path)?;
    let hidden = purged_trash(node)?;
    let originals = Originals::of(&node.home);
    let always = itsanas_store::always::list(node.store.root());
    let files: Vec<_> = known
        .iter()
        .filter(|file| !hidden.contains_key(&file.path))
        .map(|file| {
            let mut shown = row(file, &originals, &always);
            shown["look"] = super::photos::look(node, &file.path, &file.content_hash).into();
            shown
        })
        .collect();
    Ok(serde_json::json!({ "files": files }).to_string())
}

/// One folder of the account, the trash hidden: what a phone's `listAt` answers.
pub fn list_at(node: &Node, folder: &str) -> Answer {
    let originals = Originals::of(&node.home);
    let always = itsanas_store::always::list(node.store.root());
    let kept = |path: &str| itsanas_store::always::by(&always, path);
    let entries: Vec<_> = shown(node)?
        .0
        .into_iter()
        .map(|file| crate::file_tree::Entry {
            here: file.presence == itsanas_store::Presence::Local,
            on_phone: originals.holding(&file).map(ToOwned::to_owned),
            path: file.path,
            size: file.size,
            modified_unix: file.modified_unix,
            content_hash: file.content_hash,
        })
        .collect();
    let made = itsanas_store::made::list(node.store.root());
    let level = crate::file_tree::level(&entries, &made, folder);
    Ok(serde_json::json!({
        "at": level.at,
        "folders": level.folders.iter().map(|folder| serde_json::json!({
            "name": folder.name,
            "path": folder.path,
            "files": folder.files,
            "size": folder.size,
            "notHere": folder.not_here,
            // The entry that keeps it here: itself, or a folder above it.
            "always": kept(&folder.path),
        })).collect::<Vec<_>>(),
        "files": level.files.iter().map(|file| serde_json::json!({
            "path": file.path,
            "size": file.size,
            "modified": file.modified_unix,
            "here": file.here,
            "onPhone": file.on_phone,
            "always": kept(&file.path),
            "look": super::photos::look(node, &file.path, &file.content_hash),
        })).collect::<Vec<_>>(),
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(paths: &[&str]) -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        for path in paths {
            node.store.write_file(path, path.as_bytes()).expect("write");
        }
        (dir, node)
    }

    fn paths(node: &Node) -> Vec<String> {
        let files = shown(node).expect("list").0;
        files.into_iter().map(|file| file.path).collect()
    }

    /// Files of several folders go into one, new or not, or none of them does:
    /// a name taken there, or the same name twice, would lose a file. Sabotage:
    /// do not look for the same name twice.
    #[test]
    fn files_move_together_into_a_folder_or_not_at_all() {
        let (_dir, node) = node(&["a.txt", "Old/b.txt", "Old/a.txt", "New/c.txt"]);
        let go = |paths: &[&str], folder: &str| {
            let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            move_into(&node, &paths, folder)
        };
        let before = paths(&node);
        go(&["a.txt", "Old/a.txt"], "New").expect_err("two files of one name");
        go(&["Old/b.txt", "Old/a.txt"], "").expect_err("a.txt is there");
        go(&["a.txt", "gone.txt"], "New").expect_err("one is not in the account");
        assert_eq!(paths(&node), before, "some moved all the same");

        go(&["a.txt", "Old/b.txt", "New/c.txt"], "/New/").expect("together");
        assert_eq!(
            paths(&node),
            ["New/a.txt", "New/b.txt", "New/c.txt", "Old/a.txt"]
        );
        go(&["New/c.txt"], "").expect("to the top");
        node.store.write_file("Old/C.TXT", b"c").expect("write");
        go(&["Old/C.TXT"], "").expect_err("one name for a Windows folder");
        assert!(paths(&node).contains(&"c.txt".to_owned()));
    }

    /// A copy is a second file: the first is left alone, a name that is taken
    /// is not written over, and a folder comes with all that is below it, the
    /// empty ones too. Sabotage: copy onto the name as it is.
    #[test]
    fn red_team_a_copy_takes_the_place_of_nothing() {
        let (_dir, node) = node(&["a.txt", "trip/a.txt", "trip/day 1/b.txt"]);
        new_folder(&node, "trip/later").expect("made");
        let copy = |paths: &[&str], folder: &str| {
            let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            copy_into(&node, &paths, folder)
        };
        copy(&["a.txt", "trip"], "").expect("beside themselves");
        assert_eq!(
            paths(&node),
            [
                "a (2).txt",
                "a.txt",
                "trip (2)/a.txt",
                "trip (2)/day 1/b.txt",
                "trip/a.txt",
                "trip/day 1/b.txt"
            ]
        );
        let made = itsanas_store::made::list(node.store.root());
        assert!(made.contains("trip (2)/later"), "{made:?}");
        // A folder into itself holds what it held when it was asked.
        copy(&["trip", "a.txt"], "trip").expect("into itself");
        assert!(paths(&node).contains(&"trip/trip/day 1/b.txt".to_owned()));
        assert!(paths(&node).contains(&"trip/a (2).txt".to_owned()));
        // Two of one name, asked together.
        copy(&["a.txt", "trip/a.txt"], "both").expect("two of one name");
        for (path, held) in [("both/a.txt", "a.txt"), ("both/a (2).txt", "trip/a.txt")] {
            let read = |path: &str| node.store.read_file(path).expect("read").expect("a file");
            assert_eq!(read(path), read(held), "{path}");
        }
        let before = paths(&node);
        copy(&["a.txt", "nowhere.txt"], "new").expect_err("one is not there");
        assert_eq!(paths(&node), before, "nothing is copied by halves");
    }

    /// A folder deleted takes what is below it to the trash and nothing that
    /// only begins like it. Sabotage: compare without the slash.
    #[test]
    fn a_folder_deleted_takes_what_is_below_it_and_nothing_else() {
        let (_dir, node) = node(&["Trip/a.jpg", "Trip/day/b.jpg", "Trip-old/c.jpg", "Trip.txt"]);
        super::super::trash_put_folder(&node, "Trip").expect("delete");
        assert_eq!(paths(&node), ["Trip-old/c.jpg", "Trip.txt"]);
        let trash = itsanas_store::deletion::shared(&node.store, &node.vault).expect("trash");
        assert_eq!(trash.len(), 2, "what was deleted cannot be restored");
    }

    /// Something new in a folder takes the place of nothing there: a file, a
    /// folder, one made here, one in the trash. Sabotage: look at the files
    /// alone; or at the whole account.
    #[test]
    fn what_is_new_in_a_folder_takes_a_name_nothing_there_has() {
        let (_dir, node) = node(&["Trip/a.txt", "Trip/day/b.txt", "Trip-old/c.txt", "note.txt"]);
        new_folder(&node, "/Trip/Rome/").expect("a new folder");
        super::super::trash_put_many(&node, &["Trip/a.txt".to_owned()]).expect("trash");
        let free = |folder: &str, name: &str| free_path(&node, folder, name).expect("free");
        assert_eq!(free("Trip", "A.txt"), "Trip/A (2).txt");
        assert_eq!(free("Trip", "day"), "Trip/day (2)");
        assert_eq!(free("Trip", "rome"), "Trip/rome (2)");
        assert_eq!(free("Trip", "c.txt"), "Trip/c.txt");
        assert_eq!(free("Trip", "../note.txt"), "Trip/note.txt");
        assert_eq!(free("", "note.txt"), "note (2).txt");
        assert_ne!(free("", "notes."), "notes.", "a name Windows cannot hold");
    }

    /// One file asked about alone is what its folder says of it, and none once it
    /// is in the trash; where a delete is for good, whatever says so, another
    /// application makes none. Sabotage: look at the mode alone.
    #[test]
    fn red_team_another_application_deletes_nothing_for_good() {
        let (_dir, node) = node(&["a.jpg", "Trip/b.txt"]);
        let rows = |answer: String| {
            let answer: serde_json::Value = serde_json::from_str(&answer).expect("JSON");
            answer["files"].as_array().expect("files").clone()
        };
        itsanas_store::always::add(node.store.root(), "a.jpg").expect("always");
        let (alone, listed, all) = (
            rows(file_at(&node, "a.jpg").expect("one")),
            rows(list_at(&node, "").expect("folder")),
            rows(list_all(&node).expect("all")),
        );
        assert_eq!(all[1]["always"], "a.jpg", "it would be asked to go");
        for field in [
            "path", "size", "modified", "here", "look", "onPhone", "always",
        ] {
            assert_eq!(alone[0][field], listed[0][field], "{field}");
        }
        itsanas_store::trash::set_days(node.store.root(), 0).expect("no trash");
        let outside = |path, folder| super::super::trash_put_from_outside(&node, path, folder);
        outside("a.jpg", false).expect_err("deleted for good");
        outside("Trip", true).expect_err("a folder deleted for good");
        assert_eq!(rows(list_all(&node).expect("list")).len(), 2);
        itsanas_store::trash::set_days(node.store.root(), 30).expect("a trash");
        outside("a.jpg", false).expect("to the trash");
        assert_eq!(rows(file_at(&node, "a.jpg").expect("one")).len(), 0);
    }

    /// A folder made on a phone is listed, renamed and deleted empty, and one
    /// deleted says which files went, so that they can come back. Sabotage:
    /// leave the folder made in the record when it is deleted.
    #[test]
    fn a_folder_made_here_lives_and_goes_as_any_other() {
        let (_dir, node) = node(&["note.txt", "Rome/a.txt"]);
        let folders = || -> Vec<String> {
            let answer = list_at(&node, "").expect("list");
            let level: serde_json::Value = serde_json::from_str(&answer).expect("JSON");
            let folders = level["folders"].as_array().expect("folders").iter();
            folders
                .map(|folder| folder["path"].as_str().expect("path").to_owned())
                .collect()
        };
        new_folder(&node, "note.txt").expect_err("a file has that name");
        new_folder(&node, "Trip").expect("new");
        assert_eq!(folders(), ["Rome", "Trip"]);
        rename(&node, "Trip", "../out").expect_err("out of the account");
        rename(&node, "Trip", "note.txt").expect_err("a file has that name");
        rename(&node, "Trip", "Rome").expect_err("another folder has that name");
        rename(&node, "Trip", "trip").expect("in other letters");
        rename(&node, "trip", "Trip").expect("and back");
        rename(&node, "Trip", "Oslo").expect("rename");
        assert_eq!(folders(), ["Oslo", "Rome"]);
        super::super::trash_put_folder(&node, "Oslo").expect("delete");
        assert_eq!(folders(), ["Rome"], "an empty folder cannot be deleted");
        let there = new_folder(&node, "rome").expect("there already");
        assert_eq!(
            there, "{\"path\":\"Rome\"}",
            "a second folder in other letters"
        );
        let gone = super::super::trash_put_folder(&node, "Rome").expect("delete");
        assert!(
            gone.contains("\"Rome/a.txt\""),
            "nothing says what to bring back: {gone}"
        );
        assert_eq!(folders(), Vec::<String>::new());
    }
}
