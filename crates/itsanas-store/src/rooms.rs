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

use crate::{Result, catalogue, store::Store, vault::Vault};

/// Where what the account gives lives: `<account>/<bytes>+<until>+<price>+<name>`.
const GIVEN: &str = ".itsanas/room-given/";
/// Where the accounts it takes room from live: `<account>/<name>`.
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
}

/// An account this one takes room from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub account: UserId,
    pub name: String,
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
    fn among(listed: &[String]) -> Self {
        let mut rooms = Self::default();
        for path in listed {
            if let Some(given) = path.strip_prefix(GIVEN).and_then(parse_given) {
                if let Some(kept) = rooms.given.iter_mut().find(|kept| kept.to == given.to) {
                    kept.bytes = kept.bytes.min(given.bytes);
                    kept.price = kept.price.min(given.price);
                    kept.until = [kept.until, given.until].into_iter().flatten().min();
                } else if rooms.given.len() < MAX_GIVEN {
                    rooms.given.push(given);
                }
            } else if let Some(source) = path.strip_prefix(FROM).and_then(parse_source)
                && rooms.from.len() < MAX_FROM
                && !rooms.from.iter().any(|kept| kept.account == source.account)
            {
                rooms.from.push(source);
            }
        }
        rooms
    }
}

fn parse_given(rest: &str) -> Option<Given> {
    let (to, word) = rest.split_once('/')?;
    let mut parts = word.splitn(4, '+');
    let bytes = parts.next()?.parse().ok()?;
    let until: u64 = parts.next()?.parse().ok()?;
    let price = parts.next()?.parse().ok()?;
    Some(Given {
        price,
        to: to.parse().ok()?,
        name: parts.next()?.to_owned(),
        bytes,
        until: (until > 0).then_some(until),
    })
}

fn parse_source(rest: &str) -> Option<Source> {
    let (account, name) = rest.split_once('/')?;
    Some(Source {
        account: account.parse().ok()?,
        name: name.to_owned(),
    })
}

/// Give `given`, in place of what was given to the same account.
///
/// # Errors
///
/// When the store cannot be written.
pub fn give(store: &Store, vault: &Vault, given: &Given) -> Result<()> {
    let word = format!(
        "{}+{}+{}+{}",
        given.bytes,
        given.until.unwrap_or(0),
        given.price,
        given.name
    );
    catalogue::choose(store, vault, &format!("{GIVEN}{}/", given.to), &word)
}

/// Give `to` nothing more.
///
/// # Errors
///
/// When the store cannot be written.
pub fn end(store: &Store, vault: &Vault, to: UserId) -> Result<()> {
    catalogue::unchoose(store, vault, &format!("{GIVEN}{to}/"))
}

/// Take room from `source`.
///
/// # Errors
///
/// When the store cannot be written.
pub fn take_from(store: &Store, vault: &Vault, source: &Source) -> Result<()> {
    let prefix = format!("{FROM}{}/", source.account);
    catalogue::choose(store, vault, &prefix, &source.name)
}

/// Take no more room from `account`.
///
/// # Errors
///
/// When the store cannot be written.
pub fn leave(store: &Store, vault: &Vault, account: UserId) -> Result<()> {
    catalogue::unchoose(store, vault, &format!("{FROM}{account}/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_given_twice_apart_reads_as_the_smaller_and_the_first_to_end() {
        let (alice, bob) = (UserId::from_bytes([1; 32]), UserId::from_bytes([2; 32]));
        let listed = [
            format!("{GIVEN}{bob}/200+0+0+bob"),
            format!("{GIVEN}{bob}/50+900+0+bob"),
            format!("{GIVEN}{bob}/90+950+0+bob"),
            format!("{GIVEN}{bob}/90"),
            format!("{GIVEN}not-an-account/90+0+0+bob"),
            format!("{FROM}{alice}/alice"),
            format!("{FROM}{alice}/alice-again"),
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
            }],
            "two choices made apart gave more, or longer, than one of them said"
        );
        assert_eq!(rooms.from.len(), 1, "{rooms:?}");
        assert_eq!(rooms.from[0].account, alice);
    }

    #[test]
    fn red_team_a_long_list_of_sources_is_cut() {
        let listed: Vec<String> = (0..=u8::try_from(MAX_FROM).unwrap())
            .map(|n| format!("{FROM}{}/n", UserId::from_bytes([n; 32])))
            .collect();
        assert_eq!(
            Rooms::among(&listed).from.len(),
            MAX_FROM,
            "a list of accounts without end is dialled every round"
        );
    }
}
