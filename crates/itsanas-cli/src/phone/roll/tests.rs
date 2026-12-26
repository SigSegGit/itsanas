use super::*;
use crate::phone::{purged_trash, trash_put};
use crate::testing::{PASSPHRASE, noise, serving};
use itsanas_policy::Scope;

/// The second of January 2026, at noon.
const NOON: u64 = 1_767_355_200;

struct Phone {
    dir: tempfile::TempDir,
    node: Node,
}

impl Phone {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), PASSPHRASE, "camille").expect("node");
        roll_set(&node, true).expect("on");
        Self { dir, node }
    }

    /// One photo of `files`, as the application copies it out.
    fn photo(&self, id: &str, modified: u64, files: &[(&str, &[u8])]) -> Value {
        let files: Vec<_> = files
            .iter()
            .enumerate()
            .map(|(at, (name, content))| {
                let source = self
                    .dir
                    .path()
                    .join(format!("copy {id} {at}").replace('/', "_"));
                std::fs::write(&source, content).expect("copy");
                json!({ "name": name, "source": source.to_str() })
            })
            .collect();
        json!({ "id": id, "modified": modified, "created": NOON, "clock": NOON, "files": files })
    }

    fn import(&self, id: &str, modified: u64, files: &[(&str, &[u8])]) -> Value {
        let batch = json!([self.photo(id, modified, files)]);
        answer(roll_import(&self.node, &batch.to_string()))
    }

    fn wanted(&self, photos: &Value) -> Vec<String> {
        let asked = json!({ "photos": photos }).to_string();
        let answer = answer(roll_wanted(&self.node, &asked));
        serde_json::from_value(answer["wanted"].clone()).expect("ids")
    }

    fn paths(&self) -> Vec<String> {
        let files = shown(&self.node).expect("files").0;
        files.into_iter().map(|file| file.path).collect()
    }

    fn content(&self, path: &str) -> Vec<u8> {
        self.node
            .store
            .read_file(path)
            .expect("read")
            .expect("file")
    }
}

fn answer(answer: Answer) -> Value {
    serde_json::from_str(&answer.expect("answer")).expect("json")
}

/// Sabotage: no order, or a photo asked for again though it has not changed.
#[test]
fn the_last_photos_are_asked_for_first_the_films_last_and_nothing_twice() {
    let phone = Phone::new();
    let library = json!([
        ["film", 10, NOON + 9, 1],
        ["old/L0/001", 10, NOON, 0],
        ["new/L0/001", 10, NOON + 5, 0],
    ]);
    assert_eq!(phone.wanted(&library), ["new/L0/001", "old/L0/001", "film"]);
    phone.import("new/L0/001", 10, &[("IMG_0002.HEIC", b"two")]);
    assert_eq!(phone.wanted(&library), ["old/L0/001", "film"]);
    let changed = json!([["new/L0/001", 11, NOON, 0]]);
    assert_eq!(phone.wanted(&changed), ["new/L0/001"]);
    let state: Value = serde_json::from_str(&roll_state(&phone.node)).expect("state");
    assert_eq!((&state["total"], &state["sent"]), (&json!(1), &json!(0)));

    roll_set(&phone.node, false).expect("off");
    assert_eq!(phone.wanted(&library), Vec::<String>::new());
}

/// Sabotage: put it all in one folder, or drop the film of a Live Photo.
#[test]
fn a_photo_and_its_moving_part_go_to_their_month_with_the_day_they_were_taken() {
    let phone = Phone::new();
    let files: [(&str, &[u8]); 2] = [("IMG_0001.HEIC", b"still"), ("IMG_0001.MOV", b"moving")];
    let said = phone.import("a", 1, &files);
    assert_eq!(
        (&said["imported"], &said["refused"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(
        phone.paths(),
        [
            "Phone/iPhone/2026/01/IMG_0001.HEIC",
            "Phone/iPhone/2026/01/IMG_0001.MOV"
        ]
    );
    let entry = phone.node.store.stat("Phone/iPhone/2026/01/IMG_0001.HEIC");
    assert_eq!(entry.expect("stat").expect("file").modified_unix, NOON);
}

/// The counter of a camera goes back to one, and edits keep the name.
/// Sabotage: write at the name whatever has it; or give an edit a name of its
/// own each time.
#[test]
fn red_team_two_photos_of_one_name_are_both_kept_and_an_edit_is_a_version() {
    let phone = Phone::new();
    phone.import("a", 1, &[("IMG_0001.JPG", b"the first")]);
    phone.import("b", 1, &[("IMG_0001.JPG", b"another one")]);
    let (first, second) = (
        "Phone/iPhone/2026/01/IMG_0001.JPG",
        "Phone/iPhone/2026/01/IMG_0001 (2).JPG",
    );
    assert_eq!(phone.paths(), [second, first]);
    phone.import("b", 2, &[("IMG_0001.JPG", b"another one, brighter")]);
    assert_eq!(phone.paths(), [second, first]);
    assert_eq!(phone.content(first), b"the first");
    assert_eq!(phone.content(second), b"another one, brighter");
}

/// A photo the account had already, under another name: an edit of the phone's
/// does not write over it. Sabotage: take any recorded path for the photo's own.
#[test]
fn red_team_an_edit_on_the_phone_leaves_a_file_of_another_folder_alone() {
    let phone = Phone::new();
    let (node, there) = (&phone.node, "Pictures/holiday.jpg");
    node.store.write_file(there, b"the beach").expect("write");
    let said = phone.import("a", 1, &[("IMG_0001.JPG", b"the beach")]);
    assert_eq!(said["imported"], 1);
    assert_eq!(phone.paths(), [there], "one photo is there twice");
    phone.import("a", 2, &[("IMG_0001.JPG", b"the beach, cropped")]);
    assert_eq!(phone.content(there), b"the beach");
    assert_eq!(phone.paths().len(), 2);
}

/// An edited photo is duplicated, then edited again, and both go in one batch:
/// whichever comes first, each is recorded at a file that holds it. Sabotages:
/// the batch's own photos not counted among those a file belongs to; a content
/// still said to be where another was written over it.
#[test]
fn red_team_a_duplicate_and_the_photo_edited_since_are_two_files() {
    for duplicate_first in [true, false] {
        let phone = Phone::new();
        phone.import("b", 1, &[("IMG_0001.JPG", b"edited once")]);
        let mut batch = vec![
            phone.photo("a", 1, &[("IMG_0001.JPG", b"edited once")]),
            phone.photo("b", 2, &[("IMG_0001.JPG", b"edited twice")]),
        ];
        if !duplicate_first {
            batch.reverse();
        }
        let said = answer(roll_import(&phone.node, &json!(batch).to_string()));
        assert_eq!(said["imported"], 2);
        let record = record(&phone.node.home);
        for (id, content) in [("a", &b"edited once"[..]), ("b", b"edited twice")] {
            let path = &record[id].files[0].path;
            assert_eq!(phone.content(path), content, "{id}, {duplicate_first}");
        }
    }
}

/// A heart changes the date the system gives, and nothing of the photo.
/// Sabotage: do not compare with what was sent.
#[test]
fn red_team_a_photo_deleted_from_the_account_does_not_come_back_for_a_heart() {
    let phone = Phone::new();
    phone.import("a", 1, &[("IMG_0001.JPG", b"deleted")]);
    let path = phone.paths().remove(0);
    trash_put(&phone.node, &path, 30).expect("trash");
    phone.import("a", 2, &[("IMG_0001.JPG", b"deleted")]);
    assert_eq!(phone.paths(), Vec::<String>::new());
    assert!(
        purged_trash(&phone.node)
            .expect("trash")
            .contains_key(&path)
    );

    // Nor once the trash was emptied, when nothing is left to compare with.
    crate::phone::trash_delete(&phone.node, &path).expect("purge");
    phone.import("a", 3, &[("IMG_0001.JPG", b"deleted")]);
    assert_eq!(phone.paths(), Vec::<String>::new());
    assert_eq!(
        phone.wanted(&json!([["a", 3, NOON, 0]])),
        Vec::<String>::new()
    );
}

/// Sabotage: record a photo before its last file is in; or stop at the first
/// refusal.
#[test]
fn red_team_a_photo_whose_copy_cannot_be_read_is_asked_for_again_and_no_other_is() {
    let phone = Phone::new();
    let mut half = phone.photo(
        "half",
        1,
        &[("IMG_0001.HEIC", b"still"), ("IMG_0001.MOV", b"m")],
    );
    half["files"][1]["source"] = json!(phone.dir.path().join("nowhere").to_str());
    let whole = phone.photo("whole", 1, &[("IMG_0002.HEIC", b"whole")]);
    let said = answer(roll_import(&phone.node, &json!([half, whole]).to_string()));
    assert_eq!(
        (&said["imported"], &said["full"]),
        (&json!(1), &json!(false))
    );
    let why = said["refused"].as_str().expect("why");
    assert!(why.starts_with("IMG_0001.MOV: "), "{why}");
    let library = json!([["half", 1, NOON, 0], ["whole", 1, NOON, 0]]);
    assert_eq!(phone.wanted(&library), ["half"]);
}

/// Sabotage: read the line cut short, or write the next one after it.
#[test]
fn red_team_a_record_cut_short_costs_one_photo_sent_again_and_no_copy() {
    let phone = Phone::new();
    phone.import("a", 1, &[("IMG_0001.JPG", b"one")]);
    phone.import("b", 1, &[("IMG_0002.JPG", b"two")]);
    let record = phone.node.home.join(RECORD);
    let text = std::fs::read(&record).expect("record");
    std::fs::write(&record, &text[..text.len() - 4]).expect("cut");
    let library = json!([["a", 1, NOON, 0], ["b", 1, NOON, 0], ["c", 1, NOON, 0]]);
    assert_eq!(phone.wanted(&library), ["b", "c"]);
    phone.import("c", 1, &[("IMG_0003.JPG", b"three")]);
    phone.import("b", 1, &[("IMG_0002.JPG", b"two")]);
    assert_eq!(phone.wanted(&library), Vec::<String>::new());
    assert_eq!(phone.paths().len(), 3);
}

/// Names a person or another application gave. Sabotage: take them as they are.
#[test]
fn red_team_a_name_of_the_library_never_leaves_the_phone_s_own_folder() {
    let phone = Phone::new();
    phone.import("a", 1, &[("../../../Documents/taxes.pdf", b"not a photo")]);
    phone.import("b", 1, &[("a\tb\nc.jpg", b"line")]);
    for path in phone.paths() {
        assert!(path.starts_with("Phone/iPhone/2026/01/"), "{path}");
        assert_eq!(path.split('/').count(), 5, "{path}");
    }
    let library = json!([["a", 1, NOON, 0], ["b", 1, NOON, 0]]);
    assert_eq!(phone.wanted(&library), Vec::<String>::new());
}

/// Sabotage: offer what changed since it was sent, what is recent, what no
/// other machine proved, or what is no longer in the library.
#[test]
fn red_team_only_a_photo_sent_as_it_is_and_held_elsewhere_is_offered_to_leave_the_phone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (node, phrase) =
        Node::create(&dir.path().join("home"), PASSPHRASE, "camille").expect("node");
    let others = ["one", "two"].map(|name| {
        Node::restore(&dir.path().join(name), PASSPHRASE, "camille", &phrase.0).expect("restore")
    });
    roll_set(&node, true).expect("on");
    let phone = Phone { dir, node };
    phone.import(
        "a",
        1,
        &[
            ("IMG_0001.JPG", &noise(9_000)),
            ("IMG_0001.MOV", &noise(8_000)),
        ],
    );
    phone.import("gone", 1, &[("IMG_0002.JPG", &noise(7_000))]);
    let free = |before: u64, modified: u64| {
        let library = json!({ "photos": [["a", modified, NOON, 0], ["new", 1, NOON, 0]] });
        answer(roll_free(&phone.node, before, &library.to_string()))
    };
    let first = free(NOON + 1, 1);
    assert_eq!((&first["ready"], &first["waiting"]), (&json!(0), &json!(1)));
    assert_eq!(first["waitingBytes"], 17_000);

    // A round asks a machine to prove some of what it holds, not all of it.
    let kept = || phone.node.store.entries().expect("entries");
    for _ in 0..20 {
        for other in &others {
            serving(other, |at| {
                crate::daemon::sync_for_test(&phone.node, &at.to_string(), Scope::Everything);
            });
        }
        for (path, _) in kept() {
            let now = itsanas_store::now_unix();
            phone.node.store.release(&path, now).expect("release");
        }
        if kept().is_empty() {
            break;
        }
    }
    let then = free(NOON + 1, 1);
    assert_eq!((&then["ready"], &then["waiting"]), (&json!(1), &json!(0)));
    assert_eq!(then["photos"][0]["id"], "a");
    assert_eq!(
        then["photos"][0]["files"]["IMG_0001.MOV"],
        "Phone/iPhone/2026/01/IMG_0001.MOV"
    );
    assert_eq!(free(NOON, 1)["ready"], 0, "a recent photo is offered");
    assert_eq!(free(NOON + 1, 2)["ready"], 0, "an edited photo is offered");
    // Another machine wrote something else over it.
    let still = "Phone/iPhone/2026/01/IMG_0001.JPG";
    phone.node.store.write_file(still, b"other").expect("write");
    let now = free(NOON + 1, 1);
    assert_eq!((&now["ready"], &now["waiting"]), (&json!(0), &json!(0)));
}

/// Two phones of one account. Sabotage: name every one of them the same.
#[test]
fn red_team_a_second_iphone_has_a_folder_of_its_own() {
    let phone = Phone::new();
    let store = &phone.node.store;
    store
        .write_file("Phone/iPhone/2025/07/IMG_0009.JPG", b"of the other phone")
        .expect("write");
    phone.import("a", 1, &[("IMG_0001.JPG", b"mine")]);
    phone.import("b", 1, &[("IMG_0009.JPG", b"mine too")]);
    let mine = phone
        .paths()
        .into_iter()
        .filter(|path| !path.starts_with("Phone/iPhone/"));
    assert_eq!(mine.count(), 2);
}
