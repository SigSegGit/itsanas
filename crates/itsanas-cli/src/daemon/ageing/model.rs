//! What the account must hold, kept beside the machines and told only what a
//! person did and what they saw when they did it.

use std::collections::{BTreeMap, BTreeSet};

/// A file's content, by its hash. Every edit writes bytes of its own, so a
/// content names a version.
pub(super) type Content = [u8; 32];

/// The seed's numbers.
#[derive(Debug)]
pub(super) struct Dice(u64);

impl Dice {
    pub(super) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut word = self.0;
        word = (word ^ (word >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        word ^ (word >> 31)
    }

    /// From `least` to `most`, both possible.
    pub(super) fn from(&mut self, least: u64, most: u64) -> u64 {
        least + self.next() % (most - least + 1)
    }

    pub(super) fn below(&mut self, count: usize) -> usize {
        let count = u64::try_from(count).expect("a count");
        usize::try_from(self.next() % count).expect("below a count")
    }

    pub(super) fn one_in(&mut self, count: u64) -> bool {
        self.next().is_multiple_of(count)
    }

    pub(super) fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        (!from.is_empty()).then(|| &from[self.below(from.len())])
    }
}

/// The account as it must be once everybody met.
#[derive(Debug, Default)]
pub(super) struct Model {
    pub(super) today: u64,
    /// The files, path to content.
    pub(super) live: BTreeMap<String, Content>,
    /// The account's trash: the content deleted, and the day.
    pub(super) trashed: BTreeMap<String, (Content, u64)>,
    /// When each path last went there, on the real clock.
    pub(super) last_trashed: BTreeMap<String, u64>,
    /// Paths edited apart: every one of these contents must exist, one at the
    /// path and each other in a copy beside it. [`Model::settled`] reads which is
    /// which once everybody met.
    pub(super) apart: BTreeMap<String, Vec<Content>>,
    /// Names no file has any more, free to be taken again.
    pub(super) ended: BTreeSet<String>,
    /// Files saved as a round began, left alone until everybody met: should
    /// another machine have edited one too, the version saved over is kept as
    /// well, or not, by who met whom first.
    late: BTreeSet<String>,
    /// Old name to new, of the files renamed where they were only listed, with
    /// the content they had: the next edit made at the old name by somebody who
    /// does not know goes to the new one, should it come before everybody met.
    followed: BTreeMap<String, (String, Content)>,
    written: u64,
}

impl Model {
    /// The bytes of the next edit: no two alike, no two of one length, as the
    /// folder's quick look tells a file by its size and second.
    pub(super) fn next_bytes(&mut self) -> Vec<u8> {
        self.written += 1;
        let long = if self.written.is_multiple_of(40) {
            300_000
        } else {
            100
        };
        let mut bytes = format!("edit {} ", self.written).into_bytes();
        let mut dice = Dice::new(self.written);
        let length = usize::try_from(self.written).expect("a length") + long;
        while bytes.len() < length {
            bytes.extend_from_slice(&dice.next().to_le_bytes());
        }
        bytes.truncate(length);
        bytes
    }

    /// A name never given.
    pub(super) fn new_name(&mut self) -> String {
        self.written += 1;
        let number = self.written;
        match number % 4 {
            0 => format!("photos/{}/image {number}.jpg", number % 7),
            1 => format!("notes {number}.txt"),
            2 => format!("work/reports/{number}.tar.gz"),
            _ => format!("work/{number}"),
        }
    }

    /// Whether the account's answer to what somebody does at `path`, having
    /// seen `seen` there among the files `shown` to them, is still one: not a
    /// file deleted at a version they never saw, and nothing of two edits made
    /// apart once they see both, until everybody does.
    pub(super) fn may_touch(
        &self,
        path: &str,
        seen: Content,
        shown: &BTreeMap<String, Content>,
    ) -> bool {
        if self.late.contains(path) {
            return false;
        }
        if let Some((content, _)) = self.trashed.get(path) {
            return *content == seen;
        }
        // Beside a copy that is not the account's for good: of two edits apart,
        // or of a version deleted by somebody this machine has yet to meet.
        let unsettled = |other: &String| is_copy_of(other, path) && !self.live.contains_key(other);
        if shown.keys().any(unsettled) {
            return false;
        }
        if self.apart.contains_key(path) {
            return true;
        }
        // A copy has no name of its own before that day.
        self.live.contains_key(path) || !self.apart.keys().any(|apart| is_copy_of(path, apart))
    }

    /// `new` is written at `path` by somebody who saw `seen` there.
    pub(super) fn wrote(&mut self, path: &str, seen: Option<Content>, new: Content) {
        if let Some((to, was)) = self.followed.remove(path) {
            self.late.insert(path.to_owned());
            if seen == Some(was) && self.live.get(&to) == Some(&was) {
                self.live.insert(to, new);
                return;
            }
        }
        // An edit of a file deleted meanwhile brings it back.
        self.trashed.remove(path);
        self.ended.remove(path);
        if let Some(contents) = self.apart.get_mut(path) {
            contents.retain(|content| Some(*content) != seen);
            contents.push(new);
            return;
        }
        match self.live.get(path) {
            Some(now) if Some(*now) != seen => {
                let now = *now;
                self.live.remove(path);
                self.apart.insert(path.to_owned(), vec![now, new]);
            }
            _ => {
                self.live.insert(path.to_owned(), new);
            }
        }
    }

    /// Whether `path`, shown as `seen`, may be saved over with no look after:
    /// it is then left alone.
    pub(super) fn may_save_late(&mut self, path: &str, seen: Content) -> bool {
        let current = self.live.get(path) == Some(&seen);
        if current {
            self.late.insert(path.to_owned());
        }
        current
    }

    /// `path` is deleted for good by somebody who saw `seen`: an edit they did
    /// not see outlives it.
    pub(super) fn removed(&mut self, path: &str, seen: Content) {
        self.left_alone(path);
        if let Some(contents) = self.apart.get_mut(path) {
            contents.retain(|content| *content != seen);
        }
        if self.live.get(path) == Some(&seen) {
            self.live.remove(path);
            self.ended.insert(path.to_owned());
        }
        if self.trashed.get(path).is_some_and(|(was, _)| *was == seen) {
            self.trashed.remove(path);
            self.ended.insert(path.to_owned());
        }
    }

    /// `from` becomes `to`, a new name, for somebody who saw `seen`.
    pub(super) fn renamed(&mut self, from: &str, to: &str, seen: Content) {
        self.removed(from, seen);
        self.live.insert(to.to_owned(), seen);
    }

    /// The same where the file is only listed: whatever it is by then goes with
    /// the name, edited meanwhile or not.
    pub(super) fn renamed_unheld(&mut self, from: &str, to: &str, seen: Content) {
        self.left_alone(from);
        let now = self.live.remove(from).expect("a file of the account");
        self.ended.insert(from.to_owned());
        self.live.insert(to.to_owned(), now);
        self.late.insert(to.to_owned());
        if now == seen {
            self.followed.insert(from.to_owned(), (to.to_owned(), now));
        } else {
            self.late.insert(from.to_owned());
        }
    }

    /// Something else is done at a name a file was renamed from: nobody edits
    /// it before everybody met.
    fn left_alone(&mut self, path: &str) {
        if self.followed.remove(path).is_some() {
            self.late.insert(path.to_owned());
        }
    }

    /// `path` goes in the trash, deleted by somebody who saw `seen`.
    pub(super) fn trash(&mut self, path: &str, seen: Content) {
        self.left_alone(path);
        if self.live.get(path) == Some(&seen) {
            self.live.remove(path);
            self.trashed.insert(path.to_owned(), (seen, self.today));
            let now = itsanas_store::now_unix();
            self.last_trashed.insert(path.to_owned(), now);
        }
    }

    pub(super) fn restored(&mut self, path: &str) {
        if let Some((content, _)) = self.trashed.remove(path) {
            self.live.insert(path.to_owned(), content);
        }
    }

    /// Everybody met: read in `listed` which of two edits made apart kept the
    /// name, and where the other one is. Both must be there.
    pub(super) fn settled(&mut self, listed: &BTreeMap<String, Content>) {
        self.late.clear();
        self.followed.clear();
        for (path, contents) in std::mem::take(&mut self.apart) {
            if contents.is_empty() {
                self.ended.insert(path);
                continue;
            }
            let at_path = listed.get(&path);
            for content in &contents {
                if at_path == Some(content) {
                    self.live.insert(path.clone(), *content);
                    continue;
                }
                let copy = listed.iter().find(|(other, held)| {
                    *held == content && is_copy_of(other, &path) && !self.live.contains_key(*other)
                });
                let Some((copy, _)) = copy else {
                    panic!(
                        "{path} was edited apart and one edit is lost; listed there: {at_path:?}, made: {contents:?}"
                    );
                };
                self.live.insert(copy.clone(), *content);
            }
            assert!(
                self.live.contains_key(&path),
                "{path}: both edits set aside"
            );
        }
    }
}

/// Whether `other` is a name a losing edit of `path` is kept under.
pub(super) fn is_copy_of(other: &str, path: &str) -> bool {
    let around = itsanas_sync::with_marker(path, "\n");
    let (start, end) = around.split_once('\n').expect("the marker");
    other
        .strip_prefix(start)
        .and_then(|rest| rest.strip_suffix(end))
        .is_some_and(|marker| {
            marker.starts_with(itsanas_sync::CONFLICT_MARKER) || marker.starts_with("local-")
        })
}
