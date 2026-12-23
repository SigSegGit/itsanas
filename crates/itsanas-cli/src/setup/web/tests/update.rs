//! The update on the page: ready, at work, ended; and what is new.

use super::*;

fn state_of(page: &Page) -> serde_json::Value {
    let reply = page.api("GET", "/api/state", "");
    let state: serde_json::Value = serde_json::from_str(&reply.body).expect("JSON");
    state["settings"]["update"].clone()
}

/// The page reads what the update notes, from the button to its end, in the
/// three languages; the button asks the computer once, and the one at the end
/// opens the page of the version installed. Sabotage: leave the note out of
/// `/api/state`; answer `update-open` without telling the shell.
#[test]
fn red_team_the_page_follows_an_update_from_the_button_to_its_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let told = Arc::new(Told::default());
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.host = told.clone();
        b.features = super::Features::DESKTOP;
    });
    let quiet = state_of(&page);
    assert!(
        quiet["ready"].is_null() && quiet["said"].is_null(),
        "{quiet}"
    );

    std::fs::write(home.join(crate::update::NOTICE_FILE), "99.0.0\n").expect("notice");
    assert_eq!(state_of(&page)["ready"], "99.0.0");

    let now = itsanas_discover::now_unix();
    let note = |step: &str, trouble: &str| {
        std::fs::write(
            home.join(crate::update::gesture::STATE_FILE),
            format!(
                "{{\"step\":\"{step}\",\"trouble\":\"{trouble}\",\"version\":\"99.0.0\",\"at\":{now}}}"
            ),
        )
        .expect("note");
    };
    note("downloading", "");
    let at_work = state_of(&page);
    assert_eq!(at_work["working"], true, "{at_work}");
    note("failed", "network");
    let failed = state_of(&page);
    assert_eq!(failed["again"], true, "{failed}");
    for language in crate::news::LANGUAGES {
        assert!(failed["said"][language].is_string(), "{language}: {failed}");
    }
    note("done", "");
    assert_eq!(state_of(&page)["done"], true);

    for name in ["update", "update-open"] {
        let asked = page.api("POST", "/api/host", &format!("name={name}"));
        assert_eq!(asked.status, 200, "{}", asked.body);
    }
    let told: Vec<String> = told
        .0
        .lock()
        .expect("lock")
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(told, ["update", "update-open"]);
}

/// What is new is shown by itself until somebody has read it, and stays there
/// to be asked for. Sabotage: answer the POST without keeping it.
#[test]
fn what_is_new_is_shown_by_itself_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let read = |reply: Reply| -> serde_json::Value {
        assert_eq!(reply.status, 200, "{}", reply.body);
        serde_json::from_str(&reply.body).expect("JSON")
    };
    let first = read(page.api("GET", "/api/news", ""));
    let versions = first["versions"].as_array().expect("versions").len();
    assert_eq!(first["fresh"], versions > 0, "{first}");
    assert_eq!(read(page.api("POST", "/api/news", ""))["fresh"], false);
    let again = read(page.api("GET", "/api/news", ""));
    assert_eq!(again["fresh"], false, "shown twice");
    assert_eq!(
        again["versions"].as_array().expect("versions").len(),
        versions
    );
    let kept = std::fs::read_to_string(home.join(itsanas_node::node::NEWS_FILE)).expect("kept");
    assert!(kept.starts_with(&format!("seen {}", env!("CARGO_PKG_VERSION"))));
}
