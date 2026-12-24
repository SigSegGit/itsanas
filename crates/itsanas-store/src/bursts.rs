//! Bursts: shots of one scene taken a second or less apart in one folder,
//! listed with what keeping one would free (PHONE-LIBRARY.md, part B). A
//! suggestion, never removed without the owner's word: only the dates and
//! sizes the index records decide, not the pictures.
//!
//! The shot kept is the largest, the one a camera's encoder found the most
//! detail in; the earliest on a tie.

use std::collections::BTreeMap;

use crate::catalogue::Known;

/// Seconds between two shots of one burst at most.
pub const BURST_GAP: u64 = 1;

/// Shots a burst has at least: two are a photo taken again.
pub const BURST_FEWEST: usize = 3;

/// Shots past which a run is not a burst: a folder copied in one second, its
/// photos sharing a date, would read as one.
pub const BURST_MOST: usize = 30;

/// How many times larger than the smallest shot of a run the largest may be:
/// shots of one scene from one camera are near in size, and an album copied
/// at once, of different scenes, seldom is (red team, 2026-12-18).
pub const BURST_SPREAD: u64 = 2;

/// Names that end a still photo.
pub(crate) const STILLS: [&str; 13] = [
    "jpg", "jpeg", "heic", "heif", "avif", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf",
];

/// One burst: its shots, the one to keep first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Burst {
    /// The shots' paths, the one to keep first, then by date.
    pub paths: Vec<String>,
    /// Each shot's size, in the order of [`Burst::paths`].
    pub sizes: Vec<u64>,
}

impl Burst {
    /// What removing every shot but the first would free on a device that
    /// holds them all.
    #[must_use]
    pub fn freed(&self) -> u64 {
        self.sizes.iter().skip(1).sum()
    }
}

fn still(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ending)| STILLS.contains(&ending.to_ascii_lowercase().as_str()))
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The account's bursts, the largest gain first. A shot whose content another
/// shot of the run already has is left to [`fn@crate::duplicates`].
#[must_use]
pub fn bursts(files: &[Known]) -> Vec<Burst> {
    let mut by_folder: BTreeMap<&str, Vec<&Known>> = BTreeMap::new();
    for file in files
        .iter()
        .filter(|file| file.size > 0 && still(&file.path))
    {
        by_folder.entry(folder(&file.path)).or_default().push(file);
    }
    let mut found = Vec::new();
    for shots in by_folder.values_mut() {
        shots.sort_by(|a, b| (a.modified_unix, &a.path).cmp(&(b.modified_unix, &b.path)));
        let mut run: Vec<&Known> = Vec::new();
        for shot in shots.iter() {
            if run
                .last()
                .is_some_and(|last| shot.modified_unix > last.modified_unix + BURST_GAP)
            {
                found.extend(burst_of(&run));
                run.clear();
            }
            if !run
                .iter()
                .any(|held| held.content_hash == shot.content_hash)
            {
                run.push(shot);
            }
        }
        found.extend(burst_of(&run));
    }
    found.sort_by(|a, b| {
        b.freed()
            .cmp(&a.freed())
            .then_with(|| a.paths.cmp(&b.paths))
    });
    found
}

fn burst_of(run: &[&Known]) -> Option<Burst> {
    if !(BURST_FEWEST..=BURST_MOST).contains(&run.len()) {
        return None;
    }
    let smallest = run.iter().map(|shot| shot.size).min().unwrap_or(0);
    let largest = run.iter().map(|shot| shot.size).max().unwrap_or(0);
    if largest > smallest.saturating_mul(BURST_SPREAD) {
        return None;
    }
    let kept = run
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| a.size.cmp(&b.size).then_with(|| ib.cmp(ia)))
        .map_or(0, |(index, _)| index);
    let mut order: Vec<&Known> = vec![run[kept]];
    order.extend(
        run.iter()
            .enumerate()
            .filter(|(i, _)| *i != kept)
            .map(|(_, shot)| *shot),
    );
    Some(Burst {
        paths: order.iter().map(|shot| shot.path.clone()).collect(),
        sizes: order.iter().map(|shot| shot.size).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Presence;

    fn shot(path: &str, at: u64, size: u64) -> Known {
        let mut content_hash = [0u8; 32];
        content_hash[..8].copy_from_slice(&size.to_le_bytes());
        content_hash[8..16].copy_from_slice(&at.to_le_bytes());
        content_hash[16] = path.bytes().fold(0u8, u8::wrapping_add);
        Known {
            path: path.to_owned(),
            size,
            modified_unix: at,
            presence: Presence::Local,
            content_hash,
        }
    }

    /// Sabotage: a gap of ten seconds, or the first shot kept.
    #[test]
    fn red_team_shots_a_second_apart_are_one_burst_the_largest_kept() {
        let files = vec![
            shot("DCIM/Camera/a1.jpg", 1000, 3_000_000),
            shot("DCIM/Camera/a2.jpg", 1000, 3_400_000),
            shot("DCIM/Camera/a3.jpg", 1001, 3_100_000),
            shot("DCIM/Camera/a4.jpg", 1002, 2_900_000),
            // Five seconds later: another photo, not the burst.
            shot("DCIM/Camera/b.jpg", 1007, 3_000_000),
            shot("DCIM/Camera/c.jpg", 1009, 3_000_000),
            // The same second, another folder: not the burst either.
            shot("Pictures/x.jpg", 1001, 1_000_000),
            // A film is not a shot.
            shot("DCIM/Camera/clip.mp4", 1001, 9_000_000),
        ];
        let found = bursts(&files);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].paths[0], "DCIM/Camera/a2.jpg",
            "not the largest kept"
        );
        assert_eq!(found[0].paths.len(), 4);
        assert_eq!(found[0].freed(), 3_000_000 + 3_100_000 + 2_900_000);
    }

    /// Two photos are a photo taken again; a hundred in one second are a
    /// folder copied at once. Neither is offered.
    #[test]
    fn red_team_two_shots_and_a_copied_folder_are_not_bursts() {
        let two = vec![shot("DCIM/a.jpg", 5, 10), shot("DCIM/b.jpg", 5, 11)];
        assert_eq!(bursts(&two), Vec::new());
        let copied: Vec<Known> = (0..100)
            .map(|index| shot(&format!("Old/{index}.jpg"), 7, 100 + index))
            .collect();
        assert!(
            bursts(&copied).is_empty(),
            "a copied folder offered as a burst"
        );
        // Twenty photos of an album extracted in one second: below the cap,
        // but of every size, as different scenes are.
        let album: Vec<Known> = (0..20)
            .map(|index| shot(&format!("Album/{index}.jpg"), 9, 400_000 + index * 150_000))
            .collect();
        assert_eq!(
            bursts(&album),
            Vec::new(),
            "an album extracted at once offered as a burst"
        );
    }
}
