//! Free the phone: photos and films leave its own folders once other machines
//! prove, now, that they hold them whole.
//!
//! The one place where ITSaNAS removes what may be the last copy a person
//! holds in hand, so nothing recorded counts: the application reads each
//! original again, and what it read is asked of the machines, chunk by chunk,
//! before it deletes anything. A photo proved by fewer than [`PROOFS`] of them
//! stays on the phone.
//!
//! The account does not change: every photo stays in it, with the small
//! picture this phone made ([`thumbs::keep_for_good`]), and is fetched when
//! opened.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use itsanas_crypto::DeviceId;
use itsanas_net::PossessionTest;
use itsanas_node::Node;
use itsanas_store::catalogue::Presence;
use itsanas_store::{gallery, origins};

use super::account_files::shown;
use super::photos::shot_row;
use super::{thumbs, trash_failed};
use crate::phone_folder::Originals;
use crate::shell::{Answer, Failure};

/// The machines that must prove a file before it leaves the phone: as many as
/// before the account's own copy of it does.
pub const PROOFS: usize = itsanas_store::holders::SAFE_TO_RELEASE;

/// The most machines asked for one batch: each has questions of its own, or a
/// second could repeat the first one's answers.
const MOST_ASKED: usize = 4;

/// The photos and films this phone could free, the oldest first: in its own
/// folders, let go of by the account's store (which other machines proved
/// once already), taken before `before` on the person's own clock, and not
/// what a messaging application shows by itself.
///
/// The rows are those of [`super::photos`]. `waiting` counts the ones that
/// would be there too once other machines hold them.
pub fn offload_candidates(node: &Node, utc_offset: i64, before: i64) -> Answer {
    let (files, complete) = shown(node)?;
    let shots = gallery::gallery(&files, utc_offset);
    if complete {
        let keys = files
            .iter()
            .map(|file| thumbs::key(node, &file.content_hash));
        thumbs::forget_all_but(node, &keys.collect());
    }
    let originals = Originals::of(&node.home);
    let always = itsanas_store::always::list(node.store.root());
    let mut rows = Vec::new();
    let (mut waiting, mut waiting_bytes) = (0_u64, 0_u64);
    for shot in shots.iter().rev() {
        let file = shot.file;
        if shot.taken >= before
            || origins::origin(&file.path) == Some(origins::Origin::Forwarded)
            || originals.at(file).is_none()
            || itsanas_store::always::by(&always, &file.path).is_some()
        {
            continue;
        }
        if file.presence == Presence::Local {
            waiting += 1;
            waiting_bytes += file.size;
        } else {
            rows.push(shot_row(node, shot, &originals));
        }
    }
    Ok(serde_json::json!({
        "photos": rows,
        "months": [],
        "complete": complete,
        "waiting": waiting,
        "waitingBytes": waiting_bytes,
    })
    .to_string())
}

/// One original as it was just read: what it holds, and questions about each
/// chunk that only a machine holding it answers, a set for each machine asked.
struct Original {
    path: String,
    /// [`NEITHER`] once two readings of it differ.
    content_hash: [u8; 32],
    tests: [Vec<PossessionTest>; MOST_ASKED],
}

/// What nothing holds.
const NEITHER: [u8; 32] = [0; 32];

/// The originals read and not proved yet, for the node at that home.
static READ: Mutex<Option<(PathBuf, Vec<Original>)>> = Mutex::new(None);

/// Read the original of `path` in the phone's folders, for the next
/// [`offload_prove`]. Nothing is kept of it but what the questions need.
///
/// # Errors
///
/// When it cannot be read or sealed.
pub fn offload_read(node: &Node, path: &str, original: impl Read) -> Answer {
    let mut read = read(node, path, original)?;
    let mut held = READ.lock().unwrap_or_else(PoisonError::into_inner);
    match held.as_mut().filter(|(home, _)| *home == node.home) {
        Some((_, originals)) => {
            // Two photos said to be one file, or one that changed since a run
            // that was cut: which is meant is not known, and neither leaves.
            let other =
                |it: &Original| it.path == read.path && it.content_hash != read.content_hash;
            if originals.iter().any(other) {
                read.content_hash = NEITHER;
            }
            originals.retain(|original| original.path != read.path);
            originals.push(read);
        }
        None => *held = Some((node.home.clone(), vec![read])),
    }
    Ok("{}".to_owned())
}

fn read(node: &Node, path: &str, original: impl Read) -> Result<Original, Failure> {
    let mut tests: [Vec<PossessionTest>; MOST_ASKED] = Default::default();
    let mut drawn = Ok(());
    let content_hash = node.store.sealed_as_written(original, |chunk, sealed| {
        for machine in &mut tests {
            match PossessionTest::about(chunk, sealed) {
                Ok(test) => machine.push(test),
                Err(error) => drawn = Err(error),
            }
        }
    })?;
    drawn?;
    Ok(Original {
        path: path.to_owned(),
        content_hash,
        tests,
    })
}

/// Which of the originals read since the last call may leave the phone now:
/// `{"proved": [paths], "machines": n}`, `n` the machines that answered, or
/// null when none of them is the account's file and no machine was asked.
///
/// # Errors
///
/// When the account cannot be read. A machine that cannot be reached proves
/// nothing, and is no error.
pub fn offload_prove(node: &Node) -> Answer {
    let held = READ
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .filter(|(home, _)| *home == node.home)
        .map(|(_, originals)| originals)
        .unwrap_or_default();
    let (proved, machines) = prove(node, held, provers(node))?;
    Ok(serde_json::json!({ "proved": proved, "machines": machines }).to_string())
}

/// The machines whose word lets a photo go: those the rounds go on checking.
/// One of an account left may hold it whole today, and nobody would learn
/// that it no longer does.
pub(crate) fn provers(node: &Node) -> impl Iterator<Item = (String, Option<DeviceId>)> + '_ {
    let hosts = std::iter::once_with(|| crate::files::checked_hosts(node));
    crate::rounds::targets(node)
        .into_iter()
        .chain(hosts.flatten())
}

/// The paths of `originals` that are the account's files as they are now and
/// that [`PROOFS`] machines of `targets` just proved they hold whole, and how
/// many machines answered.
fn prove(
    node: &Node,
    mut originals: Vec<Original>,
    targets: impl Iterator<Item = (String, Option<DeviceId>)>,
) -> Result<(Vec<String>, Option<usize>), Failure> {
    let live: BTreeSet<String> = shown(node)?.0.into_iter().map(|file| file.path).collect();
    let paths = originals.iter().map(|original| original.path.clone());
    let entries = itsanas_store::entries_for(&node.store, &node.vault, &paths.collect())?;
    // Named in no log another machine could have, a photo is known to this phone
    // alone, whoever holds it.
    let unsealed = node.store.unsealed_paths()?;
    let always = itsanas_store::always::list(node.store.root());
    originals.retain(|original| {
        itsanas_store::always::by(&always, &original.path).is_none()
            && !unsealed.contains(&original.path)
            && live.contains(&original.path)
            && entries.get(&original.path).is_some_and(|entry| {
                entry.content_hash == original.content_hash
                    && entry
                        .chunks
                        .iter()
                        .eq(original.tests[0].iter().map(PossessionTest::chunk))
            })
    });
    if originals.is_empty() {
        return Ok((Vec::new(), None));
    }
    let mut proofs = vec![itsanas_store::holders::Proofs::default(); originals.len()];
    let mut met = BTreeSet::from([node.store.device_id()]);
    let mut asked = 0;
    for (target, pinned) in targets {
        if asked == MOST_ASKED || proofs.iter().all(|proofs| proofs.count() >= PROOFS) {
            break;
        }
        if pinned.is_some_and(|device| met.contains(&device)) {
            continue;
        }
        let Ok(mut client) = crate::rounds::connect(node, &target, pinned) else {
            continue;
        };
        let peer = client.peer_device();
        if !met.insert(peer) || !node.store.worth_sending_to(&peer)? {
            continue;
        }
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        let own = node.store.is_member(&peer)?;
        let account = node.store.owner_of(&peer)?;
        for (original, proofs) in originals.iter().zip(&mut proofs) {
            if proofs.count() >= PROOFS {
                continue;
            }
            match client.holds_all(node.store.owner(), &original.tests[asked]) {
                Ok(false) => {}
                Ok(true) if own => proofs.met_own(),
                Ok(true) => proofs.met(account),
                // The line, not an answer: the rest is asked of another.
                Err(_) => break,
            }
        }
        asked += 1;
    }
    let proved = originals
        .into_iter()
        .zip(proofs)
        .filter(|(_, proofs)| proofs.count() >= PROOFS)
        .map(|(original, _)| original.path)
        .collect();
    Ok((proved, Some(asked)))
}

/// The application just deleted these photos of the account from the phone's
/// own folders: they are not files a person lost, no list says they are still
/// on this phone, and their small pictures stay.
///
/// # Errors
///
/// When a record cannot be written: the photos are then listed in the trash
/// screen as gone from the phone, and are in the account all the same.
pub fn offload_done(node: &Node, paths: &[String]) -> Answer {
    let gone: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    crate::trash::left_on_purpose(&node.home, &gone).map_err(|error| trash_failed(&error))?;
    let dir = node.store.root();
    let may_go = itsanas_store::always::without(dir, gone.iter().copied());
    itsanas_store::freed::add_many(dir, may_go).map_err(|error| trash_failed(&error))?;
    let hashes: BTreeMap<String, [u8; 32]> = shown(node)?
        .0
        .into_iter()
        .map(|file| (file.path, file.content_hash))
        .collect();
    for path in gone {
        if let Some(hash) = hashes.get(path) {
            thumbs::keep_for_good(node, &thumbs::key(node, hash));
        }
    }
    Ok("{}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone_folder::{FolderFile, imported};
    use crate::testing::{PASSPHRASE, noise, serving};
    use itsanas_policy::Scope;

    struct Account {
        dir: tempfile::TempDir,
        phone: Node,
        machines: Vec<Node>,
    }

    impl Account {
        fn of(machines: usize) -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let (phone, phrase) =
                Node::create(&dir.path().join("phone"), PASSPHRASE, "camille").expect("create");
            let machine = |n: usize| {
                let home = dir.path().join(format!("machine {n}"));
                Node::restore(&home, PASSPHRASE, "camille", &phrase.0).expect("restore")
            };
            let machines = (0..machines).map(machine).collect();
            Self {
                dir,
                phone,
                machines,
            }
        }

        /// A photo of the phone's folder that went to the account.
        fn sent(&self, name: &str, content: &[u8]) -> String {
            let file = FolderFile {
                path: format!("Camera/{name}"),
                size: content.len() as u64,
                modified: 1,
            };
            let path = file.in_account();
            self.phone.store.write_file(&path, content).expect("write");
            self.phone.store.flush_segment().expect("flush");
            imported(&self.phone.home, &file).expect("record");
            path
        }

        fn listed(&self, names: &[&str]) {
            let files: Vec<_> = names
                .iter()
                .map(|name| FolderFile {
                    path: format!("Camera/{name}"),
                    size: 1,
                    modified: 1,
                })
                .collect();
            crate::trash::note_listing(&self.phone.home, &files).expect("listing");
        }

        fn sync(&self, machine: usize) {
            serving(&self.machines[machine], |at| {
                let at = at.to_string();
                crate::daemon::sync_for_test(&self.phone, &at, Scope::Everything);
            });
        }

        /// What `originals` may leave the phone, every machine serving.
        fn proved(&self, originals: &[(&str, &[u8])]) -> (Vec<String>, Option<usize>) {
            let read = originals
                .iter()
                .map(|(path, content)| read(&self.phone, path, *content).expect("read"))
                .collect();
            self.with_all(Vec::new(), |at| {
                prove(&self.phone, read, at.into_iter().map(|at| (at, None))).expect("prove")
            })
        }

        fn with_all<T>(&self, at: Vec<String>, body: impl FnOnce(Vec<String>) -> T) -> T {
            let Some(machine) = self.machines.get(at.len()) else {
                return body(at);
            };
            serving(machine, |here| {
                let mut at = at;
                at.push(here.to_string());
                self.with_all(at, body)
            })
        }
    }

    /// The whole promise. Sabotage: count one proof as enough.
    #[test]
    fn red_team_a_photo_leaves_the_phone_only_when_two_machines_prove_all_of_it_now() {
        let account = Account::of(2);
        let (first, second) = (noise(400_000), noise(300_000));
        let one = account.sent("one.jpg", &first);
        account.sync(0);
        account.sync(1);
        let two = account.sent("two.jpg", &second);
        account.sync(0);
        let asked: [(&str, &[u8]); 2] = [(&one, &first), (&two, &second)];
        let (proved, machines) = account.proved(&asked);
        assert_eq!(machines, Some(2));
        assert_eq!(
            proved,
            std::slice::from_ref(&one),
            "a photo a single machine holds would have left the phone"
        );
        account.sync(1);
        assert_eq!(account.proved(&asked).0, [one.clone(), two.clone()]);

        // One chunk of it is gone from a machine that said it held it all.
        let entry = account.phone.store.stat(&two).expect("stat").expect("file");
        let owner = account.phone.store.owner();
        let lost = entry.chunks.last().expect("chunk");
        assert!(
            account.machines[0]
                .vault
                .remove_chunk(owner, lost)
                .expect("remove")
        );
        assert_eq!(
            account.proved(&asked).0,
            [one],
            "a photo cut short on one of its two machines would have left the phone"
        );
    }

    /// Two machines prove a photo whose place in the account is said in no log
    /// yet, for one of them that is off may hold more of it: this phone alone
    /// knows of the photo, and it stays. Sabotage: ask for proofs alone.
    #[test]
    fn red_team_a_photo_no_sealed_log_names_stays_on_the_phone() {
        let account = Account::of(2);
        let off = itsanas_crypto::DeviceKeys::generate().expect("keys");
        let store = &account.phone.store;
        store.admit_member(&off.device_id(), false).expect("member");
        store.hold_log();
        let content = noise(200_000);
        let path = account.sent("one.jpg", &content);
        account.sync(0);
        account.sync(1);
        assert_eq!(store.unsealed_entries().expect("read").len(), 1);
        let asked: [(&str, &[u8]); 1] = [(&path, &content)];
        assert_eq!(account.proved(&asked).0, Vec::<String>::new());

        store
            .note_log_compared(off.device_id(), false)
            .expect("met");
        store.flush_segment().expect("flush").expect("sealed");
        assert_eq!(account.proved(&asked).0, [path]);
    }

    /// The one other machine there is has every piece of a file whose log entry
    /// waits: nobody but this phone can list it, so logging out counts it as only
    /// here, until the entry is sealed. Sabotage: count the pieces alone.
    #[test]
    fn red_team_a_file_no_sealed_log_names_is_only_here_when_logging_out() {
        let account = Account::of(1);
        let off = itsanas_crypto::DeviceKeys::generate().expect("keys");
        let store = &account.phone.store;
        store.admit_member(&off.device_id(), false).expect("member");
        store.hold_log();
        account.sent("one.jpg", &noise(200_000));
        account.sync(0);
        let only_here = || {
            let said = crate::account::logout_check(&account.phone, false).expect("check");
            let said: serde_json::Value = serde_json::from_str(&said).expect("json");
            said["onlyHere"].as_u64().expect("a number")
        };
        assert_eq!(store.unsealed_entries().expect("read").len(), 1);
        assert_eq!(only_here(), 1);

        store
            .note_log_compared(off.device_id(), false)
            .expect("met");
        store.flush_segment().expect("flush").expect("sealed");
        assert_eq!(only_here(), 0);
    }

    /// A photo of a folder asked to be here always is offered, proved and freed
    /// by nothing that lets go because the phone has the original. Sabotage:
    /// leave `always` out of any of the three.
    #[test]
    fn a_photo_always_here_never_leaves_the_phone() {
        let account = Account::of(2);
        let node = &account.phone;
        let content = noise(60_000);
        let path = account.sent("one.jpg", &content);
        itsanas_store::always::add(node.store.root(), &path).expect("always");
        account.sync(0);
        account.sync(1);
        account.listed(&["one.jpg"]);
        let offered = offload_candidates(node, 0, i64::MAX).expect("offered");
        assert!(!offered.contains("one.jpg"), "{offered}");
        assert!(offered.contains("\"waiting\":0,"), "{offered}");
        let (proved, _) = account.proved(&[(&path, &content)]);
        assert_eq!(proved.len(), 0, "it is proved to be let go of");
        offload_done(node, std::slice::from_ref(&path)).expect("done");
        assert!(!itsanas_store::freed::list(node.store.root()).contains(&path));
    }

    /// One machine reached at two addresses is one machine. Sabotage: count
    /// answers, not machines.
    #[test]
    fn red_team_one_machine_at_two_addresses_proves_a_photo_once() {
        let account = Account::of(1);
        let content = noise(200_000);
        let path = account.sent("one.jpg", &content);
        account.sync(0);
        let read = || vec![read(&account.phone, &path, &content[..]).expect("read")];
        let (proved, machines) = serving(&account.machines[0], |at| {
            let twice = [(at.to_string(), None), (at.to_string(), None)];
            prove(&account.phone, read(), twice.into_iter()).expect("prove")
        });
        assert_eq!((proved.len(), machines), (0, Some(1)));
    }

    /// A run cut before its proof leaves what it read. Sabotage: keep both
    /// readings of one path.
    #[test]
    fn red_team_a_photo_edited_since_a_run_that_was_cut_stays_on_the_phone() {
        let account = Account::of(2);
        let content = noise(60_000);
        let path = account.sent("one.jpg", &content);
        account.sync(0);
        account.sync(1);
        let node = &account.phone;
        offload_read(node, &path, &content[..]).expect("read");
        offload_read(node, &path, &noise(59_000)[..]).expect("read again");
        let read = READ.lock().expect("read").take().expect("some").1;
        let (proved, machines) = account.with_all(Vec::new(), |at| {
            prove(node, read, at.into_iter().map(|at| (at, None))).expect("prove")
        });
        assert_eq!(proved, Vec::<String>::new());
        // Nobody was asked, which is not nobody answering: the next go on.
        assert_eq!(machines, None);
    }

    /// THE FAULT: two photos of the phone recorded as one file of the account,
    /// and not the same any more. The one that is in the account proved the
    /// file, and the other left the phone on that word. Sabotage: keep the last
    /// reading alone.
    #[test]
    fn red_team_two_originals_that_differ_never_leave_on_the_proof_of_one() {
        let account = Account::of(2);
        let content = noise(60_000);
        let path = account.sent("one.jpg", &content);
        account.sync(0);
        account.sync(1);
        let node = &account.phone;
        offload_read(node, &path, &noise(59_000)[..]).expect("read the other");
        offload_read(node, &path, &content[..]).expect("read it");
        let read = READ.lock().expect("read").take().expect("some").1;
        let (proved, _) = account.with_all(Vec::new(), |at| {
            prove(node, read, at.into_iter().map(|at| (at, None))).expect("prove")
        });
        assert_eq!(proved, Vec::<String>::new());
    }

    /// Sabotage: prove what was read without asking whether it is the
    /// account's file.
    #[test]
    fn red_team_an_original_edited_or_deleted_from_the_account_stays_on_the_phone() {
        let account = Account::of(2);
        let (old, new) = (noise(90_000), noise(120_000));
        let kept = account.sent("kept.jpg", &old);
        let edited = account.sent("edited.jpg", &new);
        let trashed = account.sent("trashed.jpg", b"deleted elsewhere");
        super::super::trash_put(&account.phone, &trashed, 30).expect("trash");
        for machine in [0, 1] {
            account.sync(machine);
        }
        // `edited.jpg` on the phone holds what the account has as `kept.jpg`:
        // every chunk of it is proved, and it is not the account's `edited.jpg`.
        let asked: [(&str, &[u8]); 4] = [
            (&kept, &old),
            (&edited, &old),
            (&trashed, b"deleted elsewhere"),
            ("Phone/Camera/never sent.jpg", &old),
        ];
        assert_eq!(account.proved(&asked).0, [kept]);
    }

    /// What was freed is not what a person lost, until it is back on the phone
    /// and lost again. Sabotage: leave it in the listing; do not note it as
    /// kept; or keep that note for ever.
    #[test]
    fn red_team_a_photo_freed_is_neither_on_this_phone_nor_among_what_left_it() {
        let account = Account::of(0);
        let node = &account.phone;
        let content = noise(1_000);
        let freed = account.sent("freed.jpg", &content);
        account.sent("lost.jpg", b"by accident");
        account.sent("still.jpg", b"there");
        let key = thumbs::key(node, blake3::hash(&content).as_bytes());
        thumbs::put(node, &key, b"small picture").expect("thumbnail");
        account.listed(&["freed.jpg", "still.jpg"]);
        offload_done(node, std::slice::from_ref(&freed)).expect("done");
        assert!(!crate::trash::listed(&node.home).contains("Camera/freed.jpg"));
        assert!(crate::trash::listed(&node.home).contains("Camera/still.jpg"));
        let all = shown(node).expect("files").0;
        let all = all.into_iter().map(|file| file.path).collect();
        assert_eq!(
            crate::trash::left_the_folder(&node.home, &all),
            ["Phone/Camera/lost.jpg"]
        );
        std::fs::remove_dir_all(node.home.join(thumbs::THUMBS)).expect("sweep");
        assert!(
            thumbs::get(node, &key).expect("get").is_some(),
            "the small picture of a freed photo went with the others"
        );
        account.listed(&["freed.jpg", "still.jpg"]);
        account.listed(&["still.jpg"]);
        assert_eq!(
            crate::trash::left_the_folder(&node.home, &all),
            ["Phone/Camera/freed.jpg", "Phone/Camera/lost.jpg"],
            "a photo put back and then lost is not said to be gone"
        );
        drop(account.dir);
    }

    /// Sabotage: offer what a messaging application shows, or what no other
    /// machine proved.
    #[test]
    fn the_photos_offered_are_old_enough_and_already_let_go_of_by_the_store() {
        let account = Account::of(2);
        let content = noise(50_000);
        for name in [
            "IMG_20200101_101500.jpg",
            "IMG_20260101_101500.jpg",
            "WhatsApp/IMG_20200101_101501.jpg",
        ] {
            account.sent(name, &content);
        }
        account.listed(&[
            "IMG_20200101_101500.jpg",
            "IMG_20260101_101500.jpg",
            "WhatsApp/IMG_20200101_101501.jpg",
        ]);
        let node = &account.phone;
        let offered = || -> serde_json::Value {
            let before = 1_735_689_600;
            let answer = offload_candidates(node, 0, before).expect("candidates");
            serde_json::from_str(&answer).expect("json")
        };
        assert_eq!(offered()["photos"].as_array().expect("rows").len(), 0);
        // Held by the store, it is on the phone too: nobody is to put it back.
        let shown = crate::phone::photos(node, 0).expect("photos");
        let shown: serde_json::Value = serde_json::from_str(&shown).expect("json");
        let rows = shown["photos"].as_array().expect("rows");
        let both =
            |row: &&serde_json::Value| row[3] == 1 && row[6] == "Camera/IMG_20200101_101500.jpg";
        assert_eq!(rows.iter().filter(both).count(), 1, "{shown}");
        assert_eq!((offered()["waiting"]).as_u64(), Some(1));
        for machine in [0, 1] {
            account.sync(machine);
        }
        let now = itsanas_store::now_unix();
        for (path, _) in node.store.entries().expect("entries") {
            node.store.release(&path, now).expect("release");
        }
        let after = offered();
        assert_eq!(after["waiting"], 0);
        let rows = after["photos"].as_array().expect("rows");
        assert_eq!(rows.len(), 1, "{after}");
        assert_eq!(rows[0][0], "Phone/Camera/IMG_20200101_101500.jpg");
        assert_eq!(rows[0][6], "Camera/IMG_20200101_101500.jpg");
    }
}
