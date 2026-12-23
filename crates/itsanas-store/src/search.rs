//! Finding a file by its name, as the person types it: accents and case
//! ignored, words in any order. The one search of the command line, of the
//! Settings page and of the phones.

use std::cmp::Reverse;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::catalogue::Known;

/// `text` without case or accents: `Été` and `ete` are one word, however the
/// machine that wrote it spells its accents.
#[must_use]
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut folded = String::with_capacity(text.len());
    for letter in text
        .nfkd()
        // Before the marks go: a letter may lower to one and a mark.
        .flat_map(char::to_lowercase)
        .filter(|letter| !is_combining_mark(*letter))
    {
        // Letters of their own that a keyboard without them writes so.
        match letter {
            'œ' => folded.push_str("oe"),
            'æ' => folded.push_str("ae"),
            'ß' => folded.push_str("ss"),
            'ø' => folded.push('o'),
            'đ' => folded.push('d'),
            'ł' => folded.push('l'),
            'ı' => folded.push('i'),
            '’' => folded.push('\''),
            other => folded.push(other),
        }
    }
    folded
}

/// Files ready to be searched again and again, at each letter typed: their
/// names are folded once.
#[derive(Debug)]
pub struct Names {
    files: Vec<Known>,
    folded: Vec<String>,
}

impl Names {
    /// The names of `files`.
    #[must_use]
    pub fn of(files: Vec<Known>) -> Self {
        let folded = files.iter().map(|file| fold(&file.path)).collect();
        Self { files, folded }
    }

    /// The files whose path holds every word of `asked`, in any order. Those
    /// whose own name holds them all come first, then those a folder's name
    /// helped; the newest first in each. Nothing asked finds nothing.
    #[must_use]
    pub fn find(&self, asked: &str) -> Vec<&Known> {
        let asked = fold(asked);
        let words: Vec<&str> = asked.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let has_all = |text: &str| words.iter().all(|word| text.contains(word));
        let mut found: Vec<(bool, &Known)> = self
            .files
            .iter()
            .zip(&self.folded)
            .filter(|(_, path)| has_all(path))
            .map(|(file, path)| (has_all(path.rsplit('/').next().unwrap_or(path)), file))
            .collect();
        found.sort_by_key(|(named, file)| {
            (Reverse((*named, file.modified_unix)), file.path.as_str())
        });
        found.into_iter().map(|(_, file)| file).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Presence;

    fn account(paths: &[&str]) -> Vec<Known> {
        paths
            .iter()
            .enumerate()
            .map(|(at, path)| Known {
                path: (*path).to_owned(),
                size: 9,
                modified_unix: at as u64,
                presence: Presence::Absent,
                content_hash: [0; 32],
            })
            .collect()
    }

    fn found(paths: &[&str], asked: &str) -> Vec<String> {
        Names::of(account(paths))
            .find(asked)
            .into_iter()
            .map(|file| file.path.clone())
            .collect()
    }

    /// Sabotage: compare as written; or lower the case alone.
    #[test]
    fn accents_and_case_are_ignored_whatever_machine_spelled_them() {
        // The second as a Mac writes it: an `E` and its accent apart.
        let files = [
            "Vacances Été.jpg",
            "Vacances E\u{301}te\u{301} 2.jpg",
            "hiver.jpg",
        ];
        for asked in ["ete", "ÉTÉ", "e\u{301}te\u{301}"] {
            assert_eq!(found(&files, asked).len(), 2, "{asked}");
        }
        assert_eq!(found(&["Cœur.txt", "Straße.txt"], "coeur"), ["Cœur.txt"]);
        assert_eq!(
            found(&["Cœur.txt", "Straße.txt"], "STRASSE"),
            ["Straße.txt"]
        );
        assert_eq!(found(&["照片/海边.jpg"], "海边"), ["照片/海边.jpg"]);
        assert_eq!(fold("İstanbul"), "istanbul");
    }

    /// Sabotage: any word enough; the words in their order; folders left out.
    #[test]
    fn every_word_in_any_order_the_names_before_the_folders() {
        let files = [
            "rome trip.txt",
            "Trip/notes.txt",
            "Rome, the trip.txt",
            // The newest, and yet last: a folder alone has the words.
            "Trip to Rome/bill.pdf",
        ];
        assert_eq!(
            found(&files, "  trip   rome "),
            [
                "Rome, the trip.txt",
                "rome trip.txt",
                "Trip to Rome/bill.pdf"
            ]
        );
        assert!(found(&files, "").is_empty() && found(&files, " \t").is_empty());
        assert_eq!(found(&files, "trip paris"), [""; 0]);
    }
}
