//! The account's machines in one look: each by its name, when it was last
//! heard from, the version it runs, and whether it waits for its update; and
//! whether the files are safe. The Settings page (`/api/machines`) and
//! `itsanas status` say the same.
//!
//! Read from what this machine already holds, dialling nobody: the names and
//! the versions travel with the positions (`itsanas_node::places`), and the
//! copies are those `status` counts.

use std::fmt::Write as _;

use itsanas_release::Version;
use serde_json::{Value, json};

use crate::SAFE_COPIES;
use crate::failure::Failure;
use crate::node::Node;
use crate::status::describe_age;

/// A machine heard from this long after this one began to say its own version
/// has met it since, and would have said its own if it were as new. Before
/// that, nothing is said of it: on the day a household updates, each machine
/// would call the others old until it has met them.
const MET_SINCE: u64 = 3600;

/// One machine of the account.
#[derive(Debug, PartialEq, Eq)]
struct Machine {
    id: String,
    name: String,
    here: bool,
    seen: Option<u64>,
    version: Option<String>,
    /// It runs an older version than another machine, or than the newest
    /// release this one has heard of.
    behind: bool,
}

/// Whether a machine waits for its update: `said` is the version it gave,
/// `newest` the newest known here, `seen` when it was last heard from and
/// `since` when this machine began to say its own.
fn behind(said: Option<Version>, newest: Version, seen: Option<u64>, since: u64) -> bool {
    match said {
        Some(version) => version < newest,
        // Versions are said since 0.1.32: heard from, and silent on it.
        None => seen.is_some_and(|seen| seen > since.saturating_add(MET_SINCE)),
    }
}

/// This machine first, then the others by name.
fn machines(node: &Node) -> crate::error::Result<Vec<Machine>> {
    let me = node.store.device_id();
    let said = node.machine_versions()?;
    let of = |text: &str| Version::parse(text).ok();
    let newest = said
        .values()
        .filter_map(|(version, _)| of(version))
        .chain(crate::update::notice_version(&node.home))
        .max()
        .unwrap_or_else(Version::running);
    let since = said.get(&me).map_or(0, |(_, since)| *since);
    let names = node.machine_names()?;
    let mut devices = node.store.members()?;
    devices.retain(|device| *device != me);
    devices.push(me);
    let mut found = Vec::new();
    for device in devices {
        let here = device == me;
        let seen = node.store.last_seen(&device)?;
        let version = said.get(&device).map(|(version, _)| version.clone());
        let parsed = version.as_deref().and_then(of);
        found.push(Machine {
            id: device.to_string(),
            name: names
                .get(&device)
                .cloned()
                .unwrap_or_else(|| device.short()),
            here,
            seen,
            behind: behind(parsed, newest, seen, since),
            version,
        });
    }
    found.sort_by(|a, b| b.here.cmp(&a.here).then(a.name.cmp(&b.name)));
    Ok(found)
}

/// The view, for the page: the machines, and the copies the account has
/// elsewhere of those it wants (`null` with nothing stored).
///
/// # Errors
///
/// If the versions, the roster or the index cannot be read.
pub fn to_json(node: &Node, now: u64) -> Result<Value, Failure> {
    let coverage = node.store.coverage(now)?;
    let machines: Vec<Value> = machines(node)?
        .into_iter()
        .map(|machine| {
            json!({
                "id": machine.id,
                "name": machine.name,
                "here": machine.here,
                "seen": machine.seen,
                "version": machine.version,
                "behind": machine.behind,
            })
        })
        .collect();
    Ok(json!({
        "machines": machines,
        "copies": (coverage.live_chunks > 0).then(|| json!({
            "have": coverage.complete_elsewhere,
            "want": SAFE_COPIES,
        })),
    }))
}

/// What `itsanas status` says of the machines; nothing for an account with
/// this one alone.
pub(crate) fn status_lines(node: &Node, now: u64) -> crate::error::Result<String> {
    let machines = machines(node)?;
    if machines.len() < 2 {
        return Ok(String::new());
    }
    let mut out = "\nyour machines\n".to_owned();
    for machine in machines {
        let _ = writeln!(out, "  {}", line(&machine, now));
    }
    Ok(out)
}

fn line(machine: &Machine, now: u64) -> String {
    let when = if machine.here {
        "this machine".to_owned()
    } else {
        machine.seen.map_or_else(
            || "not heard from yet".to_owned(),
            |at| format!("last heard from {}", describe_age(now.saturating_sub(at))),
        )
    };
    let runs = match (&machine.version, machine.behind) {
        (Some(version), false) => format!(", ITSaNAS {version}"),
        (Some(version), true) => format!(", ITSaNAS {version}: update it when you can"),
        (None, true) => ", an older ITSaNAS: update it when you can".to_owned(),
        (None, false) => String::new(),
    };
    format!("{}: {when}{runs}", machine.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    /// A machine is marked when it said an older version, or was met since
    /// this one says its own and said none; never one not met since.
    /// Sabotage: mark every machine that said nothing.
    #[test]
    fn red_team_a_machine_not_met_since_the_update_is_not_called_old() {
        let new = version("0.2.0");
        assert!(behind(Some(version("0.1.31")), new, None, 1_000));
        assert!(!behind(Some(new), new, None, 1_000));
        assert!(!behind(None, new, None, 1_000), "never heard from");
        assert!(!behind(None, new, Some(900), 1_000), "not met since");
        assert!(!behind(None, new, Some(1_060), 1_000), "the same round");
        assert!(behind(None, new, Some(1_000 + 2 * MET_SINCE), 1_000));
    }

    fn sibling(dir: &std::path::Path, of: &Node, name: &str) -> Node {
        let now = itsanas_discover::now_unix();
        let phrase = of.user.master().to_recovery_phrase().expect("phrase");
        let node = Node::restore(
            &dir.join(name),
            crate::testing::PASSPHRASE,
            "camille",
            &phrase,
        )
        .expect("restore");
        of.admit_roster(&[node.claim_bytes(now)]).expect("admit");
        node.admit_roster(&[of.claim_bytes(now)]).expect("admit");
        node
    }

    /// Two machines, one never met: what the page and `status` say of each,
    /// and that nothing is said to an account with one machine. Sabotage:
    /// leave out the machine not heard from.
    #[test]
    fn the_overview_names_each_machine_with_its_version_and_when_it_was_heard() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (laptop, _) = Node::create(
            &dir.path().join("laptop"),
            crate::testing::PASSPHRASE,
            "camille",
        )
        .expect("create");
        let now = itsanas_discover::now_unix();
        assert_eq!(status_lines(&laptop, now).expect("lines"), "");
        let phone = sibling(dir.path(), &laptop, "phone");
        let phone_id = phone.store.device_id();
        laptop.name_machine(&phone_id, "Phone").expect("name");
        let said = status_lines(&laptop, now).expect("lines");
        assert!(said.contains("Phone: not heard from yet\n"), "{said}");

        laptop
            .take_places(&phone.place_rows().expect("rows"))
            .expect("take");
        let running = env!("CARGO_PKG_VERSION");
        let said = status_lines(&laptop, now).expect("lines");
        assert!(
            said.contains(&format!("Phone: not heard from yet, ITSaNAS {running}\n")),
            "{said}"
        );
        let shown = to_json(&laptop, now).expect("view");
        assert_eq!(shown["machines"][0]["here"], true, "{shown}");
        assert_eq!(shown["machines"][1]["name"], "Phone", "{shown}");
        assert_eq!(shown["machines"][1]["version"], running, "{shown}");
        assert_eq!(shown["machines"][1]["behind"], false, "{shown}");
        assert_eq!(shown["copies"], Value::Null, "nothing stored yet");

        // A newer release this machine has heard of: both wait for it.
        std::fs::write(laptop.home.join(crate::update::NOTICE_FILE), "99.0.0\n").expect("notice");
        let said = status_lines(&laptop, now).expect("lines");
        assert_eq!(
            said.matches(": update it when you can").count(),
            2,
            "{said}"
        );
    }
}
