//! Where this account's chunks should go, frozen for one round.
//!
//! The pure rules live in [`itsanas_placement`]: what a chunk needs
//! ([`assess`]), who should hold the next copy ([`want`]), which copy a full
//! host may drop ([`release_holder`]). This module feeds them from the store:
//! who the hosts are, what each one has proven, and which records still count
//! as copies. A push then asks it one question per chunk.
//!
//! What this module refuses to do:
//!
//! - **Read the coordinator to judge a chunk.** Availability is what this
//!   device measured from its own sessions, on its own clock
//!   ([`Store::uptimes`]). A coordinator that reported every host as always on
//!   would otherwise decide when a chunk is safe. What it reports
//!   ([`Placement::with_reported`]) orders the candidates of a member who
//!   asked for a level or a place, and may ask for one copy more.
//! - **Change during a round.** [`Placement::build`] reads the store once. A
//!   host that fills up mid-round is still ranked until the next build; the
//!   push that hit the refusal stops offering, and the next round places
//!   elsewhere. Rebuilding per chunk would let two pushes of one round rank
//!   one chunk two ways.
//! - **Place on own devices.** They get everything, as before placement
//!   existed; they are left out of the roster and count only as one unit of
//!   availability, never for durability.
//! - **Group by an address it did not see.** A host's network is the one
//!   this node's own socket reached it at or was reached from, over a
//!   direct session, within [`LIVE_FOR`]. Dialled addresses may come from
//!   the coordinator, but a session that completed on one is this node's
//!   observation that the device answers there, not the coordinator's
//!   word; a relayed session records nothing.
//! - **Believe an unknown device.** A holder not in the roster is
//!   [`Account::Unknown`] and unproven: it counts towards the cap and for
//!   nothing else.
//! - **Walk without end.** [`Placement::census`] takes the page size it is
//!   given; everything per chunk is one holder range.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use itsanas_crypto::{ChunkId, DeviceId, UserId};
use itsanas_placement::{
    Account, Band, CopiesWhere, Country, GOAL, Goal, Holding, Host, Reported, Roster, Uptime,
    Verdict, Want, assess, lost_after, release_holder, want,
};
use itsanas_store::{
    Store,
    countries::Fence,
    holders::{LIVE_FOR, REFRESH_AFTER},
};

use crate::{
    error::{NetError, Result},
    session::FULL_RETRY,
};

/// How long a chunk may lack durability before any eligible host is offered
/// it, ranked or not.
///
/// The ranked hosts get the first day: a host that is asleep tonight is
/// usually back tomorrow, and sending its share elsewhere meanwhile is how a
/// chunk ends up on every host that answered. Past a day the chunk is closer
/// to a loss than to a misplacement, and any eligible host is better than
/// none.
pub const SAFETY_GRACE: u64 = 24 * 60 * 60;

/// Where a round's [`Placement`] waits for the listener, which outlives
/// rounds: the daemon swaps a new one in each round, and an empty slot means
/// the service answers as it did before placement (`everyone`).
pub type PlacementSlot = std::sync::RwLock<Option<std::sync::Arc<Placement>>>;

/// Most chunks a session given no placement looks at before it sends
/// ([`Placement::of_the_moment`]); the next one goes on from there.
const CENSUS_AT_ONCE: usize = 20_000;

/// Most chunks whose roster ranking one round remembers.
///
/// Ranking a chunk hashes every host of the roster; a round evaluates the
/// same queued chunks for every host it pushes to and every `WantHosted`, so
/// without a memo a roster of a hundred hosts and a queue page of a thousand
/// chunks is millions of hashes a round. Bounded, because the queue is not:
/// past the bound a chunk is ranked afresh, which costs CPU, never memory.
pub const RANKING_MEMO: usize = 16_384;

/// One round's placement: the hosts, this account's own devices, and "now".
#[derive(Debug)]
pub struct Placement {
    roster: Roster,
    own: BTreeSet<DeviceId>,
    /// Rings of the own devices, for the one availability unit they make.
    own_rings: BTreeMap<DeviceId, Uptime>,
    /// Hosts that passed a storage audit within [`LIVE_FOR`]: release's
    /// strict evidence, which "passed once, ever" is not.
    passed_lately: BTreeSet<DeviceId>,
    /// This device plus the own devices seen within [`LIVE_FOR`]: how many
    /// may be releasing copies of one chunk at once.
    releasers: usize,
    this: DeviceId,
    owner: UserId,
    goal: Goal,
    /// The member's level for hosts' availability: the order candidates
    /// are tried in ([`itsanas_placement::HostTier`]).
    tier: itsanas_placement::HostTier,
    /// Where the member wants the copies.
    copies_where: CopiesWhere,
    /// The band this machine is in, for [`CopiesWhere::Near`].
    band: Option<Band>,
    /// What the coordinator says of the roster's hosts: its probes stand in
    /// for this node's own measure where that is too short.
    reported: Reported,
    /// The country of each host, for an account that wants no two copies in
    /// one ([`Fence::apart`]).
    apart: Option<BTreeMap<DeviceId, Country>>,
    /// Hosts that answer in application mode, for an account in it: tried
    /// first among those the level ranks alike (§8 00 (ii)).
    preferred: BTreeSet<DeviceId>,
    /// Hosts whose room is paid for, and how many of them each chunk goes to,
    /// whatever others hold for nothing.
    paid: (BTreeSet<DeviceId>, usize),
    now: u64,
    /// Roster order per chunk, for this round (see [`RANKING_MEMO`]).
    ranking: Mutex<HashMap<ChunkId, Vec<DeviceId>>>,
    /// Hosts that have had their measured `WantHosted` answer this round.
    pulled: Mutex<BTreeSet<DeviceId>>,
    /// How many chunk evaluations this round has run, for the tests that
    /// bound the work a session does.
    evaluations: AtomicU64,
}

/// How one chunk stands, and who should take it next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evaluation {
    pub verdict: Verdict,
    pub want: Want,
    /// Proven off-account holders. Zero means no copy anywhere this device
    /// can vouch for, which is when the first host reached takes it.
    pub remote: usize,
    /// Every device whose record still counts for this chunk, sorted.
    pub holders: Vec<DeviceId>,
    /// A host among [`Evaluation::want`] brings a band the member asked for,
    /// or room it pays for: the chunk may be safe without it, and waits for it
    /// all the same.
    pub band_missing: bool,
}

impl Evaluation {
    /// Nothing left to do for this chunk: safe, and where the member wants it
    /// as far as the hosts of this round allow.
    #[must_use]
    pub const fn settled(&self) -> bool {
        self.verdict.satisfied() && !self.band_missing
    }
}

/// What one census page found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CensusReport {
    pub examined: usize,
    /// Queued (or kept) as short of the goal.
    pub short: usize,
    /// Taken off the queue as satisfied.
    pub settled: usize,
    /// Short on availability with nothing left to try: every eligible host
    /// already counted, or the copy cap reached. What no further round can
    /// fix, and what the member is warned about (§8 7d, ECONOMICS §2).
    pub unreachable: usize,
}

impl Placement {
    /// Freeze the round's placement.
    ///
    /// Hosts are devices this node keeps a ring for and has seen within
    /// [`LIVE_FOR`], minus `own`, minus this device. Account from `accounts`
    /// (claims this node checked), else [`Account::Unknown`]. Eligible: not
    /// paused, not full under either refusal within [`FULL_RETRY`], not
    /// draining, in a country the account allows. Proven: passed an audit, not paused, not draining.
    ///
    /// A device seen before rings existed has none until its next contact
    /// writes one, and is left out until then: one round, not a gap.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn build(
        store: &Store,
        own: BTreeSet<DeviceId>,
        accounts: &BTreeMap<DeviceId, UserId>,
        now: u64,
    ) -> Result<Self> {
        let this = store.device_id();
        let mut hosts = Vec::new();
        let mut own_rings = BTreeMap::new();
        let mut passed_lately = BTreeSet::new();
        let mut releasers = 1usize;
        let live_since = now.saturating_sub(LIVE_FOR);
        let fence = Fence::read(store.root());
        for (device, uptime) in store.uptimes()? {
            if device == this {
                continue;
            }
            let recent = store
                .last_seen(&device)?
                .is_some_and(|seen| seen >= live_since);
            if own.contains(&device) {
                own_rings.insert(device, uptime);
                releasers += usize::from(recent);
                continue;
            }
            if !recent {
                continue;
            }
            if store
                .last_passed(&device)?
                .is_some_and(|passed| passed >= live_since)
            {
                passed_lately.insert(device);
            }
            let reliability = store.reliability(&device)?;
            let draining = store.is_draining(&device, now)?;
            let full = store
                .peer_full_since(&device)?
                .is_some_and(|since| since >= now.saturating_sub(FULL_RETRY));
            hosts.push(Host {
                device,
                account: accounts
                    .get(&device)
                    .map_or(Account::Unknown, |user| Account::Known(*user)),
                uptime: Some(uptime),
                eligible: reliability.worth_sending_to()
                    && !full
                    && !draining
                    && fence.admits(&device),
                // Lately: one that no longer answers the challenges says
                // nothing of what it holds.
                proven: passed_lately.contains(&device) && !reliability.paused && !draining,
                recent,
                // Only a network seen within `LIVE_FOR`: an old row may name
                // an address since handed to somebody else.
                network: store.network_since(&device, live_since)?,
            });
        }
        Ok(Self {
            roster: Roster::new(hosts, now / 3600),
            own,
            own_rings,
            passed_lately,
            releasers,
            this,
            owner: store.owner(),
            goal: GOAL,
            tier: itsanas_placement::HostTier::Cheapest,
            copies_where: CopiesWhere::Anywhere,
            band: None,
            reported: Reported::default(),
            apart: fence.apart(),
            preferred: BTreeSet::new(),
            paid: (BTreeSet::new(), 0),
            now,
            ranking: Mutex::new(HashMap::new()),
            pulled: Mutex::new(BTreeSet::new()),
            evaluations: AtomicU64::new(0),
        })
    }

    /// The placement of a session that was given none, for an account that
    /// wants its copies in as many countries: every chunk is looked at, since
    /// nothing has kept the queue of those short of a copy.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub(crate) fn of_the_moment(store: &Store, now: u64) -> Result<Self> {
        store.set_placement_measured(true)?;
        let own = store.members()?.into_iter().collect();
        let placement = Self::build(store, own, &BTreeMap::new(), now)?;
        let live = usize::try_from(store.live_chunk_count()?).unwrap_or(usize::MAX);
        placement.census(store, live.min(CENSUS_AT_ONCE))?;
        Ok(placement)
    }

    /// Whether a copy on `peer` would be a second one in its country, for an
    /// account that wants none.
    pub(crate) fn doubles(&self, peer: &DeviceId, holders: &[DeviceId]) -> bool {
        self.apart.as_ref().is_some_and(|countries| {
            countries.get(peer).is_none_or(|country| {
                holders
                    .iter()
                    .any(|held| held != peer && countries.get(held) == Some(country))
            })
        })
    }

    /// Of `ranked`, one host for each country no copy is in, the first of it;
    /// one of another account than those of `holdings`, when there is one.
    fn keep_apart(&self, holdings: &[Holding<'_>], ranked: &mut Vec<Holding<'_>>) {
        let Some(countries) = &self.apart else {
            return;
        };
        let held: Vec<DeviceId> = holdings.iter().map(|held| held.device).collect();
        let mut taken: BTreeSet<Country> = BTreeSet::new();
        let mut kept: Vec<Holding<'_>> = Vec::new();
        for new_account in [true, false] {
            for host in ranked.iter() {
                let Some(country) = countries.get(&host.device) else {
                    continue;
                };
                let known = holdings
                    .iter()
                    .chain(&kept)
                    .any(|other| !other.own && other.account == host.account);
                if (new_account && known) || self.doubles(&host.device, &held) {
                    continue;
                }
                if taken.insert(*country) {
                    kept.push(*host);
                }
            }
        }
        *ranked = kept;
    }

    /// The same placement, trying hosts in `tier`'s order.
    #[must_use]
    pub const fn with_tier(mut self, tier: itsanas_placement::HostTier) -> Self {
        self.tier = tier;
        self
    }

    /// The same placement, with the copies where the member wants them;
    /// `band` is the one this machine is in.
    #[must_use]
    pub const fn with_place(mut self, copies_where: CopiesWhere, band: Option<Band>) -> Self {
        self.copies_where = copies_where;
        self.band = band;
        self
    }

    /// The same placement, with what the coordinator says of its hosts.
    #[must_use]
    pub fn with_reported(mut self, reported: Reported) -> Self {
        self.reported = reported;
        self
    }

    /// The same placement, trying `preferred` first: the privileged hosts of
    /// an account in application mode.
    #[must_use]
    pub fn with_preferred(mut self, preferred: BTreeSet<DeviceId>) -> Self {
        self.preferred = preferred;
        self
    }

    /// The same placement, with the hosts whose room this account pays for, and
    /// in how many of them it pays for each chunk to be.
    #[must_use]
    pub fn with_paid(mut self, paid: BTreeSet<DeviceId>, copies: usize) -> Self {
        self.paid = (paid, copies);
        self
    }

    /// Whether the copy of `host` is one of those that room is paid for, and
    /// there are no more of them than wanted.
    fn is_paid_for(&self, host: &DeviceId, holdings: &[Holding<'_>]) -> bool {
        self.paid.0.contains(host) && self.paid_among(holdings) <= self.paid.1
    }

    /// How many of `holdings` are paid for.
    fn paid_among(&self, holdings: &[Holding<'_>]) -> usize {
        let paid = |held: &&Holding<'_>| self.paid.0.contains(&held.device);
        holdings.iter().filter(paid).count()
    }

    /// The roster's hosts, in device order: whose measure to ask about.
    #[must_use]
    pub fn hosts(&self) -> Vec<DeviceId> {
        self.roster.devices().collect()
    }

    /// Whether `peer` is a host of this round's roster.
    #[must_use]
    pub fn is_placed(&self, peer: &DeviceId) -> bool {
        self.roster.get(peer).is_some()
    }

    /// Whether `peer` is one of this account's own devices (or this one).
    #[must_use]
    pub fn is_own(&self, peer: &DeviceId) -> bool {
        *peer == self.this || self.own.contains(peer)
    }

    /// Whether `peer` may be offered new chunks this round.
    #[must_use]
    pub fn is_eligible(&self, peer: &DeviceId) -> bool {
        self.roster.get(peer).is_some_and(|host| host.eligible)
    }

    /// The round's clock.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.now
    }

    /// How many chunk evaluations this round has run so far.
    #[must_use]
    pub fn evaluations(&self) -> u64 {
        self.evaluations.load(Ordering::Relaxed)
    }

    /// Whether `peer` may have a measured `WantHosted` answer now: a host of
    /// the roster, once per round. Each answer evaluates a page of the queue,
    /// and a host that asked on every connection would make this node do
    /// that work as often as it liked; a stranger has no share to ask for.
    pub(crate) fn take_pull(&self, peer: &DeviceId) -> bool {
        self.is_placed(peer)
            && self
                .pulled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(*peer)
    }

    /// Whether a short chunk, queued since `since` and standing as
    /// `evaluation`, is offered to `peer`: the one rule a push and a pull
    /// (`WantHosted`) share, so a host gets the same share whichever side
    /// opened the session.
    ///
    /// Never to a holder already counted. To an ineligible host of the
    /// roster, nothing. Otherwise when `peer` is wanted, when no proven copy
    /// exists anywhere (the first host reached takes it), or when durability
    /// has been missing past [`SAFETY_GRACE`] -- durability only: a chunk
    /// short of availability is no better off on the next eligible host than
    /// on the ranked one, and one at the cap would go everywhere.
    #[must_use]
    pub(crate) fn offers(&self, peer: &DeviceId, evaluation: &Evaluation, since: u64) -> bool {
        if evaluation.holders.binary_search(peer).is_ok() {
            return false;
        }
        if self.is_placed(peer) && !self.is_eligible(peer) {
            return false;
        }
        if !self.paid.0.contains(peer) && self.doubles(peer, &evaluation.holders) {
            return false;
        }
        let wants = evaluation.want.hosts.contains(peer);
        let first = evaluation.remote == 0;
        let safety = !evaluation.verdict.durable
            && self.now.saturating_sub(since) > SAFETY_GRACE
            && self.is_eligible(peer);
        wants || first || safety
    }

    /// How `chunk` stands, from its holder records.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn evaluate(&self, store: &Store, chunk: &ChunkId) -> Result<Evaluation> {
        Ok(self.evaluate_stamps(chunk, &store.holders_with_stamps(chunk)?))
    }

    /// Examine the next `rows` chunks of the rolling census and queue or
    /// settle each, so a chunk that lost a holder this device never heard
    /// about is still found within one pass.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written, or there is no entropy for a
    /// starting point.
    pub fn census(&self, store: &Store, rows: usize) -> Result<CensusReport> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|error| NetError::Refused(format!("no entropy for a census: {error}")))?;
        let page = store.census_next(rows, &ChunkId::from_bytes(bytes))?;
        let mut short = Vec::new();
        let mut settled = Vec::new();
        let mut unreachable = 0;
        for (chunk, stamps) in &page {
            let evaluation = self.evaluate_stamps(chunk, stamps);
            if evaluation.settled() {
                settled.push(*chunk);
            } else {
                // Durability is a matter of time (a host comes back, the
                // safety net widens); availability with every host already
                // counted is the network's ceiling.
                unreachable +=
                    usize::from(!evaluation.verdict.available && !evaluation.want.satisfied);
                short.push(*chunk);
            }
        }
        store.enqueue_short(&short, self.now)?;
        store.settle_short(&settled)?;
        Ok(CensusReport {
            examined: page.len(),
            short: short.len(),
            settled: settled.len(),
            unreachable,
        })
    }

    /// The holder §E would release for `chunk`, judged on strict evidence
    /// only: proven and seen within [`LIVE_FOR`], a record newer than
    /// [`REFRESH_AFTER`], and no window stretched by a host's history. The
    /// soft evidence that is right for "is it still there" is wrong for "may
    /// a copy go": a copy released on a guess is a copy gone.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn release_choice(&self, store: &Store, chunk: &ChunkId) -> Result<Option<DeviceId>> {
        let fresh = self.now.saturating_sub(REFRESH_AFTER);
        let stamps = store.holders_with_stamps(chunk)?;
        // An audit passed within LIVE_FOR, not `passed > 0`: one pass a year
        // ago latches that for ever, and a hosted self-claim stamps a record
        // fresh without proving anything (red team, HIGH 2).
        let strict: Vec<Holding<'_>> = stamps
            .iter()
            .filter(|(_, stamp)| *stamp >= fresh)
            .filter_map(|(device, _)| self.holding(device))
            .filter(|holding| {
                holding.own
                    || (holding.proven
                        && holding.recent
                        && self.passed_lately.contains(&holding.device))
            })
            .collect();
        let order: Vec<DeviceId> = self
            .roster
            .order(self.owner, chunk)
            .into_iter()
            .map(|host| host.device)
            .collect();
        Ok(
            release_holder(&strict, &order, &self.goal, self.releasers, self.now / 3600)
                // A copy let go and asked for again the next round is bytes for
                // nothing, so the one that keeps the member's choice stays.
                .filter(|leaving| {
                    !self
                        .copies_where
                        .needs(&strict, leaving, &self.reported.bands)
                        && !self.is_alone_there(leaving, &strict)
                        && !self.is_paid_for(leaving, &strict)
                }),
        )
    }

    /// Whether `host` has the only copy of `holdings` in its country, for an
    /// account that wants them in as many.
    fn is_alone_there(&self, host: &DeviceId, holdings: &[Holding<'_>]) -> bool {
        self.apart.as_ref().is_some_and(|countries| {
            countries.get(host).is_some_and(|country| {
                !holdings.iter().any(|other| {
                    other.device != *host && countries.get(&other.device) == Some(country)
                })
            })
        })
    }

    /// The roster's eligible hosts for `chunk`, best first, memoised for the
    /// round up to [`RANKING_MEMO`] chunks.
    fn ranked(&self, chunk: &ChunkId) -> Vec<DeviceId> {
        let mut memo = self.ranking.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(order) = memo.get(chunk) {
            return order.clone();
        }
        let order: Vec<DeviceId> = self
            .roster
            .ranked(self.owner, chunk)
            .into_iter()
            .map(|host| host.device)
            .collect();
        if memo.len() < RANKING_MEMO {
            memo.insert(*chunk, order.clone());
        }
        order
    }

    fn evaluate_stamps(&self, chunk: &ChunkId, stamps: &[(DeviceId, u64)]) -> Evaluation {
        self.evaluations.fetch_add(1, Ordering::Relaxed);
        let now_hour = self.now / 3600;
        // §C: a record counts while its host could still be merely away. The
        // window is the host's own (twice its longest measured absence,
        // clamped); a fixed one either drops a laptop that sleeps every
        // weekend or keeps counting a host that is gone.
        let holdings: Vec<Holding<'_>> = stamps
            .iter()
            .filter_map(|(device, stamp)| {
                let holding = self.holding(device)?;
                (*stamp >= self.now.saturating_sub(lost_after(holding.uptime))).then_some(holding)
            })
            .collect();
        let mut ranked: Vec<Holding<'_>> = self
            .ranked(chunk)
            .into_iter()
            .filter(|device| !holdings.iter().any(|held| held.device == *device))
            .filter_map(|device| self.roster.get(&device).map(Self::of_host))
            .collect();
        self.tier
            .order(&mut ranked, now_hour, &self.reported.observed);
        // Stable: the level's order holds within each side.
        ranked.sort_by_key(|host| {
            !(self.preferred.contains(&host.device) || self.paid.0.contains(&host.device))
        });
        self.keep_apart(&holdings, &mut ranked);
        let new_bands =
            self.copies_where
                .order(&holdings, &mut ranked, &self.reported.bands, self.band);
        let verdict = assess(&holdings, &self.goal, now_hour);
        let mut wanted = want(&holdings, &ranked, &self.goal, now_hour);
        // The bands asked for that safety alone does not reach: a copy more
        // each, within the same cap.
        let mut band_missing = false;
        for host in &ranked[..new_bands] {
            let asked = wanted.hosts.contains(&host.device);
            if !asked && verdict.remote + wanted.hosts.len() < self.goal.cap {
                wanted.hosts.push(host.device);
            }
            band_missing |= wanted.hosts.contains(&host.device);
        }
        // What was paid for, though others hold as many copies for nothing, and
        // in the same country: those paid for were chosen apart. A host that is
        // full is not in what is ranked.
        let missing = self.paid.1.saturating_sub(self.paid_among(&holdings));
        let paid = self.ranked(chunk).into_iter().filter(|host| {
            self.paid.0.contains(host) && !holdings.iter().any(|held| held.device == *host)
        });
        for host in paid.take(missing) {
            if !wanted.hosts.contains(&host) {
                wanted.hosts.push(host);
            }
            band_missing = true;
        }
        let mut holders: Vec<DeviceId> = holdings.iter().map(|held| held.device).collect();
        holders.sort_unstable();
        Evaluation {
            verdict,
            want: wanted,
            remote: holdings
                .iter()
                .filter(|held| !held.own && held.proven)
                .count(),
            holders,
            band_missing,
        }
    }

    /// One record's holder, as the rules see it; `None` for this device.
    fn holding(&self, device: &DeviceId) -> Option<Holding<'_>> {
        if *device == self.this {
            return None;
        }
        if self.own.contains(device) {
            return Some(Holding {
                device: *device,
                account: Account::Known(self.owner),
                own: true,
                uptime: self.own_rings.get(device),
                proven: false,
                recent: false,
                network: None,
            });
        }
        Some(self.roster.get(device).map_or(
            Holding {
                device: *device,
                account: Account::Unknown,
                own: false,
                uptime: None,
                proven: false,
                recent: false,
                network: None,
            },
            Self::of_host,
        ))
    }

    fn of_host(host: &Host) -> Holding<'_> {
        Holding {
            device: host.device,
            account: host.account,
            own: false,
            uptime: host.uptime.as_ref(),
            proven: host.proven,
            recent: host.recent,
            network: host.network,
        }
    }
}
