//! A phone's trash: a delete by this machine's rules, what the trash holds,
//! a file kept, brought back or deleted for good, and what is due purged.

use std::collections::BTreeMap;
use std::path::Path;

use itsanas_node::Node;

use crate::shell::{Answer, Failure};
use crate::trash;

/// Delete a file as a person on this machine does, by this machine's rules
/// ([`itsanas_store::deletion::rules_here`]); `_days` is what a phone sent
/// before the rules lived in the account, and is not used.
pub fn trash_put(node: &Node, path: &str, _days: u64) -> Answer {
    let became = itsanas_store::trash::delete(&node.store, &node.vault, path, unix_now())?;
    Ok(serde_json::json!({ "became": became_word(became) }).to_string())
}

/// Delete many files at once, by this machine's rules: one segment for all of
/// them. What each became, in the order given: `{"became": [word, ...]}`.
pub fn trash_put_many(node: &Node, paths: &[String]) -> Answer {
    let became = itsanas_store::trash::delete_many(&node.store, &node.vault, paths, unix_now())?;
    let words: Vec<&str> = became.into_iter().map(became_word).collect();
    Ok(serde_json::json!({ "became": words }).to_string())
}

/// Delete a folder: [`trash_put_many`] of every file the phone lists below it,
/// with their `paths`, to bring them back.
pub fn trash_put_folder(node: &Node, folder: &str) -> Answer {
    let below = format!("{}/", folder.trim_matches('/'));
    let files = super::account_files::shown(node)?.0;
    let paths: Vec<String> = files
        .into_iter()
        .map(|file| file.path)
        .filter(|path| path.starts_with(&below))
        .collect();
    let answer = trash_put_many(node, &paths)?;
    itsanas_store::made::take_out(node.store.root(), folder.trim_matches('/'))
        .map_err(|error| trash_failed(&error))?;
    let mut answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
    answer["paths"] = paths.into();
    Ok(answer.to_string())
}

/// Delete for another application, which this one cannot ask to be sure: as a
/// person here does, but where a delete is for good it is refused.
pub fn trash_put_from_outside(node: &Node, path: &str, is_folder: bool) -> Answer {
    let rules = itsanas_store::deletion::rules_here(&node.store, &node.vault)?;
    if itsanas_store::trash::has_no_trash(&node.store, &rules) {
        return Err(Failure::Usage(
            "here a file is deleted for good: delete it in ITSaNAS".to_owned(),
        ));
    }
    if is_folder {
        trash_put_folder(node, path)
    } else {
        trash_put_many(node, &[path.to_owned()])
    }
}

/// The word a page or a phone shows for what a delete became.
#[must_use]
pub const fn became_word(became: itsanas_store::trash::Deleted) -> &'static str {
    use itsanas_store::trash::Deleted;
    match became {
        Deleted::Unknown => "unknown",
        Deleted::Trashed => "trashed",
        Deleted::Everywhere => "everywhere",
        Deleted::Waiting => "waiting",
        Deleted::HereOnly => "here-only",
    }
}

/// What is in the trash, after deleting what is due, and what left the folder.
pub fn trash_list(node: &Node) -> Answer {
    let trashed = purged_trash(node)?;
    let account = itsanas_store::catalogue(&node.store, &node.vault)?
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    let mut answer = trash_rows(node, &trashed)?;
    let left = trash::left_the_folder(&node.home, &account);
    answer["left_on_phone"] = serde_json::json!(crate::phone_folder::on_phone(&node.home, &left));
    answer["left"] = serde_json::json!(left);
    Ok(answer.to_string())
}

/// The trash as a page or a phone shows it: each file with when it goes and
/// what kind of entry it is (`shared`, the account's trash; `waiting`, a
/// definitive delete to confirm here; `protected`, deleted elsewhere and kept
/// here; `here`, this machine's own record), and this machine's rules.
///
/// # Errors
///
/// When the store cannot be read.
pub fn trash_rows(
    node: &Node,
    hidden: &BTreeMap<String, u64>,
) -> Result<serde_json::Value, Failure> {
    use itsanas_store::deletion;
    let shared = deletion::shared(&node.store, &node.vault)?;
    let unproved = itsanas_store::trash::unproved(&node.store);
    let mut rows: Vec<_> = hidden
        .iter()
        .map(|(path, due)| {
            let kind = if shared.contains_key(path) {
                "shared"
            } else if *due >= itsanas_store::trash::MAX_DAYS * itsanas_store::trash::DAY
                || unproved.contains(path)
            {
                "waiting"
            } else {
                "here"
            };
            let by = shared.get(path).map(|trashed| trashed.by.clone());
            serde_json::json!({ "path": path, "due": due, "kind": kind, "by": by })
        })
        .collect();
    for (path, (due, _)) in deletion::protected(node.store.root()) {
        rows.push(serde_json::json!({ "path": path, "due": due, "kind": "protected" }));
    }
    let rules = deletion::rules_here(&node.store, &node.vault)?;
    Ok(serde_json::json!({
        "now": unix_now(),
        "trashed": rows,
        "ask_auth": rules.ask_auth,
        "confirm": rules.confirm,
        "mode": rules.mode.word(),
        "days": rules.days,
    }))
}

/// Keep a file that left the chosen folder: its record alone, no node needed.
pub fn trash_keep(home: &Path, path: &str) -> Answer {
    trash::keep(home, path).map_err(|error| trash_failed(&error))?;
    Ok("{}".to_owned())
}

/// The trash from its records alone, no node: this machine's record, the
/// account's trash as last noted, and what is protected here. A round holds
/// the node for as long as it takes, and the screen said the trash was empty
/// meanwhile.
pub fn trash_record(home: &Path) -> Answer {
    use itsanas_store::{deletion, trash::DAY, trash::MAX_DAYS};
    let dir = trash::record_dir(home);
    let shared = deletion::noted_shared(&dir);
    let mut rows: Vec<_> = trash::list(home)
        .into_iter()
        .filter(|(path, _)| !shared.contains_key(path))
        .map(|(path, due)| {
            let kind = if due >= MAX_DAYS * DAY {
                "waiting"
            } else {
                "here"
            };
            serde_json::json!({ "path": path, "due": due, "kind": kind })
        })
        .collect();
    for (path, due) in shared {
        rows.push(serde_json::json!({ "path": path, "due": due, "kind": "shared" }));
    }
    for (path, (due, _)) in deletion::protected(&dir) {
        rows.push(serde_json::json!({ "path": path, "due": due, "kind": "protected" }));
    }
    Ok(serde_json::json!({ "now": unix_now(), "trashed": rows, "left": [] }).to_string())
}

/// Bring a file back, wherever it waits: the account's trash (back on every
/// machine), protected here (published again from here), or this machine's
/// own record.
pub fn trash_restore_in(node: &Node, path: &str) -> Answer {
    use itsanas_store::deletion;
    if !deletion::restore_shared(&node.store, &node.vault, path)?
        && !deletion::restore_protected(&node.store, path)?
    {
        trash::take_out(&node.home, path).map_err(|error| trash_failed(&error))?;
    }
    Ok("{}".to_owned())
}

/// Delete a file of the trash for good: out of the account's trash and from
/// every machine; a protected one is let go here; one waiting here is deleted
/// from every machine.
pub fn trash_delete(node: &Node, path: &str) -> Answer {
    trash_delete_many(node, &[path.to_owned()])
}

/// [`trash_delete`] for many files: the trash read once, each file deleted
/// or let go, and one segment sealed for all of them, where each file sealed
/// two before and a few hundred pushed the chain past what a listing walks.
pub fn trash_delete_many(node: &Node, paths: &[String]) -> Answer {
    use itsanas_store::deletion;
    // Another file by now is not the one this delete was asked of.
    let record = trash::record_dir(&node.home);
    let held = trash::list(&node.home);
    let_go_of_changed(node, &record)?;
    let still = trash::list(&node.home);
    let paths = paths
        .iter()
        .filter(|path| still.contains_key(*path) || !held.contains_key(*path));
    let shared = deletion::shared(&node.store, &node.vault)?;
    // Unreadable is not empty: a protected file read as absent would be
    // deleted on every machine.
    let protected =
        deletion::read_protected(node.store.root()).map_err(|error| trash_failed(&error))?;
    let (in_shared, rest): (Vec<String>, Vec<String>) =
        paths.cloned().partition(|path| shared.contains_key(path));
    let (kept_here, others): (Vec<String>, Vec<String>) = rest
        .into_iter()
        .partition(|path| protected.contains_key(path));
    deletion::purge_many(&node.store, &node.vault, &in_shared)?;
    if !kept_here.is_empty() {
        deletion::release_protected(node.store.root(), Some(&kept_here), unix_now())
            .map_err(|error| trash_failed(&error))?;
    }
    itsanas_store::remove_known_many(&node.store, &node.vault, others.iter().map(String::as_str))?;
    node.store.flush_segment()?;
    itsanas_store::trash::take_out_many(&record, others.iter().map(String::as_str))
        .map_err(|error| trash_failed(&error))?;
    Ok("{}".to_owned())
}

/// [`itsanas_store::trash::take_out_changed`], by what the account has now.
fn let_go_of_changed(node: &Node, record: &std::path::Path) -> Result<(), Failure> {
    let now_holds =
        |path: &str| itsanas_store::newest_content(&node.store, &node.vault, path).ok()?;
    itsanas_store::trash::take_out_changed(record, now_holds).map_err(|error| trash_failed(&error))
}

#[must_use]
pub fn trash_failed(error: &std::io::Error) -> Failure {
    Failure::Usage(format!("the trash could not be written: {error}"))
}

#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Really delete what is due, then answer what stays in the trash. The record
/// goes last, so a crash between the two only repeats a delete that finds nothing.
///
/// The account's trash is emptied of what is due by whichever machine sees it
/// first (both deleting it is one delete), and protected files whose days are
/// over are let go. What is hidden here is this machine's record and the
/// account's trash, which is also noted next to the store for a screen that
/// cannot wait for the node ([`itsanas_store::deletion::noted_shared`]).
///
/// With the passphrase sealed, a line of this machine's record that nothing
/// proves waits for the person, however old it says it is: any program can
/// write one. Otherwise a program that can write there can read the passphrase
/// too, and the lines of an older version are given their proof.
pub fn purged_trash(node: &Node) -> Result<BTreeMap<String, u64>, Failure> {
    use itsanas_store::deletion;
    let now = unix_now();
    // Where the record lies now, an older version's moved there.
    let record = trash::record_dir(&node.home);
    let_go_of_changed(node, &record)?;
    if !crate::setup::unlock::needs_the_person(&node.home) {
        itsanas_store::trash::prove_all(&node.store).map_err(|error| trash_failed(&error))?;
    }
    // The trash of a disk put back to an older image is an old one: what was
    // taken out of it since is in the log other machines hold.
    if node.store.may_empty_trash()? {
        delete_due(node, &record, now)?;
    }
    // Once a day, the traces older than the account keeps them go.
    itsanas_store::traces::sweep(&node.store, &node.vault, now)?;
    super::thumbs::keep_apart(node, now)?;
    let mut hidden = trash::list(&node.home);
    let shared: BTreeMap<String, u64> = deletion::shared(&node.store, &node.vault)?
        .into_values()
        .map(|trashed| (trashed.path, trashed.due))
        .collect();
    deletion::note_shared(node.store.root(), &shared).map_err(|error| trash_failed(&error))?;
    hidden.extend(shared);
    Ok(hidden)
}

/// Delete for good what is due in this machine's trash and the account's, and
/// let go of the protected files whose days are over.
fn delete_due(node: &Node, record: &std::path::Path, now: u64) -> Result<(), Failure> {
    use itsanas_store::deletion;
    let due = itsanas_store::trash::due(&node.store, now);
    if !due.is_empty() {
        itsanas_store::remove_known_many(&node.store, &node.vault, due.iter().map(String::as_str))?;
        node.store.flush_segment()?;
        itsanas_store::trash::take_out_many(record, due.iter().map(String::as_str))
            .map_err(|error| trash_failed(&error))?;
    }
    // Before the purge: a file edited elsewhere since it was trashed is wanted.
    deletion::untrash_edited(&node.store, &node.vault)?;
    let due = deletion::due_here(&node.store, &node.vault, now)?;
    if !due.is_empty() {
        deletion::purge_many(&node.store, &node.vault, &due)?;
        node.store.flush_segment()?;
    }
    deletion::release_protected(node.store.root(), None, now)
        .map_err(|error| trash_failed(&error))?;
    Ok(())
}
