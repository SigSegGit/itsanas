//! `itsanas rewind` and the Settings section "Go back to a date"
//! (`/api/rewind`): a folder or the whole account as it was at a time. What
//! changed is read from the account's log ([`itsanas_store::rewind`]); what is
//! no longer on this machine is fetched from the others as it is put back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use itsanas_crypto::DeviceId;
use itsanas_folder::Undoing;
use itsanas_node::config::format_size;
use itsanas_store::rewind::{Returned, Since};
use itsanas_store::sharing::Shares;
use itsanas_store::{Changed, Rewind};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// The days what is taken away stays in the trash, whatever the machine's own
/// rule for deletes: nobody deleted it.
const TRASH_DAYS: u64 = 30;
/// How long one stretch lasts: the page draws how far it is between two, and
/// waits no longer for an answer than for any other.
const STRETCH: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
/// The most files written at a time, and fetched before they are.
const AT_ONCE: usize = 256;
/// The most of them fetched before they are written.
const BYTES_AT_ONCE: u64 = 256 << 20;
/// The most files listed one by one: a page draws no more in a glance.
const LISTED: usize = 200;

/// What to go back on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wanted<'a> {
    /// A folder; empty for the whole account.
    pub folder: &'a str,
    /// Since when.
    pub at: u64,
    /// What one machine did alone, by its name or its id; empty for all.
    pub by: &'a str,
}

/// The machine of the account that `typed` names: one that wrote something,
/// withdrawn or not.
fn machine(node: &Node, typed: &str) -> Result<DeviceId, Failure> {
    let listed = writers(node)?;
    let typed = typed.trim();
    let called = listed
        .iter()
        .filter(|(_, name)| name.eq_ignore_ascii_case(typed));
    if let [(device, _)] = called.collect::<Vec<_>>()[..] {
        return Ok(*device);
    }
    let device = crate::device_command::resolve_device(typed, &listed)
        .map_err(|error| Failure::Usage(error.to_string()))?;
    if listed.iter().any(|(known, _)| *known == device) {
        return Ok(device);
    }
    Err(Failure::Usage(
        "That machine wrote nothing in this account.".to_owned(),
    ))
}

/// The machines whose log is here, each with its name.
fn writers(node: &Node) -> Result<Vec<(DeviceId, String)>, Failure> {
    let names = node.machine_names()?;
    let heads = node.vault.heads_for(node.store.owner())?.into_iter();
    let all: BTreeSet<_> = heads
        .map(|(device, _, _)| device)
        .chain([node.store.device_id()])
        .collect();
    Ok(all
        .into_iter()
        .map(|device| {
            let name = names.get(&device).cloned();
            (device, name.unwrap_or_else(|| device.short()))
        })
        .collect())
}

/// What changed since `at`, and the folders shared with another account, which
/// going back leaves alone: it would change that account's files too.
struct Look {
    changes: Rewind,
    apart: Vec<String>,
}

/// Whether `path` is `place`, or in it.
pub(crate) fn is_under(path: &str, place: &str) -> bool {
    path.strip_prefix(place)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The folders shared with another account in `folder`, but for one it is in.
pub(crate) fn shared_in(node: &Node, folder: &str) -> Result<Vec<String>, Failure> {
    Ok(Shares::read(&node.store, &node.vault)?
        .standing()
        .map(|share| share.folder.clone())
        .filter(|shared| {
            !is_under(folder, shared) && (folder.is_empty() || is_under(shared, folder))
        })
        .collect())
}

fn look(node: &Node, wanted: Wanted<'_>) -> Result<Look, Failure> {
    let Wanted { folder, at, by } = wanted;
    let folder = folder.trim().trim_matches('/').replace('\\', "/");
    let apart = shared_in(node, &folder)?;
    let covers = |path: &str| {
        (folder.is_empty() || is_under(path, &folder))
            && !apart.iter().any(|apart| is_under(path, apart))
    };
    if !by.is_empty() {
        let by = machine(node, by)?;
        let changes = itsanas_store::changed_by(&node.store, &node.vault, by, at, covers)?;
        return Ok(Look { changes, apart });
    }
    let changes = itsanas_store::changed_since(&node.store, &node.vault, at, covers)?;
    if changes.had == 0 {
        // Every file of today would go to the trash for a date typed wrong.
        return Err(Failure::Usage(
            "Nothing was there at that time: choose a later date, or another folder.".to_owned(),
        ));
    }
    Ok(Look { changes, apart })
}

/// What is not here of what it was, in bytes, about: a file partly here counts
/// whole.
fn away(node: &Node, changed: &[Changed]) -> u64 {
    let absent = |one: &&Changed| one.lacking(&node.store).next().is_some();
    changed.iter().filter(absent).map(|one| one.size).sum()
}

pub(crate) fn to_json(node: &Node, wanted: Wanted<'_>) -> Result<Value, Failure> {
    let look = look(node, wanted)?;
    let machines: Vec<Value> = writers(node)?
        .into_iter()
        .map(|(device, name)| json!({"id": device.to_hex(), "name": name}))
        .collect();
    let changed = &look.changes.changed;
    let count = |since: Since| changed.iter().filter(|one| one.since == since).count();
    let files: Vec<Value> = changed
        .iter()
        .take(LISTED)
        .map(|one| json!({"path": one.path, "since": one.since.as_str(), "size": one.size}))
        .collect();
    Ok(json!({
        "had": look.changes.had,
        "edited": count(Since::Edited),
        "deleted": count(Since::Deleted),
        "moved": count(Since::Moved),
        "added": count(Since::Added),
        "away": away(node, changed),
        "apart": look.apart,
        "files": files,
        "machines": machines,
    }))
}

/// Put what is `wanted` back as it was for one [`STRETCH`]: `left` files are
/// still to do. Asked again, it goes on from there.
pub(crate) fn go(node: &Node, wanted: Wanted<'_>, added: bool) -> Result<Value, Failure> {
    let look = look(node, wanted)?;
    let mut chosen: Vec<&Changed> = look
        .changes
        .changed
        .iter()
        .filter(|one| added || one.since != Since::Added)
        .collect();
    let needed = away(node, &look.changes.changed);
    let free = fs4::available_space(&node.home).unwrap_or(u64::MAX);
    if needed >= free {
        return Err(Failure::Usage(format!(
            "What these files were takes {} and this machine has {} free: do it from a larger one, or one folder at a time.",
            format_size(needed),
            format_size(free)
        )));
    }
    // What is here first: a machine that is off keeps none of it waiting. What
    // goes to the trash last.
    chosen.sort_by_cached_key(|one| {
        let absent = one.lacking(&node.store).next().is_some();
        (takes_away(one), absent, one.since)
    });
    let done = write_back(node, &chosen, Instant::now() + STRETCH)?;
    let left = chosen.len() - done.back - done.trashed;
    if left == 0 && wanted.folder.trim().is_empty() {
        for rush in crate::elsewhere::waiting(&node.home) {
            if wanted.at <= rush.since
                && (wanted.by.is_empty() || machine(node, wanted.by)?.to_hex() == rush.by)
            {
                // Undone: that is its answer. Not written, it is asked again.
                let now = itsanas_store::now_unix();
                let _ = crate::elsewhere::answered(&node.home, &rush.by, now);
            }
        }
    }
    Ok(json!({
        "back": done.back,
        "trashed": done.trashed,
        "left": left,
    }))
}

/// Put back the files of `undoing`, each as it was at its time, whatever else
/// changed since. Those it could not stay in it.
pub(crate) fn undo(node: &Node, undoing: &mut Undoing) -> Result<Returned, Failure> {
    let mut all = Returned::default();
    // One the person wrote after asking is theirs, not what they undid.
    let asked = undoing.asked;
    let mut times: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    for (path, at) in &undoing.paths {
        let since = node.store.stat(path)?.map_or(0, |now| now.modified_unix);
        if since <= asked {
            times.entry(*at).or_default().insert(path.clone());
        }
    }
    let mut left = BTreeMap::new();
    for (at, paths) in times {
        let look = || {
            let ours = |path: &str| paths.contains(path);
            itsanas_store::changed_since(&node.store, &node.vault, at, ours)
        };
        let found = look()?;
        let chosen: Vec<&Changed> = found.changed.iter().collect();
        let hour = Instant::now() + Duration::from_secs(3600);
        let some = write_back(node, &chosen, hour)?;
        all.back += some.back;
        all.trashed += some.trashed;
        if some.back + some.trashed < chosen.len() {
            left.extend(look()?.changed.into_iter().map(|one| (one.path, at)));
        }
    }
    all.left = left.len();
    undoing.paths = left;
    Ok(all)
}

/// Make `chosen` what they were, until `until`.
fn write_back(node: &Node, chosen: &[&Changed], until: Instant) -> Result<Returned, Failure> {
    let mut done = Returned::default();
    let mut silent = BTreeSet::new();
    let mut at = 0;
    while at < chosen.len() && Instant::now() < until {
        // A moved file leaves its new name once it is back under the old one,
        // never while that waits for a machine.
        if done.left > 0 && chosen[at].since == Since::Moved {
            at += 1;
            continue;
        }
        let mut bytes = 0;
        let mut end = at;
        while end < chosen.len()
            && end - at < AT_ONCE
            && takes_away(chosen[end]) == takes_away(chosen[at])
            && (end == at || bytes + chosen[end].size <= BYTES_AT_ONCE)
        {
            bytes += chosen[end].size;
            end += 1;
        }
        let batch = &chosen[at..end];
        bring_here(node, batch, &mut silent);
        let some = itsanas_store::go_back(&node.store, &node.vault, batch, TRASH_DAYS)?;
        done.back += some.back;
        done.trashed += some.trashed;
        done.left += some.left;
        at = end;
    }
    Ok(done)
}

fn takes_away(one: &Changed) -> bool {
    matches!(one.since, Since::Moved | Since::Added)
}

/// Fetch what `batch` was from the machines of the account, then from the hosts,
/// until nothing lacks. One that does not answer is not an error: what still
/// lacks is left as it is, and it joins the `silent`, not dialled again.
fn bring_here(node: &Node, batch: &[&Changed], silent: &mut BTreeSet<String>) {
    let lacking = || {
        let chunks = batch.iter().flat_map(|one| one.lacking(&node.store));
        chunks.collect::<BTreeSet<_>>()
    };
    if lacking().is_empty() {
        return;
    }
    let mut asked = BTreeSet::new();
    for targets in [
        crate::syncing::account_targets as fn(&Node, Option<&str>) -> _,
        |node, _| crate::files::host_targets(node),
    ] {
        for (target, pinned) in targets(node, None) {
            let chunks: Vec<_> = lacking().into_iter().collect();
            if chunks.is_empty() {
                return;
            }
            if silent.contains(&target) || !asked.insert(target.clone()) {
                continue;
            }
            let owner = node.store.owner();
            let met = crate::syncing::connect_peer(target.as_str(), &node.device, owner, pinned);
            if let Ok(mut client) = met {
                let _ = node.introduce(&mut client, itsanas_discover::now_unix());
                let _ = itsanas_net::session::fetch_lacking(&node.store, &mut client, &chunks);
            } else {
                silent.insert(target);
            }
        }
    }
}

/// A moment typed by a person: how long ago, or a date, UTC.
fn moment(text: &str, now: u64) -> Option<u64> {
    let text = text.trim();
    if let Some(ago) = crate::control::seconds_in(text) {
        return now.checked_sub(ago).filter(|_| ago > 0);
    }
    let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "0:0"));
    let numbers = |text: &str, by: char| -> Option<Vec<i64>> {
        text.split(by).map(|part| part.parse().ok()).collect()
    };
    let (date, time) = (numbers(date, '-')?, numbers(time, ':')?);
    let ([year, month, day], [hour, minute]) = (date.as_slice(), time.as_slice()) else {
        return None;
    };
    if !(0..24).contains(hour) || !(0..60).contains(minute) {
        return None;
    }
    let day = itsanas_store::gallery::day_of(*year, *month, *day)?;
    u64::try_from(day * 86_400 + hour * 3600 + minute * 60)
        .ok()
        .filter(|at| *at < now)
}

fn at(when: &str) -> crate::error::Result<u64> {
    moment(when, itsanas_store::now_unix()).ok_or_else(|| {
        crate::error::CliError::Usage(format!(
            "`{when}` is no moment in the past: say 30m, 2h or 3d, or a date such as `2026-05-31 14:00`, UTC"
        ))
    })
}

/// `itsanas rewind WHEN FOLDER`: what going back would do.
pub(crate) fn preview(node: &Node, when: &str, folder: &str, by: &str) -> crate::error::Result<()> {
    let at = at(when)?;
    let look = look(node, Wanted { folder, at, by })
        .map_err(|failure| crate::error::CliError::Usage(failure.message()))?;
    crate::terminal::say_on!("{}", render(&look, away(node, &look.changes.changed)));
    Ok(())
}

/// `itsanas rewind WHEN FOLDER --apply`, a stretch at a time, each by the
/// daemon while one holds the store.
pub(crate) fn apply(
    home: &Path,
    when: &str,
    (folder, by): (&str, &str),
    added: bool,
) -> crate::error::Result<()> {
    let at = at(when)?.to_string();
    let added = added.to_string();
    let form = [
        ("at", &*at),
        ("folder", folder),
        ("by", by),
        ("added", &*added),
    ];
    let ask = crate::desk::Ask::new("rewind.go", &form);
    let mut opened = None;
    let (mut back, mut trashed) = (0, 0);
    loop {
        let done = crate::desk::shown_on(home, &mut opened, &ask)?;
        let of = |key: &str| done[key].as_u64().unwrap_or(0);
        back += of("back");
        trashed += of("trashed");
        if of("left") > 0 && of("back") + of("trashed") > 0 {
            println!("{} files done, {} to go", back + trashed, of("left"));
            continue;
        }
        println!("Files as they were again: {back}. In the trash: {trashed}.");
        if of("left") > 0 {
            println!(
                "Not done: {}. No machine that answered holds what they were; try again when the others are on.",
                of("left")
            );
        }
        return Ok(());
    }
}

fn render(look: &Look, away: u64) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for one in &look.changes.changed {
        let since = one.since.as_str();
        let _ = writeln!(
            text,
            "{since:>8}  {:>10}  {}",
            format_size(one.size),
            one.path
        );
    }
    if look.changes.changed.is_empty() {
        let _ = writeln!(text, "Nothing changed since: {} files.", look.changes.had);
    } else {
        text.push_str("`--apply` makes them what they were; `--added-too` puts the added ones in the trash.\n");
    }
    if away > 0 {
        let _ = writeln!(
            text,
            "{} comes from your other machines.",
            format_size(away)
        );
    }
    if !look.apart.is_empty() {
        let _ = writeln!(
            text,
            "Shared with another account, left as they are unless named: {}",
            look.apart.join(", ")
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Wanted, moment};
    use crate::node::Node;
    use itsanas_store::sharing::{self, Share, ShareId, Side};

    fn after(at: u64) {
        while itsanas_store::now_unix() <= at {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The whole account goes back but for the folders shared with another,
    /// which go back named, and the files added since, which go when asked; a
    /// time before everything is refused rather than emptying the account.
    /// Sabotages: `apart` is empty; `had` is not looked at; `added` is not.
    #[test]
    fn red_team_going_back_leaves_what_is_shared_and_what_is_new() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        let start = itsanas_store::now_unix();
        after(start);
        let put = |path: &str, text: &str| {
            node.store.write_file(path, text.as_bytes()).expect("write");
        };
        let read = |path: &str| node.store.read_file(path).expect("read").expect("there");
        put("notes/a.txt", "first");
        put("ours/b.txt", "first");
        let share = Share {
            id: ShareId::random().expect("random"),
            side: Side::Gives,
            account: itsanas_crypto::UserKeys::derive(&itsanas_crypto::MasterSecret::from_bytes(
                [9; 32],
            ))
            .user_id(),
            name: "alex".to_owned(),
            folder: "ours".to_owned(),
            may_edit: true,
            stands: true,
        };
        sharing::agree(&node.store, &node.vault, &share).expect("agree");
        let at = itsanas_store::now_unix();
        after(at);
        put("notes/a.txt", "second");
        put("ours/b.txt", "second");
        put("notes/new.txt", "new");

        let wanted = |folder, at| Wanted { folder, at, by: "" };
        let to_json = |folder, at| super::to_json(&node, wanted(folder, at));
        let go = |folder, at, added| super::go(&node, wanted(folder, at), added);
        let shown = to_json("", at).expect("look");
        assert_eq!(shown["edited"], 1, "{shown}");
        assert_eq!(shown["added"], 1, "{shown}");
        assert_eq!(shown["apart"][0], "ours", "{shown}");
        let done = go("", at, false).expect("back");
        assert_eq!((&done["back"], &done["left"]), (&1.into(), &0.into()));
        assert_eq!(read("notes/a.txt"), b"first");
        assert_eq!(read("ours/b.txt"), b"second", "another account's changed");
        let hidden = |path: &str| {
            let trash = itsanas_store::deletion::shared(&node.store, &node.vault);
            trash.expect("trash").contains_key(path)
        };
        assert!(!hidden("notes/new.txt"));
        go("notes/", at, true).expect("back");
        assert!(hidden("notes/new.txt"));
        go("ours", at, false).expect("back");
        assert_eq!(read("ours/b.txt"), b"first");
        let refused = to_json("", start - 1).expect_err("before everything");
        assert!(refused.message().starts_with("Nothing was there"));
    }

    #[test]
    fn a_moment_is_how_long_ago_or_a_date() {
        let now = 1_780_000_000;
        assert_eq!(moment("2h", now), Some(now - 7200));
        assert_eq!(moment("2026-05-01", now), Some(1_777_593_600));
        assert_eq!(moment("2026-05-01 14:30", now), Some(1_777_645_800));
        for wrong in [
            "",
            "0",
            "2099-01-01",
            "2026-02-30",
            "2026-05-01 25:00",
            "soon",
        ] {
            assert_eq!(moment(wrong, now), None, "{wrong}");
        }
    }
}
