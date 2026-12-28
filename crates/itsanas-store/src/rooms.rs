//! Room an account gives another on its machines that host, and the accounts
//! it takes room from.
//!
//! Somebody who can lend nothing earns nothing: a phone, a small laptop. An
//! account with space to spare gives them some, by name, and each of its
//! machines that hosts lets that account store so much beyond what its pledge
//! earns there. Giving no more ends it for what is new; what is already held
//! stays (`ECONOMICS.md`: data is never deleted as a sanction).
//!
//! Both sides are the account's choice, made on any of its machines: empty
//! files whose paths say them, as [`crate::copies`] does.

use itsanas_crypto::UserId;

use crate::{Result, catalogue, promises, store::Store, vault::Vault};

/// Where what the account gives lives:
/// `<account>/<bytes>+<until>+<price>+<most>+<name>`.
const GIVEN: &str = ".itsanas/room-given/";
/// Where the accounts it takes room from live: `<account>/+<name>`, and
/// `<account>/-<name>` once it takes none any more. A sign first: a name alone
/// may be one Windows cannot hold (`con`).
const FROM: &str = ".itsanas/room-from/";

/// Most accounts one gives room to.
pub const MAX_GIVEN: usize = 64;
/// Most accounts one takes room from: a round dials the machines of each.
pub const MAX_FROM: usize = 8;

/// Room given to one account, on each machine that hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub to: UserId,
    /// Its name when the room was given, for a person to read.
    pub name: String,
    pub bytes: u64,
    /// When it ends (unix seconds); `None` for no end.
    pub until: Option<u64>,
    /// In thousandths of a test credit a terabyte a period; 0 is free.
    pub price: u64,
    /// The most it was ever given: what is held of that was let in as room,
    /// and stays that once the room is ended.
    pub most: u64,
}

impl Given {
    /// Whether anything is given still: an ended one is kept, for `most` and
    /// so that a machine that gave more meanwhile does not give it again.
    #[must_use]
    pub const fn stands(&self) -> bool {
        self.bytes > 0
    }
}

/// An account this one takes room from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub account: UserId,
    pub name: String,
    /// Room is taken from it no more: its machines are still asked for what
    /// they keep, and given nothing.
    pub left: bool,
}

/// Both sides, read in one walk of the account's files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rooms {
    pub given: Vec<Given>,
    pub from: Vec<Source>,
}

impl Rooms {
    /// What the account says.
    ///
    /// # Errors
    ///
    /// When the store or the vault cannot be read.
    pub fn read(store: &Store, vault: &Vault) -> Result<Self> {
        Ok(Self::among(&catalogue::reserved(store, vault)?))
    }

    /// Two choices made apart for one account read as the smaller, and as the
    /// one that ends first.
    pub(crate) fn among(listed: &[String]) -> Self {
        let mut rooms = Self::default();
        for path in listed {
            if let Some(given) = path.strip_prefix(GIVEN).and_then(parse_given) {
                if let Some(kept) = rooms.given.iter_mut().find(|kept| kept.to == given.to) {
                    kept.bytes = kept.bytes.min(given.bytes);
                    kept.price = kept.price.min(given.price);
                    kept.most = kept.most.max(given.most);
                    kept.until = [kept.until, given.until].into_iter().flatten().min();
                } else if !given.stands() || rooms.giving().count() < MAX_GIVEN {
                    rooms.given.push(given);
                }
            } else if let Some(source) = path.strip_prefix(FROM).and_then(parse_source) {
                if let Some(kept) = rooms
                    .from
                    .iter_mut()
                    .find(|kept| kept.account == source.account)
                {
                    // Left on one machine and taken again on another: taken.
                    kept.left &= source.left;
                } else if source.left || rooms.taking().count() < MAX_FROM {
                    rooms.from.push(source);
                }
            }
        }
        for promise in promises::among(listed) {
            for used in &promise.uses {
                let has = promise.joined() == Some(used);
                rooms.promised(used, if has { promise.bytes } else { 0 }, promise.bytes);
            }
        }
        rooms
    }

    /// `used` has `bytes` by an invitation that promised `most`: the larger
    /// of it and what it is given by name, on the terms of the larger.
    fn promised(&mut self, used: &promises::Use, bytes: u64, most: u64) {
        let found = self.given.iter().position(|kept| kept.to == used.account);
        if let Some(kept) = found.map(|at| &mut self.given[at]) {
            kept.most = kept.most.max(most);
            if bytes > 0 && bytes >= kept.bytes {
                kept.bytes = bytes;
                kept.until = None;
                kept.price = 0;
            }
        } else if bytes == 0 || self.giving().count() < MAX_GIVEN {
            self.given.push(Given {
                to: used.account,
                name: used.name.clone(),
                bytes,
                until: None,
                price: 0,
                most,
            });
        }
    }

    /// What is given now.
    pub fn giving(&self) -> impl Iterator<Item = &Given> {
        self.given.iter().filter(|given| given.stands())
    }

    /// The accounts room is taken from now.
    pub fn taking(&self) -> impl Iterator<Item = &Source> {
        self.from.iter().filter(|source| !source.left)
    }
}

fn parse_given(rest: &str) -> Option<Given> {
    let (to, word) = rest.split_once('/')?;
    let mut parts = word.splitn(5, '+');
    let bytes = parts.next()?.parse().ok()?;
    let until: u64 = parts.next()?.parse().ok()?;
    let price = parts.next()?.parse().ok()?;
    let most = parts.next()?.parse().ok()?;
    Some(Given {
        price,
        most,
        to: to.parse().ok()?,
        name: parts.next()?.to_owned(),
        bytes,
        until: (until > 0).then_some(until),
    })
}

fn parse_source(rest: &str) -> Option<Source> {
    let (account, word) = rest.split_once('/')?;
    let left = word.starts_with('-');
    Some(Source {
        account: account.parse().ok()?,
        name: word.strip_prefix(['+', '-'])?.to_owned(),
        left,
    })
}

/// Give `given`, in place of what was given to the same account, by name or
/// by an invitation; no bytes end it.
///
/// # Errors
///
/// When the store cannot be written.
pub fn give(store: &Store, vault: &Vault, given: &Given) -> Result<()> {
    let word = format!(
        "{}+{}+{}+{}+{}",
        given.bytes,
        given.until.unwrap_or(0),
        given.price,
        given.most.max(given.bytes),
        given.name
    );
    catalogue::choose(store, vault, &format!("{GIVEN}{}/", given.to), &word)?;
    for promise in promises::read(store, vault)? {
        if promise
            .joined()
            .is_some_and(|used| used.account == given.to)
        {
            promises::end(store, &promise)?;
        }
    }
    Ok(())
}

/// Take room from `source`, or no more when it is left.
///
/// # Errors
///
/// When the store cannot be written.
pub fn take_from(store: &Store, vault: &Vault, source: &Source) -> Result<()> {
    let prefix = format!("{FROM}{}/", source.account);
    let sign = if source.left { '-' } else { '+' };
    catalogue::choose(store, vault, &prefix, &format!("{sign}{}", source.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_given_twice_apart_reads_as_the_smaller_and_the_first_to_end() {
        let (alice, bob) = (UserId::from_bytes([1; 32]), UserId::from_bytes([2; 32]));
        let listed = [
            format!("{GIVEN}{bob}/200+0+0+200+bob"),
            format!("{GIVEN}{bob}/50+900+0+300+bob"),
            format!("{GIVEN}{bob}/90+950+0+90+bob"),
            format!("{GIVEN}{bob}/90"),
            format!("{GIVEN}not-an-account/90+0+0+90+bob"),
            format!("{FROM}{alice}/+alice"),
            format!("{FROM}{alice}/-alice"),
            "photos/a.jpg".to_owned(),
        ];
        let rooms = Rooms::among(&listed);
        assert_eq!(
            rooms.given,
            [Given {
                to: bob,
                name: "bob".to_owned(),
                bytes: 50,
                until: Some(900),
                price: 0,
                most: 300,
            }],
            "two choices made apart gave more, or longer, than one of them said"
        );
        assert_eq!(rooms.from.len(), 1, "{rooms:?}");
        assert_eq!(rooms.from[0].account, alice);
        assert!(!rooms.from[0].left, "left on one machine, taken on another");
    }

    /// Room raised on one machine while another ended it: it stays ended.
    /// Sabotage: read the larger of the two.
    #[test]
    fn red_team_room_ended_is_not_given_again_by_a_machine_that_did_not_know() {
        let bob = UserId::from_bytes([2; 32]);
        let listed = [
            format!("{GIVEN}{bob}/0+0+0+200+bob"),
            format!("{GIVEN}{bob}/500+0+0+500+bob"),
        ];
        let rooms = Rooms::among(&listed);
        assert_eq!(rooms.giving().count(), 0, "{rooms:?}");
        assert_eq!(rooms.given[0].most, 500);
    }

    /// Account names Windows keeps for itself are names like others here.
    /// Sabotage: write the name with no sign before it.
    #[test]
    fn red_team_an_account_named_as_a_windows_device_can_be_taken_room_from() {
        for sign in ["+", "-"] {
            let path = format!("{FROM}{}/{sign}con", UserId::from_bytes([1; 32]));
            assert!(crate::path::validate(&path).is_ok(), "{path}");
            assert_eq!(Rooms::among(&[path]).from[0].name, "con");
        }
    }

    #[test]
    fn red_team_a_long_list_of_sources_is_cut() {
        let listed: Vec<String> = (0..=u8::try_from(MAX_FROM).unwrap())
            .map(|n| format!("{FROM}{}/+n", UserId::from_bytes([n; 32])))
            .collect();
        assert_eq!(
            Rooms::among(&listed).from.len(),
            MAX_FROM,
            "a list of accounts without end is dialled every round"
        );
    }
}
