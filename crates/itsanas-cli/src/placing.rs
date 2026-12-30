//! The daemon's side of placement: one frozen [`Placement`] per round, and
//! what `status` says about availability.
//!
//! The rules are `itsanas_placement`'s and the store-reading is
//! `itsanas_net::placement`'s. What is left for the shell is *when*: build at
//! the start of a round, run the round's census slice, hand the same `Arc` to
//! every push of the round and to the listener, and say the figures out loud.
//!
//! What this module refuses to do:
//!
//! - **Act in `everyone`.** No placement is built and the slot stays empty,
//!   so every push and every `WantHosted` takes the path it took before
//!   placement existed. Measurement (the rings) runs in both modes; acting on
//!   it is the opt-in.
//! - **Rebuild during a round.** One build per round, shared by every push and
//!   by the listener: two pushes of one round ranking a chunk two ways is how
//!   a chunk ends up on every host that answered.
//! - **Fail a round over placement.** A build or census that cannot read the
//!   store leaves the slot empty for that round, which is `everyone`: more
//!   copies than wanted, never fewer.
//! - **Print a figure it has not got.** A device with less than a week of
//!   history reads "not enough history yet", not a percentage of three hours.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    sync::{Arc, Mutex, PoisonError},
};

use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::{CensusReport, Placement, PlacementSlot};
use itsanas_node::config::PlacementMode;
use itsanas_placement::{CopiesWhere, HostTier, PerMille, Uptime, WINDOW_HOURS, lost_after};
use itsanas_store::{Store, copies::Copies, holders::rows_per_round};

/// The slot the listener reads and each round replaces. One per process, like
/// the claim book: a node runs one daemon.
pub fn slot() -> &'static PlacementSlot {
    static SLOT: PlacementSlot = PlacementSlot::new(None);
    &SLOT
}

/// The placement the current round pushes with, if `measured`.
pub fn current() -> Option<Arc<Placement>> {
    slot()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// What the last census slice found and how big it was meant to be, for the
/// snapshot the same process writes after the round.
static LAST_CENSUS: Mutex<Option<Census>> = Mutex::new(None);

/// One round's census slice, as `status` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Census {
    pub report: CensusReport,
    /// Live chunks when the slice was sized.
    pub live: u64,
}

/// The account's own devices as far as this node knows them: the ones the
/// address book lists and the ones whose claim names this account.
///
/// And the roster's members: the book forgets a key the coordinator has not
/// seen for a week and a claim ages out in hours, but a key plugged in once a
/// month is still one of ours, not a host of another household.
///
/// Both, because either alone misses machines: a laptop never published has
/// no book row, and a machine that never dialled here presented no claim. An
/// own device left out would be ranked as a host of the same account, which
/// costs a copy elsewhere; it is never counted for durability twice, because
/// its claim already says whose it is.
pub fn own_devices(
    listed: impl IntoIterator<Item = DeviceId>,
    accounts: &BTreeMap<DeviceId, UserId>,
    owner: UserId,
    members: impl IntoIterator<Item = DeviceId>,
) -> BTreeSet<DeviceId> {
    let mut own: BTreeSet<DeviceId> = listed.into_iter().collect();
    own.extend(members);
    own.extend(
        accounts
            .iter()
            .filter(|(_, account)| **account == owner)
            .map(|(device, _)| *device),
    );
    own
}

/// What the account asks of the hosts of its copies, chosen on any of its
/// machines, a phone included; this machine's own configuration while the
/// account chose nothing.
pub fn copies_chosen(node: &itsanas_node::Node) -> Copies {
    let listed = itsanas_store::catalogue::reserved(&node.store, &node.vault);
    copies_among(node, &listed.unwrap_or_default())
}

/// [`copies_chosen`], from the account's reserved paths already read.
pub fn copies_among(node: &itsanas_node::Node, listed: &[String]) -> Copies {
    itsanas_store::copies::among(listed).unwrap_or(Copies {
        hosts: node.config.host_tier,
        place: node.config.copies_where,
    })
}

/// What a member asks of the hosts of its copies, and where the coordinator's
/// word on them comes from: asked only when something other than the default
/// was chosen, which reads none of it.
pub struct HostChoice<'a> {
    /// How available they must be ([`itsanas_placement::HostTier`]).
    pub tier: HostTier,
    /// Where they must be.
    pub copies_where: CopiesWhere,
    /// The band of time zones this machine is in.
    pub band: Option<itsanas_placement::Band>,
    /// What the coordinator says of the hosts given, once per round
    /// (`itsanas_node::coordinator::measured`); empty when it cannot say.
    pub reported: &'a dyn Fn(&[DeviceId]) -> itsanas_placement::Reported,
    /// The privileged hosts of a machine in application mode, tried first;
    /// empty otherwise.
    pub preferred: BTreeSet<DeviceId>,
    /// Those whose room the account pays for, and how many of them each chunk
    /// is to be at.
    pub paid: (BTreeSet<DeviceId>, usize),
}

impl HostChoice<'_> {
    /// Whether the member chose anything: choosing hosts is what only
    /// measured placement does.
    fn chosen(&self) -> bool {
        self.tier != HostTier::Cheapest || self.copies_where != CopiesWhere::Anywhere
    }
}

impl std::fmt::Debug for HostChoice<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostChoice")
            .field("tier", &self.tier)
            .field("copies_where", &self.copies_where)
            .finish_non_exhaustive()
    }
}

/// Start a round: in `measured`, freeze the placement, run the census slice
/// and swap it into the slot; in `everyone`, empty the slot.
///
/// `interval_secs` sizes the slice so a whole pass over the live chunks fits
/// in `REFRESH_AFTER` ([`rows_per_round`]). Returns what was put in the slot.
pub fn begin_round(
    mode: PlacementMode,
    hosts: &HostChoice<'_>,
    store: &Store,
    own: BTreeSet<DeviceId>,
    accounts: &BTreeMap<DeviceId, UserId>,
    now: u64,
    interval_secs: u64,
) -> Option<Arc<Placement>> {
    // Before anything else of the round, so the triggers of this round's
    // pushes already see the mode: armed in `measured`, emptied and disarmed
    // in `everyone`, where nothing would ever work the queue off.
    // A level or a place for the hosts means choosing them: only measured
    // placement does, so any choice but the default places by measure.
    let apart = itsanas_store::countries::Fence::read(store.root())
        .rule
        .apart;
    let mode = if hosts.chosen() || apart {
        PlacementMode::Measured
    } else {
        mode
    };
    if let Err(error) = store.set_placement_measured(mode == PlacementMode::Measured) {
        eprintln!("itsanas: the placement queue could not be switched ({error})");
    }
    if let Err(error) = store.note_owners(accounts) {
        eprintln!("itsanas: whose machines the hosts are was not written ({error})");
    }
    let placement = match mode {
        PlacementMode::Everyone => None,
        PlacementMode::Measured => match Placement::build(store, own, accounts, now) {
            Ok(placement) => {
                let mut placement = placement
                    .with_tier(hosts.tier)
                    .with_place(hosts.copies_where, hosts.band)
                    .with_preferred(hosts.preferred.clone())
                    .with_paid(hosts.paid.0.clone(), hosts.paid.1);
                if hosts.chosen() {
                    let reported = (hosts.reported)(&placement.hosts());
                    placement = placement.with_reported(reported);
                }
                census(store, &placement, interval_secs);
                Some(Arc::new(placement))
            }
            Err(error) => {
                eprintln!("itsanas: placement could not be built this round ({error})");
                None
            }
        },
    };
    placement.clone_into(&mut slot().write().unwrap_or_else(PoisonError::into_inner));
    placement
}

/// Run this round's census slice and keep what it found for `status`.
fn census(store: &Store, placement: &Placement, interval_secs: u64) {
    let live = match store.live_chunk_count() {
        Ok(live) => live,
        Err(error) => {
            eprintln!("itsanas: the census could not count live chunks ({error})");
            return;
        }
    };
    match placement.census(store, rows_per_round(live, interval_secs)) {
        Ok(report) => {
            *LAST_CENSUS.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(Census { report, live });
        }
        Err(error) => eprintln!("itsanas: the census did not run this round ({error})"),
    }
}

/// The last census slice this process ran, if any.
pub fn last_census() -> Option<Census> {
    *LAST_CENSUS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A dial to `expect` failed: an hour this node tried and did not reach it,
/// which is what its ring is made of (seen over *tried*).
///
/// Only a pinned device: an address that answered nobody names nobody. The
/// store notes only a device it already knows, so a dial to a stranger's
/// address writes nothing, and a failed write costs one hour of one ring,
/// never the round.
pub fn unreached(store: &Store, expect: Option<DeviceId>) {
    if let Some(device) = expect {
        let _ = store.note_unreached_at(&device, itsanas_discover::now_unix());
    }
}

/// [`render`] from the store, at the wall clock.
///
/// # Errors
///
/// If the store cannot be read.
pub fn report(mode: PlacementMode, store: &Store) -> itsanas_store::Result<String> {
    Ok(render(
        mode,
        &store.uptimes()?,
        store.short_count()?,
        last_census(),
        itsanas_discover::now_unix(),
    ))
}

/// `7 d 14 h`, or `31 h` under a day: how long a person reads an absence as.
fn describe_hours(hours: u64) -> String {
    if hours < 24 {
        format!("{hours} h")
    } else {
        format!("{} d {} h", hours / 24, hours % 24)
    }
}

/// How much of the time a machine answered, per mille, and over how many days
/// it was watched; `None` for one watched too little to say.
#[must_use]
pub fn kept_on(uptime: &Uptime, now: u64) -> Option<(PerMille, u64)> {
    let hour = now / 3600;
    let per_mille = uptime.availability(hour, lost_after(Some(uptime)) / 3600)?;
    let observed = hour
        .saturating_sub(uptime.first_hour())
        .saturating_add(1)
        .min(WINDOW_HOURS);
    Some((per_mille, observed / 24))
}

/// One device's availability as this node measured it, at `now` (unix secs).
///
/// "up 83 % (19 days observed), longest absence 31 h, presumed lost after
/// 7 d 0 h". The percentage is floored, like every figure placement uses: a
/// host never reads as more available than it was.
#[must_use]
pub fn describe_uptime(uptime: &Uptime, now: u64) -> String {
    let lost = lost_after(Some(uptime));
    let Some((per_mille, days)) = kept_on(uptime, now) else {
        return "not enough history yet".to_owned();
    };
    format!(
        "up {} % ({} days observed), longest absence {}, presumed lost after {}",
        per_mille / 10,
        days,
        // In hours, as the spec's line reads: an absence is felt by the
        // hour, a window is planned by the day.
        format_args!("{} h", uptime.longest_gap_hours()),
        describe_hours(lost / 3600)
    )
}

/// The `availability` section of `status`: one line per device this node
/// keeps a ring for, then, in `measured`, the short queue and the census.
#[must_use]
pub fn render(
    mode: PlacementMode,
    rings: &[(DeviceId, Uptime)],
    short: u64,
    census: Option<Census>,
    now: u64,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "availability, as this machine measured it");
    if rings.is_empty() {
        let _ = writeln!(out, "  no device measured yet");
    }
    for (device, uptime) in rings {
        let _ = writeln!(out, "  {device}  {}", describe_uptime(uptime, now));
    }
    let _ = writeln!(out, "  placement       {}", mode.name());
    if mode == PlacementMode::Measured {
        // Below goal is a placement still to do, not a missing copy: the
        // word "short" read as a loss.
        let _ = writeln!(
            out,
            "  below goal      {short} chunks below their goal of copies (not a loss: see copies)"
        );
        match census {
            Some(Census { report, live }) => {
                let _ = writeln!(
                    out,
                    "  census          {} of {live} live chunks examined last round \
                     ({} short, {} settled)",
                    report.examined, report.short, report.settled
                );
                if report.unreachable > 0 {
                    // Loud on purpose: a wrong belief that files are reachable
                    // is worse than knowing they may not be (ECONOMICS §2).
                    let _ = writeln!(
                        out,
                        "  warning         {} of them cannot be made 99 % reachable with the \
                         machines this network has: those files may be unreadable while \
                         the other machines are off. They are still stored; a machine \
                         that stays on would fix it.",
                        report.unreachable
                    );
                }
            }
            None => {
                let _ = writeln!(out, "  census          not run by this process yet");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, SecretBytes};

    use super::*;

    const HOUR: u64 = 3600;
    /// An hour index far from zero, so nothing passes by underflowing.
    const START: u64 = 500_000;

    fn device(seed: u8) -> DeviceId {
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id()
    }

    /// A ring tried every hour for `hours`, seen except during `gap` (a range
    /// of offsets from the start).
    fn ring(hours: u64, gap: std::ops::Range<u64>) -> Uptime {
        let mut uptime = Uptime::new(START);
        for offset in 0..hours {
            uptime.note(START + offset, !gap.contains(&offset));
        }
        uptime
    }

    #[test]
    fn a_device_with_weeks_of_history_reads_its_share_its_gap_and_its_window() {
        // 20 days, absent for 31 hours once: 449 of 480 hours seen is 93.5 %,
        // floored to 93; the window is 2 × 31 h, under the 7-day floor.
        let uptime = ring(480, 100..131);
        let now = (START + 479) * HOUR;

        assert_eq!(
            describe_uptime(&uptime, now),
            "up 93 % (20 days observed), longest absence 31 h, presumed lost after 7 d 0 h"
        );
    }

    #[test]
    fn red_team_a_device_seen_for_three_hours_gets_no_percentage() {
        // Three good hours are not a 100 % host. A figure this early is what
        // a stranger would use to buy itself a rank.
        let uptime = ring(3, 0..0);

        assert_eq!(
            describe_uptime(&uptime, (START + 2) * HOUR),
            "not enough history yet"
        );
    }

    #[test]
    fn a_long_gap_widens_the_window_up_to_thirteen_days() {
        // Gone for five days once: the window is clamped to 13 days, not 10
        // days of a 2 × gap that would read longer than the ceiling allows.
        let uptime = ring(27 * 24, 48..(48 + 7 * 24));
        let text = describe_uptime(&uptime, (START + 27 * 24 - 1) * HOUR);

        assert!(text.contains("longest absence 168 h"), "{text}");
        assert!(text.contains("presumed lost after 13 d 0 h"), "{text}");
    }

    #[test]
    fn everyone_shows_the_measurement_and_no_queue() {
        // Measurement is always on, so a member can read it before choosing
        // `measured`; the queue means nothing until then.
        let text = render(
            PlacementMode::Everyone,
            &[(device(1), ring(3, 0..0))],
            7,
            None,
            (START + 2) * HOUR,
        );

        assert!(text.contains("not enough history yet"), "{text}");
        assert!(text.contains("placement       everyone"), "{text}");
        assert!(!text.contains("below goal"), "{text}");
    }

    #[test]
    fn measured_shows_the_short_queue_and_the_census_slice() {
        let census = Census {
            report: CensusReport {
                examined: 12,
                short: 3,
                settled: 9,
                unreachable: 0,
            },
            live: 4000,
        };
        let text = render(PlacementMode::Measured, &[], 5, Some(census), START * HOUR);

        assert!(
            text.contains(
                "below goal      5 chunks below their goal of copies (not a loss: see copies)"
            ),
            "{text}"
        );
        assert!(
            text.contains("12 of 4000 live chunks examined last round (3 short, 9 settled)"),
            "{text}"
        );
        assert!(text.contains("no device measured yet"), "{text}");
        assert!(
            !text.contains("warning"),
            "no warning when nothing is stuck: {text}"
        );
    }

    #[test]
    fn red_team_a_network_that_cannot_reach_99_percent_says_so() {
        // §8 7d: silence is the failure. Chunks that no host left can make
        // 99 % reachable are named as a warning, not folded into "short".
        let census = Census {
            report: CensusReport {
                examined: 12,
                short: 3,
                settled: 9,
                unreachable: 2,
            },
            live: 4000,
        };
        let text = render(PlacementMode::Measured, &[], 3, Some(census), START * HOUR);
        assert!(
            text.contains("warning         2 of them cannot be made 99 % reachable"),
            "{text}"
        );
        assert!(
            text.contains("may be unreadable while the other machines are off"),
            "{text}"
        );
        let everyone = render(PlacementMode::Everyone, &[], 3, Some(census), START * HOUR);
        assert!(!everyone.contains("warning"), "{everyone}");
    }

    #[test]
    fn red_team_an_own_device_known_only_by_its_claim_is_still_own() {
        // A laptop never published has no book row; its claim is the only
        // word that it is ours. Ranked as a host, it would take a copy meant
        // for another household.
        let (me, them) = (
            itsanas_crypto::UserKeys::derive(&itsanas_crypto::MasterSecret::from_bytes([1; 32]))
                .user_id(),
            itsanas_crypto::UserKeys::derive(&itsanas_crypto::MasterSecret::from_bytes([2; 32]))
                .user_id(),
        );
        let accounts = BTreeMap::from([(device(2), me), (device(3), them)]);

        let own = own_devices([device(1)], &accounts, me, []);

        assert_eq!(own, BTreeSet::from([device(1), device(2)]));
    }

    /// A key the coordinator forgot and whose claim aged out is still one of
    /// the account's, not a host of another household. Sabotage: drop the
    /// roster from `own_devices`.
    #[test]
    fn a_member_the_book_forgot_is_still_own() {
        let me =
            itsanas_crypto::UserKeys::derive(&itsanas_crypto::MasterSecret::from_bytes([1; 32]))
                .user_id();
        let own = own_devices([], &BTreeMap::new(), me, [device(4)]);
        assert!(
            own.contains(&device(4)),
            "a key plugged in once a month is ranked as another household's host"
        );
    }

    fn store() -> (tempfile::TempDir, Store) {
        use itsanas_crypto::{MasterSecret, UserKeys};
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([7; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([8; 32])),
            // Small chunks, so one file is several and the census has a page.
            itsanas_store::ChunkerConfig::new(1024, 4096, 16 * 1024).expect("chunker"),
        )
        .expect("store");
        (dir, store)
    }

    // The only test that touches the process-wide slot, so parallel tests
    // cannot race on it.
    #[test]
    fn measured_fills_the_slot_and_runs_the_census_and_everyone_empties_it() {
        let (_dir, store) = store();
        store
            .write_file("a.bin", &crate::testing::noise(64 * 1024))
            .expect("write");
        let now = 1_800_000_000;
        // A census slice of every chunk: an interval as long as a pass.
        let interval = itsanas_store::holders::REFRESH_AFTER;

        let asked = std::cell::Cell::new(0u32);
        let reported = |_: &[DeviceId]| {
            asked.set(asked.get() + 1);
            itsanas_placement::Reported::default()
        };
        let choice = |tier, copies_where| HostChoice {
            tier,
            copies_where,
            band: None,
            reported: &reported,
            preferred: BTreeSet::new(),
            paid: (BTreeSet::new(), 0),
        };
        let cheapest = choice(HostTier::Cheapest, CopiesWhere::Anywhere);
        let placed = begin_round(
            PlacementMode::Measured,
            &cheapest,
            &store,
            BTreeSet::new(),
            &BTreeMap::new(),
            now,
            interval,
        )
        .expect("measured builds a placement");
        let shared = current().expect("and puts it in the slot");
        assert!(Arc::ptr_eq(&placed, &shared), "one placement per round");
        let census = last_census().expect("the census ran");
        assert!(census.report.examined > 1, "{census:?}");
        assert_eq!(census.report.examined, census.report.short);
        assert!(store.short_count().expect("count") > 1);

        let none = begin_round(
            PlacementMode::Everyone,
            &cheapest,
            &store,
            BTreeSet::new(),
            &BTreeMap::new(),
            now,
            interval,
        );
        assert!(none.is_none());
        assert!(current().is_none(), "everyone answers as before placement");

        // A level for the hosts chooses them, which only measured placement
        // does: `everyone` with a level places by measure.
        assert_eq!(asked.get(), 0, "the cheapest level asked the coordinator");
        for (times, picky) in [
            (1, choice(HostTier::AtLeast(990), CopiesWhere::Anywhere)),
            (2, choice(HostTier::Cheapest, CopiesWhere::Bands(2))),
        ] {
            let chosen = begin_round(
                PlacementMode::Everyone,
                &picky,
                &store,
                BTreeSet::new(),
                &BTreeMap::new(),
                3600,
                interval,
            );
            assert!(chosen.is_some(), "{picky:?} was ignored under `everyone`");
            // And a choice asks what the coordinator knows, once a round.
            assert_eq!(asked.get(), times, "the coordinator was not asked");
        }
    }

    #[test]
    fn red_team_a_failed_dial_counts_against_a_known_device_and_writes_nothing_for_a_stranger() {
        let (_dir, store) = store();
        let (known, stranger) = (device(0x21), device(0x22));
        // Two hours ago, so the failed dial now lands in a later hour.
        let earlier = itsanas_discover::now_unix() - 2 * HOUR;
        store.note_seen_at(&known, earlier).expect("seen");

        unreached(&store, Some(known));
        unreached(&store, Some(stranger));
        unreached(&store, None);

        let ring = store.uptime(&known).expect("read").expect("a ring");
        assert_eq!(ring.attempted_hours(), 2, "the failed hour was tried");
        assert_eq!(ring.seen_hours(), 1);
        assert!(store.uptime(&stranger).expect("read").is_none());
    }

    /// A phone sends its files to the account's other machines, and they
    /// place the copies: the choice made on it is the one they place by, over
    /// their own configuration. Sabotage: read the configuration alone.
    #[test]
    fn a_choice_made_on_a_phone_is_the_one_a_computer_places_by() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (pi, phrase) =
                crate::testing::phone(&dir.path().join("pi"), coordinator, "camille", None);
            let (phone, _) = crate::testing::phone(
                &dir.path().join("phone"),
                coordinator,
                "camille",
                Some(&phrase),
            );
            assert_eq!(copies_chosen(&pi), Copies::default());
            let asked = Copies {
                hosts: HostTier::AtLeast(990),
                place: CopiesWhere::Bands(2),
            };
            itsanas_store::copies::set(&phone.store, &phone.vault, asked).expect("chosen");
            let pi_device = pi.store.device_id();
            let totals = crate::testing::serving(&pi, |at| {
                crate::rounds::run_round(
                    &phone,
                    &[(at.to_string(), Some(pi_device))],
                    itsanas_net::session::Scope::Everything,
                )
            });
            assert_eq!(totals.reached, 1, "{totals:?}");
            assert_eq!(
                copies_chosen(&pi),
                asked,
                "the computer places by its own configuration, whatever the phone chose"
            );
        });
    }
}
