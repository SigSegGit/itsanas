//! What this machine keeps for the others: its per-device state, the room
//! and the pledge it can honour, hosting a peer, its standing with the
//! coordinator, and the checks of its vault and disks.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use itsanas_crypto::DeviceId;
use itsanas_net::{PeerClient, PeerService, Pledge, session};
use itsanas_node::contact::SharedBoard;

use super::snapshot::Outage;

use crate::{config::format_size, coordinator, node::Node};

/// Say what a device short of room did with this round.
///
/// Worth a line because none of it is a failure and all of it reads like one
/// otherwise: files arriving, files being let go of, and the case that has to be
/// said out loud -- content this device would have released and could not,
/// because no live holder is known for it. That last one means the device is
/// over its limit *and* is the only place that data exists, which is the state
/// a person most needs to be told about and the one a silent implementation
/// would hide.
pub(super) fn report_keeping(peer: &str, keeping: &crate::keeping::KeepingReport) {
    if !keeping.worth_reporting() {
        return;
    }

    let mut line = format!("{peer}: keeping");
    if keeping.fetched > 0 {
        let _ = write!(line, " {} fetched", keeping.fetched);
    }
    if keeping.released > 0 {
        let _ = write!(
            line,
            " {} let go ({} freed)",
            keeping.released,
            format_size(keeping.freed)
        );
    }
    println!("{line}");

    if keeping.not_safe_yet > 0 {
        println!(
            concat!(
                "  {} file(s) could not be let go of: letting go needs {} other ",
                "live machines,"
            ),
            keeping.not_safe_yet,
            itsanas_store::holders::SAFE_TO_RELEASE
        );
        println!("  one of which has confirmed that very chunk recently.");
        println!("  This device stays over its limit until they do.");
    }
}

/// The third half of a round: hold some of what this peer needs held.
///
/// Without it the *dialled* side does all the hosting, because `push` gives
/// this node's work away and `pull` only fetches. That shut out every member
/// behind a router they do not control -- and in a system built on members
/// holding each other's data, being unable to host is being unable to keep your
/// half of the bargain, not a missing convenience.
///
/// Runs after push and pull: a peer is given what it is owed before being asked
/// a favour, and a failure here must not cost this node the sync it came for.
/// Nothing here is fatal, including a peer too old to understand the question,
/// which answers `Refused`.
/// What the listener answers with: this node's store and vault, its pledge,
/// the relay board, and the per-account bound with this node's own claim.
/// Whether this run turns every other account away: its vault's disk is
/// away, or it is a portable copy, which travels and is nobody's host.
pub(super) fn hosts_nobody(node: &Node) -> bool {
    node.away || crate::portable::is_portable(&node.home)
}

pub(super) fn peer_service<'a>(
    node: &'a Node,
    board: &'a SharedBoard,
    rooms: &'a Rooms<'a>,
) -> PeerService<'a> {
    PeerService::new(
        &node.store,
        &node.vault,
        Pledge {
            bytes: node.config.pledge_bytes,
        },
    )
    .with_relay(board)
    .with_places(node)
    .with_disk_room(&rooms.disk)
    .keeping_spares(&local(node).spares, &rooms.spares)
    .keeping_of_its_own(node.config.keeping().budget)
    // The last round said it is overloaded, and the next may be an hour away:
    // calm now, it hosts now.
    .hosting_when_calm(&local(node).strained, super::strain::calm_now)
    // Whose each device is and what it offers, as its claim said (§8 1c).
    .with_owners(owners(node))
    .with_shares(node)
    .hosting_away(hosts_nobody(node))
    // Empty in `everyone`, so `WantHosted` answers as it always did; in
    // `measured` each round swaps its placement in (`placing::begin_round`).
    .with_placement(crate::placing::slot())
    .claiming(node.claim_bytes(itsanas_discover::now_unix()))
    .noting_siblings(&SIBLING_SEEN)
    .in_app_mode(&local(node).app)
}

/// When a machine of this account last presented its claim to this node's
/// listener: a contact, for `isolated`, on a machine the others dial in to.
pub(super) static SIBLING_SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// When the coordinator last named hosts, and which.
pub(super) type Introduced = (Instant, Vec<(DeviceId, String)>);

/// The account's rooms, and the ends of its logs when they were read.
pub(super) type RoomsRead = (
    Vec<(DeviceId, itsanas_crypto::ObjectId, u64)>,
    itsanas_store::rooms::Rooms,
);

/// What outlives a run of the loop, for one machine.
pub(super) struct Local {
    owners: itsanas_node::owners::ClaimBook,
    /// Read per offer by the listener and the hosting pull ([`Hosting`]).
    pub(super) answers_only: AtomicBool,
    /// The hosts the coordinator last named, and when ([`introduced`](super::dialling::introduced)).
    pub(super) introduced: std::sync::Mutex<Option<Introduced>>,
    /// The hosts a phone's rounds met ([`crate::rounds::meet_hosts`]).
    pub(super) hosts_met: std::sync::Mutex<crate::rounds::HostsMet>,
    /// The room the account gives and takes, and the ends of its logs in the
    /// vault when that was read ([`refresh_rooms`]).
    pub(super) rooms: std::sync::Mutex<Option<RoomsRead>>,
    /// Whether this machine runs in application mode and syncs in full now:
    /// what the listener answers to [`itsanas_net::protocol::Request::AppMode`],
    /// and whether a round asks its peers the same (HANDOVER §8 00).
    pub(super) app: AtomicBool,
    /// The other machines in application mode it found ([`crate::app_mode`]).
    pub(super) app_peers: std::sync::Mutex<crate::app_mode::AppPeers>,
    /// Where a portable copy stands, for its window ([`crate::carried`]).
    pub(super) carried: std::sync::Mutex<crate::carried::Carried>,
    /// The folder a change of it in the page or a command made this account's,
    /// and held while a pass runs ([`super::folder_in_force`]).
    pub(super) folder: std::sync::Mutex<Option<std::path::PathBuf>>,
    /// Asked to stop, a portable copy is doing one more round first.
    pub(super) last_round: AtomicBool,
    /// The machine is overloaded ([`super::strain`]): no audits, no repairs
    /// and no new hosting, from the rounds or the listener.
    pub(super) strained: AtomicBool,
    /// Files were written into the store from outside the loop (a phone's
    /// folders, [`super::note_written`]): the loop sends them in a round
    /// soon, as it does a change in its own folder.
    pub(super) written: AtomicBool,
    /// Something was changed from outside the loop ([`super::note_asked`]).
    pub(super) asked: AtomicBool,
    /// A round is wanted at once ([`super::note_round`]).
    pub(super) round_asked: AtomicBool,
    /// The sessions that were cut, to take up again ([`super::retrying`]).
    pub(super) retries: std::sync::Mutex<super::retrying::Retries>,
    /// The copies nobody counts on that this machine keeps, and the day and
    /// bytes of those it sent others ([`crate::spares`]).
    pub(super) spares: itsanas_store::spares::Spares,
    pub(super) spared: std::sync::Mutex<(u64, u64)>,
    /// This run's link is paid by what goes through it.
    pub(super) metered: AtomicBool,
    /// When it was last said that other accounts' devices wait for the
    /// coordinator ([`check_standing`]).
    standing_said: std::sync::Mutex<Option<Instant>>,
    /// This run is stopping: what ends a session under way
    /// ([`super::shutdown::mirror`]).
    pub(super) stopping: AtomicBool,
}

impl Local {
    /// [`Local::carried`], whatever a panic left of its lock.
    pub(super) fn carried(&self) -> std::sync::MutexGuard<'_, crate::carried::Carried> {
        self.carried
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// [`Local`] for `node`. One per device and not one per process: a phone's
/// process outlives a sign-out, and the next account's listener would have
/// asked the first one's coordinator pin about the devices presenting to it.
/// Kept for the life of the process, which sees a handful at most.
pub(super) fn local(node: &Node) -> &'static Local {
    static LOCALS: std::sync::Mutex<std::collections::BTreeMap<DeviceId, &'static Local>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    let mut locals = LOCALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    locals.entry(node.store.device_id()).or_insert_with(|| {
        Box::leak(Box::new(Local {
            owners: itsanas_node::owners::ClaimBook::new()
                .asking(node.store.owner(), coordinator::asker(node)),
            answers_only: AtomicBool::new(false),
            introduced: std::sync::Mutex::new(None),
            hosts_met: std::sync::Mutex::default(),
            rooms: std::sync::Mutex::new(None),
            app: AtomicBool::new(false),
            app_peers: std::sync::Mutex::new(crate::app_mode::AppPeers::default()),
            carried: std::sync::Mutex::new(crate::carried::Carried::default()),
            folder: std::sync::Mutex::new(None),
            last_round: AtomicBool::new(false),
            strained: AtomicBool::new(false),
            written: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            round_asked: AtomicBool::new(false),
            retries: std::sync::Mutex::default(),
            spares: itsanas_store::spares::Spares::default(),
            metered: AtomicBool::new(false),
            spared: std::sync::Mutex::default(),
            standing_said: std::sync::Mutex::new(None),
            stopping: AtomicBool::new(false),
        }))
    })
}

/// The claims this daemon's peers presented (§8 1c), shared by the listener,
/// which takes them, and the hosting pull, which is held to them as offers
/// are. Asks the coordinator about a device of another account when it
/// presents (§8 1c (ii)).
pub(super) fn owners(node: &Node) -> &'static itsanas_node::owners::ClaimBook {
    &local(node).owners
}

/// [`owners`], for a session outside the loop.
pub(crate) fn claim_book(node: &Node) -> &'static itsanas_node::owners::ClaimBook {
    owners(node)
}

/// Another account's machines are to be dialled: at the next round, not once
/// the list last read has aged.
pub(crate) fn note_new_machines(node: &Node) {
    *local(node)
        .introduced
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// Read what the account gives and takes ([`crate::rooms`]) and hold to it from
/// now: the listener what other accounts store here, the next dial the machines
/// of an account just added. `asked` when the choice was just made here; else
/// the account's files are read again only once another machine's log moved.
pub(crate) fn refresh_rooms(node: &Node, asked: bool) -> crate::error::Result<()> {
    let local = local(node);
    let heads = node.vault.heads_for(node.store.owner())?;
    let mut known = local
        .rooms
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if asked || known.as_ref().is_none_or(|(read_at, _)| *read_at != heads) {
        let _listing = node.store.hold_listing();
        let rooms = itsanas_store::rooms::Rooms::read(&node.store, &node.vault)?;
        if crate::sharing::refresh_accounts(node)? {
            note_new_machines(node);
        }
        *known = Some((heads, rooms));
        // What another machine put in a shared album. Not done is not lost:
        // it is asked again when a log moves.
        let _ = crate::sharing::albums::settle(node);
        let _ = crate::sharing::offered::forget_lost(node, itsanas_store::now_unix());
    }
    crate::sharing::offered::tell(node, itsanas_store::now_unix())?;
    // By a file of the account, or by a lease, which may be the cashier's word.
    if let Some((_, rooms)) = known.as_ref()
        && node.apply_rooms(rooms, &local.owners)?
    {
        note_new_machines(node);
    }
    Ok(())
}

/// Ask the coordinator about the devices whose confirmation is ageing or
/// missing (§8 1c (ii)), unless it just did not answer: `outage` says when it
/// is asked again, and what of it. The rest is said when it changes something.
pub(super) fn check_standing(node: &Node, outage: &mut Outage) {
    if outage.waits(Instant::now()) {
        return;
    }
    let report = match coordinator::standing(node, owners(node)) {
        Ok(report) => report,
        Err(error) => {
            if let Some(line) = outage.failed(&error.to_string(), Instant::now()) {
                println!("{line}");
            }
            return;
        }
    };
    if report.live + report.withdrawn + report.unenrolled > 0
        && let Some(line) = outage.succeeded(Instant::now())
    {
        println!("{line}");
    }
    if report.withdrawn > 0 {
        println!(
            "coordinator: {} device(s) presenting here were withdrawn by their account; \
             they store nothing here",
            report.withdrawn
        );
    }
    let mut said = local(node)
        .standing_said
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !(report.unpinned || report.unanswered > 0) {
        *said = None;
    } else if super::round::refusal_due(*said, Instant::now()) {
        *said = Some(Instant::now());
        if report.unpinned {
            println!(
                "coordinator: not pinned, so its word about other accounts' devices is not \
                 taken and they store nothing here; pin it with \
                 `itsanas coordinator <host:port> --device <id>`"
            );
        } else {
            println!(
                "coordinator: did not answer for {} device(s) of other accounts; until it \
                 does they store nothing here",
                report.unanswered
            );
        }
    }
}

/// What there is room for, asked per offer.
pub(super) struct Rooms<'a> {
    disk: Box<dyn Fn() -> Option<u64> + Sync + 'a>,
    spares: Box<dyn Fn() -> (u64, u64) + Sync + 'a>,
}

pub(super) fn rooms(node: &Node) -> Rooms<'_> {
    Rooms {
        disk: Box::new(disk_room(node)),
        spares: Box::new(|| (spare_room(node), spare_intake(node))),
    }
}

/// How much of it may come in before the next round: of what is really free,
/// without what the reserve file holds back, and nothing on a metered link.
fn spare_intake(node: &Node) -> u64 {
    use itsanas_node::pledges::{RESERVE, RESERVE_INTAKE};
    if local(node).metered.load(Ordering::Relaxed) {
        return 0;
    }
    let free = fs4::available_space(node.vault_dir()).unwrap_or(0);
    free.saturating_sub(RESERVE + RESERVE_INTAKE / 2)
}

/// How much copies nobody counts on may take at present: what is promised to
/// others and not used by them, as far as the disk goes with some left for its
/// owner. None on a machine that hosts nobody now.
pub(super) fn spare_room(node: &Node) -> u64 {
    let vault = node.vault_dir();
    if hosts_nobody(node)
        || cfg!(any(target_os = "android", target_os = "ios"))
        || local(node).answers_only.load(Ordering::Relaxed)
        || !vault_present(&vault)
    {
        return 0;
    }
    let held = node.held_for_others().unwrap_or(u64::MAX);
    let promised = node.config.pledge_bytes.saturating_sub(held);
    let free = fs4::available_space(&vault).unwrap_or(0);
    let free = free.saturating_add(itsanas_node::pledges::reserved(&vault));
    let left = (fs4::total_space(&vault).unwrap_or(0) / 20).max(1 << 30);
    promised.min(free.saturating_sub(left))
}

/// What the disk can still take beyond the reserve, read per offer.
/// No room at all while the vault's marker is missing: a NAS that dropped
/// while the daemon runs leaves an empty local mount point, and chunks written
/// there land on the system disk and vanish under the mount when it returns
/// (Rodin, 2026-10-13). None either while the policy says answers only: an
/// audit reads what is held and is not an offer, so it is still answered, with
/// no refusal that could pass for one.
pub(super) fn disk_room(node: &Node) -> impl Fn() -> Option<u64> + Sync + use<> {
    room_at(node.vault_dir(), &local(node).answers_only)
}

/// [`disk_room`], given the vault and the flag.
pub(super) fn room_at(
    vault: std::path::PathBuf,
    answers_only: &'static AtomicBool,
) -> impl Fn() -> Option<u64> + Sync {
    move || {
        if answers_only.load(Ordering::Relaxed) || !vault_present(&vault) {
            return Some(0);
        }
        // The reserve file is space held for exactly these chunks: free to
        // them, or `reserve = on` would refuse what it was made to keep.
        fs4::available_space(&vault).ok().map(|free| {
            free.saturating_add(itsanas_node::pledges::reserved(&vault))
                .saturating_sub(itsanas_node::pledges::RESERVE)
        })
    }
}

/// Whether the vault directory still carries its marker.
pub(crate) fn vault_present(vault: &std::path::Path) -> bool {
    vault.join(itsanas_node::node::VAULT_MARKER).is_file()
}

/// The pledge as far as the disk can still honour it (`pledges::keepable`):
/// another program filling the disk must stop the hosting, not a write.
pub(super) fn keepable_pledge(node: &Node) -> u64 {
    if local(node).answers_only.load(Ordering::Relaxed) || !vault_present(&node.vault_dir()) {
        return 0;
    }
    itsanas_node::pledges::keepable(
        node.config.pledge_bytes,
        node.vault.held_bytes().unwrap_or(0),
        crate::free_for_pledge(node),
    )
}

/// `reserve = on`: size the reserve file to what is promised and not yet
/// held, before this round takes anything in; `off`, or a vault away, takes
/// it away. A failure is said and changes nothing else.
pub(super) fn hold_the_pledge(node: &Node) {
    let dir = node.vault_dir();
    let spares = &local(node).spares;
    spares.expire(itsanas_discover::now_unix());
    spares.leave(spare_room(node));
    if !node.config.reserve || !vault_present(&dir) {
        itsanas_node::pledges::unreserve(&dir);
        return;
    }
    let Ok(free) = fs4::available_space(&dir) else {
        return;
    };
    if let Err(error) = itsanas_node::pledges::reserve(
        &dir,
        node.config.pledge_bytes,
        node.vault.held_bytes().unwrap_or(0),
        free,
    ) {
        eprintln!("itsanas: the pledge could not be held on disk ({error})");
    }
}

/// What one round takes in for another account at most, about.
const TAKEN_IN_A_ROUND: u64 = 256 << 20;

pub(super) fn take_on_hosting(node: &Node, peer: &str, client: &mut PeerClient) {
    if local(node).strained.load(Ordering::Relaxed) {
        return;
    }
    // What it takes in now is counted on: the spare copies leave it room.
    local(node)
        .spares
        .leave(spare_room(node).saturating_sub(TAKEN_IN_A_ROUND));
    let pledge = Pledge::bytes(keepable_pledge(node));
    let bound: (&dyn itsanas_net::Owners, &itsanas_store::Store) = (owners(node), &node.store);
    match session::host_for_bounded(&node.vault, client, pledge, Some(bound)) {
        // A peer that wanted nothing has nothing to say, and saying it every
        // five minutes would fill a journal with silence. A peer that wanted
        // something always leaves a line, even when the answer was "already
        // held" -- because that is the case that was silent, and a feature
        // whose success looks exactly like never having run is not verifiable.
        //
        // Found by watching for a line that never came: on this project's own
        // fleet the reciprocal half ran for hours against a peer with three
        // under-replicated chunks and printed nothing at all, because they were
        // chunks this node already had.
        Ok(report) if report.wanted == 0 => {}
        Ok(report) => {
            let mut line = format!("{peer}: asked to hold {} chunks", report.wanted);
            if report.taken > 0 {
                let _ = write!(
                    line,
                    "; took {} ({})",
                    report.taken,
                    format_size(report.bytes_taken)
                );
            }
            if report.already_held > 0 {
                let _ = write!(line, "; {} already held", report.already_held);
            }
            if let Some(why) = &report.bounded {
                let _ = write!(line, "; took no more: {why}");
            }
            if report.pledge_full {
                line.push_str("; this node is full");
            }
            println!("{line}");
        }
        // A machine of another account never lets this one read what it
        // holds for itself (`NOT_YOUR_ACCOUNT`, protocol 11): between accounts
        // the route is the owner's push. Said every round, the expected answer
        // buried the line that mattered (`tests/route.rs`, 2026-10-30).
        Err(itsanas_net::NetError::Refused(why)) if why == itsanas_net::NOT_YOUR_ACCOUNT => {}
        Err(_) if client.is_broken() => {}
        Err(error) => println!("{peer}: could not take on hosting ({error})"),
    }
}

/// Tell the coordinator where this machine is, and learn where the account's
/// When the account check last ran, unix seconds (once every six hours).
pub(super) static DELETED_CHECKED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// How long after a deletion is first heard of here what was kept goes. Whoever
/// steals a machine of an account signs one in its name; its owner has these
/// days to bring the files back from the hosts.
const DELETED_FOR: u64 = 7 * 24 * 3600;

/// When each deletion was first heard of, by this machine's clock and not by the
/// date it was signed with.
const DELETIONS: &str = "deletions-heard";

/// Whether what is kept for `owner`, whose deletion was just heard, may go.
fn deletion_is_old(home: &std::path::Path, owner: &str, now: u64) -> std::io::Result<bool> {
    let path = home.join(DELETIONS);
    let read = std::fs::read(&path).unwrap_or_default();
    let mut heard: BTreeMap<String, u64> = serde_json::from_slice(&read).unwrap_or_default();
    // A clock that was ahead counts from now.
    if let Some(at) = heard.get(owner).filter(|at| **at <= now) {
        return Ok(now - at >= DELETED_FOR);
    }
    heard.insert(owner.to_owned(), now);
    itsanas_store::whole::replace_quick(home, DELETIONS, &serde_json::to_vec(&heard)?)?;
    Ok(false)
}

/// Ask the coordinator which accounts this host keeps something for were
/// deleted, and free what it keeps for them [`DELETED_FOR`] later. Asked at
/// the rounds rather than told once, so a host offline on the day still frees
/// it. If this machine's own account was deleted, it records its departure
/// and stops, as `leave` does: its keys can no longer register anywhere.
pub(super) fn forget_deleted(node: &Node, shutdown: &AtomicBool) {
    let now = itsanas_discover::now_unix();
    if now.saturating_sub(DELETED_CHECKED.load(Ordering::Relaxed)) < 6 * 3600 {
        return;
    }
    DELETED_CHECKED.store(now, Ordering::Relaxed);
    let mut owners = node.vault.owners().unwrap_or_default();
    for owner in local(node).spares.owners() {
        if !owners.contains(&owner) {
            owners.push(owner);
        }
    }
    let me = node.store.owner();
    if !owners.contains(&me) {
        owners.push(me);
    }
    let Ok(deleted) = coordinator::deleted_among(node, &owners) else {
        return;
    };
    for owner in deleted {
        if owner == me {
            println!(
                "this account was deleted at its coordinator; this machine leaves and stops. \
                 Remove its data with install/clean (--purge-account). If you did not ask for \
                 it, remove nothing: your files are where they were on this machine, and the \
                 machines of others let go of theirs in seven days."
            );
            if let Err(error) = crate::record_departure(&node.home, now) {
                eprintln!("itsanas: could not record the departure: {error}");
            }
            shutdown.store(true, Ordering::SeqCst);
            continue;
        }
        match deletion_is_old(&node.home, &owner.to_hex(), now) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(error) => {
                eprintln!("itsanas: a deletion heard of could not be written: {error}");
                continue;
            }
        }
        local(node).spares.forget(owner);
        match node.vault.forget_owner(owner) {
            Ok((chunks, segments)) => println!(
                "an account this machine kept data for was deleted: freed {chunks} chunk(s) \
                 and {segments} log segment(s)"
            ),
            Err(error) => eprintln!("itsanas: could not free a deleted account's data: {error}"),
        }
    }
}

/// Write to the vault once a round, and keep in `unwritable` why it failed.
///
/// Free space is not the only way to break the pledge: a disk remounted
/// read-only after errors, a permission changed, a quota reached, all keep
/// their room and refuse every chunk pushed to them. Only a write finds it,
/// so it is made here, once a round, and never from `status --brief`, which
/// the trays poll. Said in the log when it starts and when it ends, not every
/// round. A node away from its vault, or pledging nothing, promised nobody.
pub(super) fn probe_vault(node: &Node, unwritable: &mut Option<String>) {
    match crate::vault_refuses(node) {
        Some(error) => {
            if unwritable.is_none() {
                eprintln!(
                    "itsanas: the vault at {} cannot be written ({error}); it keeps no \
                     promise to the others until it can",
                    node.vault_dir().display()
                );
            }
            *unwritable = Some(error);
        }
        None => {
            if unwritable.take().is_some() {
                println!(
                    "the vault at {} takes writes again",
                    node.vault_dir().display()
                );
            }
        }
    }
}

/// Check a slice of the vault's index and of this node's own chunks against
/// the disk, sized so each completes a pass within `REFRESH_AFTER`.
///
/// Since §8 4c a peer whose summary agrees with this node's is re-stamped
/// without being asked, so a summary has to stop counting a blob the disk has
/// lost, or this node keeps counting as a copy it cannot serve. Never fails
/// the round: a check that cannot run is said, and the next round tries again.
pub(super) fn check_disks(
    node: &Node,
    interval: Duration,
    own_cursor: &mut Option<itsanas_crypto::ChunkId>,
) {
    let every = interval.as_secs();
    // In batches: one call holds at most `MAX_CHECK_BATCH` keys, however large
    // the slice this round owes.
    let vault_pass = node.vault.chunk_rows().and_then(|rows| {
        let mut owed = itsanas_store::holders::rows_per_round(rows, every);
        let mut total = itsanas_store::DiskCheck::default();
        while owed > 0 {
            let check = node.vault.check_disk(owed)?;
            total.checked += check.checked;
            total.removed += check.removed;
            if check.checked == 0 {
                break;
            }
            owed = owed.saturating_sub(check.checked);
        }
        Ok(total)
    });
    match vault_pass {
        Ok(check) if check.removed > 0 => println!(
            "vault: {} chunk(s) held for others were no longer on this disk; their owners \
             will send them again",
            check.removed
        ),
        Ok(_) => {}
        Err(error) => eprintln!("itsanas: could not check the vault against the disk: {error}"),
    }
    let own_pass = node.store.live_chunk_count().and_then(|rows| {
        let mut owed = itsanas_store::holders::rows_per_round(rows, every);
        let mut missing = 0usize;
        while owed > 0 {
            let batch = owed.min(itsanas_store::MAX_CHECK_BATCH);
            let (lost, next) = node.store.check_disk(own_cursor.as_ref(), batch)?;
            missing += lost;
            *own_cursor = next;
            owed -= batch;
            if own_cursor.is_none() {
                break;
            }
        }
        Ok((missing, ()))
    });
    match own_pass {
        Ok((missing, ())) => {
            if missing > 0 {
                println!(
                    "{missing} chunk(s) of this account are no longer on this disk; \
                     repair will fetch them from their holders"
                );
            }
        }
        Err(error) => {
            eprintln!("itsanas: could not check this node's chunks against the disk: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE ATTACK: a stolen machine signs the end of its account, and in a few
    /// hours no host has any of its files. They have them a week more, by their
    /// own clocks, whatever they are told again meanwhile. Sabotage: let go at
    /// once; or start again at each time it is heard.
    #[test]
    fn red_team_a_deleted_account_has_a_week_to_take_its_files_back() {
        let home = tempfile::tempdir().expect("tempdir");
        let old = |who: &str, now: u64| deletion_is_old(home.path(), who, now).expect("written");
        let start = 1_000_000;
        for hours in (0..7 * 24).step_by(6) {
            assert!(!old("alice", start + hours * 3600), "gone after {hours} h");
        }
        assert!(old("alice", start + DELETED_FOR));
        assert!(!old("bob", start + DELETED_FOR), "of another");
        // Heard by a clock that was a year ahead.
        assert!(!old("carol", start + 365 * 86_400));
        assert!(!old("carol", start));
        assert!(old("carol", start + DELETED_FOR));
    }

    #[test]
    fn red_team_a_vault_that_drops_while_running_takes_no_chunk() {
        static ANSWERS_ONLY: AtomicBool = AtomicBool::new(false);
        let dir = tempfile::tempdir().expect("tempdir");
        let vault = dir.path().join("nas").join("vault");
        std::fs::create_dir_all(&vault).expect("vault");
        std::fs::write(vault.join(itsanas_node::node::VAULT_MARKER), "device").expect("marker");
        let room = room_at(vault.clone(), &ANSWERS_ONLY);
        assert_ne!(room(), Some(0), "a mounted vault with room offered none");
        // The NAS unmounts: an empty local mount point is left.
        std::fs::remove_file(vault.join(itsanas_node::node::VAULT_MARKER)).expect("unmount");
        assert_eq!(
            room(),
            Some(0),
            "chunks were still accepted into a vault whose disk dropped: they would land on \
             the system disk and vanish under the mount when it returns"
        );
    }

    /// THE ATTACK: copies nobody counts on come in over a phone's connection.
    /// Those there stay. Sabotage: look at the disk alone.
    #[test]
    fn red_team_no_spare_copy_comes_in_on_a_metered_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        assert_ne!(spare_intake(&node), 0);
        let room = spare_room(&node);
        local(&node).metered.store(true, Ordering::Relaxed);
        assert_eq!(spare_intake(&node), 0);
        assert_eq!(spare_room(&node) == 0, room == 0, "those there go");
    }

    /// What it is sent for another account waits until it is calm; what a
    /// machine of its own sends is its own files, and is taken: refused on a
    /// busy machine that cannot dial the sender, a file came minutes later or
    /// never (2026-12-26, the kit day of a loaded CI runner). Sabotages: do not
    /// look at the load; refuse one's own too.
    #[test]
    fn red_team_an_overloaded_machine_hosts_nothing_new_and_takes_its_own_files() {
        use itsanas_net::protocol::{Request, Response};
        static STRAINED: AtomicBool = AtomicBool::new(false);
        static CALM: AtomicBool = AtomicBool::new(false);
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let keys = |n: u8| {
            let secret = itsanas_crypto::MasterSecret::from_bytes([n; 32]);
            itsanas_crypto::UserKeys::derive(&secret)
        };
        let sibling = DeviceId::from_bytes([7; 32]);
        node.store.admit_member(&sibling, false).expect("member");
        let service = PeerService::new(&node.store, &node.vault, Pledge::gigabytes(1))
            .with_owners(&itsanas_net::Unscoped)
            .hosting_when_calm(&STRAINED, || CALM.load(Ordering::Relaxed));
        let takes = |owner: itsanas_crypto::UserId, n: u8| {
            let (address, sealed) = keys(9).seal_chunk(&[n; 100]).expect("seal");
            let request = Request::StoreChunk {
                owner,
                address,
                sealed,
            };
            let one = service.handle(&request, sibling).expect("answer");
            matches!(one, Response::Stored { .. })
        };
        let (ours, theirs) = (node.store.owner(), keys(9).user_id());
        assert!(takes(theirs, 1));
        STRAINED.store(true, Ordering::Relaxed);
        assert!(!takes(theirs, 2), "an overloaded machine still hosts");
        assert!(takes(ours, 3), "it refuses the files of its own account");
        CALM.store(true, Ordering::Relaxed);
        assert!(takes(theirs, 4), "calm since, it waits for the next round");
        CALM.store(false, Ordering::Relaxed);
        STRAINED.store(false, Ordering::Relaxed);
        assert!(takes(theirs, 5), "the room did not come back with calm");
    }
}
