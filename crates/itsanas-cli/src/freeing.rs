//! Files that need not stay on this machine (HANDOVER §8 11).
//!
//! Freeing a file of the synced folder takes its plain copy off the folder
//! ([`itsanas_folder::Folder::free`]); this machine's sealed copy goes too once
//! the account's other machines have proved they hold it, and one of them says
//! so then ([`Going::release`]), now or on a later round. Keeping it here again fetches it
//! back when nothing is left on this machine. One module for the command, the
//! page and the daemon, so the three cannot disagree on what freeing means.
//!
//! [`Going::release`]: itsanas_store::Going::release

use itsanas_node::Node;
use itsanas_store::catalogue::{Known, Presence};
use itsanas_store::{Going, Release, freed, search::Names};
use serde_json::json;

use crate::{failure::Failure, format_size};

/// The most files the page lists: a long account is browsed with `itsanas ls`.
const MAX_LISTED: usize = 2_000;

fn usage(error: impl std::fmt::Display) -> Failure {
    Failure::Usage(error.to_string())
}

/// Free `path` here; says what left this machine.
///
/// # Errors
///
/// When no folder is synced here, or the folder refuses (the copy here is not
/// the account's version).
pub fn free(node: &Node, path: &str) -> Result<String, Failure> {
    let Some(root) = node.config.folder.clone() else {
        return Err(Failure::Usage(
            "no synced folder here: `itsanas folder <path>` sets one".to_owned(),
        ));
    };
    crate::always::refuse(node, path)?;
    itsanas_folder::Folder::open(&root)
        .and_then(|folder| folder.free(&node.store, path))
        .map_err(usage)?;
    Ok(match release(node, path)? {
        Release::Gone(report) => format!(
            "{path} is freed here: it left the folder, and {} left this machine. It stays in the account.{}",
            format_size(report.bytes),
            reclaimed(node)
        ),
        Release::NotSafeYet { .. } => format!(
            "{path} left the folder. Its sealed copy stays on this machine until other machines prove they hold it; it goes then, by itself."
        ),
        Release::NotHere => format!("{path} left the folder. It stays in the account."),
    })
}

/// Rewrite the packs a release left half dead; said only when it fails.
fn reclaimed(node: &Node) -> String {
    match node.store.compact_packs() {
        Ok(_) => String::new(),
        Err(error) => format!(" Its bytes stay on disk for now: {error}"),
    }
}

/// Keep `path` here again: the next pass writes it into the folder, fetched
/// from the account's machines first when this one let it go.
///
/// # Errors
///
/// When the record cannot be written, or the file cannot be fetched.
pub fn keep(node: &Node, path: &str) -> Result<String, Failure> {
    if !itsanas_folder::Folder::keep_here(&node.store, path).map_err(usage)? {
        return Ok(format!("{path} was not freed here."));
    }
    if node.store.stat(path)?.is_none() {
        crate::fetching::here(node, path, crate::files::NOBODY_TO_ASK)?;
    }
    Ok(format!(
        "{path} comes back into the folder on the next pass."
    ))
}

/// The most machines asked about one file while a person waits.
const MOST_ASKED: usize = 4;

/// Let go of the sealed copy of `path` if a machine of the account that can be
/// reached now says it holds it, or the hosts of others proved they do; otherwise a later round does ([`crate::keeping`]).
fn release(node: &Node, path: &str) -> Result<Release, Failure> {
    Ok(heard(node, &[path])?.release(path)?)
}

/// `paths` about to go, once the machines that can be reached were asked, each
/// of them once whatever their number.
fn heard<'n>(node: &'n Node, paths: &[&str]) -> Result<Going<'n>, Failure> {
    let now = itsanas_store::now_unix();
    let mut going = node.store.letting_go(paths.iter().copied(), now)?;
    let mut asked = 0;
    for (target, pinned) in crate::rounds::targets(node) {
        if asked == MOST_ASKED || going.to_hear().is_empty() {
            break;
        }
        let Ok(mut client) = crate::rounds::connect(node, &target, pinned) else {
            continue;
        };
        let _ = node.introduce(&mut client, now);
        crate::keeping::hear(&node.store, &mut client, &mut going);
        asked += 1;
    }
    Ok(going)
}

/// [`release_here`] for many files, as a folder's: how many went,
/// `{"freed"}`. One always kept here stays, and stops none of the others.
///
/// # Errors
///
/// When the store cannot be read or written.
pub fn release_many(node: &Node, paths: &[String]) -> Result<String, Failure> {
    let mut left =
        itsanas_store::always::without(node.store.root(), paths.iter().map(String::as_str));
    let mut freed = 0;
    // Of two files with one content, the second goes once the first has.
    loop {
        let before = left.len();
        let going = heard(node, &left)?;
        let mut stay = Vec::new();
        for path in left {
            match going.release(path)? {
                Release::Gone(_) => freed += 1,
                Release::NotSafeYet { .. } | Release::NotHere => stay.push(path),
            }
        }
        left = stay;
        if left.is_empty() || left.len() == before {
            break;
        }
    }
    if freed > 0 {
        let _ = reclaimed(node);
    }
    Ok(json!({ "freed": freed }).to_string())
}

/// Let this machine's copy of `path` go where there is no folder of plain
/// copies: a phone's own store. It goes only once other machines have proved
/// they hold it ([`itsanas_store::Going::release`]); fetching brings it back.
///
/// # Errors
///
/// When the store cannot be read or written.
pub fn release_here(node: &Node, path: &str) -> Result<String, Failure> {
    crate::always::refuse(node, path)?;
    let (freed, said) = match release(node, path)? {
        Release::Gone(report) => (
            true,
            format!(
                "{} freed on this device. The file stays in the account; fetch it to bring it back.{}",
                format_size(report.bytes),
                reclaimed(node)
            ),
        ),
        Release::NotSafeYet { .. } => (
            false,
            "Kept here: no other machine has proved yet that it holds this file.".to_owned(),
        ),
        Release::NotHere => (false, "It was not on this device.".to_owned()),
    };
    Ok(json!({ "freed": freed, "said": said }).to_string())
}

/// Delete from every machine a file this machine does not hold (HANDOVER §8 13,
/// a machine whose deletes stay here): into the account's trash, where any
/// machine restores it until its days are over, and no longer freed here.
///
/// # Errors
///
/// When the account has no such file, or the store cannot be written.
pub fn delete_everywhere(node: &Node, path: &str) -> Result<String, Failure> {
    let (gone, days) = delete_everywhere_all(node, &[path.to_owned()])?;
    if gone == 0 {
        return Err(Failure::Usage(format!(
            "{path} is not a file of the account"
        )));
    }
    Ok(format!(
        "{path} is in the account's trash: it leaves every machine in {days} days, unless one restores it."
    ))
}

/// [`delete_everywhere`] for many files, those the account has: how many, and
/// for how many days the trash keeps them.
///
/// # Errors
///
/// When the store cannot be written.
pub fn delete_everywhere_all(node: &Node, paths: &[String]) -> Result<(usize, u64), Failure> {
    let asked: std::collections::BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    let listed = itsanas_store::catalogue::catalogue(&node.store, &node.vault)?.files;
    let days = itsanas_store::deletion::rules_here(&node.store, &node.vault)?.days;
    let now = itsanas_store::now_unix();
    let mut gone = Vec::new();
    for known in listed.iter().filter(|file| asked.contains(&*file.path)) {
        itsanas_store::deletion::trash_shared_known(&node.store, known, now, days)?;
        gone.push(&known.path);
    }
    if !gone.is_empty() {
        node.store.flush_segment()?;
    }
    for path in &gone {
        freed::take_out(node.store.root(), path).map_err(usage)?;
    }
    Ok((gone.len(), days))
}

/// The account's files for the page: whether each is here, and freed here.
/// With words to `find`, those whose name or folders hold them all.
///
/// # Errors
///
/// When the store cannot be read.
pub fn files(node: &Node, find: &str) -> Result<String, Failure> {
    let catalogue = itsanas_store::catalogue::catalogue(&node.store, &node.vault)?;
    let freed = freed::list(node.store.root());
    let always = itsanas_store::always::list(node.store.root());
    let names;
    let shown: Vec<&Known> = if find.trim().is_empty() {
        catalogue.files.iter().collect()
    } else {
        names = Names::of(catalogue.files.clone());
        names.find(find)
    };
    let rows: Vec<_> = shown
        .iter()
        .take(MAX_LISTED)
        .map(|known| {
            json!({
                "path": known.path,
                "size": format_size(known.size),
                "here": known.presence == Presence::Local,
                "freed": freed.contains(&known.path),
                "always": itsanas_store::always::by(&always, &known.path),
            })
        })
        .collect();
    let coming = crate::coming::Coming::of(node, &catalogue)?;
    Ok(json!({
        "files": rows,
        "known": coming.known,
        "here": coming.here,
        "unread": coming.unread,
        "complete": catalogue.complete && shown.len() <= MAX_LISTED,
        "folder": node.config.folder.is_some(),
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no other machine proving it holds the file, freeing it empties the
    /// folder and keeps the sealed copy: the account never rests on this disk
    /// alone and nowhere at once. Keeping it brings it back.
    #[test]
    fn a_file_freed_with_no_proved_copy_elsewhere_keeps_its_sealed_copy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let root = dir.path().join("folder");
        std::fs::create_dir_all(&root).expect("folder");
        std::fs::write(root.join("film.mov"), b"many bytes").expect("write");
        node.config.folder = Some(root.clone());
        let folder = itsanas_folder::Folder::open(&root).expect("open");
        folder.reconcile(&node.store, false).expect("import");

        let said = free(&node, "film.mov").expect("free");
        assert!(
            !root.join("film.mov").exists(),
            "the folder kept the freed file"
        );
        assert!(
            node.store.read_file("film.mov").expect("read").is_some(),
            "the only copy left this machine with nobody proved to hold another: {said}"
        );
        let listed = files(&node, "").expect("files");
        assert!(
            listed.contains("\"freed\":true"),
            "the page does not show it freed: {listed}"
        );

        let phone = release_here(&node, "film.mov").expect("release");
        assert!(
            phone.contains("\"freed\":false")
                && node.store.read_file("film.mov").expect("read").is_some(),
            "a phone let go of the only proved copy: {phone}"
        );

        keep(&node, "film.mov").expect("keep");
        folder.reconcile(&node.store, false).expect("export");
        assert_eq!(
            std::fs::read(root.join("film.mov"))
                .expect("back")
                .as_slice(),
            b"many bytes"
        );
    }

    /// Many let go of at once: two of one content both go, one always kept here
    /// stays and stops no other, one nobody proved stays. Sabotages: end at the
    /// first that stays; go through them once.
    #[test]
    fn red_team_many_files_freed_leave_the_kept_ones_and_stop_at_none() {
        use itsanas_crypto::{DeviceKeys, SecretBytes};
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let names = ["f/a", "f/always", "f/same", "f/unproved", "f/z"];
        for name in names {
            let body = if name == "f/same" { "f/a" } else { name };
            let entry = node.store.write_file(name, body.as_bytes()).expect("write");
            for seed in [0xEE, 0xEF] {
                let holder = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
                if name != "f/unproved" {
                    let held = node.store.record_holders(&entry.chunks, &holder);
                    held.expect("record");
                    let owned = itsanas_testkit::of_its_own_account(holder);
                    node.store.note_owners(&owned).expect("owned");
                    node.store.note_audit(&holder, true).expect("audit");
                }
            }
        }
        node.store.flush_segment().expect("flush");
        itsanas_store::always::add(node.store.root(), "f/always").expect("always");
        let said = release_many(&node, &names.map(ToOwned::to_owned)).expect("free");
        assert_eq!(said, "{\"freed\":3}");
        let here = |name: &&str| node.store.stat(name).expect("stat").is_some();
        let stay: Vec<_> = names.into_iter().filter(here).collect();
        assert_eq!(stay, ["f/always", "f/unproved"]);
    }

    /// A file freed here can be deleted from every machine from here, into the
    /// account's trash and out of this machine's freed list; a path the
    /// account never had is refused.
    #[test]
    fn a_file_absent_here_goes_to_the_accounts_trash_from_here() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let root = dir.path().join("folder");
        std::fs::create_dir_all(&root).expect("folder");
        std::fs::write(root.join("old.jpg"), b"pixels").expect("write");
        node.config.folder = Some(root.clone());
        let folder = itsanas_folder::Folder::open(&root).expect("open");
        folder.reconcile(&node.store, false).expect("import");
        free(&node, "old.jpg").expect("free");

        delete_everywhere(&node, "old.jpg").expect("delete");
        assert!(
            itsanas_store::deletion::shared(&node.store, &node.vault)
                .expect("shared")
                .contains_key("old.jpg"),
            "a file deleted from here is not in the account's trash: nobody can restore it"
        );
        assert!(
            !freed::list(node.store.root()).contains("old.jpg"),
            "the file is still listed as freed here, so Keep here would fetch a deleted file"
        );
        assert!(
            delete_everywhere(&node, "never.jpg").is_err(),
            "a path the account never had was put in its trash"
        );
    }
}
