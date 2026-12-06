//! Deletes made many at once: one segment for all of them.

use itsanas_crypto::MasterSecret;
use itsanas_store::trash::{self, Deleted};

use crate::store_for;

/// Three hundred files deleted together write one segment, and the listing
/// stays complete.
///
/// Found on a phone: each deleted file rebuilt the catalogue twice and sealed
/// its own segment, so a few hundred deletes pushed this device's chain past
/// the 256 segments a listing walks, and every listing after came out short.
#[test]
fn red_team_a_mass_delete_writes_one_segment_and_keeps_the_listing_complete() {
    let dir = tempfile::tempdir().expect("temp dir");
    let master = MasterSecret::generate().expect("master secret");
    let store = store_for(&master, dir.path());
    let vault = itsanas_store::Vault::open(dir.path().join("vault")).expect("vault");
    let paths: Vec<String> = (0..300).map(|n| format!("photos/{n:03}.jpg")).collect();
    for path in &paths {
        store.write_file(path, path.as_bytes()).expect("write");
    }
    store.flush_segment().expect("seal");
    let before = store.segments().expect("segments").len();

    let became = trash::delete_many(&store, &vault, &paths, 1_000).expect("delete");

    assert!(
        became.iter().all(|became| *became == Deleted::Trashed),
        "a file of the batch was not put in the trash"
    );
    assert_eq!(
        store.segments().expect("segments").len(),
        before + 1,
        "each delete sealed its own segment: a few hundred push the chain past what a listing walks"
    );
    assert!(
        itsanas_store::catalogue(&store, &vault)
            .expect("catalogue")
            .complete,
        "after a mass delete the listing says it is incomplete"
    );
    assert_eq!(
        itsanas_store::deletion::shared(&store, &vault)
            .expect("shared")
            .len(),
        300,
        "not every deleted file is in the account's trash"
    );
}
