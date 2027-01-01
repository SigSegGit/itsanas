use itsanas_coord::directory::Admission;
use itsanas_net::PeerServer;

use super::*;
use crate::testing::{admitting, hosting, member, noise, serving_version, with_directory};

const GB: u64 = 1_000_000_000;

fn round(node: &Node) {
    let now = itsanas_discover::now_unix();
    crate::phone::sync_node(node, false, now)
        .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
}

fn asked(node: &Node, what: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let now = itsanas_discover::now_unix();
    answer(node, &Ask::new(what, form), now)
        .map(|said| serde_json::from_str(&said).expect("JSON"))
        .map_err(|failure| failure.message())
}

/// An invitation of `bytes` for "Bob" by `node`, and its link.
fn made(node: &Node) -> String {
    let form = [("action", "new"), ("gb", "1"), ("word", "Bob")];
    let made = asked(node, "invitations.save", &form).expect("invited");
    assert!(
        made["made"]["qr"]
            .as_str()
            .expect("a code")
            .starts_with("<svg")
    );
    made["made"]["link"].as_str().expect("a link").to_owned()
}

fn state(node: &Node) -> Value {
    asked(node, "invitations", &[]).expect("list")["invitations"][0].clone()
}

/// From the link to the copies: somebody takes the invitation, their next round
/// shows it to a machine of the inviter, the one after keeps their files there,
/// and the list says who. Nothing else was typed. Sabotage: show nothing at the
/// rounds.
#[test]
fn red_team_an_invitation_accepted_ends_with_copies_at_the_inviters() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let (bob, words) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
        let link = made(&nas);
        assert_eq!(state(&nas)["state"], "waiting");
        bob.store
            .write_file("photo.jpg", &noise(300_000))
            .expect("write");
        bob.store.flush_segment().expect("flush");
        let seen = asked(&bob, "invited", &[("text", &link)]).expect("read");
        assert_eq!(
            (&seen["state"], &seen["name"]),
            (&json!("ok"), &json!("alice"))
        );
        assert_eq!(seen["bytes"], 1u64 << 30, "{seen}");
        for _ in 0..2 {
            // Pressed twice, it is taken once.
            asked(
                &bob,
                "invitations.save",
                &[("action", "accept"), ("text", &link)],
            )
            .expect("accepted");
        }
        let waiting = asked(&bob, "invitations", &[]).expect("list")["showing"].clone();
        assert_eq!(waiting.as_array().map(Vec::len), Some(1), "{waiting}");
        // The account restored on another machine half way uses it there too.
        let second = member(
            &dir.path().join("two"),
            coordinator,
            "bob",
            Some(&words),
            None,
        )
        .0;
        asked(
            &second,
            "invitations.save",
            &[("action", "accept"), ("text", &link)],
        )
        .expect("accepted there");
        hosting(&door, &nas, |_| round(&bob));
        assert_eq!(state(&nas)["state"], "joined");
        assert_eq!(state(&nas)["name"], "bob");
        hosting(&door, &nas, |_| {
            round(&bob);
            round(&second);
        });
        let held = nas.vault.held_bytes_for(bob.store.owner()).expect("held");
        assert!(held >= 300_000, "the room invited to took nothing");
        assert_eq!(
            state(&nas)["others"],
            json!([]),
            "one account is counted twice"
        );
        assert_eq!(
            asked(&bob, "invitations", &[]).expect("list")["showing"],
            json!([])
        );

        let id = state(&nas)["id"].as_str().expect("id").to_owned();
        asked(&nas, "invitations.save", &[("action", "back"), ("id", &id)]).expect("ended");
        let rooms = Rooms::read(&nas.store, &nas.vault).expect("rooms");
        assert_eq!(
            rooms.giving().count(),
            0,
            "the room outlived its invitation"
        );
    });
}

/// A machine of the inviter that runs the version before is not asked, the
/// invitation waits and the list says why. Sabotage: say nothing of it.
#[test]
fn an_older_machine_of_the_inviter_leaves_the_invitation_waiting() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
        let link = made(&nas);
        asked(
            &bob,
            "invitations.save",
            &[("action", "accept"), ("text", &link)],
        )
        .expect("taken");
        let older = itsanas_net::PROTOCOL_VERSION - 1;
        let shown = serving_version(&nas, older, |at| {
            itsanas_node::coordinator::announce(
                &nas,
                &at.to_string(),
                itsanas_discover::now_unix(),
            )
            .expect("announce");
            crate::rooms::chosen(&bob).expect("rooms");
            round(&bob);
            asked(&bob, "invitations", &[]).expect("list")["showing"][0].clone()
        });
        assert_eq!(shown["older"], true, "{shown}");
        assert_eq!(state(&nas)["state"], "waiting");
    });
}

/// What cannot be used is said and changes nothing: one's own, one that is
/// over, one whose name is another account's, one of another network, which is
/// not even contacted. Sabotage: contact the machine a link names before
/// comparing it with the one used here.
#[test]
fn red_team_an_invitation_that_does_not_fit_changes_nothing_and_calls_nobody() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
        let (_eve, _) = member(&dir.path().join("eve"), coordinator, "eve", None, None);
        let link = made(&nas);
        let good = Invitation::read(&link).expect("read");
        let changed = |change: &dyn Fn(&mut Invitation)| {
            let mut other = Invitation::read(&link).expect("read");
            change(&mut other);
            other.link()
        };
        // Somebody's own machine, which says when it is called.
        let trap = std::net::TcpListener::bind("127.0.0.1:0").expect("trap");
        trap.set_nonblocking(true).expect("a trap that never waits");
        let at = trap.local_addr().expect("address").to_string();
        let elsewhere = changed(&|one| {
            one.coordinator.clone_from(&at);
            one.device = nas.store.device_id();
        });
        let cases = [
            ("stranger", changed(&|one| one.name = "eve".to_owned())),
            ("stranger", changed(&|one| one.name = "nobody".to_owned())),
            ("late", changed(&|one| one.until = 5)),
            ("elsewhere", elsewhere.clone()),
            ("unread", link[..link.len() - 7].to_owned()),
        ];
        for (state, text) in &cases {
            assert_eq!(
                asked(&bob, "invited", &[("text", text)]).expect("read")["state"],
                *state
            );
            asked(
                &bob,
                "invitations.save",
                &[("action", "accept"), ("text", text)],
            )
            .expect_err("it was accepted");
        }
        assert_eq!(
            asked(&nas, "invited", &[("text", &link)]).expect("read")["state"],
            "own"
        );
        let rooms = Rooms::read(&bob.store, &bob.vault).expect("rooms");
        assert_eq!(rooms.taking().count(), 0);
        assert_eq!(bob.invitations_waiting().expect("read").len(), 0);
        // A phone's app, before any account: its one network, and no other.
        let only = (good.coordinator.clone(), Some(good.device.to_hex()));
        let reader = Reader {
            only: Some(&only),
            ..Reader::default()
        };
        let now = itsanas_discover::now_unix();
        // The coordinator known here, said to be at that machine's address.
        let moved = changed(&|one| one.coordinator.clone_from(&at));
        for seen in [
            asked(&bob, "invited", &[("text", &moved)]).expect("read"),
            look(&moved, reader, now),
        ] {
            assert_eq!(seen["state"], "ok", "{seen}");
            assert_eq!(seen["coordinator"], good.coordinator.as_str());
        }
        assert_eq!(look(&elsewhere, reader, now)["state"], "elsewhere");
        assert_eq!(look(&link, reader, now)["state"], "ok");
        assert!(is_for(&elsewhere, Some(&only)).is_err() && is_for(&link, Some(&only)).is_ok());
        // Before any choice, one nobody here knows waits for a yes.
        let nobody = Reader::default();
        assert_eq!(look(&elsewhere, nobody, now)["state"], "unasked");
        assert!(told(&elsewhere, now).is_ok_and(|said| said.contains("once you say yes")));
        assert!(checked(&link, nobody, now).is_ok());
        assert!(
            trap.accept().is_err(),
            "a link made this machine call another"
        );
    });
}

/// Nothing is promised that no machine could keep, for no time or for nothing,
/// and the invitations that wait are bounded. Sabotage: count none of them.
#[test]
fn red_team_an_invitation_nobody_could_honour_is_not_made() {
    admitting(Admission::Founding, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let now = itsanas_discover::now_unix();
        for (bytes, days) in [(0, 7), (GB, 0), (GB, 366)] {
            invite(&nas, bytes, "", days, now).expect_err("made");
        }
        nas.config.pledge_bytes = 0;
        invite(&nas, GB, "", 7, now).expect_err("no machine offers space");
        nas.config.pledge_bytes = GB;
        let one = Promise {
            code: [0; 32],
            bytes: GB,
            until: now + DAY,
            made: now,
            word: String::new(),
            uses: Vec::new(),
            over: false,
        };
        for n in 0..u8::try_from(MAX_WAITING).expect("few") {
            let code = [n + 1; 32];
            promises::offer(
                &nas.store,
                &nas.vault,
                &Promise {
                    code,
                    ..one.clone()
                },
            )
            .expect("offer");
        }
        let refused = invite(&nas, GB, "", 7, now).expect_err("one too many");
        assert!(
            refused.message().contains("take one back"),
            "{}",
            refused.message()
        );
        take_back(&nas, &hex(&[1; 32])[..SHORT], now).expect("taken back");
        invite(&nas, GB, "", 7, now).expect("room for one again");
        let said = render(&to_json(&nas, now).expect("list"));
        assert!(said.contains("waiting") && said.contains("ended"), "{said}");
    });
}

/// The code a list shows names one invitation for good: another made since does
/// not take its place, and a number or the start two share names none.
/// Sabotage: take the first of the list.
#[test]
fn red_team_an_invitation_is_taken_back_by_its_code_and_never_by_its_place() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        let now = itsanas_discover::now_unix();
        made(&nas);
        let shown = state(&nas)["id"].as_str().expect("id")[..SHORT].to_owned();
        assert!(render(&to_json(&nas, now).expect("list")).contains(&shown));
        made(&nas);
        for wrong in ["1", "2", "", "zzzzzzzz"] {
            take_back(&nas, wrong, now).expect_err("something was taken back");
        }
        take_back(&nas, &shown, now).expect("taken back");
        let all = to_json(&nas, now).expect("list");
        for one in all["invitations"].as_array().expect("rows") {
            let is_it = one["id"].as_str().expect("id").starts_with(&shown);
            let now = if is_it { "back" } else { "waiting" };
            assert_eq!(one["state"], now, "{all}");
        }
    });
}
