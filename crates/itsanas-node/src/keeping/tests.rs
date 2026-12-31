//! Tests of what a machine keeps, fetches and lets go of.

use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_net::{PeerClient, PeerServer, PeerService, Pledge};
use itsanas_policy::keeping::{Keeping, Order};
use itsanas_store::{ChunkerConfig, Presence, Store, Vault};

use super::{FREED_PER_ROUND, KeepingReport, round, turn_of};

mod always;
mod held;
mod private;

struct Machine {
    _dir: tempfile::TempDir,
    store: Store,
    vault: Vault,
    device: DeviceKeys,
}

fn machine(master: &MasterSecret, seed: u8) -> Machine {
    let dir = tempfile::tempdir().expect("temp dir");
    let device = DeviceKeys::from_seed(&SecretBytes::new([seed; 32]));
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(master),
        DeviceKeys::from_seed(&device.seed()),
        ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Machine {
        _dir: dir,
        store,
        vault,
        device,
    }
}

/// Stops the accept loop even when the body panics, so a failed assertion
/// fails instead of hanging — the same guard, for the same reason, as the
/// one in `itsanas-net`'s two-node tests.
struct StopOnDrop<'a>(&'a AtomicBool, std::net::SocketAddr);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

fn with_server<T>(host: &Machine, body: impl FnOnce(std::net::SocketAddr) -> T) -> T {
    let server = PeerServer::bind("127.0.0.1:0").expect("bind loopback");
    let address = server.local_addr().expect("local address");
    let shutdown = AtomicBool::new(false);
    let service = PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1))
        .with_owners(&itsanas_net::Unscoped);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&service, &host.device, &shutdown);
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address)
    })
}

fn sync(small: &Machine, big: &Machine, keeping: &Keeping) -> KeepingReport {
    with_server(big, |address| {
        let mut client =
            PeerClient::connect(address, &small.device, small.store.owner(), None).unwrap();
        round(
            &small.store,
            &small.vault,
            keeping,
            &mut client,
            itsanas_net::session::Scope::Everything,
        )
        .expect("a selective round is not an error")
        .1
    })
}

/// Record a second live holder for everything this device holds.
///
/// Releasing needs `SAFE_TO_RELEASE` other live machines, and these tests
/// run against one server. A second peer would be a second `with_server`
/// and a second thread to prove the same thing about the *choice*; the
/// ledger is the input the decision reads, so it is written directly.
/// `content_is_not_released_until_two_other_machines_have_it` is where the
/// threshold itself is tested. `peer` is the server of the test.
fn note_a_second_holder(machine: &Machine, peer: &Machine) {
    let held: Vec<_> = machine
        .store
        .entries()
        .expect("entries")
        .into_iter()
        .flat_map(|(_, entry)| entry.chunks)
        .collect();
    let elsewhere = DeviceKeys::from_seed(&SecretBytes::new([0xEE; 32])).device_id();
    machine
        .store
        .record_holders(&held, &elsewhere)
        .expect("record");
    // And it has answered a challenge: without this line the helper fabricates exactly the forged record an
    // attacker writes with `Request::Hosted`: a device that has been heard
    // from and has never proved it stores anything. `Store::release` used
    // to accept that, and these tests passed *because* it did.
    // Of this account, as every machine here is: two of nobody known are one
    // proof, and one member alone would have the others' logs refused.
    let now = itsanas_store::now_unix();
    let holders = machine.store.held_by_each(now).expect("holders");
    let peer = peer.store.device_id();
    for device in holders.iter().map(|held| &held.device).chain([&peer]) {
        machine.store.admit_member(device, false).expect("member");
    }
    machine.store.note_audit(&elsewhere, true).expect("audit");
}

fn tight() -> Keeping {
    // Smallest-first, and a budget that fits either the large file alone or
    // the small one, but not both. Ordering by size rather than by date
    // because `write_file` stamps the current second, and files written in
    // one test share it — a test whose ordering key is constant is not
    // testing an ordering.
    Keeping {
        budget: Some(250 * 1024),
        order: Order::Smallest,
        only: Vec::new(),
    }
}

/// A device short of room lets go of what it holds to make room for
/// something the order ranks higher.
///
/// The property that separates a budget from a ratchet, and the one the
/// first version did not have: it filled up once and from then on nothing
/// new could ever arrive, because nothing old could ever leave. Measured on
/// a real device before this existed — told to keep 200 KiB, holding 907
/// KiB, with no path back down.
#[test]
fn a_full_device_makes_room_for_a_better_ranked_file() {
    let master = MasterSecret::from_bytes([0x5C; 32]);
    let big = machine(&master, 80);
    let small = machine(&master, 81);
    let keeping = tight();

    big.store
        .write_file("big.bin", &vec![1u8; 200 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");

    let first = sync(&small, &big, &keeping);
    assert_eq!(first.fetched, 1, "the first round fetched nothing");
    assert!(
        small.store.read_file("big.bin").expect("read").is_some(),
        "the only file that fits was not taken"
    );
    note_a_second_holder(&small, &big);

    // A smaller file appears. It now outranks the large one, and there is
    // not room for both.
    big.store
        .write_file("small.bin", &vec![2u8; 100 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");

    let second = sync(&small, &big, &keeping);

    assert_eq!(second.released, 1, "nothing was let go of to make room");
    assert!(
        second.freed >= 200 * 1024,
        "letting go of a 200 KiB file freed only {} bytes",
        second.freed
    );
    assert!(
        small.store.read_file("small.bin").expect("read").is_some(),
        "the better-ranked file never arrived"
    );
    assert!(
        small.store.read_file("big.bin").expect("read").is_none(),
        "the device kept both and is over its limit"
    );

    // Released, not deleted: the account still has it, and this device can
    // still see it and ask for it.
    let listing = itsanas_store::catalogue(&small.store, &small.vault).expect("catalogue");
    let released = listing
        .files
        .iter()
        .find(|file| file.path == "big.bin")
        .expect("the released file vanished from the account");
    assert_eq!(released.presence, Presence::Absent);
}

/// A device that lets go of content tells its peer, and the peer stops
/// counting it as a copy.
///
/// Without this the release makes the device a liar: every ledger that
/// recorded it goes on reporting a copy that is not there, and the number
/// somebody consults before believing their data is safe is inflated by
/// exactly the machine that just made room. The audit would find it
/// eventually — sixteen chunks per peer per round, which on a million-chunk
/// account is most of a year.
#[test]
fn releasing_content_withdraws_this_device_from_the_peers_ledger() {
    let master = MasterSecret::from_bytes([0x6D; 32]);
    let big = machine(&master, 82);
    let small = machine(&master, 83);
    let keeping = tight();

    big.store
        .write_file("big.bin", &vec![3u8; 200 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");
    let chunks = big
        .store
        .stat("big.bin")
        .expect("stat")
        .expect("here")
        .chunks;

    sync(&small, &big, &keeping);
    note_a_second_holder(&small, &big);

    // The holder's own ledger learns the small device has them, the way it
    // does in production: by pushing, and being told there is nothing
    // missing.
    with_server(&small, |address| {
        let mut client =
            PeerClient::connect(address, &big.device, big.store.owner(), None).unwrap();
        itsanas_net::session::push_scoped(
            &big.store,
            &mut client,
            itsanas_net::session::Scope::Everything,
        )
        .expect("push");
    });

    let recorded = big
        .store
        .remote_holders(&chunks[0])
        .expect("holders")
        .into_iter()
        .filter(|holder| holder.device == small.device.device_id())
        .count();
    assert_eq!(
        recorded, 1,
        "the holder never recorded the small device, so this test proves nothing"
    );

    // Now the small device makes room, which means letting that file go.
    big.store
        .write_file("small.bin", &vec![4u8; 100 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");

    let report = sync(&small, &big, &keeping);
    assert_eq!(report.released, 1, "nothing was released");
    assert!(report.told_the_peer, "the peer was never told");

    let still = big
        .store
        .remote_holders(&chunks[0])
        .expect("holders")
        .into_iter()
        .filter(|holder| holder.device == small.device.device_id())
        .count();
    assert_eq!(
        still, 0,
        "the peer still counts a device that let the chunk go as a copy"
    );
}

/// THE ATTACK (§8 2c, the phone's door). A device with a budget takes the
/// selective path, which lists the account from its vault and fetches what
/// it chose. A stranger's segment the host kept -- a free device key, a
/// body sealed under a key that is not the account's -- lands in this
/// vault too, and both the listing and the fetch failed on it: every
/// budgeted round errored, for good, and the phone fetched nothing again.
#[test]
fn red_team_a_forged_chain_does_not_stop_a_budgeted_round() {
    use itsanas_store::{LogEntry, Operation, SegmentEnvelope, VersionVector};

    let master = MasterSecret::from_bytes([0x8F; 32]);
    let big = machine(&master, 86);
    let small = machine(&master, 87);

    big.store
        .write_file("wanted.bin", &vec![6u8; 100 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");

    let stranger = DeviceKeys::from_seed(&SecretBytes::new([0x03; 32]));
    let wrong_root = UserKeys::derive(&MasterSecret::from_bytes([0xE7; 32]));
    let forged = SegmentEnvelope::create(
        wrong_root.oplog_root(),
        big.store.owner(),
        &stranger,
        None,
        vec![LogEntry {
            sequence: 1,
            recorded_unix: 0,
            operation: Operation::Remove {
                path: "wanted.bin".to_owned(),
                version: VersionVector::default(),
            },
        }],
    )
    .expect("forge");
    big.vault
        .put_segment(&forged)
        .expect("a host checks the signature, not membership, so it keeps this");

    let (round_report, keeping) = with_server(&big, |address| {
        let mut client =
            PeerClient::connect(address, &small.device, small.store.owner(), None).unwrap();
        round(
            &small.store,
            &small.vault,
            &tight(),
            &mut client,
            itsanas_net::session::Scope::Everything,
        )
    })
    .unwrap_or_else(|error| {
        panic!(
            "the budgeted round failed outright ({error}): one forged chain stops a \
             phone from fetching anything again"
        )
    });

    assert_eq!(
        keeping.fetched, 1,
        "the file the budget chose was not fetched"
    );
    assert!(
        small.store.read_file("wanted.bin").expect("read").is_some(),
        "the chosen file did not arrive beside the forged chain"
    );
    assert_eq!(
        round_report.pull.refused_devices,
        vec![stranger.device_id()],
        "the round left a chain out without naming its device"
    );
}

/// What the daemon does between two rounds, for a machine with a limit: it
/// takes in what peers pushed into its vault.
fn drain(small: &Machine, keeping: &Keeping) -> itsanas_sync::SyncReport {
    super::drain(&small.store, &small.vault, keeping).expect("drain")
}

/// `big` pushes to `small`, whose vault then holds the sealed chunks of
/// the account's files, as a home machine's does.
fn push_to(small: &Machine, big: &Machine) {
    with_server(small, |address| {
        let mut client =
            PeerClient::connect(address, &big.device, big.store.owner(), None).unwrap();
        itsanas_net::session::push_scoped(
            &big.store,
            &mut client,
            itsanas_net::session::Scope::Everything,
        )
        .expect("push");
    });
}

/// The loop seen on a real machine told to keep 3 GiB: 399 files let go
/// after each round came back from its own vault before the next, and were
/// written to the folder and taken off it every few minutes. An empty file
/// needs no chunk, so it came back from every peer too.
/// Sabotage: drain with nothing left out, or fetch with nothing left out.
#[test]
fn red_team_a_file_let_go_does_not_come_back_from_this_machines_own_vault() {
    let master = MasterSecret::from_bytes([0x91; 32]);
    let big = machine(&master, 90);
    let small = machine(&master, 91);
    let keeping = Keeping {
        only: vec!["kept".to_owned()],
        ..Keeping::everything()
    };
    for (path, bytes) in [
        ("kept/a.bin", vec![1u8; 100 * 1024]),
        ("other/b.bin", vec![2u8; 100 * 1024]),
        ("other/empty", Vec::new()),
    ] {
        big.store.write_file(path, &bytes).expect("write");
    }
    big.store.flush_segment().expect("flush");
    push_to(&small, &big);

    // Everything came in before the limit was set, as it did there.
    itsanas_net::session::drain_vault(&small.store, &small.vault).expect("drain");
    assert_eq!(small.store.list().expect("list").len(), 3);
    note_a_second_holder(&small, &big);
    assert_eq!(sync(&small, &big, &keeping).released, 2);

    for turn in 0..2 {
        let drained = drain(&small, &keeping);
        assert_eq!(drained.adopted, 0, "turn {turn}: taken back from the vault");
        // Looked at once: the same files left out are no reason to read the
        // whole log again.
        assert_eq!(drained.left_out, 2 * (1 - turn), "turn {turn}");
        assert_eq!(
            sync(&small, &big, &keeping),
            KeepingReport {
                challenged: 1,
                filtered: 2,
                ..KeepingReport::default()
            },
            "turn {turn}: a round with nothing new moved a file"
        );
    }
    assert_eq!(small.store.list().expect("list"), ["kept/a.bin"]);
    // Left out, not lost, and not taken for work still to do.
    let listing = itsanas_store::catalogue(&small.store, &small.vault).expect("catalogue");
    assert_eq!(listing.files.len(), 3);
    assert_eq!(drain(&small, &keeping).deferred, 0);

    // The limit lifted, they come back: the empty one at once, the other from a
    // machine that has it, since what was here was kept once and let go.
    assert_eq!(drain(&small, &Keeping::everything()).adopted, 1);
    sync(&small, &big, &Keeping::everything());
    assert_eq!(small.store.list().expect("list").len(), 3);
}

/// A machine with a limit read the account's whole history at every round with
/// every peer, to change nothing. With nothing to fetch and every log applied
/// it does not, still says what the limit left out, and follows the next edit.
/// Sabotage: replay whatever is applied; or say nothing was left out.
#[test]
fn red_team_a_round_of_a_limited_machine_with_nothing_new_replays_nothing() {
    let master = MasterSecret::from_bytes([0x9E; 32]);
    let big = machine(&master, 110);
    let small = machine(&master, 111);
    let keeping = Keeping {
        only: vec!["kept".to_owned()],
        ..Keeping::everything()
    };
    for path in ["kept/a.txt", "other/b.txt"] {
        big.store.write_file(path, path.as_bytes()).expect("write");
    }
    big.store.flush_segment().expect("flush");
    let pulled = || {
        with_server(&big, |address| {
            let mut client =
                PeerClient::connect(address, &small.device, small.store.owner(), None).unwrap();
            let everything = itsanas_net::session::Scope::Everything;
            round(
                &small.store,
                &small.vault,
                &keeping,
                &mut client,
                everything,
            )
            .expect("round")
            .0
            .pull
        })
    };
    assert_eq!(pulled().adopted, 1);
    drain(&small, &keeping);
    let quiet = pulled();
    assert_eq!((quiet.already_known, quiet.left_out), (0, 1), "{quiet:?}");

    big.store
        .write_file("kept/a.txt", b"edited")
        .expect("write");
    big.store.flush_segment().expect("flush");
    assert_eq!(pulled().adopted, 1);

    // A round that replays takes in no empty file the limit leaves out: with no
    // chunk to miss, it looked all here.
    for (path, content) in [("other/empty", &b""[..]), ("kept/a.txt", b"again")] {
        big.store.write_file(path, content).expect("write");
    }
    big.store.flush_segment().expect("flush");
    assert_eq!(pulled().adopted, 1);
    assert_eq!(small.store.list().expect("list"), ["kept/a.txt"]);
}

/// A file freed here by hand stays freed, with a limit or without one: it
/// came back from the vault, or from the next peer, and was freed again.
/// Sabotage: leave out nothing of `freed::list`.
#[test]
fn red_team_a_file_freed_here_stays_freed_across_rounds() {
    let master = MasterSecret::from_bytes([0x92; 32]);
    let big = machine(&master, 92);
    let small = machine(&master, 93);
    big.store
        .write_file("film.mov", &vec![7u8; 100 * 1024])
        .expect("write");
    big.store.flush_segment().expect("flush");
    push_to(&small, &big);
    drain(&small, &Keeping::everything());
    // The host has proved it holds the file, and so has another.
    note_a_second_holder(&small, &big);
    sync(&small, &big, &tight());
    itsanas_store::freed::add(small.store.root(), "film.mov").expect("free");
    // Freed and not let go of yet: its copies were not proved at the time.
    assert_eq!(sync(&small, &big, &tight()).released, 1, "still here");

    for keeping in [Keeping::everything(), tight()] {
        assert_eq!(drain(&small, &keeping).adopted, 0, "{keeping:?}: the vault");
        // Something new on the way, or the round has no log to read again.
        big.store.write_file("news.txt", b"").expect("write");
        big.store.flush_segment().expect("flush");
        sync(&small, &big, &keeping);
        let here = small.store.list().expect("list");
        assert!(
            !here.contains(&"film.mov".to_owned()),
            "{keeping:?}: a peer brought back a file freed here"
        );
    }
}

/// A phone with no limit lets go of the photos it sent, which stay in its own
/// library, once other machines proved they hold them, and not before.
/// Sabotage: take the round with no limit whatever was freed.
#[test]
fn red_team_a_freed_file_leaves_a_device_with_no_limit_once_proved_elsewhere() {
    let master = MasterSecret::from_bytes([0x96; 32]);
    let big = machine(&master, 102);
    let phone = machine(&master, 103);
    phone
        .store
        .write_file("Phone/Camera/1.jpg", &vec![9u8; 100 * 1024])
        .expect("write");
    phone.store.flush_segment().expect("flush");
    itsanas_store::freed::add(phone.store.root(), "Phone/Camera/1.jpg").expect("free");

    let everything = Keeping::everything();
    let alone = sync(&phone, &big, &everything);
    assert_eq!(
        (alone.released, alone.not_safe_yet),
        (0, 0),
        "a photo one machine alone holds was let go of, or tried at every round for ever"
    );
    assert_eq!(phone.store.list().expect("list").len(), 1);
    note_a_second_holder(&phone, &big);
    assert_eq!(sync(&phone, &big, &everything).released, 1);
    assert_eq!(phone.store.list().expect("list"), [""; 0]);
    let listing = itsanas_store::catalogue(&phone.store, &phone.vault).expect("catalogue");
    assert_eq!(listing.files.len(), 1, "the photo left the account");
    sync(&phone, &big, &everything);
    assert!(
        phone.store.list().expect("list").is_empty(),
        "the photo was taken back at the next round"
    );
}

/// Each file freed has its turn, however many stay.
#[test]
fn every_freed_file_has_its_turn_to_be_let_go() {
    let paths: Vec<String> = (0..2_500).map(|n| format!("{n:05}.jpg")).collect();
    let mut tried = std::collections::BTreeSet::new();
    for round in 0..3 {
        let turn = turn_of(paths.clone(), round * 300);
        assert_eq!(turn.len(), FREED_PER_ROUND);
        tried.extend(turn);
    }
    assert_eq!(tried.len(), paths.len(), "some files never had their turn");
    assert_eq!(turn_of(paths[..10].to_vec(), 900).len(), 10);
}

/// What a round lets go of leaves the disk too, not only the index: a
/// node that kept its dead pack bytes filled the disk it had promised
/// (field report 2026-12-06, 106 GB of dead packs).
#[test]
fn red_team_what_a_round_lets_go_of_leaves_the_disk() {
    let master = MasterSecret::from_bytes([0x94; 32]);
    let big = machine(&master, 96);
    let small = machine(&master, 97);
    let roomy = Keeping {
        budget: Some(8 << 20),
        ..tight()
    };
    let noise: Vec<u8> = (0..2_000_000u32)
        .map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()[3])
        .collect();
    big.store.write_file("film.mov", &noise).expect("write");
    big.store.flush_segment().expect("flush");
    push_to(&small, &big);
    drain(&small, &Keeping::everything());
    note_a_second_holder(&small, &big);
    sync(&small, &big, &roomy);
    let on_disk = || walkdir_size(small.store.root());
    let before = on_disk();
    itsanas_store::freed::add(small.store.root(), "film.mov").expect("free");
    assert_eq!(sync(&small, &big, &roomy).released, 1, "let go");
    let after = on_disk();
    assert!(
        after + 1_000_000 < before,
        "released bytes stayed on disk: {before} then {after}"
    );
}

fn walkdir_size(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| match entry.metadata() {
                Ok(meta) if meta.is_dir() => walkdir_size(&entry.path()),
                Ok(meta) => meta.len(),
                Err(_) => 0,
            })
            .sum()
    })
}

/// A phone set up again writes every file of its folder a second time,
/// under a new device: some the same, some changed since. A laptop told
/// to keep 3 GiB took and dropped 830 of them at every host, for ever
/// (2026-12-13). Two rounds with nothing new must move nothing.
/// Sabotage: make a copy of the same content, or leave the copies out of
/// what the limit counts.
#[test]
fn red_team_a_phone_set_up_again_does_not_keep_a_limited_machine_busy() {
    let master = MasterSecret::from_bytes([0x95; 32]);
    let before = machine(&master, 98);
    let again = machine(&master, 99);
    let hub = machine(&master, 100);
    let small = machine(&master, 101);
    let kib = |byte: u8, size: usize| vec![byte; size * 1024];
    for (phone, changed) in [(&before, 40u8), (&again, 41u8)] {
        for index in 0..6u8 {
            let name = format!("same-{index}.bin");
            phone
                .store
                .write_file(&name, &kib(index, 20))
                .expect("write");
            let name = format!("changed-{index}.bin");
            let bytes = kib(changed + 10 * index, 30);
            phone.store.write_file(&name, &bytes).expect("write");
        }
        phone.store.flush_segment().expect("flush");
        push_to(&hub, phone);
        push_to(&small, phone);
    }
    itsanas_net::session::drain_vault(&hub.store, &hub.vault).expect("drain");
    let names = hub.store.list().expect("list");
    assert_eq!(
        names.len(),
        18,
        "a copy of each changed file only: {names:?}"
    );

    // Room for the six files written the same and one changed one: its copy
    // is the first thing over the limit.
    let keeping = Keeping {
        budget: Some(155 * 1024),
        order: Order::Smallest,
        only: Vec::new(),
    };
    for _ in 0..4 {
        drain(&small, &keeping);
        note_a_second_holder(&small, &hub);
        sync(&small, &hub, &keeping);
    }
    let settled = small.store.list().expect("list");
    assert_eq!(settled.len(), 7, "{settled:?}");
    for turn in 0..2 {
        let drained = drain(&small, &keeping);
        assert_eq!(
            (drained.adopted, drained.conflicted, drained.deferred),
            (0, 0, 0),
            "turn {turn}: the vault"
        );
        note_a_second_holder(&small, &hub);
        let round = sync(&small, &hub, &keeping);
        assert_eq!((round.fetched, round.released), (0, 0), "turn {turn}");
        assert_eq!(small.store.list().expect("list"), settled, "turn {turn}");
    }
}

/// The other half: what a machine with a limit does keep follows its
/// edits, from a peer as from its own vault.
#[test]
fn a_kept_file_follows_its_edits_under_a_limit() {
    let master = MasterSecret::from_bytes([0x93; 32]);
    let big = machine(&master, 94);
    let small = machine(&master, 95);
    let keeping = tight();
    let edit = |byte: u8| {
        big.store
            .write_file("notes.txt", &vec![byte; 50 * 1024])
            .expect("write");
        big.store.flush_segment().expect("flush");
    };
    let here = || small.store.read_file("notes.txt").expect("read");

    edit(1);
    sync(&small, &big, &keeping);
    edit(2);
    sync(&small, &big, &keeping);
    assert_eq!(here(), Some(vec![2u8; 50 * 1024]), "the edit a peer holds");
    edit(3);
    push_to(&small, &big);
    drain(&small, &keeping);
    assert_eq!(here(), Some(vec![3u8; 50 * 1024]), "the edit pushed here");
}

/// A device with no budget and no filter behaves exactly as it always did.
#[test]
fn a_machine_with_room_takes_the_ordinary_path() {
    let master = MasterSecret::from_bytes([0x7E; 32]);
    let big = machine(&master, 84);
    let laptop = machine(&master, 85);

    for name in ["one.bin", "two.bin", "three.bin"] {
        big.store
            .write_file(name, &vec![5u8; 100 * 1024])
            .expect("write");
    }
    big.store.flush_segment().expect("flush");

    let report = sync(&laptop, &big, &Keeping::everything());
    assert_eq!(report, KeepingReport::default(), "a laptop chose anything");
    assert_eq!(
        laptop.store.list().expect("list").len(),
        3,
        "a machine with room did not take the whole account"
    );
}

/// A file this machine wrote and let go of under its limit comes back once
/// the limit is lifted, and one freed by hand does not. A pull applies the
/// other machines' logs, never this one's own, so the file stayed away for
/// good on a machine told to have everything. Found by the ageing test.
/// Sabotage: leave [`itsanas_store::catalogue::lacks_what_no_pull_brings`] out of a round.
#[test]
fn red_team_a_limit_lifted_brings_back_what_this_machine_wrote_and_let_go_of() {
    let master = MasterSecret::from_bytes([0x97; 32]);
    let big = machine(&master, 104);
    let small = machine(&master, 105);
    for path in ["mine.bin", "freed.bin"] {
        let content = path.repeat(1_000);
        small.store.write_file(path, content.as_bytes()).unwrap();
    }
    small.store.flush_segment().expect("flush");
    sync(&small, &big, &Keeping::default());
    note_a_second_holder(&small, &big);
    itsanas_store::freed::add(small.store.root(), "freed.bin").expect("free");
    let nothing = Keeping {
        budget: Some(1),
        ..tight()
    };
    sync(&small, &big, &nothing);
    assert_eq!(small.store.list().unwrap(), Vec::<String>::new());

    let report = sync(&small, &big, &Keeping::default());
    assert_eq!(
        small.store.list().unwrap(),
        ["mine.bin"],
        "without a limit this machine still lacks its own file: {report:?}"
    );
}

/// A file another machine wrote, edited here and let go of, comes back as the
/// edit left it. It came back as the other machine's log has it, before the
/// edit, and what was saved over that replaced the edit everywhere. Found by
/// the ageing test. Sabotage: read none of this device's own log in a pull.
#[test]
fn red_team_a_file_edited_here_and_let_go_of_comes_back_as_edited() {
    let master = MasterSecret::from_bytes([0x98; 32]);
    let big = machine(&master, 106);
    let small = machine(&master, 107);
    big.store.write_file("notes.txt", b"theirs").expect("write");
    big.store.flush_segment().expect("flush");
    sync(&small, &big, &Keeping::default());
    small.store.write_file("notes.txt", b"mine").expect("edit");
    small.store.flush_segment().expect("flush");
    sync(&small, &big, &Keeping::default());
    note_a_second_holder(&small, &big);
    let nothing = Keeping {
        budget: Some(1),
        ..tight()
    };
    sync(&small, &big, &nothing);
    assert_eq!(small.store.list().unwrap(), Vec::<String>::new());

    push_to(&small, &big);
    drain(&small, &Keeping::default());
    let now = small.store.read_file("notes.txt").expect("read");
    assert_ne!(now, Some(b"theirs".to_vec()), "the edit is undone");
    sync(&small, &big, &Keeping::default());
    let now = small.store.read_file("notes.txt").expect("read");
    assert_eq!(now, Some(b"mine".to_vec()));
}

/// The copy a conflict left is a file of the account: a machine that holds
/// neither version lists both, and one with no limit has the copy back though
/// the file itself was freed by hand. No log names the copy, so it was in no
/// such listing; and asked for alone it came in under the file's own name, for
/// the next edit to replace the other version. Whichever side wrote it. Found
/// by the ageing test. Sabotages: name no copy in a listing; bring a version
/// that lost its path in at that path.
#[test]
fn red_team_the_copy_a_conflict_left_is_listed_and_comes_back_on_its_own() {
    let master = MasterSecret::from_bytes([0x99; 32]);
    for (theirs, ours) in [(108, 109), (109, 108)] {
        let big = machine(&master, theirs);
        let small = machine(&master, ours);
        for (machine, content) in [(&big, b"theirs"), (&small, b"ours  ")] {
            machine.store.write_file("notes.txt", content).unwrap();
            machine.store.flush_segment().expect("flush");
        }
        sync(&small, &big, &Keeping::default());
        let both = small.store.list().unwrap();
        assert_eq!(both.len(), 2, "{both:?}");
        note_a_second_holder(&small, &big);
        itsanas_store::freed::add(small.store.root(), "notes.txt").expect("free");
        let nothing = Keeping {
            budget: Some(1),
            ..tight()
        };
        sync(&small, &big, &nothing);
        assert_eq!(small.store.list().unwrap(), Vec::<String>::new());

        let listed = itsanas_store::catalogue(&small.store, &small.vault).unwrap();
        let listed: Vec<String> = listed.files.into_iter().map(|file| file.path).collect();
        assert_eq!(listed, both, "a version is in no listing");
        sync(&small, &big, &Keeping::default());
        assert_eq!(small.store.list().unwrap(), both[..1], "{both:?}");
    }
}

/// The copy of a conflict that an edit made here named, in this device's log
/// alone, comes back too once the limit is lifted: no other log has it, and
/// this machine said it had everything. Sabotage: look only for the copies no
/// log names.
#[test]
fn red_team_a_copy_named_here_alone_comes_back_once_the_limit_is_lifted() {
    let master = MasterSecret::from_bytes([0x9A; 32]);
    for (theirs, ours) in [(110, 111), (111, 110)] {
        let big = machine(&master, theirs);
        let small = machine(&master, ours);
        for (machine, content) in [(&big, b"theirs"), (&small, b"ours  ")] {
            machine.store.write_file("notes.txt", content).unwrap();
            machine.store.flush_segment().expect("flush");
        }
        sync(&small, &big, &Keeping::default());
        let both = small.store.list().unwrap();
        assert_eq!(both.len(), 2, "{both:?}");
        small.store.write_file("notes.txt", b"settled").unwrap();
        small.store.flush_segment().expect("flush");
        sync(&small, &big, &Keeping::default());
        note_a_second_holder(&small, &big);
        itsanas_store::freed::add(small.store.root(), "notes.txt").expect("free");
        let nothing = Keeping {
            budget: Some(1),
            ..tight()
        };
        sync(&small, &big, &nothing);
        assert_eq!(small.store.list().unwrap(), Vec::<String>::new());

        sync(&small, &big, &Keeping::default());
        assert_eq!(small.store.list().unwrap(), both[..1], "it stayed away");
    }
}

/// Second audit, 2026-12-26: three machines of one account, never on together,
/// each let go of a file on what it had written down of the two others, and
/// nobody had it any more. A copy goes on the word of a machine that has it
/// now; one that is letting go of its own gives no such word. Sabotages:
/// release on the record alone; answer that it holds what it is letting go of.
#[test]
fn red_team_a_copy_goes_only_on_the_word_of_a_machine_that_has_one_now() {
    use itsanas_store::Release;
    let master = MasterSecret::from_bytes([0x5D; 32]);
    let (one, two) = (machine(&master, 84), machine(&master, 85));
    one.store
        .write_file("film.mov", &vec![3u8; 100 * 1024])
        .expect("write");
    one.store.flush_segment().expect("flush");
    sync(&one, &two, &Keeping::default());
    session_drain(&two);
    sync(&one, &two, &Keeping::default());
    note_a_second_holder(&one, &two);
    for ours in [
        two.store.device_id(),
        DeviceKeys::from_seed(&SecretBytes::new([0xEE; 32])).device_id(),
    ] {
        one.store.admit_member(&ours, false).expect("member");
    }
    let now = itsanas_store::now_unix();
    let here = || one.store.stat("film.mov").expect("stat").is_some();
    let unheard = one.store.letting_go(["film.mov"], now).expect("going");
    assert!(matches!(
        unheard.release("film.mov"),
        Ok(Release::NotSafeYet { .. })
    ));
    drop(unheard);

    itsanas_store::freed::add(one.store.root(), "film.mov").expect("free");
    // `two` is at the same: it has the word of others for it.
    let chunks = two.store.stat("film.mov").expect("stat").expect("here");
    for seed in [0xEE, 0xEF] {
        let holder = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        two.store
            .record_holders(&chunks.chunks, &holder)
            .expect("record");
        let owned = itsanas_testkit::of_its_own_account(holder);
        two.store.note_owners(&owned).expect("owned");
        two.store.note_audit(&holder, true).expect("audit");
    }
    let going = two.store.letting_go(["film.mov"], now).expect("going");
    // Twice at once, as a round and the page: the end of one ends nothing.
    drop(two.store.letting_go(["film.mov"], now).expect("going"));
    assert!(two.store.is_letting_go(&chunks.chunks[0]));
    sync(&one, &two, &Keeping::default());
    assert!(
        here(),
        "it went on the word of a machine letting go of it too"
    );
    drop(going);
    sync(&one, &two, &Keeping::default());
    assert!(!here(), "a machine has it, and says so");
}

/// What two machines of other accounts proved they hold needs no word given
/// now: they let go of nothing, and no one of them has the whole of a file.
/// Sabotage: ask a word of everything.
#[test]
fn a_file_held_by_the_hosts_of_others_goes_on_what_they_proved() {
    use itsanas_store::Release;
    let one = machine(&MasterSecret::from_bytes([0x5F; 32]), 88);
    let entry = one.store.write_file("film.mov", b"bytes").expect("write");
    one.store.flush_segment().expect("flush");
    for seed in [0xEE, 0xEF] {
        let holder = DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        one.store
            .record_holders(&entry.chunks, &holder)
            .expect("record");
        let owned = itsanas_testkit::of_its_own_account(holder);
        one.store.note_owners(&owned).expect("owned");
        one.store.note_audit(&holder, true).expect("audit");
    }
    let now = itsanas_store::now_unix();
    let going = one.store.letting_go(["film.mov"], now).expect("going");
    assert_eq!(going.to_hear(), []);
    assert!(matches!(going.release("film.mov"), Ok(Release::Gone(_))));
}

/// What peers pushed into the vault is taken in, as the daemon's loop does.
fn session_drain(machine: &Machine) {
    super::drain(&machine.store, &machine.vault, &Keeping::default()).expect("drain");
}

/// Second audit, 2026-12-26: a file freed here, deleted everywhere since, and
/// weeks later another one at the same name: it never came to this machine,
/// which said nothing. Sabotage: `keep_what_comes_after` takes nothing out.
#[test]
fn red_team_a_new_file_comes_to_a_name_freed_here_before_it() {
    let master = MasterSecret::from_bytes([0x5E; 32]);
    let (laptop, desk) = (machine(&master, 86), machine(&master, 87));
    let write = |text: &[u8]| {
        desk.store.write_file("report.pdf", text).expect("write");
        desk.store.flush_segment().expect("flush");
    };
    write(b"the first");
    sync(&laptop, &desk, &Keeping::default());
    itsanas_store::freed::add(laptop.store.root(), "report.pdf").expect("free");
    sync(&laptop, &desk, &Keeping::default());
    assert!(itsanas_store::freed::list(laptop.store.root()).contains("report.pdf"));

    desk.store.remove_file("report.pdf").expect("remove");
    desk.store.flush_segment().expect("flush");
    sync(&laptop, &desk, &Keeping::default());
    write(b"another one");
    sync(&laptop, &desk, &Keeping::default());
    let read = laptop.store.read_file("report.pdf").expect("read");
    assert_eq!(read.as_deref(), Some(&b"another one"[..]));
}

/// A machine with a limit whose disk was put back to an older image: what it
/// deleted since is deleted here again, though it has nothing to fetch.
/// Sabotage: call it applied when the others' logs are.
#[test]
fn red_team_a_limited_machine_applies_the_log_it_took_back() {
    let master = MasterSecret::from_bytes([0x5E; 32]);
    let (big, before) = (machine(&master, 82), machine(&master, 83));
    let image = machine(&master, 83);
    let sealed = || before.store.flush_segment().unwrap().unwrap();
    before.store.write_file("old.txt", b"old").unwrap();
    let first = sealed();
    sync(&before, &big, &tight());
    assert!(image.store.take_own_log(&[first]).unwrap());
    sync(&image, &big, &tight());
    assert_eq!(image.store.list().unwrap(), ["old.txt"]);

    before.store.remove_file("old.txt").unwrap();
    assert!(image.store.take_own_log(&[sealed()]).unwrap());
    sync(&image, &big, &tight());
    assert!(image.store.list().unwrap().is_empty(), "deleted, and here");
    assert!(!image.store.own_log_unread().unwrap());
}
