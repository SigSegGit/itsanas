//! Room between accounts, on this node: what its account gives, put before
//! the book that admits what others store here, and what each machine of
//! another account said it gives this one.
//!
//! The choices are the account's ([`itsanas_store::rooms`]). What was heard is
//! this machine's own note, in a file of its home read without the store, as
//! what the account's other machines pledge is.

pub mod meter;

use std::collections::BTreeMap;
use std::path::Path;

use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::Room;
use itsanas_store::rooms::Rooms;

use crate::config::Config;
use crate::node::Node;
use crate::owners::ClaimBook;

/// The file in the home: one line per machine, `device account bytes until price
/// used heard`.
const HEARD: &str = "room-given";

/// The accounts room is taken from, one id a line: what a session reads.
const FROM: &str = "room-from";

/// How long what a machine said counts without hearing from it again. A copy
/// on a machine silent for so long is not counted either.
pub const HEARD_FOR: u64 = 30 * 24 * 60 * 60;

/// What one machine of another account said it gives this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub device: DeviceId,
    pub account: UserId,
    pub room: Room,
    /// When it said so (unix seconds).
    pub at: u64,
}

impl Heard {
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        Some(Self {
            device: words.next()?.parse().ok()?,
            account: words.next()?.parse().ok()?,
            room: Room {
                bytes: words.next()?.parse().ok()?,
                until: words.next()?.parse().ok()?,
                price: words.next()?.parse().ok()?,
                used: words.next()?.parse().ok()?,
            },
            at: words.next()?.parse().ok()?,
        })
    }

    /// What it still gives at `now`.
    #[must_use]
    pub const fn at(&self, now: u64) -> u64 {
        if now.saturating_sub(self.at) < HEARD_FOR {
            self.room.at(now)
        } else {
            0
        }
    }
}

/// Every machine's word kept in `home`.
#[must_use]
pub fn heard(home: &Path) -> Vec<Heard> {
    std::fs::read_to_string(home.join(HEARD))
        .map(|text| text.lines().filter_map(Heard::parse).collect())
        .unwrap_or_default()
}

/// The accounts room is taken from, as [`Node::apply_rooms`] last read them.
#[must_use]
pub fn sources(home: &Path) -> Vec<UserId> {
    std::fs::read_to_string(home.join(FROM))
        .map(|text| text.lines().filter_map(|id| id.parse().ok()).collect())
        .unwrap_or_default()
}

/// How much more this account may keep for what others give it, at `now`:
/// half of all the room, since a file is kept on two machines elsewhere.
#[must_use]
pub fn earned(home: &Path, now: u64) -> u64 {
    heard(home)
        .iter()
        .fold(0u64, |sum, heard| sum.saturating_add(heard.at(now)))
        / 2
}

/// Keep `rows`, written only when they say something else: this runs every
/// round. The time alone is written again once a day.
fn keep(home: &Path, rows: &[Heard]) {
    let before = heard(home);
    let same = before.len() == rows.len()
        && before.iter().zip(rows).all(|(a, b)| {
            (a.device, a.account, a.room) == (b.device, b.account, b.room)
                && b.at.abs_diff(a.at) < 24 * 60 * 60
        });
    if same {
        return;
    }
    let text: String = rows
        .iter()
        .map(|row| {
            format!(
                "{} {} {} {} {} {} {}\n",
                row.device,
                row.account,
                row.room.bytes,
                row.room.until,
                row.room.price,
                row.room.used,
                row.at
            )
        })
        .collect();
    // Best effort: what is lost is asked again at the next round.
    let _ = std::fs::write(home.join(HEARD), text);
}

impl Node {
    /// What this account may keep: what its machines' pledges earn, and the
    /// room others give it.
    #[must_use]
    pub fn account_allowed(home: &Path, config: &Config) -> u64 {
        Self::allowed_for(config, Self::account_pledge(home, config))
            .saturating_add(earned(home, itsanas_store::now_unix()))
    }

    /// Note what `device`, a machine of `account`, gives this one at `now`.
    pub fn hear_room(&self, device: DeviceId, account: UserId, room: Room, now: u64) {
        let mut rows = heard(&self.home);
        rows.retain(|row| row.device != device);
        if room.bytes > 0 {
            rows.push(Heard {
                device,
                account,
                room,
                at: now,
            });
            rows.sort_unstable_by_key(|row| row.device);
        }
        keep(&self.home, &rows);
    }

    /// Ask the machine at the other end of `client` what room it gives, when
    /// `claim`, its own as it presented it, is of an account room is taken
    /// from. Checked against that account's key: a coordinator that names a
    /// machine of its own for another account's is not listened to.
    ///
    /// # Errors
    ///
    /// If the peer does not answer.
    pub fn ask_room(
        &self,
        client: &mut itsanas_net::PeerClient,
        claim: &[u8],
        now: u64,
    ) -> crate::Result<()> {
        let from = sources(&self.home);
        if from.is_empty() {
            return Ok(());
        }
        let Ok(signed) = postcard::from_bytes::<itsanas_coord::claim::SignedClaim>(claim) else {
            return Ok(());
        };
        let claim = &signed.claim;
        if claim.device != client.peer_device()
            || claim.revoked
            || signed.verify_origin().is_err()
            || !from.contains(&claim.owner)
        {
            return Ok(());
        }
        let room = client.room_given()?;
        self.hear_room(claim.device, claim.owner, room, now);
        Ok(())
    }

    /// Read what the account chose, hand `book` what it gives, and forget
    /// what the machines of an account it takes no more from had said.
    /// Answers whether the accounts it takes room from are others than before.
    ///
    /// # Errors
    ///
    /// If the store or the vault cannot be read.
    pub fn apply_rooms(&self, book: Option<&ClaimBook>) -> crate::Result<bool> {
        let rooms = Rooms::read(&self.store, &self.vault)?;
        if let Some(book) = book {
            let now = itsanas_store::now_unix();
            let mut given = BTreeMap::new();
            for room in &rooms.given {
                let used = if room.price > 0 {
                    let held = self.vault.held_bytes_for(room.to)?;
                    meter::count(&self.home, room.to, held, now)
                } else {
                    0
                };
                let room_here = Room {
                    bytes: room.bytes,
                    until: room.until.unwrap_or(0),
                    price: room.price,
                    used,
                };
                given.insert(room.to, room_here);
            }
            book.give(given);
        }
        let from: String = rooms
            .from
            .iter()
            .map(|source| format!("{}\n", source.account))
            .collect();
        let path = self.home.join(FROM);
        let others = std::fs::read_to_string(&path).unwrap_or_default() != from;
        if others {
            std::fs::write(&path, from).map_err(|source| crate::NodeError::Io { path, source })?;
        }
        let mut rows = heard(&self.home);
        rows.retain(|row| rooms.from.iter().any(|from| from.account == row.account));
        keep(&self.home, &rows);
        Ok(others)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_store::rooms::{self, Source};

    const GB: u64 = 1_000_000_000;

    /// Sabotage: count what was given to its end and past it, or count a
    /// machine silent for months.
    #[test]
    fn red_team_room_that_ended_or_whose_machine_went_silent_earns_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (node, _) =
            Node::create(&dir.path().join("n"), "a passphrase for a test", "bob").unwrap();
        let alice = UserId::from_bytes([1; 32]);
        rooms::take_from(
            &node.store,
            &node.vault,
            &Source {
                account: alice,
                name: "alice".to_owned(),
            },
        )
        .unwrap();
        let now = itsanas_store::now_unix();
        let base = Node::account_allowed(&node.home, &node.config);
        let room = |until| Room {
            bytes: 100 * GB,
            until,
            ..Room::default()
        };
        let (nas, pi) = (DeviceId::from_bytes([2; 32]), DeviceId::from_bytes([3; 32]));

        node.hear_room(nas, alice, room(0), now);
        assert_eq!(earned(&node.home, now), 50 * GB, "one machine: half");
        node.hear_room(pi, alice, room(now + 60), now);
        assert_eq!(earned(&node.home, now), 100 * GB, "two copies elsewhere");
        assert_eq!(
            Node::account_allowed(&node.home, &node.config),
            base + 100 * GB,
            "the room given is not what the account may keep"
        );
        assert_eq!(earned(&node.home, now + 60), 50 * GB, "one ended");
        assert_eq!(earned(&node.home, now + HEARD_FOR), 0, "nobody heard");

        node.apply_rooms(None).unwrap();
        assert_eq!(earned(&node.home, now), 100 * GB, "still a source");
        rooms::leave(&node.store, &node.vault, alice).unwrap();
        node.apply_rooms(None).unwrap();
        assert_eq!(
            earned(&node.home, now),
            0,
            "room is counted from an account this one takes no more from"
        );
    }
}
