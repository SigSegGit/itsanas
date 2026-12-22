//! What this machine gives others and what its account uses, kept in the home
//! so a tray, a script or the Settings page can say it without opening the
//! store (the daemon holds it).
//!
//! Written by [`Node::bound_writes`], which already has every figure, and only
//! when one changed: it runs every round. Never into the shared pledges
//! directory: the neighbours on a disk read that, and how much this account
//! keeps and how many accounts this machine hosts are nobody else's business.

use std::path::Path;

use itsanas_crypto::UserId;

use super::Node;
use crate::error::Result;

/// The file in the home that holds [`Usage`].
pub const USAGE_FILE: &str = "usage.state";

/// The most of [`USAGE_FILE`] read: six short lines.
const MAX_USAGE_BYTES: u64 = 256;

/// What this machine holds for others against its pledge, and what its
/// account keeps against what it may: the figures `itsanas space --brief`,
/// the trays and the Settings page show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// What this machine offers to others (0 while it hosts nobody).
    pub pledged: u64,
    /// What its vault holds for other accounts: the pledge used.
    pub held_for_others: u64,
    /// How many other accounts it holds anything for.
    pub accounts_hosted: u64,
    /// What this account keeps: its files here and those held elsewhere.
    pub own_used: u64,
    /// What this account may keep, from what its machines pledge.
    pub own_allowed: u64,
    /// What this account's machines pledge together.
    pub account_pledged: u64,
}

impl Usage {
    fn render(&self) -> String {
        format!(
            "pledged={}\nheld={}\naccounts={}\nused={}\nallowed={}\naccount_pledged={}\n",
            self.pledged,
            self.held_for_others,
            self.accounts_hosted,
            self.own_used,
            self.own_allowed,
            self.account_pledged
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut usage = Self::default();
        let mut seen = 0u8;
        for line in text.lines() {
            let (key, value) = line.split_once('=')?;
            let value: u64 = value.trim().parse().ok()?;
            let (field, bit) = match key.trim() {
                "pledged" => (&mut usage.pledged, 1),
                "held" => (&mut usage.held_for_others, 2),
                "accounts" => (&mut usage.accounts_hosted, 4),
                "used" => (&mut usage.own_used, 8),
                "allowed" => (&mut usage.own_allowed, 16),
                "account_pledged" => (&mut usage.account_pledged, 32),
                _ => continue,
            };
            *field = value;
            seen |= bit;
        }
        (seen == 63).then_some(usage)
    }
}

impl Node {
    /// The other accounts this vault holds anything for, with their bytes,
    /// most first. This account's own relayed data is not hosting.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn hosted_accounts(&self) -> Result<Vec<(UserId, u64)>> {
        let own = self.store.owner();
        let mut hosted = Vec::new();
        for owner in self.vault.owners()? {
            if owner == own {
                continue;
            }
            let bytes = self.vault.held_bytes_for(owner)?;
            if bytes > 0 {
                hosted.push((owner, bytes));
            }
        }
        hosted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_hex().cmp(&b.0.to_hex())));
        Ok(hosted)
    }

    /// The figures [`Self::bound_writes`] last wrote, read without the store.
    /// `None` before the first round, or from a file that does not parse.
    #[must_use]
    pub fn usage(home: &Path) -> Option<Usage> {
        use std::io::Read as _;
        let mut text = String::new();
        std::fs::File::open(home.join(USAGE_FILE))
            .ok()?
            .take(MAX_USAGE_BYTES)
            .read_to_string(&mut text)
            .ok()?;
        Usage::parse(&text)
    }

    /// Best effort, home only, and written only when it changed: this runs
    /// every round, and an idle node writes nothing.
    pub(super) fn note_usage(&self, usage: &Usage) {
        if Self::usage(&self.home) != Some(*usage) {
            let _ = crate::files::replace_quick(&self.home.join(USAGE_FILE), usage.render());
        }
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::ChunkId;

    use super::*;
    use crate::node::tests::PASSPHRASE;

    fn node() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().unwrap();
        let (node, _phrase) =
            Node::create(&dir.path().join("node"), PASSPHRASE, "nicolas").unwrap();
        (dir, node)
    }

    /// The pledge used is what the vault holds for other accounts, and the
    /// accounts counted are the others: this account's own chunks relayed
    /// here are neither. Sabotage: count the own owner.
    #[test]
    fn red_team_usage_counts_other_accounts_only_and_how_many() {
        let (_dir, node) = node();
        let own = node.store.owner();
        node.vault
            .put_chunk(own, &ChunkId::from_bytes([1; 32]), &[0u8; 1000])
            .unwrap();
        for (seed, size) in [(7u8, 3000usize), (8, 2000)] {
            node.vault
                .put_chunk(
                    UserId::from_bytes([seed; 32]),
                    &ChunkId::from_bytes([seed; 32]),
                    &vec![0u8; size],
                )
                .unwrap();
        }
        node.bound_writes().unwrap();

        let usage = Node::usage(&node.home).expect("written by bound_writes");
        assert_eq!(usage.accounts_hosted, 2, "{usage:?}");
        assert_eq!(usage.held_for_others, node.held_for_others().unwrap());
        let hosted = node.hosted_accounts().unwrap();
        assert_eq!(hosted.len(), 2, "{hosted:?}");
        assert!(hosted.iter().all(|(owner, _)| *owner != own), "{hosted:?}");
        assert_eq!(hosted[0].0, UserId::from_bytes([7; 32]), "most first");
        assert_eq!(usage.pledged, node.config.offered_bytes());
    }

    /// The figures are read from the home while the node, and so its store, is
    /// open: what a tray does while the daemon runs. Sabotage: skip
    /// `note_usage` in `bound_writes`.
    #[test]
    fn red_team_usage_is_read_without_the_store() {
        let (_dir, node) = node();
        node.store.write_file("a.bin", &[5u8; 4000]).unwrap();
        assert_eq!(Node::usage(&node.home), None, "nothing before a round");
        node.bound_writes().unwrap();
        let usage = Node::usage(&node.home).expect("readable while the store is held");
        assert!(usage.own_used >= 4000, "{usage:?}");
        assert_eq!(
            usage.own_allowed,
            Node::allowed_for(&node.config, Node::account_pledge(&node.home, &node.config))
        );
        assert!(usage.own_allowed > 0);
    }

    /// An idle node writes nothing: a second round with the same figures leaves
    /// the file as it was (ROADMAP, "An idle node's disk writes").
    #[test]
    fn usage_file_is_not_rewritten_when_unchanged() {
        let (_dir, node) = node();
        node.bound_writes().unwrap();
        let path = node.home.join(USAGE_FILE);
        std::fs::write(
            &path,
            format!("{}junk=1\n", std::fs::read_to_string(&path).unwrap()),
        )
        .unwrap();
        node.bound_writes().unwrap();
        assert!(
            std::fs::read_to_string(&path).unwrap().contains("junk=1"),
            "the same figures were written again"
        );
    }

    /// A file that is not the six figures reads as unknown, not as zeros.
    #[test]
    fn a_partial_usage_file_reads_as_unknown() {
        assert_eq!(Usage::parse("pledged=1\nheld=2\n"), None);
        let full = Usage {
            pledged: 1,
            held_for_others: 2,
            accounts_hosted: 3,
            own_used: 4,
            own_allowed: 5,
            account_pledged: 6,
        };
        assert_eq!(Usage::parse(&full.render()), Some(full));
    }
}
