//! The folders of a phone worth sending, from what its library holds.
//!
//! The application counts the photos and films of each folder, which only it
//! can ask the system. Which of them to offer, and which are not the owner's
//! own, is decided here. Nothing is added by itself: a person taps each, and
//! the system's picker opens there.

use std::collections::BTreeMap;

use itsanas_store::origins::{Origin, origin};

/// A phone has dozens of folders with three pictures each.
const MOST: usize = 12;

/// One folder offered. `id` is the system's name of it, `volume:path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggested {
    pub id: String,
    pub files: u64,
    pub bytes: u64,
    /// Received, saved or copied from the screen: offered after the others.
    pub origin: Option<Origin>,
}

/// What to offer of `counted`, folders with the files lying in each: those
/// inside another one counted with it, the largest first, what is not the
/// owner's own last.
#[must_use]
pub fn suggest(counted: Vec<(String, u64, u64)>) -> Vec<Suggested> {
    let mut sizes: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for (id, files, bytes) in counted {
        // The top of a volume, or of a kind of media, is everything below it:
        // its own few files would be shown as the size of all of them.
        if id
            .split_once(':')
            .is_some_and(|(_, path)| path.contains('/'))
        {
            let size = sizes.entry(id).or_default();
            size.0 += files;
            size.1 += bytes;
        }
    }
    let mut kept: Vec<Suggested> = Vec::new();
    // By the parts of the path, so that a folder is next to what is inside it
    // whatever its name.
    let mut sorted: Vec<_> = sizes.into_iter().collect();
    sorted.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    for (id, (files, bytes)) in sorted {
        match kept.last_mut() {
            Some(last)
                if id
                    .strip_prefix(&last.id)
                    .is_some_and(|rest| rest.starts_with('/')) =>
            {
                last.files += files;
                last.bytes += bytes;
            }
            _ => kept.push(Suggested {
                origin: origin(&format!("{}/x", id.replacen(':', "/", 1))),
                id,
                files,
                bytes,
            }),
        }
    }
    kept.sort_by(|a, b| {
        (a.origin.is_some(), b.bytes, &a.id).cmp(&(b.origin.is_some(), a.bytes, &b.id))
    });
    kept.truncate(MOST);
    kept
}

/// [`suggest`] for the page, from what the application says: `{"allowed": ...,
/// "folders": [{"id": ..., "files": ..., "bytes": ...}]}`. What is not that is
/// answered as nothing to offer.
///
/// `room` is what the account could still take (`Node::account_room`). When
/// the owner's own folders hold more, `"over"` says how much they hold and how
/// much fits: added one by one, the last ones were refused file by file, days
/// later, with nothing to warn of it.
#[must_use]
pub fn json(said: &str, room: Option<u64>) -> String {
    let said: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
    let counted = said["folders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some((
                row["id"].as_str()?.to_owned(),
                row["files"].as_u64()?,
                row["bytes"].as_u64()?,
            ))
        })
        .collect();
    let offered = suggest(counted);
    let own = offered
        .iter()
        .filter(|folder| folder.origin.is_none())
        .fold(0_u64, |total, folder| total.saturating_add(folder.bytes));
    let over = room
        .filter(|room| own > *room)
        .map(|room| serde_json::json!({ "bytes": own, "room": room }));
    let folders: Vec<_> = offered
        .into_iter()
        .map(|folder| {
            let name = folder.id.split_once(':').map_or("", |(_, path)| path);
            serde_json::json!({
                "id": folder.id,
                "name": name,
                "files": folder.files,
                "bytes": folder.bytes,
                "origin": folder.origin.map(Origin::name),
            })
        })
        .collect();
    serde_json::json!({ "ask": said["ask"] == true, "folders": folders, "over": over }).to_string()
}

#[cfg(test)]
mod tests {
    use super::{json, suggest};

    /// Sabotage: sort by size alone, or count a folder apart from what is in it.
    #[test]
    fn the_camera_is_offered_first_and_what_was_received_last() {
        let counted = [
            ("primary:DCIM", 3, 30),
            ("primary:DCIM/Camera", 10, 1_000),
            ("primary:DCIM/Camera/Raw", 2, 500),
            ("primary:DCIM/Camera old", 1, 20),
            ("primary:DCIM/Screenshots", 40, 9_000),
            (
                "primary:Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images",
                70,
                8_000,
            ),
            (
                "primary:Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/Sent",
                5,
                100,
            ),
            ("12AB-34CD:DCIM/Camera", 4, 3_000),
        ]
        .map(|(id, files, bytes)| (id.to_owned(), files, bytes));
        let offered: Vec<(String, u64, u64)> = suggest(counted.to_vec())
            .into_iter()
            .map(|folder| (folder.id, folder.files, folder.bytes))
            .collect();
        let expected = [
            ("12AB-34CD:DCIM/Camera", 4, 3_000),
            ("primary:DCIM/Camera", 12, 1_500),
            ("primary:DCIM/Camera old", 1, 20),
            ("primary:DCIM/Screenshots", 40, 9_000),
            (
                "primary:Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images",
                75,
                8_100,
            ),
        ]
        .map(|(id, files, bytes)| (id.to_owned(), files, bytes));
        assert_eq!(offered, expected);
    }

    #[test]
    fn an_answer_that_is_not_one_offers_nothing() {
        for said in ["", "denied", "[]", r#"{"folders":[{"id":7}]}"#] {
            let nothing = r#"{"ask":false,"folders":[],"over":null}"#;
            assert_eq!(json(said, Some(0)), nothing, "{said}");
        }
    }

    /// Sabotage: compare with the room what was only received, or say nothing.
    #[test]
    fn more_photos_than_the_account_can_take_is_said_before_they_are_added() {
        let said = r#"{"folders":[
            {"id":"primary:DCIM/Camera","files":9,"bytes":700},
            {"id":"primary:DCIM/Trips","files":9,"bytes":300},
            {"id":"primary:DCIM/Screenshots","files":9,"bytes":5000}]}"#;
        let over = |room| {
            let answer: serde_json::Value = serde_json::from_str(&json(said, room)).expect("json");
            answer["over"].clone()
        };
        assert_eq!(
            over(Some(999)),
            serde_json::json!({"bytes": 1000, "room": 999})
        );
        assert!(over(Some(1000)).is_null(), "they fit");
        assert!(over(None).is_null(), "nobody knows the room");
    }
}
