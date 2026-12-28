//! Room between accounts, on this node: what its account gives, put before
//! the book that admits what others store here, and what each machine of
//! another account said it gives this one.
//!
//! The choices are the account's ([`itsanas_store::rooms`]). What was heard is
//! this machine's own note, in a file of its home read without the store, as
//! what the account's other machines pledge is.

pub mod meter;

use std::collections::BTreeMap;
use std::fmt::Write as _;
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

/// The accounts room is taken from, one id a line, `-` before one left: what a
/// session reads.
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

/// The accounts it takes no more from: their machines may keep the only copy
/// of a file that is not here any more.
#[must_use]
pub fn left(home: &Path) -> Vec<UserId> {
    std::fs::read_to_string(home.join(FROM))
        .map(|text| {
            text.lines()
                .filter_map(|id| id.strip_prefix('-')?.parse().ok())
                .collect()
        })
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
    let mut text = String::new();
    for row in rows {
        let Room {
            bytes,
            until,
            price,
            used,
        } = row.room;
        let _ = writeln!(
            text,
            "{} {} {bytes} {until} {price} {used} {}",
            row.device, row.account, row.at
        );
    }
    // Best effort: what is lost is asked again at the next round.
    let _ = crate::files::replace_quick(&home.join(HEARD), text);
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
    /// machine of its own for another account's is not listened to. It is shown
    /// first what its account's invitation gave this one to show
    /// ([`crate::invited`]): whether it took one, for the room it then gives
    /// is known at the next session.
    ///
    /// # Errors
    ///
    /// If the peer does not answer.
    pub fn ask_room(
        &self,
        client: &mut itsanas_net::PeerClient,
        claim: &[u8],
        now: u64,
    ) -> crate::Result<bool> {
        let from = sources(&self.home);
        if from.is_empty() {
            return Ok(false);
        }
        let Ok(signed) = postcard::from_bytes::<itsanas_coord::claim::SignedClaim>(claim) else {
            return Ok(false);
        };
        let claim = &signed.claim;
        if claim.device != client.peer_device()
            || claim.revoked
            || signed.verify_origin().is_err()
            || !from.contains(&claim.owner)
        {
            return Ok(false);
        }
        let taken = self.show_invited(client, claim.owner, now)?;
        // Never more than the machine offers to everybody, as its account signed.
        let mut room = client.room_given()?;
        room.bytes = room.bytes.min(claim.pledged_bytes);
        self.hear_room(claim.device, claim.owner, room, now);
        let whose = (claim.owner, claim.device);
        meter::taken(&self.home, whose, (room.price, room.used), now, || {
            let proved = self.store.bytes_held_by(&claim.device).unwrap_or(0);
            (proved, self.answered(&claim.device, now))
        });
        Ok(taken)
    }

    /// The part of the time `device` answered, in thousandths. Too little seen
    /// of it to tell: every hour counts as answered.
    fn answered(&self, device: &DeviceId, now: u64) -> u16 {
        self.store
            .uptimes()
            .unwrap_or_default()
            .iter()
            .find(|(of, _)| of == device)
            .and_then(|(_, uptime)| {
                let lost = itsanas_placement::lost_after(Some(uptime));
                uptime.availability(now / 3600, lost / 3600)
            })
            .unwrap_or(1000)
    }

    /// Hand `book` what the account gives, as `rooms` says it, keep whom it
    /// takes from where a session reads it, and forget what the machines of an
    /// account it takes no more from had said. Whether whom it takes from
    /// changed: their machines are to be dialled now.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read, or the home written.
    pub fn apply_rooms(&self, rooms: &Rooms, book: &ClaimBook) -> crate::Result<bool> {
        let now = itsanas_store::now_unix();
        let mut given = BTreeMap::new();
        for room in &rooms.given {
            let here = Room {
                bytes: room.bytes,
                until: room.until.unwrap_or(0),
                price: room.price,
                used: 0,
            };
            given.insert(room.to, (here, room.most));
        }
        let rented = crate::market::leases(&self.home);
        let me = (self.store.owner(), self.store.device_id());
        crate::market::add_rented(&mut given, &rented, me, now);
        for (to, (room, _)) in &mut given {
            if room.bytes > 0 {
                let held = self.vault.held_bytes_for(*to)?;
                room.used = meter::given(&self.home, *to, held, room.price, now);
            }
            // This machine gives no more than it offers to everybody.
            room.bytes = room.bytes.min(self.config.offered_bytes());
        }
        book.give(given, now);
        // Whom room is taken from, by name or by a lease that runs.
        let mut whose: BTreeMap<UserId, bool> = rooms
            .from
            .iter()
            .map(|source| (source.account, !source.left))
            .collect();
        for lease in rented.iter().filter(|lease| lease.buyer == me.0) {
            *whose.entry(lease.host).or_default() |= lease.runs(now);
        }
        let mut from = String::new();
        for (account, takes) in &whose {
            let sign = if *takes { "" } else { "-" };
            let _ = writeln!(from, "{sign}{account}");
        }
        let path = self.home.join(FROM);
        let changed = std::fs::read_to_string(&path).unwrap_or_default() != from;
        if changed {
            crate::files::replace_quick(&path, from)?;
        }
        let mut rows = heard(&self.home);
        rows.retain(|row| whose.get(&row.account) == Some(&true));
        keep(&self.home, &rows);
        Ok(changed)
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
                left: false,
            },
        )
        .unwrap();
        let apply = || {
            let rooms = Rooms::read(&node.store, &node.vault).unwrap();
            node.apply_rooms(&rooms, &ClaimBook::new()).unwrap();
        };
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

        apply();
        assert_eq!(earned(&node.home, now), 100 * GB, "still a source");
        let source = Source {
            account: alice,
            name: "alice".to_owned(),
            left: true,
        };
        rooms::take_from(&node.store, &node.vault, &source).unwrap();
        apply();
        assert_eq!(
            (sources(&node.home), left(&node.home)),
            (Vec::new(), vec![alice]),
            "the machines that keep what was sent there are forgotten"
        );
        assert_eq!(
            earned(&node.home, now),
            0,
            "room is counted from an account this one takes no more from"
        );
    }

    /// A machine says the room it can hold, not the figure its account typed:
    /// one that offers nothing gives nothing. Sabotage: say the figure.
    #[test]
    fn red_team_a_machine_that_offers_little_does_not_promise_much() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("n");
        let (mut node, _) = Node::create(&home, "a passphrase for a test", "alice").unwrap();
        let bob = UserId::from_bytes([2; 32]);
        let given = rooms::Given {
            to: bob,
            name: "bob".to_owned(),
            bytes: 100 * GB,
            until: None,
            price: 0,
            most: 0,
        };
        rooms::give(&node.store, &node.vault, &given).unwrap();
        let rooms = Rooms::read(&node.store, &node.vault).unwrap();
        for (contribute, offers) in [(false, 0), (true, GB)] {
            node.config.contribute = contribute;
            node.config.pledge_bytes = GB;
            let book = ClaimBook::new();
            node.apply_rooms(&rooms, &book).unwrap();
            assert_eq!(book.room_of(bob).bytes, offers, "contribute: {contribute}");
        }
    }
}
