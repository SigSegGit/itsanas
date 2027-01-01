use itsanas_net::{PeerServer, Pledge};

use super::*;
use crate::testing::{PASSPHRASE, serving_pledged};

/// Two machines of one account with the same logs, one of them serving, and
/// `body` given both and where it is.
fn two(body: impl FnOnce(&Node, &Node, &str)) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (there, words) =
        Node::create(&dir.path().join("there"), PASSPHRASE, "camille").expect("node");
    let here = Node::restore(&dir.path().join("here"), PASSPHRASE, "camille", &words.0);
    let here = here.expect("recovered");
    for (one, other) in [(&here, &there), (&there, &here)] {
        let device = other.store.device_id();
        one.store.admit_member(&device, false).expect("member");
    }
    for name in ["a.txt", "b.txt"] {
        here.store.write_file(name, name.as_bytes()).expect("write");
    }
    let segment = here.store.flush_segment().expect("flush").expect("one");
    there.vault.put_segment(&segment).expect("put");
    let server = PeerServer::bind("127.0.0.1:0").expect("bind");
    serving_pledged(&server, &there, Pledge::bytes(1 << 30), |at| {
        body(&here, &there, &at.to_string());
    });
}

fn dial(node: &Node, at: &str) -> PeerClient {
    crate::syncing::connect_peer(at, &node.device, node.store.owner(), None).expect("dial")
}

fn state(node: &Node) -> Vec<Found> {
    read(&node.home).into_values().collect()
}

/// Two machines that show the same are not asked again before a day; one that
/// shows a file otherwise is looked at again an hour later, and only then said,
/// with the file and which machine is wrong. Sabotages: say it the first time;
/// keep nothing of a difference.
#[test]
fn red_team_a_file_two_machines_show_otherwise_is_named_once_confirmed() {
    two(|here, there, at| {
        let now = itsanas_discover::now_unix();
        let look = |now| compare(here, &mut dial(here, at), now);
        look(now);
        let same = state(here);
        assert_eq!((same.len(), same[0].files, same[0].at), (1, 0, now));
        assert!(same_line(here, now).contains("same files"));

        let mut entry = here.store.stat("a.txt").expect("stat").expect("a file");
        entry.content_hash = [9; 32];
        entry.chunks.clear();
        let nothing = itsanas_store::VersionVector::new();
        let shown = there.store.adopt(&[("a.txt", &nothing, &entry)]);
        assert!(shown.expect("adopt"));
        look(now + EVERY - 1);
        assert_eq!(state(here), same, "asked again within the day");

        look(now + EVERY);
        let first = state(here);
        assert_eq!((first[0].files, first[0].seen, first[0].here), (1, 1, 0));
        assert_eq!(lines(here, now), "", "said before it was confirmed");
        assert_eq!(to_json(here, now)[0]["confirmed"], false);
        look(now + EVERY + AGAIN - 1);
        assert_eq!(state(here), first);
        look(now + EVERY + AGAIN);
        let said = lines(here, now);
        assert!(
            said.contains("1 file(s)") && said.contains("a.txt"),
            "{said}"
        );
        assert!(said.contains("as its logs have them"), "{said}");
        assert_eq!(to_json(here, now)[0]["confirmed"], true);
        assert_eq!(same_line(here, now), "");
        // The other machine is in a drawer since: what it showed then is not
        // what heads the status for ever.
        let later = now + 2 * EVERY + itsanas_store::holders::LIVE_FOR;
        assert_eq!(lines(here, later), "");
        assert_eq!(to_json(here, later), json!([]));
        // Known and said: once a day is enough, which reads every log.
        let confirmed = state(here);
        look(now + EVERY + 3 * AGAIN);
        assert_eq!(state(here), confirmed);
    });
}

/// THE ATTACK: a machine that is not of the account, or no longer, asks what
/// it holds. It learns nothing, and this machine asks none either. Sabotage:
/// answer whoever asks.
#[test]
fn red_team_only_a_machine_of_the_account_is_told_what_it_holds() {
    two(|here, there, at| {
        let logs = compared::logs_now(&here.store, &here.vault);
        let logs = logs.expect("logs").expect("sealed");
        assert!(dial(here, at).compare(logs, None).expect("asked").is_some());
        assert_eq!(dial(here, at).compare([0; 32], None).expect("asked"), None);
        let rows = |device: &DeviceId| there.store.admit_member(device, true);
        rows(&here.store.device_id()).expect("revoked");
        assert_eq!(dial(here, at).compare(logs, None).expect("asked"), None);

        let device = there.store.device_id();
        here.store.admit_member(&device, true).expect("revoked");
        compare(here, &mut dial(here, at), itsanas_discover::now_unix());
        assert_eq!(state(here).len(), 0);
    });
}

/// Something written on one machine alone is no difference: nothing is noted,
/// and it is looked at again at the next session. Sabotage: compare whatever
/// the logs are.
#[test]
fn red_team_a_machine_that_is_ahead_is_not_taken_for_one_that_lost_files() {
    two(|here, _, at| {
        here.store.write_file("c.txt", b"c").expect("write");
        compare(here, &mut dial(here, at), 1_000_000);
        here.store.flush_segment().expect("flush");
        compare(here, &mut dial(here, at), 1_000_000);
        assert_eq!(state(here).len(), 0);
    });
}

/// Past the groups that are read there may be more files, and the count says so
/// in the terminal and to the page; with few it is the count. Sabotage: give
/// the count alone.
#[test]
fn red_team_a_count_that_stopped_early_says_at_least() {
    two(|here, there, at| {
        let show = |name: &str| {
            let mut entry = here.store.stat("a.txt").expect("stat").expect("a file");
            entry.chunks.clear();
            let nothing = itsanas_store::VersionVector::new();
            let shown = there.store.adopt(&[(name, &nothing, &entry)]);
            assert!(shown.expect("adopt"));
        };
        let look = || {
            look(here, &mut dial(here, at))
                .expect("asked")
                .expect("said")
        };
        show("one.txt");
        let few = look();
        assert_eq!((few.files, few.more), (1, false));
        assert!(line("PC", &few).starts_with("1 file(s)"));
        for file in 0..60 {
            show(&format!("{file}.txt"));
        }
        let many = look();
        assert!(many.more && many.files < 61, "{many:?}");
        assert!(line("PC", &many).starts_with("at least "));
        assert!(Found::of(&many.to_json()).more, "forgotten in the home");
    });
}

/// A computer whose folder somebody emptied keeps the conflict copies of an
/// older version until they answer: `status` asks for the answer and how to
/// give it, first, and does not blame the computer for those copies. Once
/// answered, a difference is said again. Sabotages: say nothing of what is
/// held; say the difference all the same.
#[test]
fn red_team_files_that_wait_for_an_answer_are_what_status_says() {
    two(|here, _, _| {
        let now = itsanas_discover::now_unix();
        let row = Found {
            at: now,
            files: 16,
            here: 16,
            seen: 2,
            ..Found::default()
        };
        let other = here.store.members().expect("members");
        let other = other.into_iter().find(|one| *one != here.store.device_id());
        let other = other.expect("the other machine").to_hex();
        write(&here.home, &State::from([(other, row)]));
        assert!(lines(here, now).contains("is the one that is wrong"));

        let held = here.store.root().join("held-changes");
        std::fs::write(&held, "since 1\ngone a.txt\ngone b.txt\n").expect("held");
        assert_eq!(lines(here, now), "");
        assert_eq!(to_json(here, now)[0]["confirmed"], false);
        let status = crate::status::render_status(here, None).expect("status");
        assert!(status.starts_with("YOUR ANSWER IS WAITED FOR"), "{status}");
        for way in ["--undo", "--only-here", "--confirm"] {
            assert!(status.contains(&format!("itsanas folder {way}")), "{way}");
        }

        std::fs::write(&held, "since 1\nrewritten a.txt\n").expect("held");
        let status = crate::status::render_status(here, None).expect("status");
        assert!(!status.contains("--only-here"), "{status}");
        std::fs::remove_file(&held).expect("answered");
        assert!(lines(here, now).contains("is the one that is wrong"));
    });
}
