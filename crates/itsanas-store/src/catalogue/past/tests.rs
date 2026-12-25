use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

use super::*;

const ANY: ShareId = ShareId::from_bytes([0; 16]);

struct Machine {
    _dir: tempfile::TempDir,
    store: Store,
    vault: Vault,
}

fn machine(seed: u8) -> Machine {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
        crate::ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Machine {
        _dir: dir,
        store,
        vault,
    }
}

impl Machine {
    fn folder(&self) -> Arc<Folder> {
        let folders =
            folders(&self.store, &self.vault, &[(ANY, "photos".to_owned())]).expect("read");
        Arc::clone(folders.of(ANY).expect("asked for"))
    }

    /// Now, then before, a letter each: the content, or `-` for deleted.
    fn told(&self, path: &str) -> String {
        let folder = self.folder();
        let Some(row) = folder.rows.get(path) else {
            return String::new();
        };
        let letter = |content: &Content| match content {
            None => '-',
            Some(hash) => ('a'..='z')
                .find(|letter| blake3::hash(letter.to_string().as_bytes()).as_bytes() == hash)
                .unwrap_or('?'),
        };
        let now = row.word().now;
        std::iter::once(&now).chain(&row.past).map(letter).collect()
    }

    fn write(&self, path: &str, content: &str) {
        self.store
            .write_file(path, content.as_bytes())
            .expect("write");
    }

    fn theirs(content: &str, version: VersionVector) -> Shown {
        Shown {
            size: content.len() as u64,
            chunks: 1,
            modified_unix: 5,
            content_hash: *blake3::hash(content.as_bytes()).as_bytes(),
            version,
            author: other(1),
        }
    }

    fn take(&self, folders: &Folders, theirs: &Shown, content: &str) -> Result<bool> {
        folders.take(&self.store, "photos/x", theirs, content.as_bytes())
    }
}

/// A device of the other account.
fn other(seed: u8) -> DeviceId {
    DeviceId::from_bytes([0xB0 + seed; 32])
}

/// Every edit, delete, stay in the trash and rename of a path is in its past,
/// in order, on any machine that reads the logs; other folders are not.
/// Sabotage: leave the trash out; or sort by date alone.
#[test]
fn red_team_the_past_of_a_path_is_all_that_was_there_in_order() {
    let here = machine(1);
    here.write("photos/x", "a");
    here.write("photos2/x", "z");
    here.write("photos/x", "b");
    assert_eq!(here.told("x"), "ba");
    deletion::trash_shared(&here.store, "photos/x", crate::now_unix(), 30).expect("trash");
    assert_eq!(here.told("x"), "-ba", "in the trash and still shown");
    deletion::restore_shared(&here.store, &here.vault, "photos/x").expect("restore");
    assert_eq!(here.told("x"), "b-ba");
    here.store.flush_segment().expect("flush");
    here.store.remove_file("photos/x").expect("remove");
    assert_eq!(here.told("x"), "-b-ba");
    here.write("photos/x", "a");
    crate::rename_known(&here.store, &here.vault, "photos/x", "photos/y").expect("rename");
    assert_eq!(
        (here.told("x"), here.told("y")),
        ("-a-b-ba".into(), "a".into())
    );
    assert_eq!(here.folder().live, 1);
    assert_eq!(here.folder().rows.len(), 2, "another folder is told");

    let sibling = machine(2);
    for segment in here.store.segments().expect("segments") {
        sibling.vault.put_segment(&segment).expect("put");
    }
    assert_eq!(sibling.told("x"), "-a-b-ba", "a machine that only lists");
    assert_eq!(sibling.folder().groups, here.folder().groups);
}

/// A conflict of this account's own is not told as it stands, since its copy's
/// name ends a version of a machine the other has none of; settled, the copy
/// has a name made of its content on every machine, and both files stay.
/// Sabotages: tell the copy under its own name; settle nothing.
#[test]
fn red_team_a_conflict_of_ones_own_is_settled_before_it_is_told() {
    let (one, two) = (machine(1), machine(2));
    one.write("photos/x.txt", "a");
    two.write("photos/x.txt", "b");
    let hear = || {
        for (from, to) in [(&one, &two), (&two, &one)] {
            for segment in [from.store.flush_segment()].into_iter().flatten().flatten() {
                to.vault.put_segment(&segment).expect("put");
            }
        }
    };
    hear();
    assert_eq!(one.folder().rows.len(), 1, "the copy is told as it is");
    for machine in [&one, &two] {
        let places = [(ANY, "photos".to_owned())];
        let read = || folders(&machine.store, &machine.vault, &places).expect("read");
        assert!(
            read()
                .settle(&machine.store, &machine.vault)
                .expect("settle")
        );
        assert!(
            !read()
                .settle(&machine.store, &machine.vault)
                .expect("settle")
        );
    }
    hear();
    let shown = |machine: &Machine| {
        let folder = machine.folder();
        let paths: Vec<String> = folder.rows.keys().cloned().collect();
        let told: Vec<String> = paths.iter().map(|path| machine.told(path)).collect();
        (paths, told)
    };
    let (paths, told) = shown(&one);
    assert_eq!(shown(&two), (paths.clone(), told.clone()));
    assert_eq!(paths.len(), 2, "{paths:?}");
    let mut now: Vec<char> = told.iter().filter_map(|told| told.chars().next()).collect();
    now.sort_unstable();
    assert_eq!(now, ['a', 'b'], "{told:?}");
    let listing = crate::catalogue(&one.store, &one.vault).expect("list");
    assert_eq!(listing.files.len(), 2, "{:?}", listing.files);
}

/// Two machines wrote a file apart; who deleted the one that kept the name had
/// not heard of the other, whose copy a third deleted. The logs say it is over,
/// and the machine that wrote it still held it: nothing from the other account
/// was written over it, ever. What is written since the logs were read stays.
/// Sabotages: leave it; look at the logs no more before deleting.
#[test]
fn red_team_a_file_the_account_says_is_over_does_not_stay_where_it_was_written() {
    let (one, two, three) = (machine(1), machine(2), machine(3));
    let hears = |to: &Machine, from: &Machine| {
        from.store.flush_segment().expect("flush");
        for segment in from.store.segments().expect("segments") {
            let _ = to.vault.put_segment(&segment);
        }
    };
    one.write("photos/x", "a");
    two.write("photos/x", "b");
    hears(&three, &one);
    hears(&three, &two);
    let listed = crate::catalogue(&three.store, &three.vault).expect("list");
    let copy = listed
        .files
        .iter()
        .find(|file| conflict::is_sibling(&file.path));
    let copy = copy.expect("a conflict");
    let lost = *blake3::hash(b"a").as_bytes() == copy.content_hash;
    let (author, winner) = if lost { (&one, &two) } else { (&two, &one) };
    assert!(crate::remove_known(&three.store, &three.vault, &copy.path).expect("remove"));
    winner.store.remove_file("photos/x").expect("remove");
    hears(author, &three);
    hears(author, winner);

    let read =
        || folders(&author.store, &author.vault, &[(ANY, "photos".to_owned())]).expect("read");
    let held = || author.store.stat("photos/x").expect("stat");
    let before = read();
    assert!(before.of(ANY).expect("asked").rows["x"].now.is_none());
    assert!(held().is_some(), "the case is gone");
    author.write("photos/y", "c");
    assert!(!before.settle(&author.store, &author.vault).expect("settle"));
    assert!(held().is_some(), "deleted on logs that moved since");
    assert!(read().settle(&author.store, &author.vault).expect("settle"));
    assert!(held().is_none());
    assert!(!read().settle(&author.store, &author.vault).expect("settle"));
}

/// A file one machine put in the trash and another took out, whose clock is
/// behind or in the same second, was deleted and put back; and again when it
/// went there twice. Sabotage: the dates alone, then the numbers of the logs.
#[test]
fn red_team_a_file_taken_out_of_the_trash_was_there_whatever_the_clocks_say() {
    let (fast, slow) = (other(1), other(2));
    let version = |steps: &[(DeviceId, u64)]| {
        let mut version = VersionVector::new();
        for (device, sequence) in steps {
            version.observe(*device, *sequence);
        }
        version
    };
    let event = |at, device, sequence, did| Event {
        at,
        device,
        sequence,
        did,
    };
    let trashed = |at, name: &str, n| {
        let did = Did::Trashed(name.to_owned(), version(&[(fast, n)]));
        event(at, fast, n, did)
    };
    let restored = |at, name: &str, n, mine| {
        let did = Did::Restored(name.to_owned(), version(&[(fast, n), (slow, mine)]));
        event(at, slow, mine, did)
    };
    let wrote = || event(1, fast, 1, Did::Wrote([7; 32], version(&[(fast, 1)])));
    let file = Shown {
        content_hash: [7; 32],
        ..Machine::theirs("a", version(&[(fast, 1)]))
    };
    let past = |events, now| row_of(events, now, None).expect("a row").past;
    let was = Some([7; 32]);
    for back in [6, 10] {
        let mut events = vec![wrote(), trashed(10, "z", 28), restored(back, "z", 28, 5)];
        let now = past(events.clone(), Some(file.clone()));
        assert_eq!(now, [None, was], "at {back}");
        events.push(trashed(10, "a", 29));
        assert_eq!(past(events, None), [was, None, was], "at {back}");
    }
}

/// This machine has an old version, and heard of the newer one another machine
/// of the account wrote: what is kept beside is the newer, which nothing else
/// would show again. Sabotage: keep what is here.
#[test]
fn red_team_what_is_kept_beside_is_the_newest_version_not_the_one_here() {
    let (one, two) = (machine(1), machine(2));
    one.write("photos/x", "a");
    let hears = |to: &Machine, from: &Machine| {
        let segment = from.store.flush_segment().expect("flush").expect("one");
        to.vault.put_segment(&segment).expect("put");
    };
    hears(&two, &one);
    let read = |machine: &Machine| {
        folders(
            &machine.store,
            &machine.vault,
            &[(ANY, "photos".to_owned())],
        )
        .expect("read")
    };
    let version = two.folder().rows["x"].now.clone().expect("x").version;
    let newer = Machine::theirs("b", version.advanced(other(1), 3));
    assert!(two.take(&read(&two), &newer, "b").expect("take"));
    hears(&one, &two);
    assert_eq!(one.told("x"), "ba");
    let here = one.store.read_file("photos/x").expect("read");
    assert_eq!(here.as_deref(), Some(b"a".as_slice()), "the case is gone");
    let folders = read(&one);
    folders
        .keep_beside(&one.store, "photos/x", "photos/x copy")
        .expect("keep");
    assert_eq!(one.told("x copy"), "b");
    assert!(one.store.stat("photos/x copy").expect("stat").is_none());
}

/// Asked again with nothing changed, the logs are not read again; asked once
/// something was written, they are.
#[test]
fn the_folders_are_read_again_when_a_log_moved_and_only_then() {
    let here = machine(1);
    here.write("photos/x", "a");
    let first = here.folder();
    assert!(Arc::ptr_eq(&first, &here.folder()));
    here.write("photos/x", "b");
    assert_eq!(here.told("x"), "ba");
}

/// Two machines of one account take two versions of the other's file, one
/// after the other: the later is the file on both, with no conflict. Sabotage:
/// stamp each with this device's own version.
#[test]
fn red_team_two_machines_that_take_one_after_the_other_make_no_conflict() {
    let (one, two) = (machine(1), machine(2));
    let first = VersionVector::new().advanced(other(1), 3);
    let second = first.advanced(other(1), 7);
    for (machine, version, content) in [(&one, &first, "a"), (&two, &second, "b")] {
        let folders = folders(
            &machine.store,
            &machine.vault,
            &[(ANY, "photos".to_owned())],
        )
        .expect("read");
        let theirs = Machine::theirs(content, version.clone());
        assert!(machine.take(&folders, &theirs, content).expect("take"));
    }
    for (from, to) in [(&one, &two), (&two, &one)] {
        let segment = from.store.flush_segment().expect("flush").expect("one");
        to.vault.put_segment(&segment).expect("put");
    }
    for machine in [&one, &two] {
        assert_eq!(machine.told("x"), "ba", "the later version is not the file");
        let listed = crate::catalogue::catalogue(&machine.store, &machine.vault).expect("list");
        assert_eq!(listed.files.len(), 1, "a conflict nobody made");
    }
}

/// THE ATTACK: the other account says it has seen what this machine will only
/// write later. Believed, this machine's next edit is older than what is there
/// and no other machine ever takes it. Sabotage: keep their version whole.
#[test]
fn red_team_a_version_that_claims_what_this_account_never_wrote_hides_no_edit() {
    let here = machine(1);
    let me = here.store.device_id();
    let lie = VersionVector::new()
        .advanced(other(1), 3)
        .advanced(me, 1_000_000);
    let folders = folders(&here.store, &here.vault, &[(ANY, "photos".to_owned())]).expect("read");
    let theirs = Machine::theirs("a", lie);
    assert!(here.take(&folders, &theirs, "a").expect("take"));
    let taken = here.store.stat("photos/x").expect("stat").expect("here");
    here.write("photos/x", "b");
    let edited = here.store.stat("photos/x").expect("stat").expect("here");
    assert_eq!(
        edited.version.compare(&taken.version),
        crate::version::CausalOrder::After,
        "an edit made here is as old as what it replaced"
    );
}

/// What came is not what was said, or the file changed here meanwhile: nothing
/// is written, and nothing is left on the disk. Sabotage: write, then look.
#[test]
fn red_team_only_the_content_said_is_written_and_never_over_a_newer_edit() {
    let here = machine(1);
    here.write("photos/x", "a");
    let folders = folders(&here.store, &here.vault, &[(ANY, "photos".to_owned())]).expect("read");
    let theirs = Machine::theirs("b", VersionVector::new().advanced(other(1), 3));
    let blobs = || {
        here.store
            .verify_integrity(false)
            .expect("verify")
            .orphan_blobs
            .len()
    };
    let before = blobs();
    assert!(here.take(&folders, &theirs, "c").is_err());
    assert!(here.take(&folders, &theirs, "bb").is_err());
    assert_eq!(blobs(), before, "what was refused stays on the disk");
    assert_eq!(here.told("x"), "a");
    here.write("photos/x", "d");
    assert!(!here.take(&folders, &theirs, "b").expect("take"));
    assert_eq!(here.told("x"), "da", "an edit made meanwhile was replaced");
}

/// The file here is kept beside, whether its content is here or not, once.
#[test]
fn what_was_here_is_kept_beside_once() {
    let here = machine(1);
    here.write("photos/x", "a");
    let read = || folders(&here.store, &here.vault, &[(ANY, "photos".to_owned())]).expect("read");
    for _ in 0..2 {
        read()
            .keep_beside(&here.store, "photos/x", "photos/x.copy")
            .expect("copy");
        assert_eq!(here.told("x.copy"), "a");
    }
    here.store.flush_segment().expect("flush");
    let lists = machine(2);
    for segment in here.store.segments().expect("segments") {
        lists.vault.put_segment(&segment).expect("put");
    }
    folders(&lists.store, &lists.vault, &[(ANY, "photos".to_owned())])
        .expect("read")
        .keep_beside(&lists.store, "photos/x", "photos/x.other")
        .expect("copy");
    assert_eq!(lists.told("x.other"), "a");
}
