//! A machine of the account the coordinator has not heard from for more than
//! [`itsanas_policy::SILENT_AFTER`]:
//! what it wrote since is on that machine alone, and the other machines'
//! icons must not stay green over it. `status` names it; the icon is orange.

use itsanas_crypto::DeviceId;
use itsanas_node::node::Listed;

use crate::node::Node;

/// How long a machine of the account may go unheard before it is said, in
/// seconds: [`itsanas_policy::SILENT_AFTER`], thirty hours, since a phone on
/// mobile data rounds once a day.
pub(crate) const UNSEEN_AFTER: u64 = itsanas_policy::SILENT_AFTER.as_secs();

/// The machines among `listed` (as listed at `at`) other than `me` that no
/// one has heard from for more than [`UNSEEN_AFTER`] at `now`, with how long,
/// in seconds, the longest first. One the coordinator never heard is left
/// out: there is no date to age.
pub(crate) fn unseen(listed: &[Listed], at: u64, me: DeviceId, now: u64) -> Vec<(DeviceId, u64)> {
    let mut found: Vec<(DeviceId, u64)> = listed
        .iter()
        .filter(|row| row.device != me)
        .filter_map(|row| {
            let silent = row.silent_for?.saturating_add(now.saturating_sub(at));
            (silent > UNSEEN_AFTER).then_some((row.device, silent))
        })
        .collect();
    found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    found
}

/// [`unseen`], from what the last round kept for `node`.
pub(crate) fn of_node(node: &Node, now: u64) -> Vec<(DeviceId, u64)> {
    Node::listed_machines(&node.home).map_or_else(Vec::new, |(listed, at)| {
        unseen(&listed, at, node.store.device_id(), now)
    })
}

/// What `status` says of one: which machine, for how long, and what it means.
pub(crate) fn line(machine: &str, silent: u64) -> String {
    format!(
        "{machine} not seen for {}: its files since then are not backed up here",
        crate::safety::silence_words(silent)
    )
}

/// What `status` opens with: a [`line`] for each, then a blank line; nothing
/// when none is unseen.
pub(crate) fn lines(node: &Node, now: u64) -> String {
    let found = of_node(node, now);
    let mut out: String = found
        .iter()
        .map(|(device, silent)| line(&node.machine_name(device), *silent) + "\n")
        .collect();
    if !found.is_empty() {
        out.push('\n');
    }
    out
}

/// The snapshot header's word, with its leading space: ` unseen SECONDS
/// MACHINE` for the longest silent, nothing when none is. The machine is as
/// `called` says, in one word that is none of the header's own: a name may
/// hold spaces, or be "unseen".
pub(crate) fn word(found: &[(DeviceId, u64)], called: impl Fn(&DeviceId) -> String) -> String {
    found
        .first()
        .map(|(device, silent)| {
            let name = called(device).replace(char::is_whitespace, "\u{2423}");
            format!(" unseen {silent} ={name}")
        })
        .unwrap_or_default()
}

/// The silence and the machine a header's word says, if it says one.
pub(crate) fn in_header(header: &str) -> Option<(u64, String)> {
    let words: Vec<&str> = header.split_whitespace().collect();
    let at = words.iter().position(|word| *word == "unseen")?;
    let name = words.get(at + 2)?;
    let name = name.strip_prefix('=').unwrap_or(name);
    Some((
        words.get(at + 1)?.parse().ok()?,
        name.replace('\u{2423}', " "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::SNAPSHOT;
    use crate::status::brief_status;
    use crate::test_fixtures::fake_node;

    fn id(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; 32])
    }

    fn row(byte: u8, silent_for: Option<u64>) -> Listed {
        Listed {
            device: id(byte),
            pledged: 0,
            silent_for,
        }
    }

    /// A machine unheard for more than thirty hours is said, counting from when it
    /// was listed; this machine, one heard within the day and one never
    /// heard are not. Sabotage: drop the listing's own age.
    #[test]
    fn a_machine_long_unheard_is_found_and_this_one_never_is() {
        let now = 2_000_000;
        let at = now - 3600;
        let listed = [
            row(1, Some(UNSEEN_AFTER)),
            row(2, Some(60)),
            row(3, None),
            row(9, Some(10 * UNSEEN_AFTER)),
        ];
        assert_eq!(
            unseen(&listed, at, id(9), now),
            vec![(id(1), UNSEEN_AFTER + 3600)],
            "a machine silent past the bound by an hour was not said"
        );
        assert_eq!(unseen(&listed, now, id(9), now), vec![]);
        assert_eq!(
            line(&id(1).short(), 25 * 3600),
            format!(
                "{} not seen for 25 h: its files since then are not backed up here",
                id(1).short()
            )
        );
        let found = unseen(&listed, at, id(0), now);
        assert_eq!(found[0].0, id(9), "the longest silence first");
        assert_eq!(
            in_header(&format!(
                "snapshot 1 every 300{}",
                word(&found, DeviceId::short)
            )),
            Some((found[0].1, id(9).short()))
        );
        assert_eq!(word(&[], DeviceId::short), "");
        // A name is one word of the header, and never one of its own.
        let named = word(&found, |_| "unseen twin PC".to_owned());
        assert_eq!(named.split_whitespace().count(), 3, "{named}");
        assert!(!named.split_whitespace().any(|word| word == "twin"));
        assert_eq!(
            in_header(&named),
            Some((found[0].1, "unseen twin PC".to_owned()))
        );
    }

    /// THE ATTACK: a phone the system has not let run for days, and the
    /// laptop's icon stays green over files that exist on the phone alone.
    /// The snapshot's word turns it orange (`unseen`), with the silence and
    /// the machine. Sabotage: drop the `unseen` arm of `brief_status`.
    #[test]
    fn red_team_a_machine_long_unseen_is_never_drawn_green() {
        let base = tempfile::tempdir().expect("temp dir");
        let home = base.path().join(".itsanas");
        fake_node(&home, "alice", None);
        let now = 1_000_000;
        let write = |rest: &str| {
            std::fs::write(
                home.join(SNAPSHOT),
                format!(
                    "snapshot {} every 300 version 0.1.13 copies 2 of 2 reached {}{rest}\n  files 3\n",
                    now - 60,
                    now - 300
                ),
            )
            .expect("snapshot");
        };
        write("");
        assert_eq!(brief_status(&home, true, now), "healthy 60");
        write(" unseen 110000 0a0a0a0a0a0a");
        assert_eq!(
            brief_status(&home, true, now),
            "unseen 60 110000 0a0a0a0a0a0a",
            "the icon stayed green over a machine of the account unseen for over thirty hours"
        );
    }
}
