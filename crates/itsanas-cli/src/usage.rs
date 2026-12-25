//! What this machine holds for others against its pledge, and what its account
//! keeps against what it may: `itsanas space --brief`, the lines the three
//! trays show, and the `usage` field of the Settings page.
//!
//! Read from the home's `usage.state`, which the last round wrote: no store,
//! no passphrase, so it answers while the daemon holds the store.

use std::path::Path;

use itsanas_node::Node;
use itsanas_node::config::format_size;
use itsanas_node::node::Usage;

/// "1 other account", "3 other accounts".
pub(crate) fn other_accounts(count: u64) -> String {
    if count == 1 {
        "1 other account".to_owned()
    } else {
        format!("{count} other accounts")
    }
}

fn percent(part: u64, whole: u64) -> u64 {
    if whole == 0 {
        0
    } else {
        u64::try_from(u128::from(part) * 100 / u128::from(whole)).unwrap_or(u64::MAX)
    }
}

/// The two lines a person reads: what this machine hosts, then what the
/// account keeps.
pub(crate) fn lines(usage: &Usage) -> [String; 2] {
    let hosting = if usage.pledged == 0 && usage.held_for_others == 0 {
        "Offering no space to others".to_owned()
    } else if usage.pledged == 0 {
        format!(
            "Holding {} for {}, offering no more space",
            format_size(usage.held_for_others),
            other_accounts(usage.accounts_hosted)
        )
    } else {
        format!(
            "Hosting {} for {}, of {} offered ({} %)",
            format_size(usage.held_for_others),
            other_accounts(usage.accounts_hosted),
            format_size(usage.pledged),
            percent(usage.held_for_others, usage.pledged)
        )
    };
    let own = format!(
        "Your files: {} of {} this account may use ({} %)",
        format_size(usage.own_used),
        format_size(usage.own_allowed),
        percent(usage.own_used, usage.own_allowed)
    );
    [hosting, own]
}

/// What `space --brief` prints: the two lines, or nothing before the first
/// round has written them.
pub(crate) fn brief_text(home: &Path) -> String {
    Node::usage(home).map_or_else(String::new, |usage| {
        let [hosting, own] = lines(&usage);
        format!("{hosting}\n{own}\n")
    })
}

/// The same lines under `itsanas space`'s "this machine", indented.
pub(crate) fn indented(home: &Path) -> String {
    use std::fmt::Write as _;
    brief_text(home)
        .lines()
        .fold(String::new(), |mut out, line| {
            let _ = writeln!(out, "  {line}");
            out
        })
}

/// `itsanas space --brief`. Opens no store and asks no passphrase.
pub(crate) fn print_brief(home: &Path) {
    print!("{}", brief_text(home));
}

/// The `usage` field of the Settings state, already serialized: `null` before
/// the first round.
pub(crate) fn json(home: &Path) -> String {
    // What others give this account is counted once per copy in what it may
    // keep, and twice in what it takes elsewhere.
    let given = itsanas_node::rooms::earned(home, itsanas_discover::now_unix()).saturating_mul(2);
    written(Node::usage(home), given)
}

fn written(usage: Option<Usage>, given: u64) -> String {
    usage.map_or_else(
        || "null".to_owned(),
        |usage| {
            serde_json::json!({
                "pledged": usage.pledged,
                "heldForOthers": usage.held_for_others,
                "accountsHosted": usage.accounts_hosted,
                "ownUsed": usage.own_used,
                "ownAllowed": usage.own_allowed,
                "accountPledged": usage.account_pledged,
                "roomGiven": given,
            })
            .to_string()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Node as CliNode;
    use crate::testing::PASSPHRASE;

    /// `space --brief` says nothing before a round, then the two lines the
    /// round wrote, with the store still held by the open node: what a tray
    /// reads while the daemon runs. Sabotage: `brief_text` returns nothing.
    #[test]
    fn red_team_the_brief_lines_read_back_and_say_nothing_without_a_file() {
        let dir = tempfile::tempdir().expect("dir");
        let (mut node, _) =
            CliNode::create(&dir.path().join("home"), PASSPHRASE, "camille").expect("create");
        assert_eq!(brief_text(&node.home), "", "a figure before any round");
        node.config.contribute = true;
        node.config.pledge_bytes = 50_000_000_000;
        node.bound_writes().expect("bound");
        let text = brief_text(&node.home);
        let mut said = text.lines();
        assert!(
            said.next()
                .is_some_and(|line| line.starts_with("Hosting 0 B for 0 other accounts, of ")),
            "{text}"
        );
        assert!(
            said.next()
                .is_some_and(|line| line.starts_with("Your files: ")),
            "{text}"
        );
        assert_eq!(said.next(), None, "{text}");
    }

    /// A machine that offers nothing says so, not "0 %" of nothing.
    #[test]
    fn a_machine_offering_nothing_says_so_not_zero_percent() {
        let usage = Usage {
            own_used: 1_000,
            own_allowed: 4_000,
            ..Usage::default()
        };
        let [hosting, own] = lines(&usage);
        assert_eq!(hosting, "Offering no space to others");
        assert!(own.ends_with("(25 %)"), "{own}");
        let held = Usage {
            held_for_others: 2_000,
            accounts_hosted: 1,
            ..usage
        };
        assert!(
            lines(&held)[0].contains("for 1 other account,"),
            "{:?}",
            lines(&held)
        );
        assert_eq!(written(None, 0), "null");
        assert!(written(Some(held), 7).contains("\"accountsHosted\":1"));
    }
}
