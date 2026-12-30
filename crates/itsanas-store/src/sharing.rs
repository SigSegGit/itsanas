//! A folder two accounts keep together: what each agreed to
//! (`docs/SHARED-FOLDERS.md`).
//!
//! An agreement is one row on each side, a file of the account whose path says
//! it ([`crate::rooms`] says rooms the same way), so every machine of the
//! account reads it. Both must stand for anything to move, and one that ended
//! never stands again: the folder is given anew, under another id.

pub mod rule;

use itsanas_crypto::{DeviceId, UserId};

use crate::{Result, catalogue, deletion, error::StoreError, path, store::Store, vault::Vault};

pub use catalogue::past::{
    Folder, Folders, GROUPS, MAX_PAST, Place, Row, Shown, folders, group_of,
};

/// Where the folders this account gives live:
/// `<id>/<sign><rights>+<account>+<name>/<folder>`.
const GIVEN: &str = ".itsanas/shared-given/";
/// Where those it takes part in live, the same way; the folder is where they
/// are here.
const WITH: &str = ".itsanas/shared-with/";

/// What others offer and nobody of this account answered yet, the same way.
const OFFERED: &str = ".itsanas/shared-offered/";

/// The folder of the account that holds what others share with it.
pub const SHARED_WITH_ME: &str = "Shared";

/// The folder that holds the photos of the albums this account shares.
pub const ALBUMS: &str = "Albums";
/// The folder that holds what this account chose to send, under who it is for.
pub const SENT: &str = "Sent";

/// Most offers of others read at once.
pub const MAX_OFFERED: usize = 64;

/// Most folders shared at once, both ways together: each is listed at every
/// session with the other account.
pub const MAX_SHARES: usize = 32;

/// What names one share, drawn when the folder is given from the account's own
/// key, so that two of its machines that give one folder at once give it once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShareId([u8; 16]);

impl ShareId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// A new one.
    ///
    /// # Errors
    ///
    /// When the system gives no random bytes.
    pub fn random() -> Result<Self> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)
            .map_err(|error| StoreError::Corrupt(format!("no random bytes: {error}")))?;
        Ok(Self(bytes))
    }
}

/// The share `path` is an agreement on, if it is one.
pub(crate) fn id_of(path: &str) -> Option<ShareId> {
    let rest = path
        .strip_prefix(GIVEN)
        .or_else(|| path.strip_prefix(WITH))?;
    rest.split_once('/')?.0.parse().ok()
}

impl std::fmt::Display for ShareId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl std::str::FromStr for ShareId {
    type Err = ();

    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(());
        }
        let mut bytes = [0; 16];
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).map_err(|_| ())?;
        }
        Ok(Self(bytes))
    }
}

/// Which side of a share this account is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// It gives the folder, one of its own.
    Gives,
    /// It was given the folder, and accepted.
    Takes,
}

/// One side's word on one shared folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub id: ShareId,
    pub side: Side,
    /// The other account.
    pub account: UserId,
    /// Its name when the share was made, for a person to read.
    pub name: String,
    /// Where the folder is in this account.
    pub folder: String,
    /// Whether the account it was given to may change it.
    pub may_edit: bool,
    /// Whether it goes on: false once this side stopped it, for good.
    pub stands: bool,
}

impl Share {
    /// Whether this side writes what the other has: not the one that gave the
    /// folder to be read only.
    #[must_use]
    pub const fn takes(&self) -> bool {
        self.stands && (self.may_edit || matches!(self.side, Side::Takes))
    }

    /// Whether the other side may read the folder here.
    #[must_use]
    pub const fn is_read(&self) -> bool {
        self.stands && (self.may_edit || matches!(self.side, Side::Gives))
    }

    /// `under`, a path the other side names, in this account; `None` for one
    /// that is not a file of the folder.
    #[must_use]
    pub fn path_here(&self, under: &str) -> Option<String> {
        // Alone first: joined, `C:x` or an absolute path would read as a name.
        path::validate(under).ok()?;
        let here = format!("{}/{under}", self.folder);
        path::validate(&here).ok()?;
        (!deletion::is_reserved(&here)).then_some(here)
    }

    const fn prefix(&self) -> &'static str {
        match self.side {
            Side::Gives => GIVEN,
            Side::Takes => WITH,
        }
    }

    fn word(&self) -> String {
        format!(
            "{}{}+{}+{}/{}",
            if self.stands { '+' } else { '-' },
            if self.may_edit { 'w' } else { 'r' },
            self.account,
            self.name,
            self.folder
        )
    }

    fn parse(side: Side, rest: &str) -> Option<Self> {
        let (id, word) = rest.split_once('/')?;
        let (who, folder) = word.split_once('/')?;
        let (sign, who) = who.split_at_checked(1)?;
        let stands = match sign {
            "+" => true,
            "-" => false,
            _ => return None,
        };
        let mut parts = who.splitn(3, '+');
        let may_edit = match parts.next()? {
            "w" => true,
            "r" => false,
            _ => return None,
        };
        Some(Self {
            id: id.parse().ok()?,
            side,
            account: parts.next()?.parse().ok()?,
            name: parts.next()?.to_owned(),
            folder: folder.to_owned(),
            may_edit,
            stands,
        })
    }
}

/// Every share this account agreed to, those that ended included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shares(Vec<Share>);

impl Shares {
    /// What the account says.
    ///
    /// # Errors
    ///
    /// When the store or the vault cannot be read.
    pub fn read(store: &Store, vault: &Vault) -> Result<Self> {
        let mut listed = catalogue::reserved_under(store, vault, GIVEN)?;
        listed.extend(catalogue::reserved_under(store, vault, WITH)?);
        Ok(Self::among(&listed))
    }

    /// Two words said apart on one share read as the one that lets less
    /// through: ended over standing, read only over editing.
    fn among(listed: &[String]) -> Self {
        let mut shares: Vec<Share> = Vec::new();
        for path in listed {
            let share = path
                .strip_prefix(GIVEN)
                .and_then(|rest| Share::parse(Side::Gives, rest))
                .or_else(|| {
                    path.strip_prefix(WITH)
                        .and_then(|rest| Share::parse(Side::Takes, rest))
                });
            let Some(mut share) = share else { continue };
            // Written by no version of this program.
            share.stands &= names_a_folder(&share.folder).is_none();
            match shares.iter_mut().find(|kept| kept.id == share.id) {
                None => shares.push(share),
                Some(kept) if kept.account != share.account || kept.side != share.side => {
                    kept.stands = false;
                }
                Some(kept) => {
                    kept.stands &= share.stands;
                    kept.may_edit &= share.may_edit;
                    if share.folder < kept.folder {
                        kept.folder = share.folder;
                    }
                }
            }
        }
        let mut standing = 0;
        for share in shares.iter_mut().filter(|share| share.stands) {
            standing += 1;
            share.stands = standing <= MAX_SHARES;
        }
        Self(shares)
    }

    /// All of them.
    pub fn iter(&self) -> impl Iterator<Item = &Share> {
        self.0.iter()
    }

    /// All of them, those that ended too.
    pub fn all(&self) -> impl Iterator<Item = &Share> {
        self.0.iter()
    }

    /// Those that go on.
    pub fn standing(&self) -> impl Iterator<Item = &Share> {
        self.0.iter().filter(|share| share.stands)
    }

    /// Where those that go on are here: what [`folders`] is asked for.
    #[must_use]
    pub fn places(&self) -> Vec<Place> {
        self.standing()
            .map(|share| (share.id, share.folder.clone()))
            .collect()
    }

    /// The share named `id`, if this account has a side of it.
    #[must_use]
    pub fn get(&self, id: ShareId) -> Option<&Share> {
        self.0.iter().find(|share| share.id == id)
    }

    /// Why `folder` cannot be shared, if it cannot: the whole account, one of
    /// its own files, or a folder inside or around one shared already. The
    /// same folder may be given to several accounts, but what one was given is
    /// not given further.
    #[must_use]
    pub fn refuses(&self, folder: &str, side: Side) -> Option<&'static str> {
        if let Some(why) = names_a_folder(folder) {
            return Some(why);
        }
        let inside = |one: &str, other: &str| {
            one.strip_prefix(other)
                .is_some_and(|rest| rest.starts_with('/'))
        };
        self.standing().find_map(|share| {
            if inside(folder, &share.folder) || inside(&share.folder, folder) {
                Some("a folder inside it, or around it, is shared already")
            } else if folder == share.folder && (side == Side::Takes || share.side == Side::Takes) {
                Some("this folder is shared with you: only who gives it can share it")
            } else {
                None
            }
        })
    }
}

/// Why `folder` is none that can be shared, whatever else is.
fn names_a_folder(folder: &str) -> Option<&'static str> {
    if path::validate(folder).is_err() {
        Some("name a folder of the account, not the whole of it")
    } else if deletion::is_reserved(folder) {
        Some("this folder is the account's own")
    } else if folder == SHARED_WITH_ME {
        Some("this folder holds what others share with you")
    } else {
        None
    }
}

/// What another account offers, as machines of this one told each other.
#[derive(Clone, Debug)]
pub struct Told {
    /// A share this account has not taken, its folder the name it has there.
    pub share: Share,
    /// The machines whose word it is.
    pub tellers: Vec<DeviceId>,
    /// When the last of them said so, by its clock.
    pub at: u64,
}

/// What others offer this account and one of its machines heard.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn offered(store: &Store, vault: &Vault) -> Result<Vec<Told>> {
    let _listing = store.hold_listing();
    let listed = catalogue::reserved_under(store, vault, OFFERED)?;
    let listed = listed.into_iter().collect();
    let mut offers: Vec<Told> = Vec::new();
    for (path, entry) in catalogue::entries_for(store, vault, &listed)? {
        let offer = path
            .strip_prefix(OFFERED)
            .and_then(|rest| Share::parse(Side::Takes, rest));
        let Some(share) = offer else { continue };
        let (teller, at) = (entry.authorship().0, entry.modified_unix);
        if let Some(known) = offers.iter_mut().find(|known| known.share.id == share.id) {
            known.share.may_edit &= share.may_edit;
            known.tellers.push(teller);
            known.at = known.at.max(at);
        } else if offers.len() < MAX_OFFERED {
            offers.push(Told {
                share,
                tellers: vec![teller],
                at,
            });
        }
    }
    Ok(offers)
}

/// Tell the account's other machines of `offer`, or, without one, that the
/// share `id` is offered no more.
///
/// # Errors
///
/// As [`agree`].
pub fn tell_offered(
    store: &Store,
    vault: &Vault,
    id: ShareId,
    offer: Option<&Share>,
) -> Result<()> {
    let prefix = format!("{OFFERED}{id}/");
    if let Some(offer) = offer {
        let word = offer.word();
        path::validate(&format!("{prefix}{word}"))?;
        return catalogue::choose(store, vault, &prefix, &word);
    }
    let said = catalogue::reserved_under(store, vault, &prefix)?;
    catalogue::remove_known_many(store, vault, said.iter().map(String::as_str))?;
    store.flush_segment()?;
    Ok(())
}

/// Write `share` as this side's only word on it.
///
/// # Errors
///
/// When the store cannot be read or written, or the share makes no path.
pub fn agree(store: &Store, vault: &Vault, share: &Share) -> Result<()> {
    let prefix = format!("{}{}/", share.prefix(), share.id);
    let word = share.word();
    // Before the words it replaces go.
    path::validate(&format!("{prefix}{word}"))?;
    catalogue::choose(store, vault, &prefix, &word)
}

#[cfg(test)]
mod tests;
