//! A phone whose app was opened with the link of an invitation.

use itsanas_coord::directory::Admission;
use itsanas_net::PeerServer;

use super::*;
use crate::desk::Ask;
use crate::testing::{admitting, coordinator_keys, member};

/// An app that holds the link it was opened with until it is answered, and
/// what it was told to send.
#[derive(Default)]
struct Opened {
    link: Mutex<Option<String>>,
    sent: Mutex<Vec<String>>,
}

impl Host for Opened {
    fn event(&self, name: &str, value: &str) {
        if name == "invitation" {
            *self.link.lock().expect("lock") = None;
        } else if name == "share" {
            self.sent.lock().expect("lock").push(value.to_owned());
        }
    }
    fn value(&self, name: &str) -> Option<String> {
        (name == "invitation")
            .then(|| self.link.lock().expect("lock").clone())
            .flatten()
    }
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A link opened on a phone is shown by the setup page, writes nothing while it
/// is only looked at, makes the account on the one network the app joins, and
/// is offered no more once the home holds it. One of another network is
/// refused before anything is written. Sabotages: let a phone's page follow a
/// message to any network; offer the link after it was used.
#[test]
fn red_team_a_link_opened_on_a_phone_joins_its_own_network_and_is_offered_once() {
    admitting(Admission::Founding, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let ask = Ask::new("invitations.save", &[("action", "new"), ("gb", "1")]);
        let made = crate::inviting::answer(&nas, &ask, itsanas_discover::now_unix())
            .unwrap_or_else(|failure| panic!("{}", failure.message()));
        let made: serde_json::Value = serde_json::from_str(&made).expect("JSON");
        let link = made["made"]["link"].as_str().expect("a link").to_owned();
        let mut other = itsanas_node::invited::Invitation::read(&link).expect("read");
        other.device = nas.store.device_id();
        let other = other.link().replace('#', "%23");

        let app = Arc::new(Opened::default());
        *app.link.lock().expect("lock") = Some(link.clone());
        let home = dir.path().join("phone");
        let told = Arc::clone(&app);
        let pin = coordinator_keys().device_id().to_hex();
        let only = (coordinator.to_string(), Some(pin));
        let seen = Seen::default();
        let page = Page::start_with(&home, dir.path(), Mode::Setup, &seen, |b| {
            b.features = Features::PHONE;
            b.phone = true;
            b.fixed_coordinator = Some(only);
            b.host = told;
        });
        let state = |page: &Page| -> serde_json::Value {
            serde_json::from_str(&page.api("GET", "/api/state", "").body).expect("JSON")
        };
        assert_eq!(state(&page)["host"]["invitation"], link.as_str());
        let text = link.replace('#', "%23");
        let read = page.api("POST", "/api/invited", &format!("text={text}"));
        assert!(read.body.contains("\"ok\""), "{}", read.body);
        let form = |text: &str| format!("account=new&username=bob&pledge=0&invitation={text}");
        let refused = page.api("POST", "/api/run", &form(&other));
        assert_eq!(refused.status, 400, "{}", refused.body);
        assert!(!home.join("invitation.txt").exists());
        assert!(!crate::node::Node::exists(&home), "written before a yes");
        assert_eq!(state(&page)["host"]["invitation"], link.as_str());

        let started = page.api("POST", "/api/run", &form(&text));
        assert_eq!(started.status, 202, "{}", started.body);
        until("the link is offered for ever", || {
            app.link.lock().expect("lock").is_none()
        });
        let bob = crate::node::Node::open(&home, PASSPHRASE).expect("open");
        assert_eq!(bob.config.coordinator, Some(coordinator.to_string()));
        assert_eq!(bob.invitations_waiting().expect("read").len(), 1);
    });
}

/// The message goes to the system's own sheet, on a shell that has one.
#[test]
fn a_message_to_send_reaches_the_sheet_of_a_phone_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    for phone in [true, false] {
        let app = Arc::new(Opened::default());
        let told = Arc::clone(&app);
        let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
            b.host = told;
            if phone {
                b.features = Features::PHONE;
                b.phone = true;
            }
        });
        let answer = page.api("POST", "/api/host", "name=share&value=hello");
        assert_eq!(answer.status, if phone { 200 } else { 403 });
        let sent = app.sent.lock().expect("lock").len();
        assert_eq!(sent, usize::from(phone));
    }
}
