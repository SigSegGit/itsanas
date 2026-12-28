//! Photos that look alike: the shot taken twice, the same picture forwarded,
//! shrunk or saved again. The application looks at each small picture once and
//! sends 128 bits of it, its *look*; here they are kept, and compared.
//!
//! A suggestion, never a removal: the person sees each group, and what they
//! delete goes through the same trash as any other file.
//!
//! The looks are kept in one sealed file in the node's home, under the names of
//! the thumbnails: they go with the account, nothing sends them, and an edited
//! photo has another.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use itsanas_node::Node;
use itsanas_store::catalogue::{Known, Presence};
use itsanas_store::gallery::{self, Kind, Shot};
use serde_json::json;

use super::account_files::shown;
use super::photos::shot_row;
use super::thumbs;
use crate::phone_folder::Originals;
use crate::sharing::albums::Shelves;
use crate::shell::{Answer, Failure};

/// The file they are in, in the node's home.
pub const LOOKS: &str = "looks";

/// Seconds between two photos of one moment at most.
const MOMENT: u64 = 120;

/// Bits two looks of one moment may differ by: a second shot, held a little
/// otherwise.
const SAME_MOMENT: u32 = 16;

/// Bits they may differ by whenever they were taken: one picture, saved again
/// smaller.
const SAME_PICTURE: u32 = 6;

/// Bits a look has at least: a black picture or a blank page is like any other.
const FEWEST_BITS: u32 = 10;

#[derive(Default)]
struct Looks {
    /// By the name of the thumbnail, 32 hexadecimal digits; empty for one the
    /// application could not draw.
    looks: BTreeMap<String, String>,
    /// The groups the person keeps whole ([`group_name`]).
    kept: BTreeSet<String>,
}

fn read(node: &Node) -> Looks {
    let mut held: serde_json::Value = std::fs::read(node.home.join(LOOKS))
        .ok()
        .and_then(|sealed| thumbs::opened(node, &sealed))
        .and_then(|clear| serde_json::from_slice(&clear).ok())
        .unwrap_or_default();
    Looks {
        looks: serde_json::from_value(held["looks"].take()).unwrap_or_default(),
        kept: serde_json::from_value(held["kept"].take()).unwrap_or_default(),
    }
}

fn write(node: &Node, looks: &Looks) -> Result<(), Failure> {
    let clear = json!({ "looks": looks.looks, "kept": looks.kept }).to_string();
    let sealed = thumbs::closed(node, clear.as_bytes())?;
    itsanas_store::whole::replace_quick(&node.home, LOOKS, &sealed)
        .map_err(|error| Failure::Usage(format!("could not write the looks: {error}")))
}

/// One photo that may be compared.
struct Seen<'a, 'f> {
    shot: &'a Shot<'f>,
    key: String,
    look: u128,
}

impl Seen<'_, '_> {
    fn like(&self, other: &Self) -> bool {
        let apart = (self.look ^ other.look).count_ones();
        apart <= SAME_PICTURE
            || (apart <= SAME_MOMENT && self.shot.taken.abs_diff(other.shot.taken) <= MOMENT)
    }
}

/// The groups, the most room to win first, the largest photo of each first.
/// Every one is like that largest one, not only like its neighbour.
fn groups<'a, 'f>(mut seen: Vec<Seen<'a, 'f>>) -> Vec<Vec<Seen<'a, 'f>>> {
    seen.retain(|photo| photo.look.count_ones() >= FEWEST_BITS);
    seen.sort_by(|a, b| {
        let of = |photo: &Seen<'_, '_>| (photo.shot.file.size, photo.shot.taken);
        of(b)
            .cmp(&of(a))
            .then_with(|| a.shot.file.path.cmp(&b.shot.file.path))
    });
    let mut groups = Vec::new();
    // Each is taken out where it stands: tens of thousands are compared.
    let mut left: Vec<Option<Seen<'a, 'f>>> = seen.into_iter().map(Some).collect();
    for at in 0..left.len() {
        let Some(largest) = left[at].take() else {
            continue;
        };
        let mut group = vec![largest];
        for other in &mut left[at + 1..] {
            if other.as_ref().is_some_and(|photo| group[0].like(photo)) {
                group.extend(other.take());
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    let won = |group: &Vec<Seen<'_, '_>>| -> u64 {
        group.iter().skip(1).map(|photo| photo.shot.file.size).sum()
    };
    groups.sort_by_key(|group| std::cmp::Reverse(won(group)));
    groups
}

/// What names a group: its photos as they are now. One more, or one edited,
/// and it is another group.
fn group_name(keys: impl Iterator<Item = String>) -> String {
    let keys: BTreeSet<String> = keys.collect();
    let mut hasher = blake3::Hasher::new();
    for key in keys {
        hasher.update(key.as_bytes());
    }
    hasher.finalize().to_hex()[..24].to_owned()
}

/// Whether a picture is a photo to compare. Two tickets or two pages of a bank
/// saved from a screen or a browser differ by their small print alone, which
/// no look sees.
fn compared(shot: &Shot<'_>) -> bool {
    use itsanas_store::origins::{Origin, origin};
    shot.kind == Kind::Photo
        && !matches!(
            origin(&shot.file.path),
            Some(Origin::Screenshot | Origin::Download)
        )
}

/// The account's photos that look alike: `groups`, each a list of the rows of
/// [`super::photos`], the one to keep first; and `unseen`, the rows of those
/// whose small picture the application has yet to look at. `moving` has the
/// film of each Live Photo of the groups, by the photo's path: deleting the
/// photo deletes it too.
///
/// # Errors
///
/// When the account cannot be read.
pub fn alike(node: &Node, utc_offset: i64) -> Answer {
    let (files, complete) = shown(node)?;
    // Deleted, a photo an album shares leaves the other account too: it is
    // never one to clear out.
    let shelves = Shelves::of(node, &files)?;
    let there = files.iter().filter(|file| shelves.is_apart(&file.path));
    let shared: HashSet<[u8; 32]> = there.map(|file| file.content_hash).collect();
    let mut shots = gallery::gallery(&files, utc_offset);
    let moving = gallery::pair(&mut shots);
    let moving: HashMap<&str, &Known> = moving
        .iter()
        .map(|(at, film)| (shots[*at].file.path.as_str(), *film))
        .collect();
    let mut looks = read(node);
    let originals = Originals::of(&node.home);
    let mut seen = Vec::new();
    let mut unseen = Vec::new();
    let asked = |shot: &&Shot<'_>| compared(shot) && !shared.contains(&shot.file.content_hash);
    for shot in shots.iter().filter(asked) {
        let key = thumbs::key(node, &shot.file.content_hash);
        match looks.looks.get(&key) {
            Some(look) => {
                let look = u128::from_str_radix(look, 16).unwrap_or(0);
                seen.push(Seen { shot, key, look });
            }
            // One that is elsewhere and was never drawn here cannot be looked at.
            None if shot.file.presence == Presence::Local
                || originals.at(shot.file).is_some()
                || thumbs::made(node, &key) =>
            {
                unseen.push(shot_row(node, shot, &originals));
            }
            None => {}
        }
    }
    if complete {
        let live: BTreeSet<&String> = seen.iter().map(|photo| &photo.key).collect();
        let before = looks.looks.len();
        let gone = |key: &String| !live.contains(key);
        let stale: Vec<String> = looks
            .looks
            .keys()
            .filter(|key| gone(key))
            .cloned()
            .collect();
        for key in stale {
            looks.looks.remove(&key);
        }
        if looks.looks.len() != before {
            write(node, &looks)?;
        }
    }
    let groups = groups(seen);
    let moving: BTreeMap<&str, _> = groups
        .iter()
        .flatten()
        .filter_map(|photo| {
            let path = photo.shot.file.path.as_str();
            Some((path, super::photos::moving_row(moving.get(path)?)))
        })
        .collect();
    let rows: Vec<Vec<_>> = groups
        .iter()
        .filter(|group| {
            let name = group_name(group.iter().map(|photo| photo.key.clone()));
            !looks.kept.contains(&name)
        })
        .map(|group| {
            let row = |photo: &Seen<'_, '_>| shot_row(node, photo.shot, &originals);
            group.iter().map(row).collect()
        })
        .collect();
    Ok(json!({ "groups": rows, "moving": moving, "unseen": unseen }).to_string())
}

/// Keep the looks the application just took: a JSON object of 32 hexadecimal
/// digits by thumbnail's name, or nothing for a photo it cannot draw.
///
/// # Errors
///
/// When `taken` is not that, or the file cannot be written.
pub fn alike_looked(node: &Node, taken: &str) -> Answer {
    let taken: BTreeMap<String, String> = serde_json::from_str(taken)
        .map_err(|error| Failure::Usage(format!("those are no looks: {error}")))?;
    let mut looks = read(node);
    for (key, look) in taken {
        thumbs::checked(&key)?;
        let digits = look.len() == 32 && look.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !digits && !look.is_empty() {
            return Err(Failure::Usage("that is no look".to_owned()));
        }
        looks.looks.insert(key, look);
    }
    write(node, &looks)?;
    Ok("{}".to_owned())
}

/// The person keeps every photo of this group, a JSON list of thumbnails'
/// names: it is not shown again until one joins it.
///
/// # Errors
///
/// When it is no list, or the file cannot be written.
pub fn alike_keep(node: &Node, keys: &str) -> Answer {
    let keys: Vec<String> = serde_json::from_str(keys)
        .map_err(|error| Failure::Usage(format!("that is no group: {error}")))?;
    let mut looks = read(node);
    looks.kept.insert(group_name(keys.into_iter()));
    write(node, &looks)?;
    Ok("{}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{PASSPHRASE, noise};
    use serde_json::Value;

    /// A picture with bits enough, and one `apart` bits from it.
    const SCENE: u128 = 0x0f0f_3355_9966_00ff_1234_5678_9abc_def0;

    fn turned(bits: u32) -> u128 {
        SCENE ^ ((1_u128 << bits) - 1)
    }

    struct Account {
        dir: tempfile::TempDir,
        node: Node,
    }

    impl Account {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let node = Node::create(&dir.path().join("phone"), PASSPHRASE, "camille")
                .expect("create")
                .0;
            Self { dir, node }
        }

        /// A photo of `size` bytes with that look; its key.
        fn photo(&self, name: &str, size: usize, look: u128) -> String {
            self.picture(&format!("Phone/Camera/{name}"), size, look)
        }

        fn picture(&self, path: &str, size: usize, look: u128) -> String {
            let content = noise(size);
            self.node.store.write_file(path, &content).expect("write");
            let key = thumbs::key(&self.node, blake3::hash(&content).as_bytes());
            let looked = json!({ key.clone(): format!("{look:032x}") });
            alike_looked(&self.node, &looked.to_string()).expect("looked");
            key
        }

        fn alike(&self) -> Value {
            serde_json::from_str(&alike(&self.node, 0).expect("alike")).expect("json")
        }

        /// The names of each group, sorted by group.
        fn names(&self) -> Vec<Vec<String>> {
            let name = |row: &Value| {
                let path = row[0].as_str().expect("path");
                path.rsplit_once('/').expect("folder").1.to_owned()
            };
            let groups = self.alike()["groups"].as_array().expect("groups").clone();
            let rows = |group: &Value| group.as_array().expect("rows").iter().map(name).collect();
            groups.iter().map(rows).collect()
        }
    }

    /// Sabotage: compare each photo with its neighbour rather than with the
    /// one kept; or no time limit for the larger distance.
    #[test]
    fn red_team_only_what_is_like_the_photo_kept_is_offered_with_it() {
        let account = Account::new();
        account.photo("IMG_20260101_120000.jpg", 9_000, SCENE);
        // Another shot, a minute later.
        account.photo("IMG_20260101_120100.jpg", 8_000, turned(14));
        // Like the second one, and too far from the first.
        account.photo("IMG_20260101_120130.jpg", 7_000, turned(28));
        // As near as the second, months later: another photo of the same place.
        account.photo("IMG_20260601_120000.jpg", 6_000, turned(14));
        // The first one, forwarded: smaller, and any day.
        account.photo("IMG-20260801-WA0001.jpg", 2_000, turned(5));
        assert_eq!(
            account.names(),
            [[
                "IMG_20260101_120000.jpg",
                "IMG_20260101_120100.jpg",
                "IMG-20260801-WA0001.jpg"
            ]],
        );
    }

    /// Deleted from here, a Live Photo left its film in the account, as a film
    /// of its own. Sabotage: say nothing of it.
    #[test]
    fn red_team_the_film_of_a_live_photo_is_said_with_it() {
        let account = Account::new();
        account.photo("IMG_0001.HEIC", 9_000, SCENE);
        account.photo("IMG_0002.HEIC", 8_000, turned(5));
        let film = "Phone/Camera/IMG_0002.MOV";
        let written = account.node.store.write_file(film, &noise(3_000));
        written.expect("write");
        let said = account.alike();
        assert_eq!(said["groups"][0].as_array().expect("group").len(), 2);
        let films = json!({ "Phone/Camera/IMG_0002.HEIC": [film, 3_000, 1] });
        assert_eq!(said["moving"], films);
    }

    /// Sabotage: compare them as any other.
    #[test]
    fn red_team_black_pictures_and_those_nobody_could_draw_are_like_nothing() {
        let account = Account::new();
        account.photo("IMG_20260101_120000.jpg", 900, 0);
        account.photo("IMG_20260101_120001.jpg", 800, 0b11);
        let drawn = account.photo("IMG_20260101_120002.jpg", 700, SCENE);
        account.photo("VID_20260101_120003.mp4", 600, SCENE);
        let none = json!({ drawn: "" }).to_string();
        alike_looked(&account.node, &none).expect("looked");
        account.photo("IMG_20260101_120004.jpg", 500, SCENE);
        assert_eq!(account.names(), Vec::<Vec<String>>::new());
    }

    /// Two boarding passes are one picture but for the name on them.
    /// Sabotage: compare them as photos.
    #[test]
    fn red_team_pictures_of_a_screen_or_a_browser_are_never_said_to_be_alike() {
        let account = Account::new();
        for folder in ["Phone/Pictures/Screenshots", "Phone/Download"] {
            account.picture(&format!("{folder}/one.png"), 900, SCENE);
            account.picture(&format!("{folder}/two.png"), 800, turned(4));
        }
        assert_eq!(account.names(), Vec::<Vec<String>>::new());
        assert_eq!(account.alike()["unseen"], json!([]));
    }

    /// Sabotage: do not read the groups kept; or name one by its first photo.
    #[test]
    fn a_group_the_person_keeps_comes_back_only_with_one_more_photo() {
        let account = Account::new();
        let keys = [
            account.photo("a.jpg", 900, SCENE),
            account.photo("b.jpg", 800, SCENE),
        ];
        assert_eq!(account.names().len(), 1);
        let [first, second] = &keys;
        alike_keep(&account.node, &json!([second, first]).to_string()).expect("keep");
        assert!(account.names().is_empty(), "a group kept is shown again");
        account.photo("c.jpg", 700, SCENE);
        assert_eq!(account.names(), [["a.jpg", "b.jpg", "c.jpg"]]);
    }

    /// What a photo looks like says something of it. Sabotage: write it in
    /// clear; or keep the look of a photo that is gone.
    #[test]
    fn red_team_the_looks_are_sealed_and_go_with_their_photos() {
        let account = Account::new();
        let key = account.photo("a.jpg", 900, SCENE);
        account.photo("b.jpg", 800, SCENE);
        let kept = || std::fs::read(account.node.home.join(LOOKS)).expect("looks");
        let holds = |what: &str| {
            let what = what.as_bytes();
            kept().windows(what.len()).any(|part| part == what)
        };
        assert!(!holds(&key) && !holds(&format!("{SCENE:032x}")), "in clear");
        assert!(read(&account.node).looks.contains_key(&key));
        account
            .node
            .store
            .remove_file("Phone/Camera/a.jpg")
            .expect("delete");
        assert!(
            account.names().is_empty(),
            "a photo deleted is still offered"
        );
        assert!(
            !read(&account.node).looks.contains_key(&key),
            "its look stayed"
        );
    }

    /// Sabotage: ask for one that is on no disk here.
    #[test]
    fn a_photo_is_looked_at_once_and_only_where_it_can_be_drawn() {
        let account = Account::new();
        let content = noise(500);
        account
            .node
            .store
            .write_file("Phone/a.jpg", &content)
            .expect("write");
        let asked = account.alike();
        assert_eq!(asked["unseen"][0][0], "Phone/a.jpg", "{asked}");
        let key = asked["unseen"][0][5].as_str().expect("key");
        alike_looked(&account.node, &json!({ key: "" }).to_string()).expect("looked");
        assert_eq!(account.alike()["unseen"], json!([]));

        // One another machine added, and this one only knows of.
        let phrase = account.node.user.master().to_recovery_phrase();
        let home = account.dir.path().join("laptop");
        let laptop =
            Node::restore(&home, PASSPHRASE, "camille", &phrase.expect("phrase")).expect("restore");
        laptop
            .store
            .write_file("b.jpg", &noise(600))
            .expect("write");
        laptop.store.flush_segment().expect("flush");
        crate::testing::serving(&laptop, |at| {
            crate::daemon::sync_for_test(
                &account.node,
                &at.to_string(),
                itsanas_policy::Scope::Metadata,
            );
        });
        assert!(
            shown(&account.node)
                .expect("files")
                .0
                .iter()
                .any(|file| file.path == "b.jpg"),
            "the photo elsewhere is not known here"
        );
        assert_eq!(account.alike()["unseen"], json!([]), "asked for nothing");
        for wrong in [json!({ "../x": "" }), json!({ key: "12" }), json!([1])] {
            alike_looked(&account.node, &wrong.to_string()).expect_err("refused");
        }
    }
}
