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

/// Two machines of an account and their vaults, `notes.txt` written by the
/// first.
struct Pair {
    dir: tempfile::TempDir,
    master: MasterSecret,
}

impl Pair {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("temp dir"),
            master: MasterSecret::generate().expect("master secret"),
        }
    }

    fn machine(&self, name: &str) -> (itsanas_store::Store, itsanas_store::Vault) {
        let vault = self.dir.path().join(format!("{name}-vault"));
        (
            store_for(&self.master, &self.dir.path().join(name)),
            itsanas_store::Vault::open(vault).expect("vault"),
        )
    }
}

fn tell(from: &itsanas_store::Store, to: &itsanas_store::Vault) {
    from.flush_segment().expect("seal");
    for segment in from.segments().expect("segments") {
        to.put_segment(&segment).expect("put");
    }
}

/// A file deleted on a machine that lists it without holding it is deleted at
/// the version listed: an edit made on another machine meanwhile is a newer
/// file, and takes it out of the trash. The trash held no version for it, so
/// the edit was hidden everywhere and deleted with it thirty days later.
/// Sabotage: put it in the trash as a file held here is.
#[test]
fn red_team_an_edit_outlives_a_delete_made_where_the_file_was_only_listed() {
    let pair = Pair::new();
    let (writer, heard) = pair.machine("writer");
    let (phone, listed) = pair.machine("phone");
    writer.write_file("notes.txt", b"first").expect("write");
    tell(&writer, &listed);

    let became = trash::delete(&phone, &listed, "notes.txt", 1_000).expect("delete");
    assert_eq!(became, Deleted::Trashed);
    writer
        .write_file("notes.txt", b"edited since")
        .expect("edit");
    tell(&phone, &heard);

    let back = itsanas_store::deletion::untrash_edited(&writer, &heard).expect("untrash");
    assert_eq!(back, ["notes.txt"], "the edit waits to be deleted unseen");
}

/// A machine that holds an older version of a file than the one deleted knows
/// of the delete all the same, and leaves the file in the trash. It took its
/// own old version for an edit made since, and the file came back everywhere.
/// So did one restored from nothing, with only the start of a log so far.
/// Found by the ageing test. Sabotages: compare with the version held here; ask
/// for no trace of the version deleted.
#[test]
fn red_team_a_machine_behind_on_a_file_leaves_it_in_the_trash() {
    let pair = Pair::new();
    let (writer, _) = pair.machine("writer");
    let (late, heard) = pair.machine("late");
    let first = writer.write_file("notes.txt", b"first").expect("write");
    writer.flush_segment().expect("seal");
    for chunk in &first.chunks {
        let sealed = writer.blobs().get(chunk).expect("read").expect("held");
        late.accept_chunk(chunk, &sealed).expect("take");
    }
    let nothing = itsanas_store::VersionVector::new();
    let kept = late.adopt(&[("notes.txt", &nothing, &first)]);
    assert!(kept.expect("adopt"));
    writer.write_file("notes.txt", b"the second").expect("edit");
    let own = itsanas_store::Vault::open(pair.dir.path().join("own")).expect("vault");
    trash::delete(&writer, &own, "notes.txt", 1_000).expect("delete");
    tell(&writer, &heard);

    let back = itsanas_store::deletion::untrash_edited(&late, &heard).expect("untrash");
    assert_eq!(back, Vec::<String>::new(), "a deleted file came back");

    // The start of the writer's log, and a word of the delete from another.
    let (new, read) = pair.machine("new");
    let (other, known) = pair.machine("other");
    let log = writer.segments().expect("segments");
    other.write_file("else.txt", b"else").expect("write");
    for segment in &log {
        known.put_segment(segment).expect("put");
    }
    trash::delete(&other, &known, "notes.txt", 1_000).expect("delete");
    tell(&other, &read);
    read.put_segment(&log[0]).expect("put");
    let back = itsanas_store::deletion::untrash_edited(&new, &read).expect("untrash");
    assert_eq!(back, Vec::<String>::new(), "a deleted file came back");
}
