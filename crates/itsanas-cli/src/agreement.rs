//! Once a day, with each other machine of the account it meets: do both show
//! the same files? Asked only when the logs of the two end at the same place,
//! where nothing but a loss, or a log read otherwise there, tells them apart.
//!
//! Which of the two is wrong is said, and the files are named. A difference
//! counts once a second comparison, an hour later, still finds it. Nothing is
//! put right on its word: the one difference a machine settles, it finds in its
//! own logs ([`itsanas_store::settle_leftovers`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_net::{PeerClient, protocol::shared::MAX_COMPARED};
use itsanas_store::compared;
use serde_json::{Value, json};

use crate::node::Node;
use crate::terminal::say;

/// Where the last comparison with each machine is kept, in the home.
const FILE: &str = "agreement.state";
/// How long two machines that agreed are left alone.
const EVERY: u64 = 24 * 3600;
/// How long after a difference is first found it is looked at again.
const AGAIN: u64 = 3600;
/// How many groups that differ are read path by path.
const GROUPS_READ: usize = 8;
/// How many files are named.
const NAMED: usize = 5;

/// Said after the differences `itsanas compare` finds.
const WHAT_TO_DO: &str = concat!(
    "nothing was changed. A file named with `.conflict-` that an older version left is ",
    "settled within a day by a machine that runs this version. For another file, open it ",
    "on both machines and save the right one again: every machine then has that one."
);

/// What the last comparison with one machine found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// When it was made (unix).
    pub(crate) at: u64,
    /// How many files the two show otherwise, of the groups that were read.
    pub(crate) files: u64,
    /// How many comparisons in a row found some.
    pub(crate) seen: u64,
    /// How many of them this machine shows otherwise than its own logs.
    pub(crate) here: u64,
    /// Whether there may be more: not all that differs was read.
    pub(crate) more: bool,
    /// The first few.
    pub(crate) names: Vec<String>,
}

impl Found {
    fn to_json(&self) -> Value {
        json!({
            "at": self.at, "files": self.files, "seen": self.seen,
            "here": self.here, "more": self.more, "names": self.names,
        })
    }

    fn of(row: &Value) -> Self {
        let number = |key: &str| row[key].as_u64().unwrap_or(0);
        let names = row["names"].as_array().into_iter().flatten();
        Self {
            at: number("at"),
            files: number("files"),
            seen: number("seen"),
            here: number("here"),
            more: row["more"].as_bool().unwrap_or(false),
            names: names
                .filter_map(|name| Some(name.as_str()?.to_owned()))
                .take(NAMED)
                .collect(),
        }
    }

    fn is_due(&self, now: u64) -> bool {
        let first = self.files > 0 && !self.is_confirmed();
        let wait = if first { AGAIN } else { EVERY };
        // A clock set back is no reason to wait for it.
        now.abs_diff(self.at) >= wait
    }

    /// Whether there is something to tell the person.
    pub(crate) const fn is_confirmed(&self) -> bool {
        self.files > 0 && self.seen > 1
    }
}

type State = BTreeMap<String, Found>;

fn read(home: &Path) -> State {
    let kept: Option<Value> = std::fs::read(home.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let rows = kept.as_ref().and_then(Value::as_object).into_iter();
    rows.flatten()
        .map(|(device, row)| (device.clone(), Found::of(row)))
        .collect()
}

fn write(home: &Path, state: &State) {
    let rows: serde_json::Map<String, Value> = state
        .iter()
        .map(|(device, found)| (device.clone(), found.to_json()))
        .collect();
    let bytes = Value::Object(rows).to_string();
    if let Err(error) = itsanas_store::whole::replace(home, FILE, bytes.as_bytes()) {
        eprintln!("itsanas: could not note the comparison of two machines: {error}");
    }
}

/// Compare what this machine and the one `client` reached say the account
/// holds, when it is one of the account's and it is time. Its failure costs the
/// round nothing.
pub(crate) fn compare(node: &Node, client: &mut PeerClient, now: u64) {
    let device = client.peer_device();
    if !node.store.is_member(&device).unwrap_or(false) {
        return;
    }
    let before = read(&node.home).remove(&device.to_hex());
    if before.is_some_and(|before| !before.is_due(now)) {
        return;
    }
    let found = match look(node, client) {
        Ok(Some(found)) => found,
        Ok(None) => return,
        Err(error) => {
            if !client.is_broken() {
                println!(
                    "{}: could not be compared ({error})",
                    node.machine_name(&device)
                );
            }
            return;
        }
    };
    let found = note(node, &device, found, now);
    if found.seen == 2 {
        println!("{}", line(&node.machine_name(&device), &found));
    }
}

/// Keep what the comparison with `device` found at `now`.
fn note(node: &Node, device: &DeviceId, found: Found, now: u64) -> Found {
    let mut state = read(&node.home);
    let key = device.to_hex();
    let before = state.get(&key).map_or(0, |before| before.seen);
    let found = Found {
        at: now,
        seen: if found.files > 0 { before + 1 } else { 0 },
        ..found
    };
    state.insert(key, found.clone());
    state.retain(|device, _| is_ours(node, device));
    write(&node.home, &state);
    found
}

/// `itsanas compare`: each machine of the account that answers, now.
pub(crate) fn on(node: &Node) -> crate::error::Result<()> {
    let mut met = BTreeSet::from([node.store.device_id()]);
    let mut differ = false;
    for (target, pinned) in crate::rounds::targets(node) {
        if pinned.is_some_and(|device| met.contains(&device)) {
            continue;
        }
        let Ok(mut client) = crate::rounds::connect(node, &target, pinned) else {
            continue;
        };
        let device = client.peer_device();
        if !met.insert(device) || !node.store.is_member(&device)? {
            continue;
        }
        let now = itsanas_discover::now_unix();
        let _ = node.introduce(&mut client, now);
        let machine = node.machine_name(&device);
        let Some(found) = look(node, &mut client)? else {
            say!("{machine}: not at the same point; the next round brings both there.");
            continue;
        };
        let found = note(node, &device, found, now);
        if found.files == 0 {
            say!("{machine}: the same files.");
        } else {
            differ = true;
            say!("{}", line(&machine, &found));
        }
    }
    if met.len() == 1 {
        say!("None of your other machines answered.");
    }
    if differ {
        return Err(crate::error::CliError::Usage(WHAT_TO_DO.to_owned()));
    }
    Ok(())
}

/// Whether a row of the state is about a machine the account still has.
fn is_ours(node: &Node, device: &str) -> bool {
    device
        .parse()
        .is_ok_and(|device: DeviceId| node.store.is_member(&device).unwrap_or(false))
}

/// What differs, or `None` when the two are not to be compared now: one is
/// ahead of the other, or something was written meanwhile.
fn look(node: &Node, client: &mut PeerClient) -> itsanas_net::Result<Option<Found>> {
    let (store, vault) = (&node.store, &node.vault);
    let Some(logs) = compared::logs_now(store, vault)? else {
        return Ok(None);
    };
    let Some(theirs) = client.compare(logs, None)? else {
        return Ok(None);
    };
    let Some(said) = compared::said(store, vault)?.filter(|said| said.logs == logs) else {
        return Ok(None);
    };
    let mine = said.groups();
    let mut found = Found::default();
    let differ: Vec<u8> = (0..=u8::MAX)
        .filter(|group| {
            let at = usize::from(*group);
            mine.get(at) != theirs.groups.get(at)
        })
        .collect();
    found.more = differ.len() > GROUPS_READ;
    for group in differ.into_iter().take(GROUPS_READ) {
        let Some(theirs) = client.compare(logs, Some(group))? else {
            return Ok(None);
        };
        let cut = theirs.rows.len() >= MAX_COMPARED;
        found.more |= cut;
        for path in said.other_than(group.into(), &theirs.rows, cut) {
            found.files += 1;
            found.here += u64::from(said.is_aside(&path));
            if found.names.len() < NAMED {
                found.names.push(path);
            }
        }
    }
    // Something written here since is in neither answer.
    Ok((compared::logs_now(store, vault)? == Some(logs)).then_some(found))
}

/// What is said of a difference with `machine`.
fn line(machine: &str, found: &Found) -> String {
    let which = if found.here == found.files {
        "this machine is the one that is wrong"
    } else if found.here == 0 {
        "this machine shows them as its logs have them"
    } else {
        "each is wrong about some"
    };
    let count = if found.more { "at least " } else { "" };
    format!(
        "{count}{} file(s) are not the same here and on {machine}, though both have the same history ({which}): {}",
        found.files,
        found.names.join(", ")
    )
}

/// The last comparison with each machine of the account, by name. One not met
/// since for so long that it is resting says nothing of today's files.
fn last(node: &Node, now: u64) -> Vec<(String, Found)> {
    let fresh = |found: &Found| now.saturating_sub(found.at) <= itsanas_store::holders::LIVE_FOR;
    read(&node.home)
        .into_iter()
        .filter(|(device, found)| fresh(found) && is_ours(node, device))
        .filter_map(|(device, found)| Some((node.machine_name(&device.parse().ok()?), found)))
        .collect()
}

/// Whether files of the folder wait for the person. The conflict copies of an
/// older version are settled after they answer, not before: what is asked of
/// them is the answer, and it is said elsewhere.
fn waits_for_an_answer(node: &Node) -> bool {
    itsanas_folder::Held::read(node.store.root()).is_some_and(|held| held.answer.is_none())
}

/// What `status` opens with: a line for each machine that shows something else.
pub(crate) fn lines(node: &Node, now: u64) -> String {
    let mut out = String::new();
    let waits = waits_for_an_answer(node);
    for (machine, found) in last(node, now) {
        if found.is_confirmed() && !(waits && found.here == found.files) {
            let _ = writeln!(out, "{}\n", line(&machine, &found));
        }
    }
    out
}

/// The line of `status` that says which machines show the same files.
pub(crate) fn same_line(node: &Node, now: u64) -> String {
    let same: Vec<(String, Found)> = last(node, now)
        .into_iter()
        .filter(|(_, found)| found.files == 0)
        .collect();
    let Some(oldest) = same.iter().map(|(_, found)| found.at).min() else {
        return String::new();
    };
    let names: Vec<&str> = same.iter().map(|(machine, _)| machine.as_str()).collect();
    let age = crate::status::describe_age(now.saturating_sub(oldest));
    format!("  same files      as {} ({age})\n", names.join(", "))
}

/// The same for the page.
pub(crate) fn to_json(node: &Node, now: u64) -> Value {
    let waits = waits_for_an_answer(node);
    let rows = last(node, now).into_iter();
    rows.map(|(machine, found)| {
        let mut row = found.to_json();
        row["machine"] = json!(machine);
        row["confirmed"] = json!(found.is_confirmed() && !(waits && found.here == found.files));
        row
    })
    .collect()
}

#[cfg(test)]
mod tests;
