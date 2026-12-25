//! The country this machine says it is in, and those of the hosts of an
//! account that chose where its copies may be.

use std::collections::BTreeSet;

use itsanas_coord::place::Place;
use itsanas_coord::protocol::{MANY_VERSION, MAX_MEASURED_ASKED, PlaceRow, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::DeviceId;
use itsanas_store::countries::{Fence, Rule, Whereabouts};

use super::dial;
use crate::node::Node;
use crate::{NodeError as CliError, Result};

/// Hosts one round asks about, at most: in questions of
/// [`MAX_MEASURED_ASKED`].
const QUESTIONS: usize = 4;

fn asked(client: &mut CoordClient, devices: &[DeviceId]) -> Result<Vec<PlaceRow>> {
    match client.ask(&Request::Places {
        devices: devices.to_vec(),
    })? {
        Response::Places(places) => Ok(places),
        Response::Refused(why) => Err(CliError::Usage(why)),
        other => Err(CliError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// Learn where the coordinator sees this machine, and say which country it is
/// in when that changed. Only one that offers space says it.
///
/// # Errors
///
/// If the coordinator refuses: a country is held for a day and a half.
pub fn say_country(client: &mut CoordClient, node: &Node, now: u64) -> Result<()> {
    if client.version() < MANY_VERSION {
        return Ok(());
    }
    let device = node.device.device_id();
    let row = asked(client, &[device])?
        .into_iter()
        .find(|row| row.device == device);
    let seen = row.and_then(|row| row.seen);
    crate::config::note_seen_in(&node.home, seen);
    let offers = node.config.offered_bytes() > 0;
    let country = node.config.country.said(seen).filter(|_| offers);
    if row.and_then(|row| row.country(now)) == country {
        return Ok(());
    }
    let place = Place {
        device,
        country,
        at_unix: now,
    };
    match client.ask(&Request::Place(Box::new(place.sign(&node.device))))? {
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
    let rule = itsanas_store::countries::account(&node.store, &node.vault)?;
    hold_to_countries(node, rule, now)
}

/// Hold this machine to `rule`, the account's choice, before anything is
/// sent: which hosts it knows are where they may be.
///
/// The fence is written before the coordinator is asked, so that a silent one
/// leaves out the hosts it was to be asked about.
///
/// # Errors
///
/// If the fence cannot be written, or the coordinator does not say.
pub fn hold_to_countries(node: &Node, rule: Rule, now: u64) -> Result<()> {
    let root = node.store.root();
    let before = Fence::read(root);
    if before.rule.is_open() && rule.is_open() {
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
        rule,
        hosts: before.hosts.clone(),
    };
    fence.hosts.retain(|device, _| hosts.contains(device));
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
    if fence.rule.is_open() || ask.is_empty() {
        return Ok(());
    }
    let mut client = dial(node)?;
    if client.version() < MANY_VERSION {
        return Ok(());
    }
    for batch in ask.chunks(MAX_MEASURED_ASKED).take(QUESTIONS) {
        let places = asked(&mut client, batch)?;
        for device in batch {
            let row = places.iter().find(|row| row.device == *device);
            let whereabouts = Whereabouts {
                said: row.and_then(|row| row.country(now)),
                seen: row.and_then(|row| row.seen),
                asked: now,
            };
            fence.hosts.insert(*device, whereabouts);
        }
    }
    // Asking took its time: a choice pulled meanwhile is the one that holds.
    fence.rule = Fence::read(root).rule;
    keep(&fence)
}
