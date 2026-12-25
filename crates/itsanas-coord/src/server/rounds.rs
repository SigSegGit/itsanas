//! Probes nobody asked for: the measure of a host's availability that the
//! host cannot arrange.
//!
//! A machine that checks itself proves nothing, since it asks only while it
//! is up, and a probe it asks for comes when it chose. So this coordinator
//! dials hosts on its own, at gaps drawn from the operating system's random
//! source ([`ProbeClock`]), choosing whom at random too, more often those that
//! declared a higher level ([`weight`]). Each dial is the device-proving
//! handshake of [`super::probe`], and its outcome is counted per day
//! ([`crate::directory::PROBE_DAYS`]).
//!
//! Bounded on every side: one probe at a time from this loop, sharing the
//! in-flight slots of [`super::MAX_PROBES_IN_FLIGHT`] with the probes members
//! ask for; on average one every [`PROBE_MEAN_GAP`]; at most
//! [`UNASKED_PER_DAY`] a day of any one device and of any one machine's
//! address, once resolved and whatever the port ([`UnaskedBudget`]), so a
//! thousand enrolled devices announcing one machine, by every port and name
//! it has, get it dialled no more than one device would; only devices with a
//! live claim offering space, heard within the presence's time to live, at a
//! public address ([`CoordService::probe_candidates`]).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use itsanas_crypto::{DeviceId, DeviceKeys};

use super::names::address_key;
use super::now_unix;
use super::probe::{InFlight, probe, resolve_probe_target};
use crate::error::Result;
use crate::service::{Candidate, CoordService, EscrowLimiter};

/// The mean gap between two unasked probes, across the whole coordinator:
/// 17 280 a day at most.
pub const PROBE_MEAN_GAP: Duration = Duration::from_secs(5);

/// Unasked probes of one device, and of one address, per day: one every five
/// minutes on average, which is what a 99.9 % level needs to be told apart
/// within weeks.
pub const UNASKED_PER_DAY: u32 = 288;

/// Devices, and addresses, the budget remembers. Full, it refuses rather
/// than forgets, as every budget here does.
pub const UNASKED_TRACKED: usize = 16_384;

const DAY: Duration = Duration::from_secs(86_400);

/// `N` bytes from the operating system, or `None` if it has none to give:
/// then no probe goes, rather than one at a time anybody could guess.
fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

fn random_u32() -> Option<u32> {
    random::<4>().map(u32::from_le_bytes)
}

/// When the next unasked probe goes: an exponential gap around a mean, so
/// that knowing every gap so far says nothing of the next.
#[derive(Clone, Copy, Debug)]
pub struct ProbeClock {
    mean: Duration,
}

impl ProbeClock {
    /// A clock whose gaps average `mean`.
    #[must_use]
    pub const fn new(mean: Duration) -> Self {
        Self { mean }
    }

    /// The gap before the next probe, between a thousandth and ten times the
    /// mean; `None` when the system has no randomness to give.
    #[must_use]
    pub fn next_gap(&self) -> Option<Duration> {
        // In (0, 1]: never zero, whose logarithm has no end.
        let uniform = (f64::from(random_u32()?) + 1.0) / 4_294_967_296.0;
        let mean = self.mean.as_secs_f64();
        let gap = (-uniform.ln() * mean).clamp(mean / 1000.0, mean * 10.0);
        Some(Duration::from_secs_f64(gap))
    }
}

/// How many unasked probes one device, and one address, may have per day.
#[derive(Debug)]
pub struct UnaskedBudget {
    per_device: EscrowLimiter,
    per_address: EscrowLimiter,
}

impl UnaskedBudget {
    /// [`UNASKED_PER_DAY`] each, remembering [`UNASKED_TRACKED`].
    #[must_use]
    pub fn new() -> Self {
        Self::with(UNASKED_PER_DAY, UNASKED_TRACKED)
    }

    /// `per_day` each, remembering `tracked`; for tests.
    #[must_use]
    pub fn with(per_day: u32, tracked: usize) -> Self {
        Self {
            per_device: EscrowLimiter::with(per_day, DAY, tracked),
            per_address: EscrowLimiter::with(per_day, DAY, tracked),
        }
    }

    fn would_allow(&mut self, candidate: &Candidate, now: Instant) -> bool {
        self.per_device.would_allow(&candidate.device.to_hex(), now)
    }

    fn charge(&mut self, candidate: &Candidate, now: Instant) {
        self.per_device.allow(&candidate.device.to_hex(), now);
    }

    /// Those of `targets` that may still be dialled today, each charged to
    /// its address: not to what was announced, which names one machine in as
    /// many ways as it has ports and names.
    fn allowed(&mut self, mut targets: Vec<SocketAddr>, now: Instant) -> Vec<SocketAddr> {
        targets.retain(|target| self.per_address.allow(&address_key(target.ip()), now));
        targets
    }
}

impl Default for UnaskedBudget {
    fn default() -> Self {
        Self::new()
    }
}

/// How much more often a device is probed for what it declared: a host that
/// says 99.9 % has to be dialled far more to be told from one at 99 %.
#[must_use]
pub const fn weight(declared: u16) -> u32 {
    match declared {
        999.. => 16,
        990.. => 8,
        950.. => 4,
        900.. => 2,
        _ => 1,
    }
}

/// The candidate `roll` lands on, weighted by [`weight`], among those the
/// budget still allows.
fn pick<'a>(
    candidates: &'a [Candidate],
    budget: &mut UnaskedBudget,
    roll: u32,
    now: Instant,
) -> Option<&'a Candidate> {
    let allowed: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| budget.would_allow(candidate, now))
        .collect();
    let total: u32 = allowed
        .iter()
        .map(|candidate| weight(candidate.declared))
        .sum();
    if total == 0 {
        return None;
    }
    let mut left = roll % total;
    for candidate in allowed {
        let share = weight(candidate.declared);
        if left < share {
            return Some(candidate);
        }
        left -= share;
    }
    None
}

/// One unasked probe: whom, from a random place in the directory and a
/// random roll; `dial` says whether the device answered as itself, or `None`
/// when it was not tried (no free slot, an address that resolves somewhere
/// private or was dialled enough today), which counts nothing; nor does a
/// failure while nobody reaches this coordinator either. Returns who was probed and the outcome.
pub fn probe_once(
    service: &CoordService<'_>,
    budget: &mut UnaskedBudget,
    now_unix: u64,
    now: Instant,
    dial: impl FnOnce(&Candidate, &mut UnaskedBudget) -> Option<bool>,
) -> Result<Option<(DeviceId, bool)>> {
    let (Some(start), Some(roll)) = (random::<32>(), random_u32()) else {
        return Ok(None);
    };
    let candidates = service.probe_candidates(DeviceId::from_bytes(start), now_unix)?;
    let Some(chosen) = pick(&candidates, budget, roll, now) else {
        return Ok(None);
    };
    budget.charge(chosen, now);
    let Some(seen) = dial(chosen, budget) else {
        return Ok(None);
    };
    if !seen && !service.hears_anybody(now_unix) {
        return Ok(None);
    }
    service.record_probe(chosen.device, now_unix, seen)?;
    Ok(Some((chosen.device, seen)))
}

/// Probe until `shutdown` is set, one at a time, at the gaps of a
/// [`ProbeClock`] of mean `mean_gap`.
pub(super) fn probe_rounds(
    service: &CoordService<'_>,
    device: &DeviceKeys,
    in_flight: &AtomicUsize,
    shutdown: &AtomicBool,
    mean_gap: Duration,
) {
    let clock = ProbeClock::new(mean_gap);
    let mut budget = UnaskedBudget::new();
    let mut due = Instant::now() + clock.next_gap().unwrap_or(mean_gap);
    while !shutdown.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now < due {
            std::thread::sleep((due - now).min(Duration::from_millis(50)));
            continue;
        }
        // No randomness, no probe: waiting a mean gap and asking again.
        due = now + clock.next_gap().unwrap_or(mean_gap);
        let _ = probe_once(
            service,
            &mut budget,
            now_unix(),
            now,
            |candidate, budget| {
                let _slot = InFlight::take(in_flight)?;
                let targets = budget.allowed(dial_targets(service, &candidate.address)?, now);
                (!targets.is_empty())
                    .then(|| probe(&candidate.address, &targets, candidate.device, device).0)
            },
        );
    }
}

/// Where to dial `address`, refusing a name that resolves somewhere private
/// (`resolve_probe_target`), except on a test coordinator told to.
fn dial_targets(service: &CoordService<'_>, address: &str) -> Option<Vec<SocketAddr>> {
    #[cfg(feature = "hostile")]
    if service.dials_private() {
        use std::net::ToSocketAddrs;
        return itsanas_tls::reach::AddressList(address)
            .to_socket_addrs()
            .ok()
            .map(Iterator::collect);
    }
    let _ = service;
    resolve_probe_target(address).ok()
}

#[cfg(test)]
mod tests;
