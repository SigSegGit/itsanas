//! The country this machine says it is in, and those of the hosts of an
//! account that chose where its copies may be.

use std::collections::BTreeSet;

use itsanas_coord::place::Place;
use itsanas_coord::protocol::{MANY_VERSION, MAX_MEASURED_ASKED, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::{DeviceId, DeviceKeys};
use itsanas_placement::Country;
use itsanas_store::countries::Fence;

use super::dial;
use crate::config::Config;
use crate::node::Node;
use crate::{NodeError as CliError, Result};

/// Hosts one round asks about, at most: in questions of
/// [`MAX_MEASURED_ASKED`].
const QUESTIONS: usize = 4;

fn asked(client: &mut CoordClient, devices: &[DeviceId]) -> Result<Vec<Place>> {
    let now = itsanas_store::now_unix();
    match client.ask(&Request::Places {
        devices: devices.to_vec(),
    })? {
        // The device's own word or nothing: the coordinator only carries it.
        Response::Places(places) => Ok(places
            .into_iter()
            .filter(|signed| devices.contains(&signed.place.device))
            .filter(|signed| signed.verify(now).is_ok())
            .map(|signed| signed.place)
            .collect()),
        Response::Refused(why) => Err(CliError::Usage(why)),
        other => Err(CliError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// Say which country this machine is in, when that changed. Only one that
/// offers space says it.
///
/// # Errors
///
/// If the coordinator refuses: a country is held for a day and a half.
pub fn say_country(
    client: &mut CoordClient,
    config: &Config,
    keys: &DeviceKeys,
    now: u64,
) -> Result<()> {
    if client.version() < MANY_VERSION {
        return Ok(());
    }
    let device = keys.device_id();
    let country = config.country.filter(|_| config.offered_bytes() > 0);
    let said = asked(client, &[device])?;
    if said.first().and_then(|place| place.country) == country {
        return Ok(());
    }
    let place = Place {
        device,
        country,
        at_unix: now,
    };
    match client.ask(&Request::Place(Box::new(place.sign(keys))))? {
        Response::Done => Ok(()),
        Response::Refused(why) => Err(CliError::Usage(why)),
        other => Err(CliError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// [`hold_to_countries`], with the choice as this machine now has it.
///
/// # Errors
///
/// If the choice cannot be read, or as [`hold_to_countries`].
pub fn hold_to_the_choice(node: &Node, now: u64) -> Result<()> {
    let allowed = itsanas_store::countries::account(&node.store, &node.vault)?;
    hold_to_countries(node, allowed, now)
}

/// Hold this machine to `allowed`, the account's choice, before anything is
/// sent: which hosts it knows are in one of those countries.
///
/// The fence is written before the coordinator is asked, so that a silent one
/// leaves out the hosts it was to be asked about.
///
/// # Errors
///
/// If the fence cannot be written, or the coordinator does not say.
pub fn hold_to_countries(node: &Node, allowed: Option<BTreeSet<Country>>, now: u64) -> Result<()> {
    let root = node.store.root();
    let before = Fence::read(root);
    if before.allowed.is_none() && allowed.is_none() {
        return Ok(());
    }
    let own: BTreeSet<DeviceId> = node.store.members()?.into_iter().collect();
    let hosts: Vec<DeviceId> = node
        .store
        .uptimes()?
        .into_iter()
        .map(|(device, _)| device)
        .filter(|device| !own.contains(device) && *device != node.store.device_id())
        .collect();
    let mut fence = Fence {
        allowed,
        said: before.said.clone(),
    };
    fence.said.retain(|device, _| hosts.contains(device));
    let keep = |fence: &Fence| {
        fence.write(root).map_err(|source| CliError::Io {
            path: root.to_owned(),
            source,
        })
    };
    if fence != before {
        keep(&fence)?;
    }
    let ask = fence.to_ask(hosts, now);
    if fence.allowed.is_none() || ask.is_empty() {
        return Ok(());
    }
    let mut client = dial(node)?;
    if client.version() < MANY_VERSION {
        return Ok(());
    }
    for batch in ask.chunks(MAX_MEASURED_ASKED).take(QUESTIONS) {
        let places = asked(&mut client, batch)?;
        for device in batch {
            let country = places
                .iter()
                .find(|place| place.device == *device)
                .and_then(|place| place.country);
            fence.said.insert(*device, (country, now));
        }
    }
    keep(&fence)
}
