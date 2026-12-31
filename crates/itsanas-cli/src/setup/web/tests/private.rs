//! The private folders through the page's door.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::*;
use crate::node::Node;

fn with_folders(body: impl FnOnce(&Page, &Node)) {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    let (node, _) = Node::create(&home, PASSPHRASE, "camille").expect("create");
    node.store
        .write_file("Phone/a.jpg", b"\xff\xd8\xff the photo")
        .expect("photo");
    let shutdown = AtomicBool::new(false);
    let _alive = crate::desk::Presence::take(&home).expect("presence");
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    std::thread::scope(|scope| {
        scope.spawn(|| crate::desk::serve(&node, &shutdown, || {}, || {}));
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&page, &node)));
        shutdown.store(true, Ordering::SeqCst);
        if let Err(panic) = done {
            std::panic::resume_unwind(panic);
        }
    });
}

fn asked(page: &Page, act: &str, form: &str) -> Value {
    let reply = page.api("POST", &format!("/api/private{act}"), form);
    assert!(matches!(reply.status, 200 | 202), "{act}: {}", reply.body);
    serde_json::from_str(&reply.body).expect("json")
}

/// A job, and how it ended.
fn followed(page: &Page, act: &str, form: &str) -> String {
    asked(page, act, form);
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        let state = page.api("GET", "/api/state", "");
        let state: Value = serde_json::from_str(&state.body).expect("json");
        match state["run"]["phase"].as_str() {
            Some("done") => return "done".to_owned(),
            Some("failed") => return state["run"]["failed"]["error"].to_string(),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    panic!("{act} never ended");
}

fn made(page: &Page, title: &str, hidden: bool) -> String {
    let form = format!("title={title}&hidden={hidden}");
    assert_eq!(followed(page, "/new", &form), "done");
    let folders = asked(page, "", "");
    let folders = folders["folders"].as_array().expect("folders");
    let mine = folders.iter().find(|one| one["title"] == title);
    mine.expect("made")["id"].as_str().expect("id").to_owned()
}

/// Made, filled from the account and from the page, looked at, closed: and what
/// was read before is read no more. Sabotage: serve what is open without asking
/// `kept`; or a file sent that is not sealed.
#[test]
fn red_team_a_private_folder_of_the_page_closes_with_what_it_showed() {
    with_folders(|page, node| {
        let id = made(page, "Papiers", false);
        let take = format!("id={id}&paths=Phone%2F&into=");
        assert_eq!(followed(page, "/take", &take), "done");
        assert!(node.store.stat("Phone/a.jpg").expect("read").is_none());

        let begin = asked(page, "/begin", &format!("id={id}&name=notes.txt&made=7"));
        let word = begin["word"].as_str().expect("word");
        let (host, token) = (page.host(), page.ctx.token.clone());
        let headers = [("Host", &*host), ("X-Itsanas-Token", &*token)];
        // Larger than any other request of the page may be.
        let piece = "p".repeat(http::MAX_PIECE);
        for _ in 0..2 {
            let sent = page.send(
                "POST",
                &format!("/api/private/piece/{word}"),
                &headers,
                &piece,
            );
            assert_eq!(sent.status, 200, "{}", sent.body);
        }
        asked(page, "/end", &format!("word={word}"));
        let files = asked(page, "/files", &format!("id={id}"));
        let files = files["files"].as_array().expect("files");
        let names: Vec<&Value> = files.iter().map(|file| &file[1]).collect();
        assert_eq!(names, ["notes.txt", "Phone/a.jpg"]);
        assert_eq!(files[0][2], 2 * http::MAX_PIECE);

        let file = files[1][0].as_str().expect("id");
        let read = asked(page, "/read", &format!("id={id}&files={file}"));
        let url = read["url"].as_str().expect("an address").to_owned();
        let get = || page.send("GET", &url, &[("Host", &host)], "");
        let shown = get();
        assert_eq!(shown.status, 200);
        assert!(shown.body.ends_with(" the photo"), "{}", shown.body);

        asked(page, "/close", &format!("id={id}"));
        assert_eq!(get().status, 409, "still read after it closed");
        for (act, form) in [
            ("/files", format!("id={id}")),
            ("/read", format!("id={id}&files={file}")),
            ("/delete", format!("id={id}&files={file}")),
            ("/set", format!("id={id}&title=x&hidden=false")),
            ("/begin", format!("id={id}&name=x")),
        ] {
            let reply = page.api("POST", &format!("/api/private{act}"), &form);
            assert_eq!(reply.status, 409, "{act} in a closed folder");
        }
        assert_eq!(followed(page, "/open", &format!("id={id}")), "done");
        assert_eq!(get().status, 200);
    });
}

/// No answer says that there is a hidden folder, closed: not the list, and not
/// another refusal than for a folder there is not. Sabotage: list them all; or
/// open one by its number.
#[test]
fn red_team_the_page_never_says_that_there_is_a_hidden_folder() {
    with_folders(|page, _| {
        let id = made(page, "Secret", true);
        asked(page, "/close", "");
        let all = page.api("POST", "/api/private", "");
        assert!(
            !all.body.contains(&id) && !all.body.contains("Secret"),
            "{}",
            all.body
        );
        let none = "0".repeat(32);
        for act in ["/open", "/erase", "/files", "/password"] {
            let of = |id: &str| {
                let form = format!("id={id}&title=Secret");
                let reply = page.api("POST", &format!("/api/private{act}"), &form);
                (reply.status, reply.body)
            };
            assert_eq!(of(&id), of(&none), "{act} tells it apart");
        }
        // A search is for files until Settings says otherwise.
        let said = asked(page, "/look", &format!("words={PASSPHRASE}"));
        assert_eq!(
            said,
            serde_json::json!({ "private": false, "found": [], "wait": 0 })
        );
        let mode = asked(page, "/search", "private=true&keep=false");
        assert_eq!(mode, serde_json::json!({ "private": true, "keep": false }));
        for typed in ["Secret", "un autre mot"] {
            let found = asked(page, "/look", &format!("words={}", typed.replace(' ', "+")));
            assert_eq!(found["found"], serde_json::json!([]), "{typed}");
        }
        let found = asked(page, "/look", &format!("words={PASSPHRASE}"));
        assert_eq!(found["found"][0]["title"], "Secret");
        asked(page, "/files", &format!("id={id}"));
    });
}

/// Every address of the private folders asks for the page's key. Sabotage: a
/// route before `api`'s own look at it.
#[test]
fn red_team_nobody_but_the_page_asks_about_private_folders() {
    with_folders(|page, _| {
        let host = page.host();
        for act in [
            "", "/look", "/search", "/files", "/piece/0", "/take", "/chosen",
        ] {
            let path = format!("/api/private{act}");
            let reply = page.send("POST", &path, &[("Host", &host)], "words=un+mot+long");
            assert_eq!(reply.status, 403, "{act}");
        }
        let html = page.send("GET", "/private", &[("Host", &host)], "");
        assert_eq!(html.status, 200);
    });
}

/// A folder ticked and moved keeps its own folders; a file ticked goes alone.
/// Sabotage: keep the last part of each name.
#[test]
fn red_team_a_folder_moved_inside_a_private_folder_keeps_its_own() {
    with_folders(|page, node| {
        for year in ["2023", "2024"] {
            let path = format!("Photos/{year}/IMG.jpg");
            node.store.write_file(&path, year.as_bytes()).expect("file");
        }
        let id = made(page, "Papiers", false);
        let take = format!("id={id}&paths=Photos%2F&into=");
        assert_eq!(followed(page, "/take", &take), "done");
        let names = || -> Vec<(String, String)> {
            let files = asked(page, "/files", &format!("id={id}"));
            let text = |value: &Value| value.as_str().expect("text").to_owned();
            let files = files["files"].as_array().expect("files").iter();
            files.map(|file| (text(&file[0]), text(&file[1]))).collect()
        };
        let all = names();
        let both = format!("{}%0A{}", all[0].0, all[1].0);
        asked(page, "/move", &format!("id={id}&files={both}&from=&into=b"));
        let now: Vec<String> = names().into_iter().map(|(_, name)| name).collect();
        assert_eq!(now, ["b/Photos/2023/IMG.jpg", "b/Photos/2024/IMG.jpg"]);
        let one = &all[0].0;
        let form = format!("id={id}&files={one}&from=b%2FPhotos%2F2023&into=");
        asked(page, "/move", &form);
        assert_eq!(names()[0].1, "b/Photos/2024/IMG.jpg");
        assert_eq!(names()[1].1, "IMG.jpg");
    });
}
