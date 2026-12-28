//! The dates of an archive of Google that comes in part by part. Google cuts it
//! by size, so a photo is often in one part and the small file that dates it in
//! another; on a small disk one part is gone before the next is there. What
//! waits for the rest is noted in the home, and a photo filed without its date
//! gets it later, its content left alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use itsanas_store::gallery;

use super::Account;
use super::takeout::{Beside, Key};
use crate::failure::Failure;
use crate::node::Node;

/// The file in the home, one line a fact, tabs between.
const FILE: &str = "import-dates";
/// The most facts kept: past it, those of the oldest export go.
const MOST: usize = 200_000;

/// What waits for another part, by the folder of the export it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Dates {
    /// What is said of photos that did not come yet.
    pub(super) said: BTreeMap<String, BTreeMap<Key, Beside>>,
    /// The photos that came and of which nothing was said yet: by name, their
    /// content.
    pub(super) undated: BTreeMap<String, BTreeMap<String, [u8; 32]>>,
}

/// A photo of this account whose day is known now: its content, the path a
/// photo of that day has, and the day.
pub(super) type Dated = ([u8; 32], String, u64);

impl Dates {
    /// What was noted; nothing when it cannot be read.
    pub(super) fn load(home: &Path) -> Self {
        let text = std::fs::read_to_string(home.join(FILE)).unwrap_or_default();
        let mut dates = Self::default();
        for line in text.lines() {
            let words: Vec<&str> = line.split('\t').collect();
            match words.as_slice() {
                ["said", dir, number, taken, favourite, trashed, name] => {
                    let (Ok(number), Ok(taken)) = (number.parse(), taken.parse()) else {
                        continue;
                    };
                    let beside = Beside {
                        taken,
                        favourite: *favourite == "1",
                        trashed: *trashed == "1",
                    };
                    let of = dates.said.entry((*dir).to_owned()).or_default();
                    of.insert((number, (*name).to_owned()), beside);
                }
                ["undated", dir, content, name] => {
                    if let Ok(content) = blake3::Hash::from_hex(content) {
                        let of = dates.undated.entry((*dir).to_owned()).or_default();
                        of.insert((*name).to_owned(), *content.as_bytes());
                    }
                }
                _ => {}
            }
        }
        dates
    }

    /// Keep them, written only when they say something else.
    pub(super) fn save(&mut self, home: &Path) -> std::io::Result<()> {
        fn count<T: ExactSizeIterator>(of: impl Iterator<Item = T>) -> usize {
            of.map(|one| one.len()).sum()
        }
        self.said.retain(|_, of| !of.is_empty());
        self.undated.retain(|_, of| !of.is_empty());
        while count(self.said.values().map(BTreeMap::iter)) > MOST {
            self.said.pop_first();
        }
        while count(self.undated.values().map(BTreeMap::iter)) > MOST {
            self.undated.pop_first();
        }
        if *self == Self::load(home) {
            return Ok(());
        }
        // A name that is more than one word of a line is not kept.
        let plain = |one: &str| !one.contains(['\t', '\n', '\r']);
        let mut text = String::new();
        for (dir, of) in &self.said {
            for ((number, name), beside) in of.iter().filter(|((_, name), _)| plain(name)) {
                let _ = writeln!(
                    text,
                    "said\t{dir}\t{number}\t{}\t{}\t{}\t{name}",
                    beside.taken,
                    u8::from(beside.favourite),
                    u8::from(beside.trashed)
                );
            }
        }
        for (dir, of) in &self.undated {
            for (name, content) in of.iter().filter(|(name, _)| plain(name)) {
                let content = blake3::Hash::from_bytes(*content).to_hex();
                let _ = writeln!(text, "undated\t{dir}\t{content}\t{name}");
            }
        }
        crate::home_files::replace_quick(home, FILE, text)
    }
}

/// Where a photo taken at `taken` goes in `place`.
pub(super) fn filed(place: &str, taken: u64, name: &str) -> String {
    let days = i64::try_from(taken / 86_400).unwrap_or(0);
    let (year, month, _) = gallery::civil(days);
    format!("{place}/{year:04}/{month:02}/{name}")
}

/// Whether `path` is where an import of an archive into `place` files one.
fn is_filed(place: &str, path: &str) -> bool {
    let digits = |part: Option<&str>, many: usize| {
        part.is_some_and(|part| part.len() == many && part.bytes().all(|b| b.is_ascii_digit()))
    };
    let under = path
        .strip_prefix(place)
        .and_then(|path| path.strip_prefix('/'));
    under.is_some_and(|under| {
        let mut parts = under.split('/');
        digits(parts.next(), 4) && digits(parts.next(), 2) && parts.count() == 1
    })
}

/// Give each of `dated` its day and its folder, when an import filed it in
/// `place` at a later one: the date of an archive is later than any photo in
/// it, so that whatever comes last the earliest stands. How many it was.
pub(super) fn mend(
    node: &Node,
    account: &mut Account,
    place: &str,
    dated: &[Dated],
) -> Result<usize, Failure> {
    let mut better: HashMap<String, &Dated> = HashMap::new();
    for one in dated {
        let Some(path) = account
            .shown
            .get(&one.0)
            .filter(|path| is_filed(place, path))
        else {
            continue;
        };
        let known = better.entry(path.clone()).or_insert(one);
        if one.2 < known.2 {
            *known = one;
        }
    }
    let paths: BTreeSet<String> = better.keys().cloned().collect();
    let entries = itsanas_store::entries_for(&node.store, &node.vault, &paths)?;
    let mut moves = Vec::new();
    for (old, entry) in entries {
        let Some((content, wished, made)) = better.get(&old).copied() else {
            continue;
        };
        if entry.content_hash != *content || entry.modified_unix <= *made {
            continue;
        }
        let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        let new = match account.place(wished, Some(*content)) {
            Some(super::Place::Free(new)) if folder(&new) != folder(&old) => new,
            _ => old.clone(),
        };
        if new != old {
            account.names.remove(&old);
            account.shown.remove(content);
            account.note(new.clone(), entry.size, *content, false);
        }
        moves.push((old, new, *made));
    }
    Ok(itsanas_store::date_known(&node.store, &node.vault, &moves)?)
}
