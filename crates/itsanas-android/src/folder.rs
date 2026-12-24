//! The phone's chosen folder: which of its files the application should copy,
//! and a batch of copies put into the account.

use itsanas_cli::phone::{trash_failed, write_file};
use itsanas_cli::phone_folder::{self, FolderFile};
use itsanas_cli::shell::{Answer, Failure};
use itsanas_cli::trash;
use itsanas_node::Node;

/// One file of a listing, as the application sends it.
fn folder_file(value: &serde_json::Value) -> Result<FolderFile, Failure> {
    let number = |key: &str| value[key].as_u64();
    match (value["path"].as_str(), number("size"), number("modified")) {
        (Some(path), Some(size), Some(modified)) => Ok(FolderFile {
            path: path.to_owned(),
            size,
            modified,
        }),
        _ => Err(Failure::Usage(format!("not a file in a folder: {value}"))),
    }
}

fn folder_json(text: &str) -> Result<serde_json::Value, Failure> {
    serde_json::from_str(text)
        .map_err(|error| Failure::Usage(format!("not a folder listing: {error}")))
}

/// [`Java_fr_ngas_itsanas_Native_folderWanted`] without the JNI.
pub(super) fn folder_wanted(node: &Node, listing: &str) -> Answer {
    let listed = folder_json(listing)?
        .as_array()
        .ok_or_else(|| Failure::Usage("a folder listing is a list".to_owned()))?
        .iter()
        .map(folder_file)
        .collect::<Result<Vec<_>, _>>()?;
    trash::note_listing(&node.home, &listed).map_err(|error| trash_failed(&error))?;
    phone_folder::sent(node, &listed).map_err(|error| trash_failed(&error))?;
    let wanted = phone_folder::wanted(&node.home, listed);
    let asked = wanted.len();
    let (wanted, refused) = with_room(node, wanted)?;
    let refused = refused.map(|first: String| not_all(asked - wanted.len(), asked, &first));
    let wanted: Vec<_> = wanted
        .into_iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "size": file.size,
                "modified": file.modified,
            })
        })
        .collect();
    Ok(serde_json::json!({ "wanted": wanted, "refused": refused }).to_string())
}

/// What fits, and why the first of the others does not.
type Fits = (Vec<FolderFile>, Option<String>);

/// Those of `files` the account has room for, in their order, and why the first
/// of the others was left out. Known from their sizes: copied first, a folder
/// larger than the room was written to the phone's memory and thrown away again
/// at every pass, every quarter of an hour.
fn with_room(node: &Node, files: Vec<FolderFile>) -> Result<Fits, Failure> {
    if files.is_empty() {
        return Ok((files, None));
    }
    itsanas_cli::phone::refresh_old_pledges(node, std::time::SystemTime::now());
    node.bound_writes()?;
    let mut coming = 0_u64;
    let mut refused = None;
    let mut fits = Vec::with_capacity(files.len());
    for file in files {
        let with = coming.saturating_add(file.size);
        match node.store.check_room(&file.in_account(), with) {
            Ok(()) => {
                coming = with;
                fits.push(file);
            }
            Err(
                error @ (itsanas_store::StoreError::OverBudget { .. }
                | itsanas_store::StoreError::DiskFull { .. }),
            ) => {
                refused.get_or_insert_with(|| {
                    format!("{}: {}", file.path, Failure::from(error).message())
                });
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok((fits, refused))
}

fn not_all(left: usize, of: usize, first: &str) -> String {
    format!("{left} of {of} files did not reach the account; the first: {first}")
}

/// [`Java_fr_ngas_itsanas_Native_folderHas`](super::offload) without the JNI.
pub(super) fn folder_has(node: &Node, file: &str) -> Answer {
    let file = folder_file(&folder_json(file)?)?;
    phone_folder::imported(&node.home, &file).map_err(|error| trash_failed(&error))?;
    Ok("{}".to_owned())
}

/// [`Java_fr_ngas_itsanas_Native_folderName`] without the JNI: `asked` is
/// `{"called": "...", "taken": [...], "files": [...]}`, the files' paths within
/// the folder.
pub(super) fn folder_name(node: &Node, asked: &str) -> Answer {
    let asked = folder_json(asked)?;
    let called = asked["called"]
        .as_str()
        .ok_or_else(|| Failure::Usage("a folder has a name".to_owned()))?;
    let rows = |key: &str| asked[key].as_array().cloned().unwrap_or_default();
    let taken: Vec<String> = rows("taken")
        .iter()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    let files = rows("files")
        .iter()
        .map(folder_file)
        .collect::<Result<Vec<_>, _>>()?;
    let name = phone_folder::name_for(node, called, &taken, &files)?;
    Ok(serde_json::json!({ "name": name }).to_string())
}

/// [`Java_fr_ngas_itsanas_Native_folderImport`] without the JNI: a list of
/// `{"file": {...}, "source": "..."}`.
///
/// One segment for the whole batch, not one per photo (issue 93): a first run
/// of thousands of files was thousands of signed segments, each one a commit on
/// the phone and a log entry every machine of the account fetches. A file is
/// recorded only once the store has it and the segment is sealed: a file
/// refused for room is asked for again next round. The others of the batch go
/// in all the same, and the first refusal is in the answer, beside how many went
/// in, so the application says it and goes on with the rest of the folder.
pub(super) fn folder_import(node: &Node, batch: &str) -> Answer {
    let rows = folder_json(batch)?;
    let rows = rows
        .as_array()
        .ok_or_else(|| Failure::Usage("a batch is a list".to_owned()))?;
    let mut taken = Vec::with_capacity(rows.len());
    let mut refused = Vec::new();
    for row in rows {
        let file = folder_file(&row["file"])?;
        let source = row["source"]
            .as_str()
            .ok_or_else(|| Failure::Usage(format!("no source for {}", file.path)))?;
        // The system counts in milliseconds.
        let made = Some(file.modified / 1000);
        match write_file(node, &file.in_account(), source, made) {
            Ok(_) => taken.push(file),
            Err(error) => refused.push(format!("{}: {}", file.path, error.message())),
        }
    }
    node.store.flush_segment()?;
    if !taken.is_empty() {
        phone_folder::sent_in(node);
    }
    for file in &taken {
        phone_folder::imported(&node.home, file)
            .map_err(|error| Failure::Usage(format!("could not record {}: {error}", file.path)))?;
    }
    phone_folder::sent(node, &taken).map_err(|error| trash_failed(&error))?;
    let refusal = refused.first().map(|first| {
        format!(
            "{} of {} files did not reach the account; the first: {first}",
            refused.len(),
            rows.len(),
        )
    });
    Ok(serde_json::json!({ "imported": taken.len(), "refused": refusal }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole route of a photo. Sabotage: record before the store has it.
    #[test]
    fn red_team_a_folder_file_reaches_the_account_and_only_then_counts_as_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let listing = r#"[{"path":"Camera/a.jpg","size":5,"modified":100}]"#;
        let one = |source: &std::path::Path| {
            serde_json::json!([{
                "file": {"path": "Camera/a.jpg", "size": 5, "modified": 100},
                "source": source,
            }])
            .to_string()
        };
        let wanted = |node: &Node| -> serde_json::Value {
            serde_json::from_str(&folder_wanted(node, listing).unwrap()).unwrap()
        };
        assert_eq!(wanted(&node)["wanted"].as_array().unwrap().len(), 1);

        let missing = dir.path().join("gone.jpg");
        let said = folder_import(&node, &one(&missing)).unwrap();
        assert!(
            said.contains("\"imported\":0") && said.contains("Camera/a.jpg"),
            "a photo that did not reach the account went unsaid: {said}"
        );
        assert_eq!(
            wanted(&node)["wanted"].as_array().unwrap().len(),
            1,
            "a copy the store never took counts as seen: this photo never reaches the account"
        );

        let source = dir.path().join("a.jpg");
        std::fs::write(&source, b"photo").unwrap();
        folder_import(&node, &one(&source)).unwrap();
        assert_eq!(
            node.store.read_file("Phone/Camera/a.jpg").unwrap(),
            Some(b"photo".to_vec()),
            "the photo is not in the account where the phone said it would be"
        );
        assert!(
            itsanas_store::freed::list(node.store.root()).contains("Phone/Camera/a.jpg"),
            "a photo the phone keeps in its library takes its room there twice for ever"
        );
        assert!(
            wanted(&node)["wanted"].as_array().unwrap().is_empty(),
            "an imported photo was asked for again: every round copies the whole folder"
        );
    }

    /// Every photo of a first run was dated the day it was sent: the order in
    /// which they go, and "the oldest is kept" of two copies, read that date.
    /// Sabotage: `write_file` without it.
    #[test]
    fn red_team_a_photo_keeps_its_own_date_and_a_false_one_is_not_believed() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let source = dir.path().join("copy");
        std::fs::write(&source, b"photo").unwrap();
        let before = itsanas_store::now_unix();
        let row = |path: &str, modified: u64| {
            serde_json::json!({
                "file": {"path": path, "size": 5, "modified": modified},
                "source": source,
            })
        };
        let batch = serde_json::json!([
            row("Camera/a.jpg", 1_500_000_000_123),
            row("Camera/never.jpg", 0),
            row("Camera/tomorrow.jpg", u64::MAX),
        ]);
        folder_import(&node, &batch.to_string()).unwrap();
        let dated = |path: &str| node.store.stat(path).unwrap().unwrap().modified_unix;
        assert_eq!(dated("Phone/Camera/a.jpg"), 1_500_000_000);
        for path in ["Phone/Camera/never.jpg", "Phone/Camera/tomorrow.jpg"] {
            assert!(
                (before..=itsanas_store::now_unix()).contains(&dated(path)),
                "{path} is dated {}",
                dated(path)
            );
        }

        // An older file put back in its place, its date kept, is its last
        // version. Sabotage: order the versions by the file's date.
        std::fs::write(&source, b"older").unwrap();
        let back = serde_json::json!([row("Camera/a.jpg", 1_400_000_000_000)]);
        folder_import(&node, &back.to_string()).unwrap();
        let versions =
            itsanas_store::versions(&node.store, &node.vault, "Phone/Camera/a.jpg").unwrap();
        assert_eq!(versions.len(), 2);
        assert!(
            versions[0].current,
            "the file as it is now is not the first listed"
        );
    }

    /// On a real phone, five documents whose names end with a dot were refused,
    /// and each kept the rest of its folder out of that round (2026-12-03).
    /// Sabotage: write them under their own name, or answer the refusal alone.
    #[test]
    fn red_team_a_document_named_with_a_last_dot_reaches_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let source = dir.path().join("copy");
        std::fs::write(&source, b"invoice").unwrap();
        let row = |path: &str, source: &std::path::Path| {
            serde_json::json!({
                "file": {"path": path, "size": 7, "modified": 1},
                "source": source,
            })
        };
        let batch = serde_json::json!([
            row("Docs/invoice.", &source),
            row("Docs/gone.pdf", &dir.path().join("no such copy")),
            row("Docs/plain.pdf", &source),
        ]);
        let said: serde_json::Value =
            serde_json::from_str(&folder_import(&node, &batch.to_string()).unwrap()).unwrap();
        assert_eq!(
            said["imported"], 2,
            "a file the phone holds is not in the account: {said}"
        );
        assert!(
            said["refused"].as_str().unwrap().contains("Docs/gone.pdf"),
            "the file left out is not named: {said}"
        );
        let file = FolderFile {
            path: "Docs/invoice.".to_owned(),
            size: 7,
            modified: 1,
        };
        assert_eq!(
            node.store.read_file(&file.in_account()).unwrap(),
            Some(b"invoice".to_vec())
        );
        let listing = r#"[{"path":"Docs/invoice.","size":7,"modified":1}]"#;
        assert!(
            folder_wanted(&node, listing).unwrap().contains("[]"),
            "a renamed file is asked for again: every round copies it"
        );

        // Gone from the phone: offered back under the name it had there.
        folder_wanted(
            &node,
            r#"[{"path":"Docs/plain.pdf","size":7,"modified":1}]"#,
        )
        .unwrap();
        let trash: serde_json::Value =
            serde_json::from_str(&itsanas_cli::phone::trash_list(&node).unwrap()).unwrap();
        assert_eq!(trash["left"][0], file.in_account());
        assert_eq!(trash["left_on_phone"][0], "Docs/invoice.");
    }

    /// Issue 93: a first run of thousands of photos was one signed segment per
    /// photo. Sabotage: seal the segment in `write_file`.
    #[test]
    fn red_team_a_batch_of_photos_is_one_segment_not_one_each() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let rows: Vec<_> = (0..5)
            .map(|index| {
                let source = dir.path().join(format!("{index}.jpg"));
                std::fs::write(&source, format!("photo {index}")).unwrap();
                serde_json::json!({
                    "file": {"path": format!("Camera/{index}.jpg"), "size": 7, "modified": 1},
                    "source": source,
                })
            })
            .collect();
        let before = node.store.chain_length().unwrap();
        folder_import(&node, &serde_json::Value::from(rows).to_string()).unwrap();
        assert_eq!(
            node.store.chain_length().unwrap() - before,
            1,
            "five photos made several segments: a first run of thousands is thousands of commits and log entries"
        );
        assert_eq!(
            node.store.read_file("Phone/Camera/4.jpg").unwrap(),
            Some(b"photo 4".to_vec()),
            "the last photo of the batch is not in the account"
        );
    }

    /// The application is the only caller, and still: a bad listing is an error,
    /// not an empty folder that reads as nothing to do. Sabotage: skip bad rows.
    #[test]
    fn red_team_a_folder_listing_that_makes_no_sense_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        for listing in ["not json", "{}", r#"[{"path":"a","size":-1,"modified":1}]"#] {
            assert!(
                folder_wanted(&node, listing).is_err(),
                "{listing} read as a folder with nothing new: its photos would stop syncing \
                 and nothing would say so"
            );
        }
    }

    /// Audit, 2026-12-23: a folder larger than the room was copied to the
    /// phone's memory and thrown away again every quarter of an hour. Sabotage:
    /// `with_room` lets everything through.
    #[test]
    fn red_team_what_has_no_room_is_not_asked_for_and_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let said = folder_wanted(
            &node,
            &serde_json::json!([
                {"path": "Camera/film.mp4", "size": 1_u64 << 60, "modified": 100},
                {"path": "Camera/a.jpg", "size": 5, "modified": 100},
            ])
            .to_string(),
        )
        .unwrap();
        let said: serde_json::Value = serde_json::from_str(&said).unwrap();
        let wanted = said["wanted"].as_array().unwrap();
        assert_eq!(wanted.len(), 1, "{said}");
        assert_eq!(wanted[0]["path"], "Camera/a.jpg");
        let why = said["refused"].as_str().unwrap();
        assert!(
            why.starts_with("1 of 2") && why.contains("film.mp4"),
            "{why}"
        );
    }
}
