//! A sync round for a device that cannot hold its whole account.
//!
//! # Why this is not part of `session`
//!
//! The network layer moves bytes and does not decide which ones matter. The
//! *choice* is `itsanas_policy::keeping`, the listing it chooses from is
//! `itsanas_store::catalogue`, and joining those two to a connection is the
//! shell's job. Putting it in `session` would make the network crate depend on
//! a policy it has no opinion about.
//!
//! # The shape of a round with a budget
//!
//! 1. **Push.** Offer this device's own work. Unchanged, and unconditional: a
//!    device short of room still owes the account everything it has created.
//! 2. **Refresh.** Fetch signed log segments — kilobytes — so the catalogue
//!    knows every file the account has, with sizes and dates.
//! 3. **Choose.** Rank by the configured order, fill the budget, and get back
//!    both halves: what to fetch and what to let go of.
//! 4. **Fetch.** Ask only for the chunks of the chosen files. Everything else
//!    defers exactly as it does when a peer is asleep, and stays listed.
//! 5. **Release.** Let go of content that is here and not chosen — refused for
//!    any chunk no live holder is known to have, which is what keeps a budget
//!    from becoming a delete.
//! 6. **Say so.** Tell the peer what was released, so its ledger stops counting
//!    this device as a copy of chunks it no longer has.
//!
//! Step 6 is the one that is easy to leave out and expensive to leave out. The
//! placement ledger is what somebody consults before believing their data is
//! safe; a device that quietly stops holding chunks while every peer still
//! counts it inflates that number, and the audit — sixteen chunks per peer per
//! round — would take most of a year to notice on a million-chunk account.
//!
//! # A laptop takes none of this path
//!
//! With no budget and no filter the round is exactly what it always was. The
//! selective path costs a second walk of the log; there is no reason to pay it
//! on a machine that is going to want everything anyway.

use std::collections::BTreeSet;

use itsanas_crypto::ChunkId;
use itsanas_net::{PeerClient, Placement, protocol::MAX_HAVE_BATCH, session};
use itsanas_policy::keeping::{Candidate, Keeping, Left};
use itsanas_store::{Presence, Release, Store, Vault};

use crate::error::Result;

/// What a selective round did, beyond the ordinary push and pull counters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeepingReport {
    /// Files that arrived because the choice wanted them here.
    pub fetched: usize,
    /// Files whose content was let go of.
    pub released: usize,
    /// Bytes reclaimed by those releases.
    pub freed: u64,
    /// Files that should have been let go of and could not be, because too few
    /// other live machines hold some chunk of them.
    ///
    /// Not a failure to hide: it means the budget is over its limit *and*
    /// letting go would leave fewer than two copies. The honest answer is to
    /// keep it and say so.
    pub not_safe_yet: usize,
    /// Files left out because they are larger than the whole budget.
    pub too_large: usize,
    /// Files left where they are because the budget was already full.
    pub not_room: usize,
    /// Files outside the path filter.
    pub filtered: usize,
    /// Whether the peer was told what this device released.
    pub told_the_peer: bool,
    /// Storage challenges put to this peer before anything was released.
    pub challenged: usize,
    /// How many of them it failed.
    pub challenges_failed: usize,
}

impl KeepingReport {
    /// Whether anything happened worth a line of output.
    #[must_use]
    pub const fn worth_reporting(&self) -> bool {
        self.fetched > 0 || self.released > 0 || self.not_safe_yet > 0 || self.challenges_failed > 0
    }
}

/// What this device is to have of its account, decided from the whole listing.
struct Chosen {
    /// Files that belong here.
    kept: BTreeSet<String>,
    /// Those of them whose content is not here yet.
    to_fetch: Vec<String>,
    /// The chunks of the conflict copies that belong here: no log names a copy,
    /// so `kept` alone does not lead to them.
    copies: BTreeSet<ChunkId>,
    /// Files that do not belong here, the ones freed by hand included.
    left: BTreeSet<String>,
    /// Those of them whose content is still here.
    to_release: Vec<String>,
    too_large: usize,
    not_room: usize,
    filtered: usize,
}

/// Apply `keeping` to every file the account has.
///
/// One function for the round and for the drain of the vault: two answers to
/// "does this file belong here" is how one of them undoes the other.
fn choose_here(store: &Store, vault: &Vault, keeping: &Keeping) -> Result<Chosen> {
    let mut left = itsanas_store::freed::list(store.root());
    let mut listing = itsanas_store::catalogue(store, vault)?;
    // Freed by hand: no limit brings it back, and it takes no room in one. One
    // whose copies were not proved yet when it was freed is let go by a round.
    let (freed, files): (Vec<_>, Vec<_>) = std::mem::take(&mut listing.files)
        .into_iter()
        .partition(|known| left.contains(&known.path));
    listing.files = files;
    let still_here = freed
        .into_iter()
        .filter(|known| known.presence == Presence::Local)
        .map(|known| known.path);
    // The conflict copies applying the logs would make take their room in the
    // limit too. Uncounted, they were made and let go of again at every round.
    let copies = itsanas_store::catalogue::conflict_copies(store, vault)?;
    listing
        .files
        .extend(copies.iter().map(|copy| itsanas_store::Known {
            path: copy.path.clone(),
            size: copy.entry.size,
            modified_unix: copy.entry.modified_unix,
            presence: Presence::Absent,
            content_hash: copy.entry.content_hash,
        }));
    let candidates: Vec<Candidate<'_>> = listing
        .files
        .iter()
        .map(|known| Candidate {
            path: known.path.as_str(),
            size: known.size,
            modified_unix: known.modified_unix,
            here: known.presence == Presence::Local,
        })
        .collect();
    let choice = itsanas_policy::keeping::choose(&candidates, keeping);
    let path = |index: usize| candidates[index].path.to_owned();
    left.extend(choice.leave.iter().map(|(index, _)| path(*index)));
    let kept: BTreeSet<String> = choice.keep.iter().copied().map(path).collect();
    Ok(Chosen {
        copies: copies
            .into_iter()
            .filter(|copy| kept.contains(&copy.path))
            .flat_map(|copy| copy.entry.chunks)
            .collect(),
        kept,
        to_fetch: choice.to_fetch(&candidates).into_iter().map(path).collect(),
        left,
        to_release: choice
            .to_release(&candidates)
            .into_iter()
            .map(path)
            .chain(still_here)
            .collect(),
        too_large: choice.left_because(Left::TooLarge),
        not_room: choice.left_because(Left::NoRoom),
        filtered: choice.left_because(Left::Filtered),
    })
}

/// Take in what peers pushed into this device's vault, and only what it is to
/// have: what a round lets go of is still in the vault, and taken back here it
/// would be let go again at the next round, for ever.
///
/// # Errors
///
/// If the vault or the store cannot be read or written.
pub fn drain(store: &Store, vault: &Vault, keeping: &Keeping) -> Result<itsanas_sync::SyncReport> {
    if keeping.is_everything() {
        return Ok(session::drain_vault(store, vault)?);
    }
    let left = choose_here(store, vault, keeping)?.left;
    Ok(session::drain_vault_without(store, vault, &left)?)
}

/// One round against `client`, honouring what this device was told to keep.
///
/// # Errors
///
/// If the peer fails, or the store cannot be read or written.
pub fn round(
    store: &Store,
    vault: &Vault,
    keeping: &Keeping,
    client: &mut PeerClient,
    scope: session::Scope,
) -> Result<(session::RoundReport, KeepingReport)> {
    round_placed(store, vault, keeping, client, scope, None)
}

/// [`round`], pushing by the round's `placement` when there is one.
///
/// `None` is `placement = everyone` and takes exactly the path [`round`]
/// always took. `Some` changes the push and nothing else: what this device
/// fetches and keeps of its own account is the budget's business, not
/// placement's, which only decides where *copies for others to hold* go.
///
/// # Errors
///
/// If the peer fails, or the store cannot be read or written.
pub fn round_placed(
    store: &Store,
    vault: &Vault,
    keeping: &Keeping,
    client: &mut PeerClient,
    scope: session::Scope,
    placement: Option<&Placement>,
) -> Result<(session::RoundReport, KeepingReport)> {
    if let Some(placement) = placement
        && keeping.is_everything()
    {
        // `session::round_scoped` with the push placed: the same three steps
        // in the same order, so a measured round differs from an everyone
        // round only in what is offered.
        session::note_contact(store, client)?;
        let push = session::push_placed(store, client, scope, Some(placement))?;
        let pull = session::pull_scoped(store, vault, client, scope)?;
        return Ok((
            session::RoundReport { push, pull },
            KeepingReport::default(),
        ));
    }
    if keeping.is_everything() {
        // Every machine with room takes this path, and it is the path this
        // project had before budgets existed. The selective one costs a second
        // walk of the log to answer a question whose answer is "all of it".
        return Ok((
            session::round_scoped(store, vault, client, scope)?,
            KeepingReport::default(),
        ));
    }

    // A round that got this far spoke to the peer, which is what makes its past
    // acknowledgements count as copies. Same reason as `session::round_scoped`.
    session::note_contact(store, client)?;

    let push = session::push_placed(store, client, scope, placement)?;
    // Tolerant, as `pull_scoped` is: a host serving one device's chain
    // tampered must not stop this device learning every other chain.
    let (fetched, mut refused) = session::refresh_tolerant(store, vault, client)?;

    let mut report = KeepingReport::default();

    if !scope.moves_content() {
        // The list is current and nothing was downloaded, which is the whole
        // point of a metadata round. Choosing now would be choosing what to
        // fetch on a connection this device has decided not to fetch over.
        let mut pull = itsanas_sync::SyncReport::default();
        pull.note_refused(&refused);
        return Ok((session::RoundReport { push, pull }, report));
    }
    drop(fetched);

    let chosen = choose_here(store, vault, keeping)?;
    report.too_large = chosen.too_large;
    report.not_room = chosen.not_room;
    report.filtered = chosen.filtered;

    // Every kept file and not only the absent ones: one that is here may have
    // been edited elsewhere, and its new chunks are wanted too. Those already
    // here are not asked for.
    let mut wanted = itsanas_store::chunks_for_all(store, vault, &chosen.kept)?;
    wanted.extend(&chosen.copies);
    let pull =
        session::fetch_only_noting(store, vault, client, &wanted, &chosen.left, &mut refused)?;
    // What arrived, not what was asked: a peer that has none of it would be
    // reported as having brought it all, every round.
    for path in &chosen.to_fetch {
        report.fetched += usize::from(store.stat(path)?.is_some());
    }

    // **Challenge before letting go, on the connection that is already open.**
    //
    // This is the only round that releases anything, and until now it was the
    // only one that never audited. The daemon audits inside `sync_once`, which
    // is a different function on a different path -- so a desktop asked its
    // peers for proof and the phone, the device that actually runs with a
    // budget and deletes its own copies, asked nobody, ever.
    //
    // That is what made forged holder records worth writing. `Request::Hosted`
    // takes a claim from any device that completes a handshake; the answer to
    // "so what stops a liar?" was "the storage challenges", and on this path
    // there were none. `Store::release` now counts only holders that have
    // answered one, which makes this call the thing that produces the evidence
    // rather than a diagnostic.
    //
    // A failure here is not an error for the round: it withdraws that peer's
    // records, which is exactly what should happen, and the release that
    // follows then finds too few proved holders and declines.
    match session::audit(store, client, session::CHALLENGES_PER_ROUND) {
        Ok(audit) => {
            report.challenged = audit.asked;
            report.challenges_failed = audit.failed;
        }
        // A peer that will not answer challenges is a peer whose records stay
        // unproved, and the release below will decline for that reason. Losing
        // the round over it would also lose the fetch that already succeeded.
        Err(_) => report.challenges_failed = 0,
    }

    let freed = release_all(store, &chosen.to_release, &mut report)?;
    report.told_the_peer = tell_the_peer(store, client, &freed);
    // What was let go is still on disk until its pack is rewritten. After the
    // peer was told, and never failing the round: a full or failing disk is
    // where compaction fails, and the release it follows has happened (red
    // team 2026-12-06). The next release, or `itsanas gc`, tries again.
    if !freed.is_empty() {
        let _ = store.compact_packs();
    }

    Ok((session::RoundReport { push, pull }, report))
}

/// Let go of every file the choice left behind, and collect what was freed.
fn release_all(
    store: &Store,
    paths: &[String],
    report: &mut KeepingReport,
) -> Result<Vec<ChunkId>> {
    let now = itsanas_discover::now_unix();
    let mut freed = Vec::new();

    for path in paths {
        // The chunk ids have to be read before the release, because afterwards
        // the index no longer knows what the file was made of — and they are
        // what the peer has to be told.
        let was = store.stat(path)?.map(|entry| entry.chunks);

        match store.release(path, now)? {
            Release::Gone(outcome) => {
                report.released += 1;
                report.freed = report.freed.saturating_add(outcome.bytes);
                if let Some(chunks) = was {
                    freed.extend(chunks);
                }
            }
            // Refused because too few other live machines hold it. The budget
            // stays over its limit, which is the correct outcome: an over-full
            // device is a nuisance, and taking the number of copies below two
            // is not.
            Release::NotSafeYet { .. } => report.not_safe_yet += 1,
            Release::NotHere => {}
        }
    }
    Ok(freed)
}

/// Tell the peer which chunks this device no longer holds.
///
/// Best effort, and deliberately not fatal: an old peer answers `false` without
/// a request being sent, and a peer that fails mid-notice has still given this
/// device the sync it dialled for. The audit remains the backstop for both.
fn tell_the_peer(store: &Store, client: &mut PeerClient, freed: &[ChunkId]) -> bool {
    if freed.is_empty() {
        return false;
    }

    // A chunk another kept file still uses was never deleted, so saying it was
    // gone would understate this device's copies — the error in the direction
    // that causes needless repair traffic rather than false confidence, but an
    // error all the same.
    let gone: Vec<ChunkId> = freed
        .iter()
        .copied()
        .filter(|chunk| !store.has_chunk(chunk))
        .collect();

    let mut told = false;
    for batch in gone.chunks(MAX_HAVE_BATCH) {
        match client.dropped(store.owner(), batch.to_vec()) {
            Ok(accepted) => told |= accepted,
            Err(_) => return told,
        }
    }
    told
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_net::{PeerClient, PeerServer, PeerService, Pledge};
    use itsanas_policy::keeping::{Keeping, Order};
    use itsanas_store::{ChunkerConfig, Presence, Store, Vault};

    use super::{KeepingReport, round};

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
    /// threshold itself is tested.
    fn note_a_second_holder(machine: &Machine) {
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
        // And it has answered a challenge, which is what makes the claim count.
        // Without this line the helper fabricates exactly the forged record an
        // attacker writes with `Request::Hosted`: a device that has been heard
        // from and has never proved it stores anything. `Store::release` used
        // to accept that, and these tests passed *because* it did.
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
        note_a_second_holder(&small);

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
        note_a_second_holder(&small);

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
        note_a_second_holder(&small);
        assert_eq!(sync(&small, &big, &keeping).released, 2);

        for turn in 0..2 {
            let drained = drain(&small, &keeping);
            assert_eq!(drained.adopted, 0, "turn {turn}: taken back from the vault");
            assert_eq!(drained.left_out, 2, "turn {turn}");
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

        // The limit lifted, they come back.
        assert_eq!(drain(&small, &Keeping::everything()).adopted, 2);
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
        note_a_second_holder(&small);
        sync(&small, &big, &tight());
        itsanas_store::freed::add(small.store.root(), "film.mov").expect("free");
        // Freed and not let go of yet: its copies were not proved at the time.
        assert_eq!(sync(&small, &big, &tight()).released, 1, "still here");

        for keeping in [Keeping::everything(), tight()] {
            assert_eq!(drain(&small, &keeping).adopted, 0, "{keeping:?}: the vault");
            sync(&small, &big, &keeping);
            assert!(
                small.store.list().expect("list").is_empty(),
                "{keeping:?}: a peer brought back a file freed here"
            );
        }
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
        note_a_second_holder(&small);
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
            note_a_second_holder(&small);
            sync(&small, &hub, &keeping);
        }
        let settled = small.store.list().expect("list");
        assert_eq!(settled.len(), 7, "{settled:?}");
        for turn in 0..2 {
            let drained = drain(&small, &keeping);
            assert_eq!(
                (drained.adopted, drained.conflicted),
                (0, 0),
                "turn {turn}: the vault"
            );
            note_a_second_holder(&small);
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
}
