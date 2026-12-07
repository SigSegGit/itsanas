//! The account's machines as the coordinator last listed them: kept on disk
//! by each round, so a page that shows them never dials anyone.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use itsanas_coord::protocol::EnrolledDevice;
use itsanas_crypto::DeviceId;

use super::Node;
use crate::error::{NodeError, Result};

/// Machines kept at most: an account with more is not one person's.
pub const MAX_LISTED: usize = 256;

/// One machine of the account, as the coordinator listed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The machine.
    pub device: DeviceId,
    /// What it pledges.
    pub pledged: u64,
    /// How long the coordinator had not heard from it, when it listed it.
    pub silent_for: Option<u64>,
}

impl Node {
    /// Keep `devices`, as listed at `now`, for [`Self::listed_machines`].
    /// Never its addresses: the list is shown and copied, and where a
    /// machine is reached is nobody's business there.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub fn remember_listed(&self, devices: &[EnrolledDevice], now: u64) -> Result<()> {
        Self::write_listed(&self.home, devices, now)
    }

    fn write_listed(home: &Path, devices: &[EnrolledDevice], now: u64) -> Result<()> {
        let mut text = format!("listed {now}\n");
        for device in devices.iter().take(MAX_LISTED) {
            let silent = device
                .silent_for
                .map_or_else(|| "-".to_owned(), |seconds| seconds.to_string());
            let _ = writeln!(
                text,
                "{} {} {silent}",
                device.device.to_hex(),
                device.pledged_bytes
            );
        }
        let path = Self::listed_path(home);
        std::fs::write(&path, text).map_err(|source| NodeError::Io { path, source })
    }

    /// The machines a round last kept, and when it kept them; `None` when no
    /// round ever listed them. A line that does not read is left out.
    #[must_use]
    pub fn listed_machines(home: &Path) -> Option<(Vec<Listed>, u64)> {
        let text = std::fs::read_to_string(Self::listed_path(home)).ok()?;
        let mut lines = text.lines();
        let at = lines
            .next()?
            .strip_prefix("listed ")?
            .trim()
            .parse::<u64>()
            .ok()?;
        let listed = lines
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let device = words.next()?.parse::<DeviceId>().ok()?;
                let pledged = words.next()?.parse::<u64>().ok()?;
                let silent_for = match words.next()? {
                    "-" => None,
                    seconds => Some(seconds.parse::<u64>().ok()?),
                };
                Some(Listed {
                    device,
                    pledged,
                    silent_for,
                })
            })
            .take(MAX_LISTED)
            .collect();
        Some((listed, at))
    }

    fn listed_path(home: &Path) -> PathBuf {
        home.join("machines-listed")
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::DeviceKeys;

    use super::*;

    /// What a round keeps reads back as it was, a damaged line is left out,
    /// and nothing of where a machine is reached is written. Sabotage: write
    /// the address too.
    #[test]
    fn red_team_the_listed_machines_read_back_without_their_addresses() {
        let home = tempfile::tempdir().expect("home");
        let one = DeviceKeys::generate().expect("key").device_id();
        let two = DeviceKeys::generate().expect("key").device_id();
        let devices = [
            EnrolledDevice {
                device: one,
                pledged_bytes: 10 << 30,
                silent_for: Some(42),
                address: Some("192.0.2.7:4100".to_owned()),
            },
            EnrolledDevice {
                device: two,
                pledged_bytes: 0,
                silent_for: None,
                address: None,
            },
        ];
        let text = {
            Node::write_listed(home.path(), &devices, 1_000).expect("write");
            std::fs::read_to_string(home.path().join("machines-listed")).expect("written")
        };
        assert!(!text.contains("192.0.2.7"), "an address was kept: {text}");
        std::fs::write(
            home.path().join("machines-listed"),
            format!("{text}not a line\n"),
        )
        .expect("damage");
        let (listed, at) = Node::listed_machines(home.path()).expect("read");
        assert_eq!(at, 1_000);
        assert_eq!(
            listed,
            vec![
                Listed {
                    device: one,
                    pledged: 10 << 30,
                    silent_for: Some(42)
                },
                Listed {
                    device: two,
                    pledged: 0,
                    silent_for: None
                },
            ]
        );
    }
}
