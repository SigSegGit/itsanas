//! What a daemon reads of its index in a round with nothing to do.
//!
//! On 2026-12-22 a daemon with about 34 000 chunks, meeting some twenty
//! machines a round, read 1.5 TB of its own index in twelve hours, in pages of
//! 4 KB: every question asked for each machine walked the index again. The
//! machines here are the ones it met: hosts that hold everything, hosts that
//! still keep what was deleted since, hosts that are full, hosts that lend no
//! more on promises alone.
//!
//! Counted in bytes, with next to no cache, so that a page asked for is a page
//! read on any machine and at any load. [`measure_a_large_account`] is the same
//! round at full size and with the shipped cache, and names who reads.

use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use itsanas_crypto::{ChunkId, DeviceId, DeviceKeys, SecretBytes, UserId};
use itsanas_net::{
    PeerServer, PeerService, Pledge,
    protocol::{Request, Response},
};
use itsanas_node::{Node, config::PlacementMode};
use itsanas_policy::Scope as PolicyScope;
use itsanas_store::{FileEntry, Store, Vault, VersionVector, reads};

use super::{
    pledge::{peer_service, rooms},
    reconciling::look_at,
    round::sync_once,
    snapshot::{Seen, write_snapshot},
};

/// What an idle round of the small fleet below may read, in bytes. Measured
/// 2026-12-23: see `docs/TESTING.md`.
const IDLE_BUDGET: u64 = 3 * 1024 * 1024;

/// How large the account and its surroundings are.
#[derive(Clone, Copy, Debug)]
struct Scale {
    chunks: usize,
    /// Segments of this machine's own log.
    log: usize,
    /// Machines that hold everything; that hold everything and what was
    /// deleted since; that are full with a fifth of it; that lend no more on
    /// promises alone and hold nothing.
    hosts: [usize; 4],
    /// Machines recorded as holding everything that are not met.
    away: u8,
    /// Accounts hosted here, and the chunks of each.
    hosted: (u8, usize),
}

/// How a host of the test bounds the accounts it stores for.
#[derive(Clone, Copy, Debug)]
struct Bound(Option<&'static str>);

impl itsanas_net::Owners for Bound {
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
        self.0.map_or(Ok(()), |why| Err(why.to_owned()))
    }

    fn may_read(&self, _: DeviceId, _: UserId) -> bool {
        true
    }
}

/// The `index`th chunk of a family: an id as evenly spread as a hash, and
/// sealed bytes small enough that only the index is large.
fn chunk(family: u8, index: usize) -> (ChunkId, Vec<u8>) {
    let id = *blake3::hash(format!("{family} {index}").as_bytes()).as_bytes();
    (ChunkId::from_bytes(id), id.to_vec())
}

/// The machine measured, and the ones it meets.
struct Fleet {
    dir: tempfile::TempDir,
    node: Node,
    /// Which hosts share a disk, what bounds them, and their keys: many
    /// machines of one kind answer from one vault.
    kinds: Vec<(Node, Pledge, Bound, Vec<DeviceKeys>)>,
    chunks: Vec<ChunkId>,
}

/// Files of ten chunks in `node`, `count` chunks in all, sealed as its own:
/// bytes that do not open are no chunk it holds.
fn library(node: &Node, count: usize) -> Vec<ChunkId> {
    let mut chunks = Vec::new();
    for file in 0..count.div_ceil(10) {
        let mut entry = FileEntry {
            size: 640 * 1024,
            modified_unix: 1_700_000_000,
            content_hash: *blake3::hash(&file.to_le_bytes()).as_bytes(),
            chunks: Vec::new(),
            version: VersionVector::new(),
            author: node.store.device_id(),
        };
        for index in 0..10 {
            let words = (file * 10 + index).to_le_bytes();
            let (id, sealed) = node.user.seal_chunk(&words).expect("seal");
            node.store.blobs().put(&id, &sealed).expect("blob");
            entry.chunks.push(id);
        }
        chunks.extend(entry.chunks.iter().copied());
        let path = format!("library/{file}");
        assert!(
            node.store
                .adopt(&[(&path, &VersionVector::new(), &entry)])
                .expect("adopt")
        );
    }
    chunks
}

fn fleet(scale: Scale) -> Fleet {
    let dir = tempfile::tempdir().expect("temp dir");
    let make = |name: &str| {
        Node::create(&dir.path().join(name), "a passphrase of a test", name)
            .expect("create")
            .0
    };
    let node = make("here");
    for index in 0..scale.log {
        node.store
            .write_file(&format!("log/{index}"), b"the same words")
            .expect("write");
        node.store.flush_segment().expect("flush");
    }
    let chunks = library(&node, scale.chunks);
    for owner in 1..=scale.hosted.0 {
        for index in 0..scale.hosted.1 {
            let (id, sealed) = chunk(owner, index);
            node.vault
                .put_chunk(UserId::from_bytes([owner; 32]), &id, &sealed)
                .expect("host");
        }
    }
    for away in 0..scale.away {
        node.store
            .record_holders(&chunks, &DeviceId::from_bytes([away; 32]))
            .expect("record");
    }
    // At once: a vault waits for the disk at each chunk.
    let filled: Vec<(Node, Vec<ChunkId>)> = std::thread::scope(|scope| {
        let (make, node, chunks) = (&make, &node, &chunks);
        let filling: Vec<_> = (0..scale.hosts.len())
            .map(|kind| {
                scope.spawn(move || {
                    let host = make(&format!("host-{kind}"));
                    let held: Vec<ChunkId> = match kind {
                        3 => Vec::new(),
                        2 => chunks.iter().copied().step_by(5).collect(),
                        _ => chunks.clone(),
                    };
                    fill(node, &host.vault, &held, if kind == 1 { 200 } else { 0 });
                    (host, held)
                })
            })
            .collect();
        filling
            .into_iter()
            .map(|filling| filling.join().expect("filled"))
            .collect()
    });
    let mut key = 0u8;
    let kinds = filled
        .into_iter()
        .zip(scale.hosts)
        .enumerate()
        .map(|(kind, ((host, held), count))| {
            let keys: Vec<DeviceKeys> = (0..count)
                .map(|_| {
                    key += 1;
                    DeviceKeys::from_seed(&SecretBytes::new([key; 32]))
                })
                .collect();
            for device in &keys {
                node.store
                    .record_holders(&held, &device.device_id())
                    .expect("record");
            }
            let pledge = Pledge::bytes(if kind == 2 { 1 } else { 1 << 40 });
            let bound = Bound((kind == 3).then_some(itsanas_net::service::UNPROVEN_FULL));
            (host, pledge, bound, keys)
        })
        .collect();
    // Opened again: what building it left in the caches is not a daemon's.
    let home = node.home.clone();
    drop(node);
    let node = Node::open(&home, "a passphrase of a test").expect("open");
    Fleet {
        dir,
        node,
        kinds,
        chunks,
    }
}

/// What a host keeps for `node`: `held`, and `more` chunks since deleted.
fn fill(node: &Node, vault: &Vault, held: &[ChunkId], more: usize) {
    let owner = node.store.owner();
    for id in held {
        let sealed = node.store.blobs().get(id).expect("read").expect("here");
        vault.put_chunk(owner, id, &sealed).expect("hold");
    }
    for index in 0..more {
        let (id, sealed) = chunk(u8::MAX, index);
        vault.put_chunk(owner, &id, &sealed).expect("hold");
    }
}

/// What one part of a round read, in bytes.
type Costs = Vec<(&'static str, u64)>;

impl Fleet {
    /// `body` with every host serving, given where each kind answers.
    fn meet<T>(&self, body: impl FnOnce(&[Vec<SocketAddr>]) -> T) -> T {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let mut at = Vec::new();
            for (host, pledge, bound, keys) in &self.kinds {
                let mut ours = Vec::new();
                for device in keys {
                    let server = PeerServer::bind("127.0.0.1:0").expect("bind");
                    ours.push(server.local_addr().expect("address"));
                    let stop = &stop;
                    scope.spawn(move || {
                        let service =
                            PeerService::new(&host.store, &host.vault, *pledge).with_owners(bound);
                        let _ = server.serve_until(&service, device, stop);
                    });
                }
                at.push(ours);
            }
            let _stop = super::StopEverythingOnDrop(&stop);
            body(&at)
        })
    }

    /// What a daemon does before its first dial.
    fn place(&self, mode: PlacementMode) {
        let nobody = |_: &[DeviceId]| itsanas_placement::Reported::default();
        crate::placing::begin_round(
            mode,
            &crate::placing::HostChoice {
                tier: itsanas_placement::HostTier::Cheapest,
                copies_where: itsanas_placement::CopiesWhere::Anywhere,
                band: None,
                reported: &nobody,
                preferred: std::collections::BTreeSet::new(),
                paid: (std::collections::BTreeSet::new(), 0),
            },
            &self.node.store,
            std::collections::BTreeSet::new(),
            &std::collections::BTreeMap::new(),
            itsanas_discover::now_unix(),
            300,
        );
    }

    /// One round, everything a daemon does in it and is asked during it, with
    /// what each part read.
    fn round(&self, at: &[Vec<SocketAddr>]) -> Costs {
        let mut costs = Costs::new();
        let mut cost = |what: &'static str, body: &mut dyn FnMut()| {
            let before = reads::under(&self.node.home);
            body();
            costs.push((what, reads::under(&self.node.home) - before));
        };
        let kinds = [
            "hosts that hold it all",
            "hosts with more than it",
            "hosts that are full",
            "hosts that refuse",
        ];
        for (kind, hosts) in kinds.into_iter().zip(at) {
            cost(kind, &mut || {
                for host in hosts {
                    let everything = PolicyScope::Everything;
                    let peer = host.to_string();
                    sync_once(&self.node, &peer, None, None, true, false, everything)
                        .expect("a session");
                }
            });
        }
        let room = rooms(&self.node);
        let board = itsanas_node::contact::SharedBoard::default();
        let service = peer_service(&self.node, &board, &room);
        let callers: Vec<DeviceId> = self
            .kinds
            .iter()
            .flat_map(|(_, _, _, keys)| keys.iter().map(DeviceKeys::device_id))
            .collect();
        cost("asked what to hold", &mut || {
            for caller in &callers {
                service
                    .handle(&Request::WantHosted { limit: 32 }, *caller)
                    .expect("answer");
            }
        });
        let answers = PeerService::new(&self.node.store, &self.node.vault, Pledge::NONE)
            .with_owners(&Bound(None));
        cost("asked what is held", &mut || {
            // Two machines of each account hosted here, and two of this one.
            for owner in 1..=8u8 {
                let owner = UserId::from_bytes([owner; 32]);
                for _ in 0..2 {
                    let asked = Request::SummaryRoot { owner };
                    let said = answers.handle(&asked, callers[0]).expect("answer");
                    assert!(matches!(said, Response::SummaryRoot(_)));
                }
            }
            let owner = self.node.store.owner();
            for _ in 0..2 {
                answers
                    .handle(&Request::SummaryRoot { owner }, callers[0])
                    .expect("answer");
                answers
                    .handle(&Request::Heads { owner }, callers[0])
                    .expect("answer");
            }
        });
        cost("looks", &mut || {
            for _ in 0..5 {
                let mut pace = super::pace::PassPace::default();
                look_at(&self.node, None, false, &mut pace);
            }
        });
        cost("snapshots", &mut || {
            for _ in 0..5 {
                let bound = "127.0.0.1:9797".parse().expect("address");
                let seen = Seen::default();
                write_snapshot(&self.node, Duration::from_secs(300), bound, &seen);
            }
        });
        costs
    }
}

fn table(costs: &Costs) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (what, bytes) in costs {
        let _ = writeln!(out, "{:>14}  {what}", bytes / 1024);
    }
    let total: u64 = costs.iter().map(|(_, bytes)| bytes).sum();
    let _ = writeln!(out, "{:>14}  KB in all", total / 1024);
    out
}

/// With nothing new, a round reads a small and bounded part of the index,
/// whatever the number of machines met; the first design walked it whole for
/// each of them. The hosts here disagree with this machine for ever: they keep
/// what was deleted, are full, or refuse. Then a new file is offered in the
/// round that follows it. Sabotage: any walk done again for nothing.
#[test]
fn red_team_an_idle_round_does_not_read_the_index_again_for_each_machine() {
    // Far smaller than the index, as the shipped cache is than a large one's.
    reads::cache(2 * 1024 * 1024);
    let fleet = fleet(Scale {
        chunks: 1_000,
        log: 40,
        hosts: [2, 2, 2, 2],
        away: 30,
        hosted: (3, 50),
    });
    fleet.meet(|at| {
        for _ in 0..2 {
            fleet.round(at);
        }
        reads::name_readers(std::env::var_os("ITSANAS_READS_NAMED").is_some());
        let costs = fleet.round(at);
        for (name, bytes) in reads::by_function().into_iter().take(30) {
            println!("{:>10} KB  {name}", bytes / 1024);
        }
        reads::name_readers(false);
        println!("{}", table(&costs));
        let total: u64 = costs.iter().map(|(_, bytes)| bytes).sum();
        assert!(
            total < IDLE_BUDGET,
            "a round with nothing new read {total} bytes of the index, over {IDLE_BUDGET}:\n{}",
            table(&costs)
        );

        // Several, so that some fall in buckets the last round found in order.
        let store = &fleet.node.store;
        let new: Vec<ChunkId> = (0..12)
            .map(|at| {
                let written =
                    store.write_file(&format!("new/{at}"), format!("words {at}").as_bytes());
                written.expect("write").chunks[0]
            })
            .collect();
        store.flush_segment().expect("flush");
        fleet.round(at);
        for (host, ..) in &fleet.kinds[..2] {
            let has = |id| host.vault.has_chunk(store.owner(), id).expect("read");
            assert_eq!(
                new.iter().filter(|id| has(id)).count(),
                new.len(),
                "new files did not all go, in the round after them, to a host with room"
            );
        }
    });
}

/// The same round with the shipped cache, in both placements:
/// `ITSANAS_READS_CHUNKS=40000` is the account of 2026-12-22, seven minutes of
/// it to build and measure, and `ITSANAS_READS_NAMED=1` names who reads. Says
/// what it finds and asserts nothing: a small one runs in the release job so
/// that it still runs at all.
#[test]
#[ignore = "for a person: ITSANAS_READS_CHUNKS=40000 cargo test -p itsanas-cli --lib measure_a_large -- --ignored --nocapture"]
fn measure_a_large_account() {
    let chunks = std::env::var("ITSANAS_READS_CHUNKS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000);
    let began = std::time::Instant::now();
    let fleet = fleet(Scale {
        chunks,
        log: 500,
        hosts: [6, 4, 4, 6],
        away: 0,
        hosted: (8, chunks / 20),
    });
    println!(
        "{} chunks, built in {:?}",
        fleet.chunks.len(),
        began.elapsed()
    );
    fleet.meet(|at| {
        for mode in [PlacementMode::Everyone, PlacementMode::Measured] {
            println!("\nplacement {}", mode.name());
            if mode == PlacementMode::Measured {
                // Every chunk short for ever: what a network with too few
                // machines on leaves.
                fleet.place(mode);
                let short = &fleet.chunks;
                fleet.node.store.enqueue_short(short, 1).expect("queue");
            }
            for _ in 0..2 {
                fleet.place(mode);
                println!("warm-up\n{}", table(&fleet.round(at)));
            }
            fleet.place(mode);
            reads::name_readers(std::env::var_os("ITSANAS_READS_NAMED").is_some());
            let began = std::time::Instant::now();
            println!("an idle round\n{}", table(&fleet.round(at)));
            println!("in {:?}", began.elapsed());
            for (name, bytes) in reads::by_function().into_iter().take(20) {
                println!("{:>10} KB  {name}", bytes / 1024);
            }
        }
        let index = fleet.node.home.join("store").join("index.redb");
        println!(
            "the index: {} KB under {}",
            std::fs::metadata(&index).map_or(0, |meta| meta.len() / 1024),
            fleet.dir.path().display()
        );
        reads::name_readers(false);
    });
}
