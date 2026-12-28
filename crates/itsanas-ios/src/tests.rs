use super::*;
use std::sync::PoisonError;

/// Read and free an answer, as the Swift wrapper does.
fn take(answer: *mut c_char) -> serde_json::Value {
    assert!(!answer.is_null(), "an entry point answered null");
    let text = c::text(answer, "the answer").expect("an answer is UTF-8");
    itsanas_free(answer);
    serde_json::from_str(&text).expect("an answer is JSON")
}

#[test]
fn an_answer_is_an_envelope_the_app_can_read() {
    let rule = take(itsanas_passphrase_rule());
    let inner: serde_json::Value =
        serde_json::from_str(rule["ok"].as_str().expect("ok holds the answer")).expect("json");
    assert_eq!(
        inner["min"].as_u64(),
        Some(itsanas_node::node::MIN_PASSPHRASE_CHARS as u64),
        "the app would state a passphrase rule the core does not apply: {rule}"
    );
    let closed = take(itsanas_status());
    assert!(
        closed["error"]
            .as_str()
            .is_some_and(|said| !said.is_empty()),
        "a call with no account open did not say why it failed: {closed}"
    );
    assert!(closed.get("ok").is_none(), "{closed}");
}

#[test]
fn red_team_a_missing_string_is_refused_not_read() {
    // NULL for the passphrase must never become "": that would try the store
    // with the empty passphrase, and read as "wrong passphrase" to a person who
    // typed the right one.
    let home = c"/nonexistent/itsanas";
    let said = take(itsanas_open(home.as_ptr(), std::ptr::null()));
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.contains("the passphrase was not given")),
        "a null passphrase was not refused for what it is: {said}"
    );
    assert!(
        !itsanas_exists(std::ptr::null()),
        "a null home was taken as a home"
    );
    itsanas_free(std::ptr::null_mut());
}

#[test]
fn a_page_with_no_such_name_is_refused() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let said = take(itsanas_page_start(
        c"/nonexistent/itsanas".as_ptr(),
        c"files".as_ptr(),
        false,
    ));
    assert!(
        said["error"]
            .as_str()
            .is_some_and(|error| error.contains("no page is called files")),
        "{said}"
    );
}

#[test]
fn red_team_a_left_pages_news_does_not_close_the_next_page() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    while host::next_request() != "{}" {}
    host::tell("event", &["closed", "left"]);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().to_str().expect("a UTF-8 path");
    let home = std::ffi::CString::new(home).expect("a path");
    let said = take(itsanas_page_start(
        home.as_ptr(),
        c"settings".as_ptr(),
        false,
    ));
    assert!(said.get("ok").is_some(), "the page did not start: {said}");
    let news = host::next_request();
    take(itsanas_page_stop());
    assert_eq!(
        news, "{}",
        "the last page's closing was read as this one's: Settings closes as it opens"
    );
}

/// Second audit, 2026-12-26: a file shared into the app took the place of the
/// account's file of that name, on every machine. Sabotage: put it at the name
/// it came with.
#[test]
fn red_team_a_file_shared_on_an_iphone_replaces_none_of_the_account() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    open_into(&NODE, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let source = dir.path().join("source");
    let c_source = std::ffi::CString::new(source.to_str().expect("utf-8")).expect("path");
    std::fs::write(&source, b"the account's").expect("source");
    take(itsanas_put(c"Scan.pdf".as_ptr(), c_source.as_ptr()));
    for (name, content, at) in [
        (c"scan.pdf", "one", "scan (2).pdf"),
        (c"scan.pdf", "two", "scan (3).pdf"),
        (c"../notes", "three", "notes"),
        (c"notes", "four", "notes (2)"),
    ] {
        std::fs::write(&source, content).expect("source");
        let answer = take(itsanas_put_beside(name.as_ptr(), c_source.as_ptr()));
        assert!(
            answer["ok"]
                .as_str()
                .expect("ok")
                .contains(&format!("\"{at}\""))
        );
        let node = NODE.lock().expect("node").clone().expect("open");
        let read = |path: &str| node.store.read_file(path).expect("read").expect("there");
        assert_eq!(read(at), content.as_bytes());
        assert_eq!(read("Scan.pdf"), b"the account's");
    }
    take(itsanas_close());
}

#[test]
fn a_trashed_file_leaves_the_list_comes_back_and_can_be_deleted() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    open_into(&NODE, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let source = dir.path().join("photo");
    std::fs::write(&source, b"content").expect("source");
    let c_source = std::ffi::CString::new(source.to_str().expect("utf-8")).expect("path");
    let c_home = std::ffi::CString::new(home.to_str().expect("utf-8")).expect("path");
    let file = c"photo";
    take(itsanas_put(file.as_ptr(), c_source.as_ptr()));

    let listed = |needle: &str| {
        let answer = take(itsanas_list_at(c"".as_ptr()));
        answer["ok"].as_str().expect("ok").contains(needle)
    };
    assert!(listed("photo"), "the file added is not listed");
    take(itsanas_trash_put(file.as_ptr(), 30));
    assert!(!listed("photo"), "a file in the trash is still listed");
    let trash = take(itsanas_trash_list());
    assert!(
        trash["ok"].as_str().expect("ok").contains("photo"),
        "the trash does not show what was put in it: {trash}"
    );
    let node = NODE.lock().expect("node").clone().expect("open");
    assert!(
        trash_list(&node).expect("the trash").contains("photo"),
        "the trash both phones read does not show what was put in it"
    );
    drop(node);
    take(itsanas_trash_restore(c_home.as_ptr(), file.as_ptr()));
    assert!(listed("photo"), "a restored file did not come back");
    let trash = take(itsanas_trash_list());
    assert!(
        !trash["ok"].as_str().expect("ok").contains("photo"),
        "a restored file stays in the trash, where its days would delete it: {trash}"
    );
    take(itsanas_trash_put(file.as_ptr(), 30));
    take(itsanas_trash_delete(file.as_ptr()));
    take(itsanas_trash_restore(c_home.as_ptr(), file.as_ptr()));
    assert!(
        !listed("photo"),
        "a file deleted from the trash came back when its record was taken out"
    );
    take(itsanas_close());
}

/// Free up on an iPhone lets go of nothing no other machine has proved it
/// holds. Sabotage: the C entry answers `freed` without asking the store.
#[test]
fn red_team_free_up_on_an_iphone_keeps_a_file_no_other_machine_holds() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    open_into(&NODE, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let source = dir.path().join("only");
    std::fs::write(&source, b"the only copy").expect("source");
    let c_source = std::ffi::CString::new(source.to_str().expect("utf-8")).expect("path");
    take(itsanas_put(c"only".as_ptr(), c_source.as_ptr()));

    let said = take(itsanas_release(c"only".as_ptr()));
    let answer: serde_json::Value =
        serde_json::from_str(said["ok"].as_str().expect("ok")).expect("json");
    let node = NODE.lock().expect("node").clone().expect("open");
    let kept = node.store.read_file("only").expect("read").is_some();
    drop(node);
    take(itsanas_close());
    assert_eq!(answer["freed"], false, "{said}");
    assert!(
        kept && answer["said"]
            .as_str()
            .is_some_and(|text| text.starts_with("Kept here")),
        "the iPhone let go of the only copy anybody can prove: {said}"
    );
}

const NOW: u64 = 1_000_000;

fn nowhere() -> Network {
    Network {
        address: "127.0.0.1:1".to_owned(),
        device: None,
    }
}

#[test]
fn red_team_a_passphrase_that_does_not_open_is_not_remembered() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    let slot = Mutex::new(None);
    assert!(open_and_remember(&slot, &home, "not it", &nowhere(), NOW).is_err());
    assert!(
        keychain::unlock().is_none(),
        "a mistyped passphrase was remembered: the app would try it at every opening"
    );
    open_and_remember(&slot, &home, "a passphrase", &nowhere(), NOW).expect("open");
    assert_eq!(
        keychain::unlock().as_deref().map(String::as_str),
        Some("a passphrase"),
        "a passphrase that opened was not remembered: it is asked at every return to the app"
    );
    *slot.lock().expect("slot") = None;
    let said = open_remembered(&slot, &home, &nowhere(), NOW).expect("remembered");
    assert_eq!(
        said, r#"{"opened":true}"#,
        "the Keychain's passphrase opened nothing"
    );
    keychain::forget();
    let said = open_remembered(&slot, &home, &nowhere(), NOW).expect("nothing kept");
    assert_eq!(
        said, r#"{"opened":false}"#,
        "a forgotten passphrase still opened"
    );
}

/// A round lasts minutes, and the files list, a delete or Settings waited for
/// it: the screen stood still. Sabotage: `with_node` runs its body under the
/// slot's lock.
#[test]
fn red_team_a_round_on_an_iphone_leaves_the_files_list_answering() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    open_into(&NODE, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let (started, running) = std::sync::mpsc::channel();
    let (over, ending) = std::sync::mpsc::channel::<()>();
    let round = std::thread::spawn(move || {
        one_round(|| {
            with_node(|_| {
                started.send(()).expect("the test waits");
                let _ = ending.recv_timeout(Duration::from_secs(60));
                Ok(())
            })
        })
    });
    running.recv().expect("the round started");
    let (answered, answer) = std::sync::mpsc::channel();
    let list = std::thread::spawn(move || {
        let listed = take(itsanas_list_at(c"".as_ptr()));
        let _ = answered.send(listed);
    });
    let listed = answer.recv_timeout(Duration::from_secs(20));
    let _ = over.send(());
    round.join().expect("round").expect("round");
    list.join().expect("list");
    take(itsanas_close());
    let listed = listed.expect("the files list waited for a sync round: the screen stands still");
    assert!(listed.get("ok").is_some(), "{listed}");
}

/// A close during a round waits for it: the store must be free when the close
/// answers, or the next opening finds it taken. Sabotage: empty the slot
/// without waiting for the round's handle.
#[test]
fn red_team_a_close_waits_for_the_round_that_holds_the_store() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    let slot = Mutex::new(None);
    open_into(&slot, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let node = slot.lock().expect("slot").clone().expect("open");
    let store = Arc::downgrade(&node);
    let round = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        drop(node);
    });
    close_unless_reopened(&slot, &AtomicU64::new(0), 0, PATIENCE).expect("close");
    let still_held = store.strong_count();
    round.join().expect("round");
    assert_eq!(
        still_held, 0,
        "a close answered while a round still held the store"
    );
}

const PATIENCE: Duration = itsanas_cli::account::ALONE_PATIENCE;

/// A round longer than one wait does not leave the account open in an app off
/// the screen: nobody hears a close that gives up. Sabotage: one wait alone.
#[test]
fn red_team_a_close_outlasts_a_round_longer_than_its_wait() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let (node, _) =
        Node::create(&dir.path().join("phone"), "a passphrase", "camille").expect("create");
    let node = Arc::new(node);
    let slot = Mutex::new(Some(Arc::clone(&node)));
    let round = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        drop(node);
    });
    let wait = Duration::from_millis(50);
    let closed = close_unless_reopened(&slot, &AtomicU64::new(0), 0, wait);
    round.join().expect("round");
    assert!(
        closed.is_ok() && slot.lock().expect("slot").is_none(),
        "the close gave up and the account stayed open"
    );
}

/// The app closes the account off the main thread when it leaves the screen,
/// and the close waits for a round to end: a person who came back and opened
/// the account meanwhile must not have it closed under them.
#[test]
fn a_close_asked_before_the_account_was_opened_again_leaves_it_open() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    let slot = Mutex::new(None);
    let opens = AtomicU64::new(0);
    open_into(&slot, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let asked = opens.load(Ordering::SeqCst);
    opens.fetch_add(1, Ordering::SeqCst);
    open_into(&slot, &home, "a passphrase", &nowhere(), NOW).expect("open again");

    close_unless_reopened(&slot, &opens, asked, PATIENCE).expect("close");
    assert!(
        slot.lock().expect("slot").is_some(),
        "a close asked before the person came back closed the account they had just opened"
    );
    close_unless_reopened(&slot, &opens, opens.load(Ordering::SeqCst), PATIENCE).expect("close");
    assert!(
        slot.lock().expect("slot").is_none(),
        "a close asked after the last opening left the account open"
    );
}

#[test]
fn a_reply_to_nobody_is_not_taken() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let said = take(itsanas_reply(u64::MAX, c"words".as_ptr()));
    assert_eq!(
        said["ok"].as_str(),
        Some(r#"{"taken":false}"#),
        "the app was told a reply to no question was taken: {said}"
    );
}

/// The exported names, read from this crate's own source.
#[test]
fn a_background_pass_runs_with_touch_id_on() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    keychain::set("a passphrase").expect("kept");
    assert!(keychain::set_guarded(true), "Touch ID did not turn on");
    let slot = Mutex::new(None);
    let said = background_pass(&slot, &home, &nowhere(), NOW, true);
    let opened = slot.lock().expect("slot").is_some();
    keychain::forget();
    assert!(
        opened && said.is_err(),
        "no round with Touch ID on: whoever locks the screen stops syncing; said {said:?}"
    );
}

#[test]
fn red_team_touch_id_on_makes_the_unlock_screen_ask_for_a_finger() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    assert!(!itsanas_finger_needed(), "a finger asked with the lock off");
    keychain::set("a passphrase").expect("kept");
    assert!(keychain::set_guarded(true), "Touch ID did not turn on");
    let needed = itsanas_finger_needed();
    keychain::forget();
    assert!(
        needed,
        "Touch ID on and no finger asked: the app opens for whoever holds the phone"
    );
}

#[test]
fn red_team_a_finger_enrolled_after_touch_id_was_turned_on_opens_nothing() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    keychain::set("a passphrase").expect("kept");
    assert!(keychain::set_guarded(true), "Touch ID did not turn on");
    let first = std::ffi::CString::new("fingers A").expect("state");
    let later = std::ffi::CString::new("fingers A and B").expect("state");
    let seen = itsanas_finger_matches(first.as_ptr());
    let again = itsanas_finger_matches(first.as_ptr());
    let added = itsanas_finger_matches(later.as_ptr());
    let none = itsanas_finger_matches(c"".as_ptr());
    keychain::forget();
    assert!(
        seen && again,
        "the fingers Touch ID was turned on with no longer open the app"
    );
    assert!(
        !added && !none,
        "a finger enrolled later opens the app: whoever knows the phone's code adds theirs"
    );
}

#[test]
fn red_team_touch_id_on_seals_an_item_to_the_fingers_enrolled_then() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    keychain::set("a passphrase").expect("kept");
    assert!(keychain::set_guarded(true), "Touch ID did not turn on");
    let sealed = keychain::fingers_sealed();
    assert!(keychain::set_guarded(false), "Touch ID did not turn off");
    let after_off = keychain::fingers_sealed();
    assert!(
        keychain::set_guarded(true),
        "Touch ID did not turn on again"
    );
    keychain::forget();
    let after_sign_out = keychain::fingers_sealed();
    assert!(
        sealed,
        "Touch ID on sealed nothing to the fingers: where their state stays the same, a new finger opens the app"
    );
    assert!(
        !after_off && !after_sign_out,
        "the fingers' item outlived the lock: turned on again, the old fingers would decide"
    );
}

#[test]
fn a_background_pass_opens_with_what_is_remembered_and_goes_for_a_round() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    let slot = Mutex::new(None);
    let said = background_pass(&slot, &home, &nowhere(), NOW, true).expect("nothing kept");
    assert_eq!(
        said, r#"{"ran":false}"#,
        "a phone with nothing kept claimed a round"
    );
    keychain::set("a passphrase").expect("kept");
    let failure = background_pass(&slot, &home, &nowhere(), NOW, true)
        .expect_err("a phone with no machine reached one");
    let opened = slot.lock().expect("slot").is_some();
    keychain::forget();
    assert!(
        matches!(failure, Failure::Usage(_)),
        "the pass stopped before its round: {failure:?}"
    );
    assert!(
        opened,
        "the pass closed the node itself: a person back on the screen would lose it"
    );
}

#[test]
fn a_background_pass_deletes_what_the_trash_has_held_long_enough() {
    let _turn = host::tests::SERIAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    keychain::forget();
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("phone");
    drop(Node::create(&home, "a passphrase", "camille").expect("create"));
    open_into(&NODE, &home, "a passphrase", &nowhere(), NOW).expect("open");
    let source = dir.path().join("photo");
    std::fs::write(&source, b"content").expect("source");
    let c_source = std::ffi::CString::new(source.to_str().expect("utf-8")).expect("path");
    let c_home = std::ffi::CString::new(home.to_str().expect("utf-8")).expect("path");
    let file = c"photo";
    take(itsanas_put(file.as_ptr(), c_source.as_ptr()));
    {
        // Trashed long ago: its days ran out before this pass.
        let node = NODE.lock().expect("node").clone().expect("open");
        itsanas_store::deletion::trash_shared(&node.store, "photo", 0, 1).expect("trash");
    }

    let _ = background_pass(&NODE, &home, &nowhere(), NOW, true);

    take(itsanas_trash_restore(c_home.as_ptr(), file.as_ptr()));
    let listing = take(itsanas_list_at(c"".as_ptr()));
    take(itsanas_close());
    assert!(
        !listing["ok"].as_str().expect("ok").contains("photo"),
        "a file past its days stayed: with the app closed the trash would never empty"
    );
}

fn exported() -> std::collections::BTreeSet<String> {
    include_str!("lib.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("pub extern \"C\" fn "))
        .filter_map(|rest| rest.split('(').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_header_declares_exactly_what_the_crate_exports() {
    // Swift sees only the header. A function exported and not declared is
    // dead; one declared and not exported links on the developer's Mac only if
    // it happens to be there, and fails at the first build elsewhere.
    let header = include_str!("../include/itsanas.h");
    let declared: std::collections::BTreeSet<String> = header
        .lines()
        .filter(|line| !line.starts_with(['/', ' ', '#']))
        .filter_map(|line| line.split('(').next())
        .filter_map(|head| head.rsplit([' ', '*']).next())
        .filter(|name| name.starts_with("itsanas_"))
        .map(str::to_owned)
        .collect();
    let exported = exported();
    assert!(
        exported.len() >= 19,
        "the source was not read: {exported:?}"
    );
    assert_eq!(
        declared, exported,
        "include/itsanas.h and src/lib.rs disagree on what Swift can call"
    );
}

/// The UI tests pin the app to a coordinator of their own, and that call is
/// exactly what the official network forbids a phone (`Network::pin`). So the
/// shim tells it what kind of build it is, a release build is refused, and no
/// node of this crate is made or opened anywhere but on [`network`]. Sabotage:
/// the shim says debug; `open` goes back to the official network directly.
#[test]
fn red_team_a_release_iphone_build_cannot_be_pointed_at_another_coordinator() {
    let source = include_str!("lib.rs");
    assert!(
        source.contains(concat!("&device?, cfg!", "(debug_assertions))")),
        "the C shim no longer tells use_coordinator what kind of build it is"
    );
    assert!(
        !source.contains(concat!("Network::", "official()")),
        "a node is made or opened on the official coordinator while a UI test pinned another"
    );
    assert_eq!(
        network().expect("the slot"),
        Network::official(),
        "a phone nobody pinned is not on the official coordinator"
    );
    let refused = take(itsanas_use_coordinator_for_tests(
        c"localhost:9".as_ptr(),
        c"not hex".as_ptr(),
    ));
    assert!(
        refused["error"].is_string(),
        "a device that is no device was taken for a pin: {refused}"
    );
    assert_eq!(
        network().expect("the slot"),
        Network::official(),
        "a refused pin still moved the phone off the official coordinator"
    );
}

/// Every Swift file of the application, by name.
fn swift() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ios/ITSaNAS");
    let read: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("the application's sources")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "swift"))
        .map(|path| {
            let name = path.file_name().expect("name").to_string_lossy();
            let text = std::fs::read_to_string(&path).expect("Swift");
            (name.into_owned(), text)
        })
        .collect();
    assert!(read.len() > 8, "the sources were not found: {dir:?}");
    read
}

/// iOS drops an alert without a word when the screen that presents it was
/// left, is not shown yet, or still closes another: a delete that failed, or a
/// page that could not open, looked done. One function presents them, on the
/// screen in front. Sabotage: `present(alert` from a screen itself.
#[test]
fn red_team_no_alert_of_the_iphone_is_lost_with_its_screen() {
    let sources = swift();
    for (name, text) in &sources {
        let own = text.matches(" present(").count() + text.matches(".present(").count();
        let picker = text.matches(" present(picker, ").count();
        let one = usize::from(name == "Saying.swift");
        assert_eq!(
            own,
            picker + one,
            "{name} presents what iOS may drop unseen"
        );
    }
    let saying = sources.iter().find(|(name, _)| name == "Saying.swift");
    assert!(
        saying.is_some_and(
            |(_, text)| text.contains("(AppDelegate.front ?? self).presentWhenFree(alert)")
        ),
        "a failure is said on the screen that asked, which may have been left"
    );
}

/// A film picked with + was written from the picker's own copy: iOS ended the
/// application first, and nobody was told it never went in. It waits where a
/// file another application shares does, and goes only once it is in the
/// account. Sabotage: put it in without keeping it.
#[test]
fn red_team_a_file_picked_on_an_iphone_is_kept_until_it_is_in_the_account() {
    let sources = swift();
    let files = sources
        .iter()
        .find(|(name, _)| name == "FilesViewController.swift");
    let (_, text) = files.expect("the Files screen");
    let picked = text
        .split("didPickDocumentsAt urls: [URL]) {")
        .nth(1)
        .and_then(|rest| rest.split("\n    }\n").next())
        .expect("what a picked file does");
    let kept = picked.find("if Shared.keep(url, as: path) { continue }");
    let put = picked.find("Core.put(");
    assert!(
        kept.is_some() && kept < put && picked.contains("name: Shared.arrived"),
        "a picked file is written from a copy that ends with the application"
    );
    assert!(
        text.contains("FilesViewController.picking = self"),
        "picked once the application was left, it goes to a screen that is gone"
    );
}
