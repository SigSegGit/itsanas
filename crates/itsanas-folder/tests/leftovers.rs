//! The plain copies of the conflict copies an older version left in no log.

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::{Folder, Held};
use itsanas_store::{ChunkerConfig, Store, Vault, conflict, trash};

/// As many as the account they were found in had.
const COPIES: usize = 788;

fn store(at: &std::path::Path, seed: u8) -> Store {
    Store::open_for_testing(
        at,
        UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
        ChunkerConfig::default(),
    )
    .expect("store")
}

/// 788 copies leave the synced folder at once, and nothing reads it as a
/// person deleting: nothing is held, in a trash or in the log, and every file
/// stays. One the person edited meanwhile is theirs and stays; one they had
/// deleted goes without a question. Sabotage: put what leaves in the log as a
/// delete; or let the plain copies stay.
#[test]
fn red_team_hundreds_of_leftover_copies_leave_the_folder_without_a_delete() {
    let dir = tempfile::tempdir().expect("temp dir");
    let here = store(&dir.path().join("here"), 1);
    let there = store(&dir.path().join("there"), 2);
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    let folder = Folder::open(dir.path().join("folder")).expect("folder");
    let mut copies = Vec::new();
    for file in 0..COPIES {
        let path = format!("photos/{file}.jpg");
        let text = format!("photo {file}");
        let mine = here.write_file(&path, text.as_bytes()).expect("write");
        let theirs = there.write_file(&path, text.as_bytes()).expect("write");
        let (wins, loses) = if conflict::wins_original_path(mine.authorship(), theirs.authorship())
        {
            (mine, theirs)
        } else {
            (theirs, mine)
        };
        let (author, sequence) = loses.authorship();
        let copy = conflict::sibling_path(&path, author, sequence);
        for (at, entry) in [(&path, &wins), (&copy, &loses)] {
            let seen = here.version_at(at).expect("version");
            here.adopt(&[(at, &seen, entry)]).expect("adopt");
        }
        copies.push(copy);
    }
    there.flush_segment().expect("flush");
    for segment in there.segments().expect("segments") {
        vault.put_segment(&segment).expect("put");
    }
    let first = folder.reconcile(&here, false).expect("pass");
    assert_eq!(first.exported.len(), 2 * COPIES);
    std::fs::write(folder.root().join(&copies[0]), "edited by hand").expect("edit");
    std::fs::remove_file(folder.root().join(&copies[1])).expect("deleted by hand");
    let log = here.segments().expect("log").len();

    let done = itsanas_store::settle_leftovers(&here, &vault, itsanas_store::now_unix());
    assert_eq!(done.expect("settled").let_go, COPIES);
    let pass = folder.reconcile(&here, false).expect("pass");
    assert_eq!(pass.let_go.len(), COPIES - 2);
    assert!(pass.removed_from_store.is_empty() && pass.deleted_from_disk.is_empty());
    assert_eq!((pass.held_deletions, Held::read(here.root())), (0, None));
    assert_eq!(pass.imported, [copies[0].clone()]);
    assert_eq!(trash::list(here.root()).len(), 0);
    assert_eq!(
        here.segments().expect("log").len(),
        log + 1,
        "the edit alone"
    );
    assert_eq!(here.tombstone(&copies[2]).expect("trace"), None);

    let on_disk = itsanas_folder::scan::scan(folder.root()).expect("scan");
    assert_eq!(on_disk.len(), COPIES + 1);
    let last = folder.reconcile(&here, false).expect("pass");
    assert!(!last.changed_anything(), "{}", last.summary());
    assert_eq!(here.entries().expect("files").len(), COPIES + 1);
}
