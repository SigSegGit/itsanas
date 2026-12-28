//! `itsanas prove`, and once a week by itself: a few files drawn at random are
//! fetched from the other machines, opened with the account's key and compared
//! with what was stored. What a storage challenge answers is that a machine
//! holds a piece; this answers that the file comes back.
//!
//! Nothing fetched is kept, and what this machine holds is never read for it. A
//! machine that no longer gives a piece it is recorded as holding is sent it
//! again on the spot; when that does not help, it loses that record, and does
//! not get it back by saying that it holds the piece.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use itsanas_crypto::{ChunkId, DeviceId};
use itsanas_net::{Offer, PeerClient};
use itsanas_node::config::format_size;
use itsanas_store::FileEntry;
use serde_json::{Value, json};

use crate::error::Result;
use crate::node::Node;
use crate::terminal::say;

/// Where the last proof is kept, in the home. It names no file.
const FILE: &str = "proof.state";
/// How often a daemon does it.
const EVERY: u64 = 7 * 24 * 3600;
/// How long after a try that reached nobody it is tried again.
const RETRY: u64 = 6 * 3600;
/// The files drawn.
const FILES: usize = 40;
/// What one proof brings here at most.
const BYTES: u64 = 32 << 20;
/// A file larger than this is read in part: two of its pieces.
const WHOLE: u64 = 4 << 20;
/// How long one proof lasts at most: a page waits for it.
const LASTS: Duration = Duration::from_secs(60);

type Targets = Vec<(String, Option<DeviceId>)>;

/// What a proof found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Proof {
    /// When it was made (unix), and when one was last tried.
    pub(crate) at: u64,
    tried: u64,
    /// Files fetched whole, opened, and the same as what was stored.
    pub(crate) whole: u64,
    /// Files too large for that, of which two pieces were.
    pub(crate) part: u64,
    /// Files no machine that holds them answered for in time.
    pub(crate) away: u64,
    /// Files every machine recorded as holding them failed to give.
    pub(crate) gone: u64,
    /// Files not yet on another machine.
    pub(crate) waiting: u64,
    /// The bytes fetched.
    bytes: u64,
    /// The machines that gave something.
    machines: u64,
    /// The first files of `gone`: said once, never written down.
    names: Vec<String>,
}

impl Proof {
    fn to_json(&self) -> Value {
        json!({
            "at": self.at, "tried": self.tried, "whole": self.whole, "part": self.part,
            "away": self.away, "gone": self.gone, "waiting": self.waiting,
            "bytes": self.bytes, "machines": self.machines,
        })
    }

    /// The last one made in `home`, or nothing at all.
    pub(crate) fn last(home: &Path) -> Self {
        let kept: Option<Value> = std::fs::read(home.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let of = |key: &str| {
            let kept = kept.as_ref()?;
            kept[key].as_u64()
        };
        Self {
            at: of("at").unwrap_or(0),
            tried: of("tried").unwrap_or(0),
            whole: of("whole").unwrap_or(0),
            part: of("part").unwrap_or(0),
            away: of("away").unwrap_or(0),
            gone: of("gone").unwrap_or(0),
            waiting: of("waiting").unwrap_or(0),
            bytes: of("bytes").unwrap_or(0),
            machines: of("machines").unwrap_or(0),
            names: Vec::new(),
        }
    }

    /// Kept as the last one, unless nobody answered: the one before says more.
    fn keep(&self, home: &Path) {
        let kept = if self.says_something() {
            self.to_json()
        } else {
            let mut before = Self::last(home);
            before.tried = self.tried;
            before.to_json()
        };
        let written = itsanas_store::whole::replace(home, FILE, kept.to_string().as_bytes());
        if let Err(error) = written {
            eprintln!("itsanas: could not note the proof: {error}");
        }
    }

    const fn says_something(&self) -> bool {
        self.whole + self.part + self.gone > 0
    }

    /// As a person reads it.
    pub(crate) fn describe(&self) -> String {
        if !self.says_something() {
            return if self.away + self.waiting == 0 {
                "no file to read back yet".to_owned()
            } else {
                "no other machine that answers holds the files drawn yet".to_owned()
            };
        }
        let mut said = format!(
            "{} files read back from {} other machine(s), opened and compared ({})",
            self.whole + self.part,
            self.machines,
            format_size(self.bytes)
        );
        if self.part > 0 {
            let _ = write!(said, ", {} of them in part, being large", self.part);
        }
        if self.waiting > 0 {
            let _ = write!(said, "; {} on no other machine yet", self.waiting);
        }
        if self.away > 0 {
            let _ = write!(said, "; {} on machines that did not answer", self.away);
        }
        if self.gone > 0 {
            let _ = write!(
                said,
                "; {} NOT given back by the machines said to hold them",
                self.gone
            );
        }
        said
    }
}

/// Whether a daemon makes one at `now`.
pub(crate) fn is_due(home: &Path, now: u64) -> bool {
    let last = Proof::last(home);
    // A clock set back is no reason to wait for it.
    now.abs_diff(last.at) >= EVERY && now.abs_diff(last.tried) >= RETRY
}

/// One file drawn, and the pieces of it asked for.
struct Drawn {
    path: String,
    entry: FileEntry,
    asked: Vec<ChunkId>,
}

impl Drawn {
    fn is_whole(&self) -> bool {
        self.asked.len() == self.entry.chunks.len()
    }
}

/// Make one and keep it: from the account's machines, then the hosts.
pub(crate) fn prove(node: &Node, halted: &dyn Fn() -> bool) -> Result<Proof> {
    let mut seed = [0u8; 32];
    let _ = getrandom::fill(&mut seed);
    let sources: [&dyn Fn() -> Targets; 2] =
        [&|| crate::syncing::account_targets(node, None), &|| {
            crate::files::host_targets(node)
        }];
    let proof = prove_from(node, &seed, &sources, halted)?;
    proof.keep(&node.home);
    Ok(proof)
}

fn draw(node: &Node, seed: &[u8; 32], proof: &mut Proof) -> Result<(Vec<Drawn>, Wanted)> {
    let mut wanted = Wanted::new();
    let mut files = Vec::new();
    let mut bytes = 0u64;
    let unsealed = node.store.unsealed_paths()?;
    for (path, entry) in itsanas_store::sample(&node.store, &node.vault, seed, FILES)? {
        let count = entry.chunks.len();
        if count == 0 {
            continue;
        }
        // Its pieces may be elsewhere: nobody else can say of which file.
        if unsealed.contains(&path) {
            proof.waiting += 1;
            continue;
        }
        let asked: Vec<ChunkId> = if entry.size <= WHOLE {
            entry.chunks.clone()
        } else {
            let at = usize::from(u16::from_le_bytes([seed[0], seed[1]])) % count;
            let two = BTreeSet::from([at, (at + count / 2) % count]);
            two.into_iter().map(|at| entry.chunks[at]).collect()
        };
        // Chunks are of one size but for the last: near enough for a bound.
        let costs = entry.size / count as u64 * asked.len() as u64;
        if bytes + costs > BYTES && !files.is_empty() {
            continue;
        }
        let mut held = Vec::with_capacity(asked.len());
        for chunk in &asked {
            let holders = node.store.remote_holders(chunk)?;
            held.push((*chunk, holders.into_iter().map(|at| at.device).collect()));
        }
        if held
            .iter()
            .any(|(_, at): &(_, BTreeSet<DeviceId>)| at.is_empty())
        {
            proof.waiting += 1;
            continue;
        }
        bytes += costs;
        wanted.extend(held);
        files.push(Drawn { path, entry, asked });
    }
    Ok((files, wanted))
}

/// The pieces asked for, and the machines that may still give each.
type Wanted = BTreeMap<ChunkId, BTreeSet<DeviceId>>;

fn prove_from(
    node: &Node,
    seed: &[u8; 32],
    sources: &[&dyn Fn() -> Targets],
    halted: &dyn Fn() -> bool,
) -> Result<Proof> {
    let now = itsanas_discover::now_unix();
    let mut proof = Proof {
        at: now,
        tried: now,
        ..Proof::default()
    };
    let (files, mut wanted) = draw(node, seed, &mut proof)?;
    let mut opened: BTreeMap<ChunkId, Vec<u8>> = BTreeMap::new();
    let until = Instant::now() + LASTS;
    let mut dialled = BTreeSet::new();
    'sources: for targets in sources {
        if opened.len() == wanted.len() {
            break;
        }
        for (address, device) in targets() {
            if halted() || Instant::now() >= until || opened.len() == wanted.len() {
                break 'sources;
            }
            // One that holds nothing asked for is not worth a connection.
            let useful = device.is_none_or(|device| wanted.values().any(|at| at.contains(&device)));
            if useful && dialled.insert((address.clone(), device)) {
                ask(
                    node,
                    &address,
                    device,
                    until,
                    &mut wanted,
                    &mut opened,
                    &mut proof,
                )?;
            }
        }
    }
    for file in files {
        if file.asked.iter().all(|chunk| opened.contains_key(chunk)) {
            if !file.is_whole() {
                proof.part += 1;
                continue;
            }
            let mut hash = blake3::Hasher::new();
            for chunk in &file.entry.chunks {
                hash.update(&opened[chunk]);
            }
            if *hash.finalize().as_bytes() == file.entry.content_hash {
                proof.whole += 1;
                continue;
            }
        } else if file
            .asked
            .iter()
            .all(|chunk| opened.contains_key(chunk) || !wanted[chunk].is_empty())
        {
            proof.away += 1;
            continue;
        }
        proof.gone += 1;
        proof.names.push(file.path);
    }
    Ok(proof)
}

/// Ask the machine at `address` for what it is recorded as holding and nobody
/// gave yet.
fn ask(
    node: &Node,
    address: &str,
    device: Option<DeviceId>,
    until: Instant,
    wanted: &mut Wanted,
    opened: &mut BTreeMap<ChunkId, Vec<u8>>,
    proof: &mut Proof,
) -> Result<()> {
    let owner = node.store.owner();
    let Ok(mut client) = crate::syncing::connect_peer(address, &node.device, owner, device) else {
        return Ok(());
    };
    let _ = node.introduce(&mut client, itsanas_discover::now_unix());
    let peer = client.peer_device();
    let asked: Vec<ChunkId> = wanted
        .iter()
        .filter(|(chunk, at)| at.contains(&peer) && !opened.contains_key(chunk))
        .map(|(chunk, _)| *chunk)
        .collect();
    let before = opened.len();
    let mut refuted = read(node, &mut client, &asked, until, opened, proof);
    proof.machines += u64::from(opened.len() > before);
    for chunk in &refuted {
        if let Some(at) = wanted.get_mut(chunk) {
            at.remove(&peer);
        }
    }
    // What it lost is sent again now, and believed once read back: unless it is
    // in a country the account has left since.
    let may_send = node.store.may_send_to(&peer)?;
    let again: Vec<ChunkId> = refuted
        .iter()
        .filter(|chunk| {
            if !may_send {
                return false;
            }
            let sealed = node.store.sound_chunk(chunk).ok().flatten();
            sealed.is_some_and(|sealed| {
                matches!(client.store_chunk(owner, **chunk, sealed), Ok(Offer::Taken))
            })
        })
        .copied()
        .collect();
    if !again.is_empty() {
        let mut back = BTreeMap::new();
        read(
            node,
            &mut client,
            &again,
            until,
            &mut back,
            &mut Proof::default(),
        );
        refuted.retain(|chunk| !back.contains_key(chunk));
        let back: Vec<ChunkId> = back.into_keys().collect();
        node.store
            .record_stored_at(&back, &peer, itsanas_discover::now_unix())?;
    }
    if refuted.is_empty() {
        return Ok(());
    }
    // The rest is no copy, whatever it goes on saying it holds: noted as given
    // up, which only its storing it anew undoes, and it may drop what it has.
    let _ = client.may_evict(owner, refuted.clone());
    let now = itsanas_discover::now_unix();
    node.store.forget_holders(&refuted, &peer)?;
    node.store.note_released(&refuted, &peer, now)?;
    node.store.enqueue_short(&refuted, now)?;
    Ok(())
}

/// Have `client` give `asked`, into `opened`; those it answered about and did
/// not give, or not as they were stored.
fn read(
    node: &Node,
    client: &mut PeerClient,
    asked: &[ChunkId],
    until: Instant,
    opened: &mut BTreeMap<ChunkId, Vec<u8>>,
    proof: &mut Proof,
) -> Vec<ChunkId> {
    let mut refuted = Vec::new();
    // By a few, so that a slow line stops near the time given.
    for few in asked.chunks(16) {
        if Instant::now() >= until {
            break;
        }
        let answered = client.chunks(node.store.owner(), few, |chunk, sealed| {
            let plain = sealed
                .and_then(|sealed| node.user.open_chunk(chunk, &sealed).ok())
                .filter(|plain| node.user.chunk_id(plain) == *chunk);
            if let Some(plain) = plain {
                proof.bytes += plain.len() as u64;
                opened.insert(*chunk, plain);
            } else {
                refuted.push(*chunk);
            }
            Ok(())
        });
        if answered.is_err() {
            break;
        }
    }
    refuted
}

/// What a daemon does after a full round.
pub(crate) fn once_a_week(node: &Node, halted: &dyn Fn() -> bool) {
    if !is_due(&node.home, itsanas_discover::now_unix()) {
        return;
    }
    match prove(node, halted) {
        Ok(proof) if proof.says_something() => {
            println!("proof: {}", proof.describe());
            for name in proof.names.iter().take(5) {
                println!("  not given back: {name}");
            }
        }
        Ok(_) => {}
        Err(error) => eprintln!("itsanas: could not read files back from the others: {error}"),
    }
}

/// `/api/proof`: the last one, or (`go`) one made now; and the last comparison
/// with each machine of the account.
pub(crate) fn answer(node: &Node, go: bool) -> Result<Value> {
    let mut said = if go {
        let proof = prove(node, &|| false)?;
        let mut said = proof.to_json();
        said["names"] = json!(proof.names.iter().take(5).collect::<Vec<_>>());
        said
    } else {
        Proof::last(&node.home).to_json()
    };
    said["compared"] = crate::agreement::to_json(node, itsanas_discover::now_unix());
    Ok(said)
}

/// `itsanas prove`: a few files read back now.
pub(crate) fn on(node: &Node) -> Result<()> {
    let proof = prove(node, &|| false)?;
    say!("{}", proof.describe());
    for name in &proof.names {
        say!("  not given back: {name}");
    }
    if proof.gone > 0 {
        return Err(crate::error::CliError::Usage(
            "The next round sends again what this machine holds of them; `itsanas doctor` says what it does not.".to_owned(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
