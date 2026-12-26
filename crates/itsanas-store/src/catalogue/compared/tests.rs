use super::*;
use crate::{FileEntry, VersionVector};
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
        UserKeys::derive(&MasterSecret::from_bytes([0xE6; 32])),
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
    fn said(&self) -> Option<Said> {
        said(&self.store, &self.vault).expect("said")
    }

    /// Seal what was written and hand it to `other`, which only lists it.
    fn tell(&self, other: &Self) {
        if let Some(segment) = self.store.flush_segment().expect("flush") {
            other.vault.put_segment(&segment).expect("put");
        }
    }

    /// Have the index show `path` as `entry`, whatever the logs say.
    fn show(&self, path: &str, entry: &FileEntry) {
        let nothing = VersionVector::new();
        let bare = FileEntry {
            chunks: Vec::new(),
            ..entry.clone()
        };
        assert!(self.store.adopt(&[(path, &nothing, &bare)]).expect("adopt"));
    }
}

fn differing(one: &Said, other: &Said) -> Vec<String> {
    let groups = one.groups().into_iter().zip(other.groups()).enumerate();
    groups
        .filter(|(_, (mine, theirs))| mine != theirs)
        .flat_map(|(group, _)| one.other_than(group, &other.of_group(group, usize::MAX), false))
        .collect()
}

/// Two machines that heard the same say the same, whether the content came or
/// not, whether a delete was applied or waits; and nothing is compared while
/// one knows more than the other. Sabotages: the end of this machine's own log
/// left out; what waits for its content told as the index has it.
#[test]
fn red_team_two_machines_with_the_same_logs_say_the_same() {
    let (here, there) = (machine(1), machine(2));
    let first = here.store.write_file("a.txt", b"a").expect("write");
    assert_eq!(here.said(), None, "not sealed: nobody else can know of it");
    here.tell(&there);
    assert_ne!(
        here.said().expect("said").logs,
        machine(3).said().expect("said").logs
    );
    assert_eq!(here.said(), there.said());

    there.store.write_file("b.txt", b"b").expect("write");
    there.tell(&here);
    assert_eq!(here.said(), there.said());

    // There the first content came; then it is edited here, and deleted.
    there.show("a.txt", &first);
    assert_eq!(here.said(), there.said());
    here.store.write_file("a.txt", b"longer").expect("write");
    here.tell(&there);
    let (one, other) = (here.said().expect("one"), there.said().expect("other"));
    assert_eq!((one.logs, one.groups()), (other.logs, other.groups()));
    here.store.remove_file("a.txt").expect("remove");
    here.tell(&there);
    let (one, other) = (here.said().expect("one"), there.said().expect("other"));
    assert_eq!((one.logs, one.groups()), (other.logs, other.groups()));
    assert_eq!(differing(&one, &other), Vec::<String>::new());
}

/// A file one machine shows otherwise than the logs both have is found, named,
/// and laid to that machine: another content, or a file no log names.
/// Sabotages: the index left out of what a machine says; a file no log names
/// left out.
#[test]
fn red_team_a_machine_that_shows_something_else_than_its_logs_is_found() {
    let (here, there) = (machine(1), machine(2));
    let mut entry = here.store.write_file("a.txt", b"a").expect("write");
    here.store.write_file("b.txt", b"b").expect("write");
    here.tell(&there);
    entry.content_hash = [9; 32];
    there.show("a.txt", &entry);
    there.show("c.txt", &entry);
    let (one, other) = (here.said().expect("one"), there.said().expect("other"));
    assert_eq!(one.logs, other.logs);
    let mut named = differing(&one, &other);
    named.sort_unstable();
    assert_eq!(named, ["a.txt", "c.txt"]);
    for path in named {
        assert!(other.is_aside(&path) && !one.is_aside(&path), "{path}");
    }
}

/// A group longer than an answer holds is compared up to where the answer
/// stops, and what comes after is no difference. Sabotage: take the rest for
/// files the other lacks.
#[test]
fn red_team_a_group_cut_short_names_no_file_it_did_not_reach() {
    let mut said = Said {
        logs: [0; 32],
        words: BTreeMap::new(),
        aside: Vec::new(),
    };
    let paths: Vec<String> = (0..4000).map(|n| format!("{n:04}")).collect();
    for path in paths.iter().filter(|path| group_of(path) == 7) {
        said.say(path, None, Some([1; 32]));
    }
    let mut theirs = said.of_group(7, 5);
    assert_eq!(theirs.len(), 5);
    assert_eq!(said.other_than(7, &theirs, true), Vec::<String>::new());
    assert!(said.other_than(7, &theirs, false).len() > 5);
    let gone = theirs.remove(2).0;
    assert_eq!(said.other_than(7, &theirs, true), [gone]);
}
