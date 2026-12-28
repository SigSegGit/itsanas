//! Albums as a phone makes and shows them ([`itsanas_store::albums`]), those
//! that are a folder shared with another account among them
//! ([`crate::sharing::albums`]).

use std::collections::BTreeSet;

use itsanas_node::Node;
use itsanas_store::catalogue::Known;
use itsanas_store::{albums, gallery};
use serde_json::{Value, json};

use super::account_files::shown;
use crate::sharing::albums::{self as shared, Shelves};
use crate::shell::{Answer, Failure};

/// One row an album: its name, what it is called, which of `shots` it has, and
/// for one that is a folder who it is shared with and whether photos may be
/// put in it. `files` are the account's, every copy among them.
pub(super) fn rows(shelves: &Shelves, files: &[Known], shots: &[gallery::Shot<'_>]) -> Vec<Value> {
    if shelves.all.is_empty() {
        return Vec::new();
    }
    let prints: Vec<albums::Print> = shots
        .iter()
        .map(|shot| albums::print(&shot.file.content_hash))
        .collect();
    let row = |shelf: &shared::Shelf| {
        let photos = Shelves::photos(shelf, files);
        let of: Vec<usize> = (0..prints.len())
            .filter(|at| photos.contains(&prints[*at]))
            .collect();
        let mut row = vec![json!(shelf.id), json!(shelf.name), json!(of)];
        row.extend(shelves.told(shelf));
        Value::from(row)
    };
    let rows = shelves.all.iter().map(row);
    rows
        // The favourites are shown while there is one.
        .filter(|row| row[0] != albums::FAVOURITES || row[2] != json!([]))
        .collect()
}

/// What the person does to an album, as JSON: `do` is `create` (`name`,
/// `paths`), `rename` (`id`, `name`), `delete` (`id`), `add` or `remove`
/// (`id`, `paths`). Answers which album, and how many photos moved.
pub fn album(node: &Node, asked: &str) -> Answer {
    let asked: Value = serde_json::from_str(asked)
        .map_err(|error| Failure::Usage(format!("not an album: {error}")))?;
    let word = |field: &str| asked[field].as_str().unwrap_or_default();
    let (store, vault, id) = (&node.store, &node.vault, word("id"));
    let (id, changed) = match word("do") {
        "create" => {
            let photos = prints(node, &asked)?;
            let id = albums::create(store, vault, word("name"))?;
            let added = shared::add(node, &id, &photos)?;
            (id, added)
        }
        "rename" => {
            shared::rename(node, id, word("name"))?;
            (id.to_owned(), 0)
        }
        "delete" => {
            shared::delete(node, id)?;
            (id.to_owned(), 0)
        }
        "add" => {
            let photos = prints(node, &asked)?;
            (id.to_owned(), shared::add(node, id, &photos)?)
        }
        "remove" => {
            let photos = prints(node, &asked)?;
            (id.to_owned(), shared::take_out(node, id, &photos)?)
        }
        other => return Err(Failure::Usage(format!("no {other} for an album"))),
    };
    Ok(json!({ "id": id, "changed": changed }).to_string())
}

/// The photos of the `paths` asked, as the account has them now.
fn prints(node: &Node, asked: &Value) -> Result<BTreeSet<albums::Print>, Failure> {
    let paths: BTreeSet<&str> = asked["paths"]
        .as_array()
        .ok_or_else(|| Failure::Usage("no photos for the album".to_owned()))?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let (files, _) = shown(node)?;
    Ok(files
        .iter()
        .filter(|file| paths.contains(file.path.as_str()) && gallery::kind(&file.path).is_some())
        .map(|file| albums::print(&file.content_hash))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::photos::photos;
    use super::*;
    use crate::testing::PASSPHRASE;

    fn ask(node: &Node, asked: &Value) -> Value {
        let answer = album(node, &asked.to_string()).expect("answer");
        serde_json::from_str(&answer).expect("json")
    }

    fn listed(node: &Node) -> Value {
        let answer = photos(node, 0).expect("photos");
        serde_json::from_str::<Value>(&answer).expect("json")["albums"].take()
    }

    fn phone(dir: &tempfile::TempDir) -> Node {
        let node = Node::create(&dir.path().join("phone"), PASSPHRASE, "camille")
            .expect("create")
            .0;
        for day in 1..=3 {
            node.store
                .write_file(&photo(day), &[day; 40])
                .expect("write");
        }
        node.store.flush_segment().expect("flush");
        node
    }

    fn photo(day: u8) -> String {
        format!("Phone/Camera/IMG_2026010{day}_120000.jpg")
    }

    /// Sabotage: know a photo by its path.
    #[test]
    fn an_album_follows_its_photos_when_they_move_or_come_back_from_the_trash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let node = phone(&dir);
        node.store.write_file("notes.txt", b"words").expect("write");
        assert_eq!(listed(&node), json!([]));

        let (first, third) = (&photo(1), &photo(3));
        let made = ask(
            &node,
            &json!({"do": "create", "name": "Lisbon", "paths": [first, third, "notes.txt"]}),
        );
        assert_eq!(made["changed"], 2, "a text went into an album");
        let id = made["id"].clone();
        // Newest first: the third is at 0.
        assert_eq!(listed(&node), json!([[id, "Lisbon", [0, 2]]]));

        super::super::rename(&node, first, "Trip/beach.jpg").expect("rename");
        super::super::trash_put(&node, third, 30).expect("trash");
        assert_eq!(listed(&node)[0][2].as_array().expect("photos").len(), 1);
        super::super::trash_restore_in(&node, third).expect("restore");
        assert_eq!(listed(&node)[0][2].as_array().expect("photos").len(), 2);

        ask(
            &node,
            &json!({"do": "add", "id": albums::FAVOURITES, "paths": [third]}),
        );
        assert_eq!(listed(&node)[0][0], albums::FAVOURITES);
        ask(
            &node,
            &json!({"do": "remove", "id": albums::FAVOURITES, "paths": [third]}),
        );
        ask(&node, &json!({"do": "delete", "id": id}));
        assert_eq!(listed(&node), json!([]));
        assert_eq!(
            serde_json::from_str::<Value>(&photos(&node, 0).expect("photos")).expect("json")
                ["photos"]
                .as_array()
                .expect("rows")
                .len(),
            3,
            "an album deleted took photos with it"
        );
        assert!(album(&node, "{}").is_err());
    }

    /// Sabotage: an identity of its own for each album made; show an album
    /// without its name; make one again with what it was given meanwhile.
    #[test]
    fn red_team_albums_made_apart_are_one_and_a_deleted_one_stays_deleted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let one = phone(&dir);
        let phrase = one.user.master().to_recovery_phrase().expect("phrase");
        let two = Node::restore(&dir.path().join("other"), PASSPHRASE, "camille", &phrase)
            .expect("restore");
        let meet = || {
            crate::testing::serving(&one, |at| {
                crate::daemon::sync_for_test(
                    &two,
                    &at.to_string(),
                    itsanas_policy::Scope::Everything,
                );
            });
            crate::testing::serving(&two, |at| {
                crate::daemon::sync_for_test(
                    &one,
                    &at.to_string(),
                    itsanas_policy::Scope::Everything,
                );
            });
        };
        meet();
        ask(
            &one,
            &json!({"do": "create", "name": "Lisbon", "paths": [photo(1), photo(2)]}),
        );
        let made = json!({"do": "create", "name": "lisbon", "paths": [photo(2), photo(3)]});
        let id = ask(&two, &made)["id"].clone();
        meet();
        assert_eq!(listed(&one), json!([[id, "Lisbon", [0, 1, 2]]]));
        assert_eq!(listed(&two), listed(&one));

        ask(
            &one,
            &json!({"do": "remove", "id": id, "paths": [photo(3)]}),
        );
        meet();
        assert_eq!(listed(&two), json!([[id, "Lisbon", [1, 2]]]));

        // Deleted here while the other machine adds to it.
        ask(&one, &json!({"do": "delete", "id": id}));
        ask(&two, &json!({"do": "add", "id": id, "paths": [photo(3)]}));
        meet();
        assert_eq!(listed(&one), json!([]));
        assert_eq!(listed(&two), json!([]));
        let late = json!({"do": "add", "id": id, "paths": [photo(1)]});
        assert!(album(&two, &late.to_string()).is_err());
        let again = ask(
            &one,
            &json!({"do": "create", "name": "Lisbon", "paths": [photo(1)]}),
        );
        assert_eq!(again["id"], id);
        assert_eq!(listed(&one), json!([[id, "Lisbon", [2]]]));
    }

    /// Sabotage: let two albums have one name.
    #[test]
    fn an_album_renamed_keeps_its_photos_and_its_old_name_is_free() {
        let dir = tempfile::tempdir().expect("tempdir");
        let node = phone(&dir);
        let make = |name: &str, day| {
            ask(
                &node,
                &json!({"do": "create", "name": name, "paths": [photo(day)]}),
            )["id"]
                .clone()
        };
        let first = make("Trip", 1);
        ask(
            &node,
            &json!({"do": "rename", "id": first, "name": "Porto"}),
        );
        let second = make("Trip", 2);
        assert_ne!(first, second);
        assert_eq!(
            listed(&node),
            json!([[first, "Porto", [2]], [second, "Trip", [1]]])
        );
        let taken = json!({"do": "rename", "id": second, "name": "porto"});
        assert!(album(&node, &taken.to_string()).is_err());
    }
}
