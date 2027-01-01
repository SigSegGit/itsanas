//! The account's machines in one look: each by its name, when it was last
//! heard from, the version it runs, and whether it waits for its update; and
//! whether the files are safe. The Settings page (`/api/machines`) and
//! `itsanas status` say the same.
//!
//! Read from what this machine already holds, dialling nobody: the names, the
//! versions and each machine's figures travel with the positions
//! (`itsanas_node::places`), and the copies are those `status` counts.

use std::fmt::Write as _;

use itsanas_node::config::format_size;
use itsanas_node::places::totals::Totals;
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

/// A machine silent this long is worth switching on: its copies age.
const SILENT_AFTER: u64 = 7 * 24 * 3600;

/// A disk with less than this left soon takes nothing more.
const NEARLY_FULL: u64 = 2_000_000_000;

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
    /// What it last said it gives and keeps.
    totals: Option<Totals>,
}

impl Machine {
    fn silent(&self, now: u64) -> bool {
        !self.here
            && self
                .seen
                .is_some_and(|seen| now.saturating_sub(seen) >= SILENT_AFTER)
    }

    fn nearly_full(&self) -> bool {
        self.totals
            .and_then(|totals| totals.free)
            .is_some_and(|free| free < NEARLY_FULL)
    }
}

/// The figures of every machine that said some, together.
fn together(machines: &[Machine]) -> Option<Totals> {
    machines
        .iter()
        .filter_map(|machine| machine.totals)
        .reduce(|sum, one| Totals {
            given: sum.given.saturating_add(one.given),
            held: sum.held.saturating_add(one.held),
            own: sum.own.saturating_add(one.own),
            alone: sum.alone.saturating_add(one.alone),
            free: match (sum.free, one.free) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (a, b) => a.or(b),
            },
        })
}

fn figures(totals: Totals) -> Value {
    json!({
        "given": totals.given,
        "held": totals.held,
        "own": totals.own,
        "alone": totals.alone,
        "free": totals.free,
    })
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
fn machines(node: &Node, now: u64) -> crate::error::Result<Vec<Machine>> {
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
    let totals = node.machine_totals()?;
    let mut devices = node.store.members()?;
    devices.retain(|device| *device != me);
    devices.push(me);
    let mut found = Vec::new();
    for device in devices {
        let here = device == me;
        let seen = node.heard(&device, now)?;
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
            totals: totals.get(&device).map(|(totals, _)| *totals),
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
    let machines = machines(node, now)?;
    let together = together(&machines).map(figures);
    let machines: Vec<Value> = machines
        .into_iter()
        .map(|machine| {
            json!({
                "id": machine.id,
                "name": machine.name,
                "here": machine.here,
                "seen": machine.seen,
                "version": machine.version,
                "behind": machine.behind,
                "silent": machine.silent(now),
                "nearlyFull": machine.nearly_full(),
                "totals": machine.totals.map(figures),
            })
        })
        .collect();
    Ok(json!({
        "machines": machines,
        "tended": node.config.tended == itsanas_node::config::Tended::Allowed,
        "tending": crate::tending::to_json(node, now)?,
        "together": together,
        "copies": (coverage.live_chunks > 0).then(|| json!({
            "have": coverage.complete_elsewhere,
            "want": SAFE_COPIES,
        })),
    }))
}

/// What `itsanas status` says of the machines; nothing for an account with
/// this one alone.
pub(crate) fn status_lines(node: &Node, now: u64) -> crate::error::Result<String> {
    let machines = machines(node, now)?;
    if machines.len() < 2 {
        return Ok(String::new());
    }
    let mut out = "\nyour machines\n".to_owned();
    for machine in &machines {
        let _ = writeln!(out, "  {}", line(machine, now));
        if let Some(totals) = machine.totals {
            let full = if machine.nearly_full() {
                ": its disk is nearly full"
            } else {
                ""
            };
            let _ = writeln!(out, "    {}{full}", space(totals));
        }
    }
    if let Some(totals) = together(&machines) {
        let _ = writeln!(out, "  together: {}", space(totals));
    }
    Ok(out)
}

fn space(totals: Totals) -> String {
    let mut words = vec![format!("{} of your files", format_size(totals.own))];
    if totals.given > 0 || totals.held > 0 {
        words.push(format!(
            "{} held for others of {} offered",
            format_size(totals.held),
            format_size(totals.given)
        ));
    }
    if let Some(free) = totals.free {
        words.push(format!("{} free", format_size(free)));
    }
    if totals.alone > 0 {
        words.push(format!(
            "{} on no other machine yet",
            format_size(totals.alone)
        ));
    }
    words.join(", ")
}

fn line(machine: &Machine, now: u64) -> String {
    let when = if machine.here {
        "this machine".to_owned()
    } else {
        machine.seen.map_or_else(
            || "not heard from yet".to_owned(),
            |at| {
                let on = if machine.silent(now) {
                    " (switch it on: its copies age)"
                } else {
                    ""
                };
                format!(
                    "last heard from {}{on}",
                    describe_age(now.saturating_sub(at))
                )
            },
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

    /// A machine heard from a week ago is worth switching on; this one, or
    /// one never heard from, is not said silent. Sabotage: say it at a day.
    #[test]
    fn a_machine_silent_for_a_week_is_said_so() {
        let of = |here: bool, seen: Option<u64>| Machine {
            id: String::new(),
            name: "Pi".to_owned(),
            here,
            seen,
            version: None,
            behind: false,
            totals: None,
        };
        let now = 100 * SILENT_AFTER;
        assert!(of(false, Some(now - SILENT_AFTER)).silent(now));
        assert!(!of(false, Some(now - SILENT_AFTER / 2)).silent(now));
        assert!(!of(true, Some(1)).silent(now));
        assert!(!of(false, None).silent(now));
        assert!(line(&of(false, Some(1)), now).contains("switch it on"));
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
        // What the phone said, it said since.
        let now = itsanas_discover::now_unix();
        let running = env!("CARGO_PKG_VERSION");
        let said = status_lines(&laptop, now).expect("lines");
        assert!(
            said.contains(&format!(
                "Phone: last heard from just now, ITSaNAS {running}\n"
            )),
            "{said}"
        );
        let shown = to_json(&laptop, now).expect("view");
        assert_eq!(shown["machines"][0]["here"], true, "{shown}");
        assert_eq!(shown["machines"][1]["name"], "Phone", "{shown}");
        assert_eq!(shown["machines"][1]["version"], running, "{shown}");
        assert_eq!(shown["machines"][1]["behind"], false, "{shown}");
        assert_eq!(shown["copies"], Value::Null, "nothing stored yet");

        // What each gives and keeps, and the account's sum.
        assert_eq!(shown["together"], Value::Null, "{shown}");
        let has = |given: u64, own: u64, free: u64| Totals {
            given,
            held: 1_000_000_000,
            own,
            alone: 0,
            free: Some(free),
        };
        let gb = 1_000_000_000;
        phone.say_totals(has(0, 3 * gb, gb), now).expect("say");
        laptop
            .say_totals(has(50 * gb, 4 * gb, 90 * gb), now)
            .expect("say");
        laptop
            .take_places(&phone.place_rows().expect("rows"))
            .expect("take");
        let shown = to_json(&laptop, now).expect("view");
        assert_eq!(shown["machines"][1]["totals"]["own"], 3 * gb, "{shown}");
        assert_eq!(shown["machines"][1]["nearlyFull"], true, "{shown}");
        assert_eq!(shown["machines"][0]["nearlyFull"], false, "{shown}");
        assert_eq!(shown["together"]["own"], 7 * gb, "{shown}");
        assert_eq!(shown["together"]["free"], 91 * gb, "{shown}");
        let said = status_lines(&laptop, now).expect("lines");
        assert!(said.contains(": its disk is nearly full\n"), "{said}");
        assert!(said.contains("  together: "), "{said}");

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
