//! Copies more than anybody counts on: they take nothing from anybody, count
//! for nothing, and are there when nothing else is.

use std::collections::BTreeSet;

use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::Owners;
use itsanas_net::session::spares::{Pass, send};
use itsanas_store::spares::Spares;

use super::*;

/// Every device speaks for the account it says it is of, but the machine `not`.
struct Known {
    not: Option<DeviceId>,
}

impl Owners for Known {
    fn present(&self, _: DeviceId, _: &[u8], _: &Vault) -> Result<(), String> {
        Ok(())
    }

    fn admits(
        &self,
        _: DeviceId,
        _: UserId,
        _: u64,
        _: &Store,
        _: &Vault,
        _: u64,
    ) -> Result<(), String> {
        Ok(())
    }

    fn may_read(&self, _: DeviceId, _: UserId) -> bool {
        true
    }

    fn speaks_for(&self, caller: DeviceId, _: UserId) -> bool {
        self.not != Some(caller)
    }
}

/// `host` serves with `spares`, in what `pledge` leaves of what it holds.
fn with_spares<T>(
    host: &Node,
    (spares, pledge): (&Spares, u64),
    not: Option<DeviceId>,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    let server = PeerServer::bind("127.0.0.1:0").expect("bind loopback");
    let address = server.local_addr().expect("local address");
    let shutdown = AtomicBool::new(false);
    let known = Known { not };
    let room = || {
        let room = pledge.saturating_sub(host.vault.held_bytes().expect("held"));
        (room, room)
    };
    let service = PeerService::new(&host.store, &host.vault, Pledge::bytes(pledge))
        .with_owners(&known)
        .keeping_spares(spares, &room);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&service, &host.device, &shutdown);
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address)
    })
}

fn stranger(seed: u8) -> Node {
    node(&MasterSecret::from_bytes([seed; 32]), seed)
}

fn dial(address: std::net::SocketAddr, who: &Node) -> PeerClient {
    PeerClient::connect(address, &who.device, who.store.owner(), None).expect("dial")
}

/// An account with a file whose copies are with as many of `hosts` as given.
fn owner_with(hosts: &[&Node], bytes: usize) -> (Node, Vec<ChunkId>) {
    let owner = node(&alice(), 0x51);
    let file = a_file_of_many_chunks(9, bytes);
    let chunks = owner
        .store
        .write_file("a.bin", &file)
        .expect("write")
        .chunks;
    owner.store.flush_segment().expect("flush");
    for host in hosts {
        with_server(host, Pledge::gigabytes(1), |address| {
            session::push(&owner.store, &mut dial(address, &owner)).expect("push");
        });
    }
    (owner, chunks)
}

fn send_all(owner: &Node, address: std::net::SocketAddr, paid: &BTreeSet<DeviceId>) -> u64 {
    let mut pass = Pass::new([0x77; 32], itsanas_store::now_unix());
    let mut client = dial(address, owner);
    let mut sent = 0;
    // A pass that never ends fails here, and does not hang.
    let turns = std::cell::Cell::new(0);
    let goes_on = || turns.replace(turns.get() + 1) < 5_000;
    for _ in 0..20 {
        let what = (&mut pass, &mut sent);
        send(&owner.store, &mut client, (None, paid), what, &goes_on).expect("sent");
    }
    assert!(turns.get() < 5_000, "sent again and again");
    sent
}

/// A spare copy is no copy: neither its owner nor its host says there is one,
/// however it is asked, and one is sent only of what has its two already.
/// Sabotages: send what has one copy; note its host as a holder; answer for it
/// where copies are counted.
#[test]
fn red_team_a_spare_copy_counts_for_nothing_anywhere() {
    let (one, two, three) = (stranger(0xE1), stranger(0xE2), stranger(0xE3));
    let spares = Spares::open(&three.dir.path().join("vault"));
    let kept = (&spares, 1 << 30);
    let none = BTreeSet::new();
    let (owner, _) = owner_with(&[&one], 400 << 10);
    let sent = with_spares(&three, kept, None, |at| send_all(&owner, at, &none));
    assert_eq!((sent, spares.bytes()), (0, 0), "of what has one copy");

    let (owner, chunks) = owner_with(&[&one, &two], 400 << 10);
    let me = owner.store.owner();
    with_spares(&three, kept, None, |at| {
        assert!(send_all(&owner, at, &none) >= 400 << 10);
        assert_eq!(send_all(&owner, at, &none), 0, "sent again");
        let mut client = dial(at, &owner);
        let missing = client.missing_chunks(me, chunks.clone()).expect("asked");
        assert_eq!(missing.len(), chunks.len(), "its host says it has them");
        assert_eq!(client.chunk(me, chunks[0]).expect("asked"), None);
        assert!(client.spare(me, chunks[0]).expect("asked").is_some());
    });
    assert_eq!(three.vault.held_bytes().expect("held"), 0);
    for chunk in &chunks {
        let holders = owner.store.remote_holders(chunk).expect("read");
        let three = three.device.device_id();
        assert!(holders.iter().all(|holder| holder.device != three));
    }
}

/// THE ATTACK: a host whose room is full of spare copies has none left for who
/// pays for it, and is taken for one that lost it. What is counted on takes all
/// of its room, and never a word is said of the rest. Sabotages: make no room;
/// refuse what comes while they are there.
#[test]
fn red_team_spare_copies_leave_all_the_room_to_what_is_counted_on() {
    let (one, two, three) = (stranger(0xE1), stranger(0xE2), stranger(0xE3));
    let spares = Spares::open(&three.dir.path().join("vault"));
    let kept = (&spares, 3 << 20);
    let (owner, _) = owner_with(&[&one, &two], 1 << 20);
    with_spares(&three, kept, None, |at| {
        assert!(send_all(&owner, at, &BTreeSet::new()) >= 1 << 20);
    });
    let tenant = node(&MasterSecret::from_bytes([0xE7; 32]), 0xE7);
    let file = a_file_of_many_chunks(4, (5 << 20) / 2);
    let chunks = tenant
        .store
        .write_file("b.bin", &file)
        .expect("write")
        .chunks;
    tenant.store.flush_segment().expect("flush");
    with_spares(&three, kept, None, |at| {
        let report = session::push(&tenant.store, &mut dial(at, &tenant)).expect("push");
        assert_eq!(report.refused, 0, "its room was taken: {report:?}");
    });
    let whose = tenant.store.owner();
    let there = |chunk: &ChunkId| three.vault.has_chunk(whose, chunk).expect("read");
    assert!(chunks.iter().all(there));
    let all = spares.bytes() + three.vault.held_bytes().expect("held");
    assert!(all <= 3 << 20, "{all}");
}

/// Both hosts of a file are gone and its disk has failed: what was there to
/// spare brings it back. Nobody is told that it would. Sabotage: ask for it
/// where copies are counted alone.
#[test]
fn a_file_comes_back_from_a_spare_copy_when_the_others_are_gone() {
    let (one, two, three) = (stranger(0xE1), stranger(0xE2), stranger(0xE3));
    let spares = Spares::open(&three.dir.path().join("vault"));
    let kept = (&spares, 1 << 30);
    let (owner, chunks) = owner_with(&[&one, &two], 300 << 10);
    with_spares(&three, kept, None, |at| {
        send_all(&owner, at, &BTreeSet::new())
    });
    // Dead, neither ever says so: they are only heard of no more.
    let long_ago = itsanas_store::now_unix() - itsanas_store::holders::LIVE_FOR - 60;
    for host in [&one, &two].map(|host| host.device.device_id()) {
        for chunk in &chunks {
            owner.store.forget_holder(chunk, &host).expect("gone");
        }
        let seen = owner.store.record_holders_at(&chunks, &host, long_ago);
        seen.expect("heard of last week");
    }
    for chunk in &chunks {
        owner.store.blobs().damage(chunk).expect("lost");
    }
    assert!(owner.store.read_file("a.bin").is_err());
    with_spares(&three, kept, None, |at| {
        for _ in 0..8 {
            session::repair(&owner.store, &mut dial(at, &owner), 2048, true).expect("repair");
        }
    });
    let file = a_file_of_many_chunks(9, 300 << 10);
    assert_eq!(owner.store.read_file("a.bin").expect("read"), Some(file));
}

/// A file this account has and its host has not, in thousands of chunks: asked
/// once, and not one at a time, or a restore never gets past it. Sabotage: ask
/// for each.
#[test]
fn red_team_what_a_host_has_not_is_asked_for_once() {
    let (one, three) = (stranger(0xE1), stranger(0xE3));
    let spares = Spares::open(&three.dir.path().join("vault"));
    let (owner, chunks) = owner_with(&[&one], 400 << 10);
    let me = owner.store.owner();
    with_spares(&three, (&spares, 1 << 30), None, |at| {
        let mut client = dial(at, &owner);
        assert_eq!(client.spares_among(me, &chunks).expect("asked"), []);
        let before = client.carried();
        for chunk in &chunks {
            let some = std::slice::from_ref(chunk);
            assert_eq!(client.spares_among(me, some).expect("not asked"), []);
        }
        assert_eq!(client.carried(), before, "asked again");
    });
}

/// None goes to a machine whose room is paid for, where what is missing is a
/// copy; and none is taken of a device nobody answers for. Sabotages: send it
/// there; take it of anybody.
#[test]
fn red_team_no_spare_copy_goes_where_one_is_paid_for_nor_comes_from_a_stranger() {
    let (one, two, three) = (stranger(0xE1), stranger(0xE2), stranger(0xE3));
    let spares = Spares::open(&three.dir.path().join("vault"));
    let kept = (&spares, 1 << 30);
    let (owner, _) = owner_with(&[&one, &two], 200 << 10);
    let paid = BTreeSet::from([three.device.device_id()]);
    with_spares(&three, kept, None, |at| {
        assert_eq!(send_all(&owner, at, &paid), 0);
    });
    let me = Some(owner.device.device_id());
    with_spares(&three, kept, me, |at| {
        assert_eq!(send_all(&owner, at, &BTreeSet::new()), 0);
    });
    assert_eq!(spares.bytes(), 0);
}

/// A copy its host was told it may let go of is served until it goes. A machine
/// that never heard so, one just restored, does not count it. Sabotage: count
/// whoever serves.
#[test]
fn red_team_a_copy_let_go_of_is_no_holder_for_a_restored_machine() {
    let host = stranger(0xE1);
    let (owner, chunks) = owner_with(&[&host], 200 << 10);
    let me = owner.store.owner();
    let now = itsanas_store::now_unix();
    let marked = host.vault.mark_evictable(me, &chunks, now).expect("marked");
    assert_eq!(marked as usize, chunks.len());
    let restored = node(&alice(), 0x52);
    pull_all(&restored, &host);
    let file = restored.store.read_file("a.bin").expect("read");
    assert!(file.is_some(), "it was not served");
    for chunk in &chunks {
        assert_eq!(restored.store.remote_holders(chunk).expect("read"), []);
    }
}
