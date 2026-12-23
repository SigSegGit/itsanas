//! What this machine heard of shared folders and could not do, in a file of
//! its home read without the store: the folders offered and not answered, and
//! for each share what waits.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::UserId;
use itsanas_store::sharing::ShareId;

/// The file in the home, one line a fact, tabs between.
const FILE: &str = "shared-folders";

/// The accounts asked at the next rounds whether they share something here.
const ASKED: &str = "shared-asked";

/// Most offers kept, and from one account: a stranger's account costs little.
const MAX_OFFERS: usize = 64;
const MAX_OFFERS_EACH: usize = 8;

/// How long a person's yes to many deletes at once holds.
pub const DELETES_ALLOWED_FOR: u64 = 24 * 60 * 60;

/// How long an account is asked whether it shares something.
pub const ASKED_FOR: u64 = 7 * 24 * 60 * 60;

/// A folder another account wants to share, not answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub share: ShareId,
    pub account: UserId,
    pub name: String,
    /// The folder's own name there.
    pub folder: String,
    pub may_edit: bool,
}

/// What this machine knows of one share.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// When a machine of the other account last said it goes on.
    pub met: u64,
    /// Whether everything the other side has was here then.
    pub whole: bool,
    /// Deletes that wait for a person's yes.
    pub deletes: u64,
    /// Until when they have it.
    pub deletes_allowed_until: u64,
    /// A file there is no room for: its path in the folder, and its size.
    pub no_room: Option<(String, u64)>,
    /// Files whose name this account cannot hold.
    pub unheld: u64,
}

/// All of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub offers: Vec<Offer>,
    pub states: BTreeMap<ShareId, State>,
}

impl Notes {
    /// What was noted; nothing when it cannot be read.
    #[must_use]
    pub fn load(home: &Path) -> Self {
        let text = std::fs::read_to_string(home.join(FILE)).unwrap_or_default();
        let mut notes = Self::default();
        for line in text.lines() {
            let words: Vec<&str> = line.split('\t').collect();
            match words.as_slice() {
                ["offer", rest @ ..] => notes.offers.extend(parse_offer(rest)),
                ["share", rest @ ..] => notes.states.extend(parse_state(rest)),
                _ => {}
            }
        }
        notes
    }

    /// Keep them, written only when they say something else.
    ///
    /// # Errors
    ///
    /// When the home cannot be written.
    pub fn save(&self, home: &Path) -> crate::Result<()> {
        let mut text = String::new();
        for offer in &self.offers {
            let _ = writeln!(
                text,
                "offer\t{}\t{}\t{}\t{}\t{}",
                offer.share,
                offer.account,
                u8::from(offer.may_edit),
                offer.name,
                offer.folder
            );
        }
        for (share, state) in &self.states {
            let (path, size) = state.no_room.clone().unwrap_or_default();
            let _ = writeln!(
                text,
                "share\t{share}\t{}\t{}\t{}\t{}\t{}\t{size}\t{path}",
                state.met,
                u8::from(state.whole),
                state.deletes,
                state.deletes_allowed_until,
                state.unheld,
            );
        }
        let path = home.join(FILE);
        if std::fs::read_to_string(&path).unwrap_or_default() == text {
            return Ok(());
        }
        crate::files::replace_quick(&path, text)
    }

    /// Note `offer`, or what it says now; false when there are too many.
    pub fn offered(&mut self, offer: Offer) -> bool {
        if let Some(known) = self
            .offers
            .iter_mut()
            .find(|known| known.share == offer.share)
        {
            if known.account == offer.account {
                *known = offer;
            }
            return true;
        }
        let from = self.offers.iter().filter(|o| o.account == offer.account);
        if self.offers.len() >= MAX_OFFERS || from.count() >= MAX_OFFERS_EACH {
            return false;
        }
        self.offers.push(offer);
        true
    }
}

fn parse_offer(words: &[&str]) -> Option<Offer> {
    let [share, account, may_edit, name, folder] = words else {
        return None;
    };
    Some(Offer {
        share: share.parse().ok()?,
        account: account.parse().ok()?,
        may_edit: *may_edit == "1",
        name: (*name).to_owned(),
        folder: (*folder).to_owned(),
    })
}

fn parse_state(words: &[&str]) -> Option<(ShareId, State)> {
    let [share, met, whole, deletes, allowed, unheld, size, path] = words else {
        return None;
    };
    let state = State {
        met: met.parse().ok()?,
        whole: *whole == "1",
        deletes: deletes.parse().ok()?,
        deletes_allowed_until: allowed.parse().ok()?,
        unheld: unheld.parse().ok()?,
        no_room: match size.parse().ok()? {
            0 => None,
            size => Some(((*path).to_owned(), size)),
        },
    };
    Some((share.parse().ok()?, state))
}

/// Ask `account` at the next rounds whether it shares something here: how a
/// person who was told of a folder finds it on a machine nobody dials.
///
/// # Errors
///
/// When the home cannot be written.
pub fn ask(home: &Path, account: UserId, now: u64) -> crate::Result<()> {
    let mut lines: Vec<(UserId, u64)> = asked(home, now);
    lines.retain(|(known, _)| *known != account);
    lines.push((account, now));
    let keep = lines.len().saturating_sub(MAX_OFFERS_EACH);
    let text: String = lines[keep..]
        .iter()
        .map(|(account, at)| format!("{account} {at}\n"))
        .collect();
    crate::files::replace_quick(&home.join(ASKED), text)
}

/// The accounts [`ask`] named, and when.
#[must_use]
pub fn asked(home: &Path, now: u64) -> Vec<(UserId, u64)> {
    let text = std::fs::read_to_string(home.join(ASKED)).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (account, at) = line.split_once(' ')?;
            Some((account.parse().ok()?, at.parse().ok()?))
        })
        .filter(|(_, at): &(UserId, u64)| now.abs_diff(*at) < ASKED_FOR)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(share: u8, account: u8) -> Offer {
        Offer {
            share: ShareId::from_bytes([share; 16]),
            account: UserId::from_bytes([account; 32]),
            name: "alice".to_owned(),
            folder: "été 2024".to_owned(),
            may_edit: share % 2 == 0,
        }
    }

    #[test]
    fn what_was_heard_is_read_back_and_a_damaged_line_is_left_out() {
        let home = tempfile::tempdir().expect("tempdir");
        let mut notes = Notes::default();
        assert!(notes.offered(offer(1, 1)) && notes.offered(offer(2, 1)));
        let state = State {
            met: 7,
            whole: true,
            deletes: 30,
            deletes_allowed_until: 9,
            no_room: Some(("a b/c.mp4".to_owned(), 5)),
            unheld: 2,
        };
        notes.states.insert(ShareId::from_bytes([3; 16]), state);
        notes
            .states
            .insert(ShareId::from_bytes([4; 16]), State::default());
        notes.save(home.path()).expect("save");
        assert_eq!(Notes::load(home.path()), notes);
        let mut text = std::fs::read_to_string(home.path().join(FILE)).expect("read");
        text.push_str("offer\tnot one\nshare\n\n");
        std::fs::write(home.path().join(FILE), text).expect("write");
        assert_eq!(Notes::load(home.path()), notes);
        assert_eq!(Notes::load(Path::new("nowhere")), Notes::default());
    }

    /// THE ATTACK: an account made for it offers folder after folder, or an
    /// offer under the id of another's. Sabotage: count none.
    #[test]
    fn red_team_offers_without_end_are_not_kept_and_replace_nobody_elses() {
        let mut notes = Notes::default();
        for share in 0..100 {
            notes.offered(offer(share, 1));
        }
        assert_eq!(notes.offers.len(), MAX_OFFERS_EACH);
        assert!(notes.offered(offer(200, 2)), "no room left for another");
        notes.offered(offer(200, 3));
        assert_eq!(notes.offers.last().expect("one"), &offer(200, 2));
    }

    #[test]
    fn an_account_is_asked_for_a_week_and_once() {
        let home = tempfile::tempdir().expect("tempdir");
        let account = UserId::from_bytes([1; 32]);
        for at in [100, 200] {
            ask(home.path(), account, at).expect("ask");
        }
        assert_eq!(asked(home.path(), 300), [(account, 200)]);
        assert_eq!(asked(home.path(), 200 + ASKED_FOR), []);
    }
}
