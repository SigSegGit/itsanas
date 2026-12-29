//! What another account offers, told to every machine of this one: a phone
//! answers no call, so it hears of an offer only from the machine that did.
//!
//! An offer is a file of the account whose path says it
//! ([`itsanas_store::sharing::offered`]), written by the machine that heard it
//! and gone once any of them answered, or once it is withdrawn.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_node::sharing::notes::{Notes, Offer};
use itsanas_store::sharing::{self, Share, ShareId, Shares, Side};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// The offers this machine told the others of: the day, then one id a line.
const TOLD: &str = "shared-told";
/// The offers this machine showed its person once.
const SEEN: &str = "shared-seen";
/// Most offers told in a day: an account that offers and withdraws without end
/// writes no more than that here.
const MOST_A_DAY: usize = 16;
const DAY: u64 = 86_400;
/// How long the machine that told of an offer may be silent before it is shown
/// no more, in seconds: that machine alone would hear it was withdrawn.
const LOST_AFTER: u64 = 30 * DAY;

/// Which machines are lost: withdrawn, or silent for [`LOST_AFTER`].
fn lost(node: &Node, now: u64) -> impl Fn(&DeviceId) -> bool + '_ {
    let silent = crate::unseen::silent_for(node, now, LOST_AFTER);
    move |teller| silent.contains(teller) || node.store.is_revoked(teller).unwrap_or(false)
}

/// What the account's machines were told of, but by those that are lost: it
/// would stay for ever, withdrawn or not.
pub(super) fn told(node: &Node, now: u64) -> Vec<Offer> {
    let offers = sharing::offered(&node.store, &node.vault).unwrap_or_default();
    if offers.is_empty() {
        return Vec::new();
    }
    let is_lost = lost(node, now);
    let offer = |share: Share| Offer {
        share: share.id,
        account: share.account,
        name: share.name,
        folder: share.folder,
        may_edit: share.may_edit,
    };
    let offers = offers
        .into_iter()
        .filter(|one| !one.tellers.iter().all(&is_lost));
    offers.map(|one| offer(one.share)).collect()
}

/// Settle what machines now lost told of offers: said again by this one if it
/// heard the offer too, and gone from the account once a withdrawn machine's
/// word is a month old, which leaves the others time to say it again.
///
/// # Errors
///
/// When the store cannot be read or written.
pub(crate) fn forget_lost(node: &Node, now: u64) -> itsanas_node::Result<()> {
    let offers = sharing::offered(&node.store, &node.vault)?;
    if offers.is_empty() {
        return Ok(());
    }
    let heard = Notes::load(&node.home).offers;
    let shares = Shares::read(&node.store, &node.vault)?;
    let is_lost = lost(node, now);
    for one in offers {
        let id = one.share.id;
        if !one.tellers.iter().all(&is_lost) {
            continue;
        }
        if shares.get(id).is_none() && heard.iter().any(|offer| offer.share == id) {
            sharing::tell_offered(&node.store, &node.vault, id, Some(&one.share))?;
        } else if now.saturating_sub(one.at) > LOST_AFTER
            && one
                .tellers
                .iter()
                .all(|teller| node.store.is_revoked(teller).unwrap_or(false))
        {
            sharing::tell_offered(&node.store, &node.vault, id, None)?;
        }
    }
    Ok(())
}

fn keep(home: &Path, file: &str, text: &str) -> itsanas_node::Result<()> {
    itsanas_store::whole::replace_quick(home, file, text.as_bytes())
        .map_err(|error| itsanas_store::StoreError::from(error).into())
}

#[derive(Default)]
struct Told {
    day: u64,
    /// How many were told that day.
    today: usize,
    ids: BTreeSet<ShareId>,
}

impl Told {
    fn load(home: &Path) -> Self {
        let text = std::fs::read_to_string(home.join(TOLD)).unwrap_or_default();
        let mut lines = text.lines();
        let first = lines.next().and_then(|line| line.split_once(' '));
        let (day, today) = first.unwrap_or_default();
        Self {
            day: day.parse().unwrap_or(0),
            today: today.parse().unwrap_or(0),
            ids: lines.filter_map(|id| id.parse().ok()).collect(),
        }
    }

    fn save(&self, home: &Path) -> itsanas_node::Result<()> {
        let mut text = format!("{} {}\n", self.day, self.today);
        for id in &self.ids {
            let _ = writeln!(text, "{id}");
        }
        keep(home, TOLD, &text)
    }
}

/// Tell the account of the offers this machine heard, and of those withdrawn
/// since: at each look of a round, and nothing is written when nothing is new.
///
/// # Errors
///
/// When the store cannot be written.
pub(crate) fn tell(node: &Node, now: u64) -> itsanas_node::Result<()> {
    let heard = Notes::load(&node.home).offers;
    let mut told = Told::load(&node.home);
    if heard.iter().all(|offer| told.ids.contains(&offer.share)) && heard.len() == told.ids.len() {
        return Ok(());
    }
    let shares = Shares::read(&node.store, &node.vault)?;
    let (day, before) = (now / DAY, told.ids.clone());
    if told.day != day {
        (told.day, told.today) = (day, 0);
    }
    for offer in &heard {
        if told.ids.contains(&offer.share) || told.today >= MOST_A_DAY {
            continue;
        }
        if shares.get(offer.share).is_none() {
            let row = Share {
                id: offer.share,
                side: Side::Takes,
                account: offer.account,
                name: offer.name.clone(),
                folder: offer.folder.clone(),
                may_edit: offer.may_edit,
                stands: true,
            };
            // A name no path can say stays on this machine alone.
            let _ = sharing::tell_offered(&node.store, &node.vault, row.id, Some(&row));
            told.today += 1;
        }
        told.ids.insert(offer.share);
    }
    for id in &before {
        if heard.iter().all(|offer| offer.share != *id) {
            sharing::tell_offered(&node.store, &node.vault, *id, None)?;
            told.ids.remove(id);
        }
    }
    if told.ids != before {
        told.save(&node.home)?;
    }
    Ok(())
}

/// The offers this machine did not show yet, and never again: what a phone
/// says in a notification, once.
///
/// # Errors
///
/// When the account cannot be read.
pub(crate) fn fresh(node: &Node) -> Result<Vec<Value>, Failure> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let offers = super::offers(node, &shares);
    let path = node.home.join(SEEN);
    let seen = std::fs::read_to_string(&path).unwrap_or_default();
    let known: BTreeSet<&str> = seen.lines().collect();
    let ids: BTreeSet<String> = offers.iter().map(|one| one.share.to_string()).collect();
    let new = offers
        .iter()
        .filter(|offer| !known.contains(&*offer.share.to_string()))
        .map(|offer| json!({ "id": offer.share.to_string(), "name": offer.name, "folder": offer.folder }))
        .collect::<Vec<_>>();
    if !new.is_empty() {
        // Those answered or withdrawn leave it: it holds what is offered.
        let text = ids.into_iter().collect::<Vec<_>>().join("\n");
        keep(&node.home, SEEN, &text)?;
    }
    Ok(new)
}
