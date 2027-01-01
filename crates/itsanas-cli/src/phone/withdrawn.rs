//! What a machine wrote before the account withdrew it, on the machines there
//! then and on those set up later.

use std::net::SocketAddr;
use std::path::Path;

use itsanas_node::{Node, coordinator};

use super::{get_file, sync_node, unix_now};
use crate::testing::{phone, serving, with_directory};

struct Account {
    dir: tempfile::TempDir,
    coordinator: SocketAddr,
    phrase: String,
}

impl Account {
    /// An account and its first machine.
    fn new(coordinator: SocketAddr) -> (Self, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (first, phrase) = phone(&dir.path().join("old"), coordinator, "camille", None);
        let account = Self {
            dir,
            coordinator,
            phrase,
        };
        (account, first)
    }

    fn machine(&self, name: &str) -> Node {
        let home = self.dir.path().join(name);
        phone(&home, self.coordinator, "camille", Some(&self.phrase)).0
    }
}

/// `node` meets `host`, which does then what its daemon does with what came.
fn meets(node: &mut Node, host: &Node) {
    serving(host, |at| {
        node.config.peers = vec![at.to_string()];
        for _ in 0..2 {
            sync_node(node, false, unix_now()).expect("round");
        }
    });
    itsanas_net::session::drain_vault(&host.store, &host.vault).expect("drain");
}

fn write(node: &Node, path: &str) {
    node.store.write_file(path, path.as_bytes()).expect("write");
    node.store.flush_segment().expect("flush");
}

/// What the coordinator answers changes nothing: these were never enrolled.
fn withdraws(node: &Node, gone: &Node) {
    let _ = coordinator::withdraw_device(node, gone.store.device_id(), unix_now());
    assert!(
        node.store
            .is_revoked(&gone.store.device_id())
            .expect("roster")
    );
}

/// The same as versions up to 0.1.34 did it: the claim, and no end.
fn withdraws_as_before(node: &Node, gone: &Node) {
    let (owner, device) = (gone.store.owner(), gone.store.device_id());
    let claim = itsanas_coord::claim::NodeClaim {
        owner,
        device,
        pledged_bytes: 0,
        issued_unix: unix_now(),
        revoked: true,
    }
    .sign(&node.user);
    node.store.admit_member(&device, true).expect("roster");
    let bytes = postcard::to_stdvec(&claim).expect("encode");
    let kept = node.vault.keep_our_claim(device, owner, &bytes);
    kept.expect("kept");
}

fn holds(node: &Node, path: &str) -> bool {
    let read = node.store.read_file(path).expect("read");
    read.is_some_and(|read| read == path.as_bytes())
}

fn lists(node: &Node, path: &str) -> bool {
    let all = itsanas_store::catalogue(&node.store, &node.vault).expect("listing");
    all.files.iter().any(|file| file.path == path)
}

/// `host` is handed `of`'s whole log, as by a host that did not know yet.
fn hand_over(of: &Node, host: &Node) {
    let chain = of.store.segments().expect("chain");
    for segment in &chain {
        let _ = host.vault.put_segment(segment);
    }
    let heads = host.vault.heads_for(of.store.owner()).expect("heads");
    let here = heads.iter().find(|(at, _, _)| *at == of.store.device_id());
    assert_eq!(here.map(|(_, _, length)| *length), Some(chain.len() as u64));
}

/// Fourth audit, 2026-12-27: once a machine was withdrawn, nobody applied its
/// log: a computer set up later never got its files, one that had only listed
/// them could never open them, and a delete it had made and nobody had applied
/// yet was lost. Sabotage: admit nothing of a withdrawn machine's log.
#[test]
fn red_team_what_a_machine_wrote_before_it_was_withdrawn_reaches_every_other() {
    with_directory(|coordinator, _| {
        let (account, mut old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        write(&old, "gone.txt");
        let (mut desk, mut listing) = (account.machine("desk"), account.machine("listing"));
        meets(&mut desk, &old);
        assert!(holds(&desk, "photo.jpg") && holds(&desk, "gone.txt"));
        serving(&desk, |at| {
            listing.config.peers = vec![at.to_string()];
            sync_node(&listing, true, unix_now()).expect("a round that only lists");
        });
        assert!(lists(&listing, "photo.jpg") && !holds(&listing, "photo.jpg"));

        // Its last word is on the desk, and not applied there.
        old.store.remove_file("gone.txt").expect("delete");
        old.store.flush_segment().expect("flush");
        serving(&desk, |at| {
            old.config.peers = vec![at.to_string()];
            sync_node(&old, false, unix_now()).expect("round");
        });
        withdraws(&desk, &old);
        itsanas_net::session::drain_vault(&desk.store, &desk.vault).expect("drain");
        assert!(!holds(&desk, "gone.txt"), "its delete is lost");
        assert!(holds(&desk, "photo.jpg"));

        let mut later = account.machine("later");
        meets(&mut later, &desk);
        assert!(
            holds(&later, "photo.jpg"),
            "a machine set up after the withdrawal has none of its files"
        );
        assert!(!holds(&later, "gone.txt") && !lists(&later, "gone.txt"));

        serving(&desk, |at| {
            listing.config.peers = vec![at.to_string()];
            sync_node(&listing, true, unix_now()).expect("it learns the withdrawal");
            let to = account.dir.path().join("opened.jpg");
            let opened = get_file(&listing, "photo.jpg", to.to_str().expect("utf-8"));
            assert!(
                opened.is_ok(),
                "listed, and no machine can open it: {opened:?}"
            );
        });
    });
}

/// Withdrawn, a stolen machine writes on: whoever hands its log over, nothing it
/// wrote after is applied or listed, and a delete it signs hides nothing.
/// Sabotage: admit the whole log of a machine whose end is known; or take
/// what it pushes.
#[test]
fn red_team_what_a_machine_writes_after_it_was_withdrawn_reaches_no_other() {
    with_directory(|coordinator, _| {
        let (account, mut old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        let mut desk = account.machine("desk");
        meets(&mut desk, &old);
        withdraws(&desk, &old);

        write(&old, "after.jpg");
        old.store.remove_file("photo.jpg").expect("delete");
        old.store.flush_segment().expect("flush");
        serving(&desk, |at| {
            old.config.peers = vec![at.to_string()];
            let _ = sync_node(&old, false, unix_now());
        });
        let heads = desk.vault.heads_for(old.store.owner()).expect("heads");
        assert!(
            heads.iter().all(|(_, _, length)| *length == 1),
            "its log goes on being kept: {heads:?}"
        );
        // From somewhere that had not heard.
        hand_over(&old, &desk);
        itsanas_net::session::drain_vault(&desk.store, &desk.vault).expect("drain");
        // Opened again, it lists from the logs and not from what it had read.
        drop(desk);
        let home = account.dir.path().join("desk");
        let desk = Node::open(&home, crate::testing::PASSPHRASE).expect("open");
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        for node in [&desk, &later] {
            assert!(holds(node, "photo.jpg"), "a delete signed after counts");
            assert!(lists(node, "photo.jpg"));
            assert!(!lists(node, "after.jpg") && !holds(node, "after.jpg"));
        }
    });
}

/// The machine that withdraws had not read all another had: what that one adds
/// is taken by the first and by those set up later. Sabotage: keep the first
/// end said alone.
#[test]
fn red_team_the_farthest_end_any_machine_had_read_is_where_a_log_stops() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "first.jpg");
        let (mut desk, mut pi) = (account.machine("desk"), account.machine("pi"));
        meets(&mut desk, &old);
        write(&old, "second.jpg");
        meets(&mut pi, &old);
        withdraws(&desk, &old);
        assert!(!holds(&desk, "second.jpg"));

        meets(&mut pi, &desk);
        meets(&mut desk, &pi);
        assert!(
            holds(&desk, "second.jpg"),
            "what the other had read is lost"
        );
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        assert!(holds(&later, "first.jpg") && holds(&later, "second.jpg"));
    });
}

/// THE ATTACK: the withdrawn machine kept the account's key. It signs many ends
/// for its own log, as far as the true one and farther, and they took its
/// place: a machine set up later refused the whole log, and had none of its
/// files. Sabotage: keep the ends the log refutes.
#[test]
fn red_team_a_forged_end_takes_the_place_of_no_true_one() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        for name in ["one.jpg", "two.jpg", "three.jpg"] {
            write(&old, name);
        }
        let mut desk = account.machine("desk");
        meets(&mut desk, &old);
        withdraws(&desk, &old);
        let claim = itsanas_coord::claim::NodeClaim {
            owner: old.store.owner(),
            device: old.store.device_id(),
            pledged_bytes: 0,
            issued_unix: unix_now(),
            revoked: true,
        };
        let forged = |length, from: u8| {
            (from..from + 16).map(move |at| itsanas_crypto::LogEnd {
                length,
                last: itsanas_crypto::ObjectId::from_bytes([at; 32]),
            })
        };
        for ends in [forged(3, 239).collect::<Vec<_>>(), forged(2, 200).collect()] {
            let mut bytes = postcard::to_stdvec(&claim.clone().sign(&old.user)).expect("encode");
            let said = itsanas_crypto::SignedEnds::sign(&old.user, claim.device, ends);
            bytes.extend(postcard::to_stdvec(&said).expect("encode"));
            desk.admit_roster(&[bytes]).expect("heard");
        }
        let admitted = desk.store.admitted(&desk.vault, &claim.device);
        assert_eq!(admitted.expect("read"), 3, "the true end is lost");
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        for name in ["one.jpg", "two.jpg", "three.jpg"] {
            assert!(holds(&later, name), "{name}");
        }
    });
}

/// Released versions withdrew without saying where the log ended. A machine that
/// had applied it says so at its next start, as far as it had: not what was
/// pushed to it since. Sabotage: say nothing of a log withdrawn before; or
/// the end of what the vault has.
#[test]
fn red_team_a_machine_withdrawn_by_an_earlier_version_has_its_files_back() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        write(&old, "second.jpg");
        let mut desk = account.machine("desk");
        meets(&mut desk, &old);
        let gone = old.store.device_id();
        withdraws_as_before(&desk, &old);
        write(&old, "after.jpg");
        hand_over(&old, &desk);
        drop(desk);

        let home = account.dir.path().join("desk");
        let desk = Node::open(&home, crate::testing::PASSPHRASE).expect("open");
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        assert!(
            holds(&later, "photo.jpg") && holds(&later, "second.jpg"),
            "the files of a machine withdrawn long ago open nowhere new"
        );
        assert_eq!(desk.store.reads_until(&gone).expect("read"), Some(2));
        assert!(!lists(&later, "after.jpg") && !lists(&desk, "after.jpg"));
    });
}

/// A lost phone had sent its last photos to a machine that is off when it is
/// withdrawn. It had said how long its log was: that much is read once that
/// machine is back, and no more. Sabotage: do not look at what it had said.
#[test]
fn red_team_what_a_lost_machine_had_said_it_wrote_is_still_waited_for() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "first.jpg");
        let (mut desk, off) = (account.machine("desk"), account.machine("off"));
        meets(&mut desk, &old);
        write(&old, "last.jpg");
        let gone = old.store.device_id();
        desk.store.note_known_head(&gone, 2).expect("its word");
        write(&old, "after.jpg");
        // It never heard of the phone: it keeps what was pushed to it.
        hand_over(&old, &off);
        for (_, entry) in old.store.entries().expect("entries") {
            for chunk in &entry.chunks {
                let sealed = old.store.sound_chunk(chunk).expect("read").expect("here");
                off.vault
                    .put_chunk(old.store.owner(), chunk, &sealed)
                    .expect("put");
            }
        }

        withdraws(&desk, &old);
        meets(&mut desk, &off);
        assert!(holds(&desk, "last.jpg"), "sent before, and lost for good");
        assert!(!holds(&desk, "after.jpg") && !lists(&desk, "after.jpg"));
    });
}

/// A phone logged out with no network leaves its id for the next login, and
/// where its log ended: nobody may have read it yet. Sabotage: leave the end
/// out of the note.
#[test]
fn red_team_a_phone_logged_out_with_no_network_keeps_where_its_log_ended() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        let host = account.machine("host");
        hand_over(&old, &host);
        let (gone, owner) = (old.store.device_id(), old.store.owner());
        let end = old.log_end().expect("end");
        let mut again = account.machine("again");
        crate::account::remember_to_withdraw(Path::new(&again.home), gone, owner, end);
        crate::account::withdraw_pending(&again, unix_now());
        assert!(again.store.is_revoked(&gone).expect("roster"));
        let entry = old.store.stat("photo.jpg").expect("stat").expect("file");
        for chunk in &entry.chunks {
            let sealed = old.store.sound_chunk(chunk).expect("read").expect("here");
            host.vault.put_chunk(owner, chunk, &sealed).expect("put");
        }
        meets(&mut again, &host);
        assert!(
            holds(&again, "photo.jpg"),
            "sent, and read by nobody any more"
        );
    });
}

/// The only machine left is another account's: it handed the next one the live
/// claim of the stolen phone, which was a member again there. It hands on the
/// withdrawal, with where the log ends. Sabotage: keep nothing of it.
#[test]
fn red_team_a_host_of_another_account_hands_a_withdrawal_to_the_next_machine() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        let (host, _) = phone(&account.dir.path().join("host"), coordinator, "bob", None);
        let mut desk = account.machine("desk");
        meets(&mut desk, &old);
        let greets = |node: &Node, at: SocketAddr| {
            let to = Some(host.store.device_id());
            let owner = node.store.owner();
            let mut client = itsanas_net::PeerClient::connect(at, &node.device, owner, to)
                .expect("the host answers");
            node.introduce(&mut client, unix_now()).expect("introduce");
        };
        let later = account.machine("later");
        serving(&host, |at| {
            greets(&old, at);
            withdraws(&desk, &old);
            greets(&desk, at);
            greets(&later, at);
        });
        let gone = old.store.device_id();
        assert!(later.store.is_revoked(&gone).expect("roster"));
        assert_eq!(later.store.reads_until(&gone).expect("read"), Some(1));
    });
}

/// The chunks of `path`, a file of `of`, put in the vault of `host`.
fn hand_content(of: &Node, path: &str, host: &Node) {
    let entry = of.store.stat(path).expect("stat").expect("file");
    for chunk in &entry.chunks {
        let sealed = of.store.sound_chunk(chunk).expect("read").expect("here");
        host.vault
            .put_chunk(of.store.owner(), chunk, &sealed)
            .expect("put");
    }
}

/// What a phone wrote last, with no network, went with it at its logout: no host
/// has its log up to the end the note says. What they have is from before that
/// end, and was refused whole. Sabotage: admit a log at one of its ends alone.
#[test]
fn red_team_a_log_that_stops_short_of_its_end_is_still_applied() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        write(&old, "second.jpg");
        let host = account.machine("host");
        hand_over(&old, &host);
        hand_content(&old, "photo.jpg", &host);
        hand_content(&old, "second.jpg", &host);
        write(&old, "never-sent.jpg");
        let (gone, owner) = (old.store.device_id(), old.store.owner());
        let end = old.log_end().expect("end");
        assert_eq!(end.map(|end| end.length), Some(3));
        let mut again = account.machine("again");
        crate::account::remember_to_withdraw(Path::new(&again.home), gone, owner, end);
        crate::account::withdraw_pending(&again, unix_now());
        meets(&mut again, &host);
        assert!(
            holds(&again, "photo.jpg") && holds(&again, "second.jpg"),
            "two files never sent cost all those that were"
        );
        let mut later = account.machine("later");
        meets(&mut later, &again);
        assert!(holds(&later, "photo.jpg") && holds(&later, "second.jpg"));
    });
}

/// A stolen machine reaches one that has not heard yet, and deletes there. That
/// one says where it had read the log as of the withdrawal, not as of the day it
/// heard: the others had closed the log, and applied the deletes on its word.
/// Sabotage: say the end of what the vault has, or nothing; or wait for what the stolen
/// machine said of its log since.
#[test]
fn red_team_what_a_stolen_machine_sends_to_one_that_has_not_heard_stays_there() {
    with_directory(|coordinator, _| {
        let (account, mut old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        let (mut desk, mut laptop) = (account.machine("desk"), account.machine("laptop"));
        meets(&mut desk, &old);
        write(&old, "second.jpg");
        meets(&mut laptop, &old);
        withdraws(&desk, &old);

        std::thread::sleep(std::time::Duration::from_millis(1_100));
        old.store.remove_file("photo.jpg").expect("delete");
        old.store.flush_segment().expect("flush");
        meets(&mut old, &laptop);
        let gone = old.store.device_id();
        laptop.store.note_known_head(&gone, 3).expect("its word");
        let heads = laptop.vault.heads_for(old.store.owner()).expect("heads");
        assert!(
            heads.iter().any(|(of, _, at)| *of == gone && *at == 3),
            "fixture: the laptop took the delete"
        );

        meets(&mut laptop, &desk);
        meets(&mut desk, &laptop);
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        meets(&mut later, &laptop);
        for node in [&desk, &later, &laptop] {
            assert_eq!(node.store.reads_until(&gone).expect("read"), Some(2));
        }
        for node in [&desk, &later] {
            assert!(
                holds(node, "second.jpg"),
                "what the laptop had read before the withdrawal is lost"
            );
            assert!(
                holds(node, "photo.jpg") && lists(node, "photo.jpg"),
                "a delete signed after the withdrawal came through a sibling"
            );
        }
    });
}

/// The disk of the vault is unplugged when a stolen phone is withdrawn: the
/// claim was kept in the vault that stands in for it, thrown away at the next
/// start, and the phone's old one was handed out again. Sabotage: look, at the
/// start, at the withdrawals of the vault alone; or forget which end was said.
#[test]
fn red_team_a_withdrawal_made_without_the_vaults_disk_outlives_it() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        let mut desk = account.machine("desk");
        meets(&mut desk, &old);
        let gone = old.store.device_id();
        desk.admit_roster(&[old.claim_bytes(unix_now())])
            .expect("its live claim");
        drop(desk);

        let home = account.dir.path().join("desk");
        let away = Node::open_away(&home, crate::testing::PASSPHRASE).expect("open away");
        withdraws(&away, &old);
        drop(away);
        for _ in 0..2 {
            let desk = Node::open(&home, crate::testing::PASSPHRASE).expect("open");
            let claims = desk.vault.claims_for(desk.store.owner()).expect("claims");
            let said = desk.withdrawals().expect("withdrawals");
            assert_eq!(said.len(), 1, "nobody is told of the withdrawal");
            assert_eq!(claims, said, "its live claim is handed out again");
            assert_eq!(desk.store.reads_until(&gone).expect("read"), Some(1));
        }
        let desk = Node::open(&home, crate::testing::PASSPHRASE).expect("open");
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        assert!(later.store.is_revoked(&gone).expect("roster"));
        assert!(holds(&later, "photo.jpg"));
    });
}

/// How far the log of a machine withdrawn by an earlier version had been applied
/// is in the store of the one that applied it alone. That store goes once its
/// passphrase was replaced and its files have copies elsewhere, and the
/// withdrawn machine's opened nowhere any more. Sabotage: leave what it knew of
/// the withdrawn ones there.
#[test]
fn red_team_replacing_the_passphrase_keeps_where_withdrawn_logs_ended() {
    with_directory(|coordinator, _| {
        let (account, old) = Account::new(coordinator);
        write(&old, "photo.jpg");
        write(&old, "second.jpg");
        let (mut desk, host) = (account.machine("desk"), account.machine("host"));
        meets(&mut desk, &old);
        let gone = old.store.device_id();
        withdraws_as_before(&desk, &old);
        write(&old, "after.jpg");
        hand_over(&old, &desk);
        // On a host too: nothing holds the old store back.
        let kept_at = host.store.device_id();
        desk.store.note_seen_at(&kept_at, unix_now()).expect("seen");
        for path in ["photo.jpg", "second.jpg"] {
            hand_content(&old, path, &host);
            let entry = old.store.stat(path).expect("stat").expect("file");
            let noted = desk
                .store
                .record_stored_at(&entry.chunks, &kept_at, unix_now());
            noted.expect("held");
        }
        drop(desk);

        // What `forgot` does, before it brings what the old node had alone.
        let home = account.dir.path().join("desk");
        let aside = crate::replaced::beside(&home, 1);
        std::fs::rename(&home, &aside).expect("set aside");
        let made = account.machine("desk");
        let id = made.store.device_id().to_hex();
        drop(made);
        std::fs::remove_dir_all(home.join("vault")).expect("the empty one");
        std::fs::rename(aside.join("vault"), home.join("vault")).expect("moved");
        let marker = home.join("vault").join(itsanas_node::node::VAULT_MARKER);
        std::fs::write(marker, id).expect("marker");
        let desk = Node::open(&home, crate::testing::PASSPHRASE).expect("open");
        let came = crate::replaced::bring(&desk, &aside);
        assert_eq!((came.left, aside.exists()), (Some(0), false));

        assert_eq!(desk.store.reads_until(&gone).expect("read"), Some(2));
        let mut later = account.machine("later");
        meets(&mut later, &desk);
        meets(&mut later, &host);
        assert!(holds(&later, "photo.jpg") && holds(&later, "second.jpg"));
        assert!(!lists(&later, "after.jpg") && !lists(&desk, "after.jpg"));
    });
}
