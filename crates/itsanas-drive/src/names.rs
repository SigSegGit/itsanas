//! Names as Windows takes them: `a.txt` and `A.TXT` are one file, in the order
//! it lists them. The account keeps both apart, as Linux does, and what Windows
//! asks or reports under one spelling may be there under another.

use std::cmp::Ordering;

/// Upper case one character for one, and only where lower case gives it back, as
/// Windows does: `ß` stays itself, and `ı` is no `I`.
fn upper(one: char) -> char {
    let mut upper = one.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(only), None) if only.to_lowercase().eq([one]) => only,
        _ => one,
    }
}

fn folded(name: &str) -> impl Iterator<Item = u16> {
    name.chars().flat_map(|one| {
        let mut units = [0; 2];
        let count = upper(one).encode_utf16(&mut units).len();
        units.into_iter().take(count)
    })
}

/// The same for all the spellings Windows takes for one.
#[must_use]
pub fn key(name: &str) -> Vec<u16> {
    folded(name).collect()
}

/// The order `ProjFS` wants a directory in, files and folders together. Given in
/// another, a file already on the disk is listed a second time.
#[must_use]
pub fn order(one: &str, other: &str) -> Ordering {
    folded(one).cmp(folded(other))
}

/// Whether Windows takes the two for one name.
#[must_use]
pub fn same(one: &str, other: &str) -> bool {
    one == other || order(one, other) == Ordering::Equal
}

/// A directory as Windows wants it: the names it can hold, those it asks for, in
/// its order. Given all of them, `dir *.pdf` listed the others too and a file
/// that is not there existed; given in another order, one already on the disk
/// was listed twice; and at a name it cannot hold, the list ended.
#[must_use]
pub fn shown<T>(
    mut list: Vec<T>,
    name: impl Fn(&T) -> &str,
    asked: impl Fn(&str) -> bool,
) -> Vec<T> {
    list.retain(|one| itsanas_folder::scan::fits(name(one), true) && asked(name(one)));
    list.sort_by(|one, other| order(name(one), name(other)));
    list
}

/// What is left of `candidate` after the folder `path`, whatever the spelling:
/// nothing for `path` itself, `None` when it is not under it.
#[must_use]
pub fn rest_under<'a>(candidate: &'a str, path: &str) -> Option<&'a str> {
    let mut rest = candidate;
    if path.is_empty() {
        return Some(rest);
    }
    for part in path.split('/') {
        let (first, after) = rest.split_once('/').unwrap_or((rest, ""));
        if !same(first, part) {
            return None;
        }
        rest = after;
    }
    Some(rest)
}

/// The file of `known` Windows means by `path`: under that very spelling, else
/// the first under another.
#[must_use]
pub fn find<'a>(known: impl Iterator<Item = &'a str> + Clone, path: &str) -> Option<&'a str> {
    let exact = known.clone().find(|one| *one == path);
    exact.or_else(|| known.into_iter().find(|one| same(one, path)))
}

/// The account's name for a file Windows calls `path`: that of the file it has
/// there, else `path`, in the folder as the account spells it.
#[must_use]
pub fn placed(known: &[String], path: &str) -> String {
    let all = known.iter().map(String::as_str);
    if let Some(one) = find(all.clone(), path) {
        return one.to_owned();
    }
    for (at, _) in path.rmatch_indices('/') {
        let (folder, rest) = (&path[..at], &path[at + 1..]);
        let mut under = all.clone().filter_map(|one| {
            let inside = rest_under(one, folder).filter(|inside| !inside.is_empty())?;
            Some(&one[..one.len() - inside.len() - 1])
        });
        let first = under.clone().next();
        if let Some(spelled) = under.find(|one| *one == folder).or(first) {
            return format!("{spelled}/{rest}");
        }
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_in_the_order_windows_lists_them() {
        let mut names = ["Zoo", "_a", "b.txt", "apple.txt", "B.txt.bak", "été", "Aa"];
        names.sort_by(|one, other| order(one, other));
        assert_eq!(
            names,
            ["Aa", "apple.txt", "b.txt", "B.txt.bak", "Zoo", "_a", "été"]
        );
        assert!(same("ÉTÉ.txt", "été.TXT"));
        for (one, other) in [("Straße", "STRASSE"), ("kız", "KIZ"), ("µ", "Μ")] {
            assert!(!same(one, other), "{one} is not {other}");
        }
        assert!(!same("a", "a "));
    }

    /// Third audit, 2026-12-27. Sabotage: `shown` gives the list as it got it.
    #[test]
    fn red_team_windows_is_given_the_names_it_asks_for_in_its_own_order() {
        let list = |asked: fn(&str) -> bool| {
            let all = ["Zoo", "12:30 notes.txt", "B.txt", "a.pdf", "apple.txt"];
            shown(all.to_vec(), |one| one, asked)
        };
        assert_eq!(list(|_| true), ["a.pdf", "apple.txt", "B.txt", "Zoo"]);
        assert_eq!(list(|name| name.starts_with("a.")), ["a.pdf"]);
    }

    #[test]
    fn a_name_is_found_whatever_its_case_and_a_new_one_goes_in_the_same_folder() {
        let known = [
            "Photos/a.jpg",
            "photos/b.jpg",
            "IMG.jpg",
            "img.jpg",
            "a/B/c",
        ]
        .map(str::to_owned);
        for (asked, is) in [
            ("photos/A.jpg", "Photos/a.jpg"),
            ("Photos/b.jpg", "photos/b.jpg"),
            ("img.jpg", "img.jpg"),
            ("IMG.JPG", "IMG.jpg"),
            ("photos/new.jpg", "photos/new.jpg"),
            ("PHOTOS/new.jpg", "Photos/new.jpg"),
            ("A/b/new/d", "a/B/new/d"),
            ("PhotosX/a.jpg", "PhotosX/a.jpg"),
            ("new", "new"),
        ] {
            assert_eq!(placed(&known, asked), is, "{asked}");
        }
        assert_eq!(rest_under("photos/x/y", "Photos"), Some("x/y"));
        assert_eq!(rest_under("photos", "Photos/x"), None);
    }
}
