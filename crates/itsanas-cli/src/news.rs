//! What a new version brought, told once after an update and kept in reach
//! (Settings, "What's new"): the text of `news.txt`, bundled, per version, in
//! the three languages of the interface.
//!
//! Someone who skipped versions is told of each they missed, the newest
//! first, up to [`MOST_LINES`]. A machine just set up is told of nothing: its
//! home is made with the running version noted as seen
//! ([`itsanas_node::node::NEWS_FILE`]). A home without that note was made by
//! a version that told no news, so everything is new to it.

use std::fmt::Write as _;
use std::path::Path;

use itsanas_node::node::NEWS_FILE;
use itsanas_release::Version;
use serde_json::{Value, json};

const TEXT: &str = include_str!("news.txt");

/// The languages of the text, English first.
pub const LANGUAGES: [&str; 3] = ["en", "fr", "zh"];

/// The most lines told at once: a page read in one look, whatever was missed.
pub const MOST_LINES: usize = 12;

/// What one version brought, a list of lines per language of [`LANGUAGES`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    version: Version,
    lines: [Vec<&'static str>; 3],
}

fn entries(text: &'static str) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();
    for line in text.lines() {
        if let Some(version) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if let Ok(version) = Version::parse(version) {
                found.push(Entry {
                    version,
                    lines: Default::default(),
                });
            }
        } else if let Some((language, said)) = line.split_once(' ')
            && let Some(at) = LANGUAGES.iter().position(|known| *known == language)
            && let Some(entry) = found.last_mut()
        {
            entry.lines[at].push(said.trim());
        }
    }
    found.sort_by_key(|entry| std::cmp::Reverse(entry.version));
    found
}

/// The entries of `all` newer than `seen` and no newer than `running`, newest
/// first, as many whole ones as [`MOST_LINES`] takes, one at least.
fn between(all: &[Entry], seen: Option<Version>, running: Version) -> Vec<Entry> {
    let mut lines = 0;
    all.iter()
        .filter(|entry| entry.version <= running && seen.is_none_or(|seen| entry.version > seen))
        .take_while(|entry| {
            let first = lines == 0;
            lines += entry.lines[0].len();
            first || lines <= MOST_LINES
        })
        .cloned()
        .collect()
}

/// The version noted under `word` in the home's note, if any.
fn noted(home: &Path, word: &str) -> Option<Version> {
    std::fs::read_to_string(home.join(NEWS_FILE))
        .ok()?
        .lines()
        .find_map(|line| Version::parse(line.strip_prefix(word)?.trim()).ok())
}

/// How the news of an update stands on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Nothing brought since what was seen.
    Seen,
    /// Notified, and not opened yet.
    Told,
    /// Nobody was told.
    Fresh,
}

/// Whether an update to `running` left news nobody has read in `home`.
pub(crate) fn standing(home: &Path, running: Version) -> Standing {
    standing_of(&entries(TEXT), home, running)
}

fn standing_of(all: &[Entry], home: &Path, running: Version) -> Standing {
    if between(all, noted(home, "seen "), running).is_empty() {
        Standing::Seen
    } else if noted(home, "told ").is_some_and(|told| told >= running) {
        Standing::Told
    } else {
        Standing::Fresh
    }
}

/// Keep that the news of `running` was read, or only notified (`told`).
pub fn note(home: &Path, running: Version, told: bool) {
    let mut kept = String::new();
    let seen = if told {
        noted(home, "seen ")
    } else {
        Some(running)
    };
    if let Some(seen) = seen {
        kept = format!("seen {seen}\n");
    }
    let _ = writeln!(kept, "told {running}");
    // Not kept, the same page shows once more.
    let _ = crate::home_files::replace(home, NEWS_FILE, kept);
}

/// The news for a page: `fresh` when an update brought what nobody read yet,
/// and then all that was missed; else what the last versions brought, for
/// whoever opens it again. Each version has its lines in every language.
#[must_use]
pub fn to_json(home: &Path, running: Version) -> Value {
    json_of(&entries(TEXT), home, running)
}

fn json_of(all: &[Entry], home: &Path, running: Version) -> Value {
    let fresh = standing_of(all, home, running) != Standing::Seen;
    let seen = noted(home, "seen ").filter(|_| fresh);
    let versions: Vec<Value> = between(all, seen, running)
        .iter()
        .map(|entry| {
            json!({
                "version": entry.version.to_string(),
                "en": entry.lines[0],
                "fr": entry.lines[1],
                "zh": entry.lines[2],
            })
        })
        .collect();
    json!({ "fresh": fresh, "versions": versions })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# a remark\n[0.3.0]\nen c1\nfr C1\nzh Z1\n[0.2.1]\nen b1\nen b2\nfr B1\nfr B2\nzh Y1\nzh Y2\n[0.2.0]\nen a1\nfr A1\nzh X1\n";

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    fn versions(shown: &Value) -> Vec<String> {
        shown["versions"]
            .as_array()
            .expect("versions")
            .iter()
            .map(|entry| entry["version"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The whole life of a note: a home from before the news, an update over
    /// several versions, a restart, the page read, the next update. Sabotage:
    /// tell again what was read; tell a version not installed yet.
    #[test]
    fn red_team_the_news_is_told_once_with_every_version_missed_and_none_to_come() {
        let all = entries(SAMPLE);
        let home = tempfile::tempdir().expect("home");
        let home = home.path();
        // Older than the news: all of it up to what runs, nothing ahead.
        let shown = json_of(&all, home, version("0.2.1"));
        assert_eq!(shown["fresh"], true);
        assert_eq!(versions(&shown), ["0.2.1", "0.2.0"]);
        assert_eq!(shown["versions"][0]["fr"], json!(["B1", "B2"]));

        assert_eq!(standing_of(&all, home, version("0.2.1")), Standing::Fresh);
        note(home, version("0.2.1"), true);
        assert_eq!(standing_of(&all, home, version("0.2.1")), Standing::Told);
        assert_eq!(
            json_of(&all, home, version("0.2.1"))["fresh"],
            true,
            "told is not read: the page has not been opened"
        );

        note(home, version("0.2.1"), false);
        for _ in 0..2 {
            let again = json_of(&all, home, version("0.2.1"));
            assert_eq!(again["fresh"], false, "told twice");
            assert_eq!(versions(&again), ["0.2.1", "0.2.0"], "out of reach");
        }
        assert_eq!(standing_of(&all, home, version("0.3.0")), Standing::Fresh);
        let next = json_of(&all, home, version("0.3.0"));
        assert_eq!(versions(&next), ["0.3.0"], "what was read came back");
        // Back to an older version: nothing to tell.
        assert_eq!(standing_of(&all, home, version("0.2.0")), Standing::Seen);
    }

    /// Sabotage: tell everything whatever its length.
    #[test]
    fn many_versions_missed_stay_one_page() {
        let all: Vec<Entry> = (1..40)
            .rev()
            .map(|patch| Entry {
                version: version(&format!("0.4.{patch}")),
                lines: [vec!["a"; 5], vec!["a"; 5], vec!["a"; 5]],
            })
            .collect();
        let shown = between(&all, None, version("0.4.39"));
        assert_eq!(shown.len(), 2, "more than a page");
        assert_eq!(shown[0].version, version("0.4.39"));
    }

    /// A node set up now is not told what its own version brought. Sabotage:
    /// make the home without the note.
    #[test]
    fn red_team_a_machine_just_set_up_is_told_no_news() {
        let dir = tempfile::tempdir().expect("dir");
        let home = dir.path().join("node");
        crate::node::Node::create(&home, crate::testing::PASSPHRASE, "camille").expect("create");
        assert_eq!(noted(&home, "seen "), Some(Version::running()));
        assert_eq!(standing(&home, Version::running()), Standing::Seen);
    }

    #[test]
    fn a_damaged_note_tells_the_news_again_and_nothing_worse() {
        let home = tempfile::tempdir().expect("home");
        std::fs::write(home.path().join(NEWS_FILE), [0xff, 0xfe, 0]).expect("write");
        let shown = json_of(&entries(SAMPLE), home.path(), version("0.3.0"));
        assert_eq!(shown["fresh"], true);
    }

    #[test]
    fn the_bundled_text_reads_in_the_three_languages() {
        let all = entries(TEXT);
        assert!(!all.is_empty(), "no news at all");
        for entry in all {
            let [en, fr, zh] = &entry.lines;
            assert!((3..=6).contains(&en.len()), "{}", entry.version);
            assert!(
                en.len() == fr.len() && en.len() == zh.len(),
                "{}: a language says more than another",
                entry.version
            );
        }
    }
}
