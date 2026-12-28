//! Room promised to whoever shows a secret first (`itsanas invite --room`),
//! and the secrets this account was given to show.
//!
//! The account keeps the hash of a secret, never the secret. As
//! [`crate::rooms`], all of it is empty files whose paths say it, so every
//! machine of the account honours a promise made on one.
//!
//! What happens to a promise is added beside it and nothing is replaced: two
//! machines that did not see each other each write their own file, and both
//! files read the same everywhere once they meet.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use itsanas_crypto::UserId;

use crate::{Result, catalogue, store::Store, vault::Vault};

/// `<hash>/o+<bytes>+<until>+<made>+<whom>`, `<hash>/u+<at>+<account>+<name>`
/// for each account that showed the secret, `<hash>/x` once it is over.
const PROMISED: &str = ".itsanas/invitations/";
/// `<inviter>/<secret>+<until>+<bytes>+<name>`: what is still to be shown.
const TO_SHOW: &str = ".itsanas/invited/";

/// Most invitations that wait at once.
pub const MAX_WAITING: usize = 32;
/// Most secrets kept to be shown.
pub const MAX_TO_SHOW: usize = 8;
/// Longest word saying whom an invitation is for.
const MAX_WORD: usize = 40;
/// How long one nobody used stays listed after its end.
const LISTED_FOR: u64 = 30 * 24 * 60 * 60;

/// An account that showed the secret.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    pub at: u64,
    pub account: UserId,
    pub name: String,
}

/// Room promised to the first account that shows the secret of `code`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promise {
    /// The hash of the secret.
    pub code: [u8; 32],
    pub bytes: u64,
    /// Until when the secret can be shown (unix seconds). The room has no end.
    pub until: u64,
    pub made: u64,
    /// Whom it is meant for, in the inviter's words.
    pub word: String,
    /// The accounts that showed it, the one that has the room first: the
    /// earliest, then the smallest id, so every machine says the same one.
    pub uses: Vec<Use>,
    /// Taken back, or the room ended.
    pub over: bool,
}

impl Promise {
    /// The account that has the room, while it does.
    #[must_use]
    pub fn joined(&self) -> Option<&Use> {
        self.uses.first().filter(|_| !self.over)
    }

    /// Whether an account may still show its secret at `now`.
    #[must_use]
    pub fn waits(&self, now: u64) -> bool {
        !self.over && self.uses.is_empty() && now < self.until
    }

    fn folder(&self) -> String {
        format!("{PROMISED}{}/", hex(&self.code))
    }
}

/// A secret this account shows the machines of `inviter`.
#[derive(Clone, PartialEq, Eq)]
pub struct ToShow {
    pub inviter: UserId,
    pub secret: [u8; 32],
    pub until: u64,
    pub bytes: u64,
    /// The inviter's name.
    pub name: String,
}

impl std::fmt::Debug for ToShow {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("ToShow")
            .field("inviter", &self.inviter)
            .field("until", &self.until)
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// What the account keeps of `secret`.
#[must_use]
pub fn code_of(secret: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key("itsanas v1 room invitation", secret)
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = [0; 32];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
    }
    Some(out)
}

/// `typed` as the end of a path every machine can hold.
#[must_use]
pub fn word(typed: &str) -> String {
    let kept: String = typed
        .chars()
        .map(|c| match c {
            '/' | '\\' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(MAX_WORD)
        .collect();
    kept.trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_owned()
}

/// Every invitation of the account, the last made first.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn read(store: &Store, vault: &Vault) -> Result<Vec<Promise>> {
    Ok(among(&catalogue::reserved_under(store, vault, PROMISED)?))
}

pub(crate) fn among(listed: &[String]) -> Vec<Promise> {
    let mut offers: BTreeMap<[u8; 32], Promise> = BTreeMap::new();
    let mut said: BTreeMap<[u8; 32], (Vec<Use>, bool)> = BTreeMap::new();
    for path in listed {
        let Some((code, what)) = path
            .strip_prefix(PROMISED)
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(code, what)| Some((unhex(code)?, what)))
        else {
            continue;
        };
        if what == "x" {
            said.entry(code).or_default().1 = true;
        } else if let Some(used) = what.strip_prefix("u+").and_then(parse_use) {
            said.entry(code).or_default().0.push(used);
        } else if let Some(offer) = what.strip_prefix("o+").and_then(|of| parse_offer(code, of)) {
            offers.insert(code, offer);
        }
    }
    let mut out: Vec<Promise> = offers.into_values().collect();
    for promise in &mut out {
        if let Some((mut uses, over)) = said.remove(&promise.code) {
            uses.sort_unstable();
            promise.uses = uses;
            promise.over = over;
        }
    }
    out.sort_by_key(|promise| (std::cmp::Reverse(promise.made), promise.code));
    out
}

fn parse_offer(code: [u8; 32], rest: &str) -> Option<Promise> {
    let mut parts = rest.splitn(4, '+');
    Some(Promise {
        code,
        bytes: parts.next()?.parse().ok()?,
        until: parts.next()?.parse().ok()?,
        made: parts.next()?.parse().ok()?,
        word: parts.next()?.to_owned(),
        uses: Vec::new(),
        over: false,
    })
}

fn parse_use(rest: &str) -> Option<Use> {
    let mut parts = rest.splitn(3, '+');
    Some(Use {
        at: parts.next()?.parse().ok()?,
        account: parts.next()?.parse().ok()?,
        name: parts.next()?.to_owned(),
    })
}

fn add(store: &Store, path: &str) -> Result<()> {
    store.write_file(path, b"")?;
    store.flush_segment()?;
    Ok(())
}

/// Promise what `promise` says, and drop from the list those nobody used that
/// are long over.
///
/// # Errors
///
/// When the store cannot be written.
pub fn offer(store: &Store, vault: &Vault, promise: &Promise) -> Result<()> {
    for old in read(store, vault)? {
        if old.uses.is_empty() && old.until.saturating_add(LISTED_FOR) < promise.made {
            for path in catalogue::reserved_under(store, vault, &old.folder())? {
                catalogue::remove_known(store, vault, &path)?;
            }
        }
    }
    let Promise {
        bytes, until, made, ..
    } = promise;
    let word = word(&promise.word);
    add(
        store,
        &format!("{}o+{bytes}+{until}+{made}+{word}", promise.folder()),
    )
}

/// `used` showed the secret of `promise`.
///
/// # Errors
///
/// When the store cannot be written.
pub fn spend(store: &Store, promise: &Promise, used: &Use) -> Result<()> {
    let Use { at, account, name } = used;
    let name = word(name);
    add(
        store,
        &format!("{}u+{at}+{account}+{name}", promise.folder()),
    )
}

/// Take `promise` back, or end the room it gave.
///
/// # Errors
///
/// When the store cannot be written.
pub fn end(store: &Store, promise: &Promise) -> Result<()> {
    add(store, &format!("{}x", promise.folder()))
}

/// The secrets still to be shown.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn to_show(store: &Store, vault: &Vault) -> Result<Vec<ToShow>> {
    let listed = catalogue::reserved_under(store, vault, TO_SHOW)?;
    Ok(listed.iter().filter_map(|path| parse_shown(path)).collect())
}

fn parse_shown(path: &str) -> Option<ToShow> {
    let (inviter, rest) = path.strip_prefix(TO_SHOW)?.split_once('/')?;
    let mut parts = rest.splitn(4, '+');
    Some(ToShow {
        inviter: inviter.parse().ok()?,
        secret: unhex(parts.next()?)?,
        until: parts.next()?.parse().ok()?,
        bytes: parts.next()?.parse().ok()?,
        name: parts.next()?.to_owned(),
    })
}

fn shown_path(shown: &ToShow) -> String {
    let ToShow {
        inviter,
        until,
        bytes,
        ..
    } = shown;
    let (secret, name) = (hex(&shown.secret), word(&shown.name));
    format!("{TO_SHOW}{inviter}/{secret}+{until}+{bytes}+{name}")
}

/// Keep `shown` to be shown, by every machine of the account.
///
/// # Errors
///
/// When the store cannot be written.
pub fn keep(store: &Store, shown: &ToShow) -> Result<()> {
    add(store, &shown_path(shown))
}

/// Show `shown` no more.
///
/// # Errors
///
/// When the store cannot be written.
pub fn forget(store: &Store, vault: &Vault, shown: &ToShow) -> Result<()> {
    catalogue::remove_known(store, vault, &shown_path(shown))?;
    store.flush_segment()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::Rooms;

    const GB: u64 = 1_000_000_000;

    fn account(n: u8) -> UserId {
        UserId::from_bytes([n; 32])
    }

    fn said(code: u8, what: &str) -> String {
        format!("{PROMISED}{}/{what}", hex(&[code; 32]))
    }

    /// Two accounts showed one secret to two machines that did not see each
    /// other: whatever order the files are read in, the same one has the room
    /// and the other has none. Sabotage: keep the uses in the order they came.
    #[test]
    fn red_team_one_invitation_used_twice_apart_gives_the_room_to_one() {
        let (bob, carol) = (account(2), account(3));
        let mut listed = vec![
            said(1, &format!("u+500+{carol}+carol")),
            said(1, &format!("u+400+{bob}+bob")),
            said(1, "o+200000000000+900+100+Bob"),
        ];
        for _ in 0..2 {
            let rooms = Rooms::among(&listed);
            let giving: Vec<_> = rooms.giving().map(|given| given.to).collect();
            assert_eq!(giving, [bob], "{rooms:?}");
            let lost = rooms.given.iter().find(|given| given.to == carol);
            assert_eq!(
                lost.map(|given| (given.bytes, given.most)),
                Some((0, 200 * GB)),
                "what was let in meanwhile is not held any more"
            );
            listed.reverse();
        }
        listed.push(said(1, "x"));
        assert_eq!(Rooms::among(&listed).giving().count(), 0, "taken back");
    }

    /// Room somebody has already is not made smaller by an invitation, nor
    /// given twice. Sabotage: add the two.
    #[test]
    fn an_invitation_used_by_somebody_given_room_already_gives_the_larger() {
        let bob = account(2);
        let mut listed = vec![
            format!(".itsanas/room-given/{bob}/50+900+7+300+bob"),
            said(1, "o+200+900+100+"),
            said(1, &format!("u+400+{bob}+bob")),
        ];
        let read = |listed: &[String]| Rooms::among(listed).given[0].clone();
        let given = read(&listed);
        assert_eq!(
            (given.bytes, given.until, given.price, given.most),
            (200, None, 0, 300)
        );
        listed[0] = format!(".itsanas/room-given/{bob}/500+900+7+500+bob");
        let given = read(&listed);
        assert_eq!((given.bytes, given.until, given.price), (500, Some(900), 7));
    }

    /// What a person types never makes a path a machine refuses. Sabotage:
    /// write the word as typed.
    #[test]
    fn red_team_the_word_saying_whom_an_invitation_is_for_is_a_path_every_machine_holds() {
        for typed in [
            "my sister",
            "../../x",
            "a\\b\n",
            "con",
            "Bob. . ",
            "...",
            "",
            &"é".repeat(300),
        ] {
            let path = said(1, &format!("o+1+2+3+{}", word(typed)));
            assert!(crate::path::validate(&path).is_ok(), "{path}");
            assert_eq!(among(&[path]).len(), 1, "{typed:?}");
        }
        assert_eq!(word("Bob+Jo"), "Bob+Jo");
        let path = said(1, "o+1+2+3+Bob+Jo");
        assert_eq!(among(&[path])[0].word, "Bob+Jo");
    }
}
