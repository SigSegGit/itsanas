//! The round-pace slider: the steps served from the one table, the choice
//! posted as seconds into the control file, 30 s and live only in application
//! mode, and a phone told so it can keep a short pace.

use super::*;
use crate::control::{Control, Every};

/// What the page was told, in order.
#[derive(Default)]
struct Told(Mutex<Vec<(String, String)>>);

impl Host for Told {
    fn event(&self, name: &str, value: &str) {
        self.0
            .lock()
            .expect("lock")
            .push((name.to_owned(), value.to_owned()));
    }
}

fn pace(page: &Page) -> serde_json::Value {
    let state = page.api("GET", "/api/state", "").body;
    let state: serde_json::Value = serde_json::from_str(&state).expect("the state is JSON");
    state["settings"]["pace"].clone()
}

fn posted(steps: &serde_json::Value) -> Vec<String> {
    steps
        .as_array()
        .expect("steps")
        .iter()
        .map(|step| step["every"].as_str().expect("every").to_owned())
        .collect()
}

/// Sabotage: send every step whatever the mode, or take 30 s outside it.
#[test]
fn the_pace_slider_posts_seconds_and_hides_thirty_seconds_and_live_without_app_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    crate::test_fixtures::fake_node(&home, "alice", None);
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());

    let plain = pace(&page);
    assert_eq!(plain["at"], "auto");
    let steps = posted(&plain["steps"]);
    assert_eq!(steps.len(), 13, "{steps:?}");
    assert_eq!(steps.first().map(String::as_str), Some("auto"));
    assert_eq!(steps.last().map(String::as_str), Some("60"));
    assert!(
        !steps.iter().any(|step| step == "30" || step == "live"),
        "30 s or live offered outside application mode: {steps:?}"
    );

    let saved = page.api("POST", "/api/control", "action=interval&every=600");
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert_eq!(Control::read(&home).expect("control").interval, Some(600));
    assert_eq!(pace(&page)["at"], "600");
    for refused in ["30", "live"] {
        let reply = page.api(
            "POST",
            "/api/control",
            &format!("action=interval&every={refused}"),
        );
        assert_eq!(reply.status, 409, "{refused}: {}", reply.body);
        assert!(reply.body.contains("application mode"), "{}", reply.body);
    }

    Control {
        app: Some(1),
        ..Control::read(&home).expect("control")
    }
    .write(&home)
    .expect("app mode on");
    let app = posted(&pace(&page)["steps"]);
    assert_eq!(app.len(), 15);
    assert_eq!(app[13..], ["30".to_owned(), "live".to_owned()]);
    let live = page.api("POST", "/api/control", "action=interval&every=live");
    assert_eq!(live.status, 200, "{}", live.body);
    assert_eq!(Control::read(&home).expect("control").every(), Every::Live);
    assert_eq!(pace(&page)["at"], "live");
}

/// A phone has the slider and is told the step, so a pace under fifteen
/// minutes starts its foreground service; an iPhone has no background to pace.
#[test]
fn a_phone_is_told_the_pace_and_an_iphone_has_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    crate::test_fixtures::fake_node(&home, "alice", None);
    let told = Arc::new(Told::default());
    let host = Arc::clone(&told);
    let phone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.phone = true;
        b.host = host;
    });
    let reply = phone.api("POST", "/api/control", "action=interval&every=300");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        told.0.lock().expect("lock").as_slice(),
        [("pace".to_owned(), "300".to_owned())],
        "the app was not told the pace chosen"
    );
    drop(phone);
    let iphone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::IPHONE;
        b.phone = true;
    });
    let refused = iphone.api("POST", "/api/control", "action=interval&every=300");
    assert_eq!(refused.status, 403, "{}", refused.body);
}
