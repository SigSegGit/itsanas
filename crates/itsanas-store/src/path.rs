//! Validation for the logical paths a store addresses files by.
//!
//! These strings arrive from two directions: the local filesystem, and — far
//! more importantly — a peer's operation log. A path from a peer is attacker
//! controlled in the case that matters, because the sync engine will eventually
//! turn it into a real file on a real disk. Getting this wrong means a peer can
//! write `../../../.ssh/authorized_keys`.
//!
//! The rules are deliberately strict rather than clever. Anything ambiguous is
//! rejected; there is no normalisation step that an attacker could aim at.

use crate::error::{Result, StoreError};

/// Longest logical path accepted, in bytes.
///
/// Well below the point where any target filesystem complains, and short enough
/// that a peer cannot make the index enormous with one entry.
pub const MAX_PATH_LEN: usize = 1024;

/// Longest single component.
pub const MAX_COMPONENT_LEN: usize = 255;

/// Device names Windows resolves specially regardless of directory or
/// extension. Creating `com1.txt` on the Raspberry Pi and syncing it to the
/// laptop must not open a serial port.
const WINDOWS_RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether `path` holds a character that turns the writing around, so that
/// `invoice\u{202E}fdp.exe` reads as a PDF. A file of the account's own may; one
/// another account names is refused.
#[must_use]
pub fn is_disguised(path: &str) -> bool {
    path.chars()
        .any(|one| matches!(one, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
}

/// Check that `path` is a safe, canonical, relative logical path.
///
/// Accepted: `notes.txt`, `work/reports/q3.pdf`, `Ünïcode ok.txt`.
/// Rejected: absolute paths, `..`, backslashes, empty components, trailing
/// slashes, control characters, and Windows device names.
pub fn validate(path: &str) -> Result<()> {
    let reject = |reason: &'static str| Err(StoreError::InvalidPath(path.to_owned(), reason));

    if path.is_empty() {
        return reject("empty");
    }
    if path.len() > MAX_PATH_LEN {
        return reject("longer than MAX_PATH_LEN");
    }
    if path.contains('\\') {
        return reject("backslash; logical paths use '/' only");
    }
    if path.starts_with('/') {
        return reject("absolute");
    }
    if path.ends_with('/') {
        return reject("trailing slash");
    }
    if path.chars().any(char::is_control) {
        return reject("control character");
    }
    // `C:` and friends are absolute on Windows even without a leading slash.
    if path.as_bytes().get(1) == Some(&b':') {
        return reject("drive-letter prefix");
    }

    for component in path.split('/') {
        if component.is_empty() {
            return reject("empty component");
        }
        if component.len() > MAX_COMPONENT_LEN {
            return reject("component longer than MAX_COMPONENT_LEN");
        }
        if component == "." || component == ".." {
            return reject("relative component");
        }
        // Windows silently strips these, so `evil.txt ` and `evil.txt` would
        // collide on one device and not another.
        if component.ends_with(' ') || component.ends_with('.') {
            return reject("component ends with a space or dot");
        }

        let stem = component
            .split('.')
            .next()
            .unwrap_or(component)
            .to_ascii_lowercase();
        if WINDOWS_RESERVED.contains(&stem.as_str()) {
            return reject("Windows reserved device name");
        }
    }

    Ok(())
}

/// `path` as every machine can hold it: a name [`validate`] refuses for what
/// Windows cannot do with it is given another, and everything else is returned
/// as it is. For the names a phone gives its own files, which Android and iOS
/// let end with a dot: the file enters the account instead of being refused.
/// Never for a path from a peer, which is refused.
///
/// The new name says which it stands for, and only that: `notes.` becomes
/// `notes (1f3a9c)`, the code being that of the name as it was. So the same
/// file is the same path every time, and it does not take the place of a
/// `notes` beside it. Nothing is done about `..`, an empty part or a
/// backslash: those are not names.
#[must_use]
pub fn holdable(path: &str) -> String {
    let parts: Vec<String> = path
        .split('/')
        .enumerate()
        .map(|(index, part)| holdable_part(part, index == 0))
        .collect();
    let held = parts.join("/");
    if held.len() <= MAX_PATH_LEN || !parts.iter().all(|part| is_name(part, false)) {
        return held;
    }

    // Too deep: the first folders that leave room, then one folder standing for
    // all the others, named after the whole of them, then the file.
    let Some((folders, name)) = held.rsplit_once('/') else {
        return held;
    };
    let code = &blake3::hash(folders.as_bytes()).to_hex()[..16];
    let room = MAX_PATH_LEN - name.len() - code.len() - "/()/".len();
    let kept = match cut(folders, room).rsplit_once('/') {
        Some((kept, _)) => format!("{kept}/"),
        None => String::new(),
    };
    format!("{kept}({code})/{name}")
}

/// Whether [`validate`] takes `part`: `a:b` is a drive at the very start of a
/// path and nowhere else.
fn is_name(part: &str, first: bool) -> bool {
    if first {
        validate(part).is_ok()
    } else {
        validate(&format!("-/{part}")).is_ok()
    }
}

fn holdable_part(part: &str, first: bool) -> String {
    if is_name(part, first) || matches!(part, "" | "." | "..") || part.contains('\\') {
        return part.to_owned();
    }

    let mut plain = part.replace(char::is_control, "_");
    if first && plain.as_bytes().get(1) == Some(&b':') {
        plain.replace_range(1..2, "_");
    }
    let plain = plain.trim_end_matches([' ', '.']);
    let code = &blake3::hash(part.as_bytes()).to_hex()[..6];

    // A device name is one whatever follows its first dot, so the code goes
    // before that one; before the extension otherwise, which must stay last for
    // the file to open.
    let first_dot = plain.split_once('.').unwrap_or((plain, ""));
    if WINDOWS_RESERVED.contains(&first_dot.0.to_ascii_lowercase().as_str()) {
        let whole = format!("{} ({code}).{}", first_dot.0, first_dot.1);
        return cut(&whole, MAX_COMPONENT_LEN)
            .trim_end_matches([' ', '.'])
            .to_owned();
    }
    let (stem, extension) = match plain.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && end.len() <= 16 => (stem, format!(".{end}")),
        _ => (plain, String::new()),
    };
    let room = MAX_COMPONENT_LEN - " (123456)".len() - extension.len();
    format!("{} ({code}){extension}", cut(stem, room))
}

/// The start of `text`, at most `bytes` long, ending between two characters.
pub(crate) fn cut(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names a phone's applications really write, and worse. Sabotage: drop the
    /// code (two files become one), or return the name as it was.
    #[test]
    fn red_team_a_name_windows_cannot_hold_gets_one_every_machine_can() {
        let long = format!("Phone/{}.jpg", "\u{e9}".repeat(200));
        let deep = format!("Phone/1:1/{}", "a folder/".repeat(130));
        let (one_deep, other_deep) = (format!("{deep}a.jpg"), format!("{deep}b/a.jpg"));
        let device = format!("Phone/con.{}", "x".repeat(250));
        let names = [
            "Phone/Docs/report.",
            "Phone/Docs/report..",
            "Phone/Docs/report",
            "Phone/Docs/report ",
            "Phone/Docs/report.pdf.",
            "Phone/Docs./report.pdf",
            "Phone/Docs/CON.txt",
            "Phone/Docs/aux.tar.gz",
            "Phone/Docs/nul",
            "Phone/Docs/ ",
            "Phone/Docs/a\u{1}b.txt",
            "a:b.txt",
            &long,
            &device,
            &one_deep,
            &other_deep,
        ];
        let mut given = std::collections::BTreeSet::new();
        for name in names {
            let held = holdable(name);
            accepted(&held);
            assert_eq!(holdable(name), held, "{name:?} is another file every time");
            assert_eq!(holdable(&held), held, "{held:?} is renamed again");
            assert!(
                given.insert(held.to_lowercase()),
                "{name:?} takes the place of another file, as {held:?}"
            );
        }
        for (name, end) in [
            ("Docs/report.pdf.", ".pdf"),
            ("Docs/CON.txt", ".txt"),
            (long.as_str(), ".jpg"),
        ] {
            let held = holdable(name);
            assert!(held.ends_with(end), "{held:?} no longer opens");
        }
    }

    /// Sabotage: rename whatever is refused, or what is not.
    #[test]
    fn red_team_only_a_name_is_made_holdable_never_a_way_out() {
        for path in ["../a", "a/../b", "/etc/passwd", "a//b", "a\\b.", "a/."] {
            assert_eq!(holdable(path), path, "{path:?} is not a name");
            rejected(&holdable(path));
        }
        // Already in accounts under these names: another would be a second copy.
        for path in [
            "notes.txt",
            "Phone/12:30 notes.txt",
            "a/what?.txt",
            ".hidden",
        ] {
            assert_eq!(holdable(path), path, "{path:?} needed no other name");
        }
    }

    #[track_caller]
    fn accepted(path: &str) {
        assert!(validate(path).is_ok(), "{path:?} should have been accepted");
    }

    /// Two spellings of one filename are two files, and that is not decided.
    ///
    /// # What this pins
    ///
    /// macOS hands back **decomposed** names from the filesystem (NFD: `e`
    /// followed by U+0301) where Linux and Windows use **composed** (NFC:
    /// U+00E9). Nothing in this workspace normalises a filename, so the same
    /// `Café.txt` is two different logical paths depending on which machine
    /// wrote it.
    ///
    /// Reproduced on Windows on 2026-09-16 without a Mac, by storing both
    /// forms directly: two `put`s produced two stored files, `scan` wrote both
    /// to NTFS, and the round printed `out  Unicode/Café.txt` **twice** with
    /// `0 conflicts` — identical to the eye, unrelated to the system. Nothing
    /// is lost; what the person gets is a duplicate they cannot tell apart,
    /// and a Mac joining the account would re-upload every accented file it
    /// received from Linux.
    ///
    /// This test does not say that is right. It says it is **current**, so
    /// that adding normalisation is a decision somebody takes on purpose —
    /// canonicalising to NFC on ingest while keeping the on-disk form per
    /// platform is where Syncthing landed — rather than a silent change that
    /// makes every existing accented path unreachable.
    #[test]
    fn the_two_unicode_spellings_of_one_name_are_two_paths_today() {
        let composed = "Caf\u{e9}.txt";
        let decomposed = "Cafe\u{301}.txt";

        assert_ne!(
            composed, decomposed,
            "the fixture is wrong: these must be different byte strings"
        );
        accepted(composed);
        accepted(decomposed);
        assert_ne!(
            composed.len(),
            decomposed.len(),
            "composed is 3 bytes for the accent, decomposed 3 for e + combining mark"
        );
    }

    #[track_caller]
    fn rejected(path: &str) {
        assert!(
            validate(path).is_err(),
            "{path:?} was accepted; a peer could use it to escape the sync root"
        );
    }

    #[test]
    fn ordinary_paths_are_accepted() {
        accepted("notes.txt");
        accepted("work/reports/q3.pdf");
        accepted("a/b/c/d/e/f/g.bin");
        accepted("Ünïcode filename.txt");
        accepted("file.with.many.dots.txt");
        accepted("-leading-dash.txt");
        accepted(".hidden");
    }

    #[test]
    fn traversal_is_rejected_in_every_position() {
        rejected("..");
        rejected("../secrets");
        rejected("a/../../b");
        rejected("a/..");
        rejected("./a");
        rejected("a/./b");
    }

    #[test]
    fn absolute_paths_are_rejected() {
        rejected("/etc/passwd");
        rejected("/");
        rejected("C:/Windows/System32/drivers/etc/hosts");
        rejected("c:relative");
    }

    #[test]
    fn backslashes_are_rejected_rather_than_translated() {
        // Translating would mean `a\b` and `a/b` name the same file on Windows
        // and different files on Linux — the two devices would diverge.
        rejected("a\\b");
        rejected("..\\..\\secrets");
        rejected("C:\\Windows");
    }

    #[test]
    fn windows_device_names_are_rejected() {
        // The Raspberry Pi will happily create these; the laptop must never try.
        rejected("con");
        rejected("CON");
        rejected("nul.txt");
        rejected("com1");
        rejected("LPT9.log");
        rejected("dir/aux/file.txt");

        // Not reserved, and must stay usable.
        accepted("console.txt");
        accepted("common.txt");
        accepted("com0");
        accepted("com10");
    }

    #[test]
    fn trailing_spaces_and_dots_are_rejected() {
        rejected("file.txt ");
        rejected("file.txt.");
        rejected("dir /file.txt");
        rejected("dir./file.txt");
    }

    #[test]
    fn malformed_separators_are_rejected() {
        rejected("");
        rejected("a//b");
        rejected("a/");
        rejected("//a");
    }

    #[test]
    fn control_characters_are_rejected() {
        rejected("a\0b");
        rejected("a\nb");
        rejected("a\rb");
        rejected("a\tb");
    }

    #[test]
    fn oversized_paths_and_components_are_rejected() {
        rejected(&"a".repeat(MAX_PATH_LEN + 1));
        rejected(&format!("dir/{}", "a".repeat(MAX_COMPONENT_LEN + 1)));
        accepted(&"a".repeat(MAX_COMPONENT_LEN));
    }
}
