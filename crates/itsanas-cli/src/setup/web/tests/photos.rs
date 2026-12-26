//! The photo gallery through its door: what an address of `/media/` gives, to
//! whom, and what the page's calls do with a daemon beside.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::*;
use crate::node::Node;

const JPEG: &[u8] = b"\xff\xd8\xff the photo";

/// The gallery of an account whose daemon runs, and the server's own words.
fn with_gallery(body: impl FnOnce(&Page, &Node)) {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    let (node, _) = Node::create(&home, PASSPHRASE, "camille").expect("create");
    node.store
        .write_file("Phone/IMG_20260102_153000.jpg", JPEG)
        .expect("photo");
    node.store.write_file("notes.txt", b"notes").expect("notes");
    let shutdown = AtomicBool::new(false);
    let _alive = crate::desk::Presence::take(&home).expect("presence");
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    std::thread::scope(|scope| {
        scope.spawn(|| crate::desk::serve(&node, &shutdown, || {}, || {}));
        // Whatever fails, the daemon's thread ends and the failure is said.
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&page, &node)));
        shutdown.store(true, Ordering::SeqCst);
        if let Err(panic) = done {
            std::panic::resume_unwind(panic);
        }
    });
}

fn answer(reply: &Reply) -> Value {
    assert_eq!(reply.status, 200, "{}", reply.body);
    serde_json::from_str(&reply.body).expect("json")
}

fn opened(page: &Page) -> String {
    let form = "path=Phone%2FIMG_20260102_153000.jpg";
    let opened = answer(&page.api("POST", "/api/photos/open", form));
    opened["url"].as_str().expect("an address").to_owned()
}

/// `<img>` cannot send the page's key: the address is the key, so it is not
/// one that can be found, and no other site may use it. Sabotage: serve by
/// path; or drop the look at the request's origin.
#[test]
fn red_team_a_photo_s_address_is_given_to_the_page_alone() {
    with_gallery(|page, _| {
        let host = page.host();
        let asked = page.send(
            "POST",
            "/api/photos/open",
            &[("Host", &host)],
            "path=Phone%2FIMG_20260102_153000.jpg",
        );
        assert_eq!(asked.status, 403, "an address was given without the key");
        let url = opened(page);
        let get = |headers: &[(&str, &str)], url: &str| page.send("GET", url, headers, "");
        assert_eq!(get(&[("Host", &host)], &url).body.len(), {
            String::from_utf8_lossy(JPEG).len()
        });
        for (headers, why) in [
            (vec![("Host", "evil.example")], "another host"),
            (
                vec![("Host", &*host), ("Sec-Fetch-Site", "cross-site")],
                "another site",
            ),
            (
                vec![("Host", &*host), ("Origin", "https://evil.example")],
                "another origin",
            ),
        ] {
            assert_eq!(get(&headers, &url).status, 403, "{why} read the photo");
        }
        for guess in [
            "/media/",
            "/media/0",
            "/media/Phone/IMG_20260102_153000.jpg",
            "/media/../keystore.bin",
        ] {
            assert_eq!(get(&[("Host", &host)], guess).status, 404, "{guess}");
        }
        let notes = page.api("POST", "/api/photos/open", "path=notes.txt");
        assert_eq!(notes.status, 409, "a file that is no photo was opened");
    });
}

/// Every answer with a photo carries what the page's do, and says how to read
/// it part by part. Sabotage: leave the security headers out of `write_head`.
#[test]
fn red_team_a_photo_is_never_cached_nor_taken_for_a_page() {
    with_gallery(|page, _| {
        let host = page.host();
        let url = opened(page);
        let whole = page.send("GET", &url, &[("Host", &host)], "");
        let part = page.send("GET", &url, &[("Host", &host), ("Range", "bytes=3-")], "");
        let beyond = page.send("GET", &url, &[("Host", &host), ("Range", "bytes=99-")], "");
        let saved = page.send("GET", &format!("{url}/save"), &[("Host", &host)], "");
        assert_eq!(
            (whole.status, part.status, beyond.status, saved.status),
            (200, 206, 416, 200)
        );
        assert_eq!(part.body, " the photo");
        assert_eq!(
            part.header("Content-Range").as_deref(),
            Some("bytes 3-12/13")
        );
        assert_eq!(
            saved.header("Content-Disposition").as_deref(),
            Some("attachment; filename*=UTF-8''IMG_20260102_153000.jpg")
        );
        for reply in [&whole, &part, &beyond, &saved] {
            for (name, value) in http::SECURITY_HEADERS {
                assert_eq!(reply.header(name).as_deref(), Some(value), "{name}");
            }
        }
        assert_eq!(whole.header("Content-Type").as_deref(), Some("image/jpeg"));
    });
}

/// The whole of what the page does, as it does it: list, draw a small picture
/// and read it back, a favourite, an album, the trash.
#[test]
fn the_gallery_lists_loves_sorts_and_deletes_with_the_daemon_beside() {
    with_gallery(|page, node| {
        let call = |path: &str, form: &str| answer(&page.api("POST", path, form));
        let list = call("/api/photos", "utc=3600");
        let shots = list["photos"].as_array().expect("photos");
        assert_eq!(shots.len(), 1, "the notes are no photo: {list}");
        let key = shots[0][5].as_str().expect("key").to_owned();
        assert_eq!(
            call("/api/photos/thumbs", &format!("keys={key}")),
            serde_json::json!({})
        );
        call("/api/photos/drawn", &format!("pictures={key}+_9j_AQI"));
        assert_eq!(
            call("/api/photos/thumbs", &format!("keys={key}"))[&key],
            "_9j_AQI"
        );
        let album = "%7B%22do%22%3A%22add%22%2C%22id%22%3A%22favourites%22%2C%22paths%22%3A%5B%22Phone%2FIMG_20260102_153000.jpg%22%5D%7D";
        call("/api/photos/album", &format!("album={album}"));
        let loved = call("/api/photos", "utc=0");
        assert_eq!(loved["albums"][0][2], serde_json::json!([0]), "{loved}");
        let gone = call(
            "/api/photos/trash",
            "paths=Phone%2FIMG_20260102_153000.jpg%0Anobody.jpg",
        );
        assert_eq!(gone["gone"], 1, "{gone}");
        let after = call("/api/photos", "utc=0");
        assert_eq!(after["photos"], serde_json::json!([]), "{after}");
        let trashed = itsanas_store::trash::list(node.store.root());
        assert!(
            crate::phone::trash_list(node)
                .expect("trash")
                .contains("IMG_20260102_153000.jpg"),
            "deleted and in no trash: {trashed:?}"
        );
    });
}

/// Nothing runs: the gallery says so. Opening the account for each of its
/// many questions would ask the passphrase as often. Sabotage: `asked`.
#[test]
fn a_gallery_with_no_daemon_says_so_and_asks_for_no_passphrase() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    drop(Node::create(&home, PASSPHRASE, "camille").expect("create"));
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let said = page.api("POST", "/api/photos", "utc=0");
    assert_eq!(said.status, 409, "{}", said.body);
    assert!(said.body.contains("is not running"), "{}", said.body);
}

/// An Android phone draws its own gallery: this one is not there at all.
#[test]
fn a_shell_with_a_gallery_of_its_own_is_offered_no_other() {
    let dir = tempfile::tempdir().expect("tempdir");
    let page = Page::start_with(
        &dir.path().join("node"),
        dir.path(),
        Mode::Settings,
        &Seen::default(),
        |backends| backends.features = Features::PHONE,
    );
    let host = page.host();
    assert_eq!(
        page.send("GET", "/photos", &[("Host", &host)], "").status,
        404
    );
    assert_eq!(page.api("POST", "/api/photos", "utc=0").status, 403);
}
