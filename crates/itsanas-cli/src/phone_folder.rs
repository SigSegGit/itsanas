//! A folder on a phone whose new files reach the account by themselves.
//!
//! # Why this lives here
//!
//! Only the application can walk a folder the system lent it, so it lists what
//! is there and copies what it is asked for. Which of those files are new, and
//! which names may enter the account at all, is decided here: a shell draws what
//! it alone can.
//!
//! # One way
//!
//! Files go from the folder to the account. A photo deleted on the phone stays
//! in the account, because freeing room on a phone is the commonest reason to
//! delete one. A file removed from the account does not come back either: it is
//! still recorded here, until it changes.
//!
//! # Once, not twice
//!
//! The original stays in the phone's library, so the account's sealed copy on
//! the phone goes ([`sent`]) once other machines have proved they hold it
//! ([`itsanas_store::Store::release`]): until then the phone keeps both.
//!
//! # The record
//!
//! One line per import, `size<TAB>modified<TAB>path`, appended, the last line for
//! a path winning. Appended because a first run may bring thousands of photos,
//! and rewriting the file for each is quadratic. A torn last line is not a file
//! seen: it is imported again, over the same path, which costs a copy and loses
//! nothing. The line is written after the store took the file, never before.

use std::{
    collections::{BTreeMap, HashMap},
    io::Write as _,
    path::Path,
};

use crate::failure::Failure;

/// Where this phone records what it imported.
const RECORD: &str = "phone-folder";

/// Where a folder's files go in the account.
const IN_ACCOUNT: &str = "Phone";

/// A file in the chosen folder, as the application lists it. `path` is relative
/// and starts with the folder's own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderFile {
    pub path: String,
    pub size: u64,
    pub modified: u64,
}

impl FolderFile {
    /// Where this file goes in the account: where it is on the phone, or under
    /// a name every machine can hold when its own is not one.
    #[must_use]
    pub fn in_account(&self) -> String {
        account_path(&self.path)
    }
}

fn account_path(path: &str) -> String {
    itsanas_store::path::holdable(&format!("{IN_ACCOUNT}/{path}"))
}

/// What each of `account`'s paths is called on this phone, for a file put back
/// where it was: its own name, not the one the account holds it under.
#[must_use]
pub fn on_phone(home: &Path, account: &[String]) -> Vec<String> {
    let renamed: HashMap<String, String> = recorded(home)
        .into_keys()
        .map(|path| (account_path(&path), path))
        .collect();
    account
        .iter()
        .map(|path| match renamed.get(path) {
            Some(own) => own.clone(),
            None => path
                .strip_prefix(&format!("{IN_ACCOUNT}/"))
                .unwrap_or(path)
                .to_owned(),
        })
        .collect()
}

/// Whether a listed name may enter the account. A document provider is another
/// application, and its names are whatever it says. Hidden names stay out for an
/// ordinary reason: Android keeps a photo being taken as `.pending-...`, and
/// thumbnails and its bin under dotted names too.
fn may_enter(path: &str) -> bool {
    !path.contains(['\\', '\t', '\n', '\r', '\0'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

pub(crate) fn recorded(home: &Path) -> HashMap<String, (u64, u64)> {
    let text = std::fs::read(home.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let size = parts.next()?.parse().ok()?;
            let modified = parts.next()?.parse().ok()?;
            Some((parts.next()?.to_owned(), (size, modified)))
        })
        .collect()
}

/// Which of `listed` the application should copy: new or changed, and allowed
/// in. In the order they are to go in ([`itsanas_store::sending`]): a first
/// run takes days, and the last photos are the ones nothing else holds.
#[must_use]
pub fn wanted(home: &Path, listed: Vec<FolderFile>) -> Vec<FolderFile> {
    let seen = recorded(home);
    let mut wanted: Vec<FolderFile> = listed
        .into_iter()
        .filter(|file| {
            may_enter(&file.path) && seen.get(&file.path) != Some(&(file.size, file.modified))
        })
        .collect();
    wanted.sort_by_key(|file| itsanas_store::sending::turn(&file.path, file.size, file.modified));
    wanted
}

/// The files of `listed` the account has as they are now need no copy of their
/// own here: their original is on the phone. Noted as freed here, and let go
/// of by the rounds once proved elsewhere.
///
/// # Errors
///
/// When the record of what is freed cannot be written.
pub fn sent(node: &itsanas_node::Node, listed: &[FolderFile]) -> std::io::Result<()> {
    let seen = recorded(&node.home);
    let paths: Vec<String> = listed
        .iter()
        .filter(|file| seen.get(&file.path) == Some(&(file.size, file.modified)))
        .map(FolderFile::in_account)
        .collect();
    // Asked to be here always, it is here whatever becomes of the original.
    let dir = node.store.root();
    let may_go = itsanas_store::always::without(dir, paths.iter().map(String::as_str));
    itsanas_store::freed::add_many(dir, may_go)
}

/// The files this phone sent that were in its folders at the last walk, by
/// their path in the account: where each is there, and the size it had.
pub(crate) struct Originals(HashMap<String, (String, u64)>);

impl Originals {
    pub(crate) fn of(home: &Path) -> Self {
        let listed = crate::trash::listed(home);
        Self(
            recorded(home)
                .into_iter()
                .filter(|(path, _)| listed.contains(path))
                .map(|(path, (size, _))| (account_path(&path), (path, size)))
                .collect(),
        )
    }

    /// Where the phone's folders have `file` as the account does, when its
    /// store does not hold it: every screen says it is here from this alone.
    pub(crate) fn holding(&self, file: &itsanas_store::catalogue::Known) -> Option<&str> {
        if file.presence == itsanas_store::Presence::Local {
            return None;
        }
        self.at(file)
    }

    /// Where the phone's folders have `file` as the account does, whether or
    /// not its store holds it too.
    pub(crate) fn at(&self, file: &itsanas_store::catalogue::Known) -> Option<&str> {
        let (original, held) = self.0.get(&file.path)?;
        (*held == file.size).then_some(original.as_str())
    }
}

/// The files a person is shown: how many are on this phone, in the store or in
/// its own library, and how many are not. Neither those in the trash nor the
/// notes the account keeps for itself: the title said eleven over three, one
/// more at each file deleted.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn counted(node: &itsanas_node::Node) -> Result<(u64, u64), Failure> {
    let originals = Originals::of(&node.home);
    let (mut here, mut absent) = (0, 0);
    for known in crate::phone::account_files::shown(node)?.0 {
        let local = known.presence == itsanas_store::Presence::Local;
        if local || originals.holding(&known).is_some() {
            here += 1;
        } else {
            absent += 1;
        }
    }
    Ok((here, absent))
}

/// The name under `Phone/` for a folder newly chosen, called `called` on the
/// phone and holding `listed` (its own name not in their paths): its own,
/// unless the account already has another folder there. Two phones that each
/// send a `Camera` wrote the same paths, and every name both used became a
/// conflict copy on every machine.
///
/// The same folder sent again (the application set up anew) goes on under its
/// name: of the files both have, more have one size than two.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn name_for(
    node: &itsanas_node::Node,
    called: &str,
    taken: &[String],
    listed: &[FolderFile],
) -> Result<String, Failure> {
    let mut theirs: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for known in itsanas_store::catalogue(&node.store, &node.vault)?.files {
        let mut parts = known.path.splitn(3, '/');
        if let (Some(IN_ACCOUNT), Some(top), Some(rest)) =
            (parts.next(), parts.next(), parts.next())
        {
            theirs
                .entry(top.to_lowercase())
                .or_default()
                .insert(rest.to_owned(), known.size);
        }
    }
    let same_folder = |files: &BTreeMap<String, u64>| {
        let both = listed.iter().filter_map(|file| {
            let within = account_path(&format!("x/{}", file.path));
            let size = files.get(within.strip_prefix("Phone/x/")?)?;
            Some(*size == file.size)
        });
        let (same, other) = both.fold((0_usize, 0_usize), |(same, other), is| {
            (same + usize::from(is), other + usize::from(!is))
        });
        same > other
    };
    let free = |name: &str| {
        // As the account holds it: a name Windows refuses is another there.
        let held = account_path(&format!("{name}/x"));
        let lower = held.split('/').nth(1).unwrap_or(name).to_lowercase();
        !taken
            .iter()
            .any(|other| other.eq_ignore_ascii_case(name) || other.to_lowercase() == lower)
            && theirs.get(&lower).is_none_or(same_folder)
    };
    let mut name = called.to_owned();
    let mut n = 1;
    while !free(&name) {
        n += 1;
        name = format!("{called} ({n})");
    }
    Ok(name)
}

/// Files were imported into `node`'s store: a hosting loop running for it
/// sends them in a round soon, not at its own pace.
pub fn sent_in(node: &itsanas_node::Node) {
    crate::daemon::note_written(node);
}

/// Record a file the store has taken.
///
/// # Errors
///
/// When the record cannot be written; the file is then imported again next time.
pub fn imported(home: &Path, file: &FolderFile) -> std::io::Result<()> {
    let mut record = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join(RECORD))?;
    writeln!(record, "{}\t{}\t{}", file.size, file.modified, file.path)
}

#[cfg(test)]
mod tests {
    use super::{FolderFile, counted, imported, name_for, sent, wanted};
    use itsanas_node::Node;

    /// A first run takes days on a phone. Sabotage: no sort, as the folder
    /// lists them.
    #[test]
    fn red_team_the_last_photos_are_asked_for_first_and_the_films_last() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = |path: &str, modified| FolderFile {
            path: path.to_owned(),
            size: 9,
            modified,
        };
        let asked = wanted(
            dir.path(),
            vec![
                file("Camera/film.mp4", 9_000),
                file("Camera/old.jpg", 1_000),
                file("Camera/new.jpg", 8_000),
            ],
        );
        let asked: Vec<&str> = asked.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            asked,
            ["Camera/new.jpg", "Camera/old.jpg", "Camera/film.mp4"],
            "a phone lost on its first day has sent what is nowhere else last"
        );
    }

    fn account(files: &[(&str, &str)]) -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("create");
        for (path, content) in files {
            node.store
                .write_file(path, content.as_bytes())
                .expect("write");
        }
        node.store.flush_segment().expect("flush");
        (dir, node)
    }

    /// Two phones of one account each send a `Camera`: the second has its own
    /// name, or every photo the two number alike is a conflict copy on every
    /// machine. Sabotage: take the name whatever the account has there.
    #[test]
    fn red_team_two_phones_never_write_under_one_folder_name() {
        let (_dir, node) = account(&[
            ("Phone/Camera/IMG_0001.jpg", "the first phone"),
            ("Phone/Camera/IMG_0002.jpg", "the first phone, again"),
            ("Phone/Music/a.mp3", "a song"),
        ]);
        let other = [file("IMG_0001.jpg", 99, 1), file("IMG_0007.jpg", 15, 1)];
        assert_eq!(
            name_for(&node, "Camera", &[], &other).expect("name"),
            "Camera (2)",
            "another phone's photos and this one's share their paths"
        );
        assert_eq!(
            name_for(&node, "camera", &["Camera (2)".to_owned()], &[]).expect("name"),
            "camera (3)"
        );
        assert_eq!(
            name_for(&node, "Photos", &[], &other).expect("name"),
            "Photos"
        );
        let odd = file("Docs./a.txt", 1, 1).in_account();
        node.store.write_file(&odd, b"theirs").expect("write");
        assert_eq!(
            name_for(&node, "Docs.", &[], &[]).expect("name"),
            "Docs. (2)",
            "a name the account holds under another was not recognised"
        );
    }

    /// The application set up again on the same phone goes on under the same
    /// name: under another, the whole library is in the account twice.
    /// Sabotage: refuse every name the account has.
    #[test]
    fn red_team_the_same_folder_sent_again_keeps_its_name() {
        let (_dir, node) = account(&[
            ("Phone/Camera/IMG_0001.jpg", "one"),
            ("Phone/Camera/2025/IMG_0002.jpg", "two"),
            ("Phone/Camera/IMG_0003.jpg", "edited since"),
            ("Phone/Camera/IMG_0004.jpg", "deleted from the phone"),
        ]);
        let listed = [
            file("IMG_0001.jpg", 3, 1),
            file("2025/IMG_0002.jpg", 3, 1),
            file("IMG_0003.jpg", 99, 1),
            file("IMG_0005.jpg", 4, 1),
        ];
        assert_eq!(
            name_for(&node, "Camera", &[], &listed).expect("name"),
            "Camera"
        );
    }

    /// What the phone sent is let go of by its store; a file that changed
    /// since, or never went, is not. Sabotage: note every file listed.
    #[test]
    fn red_team_only_what_the_account_has_as_it_is_now_is_let_go_of() {
        let (_dir, node) = account(&[("Phone/Camera/a.jpg", "one")]);
        imported(&node.home, &file("Camera/a.jpg", 3, 1)).expect("record");
        imported(&node.home, &file("Camera/b.jpg", 3, 1)).expect("record");
        let listed = [
            file("Camera/a.jpg", 3, 1),
            file("Camera/b.jpg", 3, 2),
            file("Camera/c.jpg", 3, 1),
        ];
        sent(&node, &listed).expect("note");
        let freed = itsanas_store::freed::list(node.store.root());
        assert_eq!(
            freed.into_iter().collect::<Vec<_>>(),
            ["Phone/Camera/a.jpg"]
        );
    }

    /// A photo let go of by the store is on the phone while its library has it,
    /// as it was sent. Sabotage: count every file the folders listed.
    #[test]
    fn red_team_a_photo_is_here_only_while_the_library_has_it_as_sent() {
        let (_dir, _pc, node) = crate::testing::one_that_knows_of(&[
            ("Phone/Camera/a.jpg", "one"),
            ("Phone/Camera/b.jpg", "edited on the computer"),
            ("Phone/Camera/c.jpg", "gone from the phone"),
            ("notes.txt", "never on the phone"),
        ]);
        for name in ["a", "b", "c"] {
            let size = if name == "c" { 19 } else { 3 };
            let sent = file(&format!("Camera/{name}.jpg"), size, 1);
            imported(&node.home, &sent).expect("record");
        }
        let listed = [file("Camera/a.jpg", 3, 1), file("Camera/b.jpg", 3, 1)];
        crate::trash::note_listing(&node.home, &listed).expect("listing");
        assert_eq!(
            counted(&node).expect("count"),
            (1, 3),
            "only a.jpg is on the phone as the account has it"
        );
        // One added, then deleted: it is in the trash, with a note of it that is
        // the account's own, and neither is a file here.
        node.store.write_file("new.txt", b"new").expect("write");
        assert_eq!(counted(&node).expect("count"), (2, 3));
        crate::phone::trash_put(&node, "new.txt", 30).expect("trash");
        assert_eq!(counted(&node).expect("count"), (1, 3), "one more, deleted");
        let listed = crate::phone::photos(&node, 0).expect("photos");
        let listed: serde_json::Value = serde_json::from_str(&listed).expect("json");
        let mut held: Vec<_> = listed["photos"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| (row[0].as_str(), row[3].as_u64(), row[6].as_str()))
            .collect();
        held.sort_unstable();
        assert_eq!(
            held,
            [
                (Some("Phone/Camera/a.jpg"), Some(2), Some("Camera/a.jpg")),
                (Some("Phone/Camera/b.jpg"), Some(0), None),
                (Some("Phone/Camera/c.jpg"), Some(0), None),
            ],
            "a photo is shown from the library as another than the account's"
        );
        assert!(
            crate::phone::bring_here(&node, "Phone/Camera/c.jpg").is_err(),
            "a photo no machine served reads as fetched"
        );
    }

    /// The Files screen says of a file what the count above it says: one the
    /// store let go of and the phone's folders hold opens from there, and only
    /// what neither has is absent. Its folder said it was, on a real phone, for
    /// every file its other applications wrote. Sabotage: count what the store
    /// alone lacks.
    #[test]
    fn red_team_a_file_the_phone_s_folders_hold_is_not_said_absent() {
        let (_dir, _pc, node) = crate::testing::one_that_knows_of(&[
            ("Phone/Backups/a.crypt", "one"),
            ("Phone/Backups/b.crypt", "edited on the computer"),
        ]);
        let listed = [file("Backups/a.crypt", 3, 1), file("Backups/b.crypt", 3, 1)];
        for sent in &listed {
            imported(&node.home, sent).expect("record");
        }
        crate::trash::note_listing(&node.home, &listed).expect("listing");

        let read = |answer: crate::shell::Answer| -> serde_json::Value {
            serde_json::from_str(&answer.expect("listed")).expect("json")
        };
        let (_, absent) = counted(&node).expect("count");
        let root = read(crate::phone::list_at(&node, ""));
        assert_eq!(
            (root["folders"][0]["notHere"].as_u64(), absent),
            (Some(1), 1),
            "the folder and the screen's own count disagree on what is absent"
        );
        let inside = read(crate::phone::list_at(&node, "Phone/Backups"));
        let all = read(crate::phone::list_all(&node));
        let found = read(crate::phone::find(&node, "crypt", true));
        crate::phone::find_over();
        for (list, answer) in [("folder", inside), ("account", all), ("search", found)] {
            let mut rows: Vec<_> = answer["files"]
                .as_array()
                .expect("rows")
                .iter()
                .map(|row| (row["path"].as_str(), row["onPhone"].as_str()))
                .collect();
            rows.sort_unstable();
            assert_eq!(
                rows,
                [
                    (Some("Phone/Backups/a.crypt"), Some("Backups/a.crypt")),
                    (Some("Phone/Backups/b.crypt"), None),
                ],
                "the {list} list does not say where the phone has the file"
            );
        }
    }

    fn file(path: &str, size: u64, modified: u64) -> FolderFile {
        FolderFile {
            path: path.to_owned(),
            size,
            modified,
        }
    }

    /// Sabotage: compare the path alone, or never record.
    #[test]
    fn red_team_a_folder_file_is_copied_once_and_again_when_it_changes() {
        let home = tempfile::tempdir().expect("temp dir");
        let photo = file("Camera/a.jpg", 10, 100);
        assert_eq!(
            wanted(home.path(), vec![photo.clone()]),
            vec![photo.clone()],
            "a new photo was not asked for: it never reaches the account"
        );
        imported(home.path(), &photo).expect("record");
        assert_eq!(
            wanted(home.path(), vec![photo.clone()]),
            Vec::new(),
            "a photo already in the account was asked for again: every round copies the \
             whole folder"
        );
        for changed in [file("Camera/a.jpg", 11, 100), file("Camera/a.jpg", 10, 101)] {
            assert_eq!(
                wanted(home.path(), vec![changed.clone()]),
                vec![changed],
                "an edited file was not asked for: the account keeps the old version"
            );
        }
        let edited = file("Camera/a.jpg", 11, 101);
        imported(home.path(), &edited).expect("record");
        assert_eq!(
            wanted(home.path(), vec![edited]),
            Vec::new(),
            "the older line won over the newer one: this file is copied every round"
        );
    }

    /// Another application names these files. Sabotage: let everything in.
    #[test]
    fn red_team_a_folder_name_cannot_climb_or_slip_in_hidden() {
        let home = tempfile::tempdir().expect("temp dir");
        for name in [
            "../outside.jpg",
            "Camera/../../outside.jpg",
            "Camera//a.jpg",
            "/Camera/a.jpg",
            "Camera/.pending-1-a.jpg",
            "Camera/.thumbnails/a.jpg",
            "Camera\\a.jpg",
            "Camera/a\tb.jpg",
            "Camera/a\nb.jpg",
            "",
        ] {
            assert_eq!(
                wanted(home.path(), vec![file(name, 1, 1)]),
                Vec::new(),
                "{name:?} would enter the account: a provider's name decides where a file \
                 lands, or half-taken photos sync to every machine"
            );
        }
    }

    /// Sabotage: put the account's name back on the phone.
    #[test]
    fn red_team_a_file_the_account_renamed_goes_back_under_its_own_name() {
        let home = tempfile::tempdir().expect("temp dir");
        let odd = file("Docs/report.", 1, 1);
        assert_ne!(odd.in_account(), "Phone/Docs/report.");
        imported(home.path(), &odd).expect("record");
        assert_eq!(
            super::on_phone(
                home.path(),
                &[odd.in_account(), "Phone/Docs/plain.txt".to_owned()]
            ),
            ["Docs/report.", "Docs/plain.txt"],
            "a file put back on the phone is another file there"
        );
    }

    #[test]
    fn a_torn_line_in_the_record_is_not_a_file_seen() {
        let home = tempfile::tempdir().expect("temp dir");
        std::fs::write(home.path().join(super::RECORD), "10\t100").expect("record");
        let photo = file("Camera/a.jpg", 10, 100);
        assert_eq!(wanted(home.path(), vec![photo.clone()]), vec![photo]);
    }
}
