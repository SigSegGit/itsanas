//! Setup by the link somebody sent.

use itsanas_coord::directory::Admission;
use itsanas_net::PeerServer;
use itsanas_store::rooms::Rooms;

use super::*;
use crate::desk::Ask;
use crate::testing::{admitting, coordinator_keys, member};

/// The answers of somebody invited: a name, a folder, and the text.
fn invited(base: &Path, username: &str, text: &str) -> Answers {
    Answers {
        account: Some(Account::New {
            username: username.to_owned(),
        }),
        invitation: Some(text.to_owned()),
        ..answers(base)
    }
}

/// A link by `node`, as its page makes it.
fn link(node: &Node) -> String {
    let ask = Ask::new("invitations.save", &[("action", "new"), ("gb", "1")]);
    let made = crate::inviting::answer(node, &ask, itsanas_discover::now_unix())
        .unwrap_or_else(|failure| panic!("{}", failure.message()));
    let made: serde_json::Value = serde_json::from_str(&made).expect("JSON");
    made["made"]["link"].as_str().expect("a link").to_owned()
}

/// On a coordinator that admits by invitation only, a message alone makes a
/// member: the coordinator, pinned to its device, the code and the room come
/// from it. Cut before it registered, the setup run again goes on without the
/// message, and what waits is there once. Sabotage: keep nothing of the message
/// until the end.
#[test]
fn red_team_a_message_alone_makes_a_member_even_after_a_setup_cut_half_way() {
    admitting(Admission::Founding, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let message = format!("Hello!\n\n{}\n", link(&nas));
        let home = dir.path().join("bob");

        // Cut: the name is refused by nobody, and the machine goes off before
        // the registration step.
        let (mut person, _) = Scripted::new(false);
        let service = NoService {
            file: home.with_extension("passphrase"),
        };
        let mut quiet = |_: &Event| {};
        let given = invited(dir.path(), "bob", &message);
        let mut cut = Setup::new(&home, given, &mut person, &service, &mut quiet);
        cut.apply_account().expect("an account");
        drop(cut);

        let again = Answers {
            account: None,
            ..answers(dir.path())
        };
        let (mut person, _) = Scripted::new(false);
        let (events, _) = run(&home, again, &mut person);
        let said = said(&home, &events);
        assert!(said.contains("alice gives this account room"), "{said}");
        let bob = Node::open(&home, PASSPHRASE).expect("open");
        let pin = coordinator_keys().device_id().to_hex();
        assert_eq!(bob.config.coordinator, Some(coordinator.to_string()));
        assert_eq!(bob.config.coordinator_device, Some(pin));
        assert_eq!(bob.invitations_waiting().expect("read").len(), 1);
        let rooms = Rooms::read(&bob.store, &bob.vault).expect("rooms");
        assert_eq!(rooms.taking().count(), 1);
        assert!(
            !home.join("invitation.txt").exists(),
            "the message is left in the home"
        );
    });
}

/// The same message in a second person's hands, where a code is needed: the
/// name is checked, the coordinator refuses the spent code, and they are told.
/// And an invitation whose inviter is not who it says writes nothing at all.
/// Sabotage: make the account before asking the network who invites.
#[test]
fn red_team_a_false_invitation_leaves_no_account_behind() {
    admitting(Admission::Founding, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let real = link(&nas);
        let mut other = itsanas_node::invited::Invitation::read(&real).expect("read");
        "mallory".clone_into(&mut other.name);
        let taken = format!("{} {}", &real[..20], "0");
        for (name, text) in [
            ("bob", other.link()),
            ("alice", real.clone()),
            ("bob", taken),
        ] {
            let home = dir.path().join("none");
            let (mut person, asked) = Scripted::new(false);
            let (events, failed) = run(&home, invited(dir.path(), name, &text), &mut person);
            assert_eq!(failed, Some(Step::Account), "{events:?}");
            assert_eq!(asked.borrow().questions, 0, "words were shown for nothing");
            assert!(!Node::exists(&home), "an account was made under {name}");
        }
        for (name, joins) in [("bob", true), ("carol", false)] {
            let home = dir.path().join(name);
            let (mut person, _) = Scripted::new(false);
            let (events, failed) = run(&home, invited(dir.path(), name, &real), &mut person);
            assert_eq!(failed != Some(Step::Registration), joins, "{events:?}");
        }
    });
}

/// A machine already on another network is told, and keeps its own. Sabotage:
/// let the message choose the coordinator of an account that has one.
#[test]
fn red_team_an_invitation_does_not_move_an_account_to_another_network() {
    admitting(Admission::Open, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let text = link(&nas);
        let home = dir.path().join("bob");
        let (mut bob, _) = Node::create(&home, PASSPHRASE, "bob").expect("create");
        bob.config.coordinator = Some("elsewhere.example:9800".to_owned());
        bob.config.coordinator_device = Some("ab".repeat(32));
        bob.save_config().expect("save");
        let before = bob.config.clone();
        drop(bob);
        let (mut person, _) = Scripted::new(false);
        let (events, failed) = run(&home, invited(dir.path(), "bob", &text), &mut person);
        assert_eq!(failed, Some(Step::Account), "{events:?}");
        let after = Node::open(&home, PASSPHRASE).expect("open").config;
        assert_eq!(after.coordinator, before.coordinator);
        assert_eq!(after.coordinator_device, before.coordinator_device);
    });
}

#[test]
fn an_answers_file_with_an_invitation_names_no_coordinator_beside_it() {
    let base = Path::new("/home/camille");
    let read = |text: &str| answers::parse(text, base).map_err(|why| why.to_string());
    assert!(
        read("invitation = \"hello\"").is_err(),
        "unreadable, and taken"
    );
    let link = itsanas_node::invited::Invitation {
        coordinator: "c.example:9800".to_owned(),
        device: coordinator_keys().device_id(),
        code: None,
        inviter: itsanas_crypto::UserId::from_bytes([7; 32]),
        name: "alice".to_owned(),
        room: None,
        until: 9,
    }
    .link();
    let given = format!("invitation = '{link}'\n");
    assert_eq!(read(&given).expect("read").invitation, Some(link));
    assert!(read(&format!("{given}coordinator = \"d.example:1\"")).is_err());
}
