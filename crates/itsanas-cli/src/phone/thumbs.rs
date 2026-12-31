//! The small pictures of a phone's Photos screen, made by the application from
//! what is on the phone and kept here between two openings.
//!
//! They are the person's photos all the same: sealed as every chunk of the
//! account is, under a name that says nothing of the photo, in the node's home,
//! so that they go with the account. Nothing sends them. A thumbnail lost is
//! made again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use itsanas_crypto::{ChunkId, ID_LEN};
use itsanas_node::Node;

use crate::shell::Failure;

/// Where they are, in the node's home.
pub const THUMBS: &str = "thumbs";

/// Where those of the photos this phone freed are, in the node's home: never
/// swept, as nothing here could make them again.
pub const PREVIEWS: &str = "previews";

/// What they may take together: about twenty thousand of them. Past it the ones
/// made first go.
pub const THUMBS_MOST: u64 = 256 * 1024 * 1024;

/// What one may take. The application makes them of some ten kilobytes.
pub const THUMB_MOST: usize = 64 * 1024;

const KEY_CHARS: usize = 24;

/// What the thumbnails of a home take, counted once and kept.
static TAKEN: Mutex<Option<(PathBuf, u64)>> = Mutex::new(None);

/// The name of the thumbnail of a content: the same whatever the file is
/// called, another once it is edited, and nothing without the account's key.
#[must_use]
pub fn key(node: &Node, content_hash: &[u8; 32]) -> String {
    let mut named = b"itsanas thumbnail of ".to_vec();
    named.extend_from_slice(content_hash);
    let mut key = node.user.chunk_id(&named).to_hex();
    key.truncate(KEY_CHARS);
    key
}

/// The application's word, before it becomes a file's name.
pub(super) fn checked(key: &str) -> Result<&str, Failure> {
    if key.len() == KEY_CHARS && key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(key)
    } else {
        Err(Failure::Usage("that is no thumbnail's name".to_owned()))
    }
}

/// Keep `picture` as the thumbnail `key`.
///
/// # Errors
///
/// When the name is none, the picture is too large, or the disk refuses it.
pub fn put(node: &Node, key: &str, picture: &[u8]) -> Result<(), Failure> {
    put_within(node, key, picture, THUMBS_MOST)
}

fn put_within(node: &Node, key: &str, picture: &[u8], most: u64) -> Result<(), Failure> {
    let failed = |error: &dyn std::fmt::Display| {
        Failure::Usage(format!("could not keep a thumbnail: {error}"))
    };
    let key = checked(key)?;
    if picture.is_empty() || picture.len() > THUMB_MOST {
        return Err(Failure::Usage("that is no thumbnail".to_owned()));
    }
    // Its name sealed with it: a file put under another's name is not shown.
    let mut inside = key.as_bytes().to_vec();
    inside.extend_from_slice(picture);
    let kept = closed(node, &inside)?;

    let dir = node.home.join(THUMBS);
    // Held for the write: a home is counted and swept by one at a time.
    let mut taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
    // Not with its parents: a home erased with its account stays erased.
    match fs::create_dir(&dir) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
            return Err(failed(&error));
        }
        _ => {}
    }
    let before = match taken.take() {
        Some((of, bytes)) if of == dir => bytes,
        _ => listed(&dir).iter().map(|(_, bytes, _)| bytes).sum(),
    };
    itsanas_store::whole::replace_quick(&dir, key, &kept).map_err(|e| failed(&e))?;
    let now = before + kept.len() as u64;
    let now = if now > most { sweep(&dir, most) } else { now };
    *taken = Some((dir, now));
    Ok(())
}

/// Forget what a content looks like: it is in a private folder now.
pub(crate) fn forget(node: &Node, content_hash: &[u8; 32]) {
    let key = key(node, content_hash);
    for dir in [THUMBS, PREVIEWS] {
        let _ = fs::remove_file(node.home.join(dir).join(&key));
    }
}

/// Set apart what the account's key opens of the files that went into a private
/// folder ([`itsanas_store::apart`]), and delete their small pictures here: but
/// of a content that another file still has.
pub(crate) fn keep_apart(node: &Node, now: u64) -> Result<(), Failure> {
    let went = itsanas_store::apart::keep_apart(&node.store, &node.vault, now)?;
    if went.is_empty() {
        return Ok(());
    }
    let files = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let live: std::collections::BTreeSet<[u8; 32]> =
        files.iter().map(|file| file.content_hash).collect();
    for content in went.iter().filter(|content| !live.contains(*content)) {
        forget(node, content);
    }
    Ok(())
}

/// The thumbnail `key`, or `None` when it is to be made: never made, swept, or
/// no longer readable, and then gone.
///
/// # Errors
///
/// When the name is none.
pub fn get(node: &Node, key: &str) -> Result<Option<Vec<u8>>, Failure> {
    let key = checked(key)?;
    for dir in [THUMBS, PREVIEWS] {
        let picture = read(node, &node.home.join(dir).join(key), key);
        if picture.is_some() {
            return Ok(picture);
        }
    }
    Ok(None)
}

fn read(node: &Node, path: &Path, key: &str) -> Option<Vec<u8>> {
    let kept = fs::read(path).ok()?;
    let opened = opened(node, &kept)
        .and_then(|inside| inside.strip_prefix(key.as_bytes()).map(<[u8]>::to_vec));
    if opened.is_none() {
        let _ = fs::remove_file(path);
    }
    opened
}

/// `clear` sealed with the account's key, as [`opened`] reads it.
pub(super) fn closed(node: &Node, clear: &[u8]) -> Result<Vec<u8>, Failure> {
    let (address, sealed) = node
        .user
        .seal_chunk(clear)
        .map_err(|error| Failure::Usage(format!("could not seal it: {error}")))?;
    let mut kept = address.as_bytes().to_vec();
    kept.extend_from_slice(&sealed);
    Ok(kept)
}

/// Whether the thumbnail `key` is on this phone.
pub(super) fn made(node: &Node, key: &str) -> bool {
    let kept = |dir: &str| node.home.join(dir).join(key).is_file();
    kept(THUMBS) || kept(PREVIEWS)
}

/// Keep the thumbnail `key` for as long as the account has its photo: the
/// photo leaves this phone. One never made is not, and the photo is a
/// placeholder until it is opened.
pub(super) fn keep_for_good(node: &Node, key: &str) {
    let previews = node.home.join(PREVIEWS);
    let _ = fs::create_dir(&previews);
    let _ = fs::copy(node.home.join(THUMBS).join(key), previews.join(key));
}

/// The account has no photo but those `keys` name: the pictures kept for good
/// of others go.
pub(super) fn forget_all_but(node: &Node, keys: &std::collections::BTreeSet<String>) {
    for (_, _, path) in listed(&node.home.join(PREVIEWS)) {
        let named = path.file_name().and_then(|name| name.to_str());
        if named.is_none_or(|name| !keys.contains(name)) {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn opened(node: &Node, kept: &[u8]) -> Option<Vec<u8>> {
    let (address, sealed) = kept.split_at_checked(ID_LEN)?;
    let address = ChunkId::from_slice(address).ok()?;
    node.user.open_chunk(&address, sealed).ok()
}

fn listed(dir: &Path) -> Vec<(SystemTime, u64, PathBuf)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            let made = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((made, meta.len(), entry.path()))
        })
        .collect()
}

/// Take the ones made first out until a tenth of the room is free again, so
/// that the next ones do not each sweep; what is left.
fn sweep(dir: &Path, most: u64) -> u64 {
    let mut kept = listed(dir);
    kept.sort();
    let mut bytes: u64 = kept.iter().map(|(_, bytes, _)| bytes).sum();
    for (_, size, path) in kept {
        if bytes <= most / 10 * 9 {
            break;
        }
        if fs::remove_file(path).is_ok() {
            bytes -= size;
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str) -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join(name);
        let (node, _) = Node::create(&home, "a passphrase", "camille").expect("node");
        (dir, node)
    }

    fn files(node: &Node) -> usize {
        listed(&node.home.join(THUMBS)).len()
    }

    /// A photo's thumbnail is the photo: nothing of it is on the disk in
    /// clear, not the picture, not which one it is. Sabotage: write it as it is.
    #[test]
    fn red_team_a_thumbnail_is_sealed_and_its_name_says_nothing() {
        let (_dir, node) = account("me");
        let (_other_dir, other) = account("other");
        let hash = [7; 32];
        let name = key(&node, &hash);
        assert_ne!(
            name,
            key(&other, &hash),
            "anybody can tell which photo it is"
        );
        let picture = b"a picture anybody would recognise";
        put(&node, &name, picture).expect("put");
        let kept = fs::read(node.home.join(THUMBS).join(&name)).expect("file");
        assert!(
            !kept.windows(9).any(|part| part == b"a picture"),
            "in clear"
        );
        assert_eq!(
            get(&node, &name).expect("get").as_deref(),
            Some(&picture[..])
        );
    }

    /// Sabotage: no name inside; or keep what does not open.
    #[test]
    fn red_team_a_thumbnail_cut_or_put_under_another_name_is_not_shown() {
        let (_dir, node) = account("me");
        let (one, two) = (key(&node, &[1; 32]), key(&node, &[2; 32]));
        put(&node, &one, b"one").expect("put");
        let dir = node.home.join(THUMBS);
        fs::copy(dir.join(&one), dir.join(&two)).expect("copy");
        assert_eq!(get(&node, &two).expect("get"), None);
        assert!(!dir.join(&two).exists(), "it would be read again each time");
        for cut in [0, 5, 40] {
            let whole = fs::read(dir.join(&one)).expect("read");
            fs::write(dir.join(&two), &whole[..cut]).expect("cut");
            assert_eq!(get(&node, &two).expect("get"), None, "{cut}");
        }
        assert_eq!(get(&node, &one).expect("get").as_deref(), Some(&b"one"[..]));
    }

    /// Sabotage: take the name as it comes.
    #[test]
    fn red_team_a_name_that_is_a_path_is_refused() {
        let (_dir, node) = account("me");
        for name in [
            "",
            "../config",
            "../../../../../../../../ab",
            "0123456789abcdef0123456/",
        ] {
            assert!(put(&node, name, b"x").is_err(), "{name}");
            assert!(get(&node, name).is_err(), "{name}");
        }
        let name = key(&node, &[1; 32]);
        assert!(put(&node, &name, &vec![0; THUMB_MOST + 1]).is_err());
        assert!(put(&node, &name, b"").is_err());
        assert_eq!(files(&node), 0);
    }

    /// Sabotage: never sweep; or sweep the ones made last.
    #[test]
    fn the_thumbnails_stay_within_their_room_the_first_made_going() {
        let (_dir, node) = account("me");
        let old = SystemTime::now() - std::time::Duration::from_secs(1_000);
        let names: Vec<String> = (0..20).map(|n| key(&node, &[n; 32])).collect();
        for (n, name) in names.iter().enumerate() {
            put_within(&node, name, &[1; 1_000], 11_000).expect("put");
            let made = old + std::time::Duration::from_secs(n as u64);
            fs::File::options()
                .write(true)
                .open(node.home.join(THUMBS).join(name))
                .and_then(|file| file.set_modified(made))
                .expect("date");
        }
        let bytes: u64 = listed(&node.home.join(THUMBS))
            .iter()
            .map(|(_, bytes, _)| bytes)
            .sum();
        assert!((5_000..=11_000).contains(&bytes), "{bytes}");
        assert!(get(&node, &names[19]).expect("get").is_some());
        assert_eq!(get(&node, &names[0]).expect("get"), None);
    }

    /// Sabotage: make the home with the folder.
    #[test]
    fn a_thumbnail_does_not_bring_an_erased_home_back() {
        let (_dir, node) = account("me");
        let name = key(&node, &[1; 32]);
        let mut gone = node;
        gone.home = gone.home.join("erased");
        assert!(put(&gone, &name, b"one").is_err());
        assert!(!gone.home.exists());
    }
}
