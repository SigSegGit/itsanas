//! What this machine declares it keeps, and what the coordinator's probes
//! found of the hosts this account places copies on.

use itsanas_coord::protocol::{MAX_MEASURED_ASKED, MeasuredHost, PROBE_VERSION, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::DeviceId;
use itsanas_placement::{Observed, wilson_lower};

use super::dial;
use crate::node::Node;
use crate::{NodeError as CliError, Result};

/// Questions one [`measured`] asks at most: the roster's first
/// `MEASURED_BATCHES` × [`MAX_MEASURED_ASKED`] hosts.
pub const MEASURED_BATCHES: usize = 4;

/// Tell the coordinator what this machine declares it keeps, per mille, or
/// that it declares nothing (zero). A coordinator older than
/// [`PROBE_VERSION`] is not asked.
///
/// # Errors
///
/// If the coordinator refuses, or answers something else.
pub fn declare(client: &mut CoordClient, level: Option<u16>) -> Result<()> {
    if client.version() < PROBE_VERSION {
        return Ok(());
    }
    match client.ask(&Request::Declare {
        level: level.unwrap_or(0),
    })? {
        Response::Done => Ok(()),
        Response::Refused(why) => Err(CliError::Usage(why)),
        other => Err(CliError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// The coordinator's lower bound for each of `hosts` it probed, as
/// placement reads it ([`Observed`]). Empty from a coordinator older than
/// [`PROBE_VERSION`].
///
/// # Errors
///
/// If the coordinator cannot be reached.
pub fn measured(node: &Node, hosts: &[DeviceId]) -> Result<Observed> {
    let mut observed = Observed::new();
    if hosts.is_empty() {
        return Ok(observed);
    }
    let mut client = dial(node)?;
    if client.version() < PROBE_VERSION {
        return Ok(observed);
    }
    for batch in hosts.chunks(MAX_MEASURED_ASKED).take(MEASURED_BATCHES) {
        let Ok(Response::Measured(rows)) = client.ask(&Request::Measured {
            devices: batch.to_vec(),
        }) else {
            break;
        };
        observe(&mut observed, batch, &rows);
    }
    Ok(observed)
}

/// Keep, of `rows`, the bound of each device asked about in `batch` that
/// was probed: recomputed from its counts, and never above what the
/// coordinator said. A row with no probe says only what the host declared,
/// which is no measure, and is not kept.
pub fn observe(observed: &mut Observed, batch: &[DeviceId], rows: &[MeasuredHost]) {
    for row in rows {
        if !batch.contains(&row.device) {
            continue;
        }
        if let Some(bound) = wilson_lower(row.seen, row.probes) {
            observed.insert(row.device, bound.min(row.lower_bound));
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
        let mut observed = Observed::new();
        observe(&mut observed, &asked, &rows);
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
