//! The synced folder: opening it, reconciling it with the store, and waiting
//! for it to change or for the next round to be due.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use itsanas_folder::{Folder, Held, Undoing, Watcher, watch};

use super::{
    SETTLE_LIMIT, SHUTDOWN_POLL,
    pace::PassPace,
    pledge::{local, vault_present},
    round::report_drain_refusals,
    shutdown::{PAUSED_FOR_VAULT, RESTART_ASKED},
};
use crate::{error::Result, node::Node};

/// Take in what changed: the folder (or, with none, the disk's room), then
/// what peers pushed into the vault. Not called at all while paused -- a
/// `match` arm that ignored a result computed anyway was the first version of
/// this guard, and it drained the vault of a paused node (#243's review).
///
fn take_in(node: &Node, folder: Option<&(Folder, Option<Watcher>)>, deep: bool) -> Pass {
    let mut changed = Pass::default();
    // What waited its days in the trash is deleted now, from every machine.
    if let Err(error) = crate::phone::purged_trash(node) {
        eprintln!(
            "itsanas: the trash could not be emptied: {}",
            error.message()
        );
    }
    if let Some((folder, _)) = folder {
        changed = reconcile(node, folder, deep);
    } else if let Err(error) = node.bound_writes() {
        // `reconcile_once` refreshes the bound; with no folder nothing
        // did, and the pulls below would meet the ceiling `Node::open`
        // sets, which is none (8.1b).
        eprintln!("itsanas: could not work out this disk's room: {error}");
    }

    // Anything a peer pushed into this node's vault while it was serving.
    // Without this a node that never dials anybody — because it has no
    // peers configured, or because its peers are behind NAT and can only
    // push — would hold its own data and never look at it.
    match crate::keeping::drain(&node.store, &node.vault, &node.config.keeping()) {
        Ok(report) => {
            if report.changed_anything() {
                println!(
                    "pushed to us: {} files, {} conflicts",
                    report.adopted, report.conflicted
                );
                changed.worked = true;
                if let Some((folder, _)) = folder {
                    changed.here |= reconcile(node, folder, false).here;
                }
            }
            report_drain_refusals(&report);
        }
        Err(error) => eprintln!("itsanas: could not apply pushed data: {error}"),
    }
    // What waited for this machine's log to be compared, once it may go: with no
    // folder and nobody to dial, nothing else would.
    if node.store.twin().is_none()
        && let Err(error) = node.store.flush_segment()
    {
        eprintln!("itsanas: could not seal what was written here: {error}");
    }
    changed
}

/// What a pass found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Pass {
    /// The folder changed here: files to send out.
    pub(super) here: bool,
    /// Anything moved at all, or is still being written.
    pub(super) worked: bool,
    /// It went through, whatever it found.
    took: bool,
}

/// [`take_in`], at the pace of what it costs. Whether the folder changed here.
pub(super) fn look_at(
    node: &Node,
    folder: Option<&(Folder, Option<Watcher>)>,
    deep: bool,
    pace: &mut PassPace,
) -> bool {
    let began = Instant::now();
    let found = take_in(node, folder, deep);
    // A deep one reads every file: its cost is no ordinary look's.
    pace.looked(began, Instant::now(), found.worked || deep);
    if deep {
        super::strain::deep_done(&node.home, itsanas_discover::now_unix());
    }
    found.here
}

/// Block until the folder changes, the next sync is due, or shutdown. Whether
/// the folder changed.
pub(super) fn wait_for_work(
    folder: Option<&(Folder, Option<Watcher>)>,
    next_sync: Instant,
    shutdown: &AtomicBool,
) -> bool {
    let budget = next_sync.saturating_duration_since(Instant::now());

    if let Some((_, Some(watcher))) = folder {
        // Chopped into slices so a Ctrl-C during a long quiet period is still
        // noticed promptly.
        let slice = budget.min(Duration::from_secs(2));
        return watcher.wait_for_quiet(slice, watch::DEFAULT_DEBOUNCE, SETTLE_LIMIT);
    }

    // No watcher: plain sleep, still chopped for responsiveness.
    let deadline = Instant::now() + budget.min(Duration::from_secs(2));
    while Instant::now() < deadline && !shutdown.load(Ordering::Relaxed) {
        std::thread::sleep(SHUTDOWN_POLL);
    }
    false
}

/// Open the configured folder and start watching it, if one is configured.
pub(super) fn open_folder(node: &Node) -> Result<Option<(Folder, Option<Watcher>)>> {
    let Some(path) = &node.config.folder else {
        return Ok(None);
    };

    let folder = Folder::open(path)?;

    // A watcher is a latency optimisation. If the platform will not give us
    // one — too many watches, an unusual filesystem — the periodic rescan
    // still does the job, so this is a warning rather than a failure.
    let watcher = match Watcher::new(folder.root()) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            eprintln!(
                "itsanas: could not watch {}: {error}. Falling back to periodic \
                 scanning only, so local edits will take up to one interval to \
                 be noticed.",
                folder.root().display()
            );
            None
        }
    };

    Ok(Some((folder, watcher)))
}

/// One folder pass. Never propagates an error.
///
/// Two outcomes here are not failures of this daemon and must not read as
/// noise: a storage that is not mounted, and a pass that held deletions. Both
/// mean somebody has to do something, and both are said loudly, because the
/// alternative -- a line in a log nobody reads -- is how a disk stays unmounted
/// for a week.
pub(crate) fn reconcile_once(node: &Node, folder: &Folder, deep: bool) {
    reconcile(node, folder, deep);
}

/// Whether the loop turns once more. Asked to stop, a portable copy looks at
/// its folder and, when something done on it is on no other machine yet, does
/// one last round: the drive leaves with whoever asked. `last_full` is
/// cleared for that round to be due. Ctrl-C again during it ends it. Nothing
/// is added when the program restarts, is paused, or the drive went or fails.
pub(super) fn goes_on(
    node: &Node,
    folder: Option<&(Folder, Option<Watcher>)>,
    shutdown: &AtomicBool,
    last_full: &mut Option<Instant>,
) -> bool {
    let stopping = shutdown.load(Ordering::Relaxed);
    let last = local(node).last_round.swap(false, Ordering::SeqCst);
    if !stopping && !last {
        return true;
    }
    shutdown.store(true, Ordering::SeqCst);
    let Some((folder, _)) = folder.filter(|_| {
        crate::portable::is_portable(&node.home)
            && vault_present(&node.vault_dir())
            && !PAUSED_FOR_VAULT.load(Ordering::SeqCst)
            && super::failed_disk::why(node).is_none()
            && !super::UPDATED.load(Ordering::SeqCst)
            && !RESTART_ASKED.load(Ordering::SeqCst)
            && !crate::control::paused_on_disk(&node.home)
    }) else {
        return false;
    };
    reconcile(node, folder, false);
    if local(node).carried().unsent() && !last {
        println!("sending your last changes first (Ctrl-C again to stop without)…");
        local(node).last_round.store(true, Ordering::SeqCst);
        *last_full = None;
        shutdown.store(false, Ordering::SeqCst);
        return true;
    }
    println!("{}", local(node).carried().parting());
    false
}

/// The problem lines of the last pass, so that a problem is said when it
/// starts and not again every pass while it lasts: a case-only pair on the
/// laptop wrote the same line into its log every round (2026-12-01).
static SAID: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// How many files the last pass could not take, each named when it began.
pub(super) fn left_out() -> usize {
    SAID.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len()
}

/// The lines of `report`'s problems not said by the pass before, `said`
/// becoming this pass's: one that stops and comes back is said again.
fn news(
    said: &mut std::collections::BTreeSet<String>,
    report: &itsanas_folder::ReconcileReport,
) -> Vec<String> {
    let now: std::collections::BTreeSet<String> = report.problems().into_iter().collect();
    let fresh = now.difference(said).cloned().collect();
    *said = now;
    fresh
}

/// Whether a pass found something changed *here*: a file taken in from the
/// folder or deleted from it. What it wrote out from the store came from
/// elsewhere and has nobody to go to.
pub(super) fn changed_here(report: &itsanas_folder::ReconcileReport) -> bool {
    !report.imported.is_empty() || !report.removed_from_store.is_empty()
}

/// [`reconcile_once`], saying what it found.
fn reconcile(node: &Node, folder: &Folder, deep: bool) -> Pass {
    // A program's data is all rewritten every night, with nobody to ask.
    let asked = crate::control::Control::read(&node.home);
    folder.hold_changes(!asked.is_ok_and(|asked| asked.app.is_some()));
    let root = node.store.root();
    let now = itsanas_store::now_unix();
    let undoing = match Undoing::begin(root, now) {
        Ok(asked) => asked.or_else(|| Undoing::again(root, now)),
        Err(error) => {
            eprintln!("itsanas: could not note what is to be put back: {error}");
            None
        }
    };
    let pass = one_pass(node, folder, deep);
    let Some(mut undoing) = undoing.filter(|_| pass.took) else {
        return pass;
    };
    // What this pass could not is tried again: the machine that holds what they
    // were may be off.
    let done = crate::rewind::undo(node, &mut undoing);
    if let Err(error) = undoing.keep(root) {
        eprintln!("itsanas: could not note what is left to put back: {error}");
        return pass;
    }
    match done {
        Ok(done) => {
            Held::done(root);
            println!(
                "folder: put back as they were: {} files; in the trash: {}; not done: {}",
                done.back, done.trashed, done.left
            );
        }
        Err(error) => eprintln!("itsanas: could not put the files back: {}", error.message()),
    }
    one_pass(node, folder, false)
}

fn one_pass(node: &Node, folder: &Folder, deep: bool) -> Pass {
    // Counting what other devices wrote since the last pass. On failure the
    // bound from the last pass stays, which is never none: opening the node
    // set one.
    if let Err(error) = node.bound_writes() {
        eprintln!("itsanas: could not count the account's files elsewhere: {error}");
    }
    let in_force = super::folder_in_force(node);
    if in_force.as_ref().is_some_and(|now| now != folder.root()) {
        return Pass::default();
    }
    match folder.reconcile(&node.store, deep) {
        Ok(report) => {
            if report.changed_anything() {
                println!("folder: {}", report.summary());
                // Named, so that a log says which files moved and a rename
                // reads as one, but bounded: a first pass over a full
                // library would otherwise flood it.
                for line in report.lines(Some(itsanas_folder::LINES_IN_A_LOG)) {
                    println!("{line}");
                }
            }
            if report.taken_back > 0 {
                println!(
                    "folder: {} chunk(s) this disk had lost, taken again from the files here",
                    report.taken_back
                );
            }
            if report.held_anything() {
                println!(
                    "folder: HELD {} rewritten and {} missing file(s): too many at once to go on without somebody looking",
                    report.held_changes, report.held_deletions
                );
                println!("  The account keeps them as they were, here and everywhere else.");
                println!("  If this was meant: `itsanas folder --confirm`.");
                println!("  To put the files back as they were: `itsanas folder --undo`.");
                if report.held_changes == 0 {
                    println!("  Only taken off this computer: `itsanas folder --only-here`.");
                }
            }
            let mut said = SAID
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for line in news(&mut said, &report) {
                eprintln!("{line}");
            }
            drop(said);
            let here = changed_here(&report) || !report.still_writing.is_empty();
            if report.held_anything() {
                local(node).carried().failed();
            }
            if report.changed_anything() || here {
                local(node).carried().moved(here);
            }
            Pass {
                here: changed_here(&report),
                worked: report.changed_anything() || here,
                took: true,
            }
        }
        Err(error) => {
            eprintln!("itsanas: folder scan failed: {error}");
            local(node).carried().failed();
            Pass::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_folder::Answer;

    /// A problem is said when it starts, not every pass, and again when it
    /// comes back after a pass without it. Sabotage: `news` answers every
    /// problem of the pass (the case-pair line in the log every round).
    #[test]
    fn red_team_a_lasting_problem_is_said_once_and_again_when_it_returns() {
        let mut report = itsanas_folder::ReconcileReport::default();
        report
            .refused
            .push(("notes.".into(), "component ends with a space or dot".into()));
        let mut said = std::collections::BTreeSet::new();
        let first = news(&mut said, &report);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].contains("notes.") && first[0].contains("not synced"),
            "{first:?}"
        );
        assert!(
            news(&mut said, &report).is_empty(),
            "the same problem was said again"
        );
        let _ = news(&mut said, &itsanas_folder::ReconcileReport::default());
        assert_eq!(
            news(&mut said, &report).len(),
            1,
            "a problem that came back went unsaid"
        );
    }

    /// Only what changed here sends a round early: files written out from
    /// the store came from a peer, and two daemons answering each other's
    /// writes with rounds would never be quiet.
    #[test]
    fn only_a_change_made_here_calls_for_an_early_round() {
        let mut report = itsanas_folder::ReconcileReport::default();
        report.exported.push("a".into());
        report.deleted_from_disk.push("b".into());
        assert!(!changed_here(&report), "a peer's file called for a round");
        let mut imported = itsanas_folder::ReconcileReport::default();
        imported.imported.push("c".into());
        assert!(changed_here(&imported));
        let mut deleted = itsanas_folder::ReconcileReport::default();
        deleted.removed_from_store.push("d".into());
        assert!(changed_here(&deleted));
    }

    /// A machine put back to an older image, with a trash whose days are over
    /// and a new file in its folder: the first pass deleted for good and sealed
    /// it, before any contact, and the machine wrote nothing ever again. Nothing
    /// is deleted nor sealed before its log is back, `status` says that it
    /// waits, and what was taken out of the trash since stays. Sabotages: empty
    /// the trash first; open a node long silent as any other.
    #[test]
    fn red_team_the_first_pass_of_a_machine_put_back_locks_nothing_out() {
        fn copy(from: &std::path::Path, to: &std::path::Path) {
            std::fs::create_dir_all(to).expect("directory");
            for entry in std::fs::read_dir(from).expect("read") {
                let entry = entry.expect("entry");
                if entry.path().is_dir() {
                    copy(&entry.path(), &to.join(entry.file_name()));
                } else {
                    std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
                }
            }
        }
        let (dir, pass) = (tempfile::tempdir().expect("tempdir"), "a passphrase");
        let home = dir.path().join("vm");
        let (vm, phrase) = Node::create(&home, pass, "camille").expect("node");
        let nas = dir.path().join("nas");
        let nas = Node::restore(&nas, pass, "camille", &phrase.0).expect("node");
        let round = |node: &Node| {
            crate::testing::serving(&nas, |at| {
                let all = itsanas_policy::Scope::Everything;
                crate::daemon::sync_for_test(node, &at.to_string(), all);
            });
        };
        for path in ["gone.txt", "wanted.txt"] {
            vm.store.write_file(path, b"last month").expect("write");
            itsanas_store::trash::put(&vm.store, path, 0, 1).expect("trash");
        }
        vm.store.flush_segment().expect("flush");
        round(&vm);
        let month_ago = itsanas_store::index::now_unix() - 30 * 86_400;
        vm.store
            .note_seen_at(&nas.store.device_id(), month_ago)
            .expect("seen");
        drop(vm);
        let image = dir.path().join("image");
        copy(&home, &image);
        let vm = Node::open(&home, pass).expect("open");
        round(&vm);
        vm.store.write_file("wanted.txt", b"since").expect("write");
        vm.store.remove_file("gone.txt").expect("remove");
        vm.store.flush_segment().expect("flush").expect("sealed");
        round(&vm);
        drop(vm);

        let vm = Node::open(&image, pass).expect("open");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        std::fs::write(folder.root().join("new.txt"), "dropped here").expect("write");
        let folder = (folder, None);
        let sealed = vm.store.chain_length().expect("length");
        take_in(&vm, Some(&folder), false);
        assert_eq!(vm.store.chain_length().expect("length"), sealed);
        assert!(vm.store.stat("wanted.txt").expect("read").is_some());
        assert!(vm.store.stat("new.txt").expect("read").is_some());
        let mut status = String::new();
        crate::coverage::report_unreliable_peers(&vm, &mut status).expect("status");
        assert!(status.contains("not announced yet"), "{status}");

        for _ in 0..2 {
            round(&vm);
            take_in(&vm, Some(&folder), false);
        }
        assert_eq!(vm.store.twin(), None);
        let read = |path: &str| vm.store.read_file(path).expect("read");
        assert_eq!(read("wanted.txt").as_deref(), Some(&b"since"[..]));
        assert_eq!(read("gone.txt"), None);
        assert_eq!(vm.store.unsealed_entries().expect("read").len(), 0);
        round(&vm);
        take_in(&nas, None, false);
        let there = nas.store.read_file("new.txt").expect("read");
        assert_eq!(there.as_deref(), Some(&b"dropped here"[..]));
    }

    /// A folder scrambled by a program, half of it already sent, is as it was
    /// once the person says so: on disk, in the account, and without what the
    /// program added; an edit made elsewhere meanwhile stays. Sabotages: `sent`
    /// is left out of what is put back; the held files are not taken in first.
    #[test]
    fn red_team_a_scrambled_folder_is_put_back_on_one_answer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        let disk = |n: usize| folder.root().join(format!("{n}.jpg"));
        for n in 0..60 {
            std::fs::write(disk(n), format!("photo {n}")).expect("write");
        }
        reconcile_once(&node, &folder, false);
        let at = itsanas_store::now_unix();
        while itsanas_store::now_unix() <= at + 1 {
            std::thread::sleep(Duration::from_millis(20));
        }
        for n in 0..15 {
            std::fs::write(disk(n), format!("scrambled {n}")).expect("write");
        }
        reconcile_once(&node, &folder, false);
        for n in 15..40 {
            std::fs::write(disk(n), format!("scrambled {n}")).expect("write");
        }
        // Sent scrambled already, then again: what it was is before both.
        std::fs::write(disk(3), "scrambled twice").expect("write");
        std::fs::remove_file(disk(40)).expect("remove");
        std::fs::write(folder.root().join("40.jpg.locked"), "scrambled 40").expect("write");
        node.store
            .write_file("50.jpg", b"edited elsewhere")
            .expect("write");
        reconcile_once(&node, &folder, false);
        let root = node.store.root();
        assert_eq!(Held::read(root).expect("held").count(), 41);

        assert!(Held::answer(root, Answer::Undo).expect("answer"));
        reconcile_once(&node, &folder, false);
        assert_eq!(Held::read(root), None);
        for n in (0..60).filter(|n| *n != 50) {
            let content = std::fs::read(disk(n)).expect("on disk");
            assert_eq!(content, format!("photo {n}").as_bytes(), "{n}");
        }
        assert_eq!(std::fs::read(disk(50)).expect("there"), b"edited elsewhere");
        assert!(!folder.root().join("40.jpg.locked").exists());
        // The scrambled bytes stay a version: nothing was thrown away.
        let versions =
            itsanas_store::versions(&node.store, &node.vault, "20.jpg").expect("versions");
        assert!(versions.len() >= 3, "{}", versions.len());
    }

    /// What was asked for stays to be done while no machine that answers holds
    /// what the files were, and is done once one does. Sabotages: what is left
    /// is not written down; a file the person wrote since is put back too.
    #[test]
    fn red_team_files_not_put_back_yet_are_not_forgotten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        let disk = |n: usize| folder.root().join(format!("{n}.jpg"));
        for n in 0..40 {
            std::fs::write(disk(n), format!("photo {n}")).expect("write");
        }
        reconcile_once(&node, &folder, false);
        let at = itsanas_store::now_unix();
        while itsanas_store::now_unix() <= at + 1 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut away = Vec::new();
        for n in [5, 6] {
            let entry = node.store.stat(&format!("{n}.jpg")).expect("stat");
            let chunk = entry.expect("there").chunks[0];
            let sealed = node.store.blobs().get(&chunk).expect("read");
            away.push((chunk, sealed.expect("here")));
        }
        for n in 0..25 {
            std::fs::write(disk(n), format!("scrambled {n}")).expect("write");
        }
        reconcile_once(&node, &folder, false);
        for (chunk, _) in &away {
            node.store.blobs().remove(chunk).expect("remove");
        }
        let root = node.store.root();
        assert!(Held::answer(root, Answer::Undo).expect("answer"));
        reconcile_once(&node, &folder, false);
        let read = |n: usize| std::fs::read_to_string(disk(n)).expect("read");
        assert_eq!((read(4), read(5)), ("photo 4".into(), "scrambled 5".into()));
        assert_eq!(Held::read(root), None);
        assert_eq!(Undoing::waiting(root), 2);

        for (chunk, sealed) in &away {
            node.store.blobs().put(chunk, sealed).expect("put");
        }
        let mut undoing = Undoing::begin(root, 0).expect("read");
        assert!(undoing.is_none(), "nothing is asked for twice");
        while itsanas_store::now_unix() <= Undoing::left(root).asked {
            std::thread::sleep(Duration::from_millis(20));
        }
        node.store
            .write_file("6.jpg", b"written since")
            .expect("write");
        undoing = Undoing::again(root, itsanas_store::now_unix());
        assert!(undoing.is_none(), "tried again at every pass");
        let undoing = &mut Undoing::left(root);
        crate::rewind::undo(&node, undoing).expect("undo");
        assert!(undoing.paths.is_empty(), "{undoing:?}");
        let now = |path: &str| node.store.read_file(path).expect("read").expect("there");
        assert_eq!(now("5.jpg"), b"photo 5");
        assert_eq!(now("6.jpg"), b"written since");
    }
}
