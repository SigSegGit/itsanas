//! Which machine holds what, for whom, against what it promised: `itsanas
//! holdings`, the same on the Settings page (`/api/holdings`).
//!
//! Read from what this node already keeps, never from the network: what its
//! vault holds for each account, the promises of the nodes on its disk, how
//! much of this account each other machine is recorded as holding, and the
//! account's machines as the last round listed them. A page that shows it
//! dials nobody.
//!
//! What another machine holds for each account is known on that machine
//! only: no machine publishes it. Run `itsanas holdings` there.
//!
//! Ids are short in everything this writes: the text and the JSON are pasted
//! into messages, and a full account id beside this machine says who it hosts.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_node::config::format_size;
use itsanas_placement::{PerMille, Uptime};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// Everything the view shows.
#[derive(Debug)]
pub struct Holdings {
    /// What this machine promised to others; 0 when it hosts nobody.
    pub pledged: u64,
    /// Whether it hosts at all (`contribute`).
    pub hosting: bool,
    /// What its vault holds for other accounts: the pledge used. This
    /// account's own data relayed here is not.
    pub held: u64,
    /// How many other accounts it holds anything for.
    pub accounts_hosted: u64,
    /// What its vault holds, account by account, most first.
    pub accounts: Vec<Hosted>,
    /// The other nodes whose promise is owed on this same disk.
    pub same_disk: Vec<Neighbour>,
    /// Shared entries left out as stale, named.
    pub same_disk_stale: Vec<String>,
    /// The machines that hold this account, this one first.
    pub machines: Vec<Machine>,
    /// When the coordinator last listed the account's machines (unix), if ever.
    pub listed_at: Option<u64>,
}

/// One account this machine holds data for.
#[derive(Debug)]
pub struct Hosted {
    /// Its short id.
    pub account: String,
    /// Whether it is the account this node belongs to.
    pub this_account: bool,
    /// Bytes held for it.
    pub bytes: u64,
}

/// Another node's promise on this disk.
#[derive(Debug)]
pub struct Neighbour {
    /// Which one: an instance name, or a short node id.
    pub name: String,
    /// What it pledged.
    pub pledged: u64,
    /// What it said it holds.
    pub held: u64,
    /// When it said so (unix).
    pub updated: u64,
}

/// One machine holding some of this account.
#[derive(Debug)]
pub struct Machine {
    /// Its short id.
    pub device: String,
    /// What the person calls it, a machine of the account alone.
    pub name: Option<String>,
    /// Whether it is this machine.
    pub this_machine: bool,
    /// Whether it belongs to this account (else it hosts it for another).
    pub same_account: bool,
    /// Chunks of this account it holds (here: every live one).
    pub chunks: u64,
    /// Whether its copies count, by the rule `status` counts copies by.
    pub counted: bool,
    /// When it last confirmed anything (unix), if ever.
    pub last_seen: Option<u64>,
    /// What it pledges, when the coordinator listed it.
    pub pledged: Option<u64>,
    /// How long the coordinator had not heard from it, then.
    pub silent_for: Option<u64>,
    /// How much of the time it answered this machine, per mille, and over how
    /// many days; `None` for this machine, or one watched too little to say.
    pub kept_on: Option<(PerMille, u64)>,
}

impl Holdings {
    /// The view as `/api/holdings` and `--json` give it.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "pledged": self.pledged,
            "hosting": self.hosting,
            "held": self.held,
            "accountsHosted": self.accounts_hosted,
            "accounts": self.accounts.iter().map(|account| json!({
                "account": account.account,
                "thisAccount": account.this_account,
                "bytes": account.bytes,
            })).collect::<Vec<_>>(),
            "sameDisk": self.same_disk.iter().map(|other| json!({
                "name": other.name,
                "pledged": other.pledged,
                "held": other.held,
                "updated": other.updated,
            })).collect::<Vec<_>>(),
            "sameDiskStale": self.same_disk_stale,
            "machines": self.machines.iter().map(|machine| json!({
                "device": machine.device,
                "thisMachine": machine.this_machine,
                "sameAccount": machine.same_account,
                "chunks": machine.chunks,
                "counted": machine.counted,
                "lastSeen": machine.last_seen,
                "pledged": machine.pledged,
                "silentFor": machine.silent_for,
                "name": machine.name,
                "onPerMille": machine.kept_on.map(|(on, _)| on),
                "onDays": machine.kept_on.map(|(_, days)| days),
            })).collect::<Vec<_>>(),
            "listedAt": self.listed_at,
        })
    }
}

/// The view, at `now`.
///
/// # Errors
///
/// If the vault or the index cannot be read.
pub fn holdings(node: &Node, now: u64) -> Result<Holdings, Failure> {
    let hosted = node.hosted_accounts()?;
    let accounts_hosted = hosted.len() as u64;
    let mut accounts: Vec<Hosted> = hosted
        .into_iter()
        .map(|(owner, bytes)| Hosted {
            account: owner.short(),
            this_account: false,
            bytes,
        })
        .collect();
    let ours = node.vault.held_bytes_for(node.store.owner())?;
    if ours > 0 {
        accounts.push(Hosted {
            account: node.store.owner().short(),
            this_account: true,
            bytes: ours,
        });
    }
    accounts.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.account.cmp(&b.account)));

    let me = node.store.device_id();
    let (promises, same_disk_stale) = itsanas_node::pledges::others(
        &node.home,
        itsanas_node::pledges::shared_dir().as_deref(),
        &me.to_hex(),
        now,
    );
    let same_disk = promises
        .into_iter()
        .map(|promise| Neighbour {
            name: promise.source,
            pledged: promise.pledge,
            held: promise.held,
            updated: promise.updated,
        })
        .collect();

    let listed = Node::listed_machines(&node.home);
    let pledge_of = |device: DeviceId| {
        listed.as_ref().and_then(|(list, _)| {
            list.iter()
                .find(|row| row.device == device)
                .map(|row| (row.pledged, row.silent_for))
        })
    };
    let members = node.store.members()?;
    let mut names = node.machine_names()?;
    let watched: BTreeMap<DeviceId, Uptime> = node.store.uptimes()?.into_iter().collect();
    let mut machines = vec![Machine {
        device: me.short(),
        this_machine: true,
        same_account: true,
        chunks: node.store.live_chunk_count()?,
        counted: true,
        last_seen: Some(now),
        pledged: Some(node.config.offered_bytes()),
        silent_for: Some(0),
        name: names.remove(&me),
        kept_on: None,
    }];
    for held in node.store.held_by_each(now)? {
        let promise = pledge_of(held.device);
        machines.push(Machine {
            device: held.device.short(),
            this_machine: false,
            same_account: members.contains(&held.device),
            chunks: held.chunks,
            counted: held.counted,
            last_seen: held.last_seen,
            pledged: promise.map(|(pledged, _)| pledged),
            silent_for: promise.and_then(|(_, silent)| silent),
            name: names.remove(&held.device),
            kept_on: watched
                .get(&held.device)
                .and_then(|uptime| crate::placing::kept_on(uptime, now)),
        });
    }

    Ok(Holdings {
        pledged: node.config.offered_bytes(),
        hosting: node.config.offered_bytes() > 0,
        held: node.held_for_others()?,
        accounts_hosted,
        accounts,
        same_disk,
        same_disk_stale,
        machines,
        listed_at: listed.map(|(_, at)| at),
    })
}

/// The view as a person reads it.
#[must_use]
pub fn render(view: &Holdings, now: u64) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Held here, for each account");
    if view.hosting {
        let _ = writeln!(
            out,
            "  {} held for {}, of {} pledged",
            format_size(view.held),
            crate::usage::other_accounts(view.accounts_hosted),
            format_size(view.pledged)
        );
    } else {
        let _ = writeln!(out, "  hosting is off: {} held", format_size(view.held));
    }
    for account in &view.accounts {
        let whose = if account.this_account {
            "this account"
        } else {
            "another account"
        };
        let _ = writeln!(
            out,
            "  {:<10} {:>10}  {whose}",
            account.account,
            format_size(account.bytes)
        );
    }
    if !view.same_disk.is_empty() || !view.same_disk_stale.is_empty() {
        let _ = writeln!(out, "\nOther nodes promising on this disk");
        for other in &view.same_disk {
            let _ = writeln!(
                out,
                "  {}: {} held of {} pledged, said {}",
                other.name,
                format_size(other.held),
                format_size(other.pledged),
                crate::status::describe_age(now.saturating_sub(other.updated))
            );
        }
        for stale in &view.same_disk_stale {
            let _ = writeln!(out, "  {stale}: left out, not updated for a week");
        }
    }
    let _ = writeln!(out, "\nWho holds this account's chunks");
    for machine in &view.machines {
        let _ = writeln!(out, "  {}", machine_line(machine, now));
    }
    let _ = writeln!(
        out,
        "\nWhat another machine holds for each account is known there: run `itsanas holdings` on it."
    );
    if view.listed_at.is_none() {
        let _ = writeln!(
            out,
            "Pledges of the account's machines appear after a round reaches the coordinator."
        );
    }
    out
}

fn machine_line(machine: &Machine, now: u64) -> String {
    let who = if machine.this_machine {
        "this machine"
    } else if machine.same_account {
        "your machine"
    } else {
        "another account's machine"
    };
    let mut line = format!("{:<10} {:>8} chunks  {who}", machine.device, machine.chunks);
    if !machine.this_machine {
        match (machine.counted, machine.last_seen) {
            (true, _) => line.push_str(", counted"),
            (false, Some(at)) => {
                let _ = write!(
                    line,
                    ", not counted (last heard {})",
                    crate::status::describe_age(now.saturating_sub(at))
                );
            }
            (false, None) => line.push_str(", not counted"),
        }
    }
    if let Some((on, days)) = machine.kept_on {
        let _ = write!(line, ", on {}.{} % of {days} days", on / 10, on % 10);
    }
    if let Some(pledged) = machine.pledged {
        let _ = write!(line, ", pledges {}", format_size(pledged));
    }
    if let Some(name) = &machine.name {
        let _ = write!(line, ", {name}");
    }
    line
}

/// Of the file at `path`, how many distinct chunks it has and how many of
/// them each other machine holds: `{"chunks": N, "machines": [...]}`.
///
/// # Errors
///
/// If the path is not in this account, or the index cannot be read.
pub fn of_file(node: &Node, path: &str) -> Result<Value, Failure> {
    let entry = node
        .store
        .stat(path)?
        .ok_or_else(|| Failure::Usage(format!("{path} is not a file of this account here")))?;
    let members = node.store.members()?;
    let (chunks, held) = node.store.holders_of_chunks(&entry.chunks)?;
    let machines: Vec<Value> = held
        .into_iter()
        .map(|(device, count)| {
            json!({
                "device": device.short(),
                "sameAccount": members.contains(&device),
                "chunks": count,
            })
        })
        .collect();
    Ok(json!({ "chunks": chunks, "machines": machines }))
}

/// `itsanas holdings [PATH] [--json]`.
pub(crate) fn command(home: &Path, path: Option<&str>, json: bool) -> crate::error::Result<()> {
    let node = crate::opening::open(home)?;
    let now = itsanas_discover::now_unix();
    let text = view_text(&node, path, json, now)
        .map_err(|failure| crate::error::CliError::Usage(failure.message()))?;
    println!("{}", text.trim_end());
    Ok(())
}

fn view_text(node: &Node, path: Option<&str>, json: bool, now: u64) -> Result<String, Failure> {
    Ok(match (path, json) {
        (Some(path), true) => of_file(node, path)?.to_string(),
        (Some(path), false) => file_text(path, &of_file(node, path)?),
        (None, true) => holdings(node, now)?.to_json().to_string(),
        (None, false) => render(&holdings(node, now)?, now),
    })
}

fn file_text(path: &str, view: &Value) -> String {
    let chunks = view["chunks"].as_u64().unwrap_or(0);
    let mut out = format!("{path}: {chunks} chunks\n");
    let machines = view["machines"].as_array().cloned().unwrap_or_default();
    if machines.is_empty() {
        out.push_str("  no other machine is recorded as holding any of them\n");
    }
    for machine in machines {
        let _ = writeln!(
            out,
            "  {:<10} {:>8} of {chunks}{}",
            machine["device"].as_str().unwrap_or("?"),
            machine["chunks"].as_u64().unwrap_or(0),
            if machine["sameAccount"].as_bool() == Some(true) {
                ""
            } else {
                "  (another account's machine)"
            }
        );
    }
    out
}

#[cfg(test)]
mod holdings_tests;
