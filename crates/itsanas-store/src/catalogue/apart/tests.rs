use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

use super::*;
use crate::now_unix;

fn machine() -> (tempfile::TempDir, Store, Vault) {
    machine_of(1)
}

fn machine_of(seed: u8) -> (tempfile::TempDir, Store, Vault) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xE5; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
        crate::ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    (dir, store, vault)
}

fn went(store: &Store, path: &str) {
    let entry = store.stat(path).expect("read").expect("there");
    assert!(private::went(store, path, &entry).expect("went"));
}

fn live(store: &Store) -> Vec<ChunkId> {
    store.live_chunks_page(None, 1_000).expect("page").0
}

/// The account's key opens every version a file had before it was private:
/// none is offered, copied, backed up or served from then on, and what other
/// files share stays. Sabotage: leave them in the live set; go by the last
/// version alone; or not ask what else names them.
#[test]
fn red_team_nothing_a_file_was_before_it_went_private_is_given_to_anybody() {
    let (_dir, store, vault) = machine();
    let draft = store.write_file("a.txt", b"draft").expect("write");
    let last = store.write_file("a.txt", b"final").expect("write");
    let twin = store.write_file("twin.txt", b"shared").expect("write");
    store.write_file("b.txt", b"shared").expect("write");
    let summary = store.chunk_summary().expect("summary");
    went(&store, "a.txt");
    went(&store, "b.txt");
    let contents = keep_apart(&store, &vault, 50).expect("apart");
    assert_eq!(contents.len(), 3, "the pictures of each version go");
    for chunk in draft.chunks.iter().chain(&last.chunks) {
        assert!(store.is_apart(chunk).expect("read"));
        assert!(!live(&store).contains(chunk), "still offered");
    }
    assert!(!store.is_apart(&twin.chunks[0]).expect("read"));
    assert!(live(&store).contains(&twin.chunks[0]));
    assert_ne!(store.chunk_summary().expect("summary"), summary);
    assert!(store.verify_integrity(true).expect("verify").is_healthy());
    assert_eq!(keep_apart(&store, &vault, 51).expect("apart").len(), 0);
}

/// Set apart is not destroyed: a file that names a chunk again has it, and it
/// is live, whether it is made here or only listed. Sabotage: leave out
/// `no_more_apart`; or destroy at once.
#[test]
fn red_team_a_chunk_a_file_names_again_is_there_and_live() {
    let (_dir, store, vault) = machine();
    let was = store.write_file("a.txt", b"the same bytes").expect("write");
    went(&store, "a.txt");
    keep_apart(&store, &vault, 50).expect("apart");
    assert!(store.has_chunk(&was.chunks[0]), "destroyed on a log's word");
    store
        .write_file("again.txt", b"the same bytes")
        .expect("write");
    assert!(!store.is_apart(&was.chunks[0]).expect("read"));
    assert!(live(&store).contains(&was.chunks[0]));
    keep_apart(&store, &vault, 60).expect("apart");
    store.remove_file("again.txt").expect("removed");
    keep_apart(&store, &vault, 70).expect("apart");
    assert!(
        !store.is_apart(&was.chunks[0]).expect("read"),
        "deleted, not private"
    );
}

/// A file made anew at a name that went in, and deleted, is an ordinary delete.
/// Sabotage: take any delete of that path for the move.
#[test]
fn red_team_a_new_file_of_the_same_name_is_not_set_apart_when_it_is_deleted() {
    let (_dir, store, vault) = machine();
    store.write_file("a.txt", b"private").expect("write");
    went(&store, "a.txt");
    let new = store
        .write_file("a.txt", b"an ordinary one")
        .expect("write");
    store.remove_file("a.txt").expect("removed");
    keep_apart(&store, &vault, 50).expect("apart");
    assert!(!store.is_apart(&new.chunks[0]).expect("read"));
}

/// Destroyed when a person says so: not one byte of them is left in the packs,
/// and every other file reads. Sabotage: `destroy` without the rewrite; or that
/// destroys what is needed.
#[test]
fn red_team_what_is_destroyed_leaves_no_byte_on_the_disk() {
    let (dir, store, vault) = machine();
    let mut noise = blake3::Hasher::new();
    noise.update(b"private");
    let mut secret = vec![0; 90_000];
    noise.finalize_xof().fill(&mut secret);
    let was = store.write_file("a.bin", &secret).expect("write");
    store
        .write_file("kept.bin", &vec![7; 200_000])
        .expect("write");
    let sealed: Vec<Vec<u8>> = (was.chunks.iter())
        .map(|chunk| store.sound_chunk(chunk).expect("read").expect("there"))
        .collect();
    let on_disk = || {
        let mut files = vec![dir.path().join("store")];
        let mut whole = Vec::new();
        while let Some(at) = files.pop() {
            if at.is_dir() {
                files.extend(std::fs::read_dir(&at).unwrap().map(|it| it.unwrap().path()));
            } else if let Ok(bytes) = std::fs::read(&at) {
                whole.extend(bytes);
            }
        }
        sealed.iter().any(|one| {
            let start = &one[..64];
            whole.windows(64).any(|window| window == start)
        })
    };
    assert!(on_disk(), "fixture");
    went(&store, "a.bin");
    keep_apart(&store, &vault, 50).expect("apart");
    let needed = needed(&store, &vault).expect("needed");
    assert_eq!(store.destroy_apart(&vault, 49, &needed).expect("early"), 0);
    let all = was.chunks.iter().copied().collect();
    assert_eq!(store.destroy_apart(&vault, 50, &all).expect("needed"), 0);
    assert!(
        store
            .destroy_apart(&vault, now_unix(), &needed)
            .expect("done")
            > 0
    );
    assert!(!on_disk(), "its bytes are still there");
    assert_eq!(
        store.read_file("kept.bin").expect("read").as_deref(),
        Some(&*vec![7; 200_000])
    );
    assert!(store.verify_integrity(true).expect("verify").is_healthy());
}

/// THE LOSS: another machine wrote the same content again, under a name this
/// one has an older version of. Its log is here and the file is not taken yet:
/// what it is made of is not destroyed. Nor is anything, while a log is not
/// whole. Sabotages: leave out the versions not taken yet; destroy on part of
/// the logs.
#[test]
fn red_team_nothing_is_destroyed_that_a_version_not_taken_yet_is_made_of() {
    let (_one, store, vault) = machine();
    let (_two, other, _) = machine_of(2);
    let was = store.write_file("a.txt", b"the same bytes").expect("write");
    store.write_file("b.txt", b"older").expect("write");
    store.flush_segment().expect("flush");
    let mine = store.stat("b.txt").expect("read").expect("there");
    for chunk in &mine.chunks {
        let sealed = store.sound_chunk(chunk).expect("read").expect("there");
        other.accept_chunk(chunk, &sealed).expect("taken");
    }
    let none = other.version_at("b.txt").expect("version");
    assert!(other.adopt(&[("b.txt", &none, &mine)]).expect("adopt"));
    other
        .write_file("b.txt", b"the same bytes")
        .expect("written again");
    other.flush_segment().expect("flush");
    went(&store, "a.txt");
    keep_apart(&store, &vault, 50).expect("apart");
    assert!(store.is_apart(&was.chunks[0]).expect("read"), "fixture");

    for segment in other.segments().expect("segments") {
        vault.put_segment(&segment).expect("put");
    }
    let now = now_unix();
    assert_eq!(destroy(&store, &vault, now, now).expect("whole"), 0);
    assert!(store.has_chunk(&was.chunks[0]), "destroyed, and b.txt lost");

    // A log that does not open: a stranger's stops nothing, a machine's of the
    // account everything.
    let sibling = DeviceKeys::from_seed(&SecretBytes::new([3; 32]));
    let other_root = UserKeys::derive(&MasterSecret::from_bytes([0x5B; 32]));
    let entry = crate::LogEntry {
        sequence: 1,
        recorded_unix: 0,
        operation: Operation::Remove {
            path: "c.txt".to_owned(),
            version: VersionVector::default(),
        },
    };
    let root = other_root.oplog_root();
    let forged = crate::SegmentEnvelope::create(root, store.owner(), &sibling, None, vec![entry]);
    vault.put_segment(&forged.expect("segment")).expect("kept");
    store.admit_member(&other.device_id(), false).expect("ours");
    assert_eq!(destroy(&store, &vault, now, now).expect("a stranger's"), 0);
    store
        .admit_member(&sibling.device_id(), false)
        .expect("ours");
    let refused = destroy(&store, &vault, now, now);
    assert!(
        matches!(refused, Err(StoreError::LogsNotWhole)),
        "{refused:?}"
    );
}

/// What a file only listed here is made of is not set apart for a moment and
/// taken back: a crash between the two would leave its copies uncounted, and a
/// host be told to let go of them. Sabotage: set apart what is needed too.
#[test]
fn what_a_listed_file_is_made_of_is_never_set_apart_even_for_a_moment() {
    let (_one, store, vault) = machine();
    let (_two, other, _) = machine_of(2);
    let was = store.write_file("a.txt", b"the same bytes").expect("write");
    other.write_file("b.txt", b"the same bytes").expect("write");
    other.flush_segment().expect("flush");
    for segment in other.segments().expect("segments") {
        vault.put_segment(&segment).expect("put");
    }
    went(&store, "a.txt");
    keep_apart(&store, &vault, 50).expect("apart");
    assert_eq!(store.times_set_apart(), 0);
    assert!(!store.is_apart(&was.chunks[0]).expect("read"));
}
