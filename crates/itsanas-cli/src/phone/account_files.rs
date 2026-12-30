//! A phone's files: fetched, added, renamed, an earlier version brought back,
//! and listed, the trash hidden.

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
    let name = itsanas_store::path::holdable(name.rsplit(['/', '\\']).next().unwrap_or(name));
    let taken: std::collections::BTreeSet<String> =
        itsanas_store::catalogue(&node.store, &node.vault)?
            .files
            .iter()
            .map(|known| known.path.split('/').next().unwrap_or_default())
            .map(str::to_lowercase)
            .collect();
    let dot = name.rfind('.').filter(|dot| *dot > 0).unwrap_or(name.len());
    let others = (2..).map(|n| format!("{} ({n}){}", &name[..dot], &name[dot..]));
    let free = std::iter::once(name.clone())
        .chain(others)
        .find(|name| !taken.contains(&name.to_lowercase()));
    put_file(node, &free.unwrap_or(name), source)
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
    let renamed = itsanas_store::rename_known(&node.store, &node.vault, from, to)?;
    let answer = moved(renamed, from)?;
    itsanas_store::always::renamed(node.store.root(), from, to)
        .map_err(|error| Failure::Usage(error.to_string()))?;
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
    let files: Vec<_> = files.iter().map(|file| row(file, &originals)).collect();
    Ok(serde_json::json!({ "files": files, "complete": complete }).to_string())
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
        })
        .collect();
    let level = crate::file_tree::level(&entries, folder);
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
        assert!(paths(&node).contains(&"c.txt".to_owned()));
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
}
