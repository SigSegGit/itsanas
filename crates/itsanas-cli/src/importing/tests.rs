use std::path::Path;

use super::*;
use crate::testing::PASSPHRASE;

fn node(dir: &tempfile::TempDir) -> Node {
    Node::create(&dir.path().join("home"), PASSPHRASE, "camille")
        .expect("create")
        .0
}

fn put(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, content).expect("write");
}

fn google(title: &str, taken: i64, more: &str) -> String {
    format!(r#"{{"title":"{title}","photoTakenTime":{{"timestamp":"{taken}"}}{more}}}"#)
}

fn bring(node: &Node, folder: &Path, albums: bool) -> Value {
    let _one = lock(&ONE);
    let folder = folder.to_str().expect("text");
    import(node, folder, "", (albums, false)).expect("look");
    let mut far = import(node, folder, "", (albums, true)).expect("import");
    while far["left"] != 0 {
        far = import(node, folder, "", (albums, true)).expect("import");
    }
    far
}

fn look_at(node: &Node, folder: &Path, into: &str) -> Result<Value, Failure> {
    let _one = lock(&ONE);
    import(node, folder.to_str().expect("text"), into, (false, false))
}

/// One import runs at a time in a process, and so do these.
static ONE: Mutex<()> = Mutex::new(());

fn names(node: &Node) -> Vec<String> {
    let (files, _) = crate::phone::shown(node).expect("files");
    files.into_iter().map(|file| file.path).collect()
}

/// 2019-08-12 and 2020-01-02, at noon.
const SUMMER: i64 = 1_565_611_200;
const WINTER: i64 = 1_577_966_400;

/// The year folder and the album hold the same photo: it comes once, on the
/// day it was taken, in its album; what Google had in its trash does not come.
/// Asked again, nothing is written. Sabotages: do not read the small files;
/// do not look at `trashed`; write what is known.
#[test]
fn an_archive_of_google_photos_keeps_its_dates_albums_and_favourites() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Takeout");
    let photos = "Google Photos/Photos from 2019";
    put(&from, &format!("{photos}/IMG_1.jpg"), "summer");
    put(
        &from,
        &format!("{photos}/IMG_1.jpg.supplemental-metadata.json"),
        &google("IMG_1.jpg", SUMMER, r#","favorited":true"#),
    );
    put(&from, &format!("{photos}/IMG_2.jpg"), "gone");
    put(
        &from,
        &format!("{photos}/IMG_2.jpg.json"),
        &google("IMG_2.jpg", SUMMER, r#","trashed":true"#),
    );
    put(&from, "Google Photos/Corsica/IMG_1.jpg", "summer");
    put(
        &from,
        "Google Photos/Corsica/metadata.json",
        r#"{"title":"Corsica, the sea"}"#,
    );
    // Two shots of one name and one month are both kept.
    for (folder, content) in [("a", "one"), ("b", "two")] {
        let place = format!("Google Photos/{folder}");
        put(&from, &format!("{place}/IMG_9.jpg"), content);
        put(
            &from,
            &format!("{place}/IMG_9.jpg.json"),
            &google("IMG_9.jpg", WINTER, ""),
        );
    }

    let first = bring(&node, &from, false);
    assert_eq!((&first["done"], &first["same"]), (&3.into(), &1.into()));
    assert_eq!(
        names(&node),
        [
            "Google Photos/2019/08/IMG_1.jpg",
            "Google Photos/2020/01/IMG_9 (2).jpg",
            "Google Photos/2020/01/IMG_9.jpg",
        ]
    );
    let (files, _) = crate::phone::shown(&node).expect("files");
    assert_eq!(files[0].modified_unix, SUMMER.unsigned_abs());
    let albums = albums::read(&node.store, &node.vault).expect("albums");
    let of: Vec<_> = albums.iter().map(|a| (&*a.name, a.photos.len())).collect();
    assert_eq!(of, [("", 1), ("a", 1), ("b", 1), ("Corsica, the sea", 1)]);

    let again = bring(&node, &from, false);
    assert_eq!((&again["done"], &again["same"]), (&0.into(), &4.into()));
    assert_eq!(names(&node).len(), 3);
}

/// A plain folder keeps its shape: two files alike that are no photos both
/// stay where they were, a photo there twice comes once, and links, system
/// files and hidden ones do not come.
#[test]
fn a_folder_keeps_its_shape_and_a_photo_comes_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Old disk");
    put(&from, "a/LICENSE", "the same");
    put(&from, "b/LICENSE", "the same");
    put(&from, "Lisbon/one.jpg", "photo");
    put(&from, "Lisbon/copy of one.jpg", "photo");
    put(&from, "Thumbs.db", "junk");
    put(&from, ".hidden/secret", "hidden");
    let far = bring(&node, &from, true);
    assert_eq!((&far["done"], &far["same"]), (&3.into(), &1.into()));
    assert_eq!(
        names(&node),
        [
            "Old disk/Lisbon/copy of one.jpg",
            "Old disk/a/LICENSE",
            "Old disk/b/LICENSE",
        ]
    );
    let albums = albums::read(&node.store, &node.vault).expect("albums");
    assert_eq!(albums.len(), 1);
    assert_eq!((&*albums[0].name, albums[0].photos.len()), ("Lisbon", 1));
    // Edited since, it comes beside the first and not over it.
    put(&from, "a/LICENSE", "another text");
    assert_eq!(bring(&node, &from, true)["done"], 1);
    assert!(names(&node).contains(&"Old disk/a/LICENSE (2)".to_owned()));
    let first = node.store.read_file("Old disk/a/LICENSE").expect("read");
    assert_eq!(first.expect("there"), b"the same");
}

/// The node's own files would put its keys in the account, and the folder
/// already synchronised everything twice; those of another node of this
/// machine stay out too. A link leads nowhere, and nothing is written where
/// the account keeps its own rules.
#[test]
fn red_team_an_import_reads_no_key_and_follows_no_link() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut node = node(&dir);
    let synced = dir.path().join("synced");
    put(&synced, "a.txt", "a");
    node.config.folder = Some(synced.clone());
    let look =
        |folder: &Path| Wanted::read(&node, folder.to_str().expect("text"), "", false).map(|_| ());
    for refused in [&*node.home, dir.path(), &synced, &node.home.join("store")] {
        assert!(look(refused).is_err(), "{} was read", refused.display());
    }
    let from = dir.path().join("from");
    put(&from, "photo.jpg", "photo");
    look(&from).expect("a folder of one's own");
    put(&from, "another/keystore.bin", "sealed");
    put(&from, "another/store/a", "a");
    let inside = from.join("another/store");
    assert!(look(&inside).is_err(), "the home of another node was read");
    let into = |into: &str| look_at(&node, &from, into);
    assert_eq!(into("").expect("look")["files"], 1, "a key would be sent");
    for kept in [".itsanas", ".itsanas/trash"] {
        assert!(into(kept).is_err(), "{kept} is the account's own");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&node.home, from.join("way in")).expect("link");
        std::os::unix::fs::symlink(node.home.join("config.toml"), from.join("c.txt"))
            .expect("link");
        assert_eq!(bring(&node, &from, false)["done"], 1);
        assert_eq!(names(&node), ["from/photo.jpg"]);
    }
}

/// What is in the trash is not "there already": the card wiped after the
/// import, the trash would have kept the only copy until it was emptied. One
/// of the same content comes back, whatever else has its size.
#[test]
fn red_team_a_photo_in_the_trash_comes_back_when_it_is_imported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Card");
    put(&from, "a.jpg", "photo");
    put(&from, "b.jpg", "other");
    bring(&node, &from, false);
    crate::freeing::delete_everywhere_all(&node, &["Card/a.jpg".to_owned()]).expect("trash");
    assert_eq!(names(&node), ["Card/b.jpg"]);
    let far = bring(&node, &from, false);
    assert_eq!((&far["done"], &far["same"]), (&1.into(), &1.into()));
    assert_eq!(names(&node), ["Card/a.jpg", "Card/b.jpg"]);
}

/// What cannot be read, a name no machine holds and an album refused are said,
/// and the files after them come in.
#[test]
fn red_team_one_bad_file_does_not_stop_the_others() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Card");
    // A name of white space only: there is no such album.
    put(&from, "\u{3000}/a.jpg", "photo");
    put(&from, "z.jpg", "last");
    #[cfg(unix)]
    put(&from, "b\\c.jpg", "a name of this system alone");
    let far = bring(&node, &from, true);
    let refused = 1 + usize::from(cfg!(unix));
    assert_eq!((&far["done"], &far["left"]), (&2.into(), &0.into()));
    assert_eq!(far["failed"], refused, "{far}");
    assert!(names(&node).contains(&"Card/z.jpg".to_owned()));

    let _one = lock(&ONE);
    let wanted = Wanted::read(&node, from.to_str().expect("text"), "", false).expect("wanted");
    let mut under = Under::begin(wanted).expect("begin");
    let bad = Item {
        source: Bytes::File(from.clone()),
        path: "Card/bad.jpg".to_owned(),
        size: 987_654,
        made: None,
        album: None,
        favourite: false,
        dated: false,
    };
    under.plan.items.insert(0, bad);
    under.go(&node, Instant::now() + STRETCH).expect("go");
    assert_eq!((under.failed.len(), under.done), (refused, 0));
    assert_eq!(under.next, under.plan.items.len());
}

/// An answer lost on the way is given again, and a wait too long is asked
/// again; what is in the account asks for no room.
#[test]
fn an_import_goes_on_past_a_lost_answer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Card");
    put(&from, "a.jpg", "photo");
    let done = bring(&node, &from, false);
    let one = lock(&ONE);
    let folder = from.to_str().expect("text");
    let again = import(&node, folder, "", (false, true)).expect("again");
    assert_eq!(again, done, "what it did is said again");
    let mut under =
        Under::begin(Wanted::read(&node, folder, "", false).expect("wanted")).expect("begin");
    drop(one);
    let account = Account::read(&node).expect("account");
    under.plan.items[0].size = u64::MAX;
    assert!(
        under.fits(&node, &account).is_err(),
        "no disk has this room"
    );
    let mut has = account;
    has.sizes.insert(u64::MAX);
    under.fits(&node, &has).expect("nothing to bring");

    let asked = std::cell::Cell::new(0);
    let answer = until_answered(
        || {
            asked.set(asked.get() + 1);
            if asked.get() < 3 {
                return Err(crate::desk::STILL.to_owned());
            }
            Ok(asked.get())
        },
        String::clone,
    );
    assert_eq!(answer, Ok(3));
    assert_eq!(
        until_answered(|| Err::<(), _>("no".to_owned()), String::clone),
        Err("no".to_owned())
    );
}

/// `files` in an archive, as Google makes them.
fn zipped(path: &Path, files: &[(&str, &str)]) {
    use std::io::Write as _;
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(path).expect("archive"));
    let how = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in files {
        archive.start_file(*name, how).expect("entry");
        archive.write_all(content.as_bytes()).expect("bytes");
    }
    archive.finish().expect("archive");
}

/// The parts of one export are read together without being unpacked: a photo
/// in one, what is said of it in another. What was downloaded beside them, and
/// another export when one of its parts was chosen, stay out. An archive that
/// is not Google's is a file like another.
#[test]
fn the_archives_of_google_are_read_where_they_are() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Downloads");
    let year = "Takeout/Google Photos/Photos from 2019";
    let first = from.join("takeout-20260101T000000Z-1-001.zip");
    zipped(
        &first,
        &[
            (&format!("{year}/IMG_1.jpg"), "summer"),
            ("Takeout/Google Photos/Corsica/IMG_1.jpg", "summer"),
        ],
    );
    let json = google("IMG_1.jpg", SUMMER, r#","favorited":true"#);
    zipped(
        &from.join("takeout-20260101T000000Z-1-002.zip"),
        &[
            (
                &format!("{year}/IMG_1.jpg.supplemental-metadata.json"),
                &json,
            ),
            (
                "Takeout/Google Photos/Corsica/metadata.json",
                r#"{"title":"Corsica"}"#,
            ),
        ],
    );
    zipped(
        &from.join("takeout-20250101T000000Z-001.zip"),
        &[
            (&format!("{year}/IMG_7.jpg"), "older"),
            (
                &format!("{year}/IMG_7.jpg.json"),
                &google("IMG_7.jpg", SUMMER, ""),
            ),
        ],
    );
    put(&from, "invoice.pdf", "beside");
    let far = bring(&node, &first, false);
    assert_eq!((&far["done"], &far["same"]), (&1.into(), &1.into()));
    assert_eq!(names(&node), ["Google Photos/2019/08/IMG_1.jpg"]);
    let content = node.store.read_file("Google Photos/2019/08/IMG_1.jpg");
    assert_eq!(content.expect("read").expect("there"), b"summer");
    let albums = albums::read(&node.store, &node.vault).expect("albums");
    let of: Vec<_> = albums.iter().map(|a| (&*a.name, a.photos.len())).collect();
    assert_eq!(of, [("", 1), ("Corsica", 1)]);
    // The folder: every export in it, and still nothing beside.
    assert_eq!(bring(&node, &from, false)["done"], 1);
    assert_eq!(names(&node).len(), 2);

    let plain = dir.path().join("Old disk");
    let own = plain.join("backup.zip");
    zipped(&own, &[("notes.txt", "notes")]);
    put(&plain, "a.txt", "a");
    assert_eq!(bring(&node, &plain, false)["done"], 2);
    assert!(names(&node).contains(&"Old disk/backup.zip".to_owned()));
    let refused = look_at(&node, &own, "");
    assert!(refused.is_err(), "{refused:?}");
}

/// An archive is somebody else's words: a name in it that leads out of it, and
/// a link, are left out.
#[test]
fn red_team_a_name_in_an_archive_leads_nowhere() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let path = dir.path().join("Downloads/takeout-001.zip");
    zipped(&path, &[]);
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).expect("archive"));
    let how = zip::write::SimpleFileOptions::default();
    for name in [
        "Takeout/a.jpg",
        "../b.jpg",
        "Takeout/../../c.jpg",
        "Takeout/.d.jpg",
    ] {
        archive.start_file(name, how).expect("entry");
        archive.write_all(name.as_bytes()).expect("bytes");
    }
    archive
        .add_symlink("Takeout/e.jpg", "/etc/passwd", how)
        .expect("link");
    archive.finish().expect("archive");
    let look = look_at(&node, &path, "").expect("look");
    assert_eq!((&look["files"], &look["left_out"]), (&1.into(), &4.into()));
    bring(&node, &path, false);
    assert_eq!(names(&node), ["Downloads/Takeout/a.jpg"]);
}

/// The photos of a part that does not open are in no other: brought in without
/// a word, the export would look whole. Sabotage: skip what does not open.
#[test]
fn red_team_a_damaged_part_of_an_export_is_said() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Downloads");
    let part = |at: u8| from.join(format!("takeout-20260101T000000Z-1-00{at}.zip"));
    for at in [1, 2] {
        let name = format!("Takeout/Google Photos/a/IMG_{at}.jpg");
        zipped(&part(at), &[(&name, "a photo")]);
    }
    let whole = std::fs::read(part(2)).expect("read");
    std::fs::write(part(2), &whole[..whole.len() / 2]).expect("cut");
    for asked in [from.clone(), part(1), part(2)] {
        let why = look_at(&node, &asked, "")
            .expect_err("half of it")
            .message();
        assert!(why.contains("1-002.zip is damaged"), "{why}");
    }
    // Another broken archive of the folder is nobody's part.
    std::fs::write(part(2), &whole).expect("whole");
    put(&from, "game.zip", "not an archive");
    put(&from, "a.jpg", "beside");
    let look = look_at(&node, &from, "").expect("look");
    assert_eq!((&look["files"], &look["beside"]), (&2.into(), &2.into()));
}

/// A project beside an unpacked export keeps its files and its shape, though
/// one of them has a title as the small files of Google have. Sabotage: skip
/// every `.json` of a folder of the archive.
#[test]
fn red_team_only_the_small_files_of_google_stay_out() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Old disk");
    put(&from, "a/IMG_1.jpg", "photo");
    put(&from, "a/IMG_1.jpg.json", &google("IMG_1.jpg", SUMMER, ""));
    put(&from, "a/notes.json", r#"{"k":1}"#);
    put(&from, "b/IMG_2.jpg", "cut over two archives");
    put(&from, "Project/config.json", r#"{"title":"x","k":1}"#);
    put(&from, "Project/readme.txt", "read me");
    bring(&node, &from, false);
    let names = names(&node);
    let with = |part: &str| names.iter().filter(|name| name.contains(part)).count();
    assert_eq!(names.len(), 5, "{names:?}");
    assert_eq!(with("/Project/"), 2, "{names:?}");
    assert_eq!((with("notes.json"), with("IMG_1.jpg.json")), (1, 0));
    let albums = albums::read(&node.store, &node.vault).expect("albums");
    let of: Vec<_> = albums.iter().map(|a| &*a.name).collect();
    assert_eq!(of, ["a", "b"]);
}

/// The sync goes on beside an import: a photo another machine sent to the same
/// name since the names were read is not replaced by it. Sabotage: write
/// whatever came there.
#[test]
fn red_team_an_import_does_not_replace_what_came_meanwhile() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("DCIM");
    put(&from, "a.jpg", "mine");
    let _one = lock(&ONE);
    let wanted = Wanted::read(&node, from.to_str().expect("text"), "", false).expect("wanted");
    let mut under = Under::begin(wanted).expect("begin");
    let mut account = Account::read(&node).expect("account");
    node.store
        .write_file("DCIM/a.jpg", b"theirs, longer")
        .expect("came");
    let item = under.plan.items[0].clone();
    assert!(under.take(&node, &mut account, &item).is_ok());
    let read = |path: &str| node.store.read_file(path).expect("read");
    assert_eq!(read("DCIM/a.jpg").expect("there"), b"theirs, longer");
    assert_eq!(read("DCIM/a (2).jpg").expect("there"), b"mine");
}

/// A look longer than its asker waits is given when asked again; a deliberate
/// one after it reads the folder afresh. Sabotage: refuse the second asker; or
/// look again from nothing.
#[test]
fn red_team_a_look_that_lasts_is_not_lost() {
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Card");
    put(&from, "a.jpg", "photo");
    let _one = lock(&ONE);
    let folder = from.to_str().expect("text");
    let wanted = Wanted::read(&node, folder, "", false).expect("wanted");
    let look = || import(&node, folder, "", (false, false));
    let mut done = Under::begin(wanted.clone()).expect("begin");
    done.unheard = true;
    {
        let mut busy = lock(&UNDER);
        *lock(&LOOKING) = Some(wanted);
        let why = look().expect_err("under way").message();
        assert!(why.contains(crate::desk::STILL), "{why}");
        *lock(&LOOKING) = None;
        let why = look().expect_err("another's").message();
        assert!(!why.contains(crate::desk::STILL), "{why}");
        *busy = Some(done);
    }
    put(&from, "b.jpg", "since");
    assert_eq!(look().expect("the one done")["files"], 1);
    assert_eq!(look().expect("a new one")["files"], 2);
}

/// What an old card does not give is named, at the look and at the end: it is
/// about to be wiped. Sabotage: count it with the system files.
#[cfg(unix)]
#[test]
fn red_team_a_folder_that_cannot_be_read_is_named() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let node = node(&dir);
    let from = dir.path().join("Card");
    put(&from, "a.jpg", "photo");
    put(&from, "bad/b.jpg", "photo");
    let bad = from.join("bad");
    let mode = |mode| std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(mode));
    mode(0).expect("closed");
    // Root reads it whatever it says.
    if std::fs::read_dir(&bad).is_ok() {
        return;
    }
    let look = look_at(&node, &from, "").expect("look");
    let far = bring(&node, &from, false);
    mode(0o700).expect("open");
    for said in [look, far] {
        assert_eq!(said["failed"], 1, "{said}");
        assert!(said["why"][0].as_str().expect("text").contains("bad"));
    }
}

/// The synchronised folder keeps a copy of each file too. Sabotage: count one.
#[test]
fn red_team_an_import_counts_the_copy_of_the_synchronised_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut node = node(&dir);
    let from = dir.path().join("Card");
    put(&from, "a.jpg", "photo");
    let wanted = Wanted::read(&node, from.to_str().expect("text"), "", false).expect("wanted");
    let mut under = Under::begin(wanted).expect("begin");
    let account = Account::read(&node).expect("account");
    under.plan.items[0].size = fs4::available_space(&node.home).expect("free") / 10 * 7;
    under.fits(&node, &account).expect("one copy fits");
    let synced = dir.path().join("synced");
    std::fs::create_dir_all(&synced).expect("folder");
    node.config.folder = Some(synced);
    node.bound_writes().expect("budget");
    let why = under
        .fits(&node, &account)
        .expect_err("two do not")
        .message();
    assert!(why.contains("synchronised folder"), "{why}");
}
