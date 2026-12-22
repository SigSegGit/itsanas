//! Getting a file of the account out of the store, fetched first when this
//! machine does not hold it: what `itsanas get`, a phone's `get` and freeing
//! share. The content goes a chunk at a time: a 4 GB video must not need 4 GB
//! of memory, in a phone's app or in a small computer's daemon.

use std::collections::BTreeSet;
use std::path::Path;

use itsanas_net::session;
use itsanas_store::FileEntry;

use crate::error::{CliError, Result};
use crate::files::host_targets;
use crate::node::Node;
use crate::rounds::{connect, targets};

/// The entry of `path` when every one of its chunks is on this device.
fn whole_here(node: &Node, path: &str) -> Result<Option<FileEntry>> {
    Ok(node
        .store
        .stat(path)?
        .filter(|entry| entry.chunks.iter().all(|chunk| node.store.has_chunk(chunk))))
}

/// Have the whole of `path` here, fetched when it is not.
///
/// Not here does not mean not yours: a device with a storage budget, or one
/// that synced over a metered link, knows about files it has not downloaded.
/// `nobody` is what the shell says when no machine is known to ask.
pub(crate) fn here(node: &Node, path: &str, nobody: &str) -> Result<FileEntry> {
    if let Some(entry) = whole_here(node, path)? {
        return Ok(entry);
    }
    fetch(node, path, nobody)?;
    whole_here(node, path)?.ok_or_else(|| CliError::Usage(format!("no such file: {path}")))
}

/// Write `path` to `destination`, fetched first when it is not here; its size.
pub(crate) fn get_into(node: &Node, path: &str, destination: &Path, nobody: &str) -> Result<u64> {
    let entry = here(node, path, nobody)?;
    write_out(node, path, destination)?;
    Ok(entry.size)
}

/// Write `path`, all of it here, to `destination`: streamed into a temporary
/// file beside it, renamed over it only once the whole content matched its
/// hash, so a failure leaves what was there and nothing half written.
fn write_out(node: &Node, path: &str, destination: &Path) -> Result<()> {
    let unwritable = |error: &dyn std::fmt::Display| {
        CliError::Usage(format!(
            "could not write {}: {error}",
            destination.display()
        ))
    };
    let there = std::fs::metadata(destination).ok();
    if there.as_ref().is_some_and(|there| !there.is_file()) {
        // A device or a pipe: nothing to rename over.
        let out = std::fs::File::create(destination).map_err(|e| unwritable(&e))?;
        node.store.read_stream(path, std::io::BufWriter::new(out))?;
        return Ok(());
    }
    // A link is followed, as writing through it would.
    let target = match there {
        Some(_) => std::fs::canonicalize(destination).map_err(|e| unwritable(&e))?,
        None => destination.to_owned(),
    };
    let beside = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = beside_it(beside, there.as_ref()).map_err(|e| unwritable(&e))?;
    node.store
        .read_stream(path, std::io::BufWriter::new(temporary.as_file_mut()))?;
    temporary.persist(&target).map_err(|e| unwritable(&e))?;
    Ok(())
}

/// The temporary file, readable by whoever could read the one it replaces;
/// a new file is what any program creates, and not this person's alone.
#[cfg(unix)]
fn beside_it(
    dir: &Path,
    replaced: Option<&std::fs::Metadata>,
) -> std::io::Result<tempfile::NamedTempFile> {
    use std::os::unix::fs::PermissionsExt as _;
    let Some(replaced) = replaced else {
        return unfinished()
            .permissions(std::fs::Permissions::from_mode(0o666))
            .tempfile_in(dir);
    };
    let file = unfinished().tempfile_in(dir)?;
    let mode = replaced.permissions().mode() & 0o777;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(mode))?;
    Ok(file)
}

#[cfg(not(unix))]
fn beside_it(
    dir: &Path,
    _replaced: Option<&std::fs::Metadata>,
) -> std::io::Result<tempfile::NamedTempFile> {
    unfinished().tempfile_in(dir)
}

/// A name the synced folder passes over: a `get` into it that is killed leaves
/// half a file there, which went to every machine.
fn unfinished() -> tempfile::Builder<'static, 'static> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".itsanas-get-").suffix(".part");
    builder
}

/// Fetch exactly the chunks of `path`, from the first machine that has them:
/// opening one document must not pull somebody's photo library.
fn fetch(node: &Node, path: &str, nobody: &str) -> Result<()> {
    let Some(chunks) = itsanas_store::chunks_for(&node.store, &node.vault, path)? else {
        return Err(CliError::Usage(format!("no such file: {path}")));
    };
    let wanted: BTreeSet<_> = chunks.into_iter().collect();

    // The account's machines, then the hosts of other accounts the coordinator
    // names, which keep its chunks too: the coordinator is asked only once
    // every machine of the account was tried.
    let mut known = targets(node)
        .into_iter()
        .chain(std::iter::once_with(|| host_targets(node)).flatten())
        .peekable();
    if known.peek().is_none() {
        return Err(CliError::Usage(format!(
            "{path} is in this account and not on this device, and {nobody}"
        )));
    }
    // A machine that answered and did not serve them is not asked again at
    // its other addresses.
    let mut asked = BTreeSet::new();
    for (target, pinned) in known {
        if pinned.is_some_and(|device| asked.contains(&device)) {
            continue;
        }
        let Ok(mut client) = connect(node, &target, pinned) else {
            continue;
        };
        asked.insert(client.peer_device());
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        if session::fetch_only(&node.store, &node.vault, &mut client, &wanted).is_ok()
            && whole_here(node, path)?.is_some()
        {
            // Beside the file, which may be going to standard output.
            eprintln!("fetched {path} from {target}");
            return Ok(());
        }
    }
    Err(CliError::Usage(format!(
        "{path} is in this account and no machine that is up would serve it. It is still listed; try again when one is up."
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a `get` cut short leaves in the synced folder is never sent.
    /// Sabotage: the name `tempfile` gives by default.
    #[test]
    fn red_team_a_half_written_get_is_not_synced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let there = std::fs::metadata(dir.path()).expect("meta");
        for replaced in [None, Some(&there)] {
            let file = beside_it(dir.path(), replaced).expect("temporary");
            let name = file.path().file_name().expect("name").to_string_lossy();
            assert!(
                itsanas_folder::scan::is_ignored(&name),
                "{name} would be synced"
            );
        }
    }

    /// A file written out takes the place of the old one whole: what was open
    /// or linked elsewhere keeps the old bytes, so a write cut short (a full
    /// disk) never leaves half a file there. Sabotage: write straight over the
    /// destination.
    #[test]
    fn red_team_a_file_got_back_replaces_the_old_one_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        let (node, _) = Node::create(&home, "a passphrase", "camille").expect("node");
        node.store.write_file("a.txt", b"new").expect("write");
        let (out, other) = (dir.path().join("out.txt"), dir.path().join("other.txt"));
        std::fs::write(&out, "old").expect("old");
        std::fs::hard_link(&out, &other).expect("link");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::Permissions::from_mode(0o640);
            std::fs::set_permissions(&out, mode).expect("mode");
        }

        assert_eq!(get_into(&node, "a.txt", &out, "").expect("get"), 3);

        assert_eq!(std::fs::read(&out).expect("read"), b"new");
        assert_eq!(
            std::fs::read(&other).expect("read"),
            b"old",
            "the old file was written over in place"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&out).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o640, "who may read the file changed");
        }
    }
}
