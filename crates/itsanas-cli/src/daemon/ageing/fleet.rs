//! The machines, and what happens to them: sittings, sessions over loopback
//! whole or cut, a limit, a restart, room given by another account.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use itsanas_crypto::{ChunkId, DeviceId, KdfParams, Keystore, ObjectId, UserId};
use itsanas_folder::Folder;
use itsanas_net::PeerServer;
use itsanas_node::config::Config;
use itsanas_node::contact::SharedBoard;
use itsanas_policy::Scope as PolicyScope;

use super::model::{Content, Model};
use crate::daemon::{
    pace::PassPace,
    pledge::{check_standing, peer_service, refresh_rooms, rooms},
    reconciling::look_at,
    round::sync_once,
    snapshot::Outage,
};
use crate::node::Node;
use crate::testing::{PASSPHRASE, coordinator_keys};

/// The host of another account, after the three machines of this one.
pub(super) const HOST: usize = 3;

const GB: u64 = 1_000_000_000;

/// The names of the two accounts, as the coordinator knows them.
const ACCOUNT: &str = "camille";
const GIVER: &str = "dominique";

pub(super) struct Machine {
    node: Option<Node>,
    door: PeerServer,
}

impl Machine {
    fn new(node: Node) -> Self {
        Self {
            node: Some(node),
            door: PeerServer::bind("127.0.0.1:0").expect("bind"),
        }
    }

    pub(super) fn node(&self) -> &Node {
        self.node.as_ref().expect("a machine is open between acts")
    }

    pub(super) fn name(&self) -> String {
        let home = self.node().home.file_name().expect("a name");
        home.to_string_lossy().into_owned()
    }

    pub(super) fn folder(&self) -> Folder {
        Folder::open(self.node().config.folder.as_ref().expect("a folder")).expect("folder")
    }

    /// One pass of the daemon's loop over the folder, the trash and what was
    /// pushed here.
    fn look(&self, deep: bool) {
        let folder = (self.folder(), None);
        look_at(self.node(), Some(&folder), deep, &mut PassPace::default());
    }

    /// The machine, after a look.
    pub(super) fn looked(self) -> Self {
        self.look(false);
        self
    }

    /// Every file the machine shows, the trash left out.
    pub(super) fn listed(&self) -> BTreeMap<String, Content> {
        let trashed = self.trashed();
        let mut listed = self.known();
        listed.retain(|path, _| !trashed.contains(path));
        listed
    }

    /// Every file of the account the machine knows of, in the trash or not. A
    /// log cut short on its way here is only behind, as before that session.
    pub(super) fn known(&self) -> BTreeMap<String, Content> {
        let node = self.node();
        let listing = itsanas_store::catalogue(&node.store, &node.vault).expect("listing");
        let (name, left_out) = (self.name(), &listing.left_out);
        assert!(left_out.is_empty(), "{name}: left out {left_out:?}");
        let files = listing.files.into_iter();
        files.map(|file| (file.path, file.content_hash)).collect()
    }

    /// The account's trash as this machine sees it.
    pub(super) fn trashed(&self) -> std::collections::BTreeSet<String> {
        let node = self.node();
        let shared = itsanas_store::deletion::shared(&node.store, &node.vault).expect("trash");
        shared.into_keys().collect()
    }

    /// The ends of the logs here, and how many files are.
    fn state(&self) -> (Vec<(DeviceId, ObjectId, u64)>, usize) {
        let node = self.node();
        let mut heads = node.vault.heads_for(node.store.owner()).expect("heads");
        heads.push((
            node.store.device_id(),
            node.store.head_segment().expect("head").expect("a log"),
            node.store.chain_length().expect("length"),
        ));
        (heads, node.store.entries().expect("entries").len())
    }

    /// Whether every chunk of `path` is here, in the store or kept for the
    /// account.
    pub(super) fn has_chunks(&self, chunks: &[ChunkId], owner: UserId) -> bool {
        let node = self.node();
        chunks.iter().all(|chunk| {
            node.store.has_chunk(chunk) || node.vault.has_chunk(owner, chunk).expect("vault")
        })
    }

    /// The daily sweep of the traces, on a clock more than a year ahead.
    pub(super) fn sweep_the_traces(&self) -> usize {
        let later = itsanas_store::now_unix() + 400 * itsanas_store::trash::DAY;
        let node = self.node();
        itsanas_store::traces::sweep(&node.store, &node.vault, later).expect("sweep")
    }
}

pub(super) struct Fleet {
    pub(super) machines: Vec<Machine>,
    coordinator: SocketAddr,
    seed: u64,
    dir: tempfile::TempDir,
}

/// Who the machines are: drawn from the seed, as which of two edits keeps the
/// name depends on it.
struct Who {
    name: &'static str,
    username: &'static str,
    account: u8,
    device: u8,
}

/// The home of a machine whose keys are known beforehand, not yet opened. The
/// same bytes `Node::create` seals, under a cheaper cost: it is opened again
/// tens of times.
fn seeded_home(home: &Path, who: &Who, seed: u64) {
    let key = |which: u8| {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&seed.to_le_bytes()).update(&[which]);
        *hasher.finalize().as_bytes()
    };
    let secrets = [key(who.account), key(who.device)].concat();
    let cost = KdfParams::INSECURE_FOR_TESTS;
    let label = itsanas_node::node::KEYSTORE_LABEL;
    let sealed = Keystore::lock(PASSPHRASE, label, &secrets, cost).expect("seal");
    std::fs::create_dir_all(home).expect("home");
    std::fs::write(home.join("keystore.bin"), sealed.to_bytes()).expect("keystore");
}

/// A machine, enrolled, offering room, with a folder.
fn member(dir: &Path, coordinator: SocketAddr, who: &Who, seed: u64) -> Machine {
    let home = dir.join(who.name);
    seeded_home(&home, who, seed);
    let config = Config {
        username: who.username.to_owned(),
        coordinator: Some(coordinator.to_string()),
        coordinator_device: Some(coordinator_keys().device_id().to_hex()),
        contribute: true,
        pledge_bytes: GB,
        folder: Some(dir.join(format!("{}-folder", who.name))),
        ..Config::default()
    };
    config.save(&Node::config_path(&home)).expect("config");
    let node = Node::open(&home, PASSPHRASE).expect("open");
    itsanas_node::coordinator::ensure_enrolled(&node, itsanas_discover::now_unix()).expect("enrol");
    Machine::new(node)
}

/// A machine of this account.
const fn ours(name: &'static str, device: u8) -> Who {
    Who {
        name,
        username: ACCOUNT,
        account: 0,
        device,
    }
}

impl Fleet {
    pub(super) fn found(coordinator: SocketAddr, seed: u64) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let host = Who {
            name: "host",
            username: GIVER,
            account: 10,
            device: 11,
        };
        let machines: Vec<Machine> = [ours("desk", 1), ours("nas", 2), ours("laptop", 3), host]
            .iter()
            .map(|who| member(dir.path(), coordinator, who, seed))
            .collect();
        crate::rooms::take_from(machines[0].node(), GIVER).expect("take");
        Self {
            machines,
            coordinator,
            seed,
            dir,
        }
    }

    /// The `nth` new machine of the account: its key, and nothing else.
    pub(super) fn restored(&self, nth: u8) -> Machine {
        let who = ours("restored", 20 + nth);
        let dir = self.dir.path().join(format!("restored {nth}"));
        std::fs::create_dir_all(&dir).expect("directory");
        member(&dir, self.coordinator, &who, self.seed)
    }

    pub(super) fn look(&self, at: usize, deep: bool) {
        self.machines[at].look(deep);
    }

    /// The host gives this account room, or ends it.
    pub(super) fn room(&self, given: bool) {
        let bytes = if given { GB } else { 0 };
        let now = itsanas_discover::now_unix();
        crate::rooms::give(self.machines[HOST].node(), ACCOUNT, bytes, None, 0, now).expect("room");
    }

    /// Hold machine `at` to one part in `parts` of what it has, or let it have
    /// everything again. The smallest first: every edit here is longer than the
    /// one before, so the newest are those only listed.
    pub(super) fn limit(&mut self, at: usize, parts: Option<u64>) {
        let node = self.machines[at].node.as_mut().expect("open");
        let held = node.store.local_bytes().expect("bytes");
        node.config.keep_bytes = parts.map(|parts| held / parts);
        node.config.keep_order = itsanas_policy::keeping::Order::Smallest;
        node.save_config().expect("config");
    }

    /// `itsanas gc`, a grace that is over by the days this account lives.
    pub(super) fn collect(&self, at: usize) {
        crate::doctor::collect(self.machines[at].node(), 0).expect("gc");
    }

    /// The machine is switched off and on again.
    pub(super) fn reopen(&mut self, at: usize) {
        let machine = &mut self.machines[at];
        let home = machine.node.take().expect("open").home.clone();
        machine.node = Some(Node::open(&home, PASSPHRASE).expect("open"));
    }

    /// One session, `from` dialling `to`, cut once `cut` bytes went by.
    pub(super) fn meet(&self, from: usize, to: usize, cut: Option<u64>) {
        let (from, to) = (&self.machines[from], &self.machines[to]);
        meet(from, to, cut, PolicyScope::Everything);
    }

    /// `new` hears of everything from machine `at` and downloads nothing, as
    /// on a link that is counted.
    pub(super) fn hear_from(&self, new: &Machine, at: usize) {
        meet(new, &self.machines[at], None, PolicyScope::Metadata);
    }

    pub(super) fn meet_with(&self, new: &Machine, at: usize) {
        meet(new, &self.machines[at], None, PolicyScope::Everything);
        new.look(false);
    }

    /// Rounds between every machine until one changes no log and no listing.
    /// Each dials each other, as the daemons do: a file may be left on the one
    /// machine another has not dialled yet.
    pub(super) fn everybody_meets(&self) {
        let some = [(1, 0), (2, 1), (0, 2)];
        let others = [(0, 1), (1, 2), (2, 0), (0, HOST), (1, HOST), (2, HOST)];
        let mut before = Vec::new();
        for round in 0..12 {
            let pairs = if round % 2 == 0 { &some[..] } else { &others };
            for (from, to) in pairs {
                self.look(*from, false);
                self.meet(*from, *to, None);
                self.look(*from, false);
                if *to != HOST {
                    self.look(*to, false);
                }
            }
            let machines = self.machines[..HOST].iter();
            let after: Vec<_> = machines.map(Machine::state).collect();
            if after == before {
                return;
            }
            before = after;
        }
        panic!("machines at rest still change something at every round");
    }

    /// The paths edited apart, settled as the first machine shows them.
    pub(super) fn settle(&self, model: &mut Model) {
        model.settled(&self.machines[0].listed());
    }

    /// The first few paths a machine lists otherwise than `model` has them, and
    /// all there is to know of them.
    pub(super) fn tell_what_differs(&self, model: &Model) {
        let mut paths = std::collections::BTreeSet::new();
        for machine in &self.machines[..HOST] {
            let listed = machine.listed();
            let other = |path: &&String| listed.get(*path) != model.live.get(*path);
            paths.extend(
                listed
                    .keys()
                    .chain(model.live.keys())
                    .filter(other)
                    .cloned(),
            );
        }
        for path in paths.iter().take(5) {
            self.tell_all_about(path);
        }
    }

    /// What each machine says of `path` and its copies, for the journal.
    pub(super) fn tell_all_about(&self, path: &str) {
        for machine in &self.machines[..HOST] {
            let node = machine.node();
            println!("{} says of {path}:", machine.name());
            let written = itsanas_store::versions(&node.store, &node.vault, path);
            println!("  written: {:#?}", written.expect("versions"));
            for (other, entry) in node.store.entries().expect("entries") {
                if other == path || super::model::is_copy_of(&other, path) {
                    println!(
                        "  here {other}: {:?} {:?}",
                        entry.version,
                        &entry.content_hash[..4]
                    );
                }
            }
            for (other, content) in machine.known() {
                if other == path || super::model::is_copy_of(&other, path) {
                    println!("  listed {other}: {:?}", &content[..4]);
                }
            }
        }
    }

    /// How many segments each machine of the account sealed.
    pub(super) fn segments(&self) -> Vec<u64> {
        let machines = self.machines[..HOST].iter();
        machines
            .map(|machine| machine.node().store.chain_length().expect("length"))
            .collect()
    }
}

/// Stops the listener even when the session panics.
struct StopOnDrop<'a>(&'a AtomicBool, SocketAddr);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.1);
    }
}

/// One session as the daemon has it, with `to` listening as its daemon does.
fn meet(from: &Machine, to: &Machine, cut: Option<u64>, moves: PolicyScope) {
    let (client, server) = (from.node(), to.node());
    println!("{} meets {}, cut {cut:?}", from.name(), to.name());
    refresh_rooms(server, false).expect("rooms");
    check_standing(server, &mut Outage::new());
    let board = SharedBoard::default();
    let room = rooms(server);
    let service = peer_service(server, &board, &room);
    let door = to.door.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| to.door.serve_until(&service, &server.device, &shutdown));
        let _stop = StopOnDrop(&shutdown, door);
        let address = cut.map_or(door, |bytes| cut_after(door, bytes));
        let met = sync_once(
            client,
            &address.to_string(),
            None,
            Some(server.store.device_id()),
            true,
            false,
            moves,
        );
        assert!(
            met.is_some() || cut.is_some(),
            "{} did not reach {}",
            from.name(),
            to.name()
        );
    });
}

/// A wire to `door` that goes dead once `bytes` went over it, both ways
/// together.
fn cut_after(door: SocketAddr, bytes: u64) -> SocketAddr {
    let wire = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = wire.local_addr().expect("address");
    std::thread::spawn(move || {
        let Ok((near, _)) = wire.accept() else { return };
        let Ok(far) = TcpStream::connect(door) else {
            return;
        };
        let gone = Arc::new(AtomicU64::new(0));
        let ways = [(&near, &far), (&far, &near)].map(|(from, to)| {
            (
                from.try_clone().expect("a socket"),
                to.try_clone().expect("a socket"),
                Arc::clone(&gone),
            )
        });
        for (from, to, gone) in ways {
            std::thread::spawn(move || carry(from, to, &gone, bytes));
        }
    });
    address
}

fn carry(mut from: TcpStream, mut to: TcpStream, gone: &AtomicU64, most: u64) {
    let mut buffer = [0_u8; 4096];
    while let Ok(read @ 1..) = from.read(&mut buffer) {
        let read_u64 = u64::try_from(read).unwrap_or(u64::MAX);
        if gone.fetch_add(read_u64, Ordering::Relaxed) >= most
            || to.write_all(&buffer[..read]).is_err()
        {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}
