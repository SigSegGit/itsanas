//! What is left alone while a folder waits for a yes.

use itsanas_crypto::MasterSecret;
use itsanas_folder::{Folder, Held};
use itsanas_store::conflict::{sibling_path, wins_original_path};

use super::machine;

/// The files of a folder are deleted by hand, all at once, and only their
/// conflict copies, which an older version left in no log, are kept. While the
/// pass holds the deletes, the copies are what the person kept: not one goes.
/// Sabotage: settle them while files are held.
#[test]
fn red_team_no_leftover_copy_goes_while_the_deletes_of_its_file_wait_for_a_yes() {
    let master = MasterSecret::from_bytes([0xB4; 32]);
    let (here, there) = (machine(&master, 1), machine(&master, 2));
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = Folder::open(dir.path().join("folder")).expect("folder");
    let mut copies = Vec::new();
    for file in 0..60 {
        let path = format!("photos/{file}.jpg");
        let text = format!("photo {file}");
        let mine = here.store.write_file(&path, text.as_bytes());
        let theirs = there.store.write_file(&path, text.as_bytes());
        let (mine, theirs) = (mine.expect("write"), theirs.expect("write"));
        let (wins, loses) = if wins_original_path(mine.authorship(), theirs.authorship()) {
            (mine, theirs)
        } else {
            (theirs, mine)
        };
        let (author, sequence) = loses.authorship();
        let copy = sibling_path(&path, author, sequence);
        for (at, entry) in [(&path, &wins), (&copy, &loses)] {
            let seen = here.store.version_at(at).expect("version");
            here.store.adopt(&[(at, &seen, entry)]).expect("adopt");
        }
        copies.push((path, copy));
    }
    there.store.flush_segment().expect("flush");
    for segment in there.store.segments().expect("segments") {
        here.vault.put_segment(&segment).expect("put");
    }
    // Others go with them: more than half of the folder at once.
    let others: Vec<String> = (0..10).map(|at| format!("other/{at}")).collect();
    for path in &others {
        here.store.write_file(path, path.as_bytes()).expect("write");
    }
    folder.reconcile(&here.store, false).expect("pass");
    for path in copies.iter().map(|(path, _)| path).chain(&others) {
        std::fs::remove_file(folder.root().join(path)).expect("deleted by hand");
    }
    folder.reconcile(&here.store, false).expect("pass");
    assert!(Held::read(here.store.root()).is_some(), "nothing is held");

    crate::keeping::put_right(&here.store, &here.vault).expect("put right");
    folder.reconcile(&here.store, false).expect("pass");
    for (_, copy) in &copies {
        assert!(folder.root().join(copy).exists(), "{copy} went");
    }
}

/// A conflict copy an older version left in no log, freed here: others may hold
/// its content and can list none of it, so a round does not let go of it until
/// it is settled, freed or over the limit. Sabotage: let it go like any file.
#[test]
fn red_team_a_copy_no_log_names_is_not_let_go_of() {
    let master = MasterSecret::from_bytes([0xB5; 32]);
    let (here, there) = (machine(&master, 1), machine(&master, 2));
    let entry = there.store.write_file("a.jpg", b"theirs").expect("write");
    here.store.write_file("a.jpg", b"mine").expect("write");
    here.store.write_file("b.jpg", b"freed").expect("write");
    here.store.flush_segment().expect("flush");
    for segment in here.store.segments().expect("segments") {
        here.vault.put_segment(&segment).expect("put");
    }
    let (author, sequence) = entry.authorship();
    let copy = sibling_path("a.jpg", author, sequence);
    let seen = here.store.version_at(&copy).expect("version");
    here.store.adopt(&[(&copy, &seen, &entry)]).expect("adopt");
    let paths = [copy.as_str(), "b.jpg"];
    itsanas_store::freed::add_many(here.store.root(), paths).expect("freed");

    let all = itsanas_policy::keeping::Keeping::everything();
    let chosen = crate::keeping::choose_here(&here.store, &here.vault, &all).expect("chosen");
    assert_eq!(chosen.to_release, ["b.jpg"]);
}
