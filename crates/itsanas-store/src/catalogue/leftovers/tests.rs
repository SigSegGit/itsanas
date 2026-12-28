use super::*;
use crate::{Known, catalogue::compared, conflict::wins_original_path, now_unix};
use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

struct Machine {
    store: Store,
    vault: Vault,
    _dir: tempfile::TempDir,
}

fn machine(seed: u8) -> Machine {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xE8; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
        crate::ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Machine {
        store,
        vault,
        _dir: dir,
    }
}

impl Machine {
    /// Seal what was written and hand every segment and chunk to `others`.
    fn tell(&self, others: &[&Self]) {
        self.store.flush_segment().expect("flush");
        for other in others {
            let heads = other.vault.heads_for(self.store.owner()).expect("heads");
            let me = self.store.device_id();
            let had = heads.iter().find(|(device, _, _)| *device == me);
            let had = had.map_or(0, |(_, _, length)| usize::try_from(*length).expect("few"));
            for segment in &self.store.segments().expect("segments")[had..] {
                other.vault.put_segment(segment).expect("put");
            }
            for chunk in self.store.blobs().addresses().expect("chunks") {
                let sealed = self.store.blobs().get(&chunk).expect("read");
                let sealed = sealed.expect("there");
                let taken = other.store.accept_chunk(&chunk, &sealed);
                taken.expect("chunk");
            }
        }
    }

    fn put(&self, path: &str, entry: &FileEntry) {
        let seen = self.store.version_at(path).expect("version");
        let put = self.store.adopt(&[(path, &seen, entry)]).expect("adopt");
        assert!(put, "{path}");
    }

    /// What a version before 0.1.34 made of `one` and `other`, two versions of
    /// `path` made apart: one at the path, the other in a copy, alike or not,
    /// and not a word of it anywhere. Answers the copy.
    fn set_aside_as_before(&self, path: &str, one: &FileEntry, other: &FileEntry) -> String {
        let (wins, loses) = if wins_original_path(one.authorship(), other.authorship()) {
            (one, other)
        } else {
            (other, one)
        };
        let (author, sequence) = loses.authorship();
        let copy = sibling_path(path, author, sequence);
        self.put(&copy, loses);
        if self.store.stat(path).expect("stat").as_ref() != Some(wins) {
            self.put(path, wins);
        }
        self.store
            .forget_set_aside_for_testing(path)
            .expect("forgotten");
        copy
    }

    fn settle(&self) -> Leftovers {
        settle_leftovers(&self.store, &self.vault, now_unix()).expect("settled")
    }

    fn files(&self) -> Vec<String> {
        let listed = crate::catalogue(&self.store, &self.vault).expect("listing");
        let path = |known: Known| known.path;
        listed.files.into_iter().map(path).collect()
    }

    fn says(&self) -> compared::Said {
        let said = compared::said(&self.store, &self.vault).expect("said");
        said.expect("all of it sealed")
    }
}

/// Two machines that wrote `path` apart, each what it is given, and a third
/// that lists; the two as an old version left them. Answers the copy.
fn left_behind(machines: [&Machine; 3], path: &str, what: [&[u8]; 2]) -> String {
    let [one, two, lists] = machines;
    let here = one.store.write_file(path, what[0]).expect("write");
    let there = two.store.write_file(path, what[1]).expect("write");
    one.tell(&[two, lists]);
    two.tell(&[one, lists]);
    let copy = one.set_aside_as_before(path, &here, &there);
    assert_eq!(two.set_aside_as_before(path, &here, &there), copy);
    copy
}

fn all_say_the_same(machines: [&Machine; 3]) {
    let [first, others @ ..] = machines.map(Machine::says);
    for other in others {
        assert_eq!(first.logs, other.logs);
        assert_eq!(first.groups(), other.groups());
    }
}

/// Field report 2026-12-27: 788 copies in the index of two machines, alike
/// their files, that no log named and no third machine had: they were found to
/// differ every day. Each lets go of its own, in one go, with nothing in its
/// log, and the three say the same. Sabotage: look for none.
#[test]
fn red_team_copies_no_log_names_are_let_go_of_when_their_file_holds_the_same() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    for file in 0..12 {
        let what = format!("photo {file}");
        let what = [what.as_bytes(); 2];
        left_behind([&one, &two, &lists], &format!("photos/{file}.jpg"), what);
    }
    assert_eq!(one.files().len(), 24);
    assert_ne!(one.says().groups(), lists.says().groups());

    for machine in [&one, &two] {
        let segments = machine.store.segments().expect("log").len();
        assert_eq!(
            machine.settle(),
            Leftovers {
                let_go: 12,
                named: 0
            }
        );
        assert_eq!(machine.files().len(), 12);
        machine.store.flush_segment().expect("flush");
        assert_eq!(machine.store.segments().expect("log").len(), segments);
        let kept = machine.store.read_file("photos/3.jpg").expect("read");
        assert_eq!(kept.as_deref(), Some(b"photo 3".as_slice()));
        assert_eq!(machine.settle(), Leftovers::default());
    }
    all_say_the_same([&one, &two, &lists]);
}

/// What a copy holds and nothing else does is never let go of: it becomes a
/// file of every machine, both machines that had it doing so at once, and
/// stays one after the next look. So is the copy of a file edited since over
/// the other version, or deleted, or in the trash. Sabotage: let go of all.
#[test]
fn red_team_a_copy_whose_content_is_nowhere_else_becomes_a_file_of_every_machine() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    let all = [&one, &two, &lists];
    let apart: [&[u8]; 2] = [b"written here", b"written there"];
    let mut copies = vec![left_behind(all, "deleted.txt", apart)];
    copies.push(left_behind(all, "edited.txt", apart));
    // An old version's edit and delete, by the machine whose version lost: over
    // the other's alone, and yet after its own.
    let last = if one.store.device_id() < two.store.device_id() {
        &one
    } else {
        &two
    };
    last.store.write_file("edited.txt", b"later").expect("edit");
    assert!(last.store.remove_file("deleted.txt").expect("delete"));
    copies.push(left_behind(all, "trashed.txt", [b"the same"; 2]));
    let now = now_unix();
    crate::deletion::trash_shared(&one.store, "trashed.txt", now, 30).expect("trash");
    one.tell(&[&two, &lists]);
    two.tell(&[&one, &lists]);
    let later = last.store.stat("edited.txt").expect("stat").expect("there");
    for machine in [&one, &two] {
        if machine.store.stat("edited.txt").expect("stat").as_ref() != Some(&later) {
            machine.put("edited.txt", &later);
        }
        for copy in &copies {
            assert!(machine.store.stat(copy).expect("stat").is_some(), "{copy}");
        }
    }

    let held: Vec<_> = copies
        .iter()
        .map(|copy| one.store.read_file(copy).expect("read"))
        .collect();
    for machine in [&one, &two] {
        assert_eq!(
            machine.settle(),
            Leftovers {
                let_go: 0,
                named: 3
            },
            "{copies:?}, now {:?}",
            machine.files()
        );
    }
    one.tell(&[&two, &lists]);
    two.tell(&[&one, &lists]);
    for (copy, held) in copies.iter().zip(&held) {
        assert!(held.is_some());
        for machine in [&one, &two] {
            assert_eq!(&machine.store.read_file(copy).expect("read"), held);
        }
        assert!(
            lists.files().contains(copy),
            "{copy} is listed nowhere else"
        );
        // Both wrote the same version of it, not one each.
        let written = crate::versions(&lists.store, &lists.vault, copy);
        assert_eq!(written.expect("versions").len(), 1, "{copy}");
    }
    let tomorrow = now + 2 * 24 * 3600;
    for machine in all {
        let again = settle_leftovers(&machine.store, &machine.vault, tomorrow);
        assert_eq!(again.expect("again"), Leftovers::default());
    }
}

/// The copy of a version that its file came after goes, when nothing else was
/// ever written there apart from it: two alike, then an edit. Sabotage: keep
/// every copy whose file does not hold the same.
#[test]
fn red_team_the_copy_of_an_earlier_version_goes_with_the_edit_of_its_file() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    let all = [&one, &two, &lists];
    let copy = left_behind(all, "notes.txt", [b"alike"; 2]);
    // Each edits in turn, so that the last has seen both.
    let loser = if one.store.device_id() > two.store.device_id() {
        (&two, &one)
    } else {
        (&one, &two)
    };
    for (writes, hears, what) in [
        (loser.0, loser.1, b"second".as_slice()),
        (loser.1, loser.0, b"third"),
    ] {
        let entry = writes.store.write_file("notes.txt", what).expect("edit");
        writes.tell(&[hears, &lists]);
        hears.put("notes.txt", &entry);
    }
    for machine in [&one, &two] {
        assert!(machine.store.stat(&copy).expect("stat").is_some());
        assert_eq!(
            machine.settle(),
            Leftovers {
                let_go: 1,
                named: 0
            }
        );
        let kept = machine.store.read_file("notes.txt").expect("read");
        assert_eq!(kept.as_deref(), Some(b"third".as_slice()));
    }
    all_say_the_same(all);
}

/// While a log is not all here, which may name them, no copy is touched; it is
/// looked at again within the hour. Sabotage: judge by the logs there are.
#[test]
fn red_team_no_copy_is_judged_by_a_log_cut_short() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    let copy = left_behind([&one, &two, &lists], "a.txt", [b"alike"; 2]);
    let other = two.store.device_id();
    one.store.note_known_head(&other, 9).expect("signed");
    assert_eq!(one.settle(), Leftovers::default());
    assert!(one.store.stat(&copy).expect("stat").is_some());
    for file in 0..8 {
        two.store
            .write_file(&format!("{file}.txt"), b"more")
            .expect("write");
        two.tell(&[&one]);
    }
    let soon = settle_leftovers(&one.store, &one.vault, now_unix() + 3600);
    assert_eq!(
        soon.expect("settled"),
        Leftovers {
            let_go: 1,
            named: 0
        }
    );
}

/// A machine with a limit that has the copy and not its file keeps the content
/// under the file's name: it may be the last to hold it. Sabotage: let go of
/// the copy on the word of the logs.
#[test]
fn red_team_a_machine_that_holds_the_copy_alone_keeps_the_content() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    let copy = left_behind([&one, &two, &lists], "a.txt", [b"alike"; 2]);
    let chunks = one
        .store
        .stat("a.txt")
        .expect("stat")
        .expect("there")
        .chunks;
    for seed in [2, 3] {
        let holder = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        one.store.record_holders(&chunks, &holder).expect("held");
    }
    let gone = one.store.release("a.txt", now_unix()).expect("release");
    assert!(matches!(gone, crate::Release::Gone(_)), "{gone:?}");
    assert_eq!(one.settle().let_go, 1);
    assert_eq!(one.store.stat(&copy).expect("stat"), None);
    let kept = one.store.read_file("a.txt").expect("read");
    assert_eq!(kept.as_deref(), Some(b"alike".as_slice()));
}

/// More copies than are settled at once, whose content is not on this machine:
/// the one after them is settled all the same. Sabotage: count them.
#[test]
fn red_team_copies_that_cannot_be_named_from_here_hold_up_no_other() {
    let (one, two, lists) = (machine(1), machine(2), machine(3));
    let apart = two.store.device_id();
    let own = one.store.write_file("a", b"here").expect("write");
    for sequence in 1..=AT_ONCE as u64 {
        // Written there, of a content no chunk of which is here.
        let hash = *blake3::hash(&sequence.to_le_bytes()).as_bytes();
        let entry = FileEntry {
            content_hash: hash,
            chunks: vec![itsanas_crypto::ChunkId::from_bytes(hash)],
            version: crate::VersionVector::default().advanced(apart, sequence),
            author: apart,
            ..own.clone()
        };
        one.put(&sibling_path("a", apart, sequence), &entry);
    }
    left_behind([&one, &two, &lists], "z.txt", [b"alike"; 2]);
    assert_eq!(
        one.settle(),
        Leftovers {
            let_go: 1,
            named: 0
        }
    );
}
