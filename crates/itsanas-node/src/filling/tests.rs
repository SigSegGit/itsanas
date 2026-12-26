//! Room rented on a real machine over a real socket: filled, given up to what
//! the account keeps there, and left when it is lost.

use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_crypto::ChunkId;
use itsanas_net::{PeerServer, PeerService, Pledge, Room};
use itsanas_store::{Store, Vault};

use super::*;

const ROOM: u64 = 8 << 20;
const NOW: u64 = 1_800_000_000;
const HOUR: u64 = 3_600;

struct Two {
    dir: tempfile::TempDir,
    host: Node,
    buyer: Node,
    /// What the host lets it have.
    room: u64,
    now: u64,
}

/// One machine speaks for one account, which rents `room`.
struct Lets {
    device: DeviceId,
    owner: UserId,
    room: u64,
}

impl itsanas_net::Owners for Lets {
    fn may_read(&self, _: DeviceId, _: UserId) -> bool {
        true
    }
    fn present(&self, _: DeviceId, _: &[u8], _: &Vault) -> std::result::Result<(), String> {
        Ok(())
    }
    fn admits(
        &self,
        caller: DeviceId,
        owner: UserId,
        incoming: u64,
        _: &Store,
        vault: &Vault,
        _: u64,
    ) -> std::result::Result<(), String> {
        let held = vault.held_bytes_for(owner).unwrap();
        if self.speaks_for(caller, owner) && held + incoming <= self.room {
            return Ok(());
        }
        let mut need = (held + incoming).saturating_sub(self.room);
        if self.speaks_for(caller, owner) {
            need -= need.min(vault.evict_marked(owner, need, NOW).unwrap());
        }
        if need == 0 {
            Ok(())
        } else {
            Err(itsanas_net::ACCOUNT_FULL.to_owned())
        }
    }
    fn speaks_for(&self, caller: DeviceId, owner: UserId) -> bool {
        (caller, owner) == (self.device, self.owner)
    }
    fn room_given(&self, _: DeviceId) -> Room {
        Room {
            bytes: self.room,
            ..Room::default()
        }
    }
}

struct Stop<'a>(&'a AtomicBool, std::net::SocketAddr);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

impl Two {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let node = |name: &str| {
            Node::create(&dir.path().join(name), "a passphrase for a test", name)
                .unwrap()
                .0
        };
        let two = Self {
            host: node("host"),
            buyer: node("buyer"),
            dir,
            room: ROOM,
            now: NOW,
        };
        two.rents(NOW + 90 * 86_400);
        two
    }

    fn rents(&self, until: u64) {
        let line = format!(
            "{} {} {} {} {ROOM} {NOW} {until}\n",
            market::hex(&[1; 32]),
            self.host.store.owner().to_hex(),
            self.host.store.device_id().to_hex(),
            self.me().to_hex(),
        );
        std::fs::write(self.buyer.home.join("leases"), line).unwrap();
    }

    fn me(&self) -> UserId {
        self.buyer.store.owner()
    }

    fn held(&self) -> u64 {
        self.host.vault.held_bytes_for(self.me()).unwrap()
    }

    fn agreed(&self) -> Option<Agreed> {
        let told = self.host.vault.owners_told().unwrap();
        told.into_iter().find_map(|(_, agreed)| agreed)
    }

    fn speak<T>(&self, body: impl FnOnce(&mut PeerClient) -> T) -> T {
        let server = PeerServer::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let lets = Lets {
            device: self.buyer.store.device_id(),
            owner: self.me(),
            room: self.room,
        };
        let service = PeerService::new(&self.host.store, &self.host.vault, Pledge::gigabytes(1))
            .with_owners(&lets);
        let shutdown = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _ = server.serve_until(&service, &self.host.device, &shutdown);
            });
            let _stop = Stop(&shutdown, address);
            let mut client =
                PeerClient::connect(address, &self.buyer.device, self.me(), None).unwrap();
            body(&mut client)
        })
    }

    fn keep_full(&self, push: &PushReport) -> After {
        let now = self.now;
        self.speak(|client| keep_full(&self.buyer, client, push, &|| true, now).unwrap())
    }

    fn gave_up(&self) -> bool {
        gave_up(&self.buyer.home, self.host.store.device_id(), self.now)
    }

    /// Keep `real` there as a round does, making room as it is refused.
    fn place(&self, real: &[(ChunkId, Vec<u8>)]) {
        for _ in 0..40 {
            let mut push = PushReport::default();
            self.speak(|client| {
                let mut to_send = real.iter().cloned();
                let heard = |_, _, offer| {
                    if let Offer::Refused(why) = offer {
                        push.refused += 1;
                        push.refusals.count(why);
                    }
                    Ok(!matches!(offer, Offer::Refused(_)))
                };
                let next = || Ok(to_send.next());
                client.store_chunks(self.me(), next, heard).unwrap();
            });
            assert!(self.held() <= ROOM);
            if push.refused == 0 {
                return;
            }
            assert_eq!(self.keep_full(&push), After::MadeRoom);
        }
        panic!("the filler does not make room");
    }
}

fn real(count: u8) -> Vec<(ChunkId, Vec<u8>)> {
    (0..count)
        .map(|seed| (ChunkId::from_bytes([seed; 32]), vec![seed; 64 << 10]))
        .collect()
}

/// Sabotages: fill with nothing; keep the filler when real chunks are refused;
/// let the host drop more than that.
#[test]
fn red_team_rented_room_is_full_from_the_first_and_makes_way_for_what_is_real() {
    let two = Two::new();
    let quiet = PushReport::default();
    assert_eq!(two.keep_full(&quiet), After::Nothing);
    let full = ROOM - slack(ROOM);
    let near = |bytes: u64| (full - slack(ROOM) / 4..=ROOM).contains(&bytes);
    assert!(near(two.held()), "{}", two.held());
    let first = two.agreed().expect("both signed");
    assert_eq!(first.held().bytes, two.held());

    two.keep_full(&quiet);
    assert_eq!(two.agreed().unwrap(), first, "signed again for nothing");

    // Three quarters of it is now the account's.
    let real = real(96);
    two.place(&real);
    let here = |id: &ChunkId| two.host.vault.has_chunk(two.me(), id).unwrap();
    assert!(real.iter().all(|(id, _)| here(id)), "a real chunk went");
    two.keep_full(&quiet);
    two.keep_full(&quiet);
    assert!(near(two.held()), "{}", two.held());
    assert_eq!(two.agreed().unwrap().held().bytes, two.held());
    assert!(!two.gave_up());

    // Another machine of the account knows it from the host's own word.
    let host = two.host.store.device_id();
    let known = Kept::read(&two.buyer.home, host).unwrap();
    std::fs::remove_file(path(&two.buyer.home, host)).unwrap();
    two.keep_full(&quiet);
    let again = Kept::read(&two.buyer.home, host).unwrap();
    assert_eq!(again.agreed, known.agreed);

    // Once the lease is over, only what is the account's is left.
    two.rents(NOW);
    for _ in 0..3 {
        two.keep_full(&quiet);
    }
    assert_eq!(two.held(), 96 * (64 << 10));
    assert!(!path(&two.buyer.home, host).exists());
}

/// THE ATTACK: a host signs for the room and keeps other things in it.
/// Sabotages: never look; take the host's word for how much it has.
#[test]
fn red_team_a_host_that_lost_what_filled_its_room_is_left() {
    let mut two = Two::new();
    let quiet = PushReport::default();
    two.keep_full(&quiet);
    let held = two.host.vault.chunks_for(two.me()).unwrap();
    for (index, address) in held.iter().enumerate() {
        if index % 8 != 0 {
            two.host.vault.remove_chunk(two.me(), address).unwrap();
        }
    }
    for hour in 1..=3 {
        assert!(!two.gave_up(), "on one bad answer");
        two.now = NOW + LOOKS_EVERY + hour * HOUR;
        two.keep_full(&quiet);
        two.keep_full(&quiet);
    }
    assert!(two.gave_up());
}

/// Sabotages: wait for ever; leave on the first refusal.
#[test]
fn red_team_a_host_that_lets_room_and_gives_none_is_left() {
    let mut two = Two::new();
    two.room = 0;
    let quiet = PushReport::default();
    two.keep_full(&quiet);
    two.now = NOW + SIGNS_WITHIN - 1;
    two.keep_full(&quiet);
    assert!(!two.gave_up());
    two.now = NOW + SIGNS_WITHIN;
    assert!(two.gave_up());
    two.room = ROOM;
    two.keep_full(&quiet);
    assert!(!two.gave_up(), "it does now");
    assert!(two.dir.path().exists());
}
