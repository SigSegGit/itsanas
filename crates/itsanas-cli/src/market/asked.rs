//! What was asked of the ledger and not answered yet, so that asking the same
//! again is the same entry, done once, and not another.

use std::path::Path;

use itsanas_ledger::{Entry, Hash};
use itsanas_node::NodeError;

use super::{HOUR, Wish};

const RECORD: &str = "market-asked";

/// What was wished, when, and the entry it came to.
type Asked = (Hash, u64, Entry);

fn digest(wish: &Wish<'_>) -> Hash {
    let said = (wish.action, wish.id, wish.amount, wish.currency);
    let how = (wish.hours, wish.there, wish.renews, wish.copies);
    let of = (said, wish.bytes, wish.time, how);
    // Words and numbers hold nothing postcard could refuse.
    let bytes = postcard::to_stdvec(&of).unwrap_or_default();
    itsanas_crypto::message_digest("itsanas v1 asked of the ledger", &bytes)
}

/// The entry `wish` came to within the hour, if nobody knows what became of
/// it.
pub(super) fn again(home: &Path, wish: &Wish<'_>, now: u64) -> Option<Entry> {
    let bytes = std::fs::read(home.join(RECORD)).ok()?;
    let (wished, at, entry): Asked = postcard::from_bytes(&bytes).ok()?;
    let recent = now.checked_sub(at).is_some_and(|since| since < HOUR);
    (recent && wished == digest(wish)).then_some(entry)
}

pub(super) fn keep(home: &Path, (wish, at): (&Wish<'_>, u64), entry: &Entry) {
    let asked: Asked = (digest(wish), at, entry.clone());
    // Not kept, asking again is asking for another, as the page then shows.
    let _ =
        postcard::to_stdvec(&asked).map(|bytes| itsanas_store::whole::replace(home, RECORD, bytes));
}

pub(super) fn forget(home: &Path) {
    let _ = std::fs::remove_file(home.join(RECORD));
}

/// Whether `done` says what became of it. No answer does not, nor do
/// coordinators that have not agreed yet.
pub(super) fn is_settled(done: &Result<(), NodeError>) -> bool {
    match done {
        Ok(()) => true,
        Err(NodeError::Usage(why)) => !why.contains(itsanas_coord::many::NOT_YET),
        Err(_) => false,
    }
}
