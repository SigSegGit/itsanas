//! Two accounts, or two machines of one, over real connections; what each
//! shows is read as its gallery reads it.

use std::net::SocketAddr;

use itsanas_net::PeerServer;
use itsanas_store::sharing;

use super::super::{answer, look_at, offered, stop, to_json};
use super::*;
use crate::phone::{album, photos};
use crate::testing::{hosting, member, serving, with_directory};

fn round(node: &Node) {
    let now = itsanas_discover::now_unix();
    crate::phone::sync_node(node, false, now)
        .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
}

/// Alice's machine, which answers, and Bob's phone, which dials.
struct Two {
    dir: tempfile::TempDir,
    door: PeerServer,
    alice: Node,
    words: String,
    bob: Node,
}

impl Two {
    fn new(coordinator: SocketAddr) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let home = |name: &str| dir.path().join(name);
        let (alice, words) = member(&home("alice"), coordinator, "alice", None, Some(&door));
        let (bob, _) = member(&home("bob"), coordinator, "bob", None, None);
        Self {
            dir,
            door,
            alice,
            words,
            bob,
        }
    }

    fn meet(&self, times: usize) {
        hosting(&self.door, &self.alice, |_| {
            (0..times).for_each(|_| round(&self.bob));
        });
    }

    /// Bob finds what Alice offers, and accepts it.
    fn accept(&self) -> String {
        look_at(&self.bob, "alice", itsanas_discover::now_unix()).expect("look");
        self.meet(1);
        let id = to_json(&self.bob).expect("json")["offers"][0]["id"]
            .as_str()
            .expect("an offer")
            .to_owned();
        answer(&self.bob, &id, true).expect("accept");
        self.meet(1);
        id
    }
}

fn write(node: &Node, path: &str, content: &[u8]) {
    node.store.write_file(path, content).expect("write");
    node.store.flush_segment().expect("flush");
}

/// Alice's photos of three days, on her phone's folder.
fn photo(day: u8) -> String {
    format!("Phone/Camera/IMG_2026010{day}_120000.jpg")
}

fn with_photos(node: &Node) {
    for day in 1..=3 {
        write(node, &photo(day), &[day; 40]);
    }
}

fn asks(node: &Node, asked: &Value) -> Value {
    let answer = album(node, &asked.to_string())
        .unwrap_or_else(|failure| panic!("{asked}: {}", failure.message()));
    serde_json::from_str(&answer).expect("json")
}

fn make(node: &Node, name: &str, paths: &[String]) -> String {
    let made = asks(
        node,
        &json!({ "do": "create", "name": name, "paths": paths }),
    );
    made["id"].as_str().expect("id").to_owned()
}

fn seen(node: &Node) -> Value {
    serde_json::from_str(&photos(node, 0).expect("photos")).expect("json")
}

/// The paths the gallery shows, and those of each album by its name.
fn shows(node: &Node) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let seen = seen(node);
    let path = |row: &Value| row[0].as_str().expect("path").to_owned();
    let all: Vec<String> = seen["photos"]
        .as_array()
        .expect("rows")
        .iter()
        .map(path)
        .collect();
    let albums = seen["albums"]
        .as_array()
        .expect("albums")
        .iter()
        .map(|row| {
            let of = row[2].as_array().expect("places").iter();
            let of = of.map(|at| {
                all[usize::try_from(at.as_u64().expect("place")).expect("small")].clone()
            });
            (row[1].as_str().expect("name").to_owned(), of.collect())
        });
    let albums = albums.collect();
    (all, albums)
}

fn listed(node: &Node) -> Vec<String> {
    let (files, _) = shown(node).expect("files");
    files.into_iter().map(|file| file.path).collect()
}

/// What a machine of the account hears of the other, both ways.
fn siblings(one: &Node, two: &Node) {
    for (from, to) in [(one, two), (two, one)] {
        serving(from, |at| {
            crate::daemon::sync_for_test(to, &at.to_string(), itsanas_policy::Scope::Everything);
        });
        itsanas_store::follow_edits(&to.store, &to.vault).expect("follow");
        settle(to).expect("settle");
    }
}

/// THE LOSS: Bob takes a photo out of the album Alice shares, and hers leaves
/// her phone's folder; or she sees every shared photo twice. What he adds is in
/// her album by itself, and nothing is stored a second time. Sabotages: delete
/// every file of that content; show the copies.
#[test]
fn red_team_a_shared_album_is_one_album_on_both_sides_and_takes_no_photo_of_anyones_own() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        let id = make(&two.alice, "Lisbon", &[photo(1), photo(2)]);
        let before = two.alice.store.blobs().addresses().expect("chunks").len();
        share(&two.alice, "lisbon", "bob", true).expect("share");
        assert_eq!(
            two.alice.store.blobs().addresses().expect("chunks").len(),
            before,
            "a photo of the album is stored twice"
        );
        two.accept();

        let (all, albums) = shows(&two.bob);
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(albums["Lisbon"], all, "the folder received is no album");

        // From his own photos, by the album he sees.
        write(&two.bob, "Phone/Camera/IMG_20260105_120000.jpg", b"bob");
        let theirs = seen(&two.bob)["albums"][0].clone();
        assert_eq!(theirs[3]["add"], true, "{theirs}");
        assert_eq!(theirs[3]["with"][0]["name"], "alice");
        asks(
            &two.bob,
            &json!({ "do": "add", "id": theirs[0], "paths": ["Phone/Camera/IMG_20260105_120000.jpg"] }),
        );
        assert_eq!(shows(&two.bob).0.len(), 3, "his photo is shown twice");
        two.meet(1);
        let (all, albums) = shows(&two.alice);
        assert_eq!(all.len(), 4, "{all:?}");
        assert_eq!(albums["Lisbon"].len(), 3, "{albums:?}");

        // Out of the album on his side: her photo stays where it was.
        let first = albums["Lisbon"].iter().find(|path| **path == photo(1));
        assert!(
            first.is_some(),
            "the copy is shown, not the photo: {albums:?}"
        );
        let (_, his) = shows(&two.bob);
        let out = his["Lisbon"].last().expect("the oldest").clone();
        asks(
            &two.bob,
            &json!({ "do": "remove", "id": theirs[0], "paths": [out] }),
        );
        two.meet(1);
        let (all, albums) = shows(&two.alice);
        assert!(all.contains(&photo(1)), "her own photo went: {all:?}");
        assert_eq!(albums["Lisbon"].len(), 2, "{albums:?}");

        // Hers taken out goes from his album, and comes back when added again.
        asks(
            &two.alice,
            &json!({ "do": "remove", "id": id, "paths": [photo(2)] }),
        );
        two.meet(1);
        assert_eq!(shows(&two.bob).1["Lisbon"].len(), 1);
        asks(
            &two.alice,
            &json!({ "do": "add", "id": id, "paths": [photo(2)] }),
        );
        two.meet(1);
        assert_eq!(shows(&two.bob).1["Lisbon"].len(), 2);
        assert_eq!(shows(&two.alice).1["Lisbon"].len(), 2);
    });
}

/// THE LOSS: a share ends, by either side or with the album, and photos vanish
/// from a gallery. Sabotage: keep the share when its album is deleted.
#[test]
fn red_team_an_album_shared_no_more_or_deleted_leaves_everybody_their_photos() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        make(&two.alice, "Lisbon", &[photo(1), photo(2)]);
        share(&two.alice, "Lisbon", "bob", false).expect("share");
        let id = two.accept();
        stop(&two.bob, &id).expect("stop");
        two.meet(1);
        for node in [&two.alice, &two.bob] {
            assert_eq!(
                shows(node).1["Lisbon"].len(),
                2,
                "the album went with the share"
            );
        }

        // Shared again: the same album, at the same place there.
        share(&two.alice, "Lisbon", "bob", false).expect("again");
        two.accept();
        let (all, albums) = shows(&two.bob);
        assert_eq!((all.len(), albums.len()), (2, 1), "{all:?} {albums:?}");

        let album = seen(&two.alice)["albums"][0][0].clone();
        asks(&two.alice, &json!({ "do": "delete", "id": album }));
        two.meet(2);
        let (all, albums) = shows(&two.alice);
        assert_eq!(all, [photo(3), photo(2), photo(1)]);
        assert!(albums.is_empty(), "{albums:?}");
        assert_eq!(
            listed(&two.alice).len(),
            3,
            "the copies of the album stayed"
        );
        let (all, albums) = shows(&two.bob);
        assert_eq!(
            (all.len(), albums["Lisbon"].len()),
            (2, 2),
            "Bob's went with it"
        );
        let shares = Shares::read(&two.alice.store, &two.alice.vault).expect("shares");
        assert_eq!(
            shares.standing().count(),
            0,
            "still shared, and shown nowhere"
        );

        // His album deleted, the photos are still his.
        let his = seen(&two.bob)["albums"][0][0].clone();
        asks(&two.bob, &json!({ "do": "delete", "id": his }));
        let (all, albums) = shows(&two.bob);
        assert_eq!((all.len(), albums.len()), (2, 0), "{all:?} {albums:?}");
    });
}

/// THE LOSS: what an account may only look at changes on one side alone, or a
/// file of the folder is offered to be cleared out. Sabotages: let it be
/// changed; list the folder with the duplicates.
#[test]
fn red_team_an_album_to_look_at_is_changed_by_its_owner_and_never_cleared_out() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        make(&two.alice, "Lisbon", &[photo(1), photo(2)]);
        share(&two.alice, "Lisbon", "bob", false).expect("share");
        two.accept();
        write(&two.bob, "Phone/Camera/IMG_20260101_120000.jpg", &[1; 40]);
        let his = seen(&two.bob)["albums"][0].clone();
        assert_eq!(his[3]["add"], false, "{his}");
        for what in ["add", "remove"] {
            let asked = json!({ "do": what, "id": his[0], "paths": [photo(1)] });
            assert!(album(&two.bob, &asked.to_string()).is_err(), "{what}");
        }
        assert!(
            share(&two.bob, "Lisbon", "alice", true).is_err(),
            "given further"
        );
        for node in [&two.alice, &two.bob] {
            let found = crate::duplicates::duplicates(node).expect("duplicates");
            assert!(found.duplicates.is_empty(), "{:?}", found.duplicates);
        }
        let alike: Value =
            serde_json::from_str(&crate::phone::alike(&two.alice, 0).expect("alike"))
                .expect("json");
        assert_eq!(alike["unseen"].as_array().map(Vec::len), Some(1), "{alike}");

        // Deleted from the gallery, it goes from the album too.
        let rows = seen(&two.alice);
        let at = rows["photos"].as_array().expect("rows").iter();
        let at = at
            .map(|row| row[0].clone())
            .position(|path| path == photo(1).as_str());
        let also = rows["also"].as_array().expect("also").iter();
        let also = also.filter(|row| row[0].as_u64() == at.map(|at| at as u64));
        let also: Vec<_> = also
            .flat_map(|row| row[1].as_array().expect("paths").clone())
            .collect();
        assert_eq!(also, [json!("Albums/Lisbon/IMG_20260101_120000.jpg")]);
    });
}

/// THE LOSS: two machines of one account share one album at once, and the other
/// account is asked twice and gets every photo twice; or a machine that knows
/// no shared album adds a photo to it, seen by nobody. Sabotages: draw the id
/// of a share; leave the photos put in one by one.
#[test]
fn red_team_two_machines_that_share_an_album_at_once_share_it_once() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        let id = make(&two.alice, "Lisbon", &[photo(1), photo(2)]);
        let other = two.dir.path().join("other");
        let (other, _) = member(&other, coordinator, "alice", Some(&two.words), None);
        siblings(&two.alice, &other);
        share(&two.alice, "Lisbon", "bob", true).expect("share");
        share(&other, "Lisbon", "bob", true).expect("share");
        asks(
            &other,
            &json!({ "do": "rename", "id": id, "name": "Porto" }),
        );
        siblings(&two.alice, &other);
        siblings(&two.alice, &other);
        for node in [&two.alice, &other] {
            let shares = Shares::read(&node.store, &node.vault).expect("shares");
            assert_eq!(shares.standing().count(), 1, "shared twice");
            assert_eq!(listed(node).len(), 5, "{:?}", listed(node));
            let (all, albums) = shows(node);
            assert_eq!((all.len(), albums["Porto"].len()), (3, 2), "{albums:?}");
        }

        // As an older release does: the photo, and no file.
        let third = shown(&other).expect("files").0;
        let third = third
            .iter()
            .find(|file| file.path == photo(3))
            .expect("the photo");
        let row = BTreeSet::from([albums::print(&third.content_hash)]);
        albums::add(&other.store, &other.vault, &id, &row).expect("add");
        siblings(&two.alice, &other);
        assert_eq!(listed(&two.alice).len(), 6);
        two.accept();
        assert_eq!(shows(&two.bob).0.len(), 3);
        let left = albums::read(&two.alice.store, &two.alice.vault).expect("albums");
        assert!(
            left[0].photos.is_empty(),
            "put in the folder and still waiting"
        );
    });
}

/// THE LOSS: the photo of an album leaves its first place, or is edited by one
/// of the two, and it vanishes from a gallery or one side keeps the old one.
/// An album holds what it was given. Sabotage: show none of a shared folder.
#[test]
fn red_team_a_photo_deleted_or_edited_beside_its_album_is_lost_to_nobody() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        make(&two.alice, "Lisbon", &[photo(1), photo(2)]);
        share(&two.alice, "Lisbon", "bob", true).expect("share");
        two.accept();

        // In her files, the first place alone.
        crate::freeing::delete_everywhere_all(&two.alice, &[photo(1)]).expect("delete");
        // Edited, her own is another photo; the album keeps the one it has.
        write(&two.alice, &photo(2), b"cropped");
        let (all, albums) = shows(&two.alice);
        let copy = |day: u8| format!("Albums/Lisbon/IMG_2026010{day}_120000.jpg");
        assert_eq!(albums["Lisbon"], [copy(2), copy(1)], "{all:?}");
        assert!(all.contains(&photo(2)) && all.contains(&copy(1)), "{all:?}");

        // Edited in the album by the other: both have that one, and hers stays.
        write(
            &two.bob,
            "Shared/alice/Lisbon/IMG_20260101_120000.jpg",
            b"brighter",
        );
        two.meet(2);
        for (node, path) in [
            (&two.alice, copy(1)),
            (
                &two.bob,
                "Shared/alice/Lisbon/IMG_20260101_120000.jpg".to_owned(),
            ),
        ] {
            let now = node.store.read_file(&path).expect("read").expect("here");
            assert_eq!(now, b"brighter", "{path}");
            assert_eq!(shows(node).1["Lisbon"].len(), 2);
        }
        assert!(listed(&two.alice).contains(&photo(2)));
    });
}

/// Files chosen anywhere go as one small folder, under names the other side can
/// hold, and nothing is written over. Sabotage: name a second one as the first.
#[test]
fn red_team_files_sent_keep_their_content_whatever_they_are_called() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        write(&two.alice, "Work/a.pdf", b"work");
        write(&two.alice, "Home/A.pdf", b"home");
        write(&two.alice, "Home/Tax/2026.pdf", b"tax");
        let paths = |all: &[&str]| {
            all.iter()
                .map(|path| (*path).to_owned())
                .collect::<Vec<_>>()
        };
        let chosen = paths(&["Work/a.pdf", "Home/A.pdf", "Home/Tax"]);
        assert!(send(&two.alice, &paths(&["Work/none.pdf"]), "bob", "").is_err());
        assert!(send(&two.alice, &chosen, "nobody-here", "").is_err());
        assert_eq!(
            listed(&two.alice).len(),
            3,
            "written before it could be sent"
        );
        send(&two.alice, &chosen, "bob", "").expect("send");
        let again = send(&two.alice, &chosen, "bob", "").expect("again");
        assert!(again.contains("already"), "{again}");
        two.accept();
        let mut got: Vec<(String, Vec<u8>)> = Vec::new();
        for path in listed(&two.bob) {
            let content = two.bob.store.read_file(&path).expect("read").expect("here");
            got.push((path, content));
        }
        let mut contents: Vec<&[u8]> = got.iter().map(|(_, content)| &content[..]).collect();
        contents.sort_unstable();
        assert_eq!(contents, [&b"home"[..], b"tax", b"work"], "{got:?}");
        assert!(
            got.iter()
                .all(|(path, _)| path.starts_with("Shared/alice/a +2/")),
            "{got:?}"
        );
        assert!(
            got.iter().any(|(path, _)| path.ends_with("/Tax/2026.pdf")),
            "{got:?}"
        );
        assert!(shows(&two.bob).1.is_empty(), "three papers are an album");
        let sent = to_json(&two.alice).expect("json")["shares"][0].clone();
        assert_eq!(
            (&sent["folder"], &sent["may_edit"]),
            (&json!("Sent/bob/a +2"), &json!(false))
        );
    });
}

/// A name no system can hold, two photos of one name, and a Live Photo.
#[test]
fn an_album_of_any_name_and_any_photos_has_a_folder() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        write(&two.alice, "a/IMG_1.HEIC", b"one");
        write(&two.alice, "a/IMG_1.MOV", b"one moves");
        write(&two.alice, "b/IMG_1.HEIC", b"two");
        let all = ["a/IMG_1.HEIC".to_owned(), "b/IMG_1.HEIC".to_owned()];
        for name in ["CON", "AC/DC: 100%.", "\u{e9}t\u{e9}"] {
            make(&two.alice, name, &all);
            share(&two.alice, name, "bob", false).expect(name);
        }
        let of = |folder: &str| {
            let files = listed(&two.alice);
            files.iter().filter(|path| path.starts_with(folder)).count()
        };
        assert_eq!(of("Albums/"), 9, "{:?}", listed(&two.alice));
        assert_eq!(of("Albums/AC_DC_ 100%"), 3);
        assert_eq!(shows(&two.alice).0.len(), 2, "{:?}", shows(&two.alice));
        assert!(share(&two.alice, FAVOURITES, "bob", false).is_err());
        assert!(
            share(&two.alice, "CON", "alice", false).is_err(),
            "with oneself"
        );
        make(&two.alice, "Nothing", &[]);
        assert!(share(&two.alice, "Nothing", "bob", false).is_err());
    });
}

/// A phone answers no call: it hears of an offer from the machine that did, and
/// answers for the account. THE ATTACK: an account that offers and withdraws
/// without end fills the log. Sabotage: count none.
#[test]
fn red_team_an_offer_heard_by_one_machine_shows_on_the_phone_once_and_costs_little() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        make(&two.alice, "Lisbon", &[photo(1)]);
        share(&two.alice, "Lisbon", "bob", true).expect("share");
        look_at(&two.bob, "alice", itsanas_discover::now_unix()).expect("look");
        two.meet(1);
        let now = itsanas_store::now_unix();
        offered::tell(&two.bob, now).expect("tell");

        let home = two.dir.path().join("phone");
        let phrase = two.bob.user.master().to_recovery_phrase().expect("phrase");
        let (phone, _) = member(&home, coordinator, "bob", Some(&phrase), None);
        siblings(&two.bob, &phone);
        let fresh = offered::fresh(&phone).expect("fresh");
        assert_eq!((fresh.len(), &fresh[0]["folder"]), (1, &json!("Lisbon")));
        assert!(
            offered::fresh(&phone).expect("fresh").is_empty(),
            "said twice"
        );
        let id = fresh[0]["id"].as_str().expect("id");
        answer(&phone, id, true).expect("accept on the phone");
        siblings(&two.bob, &phone);
        two.meet(1);
        assert_eq!(shows(&two.bob).1["Lisbon"].len(), 1);
        for node in [&two.bob, &phone] {
            let left = sharing::offered(&node.store, &node.vault).expect("offered");
            assert!(left.is_empty(), "answered, and still told");
        }

        // Offers that come and go.
        let mut notes = itsanas_node::sharing::notes::Notes::load(&two.bob.home);
        for turn in 0..100_u8 {
            notes.offers.clear();
            let offer = itsanas_node::sharing::notes::Offer {
                share: sharing::ShareId::from_bytes([turn; 16]),
                account: itsanas_crypto::UserId::from_bytes([9; 32]),
                name: "mallory".to_owned(),
                folder: "x".to_owned(),
                may_edit: false,
            };
            assert!(notes.offered(offer));
            notes.save(&two.bob.home).expect("save");
            offered::tell(&two.bob, now).expect("tell");
        }
        let left = sharing::offered(&two.bob.store, &two.bob.vault).expect("offered");
        assert!(left.is_empty(), "{} told past the day's share", left.len());
        notes.offers.clear();
        notes.save(&two.bob.home).expect("save");
        offered::tell(&two.bob, now + 2 * 86_400).expect("tell");
        assert_eq!(offered::told(&two.bob, now).len(), 0);
    });
}

/// An offer the machine that heard it told the others of, and then that machine
/// is lost: withdrawn, or silent for a month. The others show it no more, and
/// the word a withdrawn one left goes from the account. Sabotages: show it
/// whoever told it; show what a machine silent for a month told; leave its word;
/// say again nothing of what this machine heard too.
#[test]
fn red_team_an_offer_told_by_a_machine_that_is_lost_does_not_stay_for_ever() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        make(&two.alice, "Lisbon", &[photo(1)]);
        share(&two.alice, "Lisbon", "bob", true).expect("share");
        look_at(&two.bob, "alice", itsanas_discover::now_unix()).expect("look");
        two.meet(1);
        let now = itsanas_store::now_unix();
        offered::tell(&two.bob, now).expect("tell");
        let mut other = sharing::offered(&two.bob.store, &two.bob.vault).expect("offered")[0]
            .share
            .clone();
        other.id = sharing::ShareId::from_bytes([7; 16]);
        "Rome".clone_into(&mut other.folder);
        sharing::tell_offered(&two.bob.store, &two.bob.vault, other.id, Some(&other))
            .expect("tell");
        let phrase = two.bob.user.master().to_recovery_phrase().expect("phrase");
        let home = two.dir.path().join("phone");
        let (phone, _) = member(&home, coordinator, "bob", Some(&phrase), None);
        siblings(&two.bob, &phone);
        let teller = two.bob.store.device_id();
        let row = itsanas_coord::protocol::EnrolledDevice {
            device: teller,
            pledged_bytes: 0,
            silent_for: Some(0),
            address: None,
        };
        phone.remember_listed(&[row], now).expect("listed");
        let shown = |days: u64| offered::told(&phone, now + days * 86_400).len();
        assert_eq!(shown(0), 2);
        assert_eq!(shown(20), 2, "a machine off for a holiday");
        assert_eq!(shown(40), 0, "told by a machine silent for a month");
        offered::forget_lost(&phone, now).expect("forget");
        assert_eq!(shown(0), 2, "it came back");

        phone
            .store
            .withdraw(Some(&phone.vault), &teller, &[], now, true)
            .expect("withdraw");
        assert_eq!(shown(0), 0, "told by a machine that was withdrawn");
        let left = || sharing::offered(&phone.store, &phone.vault).expect("offered");
        offered::forget_lost(&phone, now).expect("forget");
        assert_eq!(left().len(), 2, "no time for another machine to say it");
        // This one heard one of the two itself.
        let mut notes = itsanas_node::sharing::notes::Notes::load(&two.bob.home);
        notes.states.clear();
        notes.save(&phone.home).expect("save");
        offered::forget_lost(&phone, now).expect("forget");
        assert_eq!(shown(0), 1, "an offer that stands is lost with one machine");
        offered::forget_lost(&phone, now + 31 * 86_400).expect("forget");
        assert_eq!(
            left().len(),
            1,
            "a lost machine's word stays in the account"
        );
    });
}

/// A machine with a limit holds none of the photos, and shares them all the
/// same; what is typed, clicked or tapped does one thing.
#[test]
fn an_album_is_shared_from_a_machine_that_holds_none_of_its_photos() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        let other = two.dir.path().join("other");
        let (other, _) = member(&other, coordinator, "alice", Some(&two.words), None);
        for segment in two.alice.store.segments().expect("segments") {
            other.vault.put_segment(&segment).expect("host");
        }
        make(&other, "Lisbon", &[photo(1), photo(2)]);
        let mut config = other.config.clone();
        let ask = |form: &[(&str, &str)]| crate::desk::Ask::new("shared.save", form);
        let form = [
            ("action", "album"),
            ("album", "Lisbon"),
            ("name", "bob"),
            ("can_add", "true"),
        ];
        let shown_there = ask(&form)
            .answer_for_tests(&other, &mut config)
            .expect("share");
        assert!(shown_there.contains("Albums/Lisbon"), "{shown_there}");
        assert_eq!(listed(&other).len(), 5);
        let form = [("action", "files"), ("paths", &*photo(3)), ("name", "bob")];
        ask(&form)
            .answer_for_tests(&other, &mut config)
            .expect("send");

        let phone = |asked: Value| {
            let answer = crate::phone::shared(&other, &asked.to_string());
            serde_json::from_str::<Value>(&answer.expect("answer")).expect("json")
        };
        let all = phone(json!({ "do": "list" }));
        assert_eq!(all["shares"].as_array().map(Vec::len), Some(2), "{all}");
        for share in all["shares"].as_array().expect("shares") {
            phone(json!({ "do": "stop", "id": share["id"] }));
        }
        assert_eq!(phone(json!({ "do": "fresh" })), json!({ "offers": [] }));
        assert_eq!(phone(json!({ "do": "list" }))["shares"], json!([]));
        assert_eq!(listed(&other).len(), 6, "stopped, and files went");
        assert_eq!(shows(&other).0.len(), 3);
    });
}

/// Deleting one's own photo reaches the album one made of it, and nothing that
/// is somebody else's too: what was sent to them, a folder they share, or one
/// shared as it is. Sabotage: count every shared copy as the photo's.
#[test]
fn red_team_a_photo_deleted_in_the_gallery_takes_nothing_from_anybody() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        send(&two.alice, &[photo(1)], "bob", "").expect("send");
        two.accept();
        write(&two.alice, "Family/same.jpg", &[2; 40]);
        super::super::give(&two.alice, "Family", "bob", true).expect("share");
        make(&two.alice, "Lisbon", &[photo(3)]);
        share(&two.alice, "Lisbon", "bob", true).expect("share");

        let seen = seen(&two.alice);
        let also: Vec<&str> = seen["also"]
            .as_array()
            .expect("rows")
            .iter()
            .flat_map(|row| row[1].as_array().expect("paths"))
            .map(|path| path.as_str().expect("path"))
            .collect();
        assert_eq!(also, ["Albums/Lisbon/IMG_20260103_120000.jpg"]);

        crate::freeing::delete_everywhere_all(&two.alice, &[photo(1)]).expect("delete");
        two.meet(2);
        let there = listed(&two.bob);
        assert!(
            there.iter().any(|path| path.ends_with("0101_120000.jpg")),
            "{there:?}"
        );
    });
}

/// A photo whose one place is the shared album, as one the other added, is kept
/// among the account's own when it is taken out. One the account has elsewhere
/// is not named twice. Sabotage: ask nobody whether it is elsewhere.
#[test]
fn red_team_a_photo_that_is_only_in_a_shared_album_is_kept_when_taken_out() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        with_photos(&two.alice);
        let id = make(&two.alice, "Lisbon", &[photo(1)]);
        share(&two.alice, "Lisbon", "bob", true).expect("share");
        write(&two.alice, "Albums/Lisbon/theirs.jpg", b"by bob");
        let paths = [photo(1), "Albums/Lisbon/theirs.jpg".to_owned()];
        asks(
            &two.alice,
            &json!({ "do": "remove", "id": id, "paths": paths }),
        );
        let (all, albums) = shows(&two.alice);
        assert!(albums["Lisbon"].is_empty(), "{albums:?}");
        assert!(all.contains(&"Photos/theirs.jpg".to_owned()), "{all:?}");
        let kept = two.alice.store.read_file("Photos/theirs.jpg");
        assert_eq!(kept.expect("read").as_deref(), Some(b"by bob".as_slice()));
        let twice = all.iter().filter(|path| path.ends_with("0101_120000.jpg"));
        assert_eq!(twice.count(), 1, "{all:?}");
    });
}

/// THE LOSS: a photo of an album somebody was given goes into a private folder,
/// and the album's copy of it is still in the account. Sabotage: `take` that
/// leaves `also`; or without `leave_albums`.
#[test]
fn red_team_a_photo_that_goes_private_leaves_the_albums_too() {
    with_directory(|coordinator, _| {
        let two = Two::new(coordinator);
        let node = &two.alice;
        with_photos(node);
        make(node, "Lisbon", &[photo(1), photo(2)]);
        share(node, "Lisbon", "bob", true).expect("share");
        let content = |path: &str| node.store.stat(path).expect("read").expect("there");
        let content = content(&photo(1)).content_hash;
        let door = |ask: &crate::desk::Ask| ask.look(node);
        let copies = crate::private::Copies::of(&door, &[&photo(1)]).expect("read");
        assert!(copies.stay.is_empty(), "{copies:?}");
        assert!(copies.with.contains("bob"), "{copies:?}");
        let open = crate::private::create(&door, "a", false, "un mot bien long").expect("made");
        let moves = [(photo(1), "a.jpg".to_owned())];
        assert_eq!(open.take(&door, &moves).expect("moved").done, 1);
        let files = itsanas_store::catalogue(&node.store, &node.vault).expect("read");
        let left = files.files.iter().find(|file| file.content_hash == content);
        assert!(left.is_none(), "still at {left:?}");
        let mine = itsanas_store::albums::print(&content);
        for album in itsanas_store::albums::read(&node.store, &node.vault).expect("albums") {
            assert!(!album.photos.contains(&mine), "still in an album");
        }
    });
}
