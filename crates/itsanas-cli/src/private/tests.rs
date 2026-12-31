use super::*;
use crate::node::Node;

const PASSWORD: &str = "un mot bien long";

fn node() -> (tempfile::TempDir, Node) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (node, _) = Node::create(&dir.path().join("node"), "a passphrase", "a").expect("create");
    (dir, node)
}

fn files(open: &Open, door: Door<'_>) -> Vec<(String, bool)> {
    let files = open.files(door).expect("files");
    let row = |file: File| (file.name, file.trashed.is_some());
    files.into_iter().map(row).collect()
}

fn whole(open: &Open, door: Door<'_>, name: &str) -> Vec<u8> {
    let files = open.files(door).expect("files");
    let file = files.iter().find(|file| file.name == name).expect("there");
    let mut clear = Vec::new();
    while (clear.len() as u64) < file.size {
        clear.extend(open.read(door, file, clear.len() as u64).expect("part"));
    }
    clear
}

/// In, seen, renamed, trashed, restored, out: what a person does, and the
/// account never shows a name of it. Sabotage: the names left in the paths; or
/// `take` without its delete.
#[test]
fn red_team_a_file_goes_into_a_private_folder_and_comes_out_as_it_was() {
    let (_dir, node) = node();
    let film: Vec<u8> = (0..=250u8).cycle().take(3 * 1024 * 1024 + 17).collect();
    node.store
        .write_file("Vacances/film.mp4", &film)
        .expect("write");
    node.store
        .write_file("Vacances/été.txt", b"")
        .expect("write");
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "Papiers", false, PASSWORD).expect("made");
    let chosen = expand(&door, "Vacances/").expect("files");
    let moved = open.take(&door, &chosen).expect("moved");
    assert_eq!((moved.done, moved.failed.len()), (2, 0), "{moved:?}");
    let listed = itsanas_store::catalogue(&node.store, &node.vault).expect("read");
    assert!(listed.files.is_empty(), "still in the account");
    for (path, entry) in node.store.entries().expect("entries") {
        assert!(!path.contains("film"), "{path}");
        assert_ne!(entry.size, film.len() as u64, "in clear");
    }
    assert_eq!(whole(&open, &door, "Vacances/film.mp4"), film);
    let of = |name: &str| {
        let files = open.files(&door).expect("files");
        files
            .into_iter()
            .find(|file| file.name == name)
            .expect("there")
    };
    let part = open.read(&door, &of("Vacances/film.mp4"), 2_000_003);
    assert_eq!(part.expect("part")[..9], film[2_000_003..][..9]);

    // The same name twice is two files.
    node.store.write_file("film.mp4", b"other").expect("write");
    let twice = [("film.mp4".to_owned(), "Vacances/film.mp4".to_owned())];
    assert_eq!(open.take(&door, &twice).expect("moved").done, 1);
    assert_eq!(whole(&open, &door, "Vacances/film (2).mp4"), b"other");

    let film_file = of("Vacances/film.mp4");
    open.rename(&door, &[(film_file, "vu.mp4".to_owned())], Some(5))
        .expect("trashed");
    assert!(files(&open, &door).contains(&("vu.mp4".to_owned(), true)));
    open.rename(&door, &[(of("vu.mp4"), "vu.mp4".to_owned())], None)
        .expect("restored");
    let back = [(of("vu.mp4"), "Films/vu.mp4".to_owned())];
    assert_eq!(open.give_back(&door, &back).expect("moved").done, 1);
    assert_eq!(
        node.store.read_file("Films/vu.mp4").expect("read"),
        Some(film)
    );
    assert_eq!(files(&open, &door).len(), 2);

    // Not over a file the account has, nor among its own.
    for to in ["Films/vu.mp4", ".itsanas/x"] {
        let back = [(of("Vacances/été.txt"), to.to_owned())];
        let moved = open.give_back(&door, &back).expect("answered");
        assert_eq!((moved.done, moved.failed.len()), (0, 1), "{to}");
    }
    assert_eq!(files(&open, &door).len(), 2, "one was lost");
}

/// A name that does not fit is said before anything is sealed or deleted.
/// Sabotage: seal the names one by one as the files go.
#[test]
fn red_team_a_name_too_long_to_seal_is_refused_before_anything_is_removed() {
    let (_dir, node) = node();
    let long = format!("{}/{}.txt", "d".repeat(200), "é".repeat(100));
    let longer = [long.as_str(), &long, &long].join("/");
    node.store.write_file("a.txt", b"a").expect("write");
    node.store.write_file("b.txt", b"b").expect("write");
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "a", false, PASSWORD).expect("made");
    let files = [
        ("a.txt".to_owned(), "a.txt".to_owned()),
        ("b.txt".to_owned(), longer),
    ];
    assert!(open.take(&door, &files).is_err());
    assert!(open.files(&door).expect("files").is_empty());
    assert!(node.store.stat("a.txt").expect("read").is_some(), "deleted");
}

/// The account open is not the folder open: nothing changes a folder without
/// having opened it, and none of the doors reads or writes another file.
/// Sabotage: `opened` without its proof; or `private_path` that takes any.
#[test]
fn red_team_a_program_that_asks_cannot_change_a_folder_it_did_not_open() {
    let (_dir, node) = node();
    node.store.write_file("notes.txt", b"mine").expect("write");
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "Papiers", false, PASSWORD).expect("made");
    let other = create(&door, "Autre", false, PASSWORD).expect("made");
    let moves = [("notes.txt".to_owned(), "notes.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    let path = open.files(&door).expect("files")[0].paths[0].clone();
    let id = id_text(open.id());
    let key = BASE64.encode([1; 32]);
    let forged = other.key.lock("mine now", params()).expect("lock");
    for proof in [None, Some(other.key.proof())] {
        let proof = proof.map_or_else(String::new, |proof| BASE64.encode(proof.expose()));
        for (what, told) in [
            ("private.delete", json!({ "paths": [path] })),
            ("private.rename", json!({ "moves": [] })),
            (
                "private.back",
                json!({ "files": [{ "path": path, "to": "x", "key": key }] }),
            ),
            (
                "private.lock",
                json!({ "title": "x", "lock": BASE64.encode(&forged) }),
            ),
        ] {
            let mut told = told;
            told["proof"] = proof.clone().into();
            let ask = Ask::new(what, &[("id", &id)]).with_unsaid(Unsaid::new(&told));
            assert!(door(&ask).is_err(), "{what} without the folder's key");
        }
    }
    // Opened, one folder reaches no file of another.
    let theirs = other.ask("private.delete", &[], json!({ "paths": [path] }));
    assert!(door(&theirs).is_err(), "another folder's file was deleted");
    node.store.write_file("clear.txt", b"mine").expect("write");
    for what in ["private-open", "private-part"] {
        let ask = Ask::new(what, &[("path", "clear.txt"), ("from", "0")]);
        assert!(door(&ask).is_err(), "{what} reads any file");
    }
    for word in ["../keystore.bin", "/etc/passwd", ""] {
        assert!(staged(&node.home, word).is_err(), "{word}");
    }
    let name = |of: &Open| of.sealed_path(&[9; 16], "x", None, 1).expect("a path");
    let forged = json!({ "from": "clear.txt", "to": name(&open), "key": key });
    let done = other.ask("private.take", &[], json!({ "files": [forged] }));
    let done: Value = serde_json::from_str(&door(&done).expect("answered")).expect("json");
    assert_eq!(done["done"], 0, "a file put in another folder");
    let word = "a".repeat(32);
    let staged = staged(&node.home, &word).expect("place");
    std::fs::write(&staged, b"sealed").expect("staged");
    let path = name(&open);
    let form = [("path", path.as_str()), ("staged", &word)];
    assert!(door(&other.ask("private.put", &form, json!({}))).is_err());
    assert_eq!(whole(&open, &door, "notes.txt"), b"mine");
    assert_eq!(open.files(&door).expect("files").len(), 1);
}

/// A film takes a while to be sealed: an answer waited for less long says that
/// it failed, and it is sent twice.
#[test]
fn a_file_put_in_a_folder_is_waited_for() {
    let quick = Ask::new("private", &[]).waits();
    for what in ["private.put", "private.take", "private.back"] {
        assert!(Ask::new(what, &[]).waits() > quick, "{what}");
    }
}

/// Another password: the old one opens the folder no more here, and what is in
/// it is as it was. Sabotage: `set_lock` that keeps the old one.
#[test]
fn red_team_a_password_changed_is_the_only_one() {
    let (_dir, node) = node();
    node.store.write_file("notes.txt", b"mine").expect("write");
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "Papiers", false, PASSWORD).expect("made");
    let moves = [("notes.txt".to_owned(), "notes.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    let next = open.change(&door, "Autres", true, Some("un second mot"));
    assert!(next.expect("changed").hidden);
    let (folders, _) = all(&door).expect("folders");
    assert_eq!(folders.len(), 1);
    assert!(folders[0].is_hidden(), "its title is still told");
    assert!(folders[0].open(PASSWORD).is_none(), "the old one opens it");
    let open = folders[0].open("un second mot").expect("the new one");
    assert_eq!(open.title, "Autres");
    assert_eq!(whole(&open, &door, "notes.txt"), b"mine");
    for short in ["123", &"a".repeat(200)] {
        assert!(open.change(&door, "a", false, Some(short)).is_err());
    }
}

/// Open here while another machine changes its password, a folder given another
/// title would have the old password open it again, and the new one no more.
/// Sabotage: `change` without `still`.
#[test]
fn red_team_a_folder_open_elsewhere_does_not_bring_the_old_password_back() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    let here = create(&door, "Papiers", false, PASSWORD).expect("made");
    let there = here.clone();
    let there = there.change(&door, "Papiers", false, Some("un second mot"));
    let there = there.expect("changed");
    assert!(here.change(&door, "Autre titre", true, None).is_err());
    let (folders, _) = all(&door).expect("folders");
    assert!(folders[0].open("un second mot").is_some());
    assert!(folders[0].open(PASSWORD).is_none(), "the old one is back");
    there
        .change(&door, "Autre titre", true, None)
        .expect("changed");
}

/// Two files of one name cannot be told apart, and the wrong one would be
/// deleted. Sabotage: `rename` without `free`.
#[test]
fn red_team_a_file_renamed_as_another_gets_a_name_of_its_own() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "a", false, PASSWORD).expect("made");
    for name in ["a.txt", "b.txt"] {
        node.store.write_file(name, name.as_bytes()).expect("write");
    }
    let both = ["a.txt", "b.txt"].map(|name| (name.to_owned(), name.to_owned()));
    open.take(&door, &both).expect("moved");
    let of = |name: &str| {
        let mut files = open.files(&door).expect("files").into_iter();
        files.find(|file| file.name == name).expect("there")
    };
    open.rename(&door, &[(of("a.txt"), "B.txt".to_owned())], None)
        .expect("renamed");
    assert_eq!(whole(&open, &door, "B (2).txt"), b"a.txt");
    // Its own name, written otherwise, is free.
    open.rename(&door, &[(of("b.txt"), "B.txt".to_owned())], None)
        .expect("renamed");
    assert_eq!(whole(&open, &door, "B.txt"), b"b.txt");
}

/// Renamed on two machines at once, a file has two names in the account: moved
/// out, it is in the folder under neither. Sabotage: delete the newest alone.
#[test]
fn red_team_a_file_renamed_apart_leaves_the_folder_whole() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    let open = create(&door, "a", false, PASSWORD).expect("made");
    node.store.write_file("a.txt", b"mine").expect("write");
    let moves = [("a.txt".to_owned(), "a.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    let file = open.files(&door).expect("files").remove(0);
    let sealed = node.store.read_file(&file.paths[0]).expect("read");
    let apart = open
        .sealed_path(&file.id, "b.txt", None, 1)
        .expect("a path");
    let sealed = sealed.expect("there");
    itsanas_store::private::put(&node.store, &apart, &sealed[..], None).expect("put");
    let file = open.files(&door).expect("files").remove(0);
    assert_eq!(file.paths.len(), 2);
    let back = open.give_back(&door, &[(file, "back.txt".to_owned())]);
    assert_eq!(back.expect("moved").done, 1);
    assert!(open.files(&door).expect("files").is_empty(), "still there");
}

/// A new folder called as one whose password is lost, and the wrong one would
/// be deleted. Sabotage: take the first of that title.
#[test]
fn red_team_two_folders_of_one_title_are_told_apart_by_their_number() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    let first = create(&door, "Papiers", false, PASSWORD).expect("made");
    create(&door, "Papiers", false, PASSWORD).expect("made");
    create(&door, "Autre", false, PASSWORD).expect("made");
    let (folders, _) = all(&door).expect("folders");
    let why = command::named(&folders, "Papiers").expect_err("which one");
    let number = id_text(first.id());
    assert!(why.message().contains(&number), "{}", why.message());
    let named = |said: &str| command::named(&folders, said).map(|one| one.id);
    assert_eq!(named(&number).expect("by its number"), *first.id());
    assert!(named("Autre").is_ok());
    assert!(named("autre chose").is_err());
}

/// What opens with `typed`; nothing when it has to wait.
fn looked(home: &Path, door: Door<'_>, typed: &str) -> Result<Vec<std::sync::Arc<Open>>> {
    kept::look(home, door, typed).map(std::result::Result::unwrap_or_default)
}

/// Typed in a search, the password of a hidden folder opens it; anything else
/// says nothing, not that there is one. Sabotage: try the folders that are shown
/// too; or answer why nothing was found.
#[test]
fn red_team_a_hidden_folder_opens_by_its_password_typed_in_a_search() {
    let (_dir, node) = node();
    let home = node.home.as_path();
    let door = |ask: &Ask| ask.look(&node);
    let nobody = |_: &Ask| -> Answer { panic!("too short to be one, and the account was read") };
    assert!(looked(home, &nobody, "pho").expect("asked").is_empty());
    create(&door, "Montré", false, "le mot montré").expect("made");
    assert!(
        looked(home, &door, "le mot montré")
            .expect("asked")
            .is_empty()
    );
    create(&door, "Caché", true, PASSWORD).expect("made");
    kept::close(home, None);
    kept::changed(home);
    for typed in ["vacances", "un mot bien lon", "un mot bien long "] {
        assert!(
            looked(home, &door, typed).expect("asked").is_empty(),
            "{typed}"
        );
    }
    let found = looked(home, &door, PASSWORD).expect("asked");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Caché");
    assert!(
        kept::get(home, found[0].id()).is_ok(),
        "found, and not open"
    );
    kept::close(home, None);
    assert!(kept::get(home, found[0].id()).is_err(), "closed, and open");
}

/// Who types at random waits longer and longer, whether there is a hidden folder
/// or none; the same word again costs no try. Sabotage: `look` without
/// `tries::search`; or that counts nothing when no folder is hidden.
#[test]
fn red_team_a_search_is_no_way_to_guess_a_password() {
    let guessed = |hidden: bool| {
        let (_dir, node) = node();
        let home = node.home.as_path();
        let door = |ask: &Ask| ask.look(&node);
        if hidden {
            create(&door, "Code", true, "4071").expect("made");
            kept::close(home, None);
        }
        for guess in 1000..1005 {
            let tried = kept::look(home, &door, &guess.to_string()).expect("asked");
            assert!(tried.expect("five are free").is_empty());
        }
        for again in 1000..1005 {
            let same = kept::look(home, &door, &again.to_string()).expect("asked");
            assert!(same.expect("the same word is counted").is_empty());
        }
        let wait = kept::look(home, &door, "4071").expect("asked").err();
        wait.expect("guessed on")
    };
    let (with, without) = (guessed(true), guessed(false));
    assert!((25..=30).contains(&with), "{with}");
    assert!((25..=30).contains(&without), "the wait tells: {without}");
}

/// A password tried in the middle of the typing is one try with the whole of
/// it. Sabotage: count each beginning.
#[test]
fn a_password_typed_slowly_is_one_try() {
    let (_dir, node) = node();
    let home = node.home.as_path();
    let door = |ask: &Ask| ask.look(&node);
    create(&door, "Caché", true, PASSWORD).expect("made");
    kept::close(home, None);
    for end in 4..PASSWORD.len() {
        let begun = kept::look(home, &door, &PASSWORD[..end]).expect("asked");
        assert!(begun.expect("no wait").is_empty());
    }
    assert_eq!(looked(home, &door, PASSWORD).expect("asked").len(), 1);
}

/// Two hidden folders with one password open together, and the second was made
/// without a word on the first: refused, it would tell that password. Sabotage:
/// stop at the first that opens.
#[test]
fn red_team_two_hidden_folders_with_one_password_open_together() {
    let (_dir, node) = node();
    let home = node.home.as_path();
    let door = |ask: &Ask| ask.look(&node);
    create(&door, "Un", true, "4071").expect("made");
    create(&door, "Deux", true, "4071").expect("told apart");
    create(&door, "Trois", true, "4072").expect("made");
    kept::close(home, None);
    let found = looked(home, &door, "4071").expect("asked");
    let mut titles: Vec<_> = found.iter().map(|open| open.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["Deux", "Un"]);
}

/// Five wrong passwords of a folder in a row, and the right one waits too.
/// Sabotage: `unlock` without `tries::begin`.
#[test]
fn red_team_a_folder_s_card_is_no_way_to_guess_its_password() {
    let (_dir, node) = node();
    let home = node.home.as_path();
    let door = |ask: &Ask| ask.look(&node);
    create(&door, "Montré", false, PASSWORD).expect("made");
    kept::close(home, None);
    let (folders, _) = all(&door).expect("folders");
    for _ in 0..5 {
        assert!(kept::unlock(home, &folders[0], "un autre mot").is_err());
    }
    let why = kept::unlock(home, &folders[0], PASSWORD).expect_err("tried on");
    assert!(why.message().contains("too many"), "{}", why.message());
}

/// No file of the home holds a key, a name or a password, whatever was done.
/// Sabotage: the proof or the keys in the form of the question; or the words of
/// a search.
#[test]
fn red_team_no_question_about_a_private_folder_is_written_with_its_secrets() {
    let (_dir, node) = node();
    let door = |ask: &Ask| {
        let written = ask.written_for_tests();
        for secret in ["key", "proof", "notes.txt", PASSWORD] {
            assert!(!written.contains(secret), "{written} says {secret}");
        }
        ask.look(&node)
    };
    node.store.write_file("notes.txt", b"mine").expect("write");
    let open = create(&door, "Papiers", true, PASSWORD).expect("made");
    let moves = [("notes.txt".to_owned(), "notes.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    let file = open.files(&door).expect("files").remove(0);
    open.give_back(&door, &[(file, "b.txt".to_owned())])
        .expect("back");
    let search = Ask::new("files", &[("find", PASSWORD)]);
    let written = search.written_for_tests();
    assert!(!written.contains(PASSWORD), "{written}");
}

/// What stays readable without the password is said before the move: the same
/// content under another name, and an account that was given the folder. Two
/// that both go in are not. Sabotage: `Copies` that says neither.
#[test]
fn red_team_what_stays_in_clear_is_said_before_a_file_goes_in() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    for path in ["Famille/a.txt", "b.txt", "seul.txt"] {
        let content: &[u8] = if path == "seul.txt" { b"seul" } else { b"mine" };
        node.store.write_file(path, content).expect("write");
    }
    let copies = |paths: &[&str]| Copies::of(&door, paths).expect("read");
    assert!(copies(&["seul.txt"]).said().is_none());
    assert_eq!(copies(&["b.txt"]).stay.len(), 1);
    assert!(copies(&["b.txt", "Famille/a.txt"]).stay.is_empty());
    let share = itsanas_store::sharing::Share {
        id: itsanas_store::sharing::ShareId::random().expect("id"),
        side: itsanas_store::sharing::Side::Gives,
        account: itsanas_crypto::UserId::from_bytes([7; 32]),
        name: "camille".to_owned(),
        folder: "Famille".to_owned(),
        may_edit: true,
        stands: true,
    };
    itsanas_store::sharing::agree(&node.store, &node.vault, &share).expect("agree");
    let ended = itsanas_store::sharing::Share {
        stands: false,
        ..share.clone()
    };
    let said = |path: &str| copies(&[path]).said().unwrap_or_default();
    assert!(said("Famille/a.txt").contains("camille"));
    assert!(!said("b.txt").contains("camille"));

    // Moved out, a file does not go to another account without a word.
    let open = create(&door, "Papiers", false, PASSWORD).expect("made");
    let moves = [("seul.txt".to_owned(), "seul.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    let out = |to: &str| {
        let file = open.files(&door).expect("files").remove(0);
        open.give_back(&door, &[(file, to.to_owned())])
            .expect("asked")
    };
    let refused = out("Famille/seul.txt");
    assert_eq!(refused.done, 0, "given to another account");
    assert!(refused.failed[0].1.contains("camille"), "{refused:?}");
    itsanas_store::sharing::agree(&node.store, &node.vault, &ended).expect("ended");
    assert!(said("Famille/a.txt").contains("camille"), "it has its copy");
    assert_eq!(out("Famille/seul.txt").done, 1);
}

/// In the folder, nothing of what the account's key alone opens is given to
/// another machine, nor its date told; and a person can destroy it here.
/// Sabotage: `each` without `keep_apart`; or the file's own date on the object.
#[test]
fn red_team_what_a_file_was_is_given_to_nobody_and_can_be_destroyed() {
    let (_dir, node) = node();
    let door = |ask: &Ask| ask.look(&node);
    let long_ago = Some(1_500_000_000);
    let was = (node.store)
        .write_stream_dated("a.txt", &b"mine"[..], long_ago)
        .expect("write");
    let open = create(&door, "Papiers", false, PASSWORD).expect("made");
    let moves = [("a.txt".to_owned(), "a.txt".to_owned())];
    open.take(&door, &moves).expect("moved");
    assert!(node.store.is_apart(&was.chunks[0]).expect("read"));
    let file = open.files(&door).expect("files").remove(0);
    assert_eq!(file.modified, 1_500_000_000);
    let sealed = node.store.stat(&file.paths[0]).expect("read");
    assert_ne!(sealed.expect("there").modified_unix, 1_500_000_000);
    open.rename(&door, &[(file, "b.txt".to_owned())], None)
        .expect("renamed");
    let file = open.files(&door).expect("files").remove(0);
    assert_eq!(file.modified, 1_500_000_000, "its date is lost");

    let told = door(&Ask::new("private.destroy", &[])).expect("destroyed");
    let told: Value = serde_json::from_str(&told).expect("json");
    assert!(told["freed"].as_u64() > Some(0), "{told}");
    assert!(!node.store.has_chunk(&was.chunks[0]), "still on the disk");
    assert_eq!(whole(&open, &door, "b.txt"), b"mine");
    open.give_back(&door, &[(file, "a.txt".to_owned())])
        .expect("out");
    let back = node.store.stat("a.txt").expect("read").expect("there");
    assert_eq!(back.modified_unix, 1_500_000_000);
    assert_eq!(
        node.store.read_file("a.txt").expect("read").as_deref(),
        Some(&b"mine"[..])
    );
}

/// THE LEAK: the account closed on a phone, whose application stays in memory:
/// its folders were open, and its search private, for whoever signed in next.
/// Sabotage: let go of the node alone.
#[test]
fn red_team_closing_the_account_closes_its_private_folders_and_search() {
    let (_dir, node) = node();
    let home = node.home.clone();
    let door = |ask: &Ask| ask.look(&node);
    kept::keep(
        &home,
        create(&door, "Papiers", true, PASSWORD).expect("made"),
    );
    searching::choose(&home, true, false, now_unix()).expect("chosen");
    assert_eq!(kept::open_here(&home).len(), 1, "fixture");
    crate::phone::let_go(&mut Some(std::sync::Arc::new(node)));
    assert!(kept::open_here(&home).is_empty(), "still open");
    assert!(!searching::is_private(&home, now_unix()), "still private");
    searching::choose(&home, true, true, now_unix()).expect("chosen");
    searching::ended(&home);
    assert!(searching::is_private(&home, now_unix()), "asked to stay");
}
