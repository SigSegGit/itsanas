//! How far this machine is from holding the account: what a person asks of one
//! just set up, or restored, before asking anything else.

use std::fmt::Write as _;

use itsanas_store::Presence;

use crate::{error::Result, node::Node};

/// The files the account is known to have, and how many of them are here.
pub(crate) struct Coming {
    pub(crate) known: usize,
    pub(crate) here: usize,
    /// Segments of the account's logs still to come: until they are here,
    /// `known` counts files deleted since and lacks the last ones.
    pub(crate) unread: u64,
}

impl Coming {
    pub(crate) fn of(node: &Node, listing: &itsanas_store::catalogue::Catalogue) -> Result<Self> {
        let local = |file: &&itsanas_store::catalogue::Known| file.presence == Presence::Local;
        Ok(Self {
            known: listing.files.len(),
            here: listing.files.iter().filter(local).count(),
            unread: unread(node)?,
        })
    }
}

/// How many parts of the account's logs are still to come.
pub(crate) fn unread(node: &Node) -> std::result::Result<u64, itsanas_store::StoreError> {
    let now = itsanas_store::now_unix();
    let rest = node.store.still_reading(&node.vault, now)?;
    Ok(rest.iter().map(|(_, have, said)| said - have).sum())
}

/// The count of `files` here as `status` has it, and what is still to come.
pub(crate) fn status_lines(node: &Node, files: impl std::fmt::Display) -> Result<String> {
    let listing = itsanas_store::catalogue(&node.store, &node.vault)?;
    let coming = Coming::of(node, &listing)?;
    let mut out = format!("  files           {files}\n");
    if coming.here < coming.known {
        let _ = writeln!(
            out,
            "  of the account  {} of its {} files are here",
            coming.here, coming.known
        );
    }
    if coming.unread > 0 {
        let _ = writeln!(out, "  still to read   {}", describe_unread(coming.unread));
    }
    Ok(out)
}

/// What a round, or `status`, says of a history that has not all come.
pub(crate) fn describe_unread(segments: u64) -> String {
    format!(
        "{segments} more part(s) of the account's history; its files come here once it is all read"
    )
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, SecretBytes};

    use super::*;

    /// A machine restored from nothing said "files 0" for as long as the
    /// account took to come, and nothing of what was on its way. Sabotage:
    /// leave the lines out of `status`.
    #[test]
    fn a_machine_being_restored_says_how_far_it_is() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let status = || crate::status::render_status(&node, None).expect("status");
        node.store.write_file("here.txt", b"here").expect("write");
        assert!(!status().contains("of the account"), "{}", status());

        // A sibling's log, its contents still elsewhere.
        let sibling = DeviceKeys::from_seed(&SecretBytes::new([7; 32]));
        let entry = itsanas_store::FileEntry {
            chunks: vec![itsanas_crypto::ChunkId::from_bytes([9; 32])],
            version: itsanas_store::VersionVector::new().advanced(sibling.device_id(), 1),
            author: sibling.device_id(),
            ..node.store.stat("here.txt").expect("stat").expect("a file")
        };
        let log = vec![itsanas_store::LogEntry {
            sequence: 1,
            recorded_unix: 1,
            operation: itsanas_store::Operation::Upsert {
                path: "there.txt".to_owned(),
                entry,
            },
        }];
        let user = &node.user;
        let segment = itsanas_store::SegmentEnvelope::create(
            user.oplog_root(),
            user.user_id(),
            &sibling,
            None,
            log,
        )
        .expect("segment");
        node.vault.put_segment(&segment).expect("put");
        let admitted = node.store.admit_member(&sibling.device_id(), false);
        admitted.expect("roster");
        node.store
            .note_reading(&[(sibling.device_id(), 41)], itsanas_store::now_unix())
            .expect("note");
        let said = status();
        assert!(said.contains("1 of its 2 files are here"), "{said}");
        assert!(said.contains("40 more part(s)"), "{said}");
        let page = crate::freeing::files(&node, "").expect("page");
        let page: serde_json::Value = serde_json::from_str(&page).expect("json");
        assert_eq!(
            (&page["here"], &page["known"], &page["unread"]),
            (&1.into(), &2.into(), &40.into())
        );
    }
}
