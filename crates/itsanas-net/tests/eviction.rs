//! `MayEvict`, and what a host signs that it holds, over a real socket: who
//! may ask, and who is never asked.
//!
//! The service's own tests decide the rule from a device handed in; these
//! check that the device is the one TLS proved, and that the client keeps the
//! verb from a peer too old to decode it.

use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_crypto::{ChunkId, DeviceId, DeviceKeys, MasterSecret, SecretBytes, UserId, UserKeys};
use itsanas_net::{
    PeerClient, PeerServer, PeerService, Pledge,
    protocol::{PROTOCOL_WITH_EVICTION, PROTOCOL_WITH_HELD, Request, Response},
};
use itsanas_store::{ChunkerConfig, Store, Vault};

struct Node {
    _dir: tempfile::TempDir,
    store: Store,
    vault: Vault,
    device: DeviceKeys,
}

fn node(master: u8, device_seed: u8) -> Node {
    let dir = tempfile::tempdir().expect("temp dir");
    let device = DeviceKeys::from_seed(&SecretBytes::new([device_seed; 32]));
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([master; 32])),
        DeviceKeys::from_seed(&device.seed()),
        ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Node {
        _dir: dir,
        store,
        vault,
        device,
    }
}

/// One device speaks for one account; anybody else for none.
struct OneSpeaker {
    device: DeviceId,
    owner: UserId,
    /// The room let to it.
    room: u64,
}

fn speaks(node: &Node, room: u64) -> OneSpeaker {
    OneSpeaker {
        device: node.device.device_id(),
        owner: node.store.owner(),
        room,
    }
}

impl itsanas_net::Owners for OneSpeaker {
    fn may_read(&self, _: itsanas_crypto::DeviceId, _: itsanas_crypto::UserId) -> bool {
        true
    }

    fn present(&self, _: DeviceId, _: &[u8], _: &Vault) -> Result<(), String> {
        Ok(())
    }
    fn admits(
        &self,
        caller: DeviceId,
        owner: UserId,
        _: u64,
        _: &Store,
        _: &Vault,
        _: u64,
    ) -> Result<(), String> {
        if (caller, owner) == (self.device, self.owner) {
            Ok(())
        } else {
            Err(itsanas_net::UPDATE_REQUIRED.to_owned())
        }
    }
    fn speaks_for(&self, caller: DeviceId, owner: UserId) -> bool {
        (caller, owner) == (self.device, self.owner)
    }
    fn room_given(&self, caller: DeviceId) -> itsanas_net::Room {
        itsanas_net::Room {
            bytes: if caller == self.device { self.room } else { 0 },
            ..itsanas_net::Room::default()
        }
    }
}

struct StopOnDrop<'a>(&'a AtomicBool, std::net::SocketAddr);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

fn serving<T>(
    host: &Node,
    service: &PeerService<'_>,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    let server = PeerServer::bind("127.0.0.1:0").expect("bind loopback");
    let address = server.local_addr().expect("local address");
    let shutdown = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(service, &host.device, &shutdown);
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address)
    })
}

#[test]
fn red_team_a_peer_speaking_protocol_9_is_never_asked_to_evict() {
    // A peer at 9 cannot decode the verb and closes the connection the round
    // still needed. The client must answer `None` without sending, and the
    // owner keeps counting the copy. The control half proves the request
    // does reach a peer at 10. Sabotage: drop the version gate in
    // `PeerClient::may_evict`.
    let host = node(0xA1, 1);
    let bob = node(0xB0, 2);
    let chunk = ChunkId::from_bytes([7; 32]);
    host.vault
        .put_chunk(bob.store.owner(), &chunk, &[7; 10])
        .unwrap();
    let gate = speaks(&bob, 0);

    for (version, expected) in [
        (PROTOCOL_WITH_EVICTION - 1, None),
        (PROTOCOL_WITH_EVICTION, Some(1)),
    ] {
        let service = PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1))
            .with_owners(&gate)
            .speaking_at_most(version);
        serving(&host, &service, |address| {
            let mut client = PeerClient::connect(address, &bob.device, bob.store.owner(), None)
                .expect("connect");
            assert_eq!(
                client
                    .may_evict(bob.store.owner(), vec![chunk])
                    .expect("may evict"),
                expected,
                "a peer speaking protocol {version}"
            );
            // The connection is still good: nothing undecodable was sent.
            client.heads(bob.store.owner()).expect("still connected");
        });
        if expected.is_none() {
            assert!(!host.vault.is_evictable(bob.store.owner(), &chunk).unwrap());
        }
    }
}

#[test]
fn red_team_only_the_device_tls_proved_speaks_for_the_account_on_the_wire() {
    // The account named in the request is a claim; the device is not. A
    // stranger naming Bob is refused however it words the request.
    // Sabotage: credit the request's owner rather than the proved device.
    let host = node(0xA1, 1);
    let bob = node(0xB0, 2);
    let stranger = node(0xC0, 3);
    let chunk = ChunkId::from_bytes([7; 32]);
    host.vault
        .put_chunk(bob.store.owner(), &chunk, &[7; 10])
        .unwrap();
    let gate = speaks(&bob, 0);
    let service =
        PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1)).with_owners(&gate);

    serving(&host, &service, |address| {
        let mut client =
            PeerClient::connect(address, &stranger.device, stranger.store.owner(), None)
                .expect("connect");
        assert!(
            client.may_evict(bob.store.owner(), vec![chunk]).is_err(),
            "a stranger marked Bob's chunk"
        );
    });
    assert!(!host.vault.is_evictable(bob.store.owner(), &chunk).unwrap());

    // Bounded on the wire as on the host: an oversize request is malformed.
    let too_many = Request::MayEvict {
        owner: bob.store.owner(),
        chunks: vec![chunk; itsanas_net::protocol::MAX_HAVE_BATCH + 1],
    };
    assert_eq!(
        service.handle(&too_many, bob.device.device_id()).unwrap(),
        Response::Refused("malformed request".to_owned())
    );
}

fn chunk(seed: u8) -> ChunkId {
    ChunkId::from_bytes([seed; 32])
}

fn client(address: std::net::SocketAddr, who: &Node) -> PeerClient {
    PeerClient::connect(address, &who.device, who.store.owner(), None).expect("connect")
}

/// Sabotages: let anybody ask; serve one no room is let to; let go of what was
/// released before the account signed what is left.
#[test]
fn red_team_a_host_signs_what_it_holds_and_lets_go_only_of_what_the_account_left_out() {
    let (host, bob, eve) = (node(0xA1, 1), node(0xB0, 2), node(0xC0, 3));
    let owner = bob.store.owner();
    let keys = UserKeys::derive(&MasterSecret::from_bytes([0xB0; 32]));
    for seed in 1..=4 {
        let bytes = vec![seed; 9_000];
        host.vault.put_chunk(owner, &chunk(seed), &bytes).unwrap();
    }
    let gate = speaks(&bob, 1 << 30);
    let service =
        PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1)).with_owners(&gate);
    serving(&host, &service, |address| {
        assert!(client(address, &eve).held(owner).is_err(), "a stranger");
        let mut client = client(address, &bob);
        let first = client.held(owner).unwrap().unwrap();
        assert_eq!((&first.agreed, first.reading), (&None, false));
        let said = first.said.unwrap();
        said.verify().unwrap();
        assert_eq!(said.held.device, host.device.device_id());
        assert_eq!(said.held.bytes, 36_000);
        let shown = client.shown(&said.held, vec![0, 17_999, 35_999]).unwrap();
        assert!(shown.len() == 3 && shown.iter().all(Option::is_some));
        let past = client.shown(&said.held, vec![36_000]).unwrap();
        assert_eq!(past, [None], "past it");
        let agreed = said.agree(&keys, vec![1]);
        assert!(client.agree(&agreed).unwrap());

        assert_eq!(client.may_evict(owner, vec![chunk(2)]).unwrap(), Some(1));
        let next = client.held(owner).unwrap().unwrap();
        assert_eq!(next.agreed, Some(agreed));
        let said = next.said.unwrap();
        assert_eq!(said.held.bytes, 27_000);
        let there = |seed| host.vault.has_chunk(owner, &chunk(seed)).unwrap();
        assert!(there(2), "gone while the account's word still counts it");
        assert!(client.agree(&said.agree(&keys, vec![2])).unwrap());
        assert!(!there(2), "still there, and it was let go of");
        assert!([1, 3, 4].into_iter().all(there));
    });

    let gate = speaks(&eve, 0);
    let service =
        PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1)).with_owners(&gate);
    serving(&host, &service, |address| {
        let asked = client(address, &eve).held(eve.store.owner());
        assert!(asked.is_err(), "no room is let to it");
    });
}

/// Sabotage: drop the version gate in `PeerClient::held`.
#[test]
fn red_team_a_peer_too_old_to_sign_what_it_holds_is_not_asked() {
    let (host, bob) = (node(0xA1, 1), node(0xB0, 2));
    let owner = bob.store.owner();
    let gate = speaks(&bob, 1 << 30);
    let service = PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1))
        .with_owners(&gate)
        .speaking_at_most(PROTOCOL_WITH_HELD - 1);
    serving(&host, &service, |address| {
        let mut client = client(address, &bob);
        assert_eq!(client.held(owner).unwrap(), None);
        client.heads(owner).expect("still connected");
    });
}

fn goes_private(node: &Node, path: &str) {
    let entry = node.store.stat(path).expect("read").expect("there");
    assert!(itsanas_store::private::went(&node.store, path, &entry).expect("went"));
    itsanas_store::apart::keep_apart(&node.store, &node.vault, itsanas_store::now_unix())
        .expect("apart");
}

/// Hosts are told of what went into a private folder where every one of them
/// has everything too; a record of a chunk the host never had holds back
/// nothing. Sabotages: tell a placement's hosts alone; forget only a batch
/// that was marked whole.
#[test]
fn red_team_every_host_is_told_to_let_go_of_what_went_private() {
    let (host, bob) = (node(0xA1, 1), node(0xB0, 2));
    let (owner, there) = (bob.store.owner(), host.device.device_id());
    let was = bob
        .store
        .write_file("a.txt", &vec![7; 50_000])
        .expect("write");
    bob.store.flush_segment().expect("flush");
    let gate = speaks(&bob, 1 << 30);
    let service =
        PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1)).with_owners(&gate);
    serving(&host, &service, |address| {
        itsanas_net::session::push(&bob.store, &mut client(address, &bob)).expect("push");
        assert!(host.vault.has_chunk(owner, &was.chunks[0]).unwrap());
        let never = bob.store.write_file("b.txt", b"never sent").expect("write");
        let recorded = bob.store.record_holders(&never.chunks, &there);
        recorded.expect("a stale record");
        goes_private(&bob, "a.txt");
        goes_private(&bob, "b.txt");
        itsanas_net::session::push(&bob.store, &mut client(address, &bob)).expect("push");
        for chunk in &was.chunks {
            assert!(host.vault.is_evictable(owner, chunk).unwrap(), "not told");
        }
        let left = bob.store.apart_with(&there, 100).expect("read");
        assert_eq!(left, [], "asked for ever");
    });
}

/// A machine that gives a set apart chunk to nobody says it has none: counted
/// as a copy, it would be one that cannot be fetched. Sabotage: `holds` without
/// asking.
#[test]
fn red_team_a_chunk_given_to_nobody_is_not_said_to_be_held() {
    let (one, two) = (node(0xB0, 1), node(0xB0, 2));
    let was = one.store.write_file("a.txt", b"private").expect("write");
    let gate = speaks(&two, 0);
    let service = PeerService::new(&one.store, &one.vault, Pledge::gigabytes(1)).with_owners(&gate);
    serving(&one, &service, |address| {
        let asked = || client(address, &two).missing_chunks(two.store.owner(), was.chunks.clone());
        assert_eq!(asked().expect("asked"), []);
        goes_private(&one, "a.txt");
        assert_eq!(asked().expect("asked"), was.chunks);
    });
}
