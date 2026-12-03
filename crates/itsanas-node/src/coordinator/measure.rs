//! What this machine declares it keeps, and what the coordinator's probes
//! found of the hosts this account places copies on.

use itsanas_coord::protocol::{MAX_MEASURED_ASKED, MeasuredHost, PROBE_VERSION, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::DeviceId;
use itsanas_placement::{BANDS, Reported, wilson_lower};

use super::dial;
use crate::config::Config;
use crate::node::Node;
use crate::{NodeError as CliError, Result};

/// Questions one [`measured`] asks at most: the roster's first
/// `MEASURED_BATCHES` × [`MAX_MEASURED_ASKED`] hosts.
pub const MEASURED_BATCHES: usize = 4;

/// Tell the coordinator what this machine says of itself: what it keeps, and
/// the band of time zones it is in. Only a machine that offers space says
/// either; any other takes back what it said. A coordinator older than
/// [`PROBE_VERSION`] is not told.
///
/// # Errors
///
/// If the coordinator refuses, or answers something else.
pub fn declare(client: &mut CoordClient, config: &Config) -> Result<()> {
    if client.version() < PROBE_VERSION {
        return Ok(());
    }
    let offers = config.offered_bytes() > 0;
    match client.ask(&Request::Declare {
        level: config.declared_availability.filter(|_| offers).unwrap_or(0),
        band: config.zone.band().filter(|_| offers),
    })? {
        Response::Done => Ok(()),
        Response::Refused(why) => Err(CliError::Usage(why)),
        other => Err(CliError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// What the coordinator reports of each of `hosts`: the lower bound of its
/// own probes, and the band the host said. Empty from a coordinator older
/// than [`PROBE_VERSION`].
///
/// # Errors
///
/// If the coordinator cannot be reached.
pub fn measured(node: &Node, hosts: &[DeviceId]) -> Result<Reported> {
    let mut reported = Reported::default();
    if hosts.is_empty() {
        return Ok(reported);
    }
    let mut client = dial(node)?;
    if client.version() < PROBE_VERSION {
        return Ok(reported);
    }
    for batch in hosts.chunks(MAX_MEASURED_ASKED).take(MEASURED_BATCHES) {
        let Ok(Response::Measured(rows)) = client.ask(&Request::Measured {
            devices: batch.to_vec(),
        }) else {
            break;
        };
        observe(&mut reported, batch, &rows);
    }
    Ok(reported)
}

/// Keep, of `rows`, the bound of each device asked about in `batch` that
/// was probed: recomputed from its counts, and never above what the
/// coordinator said. A row with no probe says only what the host declared,
/// which is no measure, and is not kept. Its band is, if there is such a band.
pub fn observe(reported: &mut Reported, batch: &[DeviceId], rows: &[MeasuredHost]) {
    for row in rows {
        if !batch.contains(&row.device) {
            continue;
        }
        if let Some(bound) = wilson_lower(row.seen, row.probes) {
            reported
                .observed
                .insert(row.device, bound.min(row.lower_bound));
        }
        if let Some(band) = row.band.filter(|band| *band < BANDS) {
            reported.bands.insert(row.device, band);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seed: u8, declared: u16, probes: u32, answered: u32, lower_bound: u16) -> MeasuredHost {
        MeasuredHost {
            device: DeviceId::from_bytes([seed; 32]),
            declared,
            band: Some(seed),
            probes,
            seen: answered,
            lower_bound,
        }
    }

    /// What a coordinator's answer can and cannot make a host: a declaration
    /// with no probe is no measure; a bound above what the counts support is
    /// cut to them; a device nobody asked about is not taken. Sabotage: keep
    /// a row with no probe at its declared level.
    #[test]
    fn red_team_the_coordinators_answer_measures_only_what_was_probed_and_asked() {
        let asked = [DeviceId::from_bytes([1; 32]), DeviceId::from_bytes([2; 32])];
        let rows = [
            row(1, 999, 0, 0, 999),
            row(2, 990, 50, 50, 1000),
            row(3, 0, 400, 400, 990),
        ];
        let mut reported = Reported::default();
        observe(&mut reported, &asked, &rows);
        assert_eq!(
            reported.bands,
            [(asked[0], 1), (asked[1], 2)].into(),
            "a band nobody asked about was kept"
        );
        let mut nowhere = Reported::default();
        let no_such_band = [DeviceId::from_bytes([BANDS; 32])];
        observe(&mut nowhere, &no_such_band, &[row(BANDS, 0, 0, 0, 0)]);
        assert!(nowhere.bands.is_empty(), "a band that is not one was kept");
        let observed = reported.observed;
        assert_eq!(
            observed.get(&asked[0]),
            None,
            "a declaration was taken as a measure"
        );
        assert_eq!(
            observed.get(&asked[1]),
            Some(&928),
            "50 of 50 is at least 92.8 %"
        );
        assert_eq!(observed.len(), 1, "a device nobody asked about was kept");
    }
}
