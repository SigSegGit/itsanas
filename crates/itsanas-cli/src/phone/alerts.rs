//! The phone's own notification for a promise to others it no longer keeps:
//! another machine that changed many files at once, its vault refuses writes, its disk no longer holds its pledge, or its disk
//! is nearly full. Said when it starts, and again every 12 hours while it
//! lasts; the line on the Files screen alone went unseen (field report
//! 2026-12-06).

use std::path::Path;

use itsanas_node::Node;

use crate::shell::Answer;

/// Beside the node: the kind last said and when, `KIND SECONDS`.
const ALERTED: &str = "alerted";

/// Still wrong this long after it was said: said again.
pub const REMIND_AFTER: u64 = 12 * 3600;

/// What is wrong now, the worst first, or `None`.
fn kind(node: &Node) -> Option<&'static str> {
    if !crate::elsewhere::waiting(&node.home).is_empty() {
        Some("changed")
    } else if crate::vault_refuses(node).is_some() {
        Some("unwritable")
    } else if itsanas_node::pledges::pledge_that_fits(&node.home).is_some() {
        Some("short")
    } else if itsanas_node::pledges::low_on_disk(&node.home).is_some() {
        Some("lowdisk")
    } else {
        None
    }
}

/// Whether `kind` must be said now, recording it when it is: when it starts,
/// when it changes, and every [`REMIND_AFTER`] while it lasts. Nothing wrong
/// forgets the last one, so the next trouble is said at once.
pub(crate) fn due(home: &Path, now: u64, kind: Option<&str>) -> Option<String> {
    let path = home.join(ALERTED);
    let Some(kind) = kind else {
        let _ = std::fs::remove_file(&path);
        return None;
    };
    let last = std::fs::read_to_string(&path).unwrap_or_default();
    let mut words = last.split_whitespace();
    let said_lately = words.next() == Some(kind)
        && words
            .next()
            .and_then(|at| at.parse::<u64>().ok())
            .is_some_and(|at| now.saturating_sub(at) < REMIND_AFTER);
    if said_lately {
        return None;
    }
    // Not recorded, said again next round: better twice than never.
    let _ = std::fs::write(&path, format!("{kind} {now}\n"));
    Some(kind.to_owned())
}

/// What the phone's service puts in notifications, each said once here and so
/// not again: `alert`, a kind of trouble or null; `silent`, the machines of the
/// account unheard since the last time; `offers`, the folders other accounts
/// offer since then.
pub fn alert_due(node: &Node, now: u64) -> Answer {
    Ok(serde_json::json!({
        "alert": due(&node.home, now, kind(node)),
        "silent": crate::unseen::silences_due(node, now),
        "offers": crate::sharing::offered::fresh(node)?,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Said when it starts, not every round, again after 12 hours, at once
    /// for another kind, and at once again after it was fixed. Sabotage:
    /// never say it again while it lasts; never forget it once fixed.
    #[test]
    fn red_team_a_broken_promise_is_said_when_it_starts_and_every_12_hours() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let now = 1_000_000;
        assert_eq!(due(home, now, Some("short")).as_deref(), Some("short"));
        assert_eq!(
            due(home, now + 600, Some("short")),
            None,
            "said every round"
        );
        assert_eq!(
            due(home, now + REMIND_AFTER, Some("short")).as_deref(),
            Some("short"),
            "never said again while it lasts: one missed notification and it goes unseen"
        );
        assert_eq!(
            due(home, now + REMIND_AFTER + 60, Some("unwritable")).as_deref(),
            Some("unwritable"),
            "a worse trouble waits for the reminder of the last one"
        );
        assert_eq!(due(home, now + REMIND_AFTER + 120, None), None);
        assert_eq!(
            due(home, now + REMIND_AFTER + 180, Some("unwritable")).as_deref(),
            Some("unwritable"),
            "a trouble back after it was fixed is not said"
        );
    }
}
