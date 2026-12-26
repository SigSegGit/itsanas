//! Whether an account may store more here: its pledge, what it proved,
//! whether its audits contradicted it, and the share lent on promises.

use std::collections::BTreeMap;
use std::time::Instant;

use itsanas_coord::accounting::Split;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::{DAILY_SHARE, Room};
use itsanas_store::{Store, Vault, now_unix};

use crate::rooms::meter::PERIOD;

use super::{
    ACCOUNT_FULL, APP_DAILY_SENDS, Account, CONTRADICTED, ClaimBook, DAILY_FLOOR, DAILY_SENDS,
    HOST_DAILY_SENDS, Held, MAX_SENT_ACCOUNTS, RECOUNT_EVERY, RECOUNT_ON_REFUSAL, STANDING_FOR,
    Standing, UNCONFIRMED, UNPROVEN_FULL, UNPROVEN_SHARE, WITHDRAWN,
};

impl ClaimBook {
    /// Whether `caller` may store `incoming` more bytes for `owner` on the
    /// host whose store, vault and pledge are given.
    ///
    /// # Errors
    ///
    /// The refusal to send back.
    pub fn admits(
        &self,
        caller: DeviceId,
        owner: UserId,
        incoming: u64,
        store: &Store,
        vault: &Vault,
        host_pledge: u64,
    ) -> Result<(), String> {
        let book = self.lock();
        let Some(held) = book.get(&caller) else {
            return Err(itsanas_net::UPDATE_REQUIRED.to_owned());
        };
        if held.owner != owner {
            return Err("this device's claim is for another account".to_owned());
        }
        // The host's own account: its devices replicate to each other, and
        // the bargain is between accounts.
        if owner == store.owner() {
            return Ok(());
        }
        match held.standing {
            Standing::Withdrawn => return Err(WITHDRAWN.to_owned()),
            Standing::Live(at) if at.elapsed() < STANDING_FOR => {}
            Standing::Live(_) | Standing::Unconfirmed => return Err(UNCONFIRMED.to_owned()),
        }

        let standing = standing(&book, owner, store)?;
        let given = self.given(owner, now_unix());
        // Given room is no credit: it is added to what proof earns.
        let earned_by_proof = Split::DEFAULT
            .room_earned(standing.proved)
            .saturating_add(given);
        let allowance = if standing.contradicted {
            earned_by_proof
        } else {
            Split::DEFAULT
                .room_earned(standing.pledged)
                .saturating_add(given)
        };
        let mine = vault.held_bytes_for(owner).map_err(|_| storage_failing())?;
        let after = mine.saturating_add(incoming);
        if after > allowance {
            let why = if standing.contradicted {
                CONTRADICTED
            } else {
                ACCOUNT_FULL
            };
            return Err(format!(
                "{why}: {mine} of {allowance} bytes (pledged {}, proved {})",
                standing.pledged, standing.proved
            ));
        }

        self.day_allows(owner, incoming, allowance, host_pledge, now_unix() / DAY)?;

        // Only what goes beyond what proof earns is lent on a promise.
        let on_promise =
            after.saturating_sub(earned_by_proof) - mine.saturating_sub(earned_by_proof);
        if on_promise > 0 {
            let share = u64::try_from(
                u128::from(host_pledge) * u128::from(UNPROVEN_SHARE.0)
                    / u128::from(UNPROVEN_SHARE.1),
            )
            .unwrap_or(u64::MAX);
            let mut lent = self
                .lent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let stale = lent.counted.is_none_or(|at| at.elapsed() >= RECOUNT_EVERY);
            // Recounted when old, and always before refusing: the running
            // total only ever grows between recounts, so a stale one can only
            // refuse wrongly -- an account that proved more, or data freed --
            // and a refusal is the rare path -- at most once a second, so a
            // peer offering past the share cannot make each refusal a walk.
            let over = lent.total.saturating_add(on_promise) > share;
            let recent = lent
                .counted
                .is_some_and(|at| at.elapsed() < RECOUNT_ON_REFUSAL);
            if stale || (over && !recent) {
                lent.total = self.lent_on_promise(&book, store, vault)?;
                lent.counted = Some(Instant::now());
            }
            if lent.total.saturating_add(on_promise) > share {
                return Err(UNPROVEN_FULL.to_owned());
            }
            lent.total = lent.total.saturating_add(on_promise);
        }
        self.count_sent(owner, incoming, now_unix() / DAY);
        Ok(())
    }

    /// Whether `owner` may still send `incoming` bytes on `day`.
    ///
    /// Its **guaranteed** share, [`DAILY_SENDS`] times `allowance` and never
    /// under [`DAILY_FLOOR`], always: no other account's traffic takes it.
    /// Past it, whatever the host has **spare**: while everything every
    /// account sent it that day stays under [`HOST_DAILY_SENDS`] times its
    /// own pledge, so an account using its room as a busy cache is held back
    /// only when the others need the host (Nicolas, 2026-11-29: a hard cap
    /// stopped a heavy honest use on an idle host).
    pub(crate) fn day_allows(
        &self,
        owner: UserId,
        incoming: u64,
        allowance: u64,
        host_pledge: u64,
        day: u64,
    ) -> Result<(), String> {
        let mut sent = self
            .sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sent.0 != day {
            *sent = (day, BTreeMap::new());
        }
        let (own_sends, host_sends) = if self.app.load(std::sync::atomic::Ordering::Relaxed) {
            APP_DAILY_SENDS
        } else {
            (DAILY_SENDS, HOST_DAILY_SENDS)
        };
        let share = allowance.saturating_mul(own_sends).max(DAILY_FLOOR);
        let today = sent.1.get(&owner).copied().unwrap_or(0);
        if !sent.1.contains_key(&owner) && sent.1.len() >= MAX_SENT_ACCOUNTS {
            return Err(format!(
                "{DAILY_SHARE}: this host counted {MAX_SENT_ACCOUNTS} accounts today"
            ));
        }
        if today.saturating_add(incoming) <= share {
            return Ok(());
        }
        let capacity = host_pledge.saturating_mul(host_sends);
        let host_today = sent
            .1
            .values()
            .fold(0u64, |sum, bytes| sum.saturating_add(*bytes));
        if host_today.saturating_add(incoming) <= capacity {
            return Ok(());
        }
        Err(format!(
            "{DAILY_SHARE}: {today} of {share} bytes, and this host is busy"
        ))
    }

    /// Whether this host runs in application mode: its day is
    /// [`APP_DAILY_SENDS`] (the daemon sets it each round).
    pub fn set_app_mode(&self, on: bool) {
        self.app.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Count `incoming` bytes as sent by `owner` on `day`, once admitted.
    pub(crate) fn count_sent(&self, owner: UserId, incoming: u64, day: u64) {
        let mut sent = self
            .sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if sent.0 != day {
            *sent = (day, BTreeMap::new());
        }
        let today = sent.1.entry(owner).or_insert(0);
        *today = today.saturating_add(incoming);
    }

    /// Give each account of `rooms` its room here, and nobody else any (the
    /// daemon says it at every round), counted at `now`.
    pub fn give(&self, rooms: BTreeMap<UserId, (Room, u64)>, now: u64) {
        self.counted
            .store(now / PERIOD, std::sync::atomic::Ordering::Relaxed);
        *self
            .rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = rooms;
    }

    /// Whether an account asked for room this host was not told of. Not said
    /// again until another asks, when `answers`: whether it can be looked for.
    pub fn room_sought(&self, answers: impl FnOnce() -> bool) -> bool {
        use std::sync::atomic::Ordering;
        let sought = self.sought.load(Ordering::Relaxed) && answers();
        if sought {
            self.sought.store(false, Ordering::Relaxed);
        }
        sought
    }

    /// The room `owner` is told it is given here. A machine that is paused, or
    /// makes one round a day, still has the figure of a period that is over:
    /// nothing is counted in this one yet.
    pub(crate) fn told(&self, owner: UserId, now: u64) -> Room {
        let mut room = self.room_of(owner);
        if self.counted.load(std::sync::atomic::Ordering::Relaxed) != now / PERIOD {
            room.used = 0;
        }
        room
    }

    /// The room `owner` is given here, whatever is left of its time.
    pub(crate) fn room_of(&self, owner: UserId) -> Room {
        self.rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&owner)
            .map(|(room, _)| *room)
            .unwrap_or_default()
    }

    /// The most `owner` was ever given: what was let in as room is no credit
    /// on a promise once the room ends, or ending one would leave every other
    /// account none of the share lent on promises.
    fn once_given(&self, owner: UserId) -> u64 {
        self.rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&owner)
            .map_or(0, |(_, most)| *most)
    }

    fn given(&self, owner: UserId, now: u64) -> u64 {
        self.room_of(owner).at(now)
    }

    /// What this host holds, for every account in the book, beyond what its
    /// proof earns and what it was given: the credit outstanding on promises alone.
    fn lent_on_promise(
        &self,
        book: &BTreeMap<DeviceId, Held>,
        store: &Store,
        vault: &Vault,
    ) -> Result<u64, String> {
        let mut owners: Vec<UserId> = book.values().map(|held| held.owner).collect();
        owners.sort_unstable();
        owners.dedup();
        let mut total = 0u64;
        for owner in owners.into_iter().filter(|owner| *owner != store.owner()) {
            let proved = standing(book, owner, store)?.proved;
            let earned = Split::DEFAULT
                .room_earned(proved)
                .saturating_add(self.once_given(owner));
            let held = vault.held_bytes_for(owner).map_err(|_| storage_failing())?;
            total = total.saturating_add(held.saturating_sub(earned));
        }
        Ok(total)
    }
}

/// A UTC day, in seconds.
const DAY: u64 = 24 * 60 * 60;

/// One account's pledge, proof and contradiction, from its devices here.
fn standing(
    book: &BTreeMap<DeviceId, Held>,
    owner: UserId,
    store: &Store,
) -> Result<Account, String> {
    let mut standing = Account {
        pledged: 0,
        proved: 0,
        contradicted: false,
    };
    let now = now_unix();
    for (device, held) in book.iter().filter(|(_, held)| held.owner == owner) {
        let record = store.reliability(device).map_err(|_| storage_failing())?;
        standing.contradicted |= record.paused;
        // Records this host wrote itself, for a device its audits have not
        // paused. Never a flag: one passed audit proves one chunk.
        let proved = if record.paused {
            0
        } else {
            store.bytes_held_by(device).map_err(|_| storage_failing())?
        };
        standing.proved = standing.proved.saturating_add(proved);
        standing.pledged =
            standing
                .pledged
                .saturating_add(if refused_lately(store, device, now)? {
                    // Tested and found short (§8 1c (i)): it offers what it holds.
                    held.pledged.min(proved)
                } else {
                    held.pledged
                });
    }
    Ok(standing)
}

/// Whether `device` refused this host's own chunks for a full pledge within
/// [`FULL_RETRY`](itsanas_net::session::FULL_RETRY).
///
/// The one test a host can put a claim to. The claim is self-signed, so its
/// pledge says what the device would like to be credited with; the push path
/// offers the device this host's chunks every round it dials it and stamps a
/// `PledgeFull` refusal (`Store::note_peer_full`). A device so stamped has
/// been asked for room and said it has none: its pledge counts here for what
/// it proved it holds for this host, and no more. Not a sanction -- an honest
/// device full of other accounts' data earns at the same ratio, and its
/// siblings keep their pledges -- and not for ever: the push path probes
/// again after the same window, and a refusal older than it no longer counts.
///
/// What this cannot test, stated: a device this host never dials. One behind
/// a router presents its claim, stores, and is offered nothing; its credit is
/// still a promise, bounded only by the share lent on promises.
fn refused_lately(store: &Store, device: &DeviceId, now: u64) -> Result<bool, String> {
    Ok(store
        .peer_full_since(device)
        .map_err(|_| storage_failing())?
        .is_some_and(|since| since >= now.saturating_sub(itsanas_net::session::FULL_RETRY)))
}

/// The refusal when this host's own store fails to answer: said as the
/// host's fault ([`itsanas_net::HOST_STORAGE_FAILING`]), never in the store's
/// words, which a sender read as "what you sent is wrong".
fn storage_failing() -> String {
    itsanas_net::HOST_STORAGE_FAILING.to_owned()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use itsanas_store::FAILURES_BEFORE_PAUSE;

    use super::*;
    use crate::owners::tests::{account, admits, device, holds, host, hosts_for_the_host, present};

    #[test]
    fn red_team_a_device_that_presents_no_claim_stores_nothing() {
        // What a rebuilt client does first: leave the claim out and claim to
        // be old. Sabotage: admit a caller the book does not know.
        let host = host();
        assert_eq!(
            admits(&host, device(0x11), account(0xA1).user_id(), 1),
            Err(itsanas_net::UPDATE_REQUIRED.to_owned()),
            "a device with no claim was let store: the bound is one omitted message away"
        );
    }

    /// Room given adds to what a pledge earns and stops there, for that
    /// account only, until it ends; and it takes nothing of the share lent on
    /// promises. Sabotage: count the room as credit, or give it to everybody.
    /// Last month's whole figure, said by a machine that was paused since, would
    /// be the most the new month may cost. Sabotage: say it as it is.
    #[test]
    fn red_team_a_figure_of_a_period_that_is_over_is_not_said() {
        let (host, alice) = (host(), account(0xA1));
        let end = 700 * PERIOD - 1;
        let room = Room {
            bytes: 500,
            used: 720,
            ..Room::default()
        };
        let rooms = std::collections::BTreeMap::from([(alice.user_id(), (room, 500))]);
        host.book.give(rooms, end);
        assert_eq!(host.book.told(alice.user_id(), end).used, 720);
        let later = host.book.told(alice.user_id(), end + 3 * 3600);
        assert_eq!((later.used, later.bytes), (0, 500));
    }

    #[test]
    fn red_team_an_account_given_room_stores_that_much_and_no_more() {
        let host = host();
        let (alice, bob) = (account(0xA1), account(0xB2));
        present(&host, &alice, 0x21, 0);
        present(&host, &bob, 0x22, 0);
        let room = |bytes, until| {
            let room = Room {
                bytes,
                until,
                ..Room::default()
            };
            std::collections::BTreeMap::from([(alice.user_id(), (room, 500))])
        };
        assert!(admits(&host, device(0x21), alice.user_id(), 1).is_err());

        host.book.give(room(500, 0), now_unix());
        // 500 is past the 300 lent on promises: given room is no credit.
        assert_eq!(admits(&host, device(0x21), alice.user_id(), 500), Ok(()));
        holds(&host, alice.user_id(), 1, 500);
        assert!(
            admits(&host, device(0x21), alice.user_id(), 1).is_err(),
            "an account stored past the room it was given"
        );
        assert!(
            admits(&host, device(0x22), bob.user_id(), 1).is_err(),
            "room given to one account was taken by another"
        );
        assert_eq!(
            itsanas_net::Owners::room_given(&host.book, device(0x21)).bytes,
            500
        );
        assert_eq!(
            itsanas_net::Owners::room_given(&host.book, device(0x22)),
            Room::default(),
            "a machine was told of room given to another account"
        );

        host.book.give(room(500, 1), now_unix());
        assert!(
            admits(&host, device(0x21), alice.user_id(), 0).is_err(),
            "room that ended still admits"
        );
        // What it left here is not credit on a promise: the others keep the
        // whole of that share.
        host.book.give(room(0, 0), now_unix());
        present(&host, &bob, 0x22, 700);
        assert_eq!(
            admits(&host, device(0x22), bob.user_id(), 300),
            Ok(()),
            "ending one account's room left the others no credit here"
        );
    }

    #[test]
    fn red_team_an_account_that_rewrites_in_a_loop_spends_its_day_not_the_hosts_bandwidth() {
        // Rodin, 2026-11-29: room was bounded, traffic over time was not. An
        // account writing, deleting and rewriting inside its room never fills
        // it, and made a host receive without end. Its day's share is twice
        // its room (never under the floor); the next day gives it back, and
        // another account's share is its own. Sabotage: drop `day_allows`.
        let host = host();
        let (alice, bob) = (account(0xA1).user_id(), account(0xB2).user_id());
        let room = 10 * DAILY_FLOOR;
        let share = room * DAILY_SENDS;
        for _ in 0..DAILY_SENDS * 10 {
            assert_eq!(host.book.day_allows(alice, DAILY_FLOOR, room, 0, 7), Ok(()));
            host.book.count_sent(alice, DAILY_FLOOR, 7);
        }
        let past = host.book.day_allows(alice, 1, room, 0, 7);
        assert!(
            past.as_ref().is_err_and(|why| why.starts_with(DAILY_SHARE)),
            "an account sent past twice its room in a day ({share} bytes): {past:?}"
        );
        assert_eq!(
            host.book.day_allows(bob, 1, room, 0, 7),
            Ok(()),
            "one account's day spent another's"
        );
        assert_eq!(
            host.book.day_allows(alice, 1, room, 0, 8),
            Ok(()),
            "the next day did not give it back"
        );
        assert_eq!(
            host.book.day_allows(bob, DAILY_FLOOR, 1, 0, 8),
            Ok(()),
            "a newcomer with a small room could not send its first files"
        );
    }

    #[test]
    fn an_account_past_its_share_uses_what_the_host_has_spare_and_never_anothers_share() {
        // A heavy honest use (an app's cache) on an idle host goes on past
        // its guaranteed share; once the host's day is busy, it stops, and
        // the account that sent nothing still has its whole share.
        // Sabotage: refuse past the guaranteed share whatever the host has.
        let host = host();
        let (cache, quiet) = (account(0xC1).user_id(), account(0xD2).user_id());
        let room = DAILY_FLOOR;
        let host_pledge = 10 * DAILY_FLOOR;
        let capacity = host_pledge * HOST_DAILY_SENDS;
        let mut sent = 0;
        while sent + DAILY_FLOOR <= capacity {
            assert_eq!(
                host.book
                    .day_allows(cache, DAILY_FLOOR, room, host_pledge, 3),
                Ok(()),
                "refused at {sent} bytes on an idle host"
            );
            host.book.count_sent(cache, DAILY_FLOOR, 3);
            sent += DAILY_FLOOR;
        }
        assert!(
            sent > room * DAILY_SENDS,
            "the test never went past the share"
        );
        assert!(
            host.book
                .day_allows(cache, DAILY_FLOOR, room, host_pledge, 3)
                .is_err_and(|why| why.starts_with(DAILY_SHARE)),
            "an account took past the host's whole day"
        );
        assert_eq!(
            host.book
                .day_allows(quiet, room * DAILY_SENDS, room, host_pledge, 3),
            Ok(()),
            "a busy cache took another account's guaranteed share"
        );
    }

    #[test]
    fn a_host_in_application_mode_takes_a_far_larger_day() {
        // An application host is chosen for bandwidth: what stops an account
        // on an ordinary host passes on it, and it still has a day.
        // Sabotage: ignore application mode in `day_allows`.
        let host = host();
        let alice = account(0xA1).user_id();
        let room = DAILY_FLOOR;
        let ordinary = room * DAILY_SENDS;
        host.book.count_sent(alice, ordinary, 4);
        assert!(
            host.book.day_allows(alice, 1, room, 0, 4).is_err(),
            "an ordinary host took past its day"
        );
        host.book.set_app_mode(true);
        assert_eq!(
            host.book.day_allows(alice, room, room, 0, 4),
            Ok(()),
            "an application host held an account to an ordinary day"
        );
        host.book
            .count_sent(alice, room * APP_DAILY_SENDS.0 - ordinary, 4);
        assert!(
            host.book.day_allows(alice, 1, room, 0, 4).is_err(),
            "an application host has no day at all"
        );
    }

    #[test]
    fn red_team_a_crowd_of_accounts_cannot_grow_the_days_count_past_its_bound() {
        // CI review: one row per account a day, cleared at midnight, grew
        // with every account that sent. Past the bound a new account waits
        // for tomorrow; one already counted goes on. Sabotage: drop the bound.
        let host = host();
        for n in 0..MAX_SENT_ACCOUNTS {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&(n as u64).to_le_bytes());
            host.book.count_sent(UserId::from_bytes(bytes), 1, 9);
        }
        let late = account(0xF1).user_id();
        assert!(
            host.book.day_allows(late, 1, DAILY_FLOOR, 0, 9).is_err(),
            "the count grew past its bound"
        );
        assert_eq!(
            host.book
                .day_allows(UserId::from_bytes([0; 32]), 1, DAILY_FLOOR, 0, 9),
            Ok(()),
            "an account already counted was turned away"
        );
        assert_eq!(
            host.book.day_allows(late, 1, DAILY_FLOOR, 0, 10),
            Ok(()),
            "the next day did not start over"
        );
    }

    #[test]
    fn red_team_the_hosts_own_admission_asks_the_days_share() {
        // Through `admits`: an account whose day is spent is refused there,
        // before anything is stored. Sabotage: drop `day_allows` in `admits`.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 700);
        host.book
            .count_sent(alice.user_id(), DAILY_FLOOR, now_unix() / DAY);
        let refused = admits(&host, device(0x11), alice.user_id(), 1);
        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.starts_with(DAILY_SHARE)),
            "an account past its day's share was admitted: {refused:?}"
        );
    }

    #[test]
    fn red_team_an_account_stores_at_most_three_sevenths_of_its_pledge() {
        // The 30/70 bargain, held by the host. Pledge 700 earns 300, inside
        // the share lent on promises. Sabotage: no allowance.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 700);
        holds(&host, alice.user_id(), 1, 299);
        assert_eq!(admits(&host, device(0x11), alice.user_id(), 1), Ok(()));
        let past = admits(&host, device(0x11), alice.user_id(), 2);
        assert!(
            past.as_ref()
                .is_err_and(|why| why.starts_with(ACCOUNT_FULL)),
            "an account stored past what its pledge earns: {past:?}"
        );
    }

    #[test]
    fn red_team_a_giant_self_signed_claim_takes_at_most_the_share_lent_on_promises() {
        // Found by Rodin on the plan: every node holds its account key, so a
        // petabyte pledge costs nothing to sign. Sabotage: skip the share.
        let host = host();
        let mallory = account(0xEE);
        present(&host, &mallory, 0x66, 1 << 50);
        holds(&host, mallory.user_id(), 1, 300);
        assert_eq!(
            admits(&host, device(0x66), mallory.user_id(), 1),
            Err(UNPROVEN_FULL.to_owned()),
            "a petabyte claim nobody tested took more than the share lent on promises"
        );
    }

    #[test]
    fn red_team_one_passed_audit_does_not_open_the_host_to_a_giant_claim() {
        // Found by the redteam agent on the first version, which exempted an
        // account from the share once a device had passed one audit: "host
        // me one chunk once" then let a petabyte claim take the host.
        // Sabotage: count a passed audit as proof, whatever it holds.
        let host = host();
        let mallory = account(0xEE);
        present(&host, &mallory, 0x66, 1 << 50);
        host.store.note_audit(&device(0x66), true).unwrap();
        holds(&host, mallory.user_id(), 1, 300);
        assert_eq!(
            admits(&host, device(0x66), mallory.user_id(), 1),
            Err(UNPROVEN_FULL.to_owned())
        );
    }

    #[test]
    fn red_team_throwaway_accounts_share_one_quota_lent_on_promises() {
        // Immediate credit renews with every new account. Two of them, 200
        // each, against a share of 300: the second is cut at 100.
        let host = host();
        let (one, two) = (account(0xE1), account(0xE2));
        present(&host, &one, 0x61, 7_000);
        present(&host, &two, 0x62, 7_000);
        holds(&host, one.user_id(), 1, 200);
        holds(&host, two.user_id(), 2, 100);
        assert!(
            admits(&host, device(0x62), two.user_id(), 1).is_err(),
            "a second throwaway account got a fresh share of its own"
        );
    }

    #[test]
    fn a_newcomer_stores_at_once_and_earns_more_by_hosting() {
        // Nicolas's rule: the space offered gives credit immediately, inside
        // the share; and what an account hosts for this host earns room on
        // its own, past the share, at the same ratio.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 1 << 30);
        assert_eq!(admits(&host, device(0x11), alice.user_id(), 300), Ok(()));
        holds(&host, alice.user_id(), 1, 300);
        assert!(admits(&host, device(0x11), alice.user_id(), 1).is_err());
        let proved = hosts_for_the_host(&host, device(0x11));
        let earned = Split::DEFAULT.room_earned(proved);
        assert!(earned > 0, "fixture: the device proved nothing");
        // A refusal recounts at most once a second (`RECOUNT_ON_REFUSAL`).
        std::thread::sleep(RECOUNT_ON_REFUSAL + Duration::from_millis(50));
        assert_eq!(admits(&host, device(0x11), alice.user_id(), earned), Ok(()));
    }

    #[test]
    fn red_team_a_contradicted_account_keeps_only_what_it_proved() {
        // Nicolas's rule for a contradicted offer: room_earned(proved), the
        // same ratio, so cheating never earns more than playing straight.
        // Sabotage: ignore `paused`.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 1 << 30);
        present(&host, &alice, 0x12, 1 << 30);
        let earned = Split::DEFAULT.room_earned(hosts_for_the_host(&host, device(0x11)));
        for _ in 0..FAILURES_BEFORE_PAUSE {
            host.store.note_audit(&device(0x12), false).unwrap();
        }
        assert_eq!(admits(&host, device(0x11), alice.user_id(), earned), Ok(()));
        let past = admits(&host, device(0x11), alice.user_id(), earned + 1);
        assert!(
            past.as_ref()
                .is_err_and(|why| why.starts_with(CONTRADICTED)),
            "a contradicted account stored past what it proved: {past:?}"
        );
    }

    #[test]
    fn red_team_a_device_paused_for_its_audits_proves_nothing() {
        // Host a lot, throw it away, fail the audits: the records the host
        // wrote before the pause are still on its ledger, because a failed
        // challenge withdraws only the chunk it asked about. Counting them as
        // proof would let the cheat keep the credit it was paused for.
        // Sabotage: count a paused device's records as proof.
        let host = host();
        let mallory = account(0xEE);
        present(&host, &mallory, 0x66, 1 << 30);
        let recorded = hosts_for_the_host(&host, device(0x66));
        assert!(
            recorded > 0,
            "fixture: the device was recorded as holding nothing"
        );
        for _ in 0..FAILURES_BEFORE_PAUSE {
            host.store.note_audit(&device(0x66), false).unwrap();
        }
        assert!(
            host.store.reliability(&device(0x66)).unwrap().paused,
            "fixture: the device is not paused"
        );
        let stored = admits(&host, device(0x66), mallory.user_id(), 1);
        assert!(
            stored
                .as_ref()
                .is_err_and(|why| why.starts_with(CONTRADICTED)),
            "a device paused for failing audits was still credited with what it no longer holds: {stored:?}"
        );
    }

    /// Now, as the host's clock reads it: what `note_peer_full` is stamped
    /// with on the push path.
    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    #[test]
    fn red_team_a_terabyte_claim_from_a_device_that_refused_this_host_loses_its_credit() {
        // §8 1c (i). The claim is self-signed, so its pledge is a promise this
        // host can test only one way: by offering the device its own chunks.
        // The push path does that every round it dials the device, and a
        // `PledgeFull` refusal is stamped (`note_peer_full`). A device that
        // claims a terabyte and refuses this host's data has been tested and
        // found to offer less than it said; it keeps only what it proved.
        // Sabotage: ignore the refusal.
        let host = host();
        let mallory = account(0xEE);
        present(&host, &mallory, 0x66, 1 << 40);
        assert_eq!(
            admits(&host, device(0x66), mallory.user_id(), 1),
            Ok(()),
            "fixture: an untested terabyte claim should get credit at once"
        );
        host.store.note_peer_full(&device(0x66), now()).unwrap();
        let refused = admits(&host, device(0x66), mallory.user_id(), 1);
        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.starts_with(ACCOUNT_FULL)),
            "a device that refused this host's chunks for a full pledge was still \
             credited with the terabyte it claimed: {refused:?}"
        );
    }

    #[test]
    fn a_device_that_refused_this_host_keeps_what_it_proved_and_its_siblings_pledges() {
        // Not a sanction: an honest device that is full of other accounts'
        // data is credited here with what it holds for this host, the same
        // ratio, and the account's other devices keep their own pledges. The
        // red-team test above must not pass on a book that refuses everything.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 1 << 40);
        let earned = Split::DEFAULT.room_earned(hosts_for_the_host(&host, device(0x11)));
        assert!(earned > 0, "fixture: the device proved nothing");
        host.store.note_peer_full(&device(0x11), now()).unwrap();
        assert_eq!(admits(&host, device(0x11), alice.user_id(), earned), Ok(()));
        assert!(
            admits(&host, device(0x11), alice.user_id(), earned + 1).is_err(),
            "a full device was credited past what it proved"
        );
        present(&host, &alice, 0x12, 700);
        assert_eq!(
            admits(&host, device(0x12), alice.user_id(), earned + 300),
            Ok(()),
            "one full device took its siblings' pledges with it"
        );
    }

    #[test]
    fn a_refusal_older_than_the_retry_no_longer_counts() {
        // A device whose owner raised its pledge, or that freed room, is
        // probed again after `FULL_RETRY`; until it refuses again its claim
        // is what it was. Otherwise one full afternoon is a life sentence.
        let host = host();
        let alice = account(0xA1);
        present(&host, &alice, 0x11, 700);
        let long_ago = now() - itsanas_net::session::FULL_RETRY - 1;
        host.store.note_peer_full(&device(0x11), long_ago).unwrap();
        assert_eq!(admits(&host, device(0x11), alice.user_id(), 300), Ok(()));
    }

    #[test]
    fn red_team_a_device_cannot_store_under_another_accounts_name() {
        // Including the host's own: a stranger writing under the host's
        // owner id would take the exemption the host's own devices get.
        let host = host();
        present(&host, &account(0xA1), 0x11, 7_000);
        assert!(admits(&host, device(0x11), host.store.owner(), 1).is_err());
        assert!(admits(&host, device(0x11), account(0xB2).user_id(), 1).is_err());
    }
}
