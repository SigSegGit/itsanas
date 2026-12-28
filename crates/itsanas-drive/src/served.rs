//! What the folder on the disk was given, file by file: the content the account
//! had when Windows was handed it, or when it was last saved here.
//!
//! Windows keeps a file it was given once, and asks no more. Without this, a
//! file changed on another machine stayed as it was here, and saving it put the
//! old one, edited, over the other machine's work with no word said.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A content by its hash.
pub type Content = [u8; 32];

/// Deleted or renamed away here: Windows remembers that too, and would hide a
/// file that comes back under the name.
const GONE: Content = [0; 32];

/// A file as the disk says it without reading it: its size, and when it was
/// written, in nanoseconds since 1970.
pub type Stamp = (u64, u64);

/// [`Stamp`] of what `metadata` is of.
#[must_use]
pub fn stamp_of(metadata: &std::fs::Metadata) -> Option<Stamp> {
    let written = metadata.modified().ok()?;
    let since = written.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((metadata.len(), u64::try_from(since.as_nanos()).ok()?))
}

/// The base of each file, kept in a file of the node's home: what is on the disk
/// outlives this program. A line lost with a crash makes a copy too many, never
/// one too few ([`sets_aside`]).
#[derive(Debug, Default)]
pub struct Served {
    given: BTreeMap<String, Content>,
    /// What each file saved here was like then: unlike it since, it is read.
    stamps: BTreeMap<String, Stamp>,
    log: Option<std::fs::File>,
}

/// Whether two ways to write a folder are of one: `C:\ITSaNAS` was typed
/// `c:\itsanas\`, and all that was known of it was forgotten.
fn is_one_folder(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    one == other || real(one).is_some_and(|one| Some(one) == real(other))
}

impl Served {
    /// What was given to the folder at `root`, as `file` says. One that speaks
    /// of another folder says nothing of this one.
    #[must_use]
    pub fn open(file: &Path, root: &Path) -> Self {
        let head = format!("folder {}", root.display());
        let mut given = BTreeMap::new();
        let mut stamps = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(file)
            && let Some((first, lines)) = text.split_once('\n')
            && let Some(noted) = first.strip_prefix("folder ")
            && is_one_folder(Path::new(noted), root)
        {
            for (hash, path) in lines.lines().filter_map(|line| line.split_once(' ')) {
                if hash == "@" {
                    if let Some((path, stamp)) = stamped(path) {
                        stamps.insert(path, stamp);
                    }
                    continue;
                }
                stamps.remove(path);
                match blake3::Hash::from_hex(hash) {
                    Ok(hash) => given.insert(path.to_owned(), *hash.as_bytes()),
                    Err(_) => given.remove(path),
                };
            }
        }
        let mut served = Self {
            given,
            stamps,
            log: None,
        };
        served.log = served.rewrite(file, &head).ok();
        served
    }

    /// Whether anything is known of the folder at `root`: what is in it
    /// otherwise was put there by somebody who never saw the account in it.
    #[must_use]
    pub fn knows(file: &Path, root: &Path) -> bool {
        std::fs::read_to_string(file).is_ok_and(|text| {
            let first = text.lines().next().unwrap_or_default();
            let noted = first.strip_prefix("folder ");
            noted.is_some_and(|noted| is_one_folder(Path::new(noted), root))
        })
    }

    fn rewrite(&self, file: &Path, head: &str) -> std::io::Result<std::fs::File> {
        let mut text = format!("{head}\n");
        for (path, content) in &self.given {
            text.push_str(&line(path, content));
            if let Some(stamp) = self.stamps.get(path) {
                text.push_str(&stamp_line(path, *stamp));
            }
        }
        let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        itsanas_store::whole::replace(dir, &name.to_string_lossy(), text)
            .map_err(std::io::Error::other)?;
        std::fs::File::options().append(true).open(file)
    }

    fn write(&mut self, line: &str) {
        if let Some(log) = &mut self.log {
            let _ = log.write_all(line.as_bytes());
        }
    }

    /// The file at `path` in the folder is `content`.
    pub fn is(&mut self, path: &str, content: Content) {
        if self.given.get(path) != Some(&content) {
            self.given.insert(path.to_owned(), content);
            self.stamps.remove(path);
            self.write(&line(path, &content));
        }
    }

    /// The file at `path`, which [`Self::is`] what was said, is like `stamp`.
    pub fn is_like(&mut self, path: &str, stamp: Option<Stamp>) {
        if let Some(stamp) = stamp
            && self.stamps.get(path) != Some(&stamp)
        {
            self.stamps.insert(path.to_owned(), stamp);
            self.write(&stamp_line(path, stamp));
        }
    }

    /// Whether the file at `path` is, by `stamp`, the one last saved here.
    #[must_use]
    pub fn is_as_saved(&self, path: &str, stamp: Option<Stamp>) -> bool {
        self.is_shown(path) && stamp.is_some() && self.stamps.get(path).copied() == stamp
    }

    /// The file at `path` was deleted here.
    pub fn deleted(&mut self, path: &str) {
        self.is(path, GONE);
    }

    /// The file at `from` is at `to` now.
    pub fn moved(&mut self, from: &str, to: &str) {
        let stamp = self.stamps.get(from).copied();
        if let Some(content) = self.given.get(from).copied() {
            self.is(to, content);
            self.is_like(to, stamp);
        }
        self.deleted(from);
    }

    /// Windows has nothing at `path` any more, and will ask.
    pub fn forget(&mut self, path: &str) {
        self.stamps.remove(path);
        if self.given.remove(path).is_some() {
            self.write(&format!("- {path}\n"));
        }
    }

    /// What the file at `path` was before whoever edits it here touched it.
    #[must_use]
    pub fn base(&self, path: &str) -> Option<Content> {
        self.given.get(path).copied()
    }

    /// Whether the file at `path` was given to Windows, and not deleted here.
    #[must_use]
    pub fn is_shown(&self, path: &str) -> bool {
        self.base(path).is_some_and(|given| given != GONE)
    }

    /// The paths Windows holds otherwise than the account has them `now`.
    #[must_use]
    pub fn stale(&self, now: &BTreeMap<String, Content>) -> Vec<(String, Content)> {
        self.given
            .iter()
            .filter(|(path, given)| now.get(*path) != Some(given))
            .map(|(path, given)| (path.clone(), *given))
            .collect()
    }
}

fn stamp_line(path: &str, (size, written): Stamp) -> String {
    if path.contains(['\n', '\r']) {
        return String::new();
    }
    format!("@ {size} {written} {path}\n")
}

fn stamped(line: &str) -> Option<(String, Stamp)> {
    let (size, rest) = line.split_once(' ')?;
    let (written, path) = rest.split_once(' ')?;
    Some((path.to_owned(), (size.parse().ok()?, written.parse().ok()?)))
}

fn line(path: &str, content: &Content) -> String {
    if path.contains(['\n', '\r']) {
        return String::new();
    }
    format!("{} {path}\n", blake3::Hash::from_bytes(*content).to_hex())
}

/// Whether what the account has `now` is kept beside what was `saved` here: it
/// is not what the edit began from (`base`), so nobody here has seen it.
#[must_use]
pub fn sets_aside(base: Option<Content>, now: Option<Content>, saved: Content) -> bool {
    now.is_some_and(|now| Some(now) != base && now != saved)
}

/// Why the drive does not begin on a folder that holds `files` already, when it
/// never showed the account there and nobody said they are to go in.
#[must_use]
pub fn refused_folder(known: bool, files: usize, bring_in: bool) -> Option<String> {
    (!known && files > 0 && !bring_in).then(|| {
        format!(
            "this folder holds {files} file(s) already, and your account was never shown there. Give an empty folder, or --bring-in for those files to go into your account, on every machine"
        )
    })
}

/// Where the list is kept in the home of a node.
#[must_use]
pub fn file_in(home: &Path) -> PathBuf {
    home.join("drive.served")
}

/// A file on the disk when this program starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub path: String,
    /// Whether somebody wrote it. Otherwise it is as it was given.
    pub written: bool,
}

/// What forgetting a file at Windows found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forgotten {
    /// Nothing is there any more: Windows asks at the next look.
    Yes,
    /// Somebody wrote into it, and `edited` was not said.
    Edited,
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: Content = [1; 32];
    const NEW: Content = [2; 32];

    #[test]
    fn red_team_a_save_over_what_nobody_here_saw_sets_it_aside() {
        let saved = [3; 32];
        assert!(!sets_aside(Some(OLD), Some(OLD), saved), "a plain edit");
        assert!(sets_aside(Some(OLD), Some(NEW), saved), "changed elsewhere");
        assert!(sets_aside(None, Some(NEW), saved), "base not known");
        assert!(!sets_aside(None, None, saved), "a new file");
        assert!(!sets_aside(Some(OLD), Some(saved), saved), "the same edit");
        assert!(
            sets_aside(Some(GONE), Some(NEW), saved),
            "deleted here, back from elsewhere"
        );
    }

    #[test]
    fn red_team_what_windows_was_given_is_known_after_a_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (file, root) = (file_in(dir.path()), dir.path().join("folder"));
        let mut served = Served::open(&file, &root);
        served.is("a/é 1.txt", OLD);
        served.is("a/é 1.txt", NEW);
        served.is("b.txt", OLD);
        served.is("c.txt", OLD);
        served.forget("c.txt");
        served.moved("b.txt", "d.txt");
        drop(served);

        for _ in 0..2 {
            let served = Served::open(&file, &root);
            assert_eq!(served.base("a/é 1.txt"), Some(NEW));
            assert_eq!(served.base("c.txt"), None);
            assert_eq!(served.base("d.txt"), Some(OLD));
            let now = BTreeMap::from([("a/é 1.txt".to_owned(), NEW), ("d.txt".to_owned(), NEW)]);
            let stale: Vec<String> = served.stale(&now).into_iter().map(|one| one.0).collect();
            assert_eq!(stale, ["b.txt", "d.txt"], "moved away, and changed");
        }
        let elsewhere = Served::open(&file, &dir.path().join("another"));
        assert_eq!(elsewhere.base("d.txt"), None, "said of another folder");
    }

    /// The drive's folder typed another way, or started on the person's own
    /// documents: what was known was forgotten and old files came back over
    /// newer ones; and all there was went to every machine, unasked. Sabotages:
    /// compare what was typed; begin on any folder.
    #[test]
    fn red_team_a_folder_is_known_however_it_is_typed_and_another_is_asked_about() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (file, root) = (dir.path().join("list"), dir.path().join("folder"));
        std::fs::create_dir_all(root.join("in")).expect("folder");
        Served::open(&file, &root).is("a.txt", OLD);
        for typed in [root.join("in").join(".."), root.join("")] {
            assert!(Served::knows(&file, &typed), "{typed:?}");
            assert_eq!(Served::open(&file, &typed).base("a.txt"), Some(OLD));
        }
        assert!(!Served::knows(&file, &root.join("in")));
        assert_eq!(refused_folder(true, 9, false), None, "shown before");
        assert_eq!(refused_folder(false, 0, false), None, "empty");
        assert_eq!(refused_folder(false, 9, true), None, "asked for");
        assert!(refused_folder(false, 9, false).is_some(), "sent unasked");
    }
}
