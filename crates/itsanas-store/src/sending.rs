//! In which order the files of an account leave a machine that has much to send.
//!
//! Chunks have no order of their own: sent by their ids, the first half of a
//! large library left nearly every photo incomplete on the other side, so a
//! phone lost half-way had a backup of nothing. Sent file by file, what went is
//! whole, and it is what was made last.

use std::cmp::Reverse;

/// From this size a file waits for the smaller ones: one film takes the time
/// of a thousand photos.
pub const LARGE: u64 = 64 * 1024 * 1024;

/// Names that end a film.
pub(crate) const FILMS: [&str; 8] = ["mp4", "mov", "m4v", "3gp", "mkv", "avi", "webm", "mts"];

/// Where a file stands in the line, to sort by: films and large files after the
/// others, the newest first in each.
#[must_use]
pub fn turn(path: &str, size: u64, modified_unix: u64) -> (bool, Reverse<u64>) {
    let film = path
        .rsplit_once('.')
        .is_some_and(|(_, ending)| FILMS.contains(&ending.to_ascii_lowercase().as_str()));
    (film || size >= LARGE, Reverse(modified_unix))
}

#[cfg(test)]
mod tests {
    use super::{LARGE, turn};

    /// Sabotage: the date before the kind, or the oldest first.
    #[test]
    fn photos_go_before_films_and_the_newest_first_in_each() {
        let mut files = [
            ("Phone/Camera/new.MP4", 10, 900),
            ("Phone/Camera/old.jpg", 10, 100),
            ("Phone/Camera/old.mp4", 10, 50),
            ("Phone/Camera/new.jpg", 10, 800),
            ("backup.zip", LARGE, 950),
        ];
        files.sort_by_key(|(path, size, modified)| turn(path, *size, *modified));
        assert_eq!(
            files.map(|(path, ..)| path),
            [
                "Phone/Camera/new.jpg",
                "Phone/Camera/old.jpg",
                "backup.zip",
                "Phone/Camera/new.MP4",
                "Phone/Camera/old.mp4",
            ]
        );
    }
}
