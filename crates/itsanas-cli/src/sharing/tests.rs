use itsanas_net::protocol::PROTOCOL_WITH_SHARED_FOLDERS;
use itsanas_net::{PeerServer, PeerService, Pledge};

use itsanas_net::service::shared::Asks as _;

use super::*;
use crate::testing::{hosting, member, serving_version, with_directory};

fn round(node: &Node) {
    let now = itsanas_discover::now_unix();
    crate::phone::sync_node(node, false, now)
        .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
}

/// The folder at `place` of `node`, by path under it.
fn shows(node: &Node, place: &str) -> Vec<(String, Vec<u8>)> {
    let under = format!("{place}/");
    let listing = itsanas_store::catalogue(&node.store, &node.vault).expect("list");
    listing
        .files
        .iter()
        .filter_map(|file| {
            let rest = file.path.strip_prefix(&under)?.to_owned();
            let content = node.store.read_file(&file.path).expect("read");
            Some((rest, content.expect("here")))
        })
        .collect()
}

fn word(node: &Node) -> String {
    let shown = to_json(node).expect("json");
    shown["shares"][0]["state"]
        .as_str()
        .unwrap_or("none")
        .to_owned()
}

const FOLDER: &str = "photos/trip";
const THERE: &str = "Shared/alice/trip";

/// Second audit, 2026-12-26: a name is the coordinator's word, and one that
/// lies gives a folder to an account of its own. The code of the account meant,
/// typed after the name, is held to; and a name that was somebody else's here
/// is not given anything without it. Sabotages: do not compare the code; do not
/// look at who had the name.
#[test]
fn red_team_a_name_answered_with_another_account_is_given_nothing() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let (nas, _) = member(&dir.path().join("nas"), coordinator, "alice", None, None);
        let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
        nas.store.write_file("photos/a.jpg", b"a").expect("write");
        let agreed = || Shares::read(&nas.store, &nas.vault).expect("shares");
        let code = bob.store.owner().short();

        let refused = give(&nas, "photos", "bob#0123456789ab", true).expect_err("another");
        assert!(refused.message().contains(&code), "{}", refused.message());
        assert_eq!(agreed().all().count(), 0);

        // The name was another account's: taken since, or a lie.
        let earlier = Share {
            id: ShareId::random().expect("random"),
            side: Side::Gives,
            account: UserId::from_bytes([9; 32]),
            name: "bob".to_owned(),
            folder: "old".to_owned(),
            may_edit: false,
            stands: false,
        };
        sharing::agree(&nas.store, &nas.vault, &earlier).expect("agree");
        assert!(give(&nas, "photos", "bob", true).is_err());
        assert_eq!(agreed().standing().count(), 0);
        give(&nas, "photos", &format!("bob#{code}"), true).expect("the person said which");
        let kept = agreed();
        let share = kept.standing().next().expect("a share");
        assert_eq!((&*share.name, share.account), ("bob", bob.store.owner()));
        let said = to_json(&nas).expect("json");
        assert_eq!(said["shares"][0]["code"], code, "{said}");
    });
}

/// Who gives a folder knows what the other side changed, not what it received:
/// told "up to date", they delete their photos. And a file on none of the
/// machines met is counted. Sabotage: one word for both sides.
#[test]
fn red_team_up_to_date_is_said_only_by_the_side_that_received() {
    let row = |gives: bool, state: &str, absent: u64| {
        let share = json!({
            "id": "0123456789", "gives": gives, "name": "bob", "folder": "trip",
            "may_edit": true, "state": state, "absent": absent,
        });
        render(&json!({ "said": "", "offers": [], "shares": [share] }))
    };
    assert!(row(false, "whole", 0).contains("up to date"));
    let gives = row(true, "whole", 0);
    assert!(!gives.contains("up to date"), "{gives}");
    let left = row(false, "coming", 800);
    assert!(left.contains("on its way: 800 files"), "{left}");
}

/// A NAS and a phone nobody can dial, of two accounts, over real connections
/// and a real coordinator: the phone finds the offer by the name, accepts, and
/// what each writes, the other has; stopped, nothing moves. Sabotages: do not
/// give the listener its turn; serve a device whose claim nobody confirmed.
#[test]
fn red_team_a_phone_and_a_nas_of_two_accounts_keep_one_folder() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let (phone, _) = member(&dir.path().join("phone"), coordinator, "bob", None, None);
        let meet = |times: usize| {
            hosting(&door, &nas, |_| (0..times).for_each(|_| round(&phone)));
        };
        nas.store
            .write_file("photos/trip/a.jpg", b"a")
            .expect("write");
        nas.store.write_file("diary.txt", b"secret").expect("write");
        assert!(give(&nas, "photos/none", "bob", true).is_err());
        assert!(give(&nas, FOLDER, "nobody-here", true).is_err());
        give(&nas, FOLDER, "bob", true).expect("give");
        assert_eq!(word(&nas), "waiting");

        look_at(&phone, "alice", itsanas_discover::now_unix()).expect("look");
        meet(1);
        let offer = to_json(&phone).expect("json")["offers"][0].clone();
        assert_eq!(offer["name"], "alice", "{offer}");
        assert!(status_lines(&phone).contains("\"trip\" with you"));
        assert!(shows(&phone, THERE).is_empty(), "written before a yes");
        let id = offer["id"].as_str().expect("id").to_owned();
        answer(&phone, &id[..6], true).expect("accept");
        assert_eq!(status_lines(&phone), "");
        meet(1);
        assert_eq!(shows(&phone, THERE), [("a.jpg".to_owned(), b"a".to_vec())]);
        assert_eq!(word(&phone), "whole");

        phone
            .store
            .write_file("Shared/alice/trip/b.jpg", b"from the phone")
            .expect("write");
        meet(1);
        assert_eq!(shows(&nas, FOLDER), shows(&phone, THERE));
        assert_eq!(shows(&nas, FOLDER).len(), 2);
        assert_eq!(word(&nas), "whole");
        assert!(itsanas_node::sharing::took(&nas).0, "the loop is not told");

        stop(&nas, &id).expect("stop");
        nas.store
            .write_file("photos/trip/c.jpg", b"c")
            .expect("write");
        meet(2);
        assert_eq!(shows(&phone, THERE).len(), 2);
        assert_eq!(word(&phone), "none", "still said to go on");
        assert_eq!(crate::rooms::machines_of(&phone, &[]).len(), 0);
    });
}

/// THE ATTACK: Bob withdrew his lost phone, whose keys still sign for his
/// account. It reads nothing more of what Alice shares. Sabotage: serve whose
/// claim is signed.
#[test]
fn red_team_a_lost_phone_withdrawn_reads_no_shared_folder() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let (lost, words) = member(&dir.path().join("lost"), coordinator, "bob", None, None);
        let bob = dir.path().join("bob");
        let (bob, _) = member(&bob, coordinator, "bob", Some(&words), None);
        nas.store
            .write_file("photos/trip/a.jpg", b"a")
            .expect("write");
        give(&nas, FOLDER, "bob", true).expect("give");
        let now = itsanas_discover::now_unix();
        let device = lost.store.device_id().to_hex();
        crate::devices::withdraw(&bob, &device, now).expect("withdraw");
        let asks = |node: &Node| {
            hosting(&door, &nas, |at| {
                let owner = node.store.owner();
                let mut client =
                    PeerClient::connect(at, &node.device, owner, None).expect("connect");
                let _ = client.present_claim(node.claim_bytes(now + 5));
                let mut line = client.about_shared().expect("new enough");
                line.ask(&itsanas_net::Request::SharedOffers).is_ok()
            })
        };
        assert!(!asks(&lost), "a withdrawn device was told");
        assert!(asks(&bob), "and the account's own was not");
    });
}

/// A machine of an older release is asked nothing it does not know, and the
/// share says what it waits for. Sabotage: ask whatever the version.
#[test]
fn red_team_a_share_with_an_older_machine_waits_and_says_so() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let (nas, _) = member(
            &dir.path().join("nas"),
            coordinator,
            "alice",
            None,
            Some(&door),
        );
        let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
        bob.store
            .write_file("photos/trip/a.jpg", b"a")
            .expect("write");
        give(&bob, FOLDER, "alice", true).expect("give");
        serving_version(&nas, PROTOCOL_WITH_SHARED_FOLDERS - 1, |at| {
            let owner = bob.store.owner();
            let mut client = PeerClient::connect(at, &bob.device, owner, None).expect("connect");
            assert!(!client.knows_shared_folders());
            exchange(&bob, "nas", &mut client);
            assert!(!client.is_broken(), "asked what it does not know");
        });
        assert_eq!(word(&bob), "older");
        let shown = render(&to_json(&bob).expect("json"));
        assert!(
            shown.contains("must be updated; your files stay"),
            "{shown}"
        );
    });
}

/// What a share is, said again or ended, by a person who types what they read.
#[test]
fn a_share_is_made_changed_and_refused_by_what_a_person_types() {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let (alice, _) = member(&dir.path().join("a"), coordinator, "alice", None, None);
        let (bob, _) = member(&dir.path().join("b"), coordinator, "bob", None, None);
        alice
            .store
            .write_file("photos/trip/a.jpg", b"a")
            .expect("write");
        let ask = |form: &[(&str, &str)]| {
            let mut config = alice.config.clone();
            let answered = Ask::new("shared.save", form).answer_for_tests(&alice, &mut config);
            answered.map(|text| serde_json::from_str::<Value>(&text).expect("JSON"))
        };
        let gives = |folder, rights| {
            let form = [
                ("action", "give"),
                ("folder", folder),
                ("name", "bob"),
                ("rights", rights),
            ];
            ask(&form)
        };
        assert!(gives("photos/trip", "all").is_err());
        assert!(gives("", "edit").is_err() && gives(".itsanas", "edit").is_err());
        let shown = gives("/photos/trip/", "edit").expect("give");
        assert_eq!(shown["shares"][0]["may_edit"], true, "{shown}");
        let again = gives("photos/trip", "read").expect("give");
        assert_eq!(again["shares"].as_array().map(Vec::len), Some(1));
        assert_eq!(again["shares"][0]["may_edit"], false);
        assert_eq!(again["shares"][0]["id"], shown["shares"][0]["id"]);
        assert!(gives("photos", "edit").is_err(), "a folder around it");

        let service = PeerService::new(&alice.store, &alice.vault, Pledge::gigabytes(1));
        assert!(format!("{service:?}").contains("PeerService"));
        let offered = |times: usize| {
            for _ in 0..times {
                bob.take_shared(
                    alice.store.owner(),
                    &mut |request: &itsanas_net::Request| {
                        let answer = itsanas_net::service::shared::Shares::answer(
                            &alice,
                            bob.store.owner(),
                            request,
                        );
                        Ok(answer)
                    },
                    &Limits::now(&|_| Some(alice.store.owner())),
                );
            }
            to_json(&bob).expect("json")
        };
        let id = offered(1)["offers"][0]["id"]
            .as_str()
            .expect("id")
            .to_owned();
        assert!(answer(&bob, "", true).is_err() && answer(&bob, "zz", true).is_err());
        bob.store
            .write_file("Shared/alice/trip/mine", b"mine")
            .expect("write");
        answer(&bob, &id, true).expect("accept");
        let taken = to_json(&bob).expect("json");
        assert_eq!(taken["shares"][0]["folder"], "Shared/alice/trip (2)");
        assert!(taken["offers"].as_array().is_some_and(Vec::is_empty));

        // More than he accepted is another question, for the same place.
        let widened = gives("photos/trip", "edit").expect("give");
        assert_eq!(widened["shares"].as_array().map(Vec::len), Some(1));
        let asked = offered(1);
        assert!(asked["shares"].as_array().is_some_and(Vec::is_empty));
        assert_eq!(asked["offers"][0]["id"], widened["shares"][0]["id"]);
        assert_ne!(asked["offers"][0]["id"], id);
        let id = asked["offers"][0]["id"].as_str().expect("id").to_owned();
        answer(&bob, &id, true).expect("accept");
        let taken = to_json(&bob).expect("json");
        assert_eq!(taken["shares"][0]["folder"], "Shared/alice/trip (2)");
        assert_eq!(taken["shares"][0]["may_edit"], true);
        stop(&bob, &id).expect("stop");
        assert!(offered(2)["offers"].as_array().is_some_and(Vec::is_empty));
        assert!(stop(&bob, &id).is_err());
    });
}
