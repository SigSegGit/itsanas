//! A host's declared availability, the hosts this coordinator may probe
//! unasked, and what the probes found.

use itsanas_crypto::DeviceId;

use super::{CoordService, PRESENCE_TTL};
use crate::error::Result;
use crate::protocol::{MAX_MEASURED_ASKED, MeasuredHost, Response};

/// How many addresses one pick of a probe reads: a bounded, even sample of
/// the network whatever its size ([`crate::directory::Directory::presences_after`]).
pub const PROBE_SCAN: usize = 256;

/// A host this coordinator may dial unasked: it offers space, it was heard
/// within [`PRESENCE_TTL`], and its address passes the rule a probe asked
/// for passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The device that must answer.
    pub device: DeviceId,
    /// The address it last announced.
    pub address: String,
    /// What it declared, per mille; zero for nothing.
    pub declared: u16,
}

/// Days since the Unix epoch at `now_unix`: the bucket a probe is counted in.
#[must_use]
pub fn today(now_unix: u64) -> u32 {
    u32::try_from(now_unix / 86_400).unwrap_or(u32::MAX)
}

impl CoordService<'_> {
    /// Whether `device` holds a live claim of an account that is not
    /// suspended.
    fn is_live(&self, device: DeviceId, now: u64) -> Result<bool> {
        let Some(claim) = self.directory.claim_for(device)? else {
            return Ok(false);
        };
        Ok(!claim.claim.revoked
            && claim.verify(now).is_ok()
            && !self.directory.is_suspended(claim.claim.owner)?)
    }

    /// [`crate::protocol::Request::Declare`]: one of the levels a member may
    /// ask of hosts, or zero; one of the bands, or none.
    pub(super) fn declare(
        &self,
        caller: DeviceId,
        level: u16,
        band: Option<u8>,
        now: u64,
    ) -> Result<Response> {
        if !self.is_live(caller, now)? {
            return Ok(Response::Refused(
                "only an enrolled device may declare what it keeps".to_owned(),
            ));
        }
        let offered = itsanas_placement::TIERS
            .iter()
            .any(|(tier, _)| *tier == itsanas_placement::HostTier::AtLeast(level));
        if level != 0 && !offered {
            return Ok(Response::Refused(format!(
                "{level} per mille is not a level a host may declare"
            )));
        }
        if band.is_some_and(|band| band >= itsanas_placement::BANDS) {
            return Ok(Response::Refused("there is no such band".to_owned()));
        }
        self.directory.declare(caller, level, band)?;
        Ok(Response::Done)
    }

    /// [`crate::protocol::Request::Measured`]: a row for each device asked
    /// about that said something or was probed, in the order asked.
    pub(super) fn measured(
        &self,
        caller: DeviceId,
        devices: &[DeviceId],
        now: u64,
    ) -> Result<Response> {
        if !self.is_live(caller, now)? {
            return Ok(Response::Refused(
                "only an enrolled device may ask what the probes found".to_owned(),
            ));
        }
        if devices.len() > MAX_MEASURED_ASKED {
            return Ok(Response::Refused(
                "too many devices in one question".to_owned(),
            ));
        }
        let mut out: Vec<MeasuredHost> = Vec::new();
        for device in devices {
            if out.iter().any(|row| row.device == *device) {
                continue;
            }
            let mut measure = self.directory.measure_of(*device, today(now))?;
            // Silent too long to be probed, so nothing lowers its figure any
            // more: no measure, rather than the one it left with.
            let heard = self.directory.last_seen(*device)?.unwrap_or(0);
            if now.saturating_sub(heard) > PRESENCE_TTL {
                (measure.probes, measure.seen) = (0, 0);
            }
            if measure.declared == 0 && measure.band.is_none() && measure.probes == 0 {
                continue;
            }
            out.push(MeasuredHost {
                device: *device,
                declared: measure.declared,
                band: measure.band,
                probes: measure.probes,
                seen: measure.seen,
                lower_bound: itsanas_placement::wilson_lower(measure.seen, measure.probes)
                    .unwrap_or(0),
            });
        }
        Ok(Response::Measured(out))
    }

    /// The hosts that may be probed unasked, from a sample of at most
    /// [`PROBE_SCAN`] addresses after `start`.
    pub fn probe_candidates(&self, start: DeviceId, now: u64) -> Result<Vec<Candidate>> {
        let mut out = Vec::new();
        for presence in self.directory.presences_after(start, PROBE_SCAN)? {
            let device = presence.presence.device;
            let Some(claim) = self.directory.claim_for(device)? else {
                continue;
            };
            let heard = self.directory.last_seen(device)?.unwrap_or(0);
            if claim.claim.revoked
                || claim.claim.pledged_bytes == 0
                || now.saturating_sub(heard) > PRESENCE_TTL
                || self.directory.is_suspended(claim.claim.owner)?
                || !self.may_dial(&presence.presence.address)
            {
                continue;
            }
            out.push(Candidate {
                device,
                address: presence.presence.address,
                declared: self.directory.declared(device)?,
            });
        }
        Ok(out)
    }

    /// Whether an unasked probe may dial `address`: the rule a probe asked
    /// for follows, but on a test coordinator told to dial its own network.
    fn may_dial(&self, address: &str) -> bool {
        #[cfg(feature = "hostile")]
        if self.dials_private() {
            return true;
        }
        super::probe::refusal(address).is_none()
    }

    /// Count one probe of `device` at `now`.
    pub fn record_probe(&self, device: DeviceId, now: u64, seen: bool) -> Result<()> {
        self.directory.record_probe(device, today(now), seen)
    }
}
