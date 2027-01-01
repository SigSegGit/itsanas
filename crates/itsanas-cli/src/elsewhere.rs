//! Another machine of the account that changed many files at once.
//!
//! A synced folder holds its own changes back when they look like a program
//! that encrypts files (`itsanas_folder::Held`). That is the machine where it
//! happens: one stolen, one without a folder, or one on an earlier version
//! sends them all. Here they have come already, and every version before is
//! still in the account, so this says it and offers to undo what that machine
//! did ([`crate::rewind`]). Nothing waits for the answer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use itsanas_crypto::DeviceId;
use itsanas_store::rewind::Since;
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// Beside the node: what was found, and up to when each machine was answered for.
const FILE: &str = "changed-elsewhere";
/// The changes this long count together, in seconds.
const WINDOW: u64 = 3600;

/// One that changed many files, nobody having answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rush {
    /// Its id.
    pub by: String,
    pub name: String,
    /// Just before the first of them came here.
    pub since: u64,
    /// How many files it edited or deleted.
    pub count: usize,
}

impl Rush {
    pub(crate) fn to_json(&self) -> Value {
        json!({"by": self.by, "name": self.name, "since": self.since, "count": self.count})
    }

    fn read(from: &Value) -> Option<Self> {
        Some(Self {
            by: from["by"].as_str()?.to_owned(),
            name: from["name"].as_str()?.to_owned(),
            since: from["since"].as_u64()?,
            count: from["count"].as_u64()?.try_into().ok()?,
        })
    }
}

#[derive(Debug, Default)]
struct Kept {
    /// The last to come first, one for each machine.
    rushes: Vec<Rush>,
    /// By id: what came until then is meant.
    meant: BTreeMap<String, u64>,
}

/// An answer that comes while a round looks is not lost.
static WRITING: Mutex<()> = Mutex::new(());

fn kept(home: &Path) -> Kept {
    let read = std::fs::read(home.join(FILE)).unwrap_or_default();
    let read: Value = serde_json::from_slice(&read).unwrap_or_default();
    let rushes = read["rushes"].as_array().into_iter().flatten();
    let meant = read["meant"].as_object().into_iter().flatten();
    Kept {
        rushes: rushes.filter_map(Rush::read).collect(),
        meant: meant
            .filter_map(|(by, until)| Some((by.clone(), until.as_u64()?)))
            .collect(),
    }
}

fn keep(home: &Path, kept: &Kept) -> std::io::Result<()> {
    let rushes: Vec<Value> = kept.rushes.iter().map(Rush::to_json).collect();
    let text = json!({"rushes": rushes, "meant": kept.meant}).to_string();
    crate::home_files::replace(home, FILE, text)
}

/// Those that wait for an answer, the last found first.
pub(crate) fn waiting(home: &Path) -> Vec<Rush> {
    kept(home).rushes
}

/// The logs looked at and found quiet, by home and machine: how far each went.
/// What came within the hour only shrinks until more comes.
static QUIET: Mutex<BTreeMap<(PathBuf, DeviceId), (u64, u64)>> = Mutex::new(BTreeMap::new());

/// Look at what came within [`WINDOW`] of each machine that does not wait for an
/// answer already. A round where nothing came reads nothing.
pub(crate) fn look(node: &Node, now: u64) -> Result<(), Failure> {
    let known = kept(&node.home);
    let owner = node.store.owner();
    for (device, _, length) in node.vault.heads_for(owner)? {
        let by = device.to_hex();
        if device == node.store.device_id() || known.rushes.iter().any(|one| one.by == by) {
            continue;
        }
        let place = (node.home.clone(), device);
        let log = (length, node.store.admitted(&node.vault, &device)?);
        let quiet = || QUIET.lock().unwrap_or_else(PoisonError::into_inner);
        if quiet().get(&place) == Some(&log) {
            continue;
        }
        let meant = known.meant.get(&by).copied().unwrap_or(0);
        // One dated by a clock that was ahead holds nothing back for ever.
        let meant = if meant > now { 0 } else { meant };
        let since = now.saturating_sub(WINDOW).max(meant);
        let count = changed(node, device, since)?;
        if count == 0 {
            quiet().insert(place, log);
            continue;
        }
        let _alone = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept = kept(&node.home);
        if kept.meant.get(&by).copied().unwrap_or(0) > since {
            continue;
        }
        let rush = Rush {
            by,
            name: node.machine_name(&device),
            since,
            count,
        };
        kept.rushes.insert(0, rush);
        keep(&node.home, &kept).map_err(|error| Failure::Usage(error.to_string()))?;
    }
    Ok(())
}

/// How many files `device` edited or deleted since, when that is too many for
/// somebody at work; 0 otherwise. One it moved, or put in the trash as it
/// was, is where it can be found.
fn changed(node: &Node, device: DeviceId, since: u64) -> Result<usize, Failure> {
    let (store, vault) = (&node.store, &node.vault);
    let named = itsanas_store::named_by(store, vault, device, since, WINDOW)?;
    if named.at_once <= itsanas_folder::CHANGES_ALWAYS_ALLOWED {
        return Ok(0);
    }
    let _listing = store.hold_listing();
    // What another account changes in a folder shared with it is its own doing,
    // and going back leaves it alone.
    let shared = crate::rewind::shared_in(node, "")?;
    let covers = |path: &str| !shared.iter().any(|one| crate::rewind::is_under(path, one));
    let found = itsanas_store::changed_by(store, vault, device, since, covers)?;
    let count = |of: Since| {
        let those = found.changed.iter();
        those
            .filter(|one| one.since == of && !one.is_waiting())
            .count()
    };
    let changed = altered(
        count(Since::Edited),
        count(Since::Deleted),
        count(Since::Moved),
    );
    let at_once = changed.min(named.at_once);
    Ok(if itsanas_folder::is_a_rush(at_once, found.had) {
        changed
    } else {
        0
    })
}

/// How many files are no longer what they were anywhere. One deleted and found
/// under another name moved; what an edit set aside has another name too, and
/// was edited all the same.
const fn altered(edited: usize, deleted: usize, moved: usize) -> usize {
    edited + deleted.saturating_sub(moved)
}

/// The person answered about the machine `by`: what it did until now is meant,
/// or undone. False when nothing waits of it any more.
pub(crate) fn answered(home: &Path, by: &str, now: u64) -> std::io::Result<bool> {
    let _alone = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut kept = kept(home);
    let Some(at) = kept.rushes.iter().position(|one| one.by == by) else {
        return Ok(false);
    };
    let rush = kept.rushes.remove(at);
    kept.meant.insert(rush.by, now);
    keep(home, &kept)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use itsanas_store::now_unix;

    use super::*;
    use crate::testing::{phone, serving, with_directory};

    fn hand(from: &Node, to: &Node) {
        from.store.flush_segment().expect("flush");
        for envelope in from.store.segments().expect("segments") {
            // Those it has already are refused.
            let _ = to.vault.put_segment(&envelope);
        }
    }

    /// THE ATTACK: it writes over files as if it had never heard of them, and
    /// each first version, set aside under another name, passes for a move.
    /// Sabotage: take the moves off the edits.
    #[test]
    fn red_team_an_edit_that_sets_the_first_version_aside_is_no_move() {
        assert_eq!(altered(30, 0, 30), 30);
        assert_eq!(altered(0, 30, 30), 0, "a folder renamed");
        assert_eq!(altered(5, 30, 10), 25);
    }

    /// `node` has what `host` has, content and all.
    fn syncs(node: &mut Node, host: &Node) {
        host.store.flush_segment().expect("flush");
        serving(host, |at| {
            node.config.peers = vec![at.to_string()];
            for _ in 0..2 {
                crate::phone::sync_node(node, false, now_unix()).expect("round");
            }
        });
    }

    /// THE ATTACK: a stolen machine rewrites the whole account, and the others
    /// took it without a word. It is said, with what undoes it, once; photos
    /// brought in by the hundred are not, nor is a machine that was answered for.
    /// Sabotages: count the files added; forget the answer.
    #[test]
    fn red_team_a_machine_that_rewrites_the_account_is_said_and_undone() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let (desk, phrase) = phone(&home("desk"), coordinator, "camille", None);
            let (mut thief, _) = phone(&home("thief"), coordinator, "camille", Some(&phrase));
            let write = |node: &Node, from: usize, text: &str| {
                for at in from..from + 30 {
                    let path = format!("notes/{at}.txt");
                    node.store
                        .write_file(&path, format!("{text} {at}").as_bytes())
                        .expect("write");
                }
            };
            let next_second = || {
                let at = now_unix();
                while now_unix() == at {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                at
            };
            write(&desk, 0, "mine");
            write(&thief, 50, "older");
            hand(&thief, &desk);
            let began = next_second();
            let said = || {
                look(&desk, began + WINDOW).expect("look");
                waiting(&desk.home).first().cloned()
            };
            syncs(&mut thief, &desk);
            write(&thief, 100, "photos");
            hand(&thief, &desk);
            assert_eq!(said(), None, "files it brought in");

            write(&thief, 0, "scrambled");
            hand(&thief, &desk);
            let rush = said().expect("said");
            assert_eq!(
                (rush.count, rush.by.clone()),
                (30, thief.store.device_id().to_hex())
            );

            let wanted = crate::rewind::Wanted {
                folder: "",
                at: rush.since,
                by: &rush.by,
            };
            let done = crate::rewind::go(&desk, wanted, false).expect("undone");
            assert_eq!((&done["back"], &done["left"]), (&30.into(), &0.into()));
            let first = desk.store.read_file("notes/0.txt").expect("read");
            assert_eq!(first.as_deref(), Some(&b"mine 0"[..]));
            assert_eq!(said(), None, "said again once undone");

            syncs(&mut thief, &desk);
            next_second();
            write(&thief, 0, "again");
            hand(&thief, &desk);
            assert!(said().is_some(), "silent for good");
            assert!(answered(&desk.home, &rush.by, now_unix()).expect("kept"));
            assert_eq!(said(), None, "its answer is forgotten");
        });
    }

    /// One machine that waits for an answer hides no other, and a folder shared
    /// with another account is that one's to change. Sabotages: stop at the
    /// first; count what is shared.
    #[test]
    fn red_team_one_rush_hides_no_other_and_a_shared_folder_makes_none() {
        use itsanas_store::sharing::{self, Share, ShareId, Side};
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let (desk, phrase) = phone(&home("desk"), coordinator, "dominique", None);
            let other = |name| phone(&home(name), coordinator, "dominique", Some(&phrase)).0;
            let (mut first, mut second) = (other("first"), other("second"));
            let id = |node: &Node| node.store.device_id().to_hex();
            let write = |node: &Node, folder: &str| {
                for at in 0..30 {
                    let path = format!("{folder}/{at}.txt");
                    let text = format!("{path} of {}", id(node));
                    node.store
                        .write_file(&path, text.as_bytes())
                        .expect("write");
                }
            };
            for folder in ["notes", "plans", "team"] {
                write(&desk, folder);
            }
            let share = Share {
                id: ShareId::random().expect("random"),
                side: Side::Gives,
                account: itsanas_crypto::UserId::from_bytes([7; 32]),
                name: "bob".to_owned(),
                folder: "team".to_owned(),
                may_edit: true,
                stands: true,
            };
            sharing::agree(&desk.store, &desk.vault, &share).expect("shared");
            for node in [&mut first, &mut second] {
                node.store.write_file(&id(node), b"hello").expect("write");
                syncs(node, &desk);
                hand(node, &desk);
            }
            let rewrites = |node: &Node, folder: &str| {
                let at = now_unix();
                while now_unix() == at {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                write(node, folder);
                hand(node, &desk);
                look(&desk, at + WINDOW).expect("look");
                let found = waiting(&desk.home).into_iter();
                found.map(|one| one.by).collect::<Vec<_>>()
            };
            assert!(rewrites(&first, "team").is_empty(), "what is shared");
            assert_eq!(rewrites(&first, "notes"), [id(&first)]);
            assert_eq!(rewrites(&second, "plans"), [id(&second), id(&first)]);
            assert!(answered(&desk.home, &id(&first), now_unix()).expect("kept"));
            assert_eq!(waiting(&desk.home).len(), 1);
        });
    }
}
