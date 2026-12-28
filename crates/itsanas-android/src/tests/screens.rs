//! The Kotlin of the screens, read as text: what an emulator shows too late
//! or only by chance.

use std::path::Path;

/// Every Kotlin file of the application, by name.
fn kotlin() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../android/app/src/main/java/fr/ngas/itsanas");
    let mut read: Vec<(String, String)> = std::fs::read_dir(&dir)
        .expect("the application's sources")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "kt"))
        .map(|path| {
            let name = path.file_name().expect("name").to_string_lossy();
            let text = std::fs::read_to_string(&path).expect("Kotlin");
            (name.into_owned(), text.replace("\r\n", "\n"))
        })
        .collect();
    read.sort();
    assert!(read.len() > 20, "the sources were not found: {dir:?}");
    read
}

/// The block that opens at the end of `text`'s first line, to its closing brace.
fn block(text: &str) -> &str {
    let mut depth = 0;
    for (at, letter) in text.char_indices().skip_while(|(_, letter)| *letter != '{') {
        match letter {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &text[..=at];
        }
    }
    text
}

/// Leaving a screen ends its coroutines with an exception, once the native
/// call under way is over: caught with the failures, it was shown over the
/// next screen as "That did not work", of files that had been deleted, and
/// turned the fingerprint off. So whatever catches everything lets that one
/// through, itself or in the `catch` before it. Sabotage: catch `Throwable`
/// in `orSay` without the `catch` before it; or in the fingerprint's unlock.
#[test]
fn red_team_leaving_a_screen_is_no_failure() {
    let mut seen = 0;
    for (name, text) in kotlin() {
        for (at, _) in text.match_indices("catch (") {
            let rest = &text[at..];
            let caught = rest.split(')').next().unwrap_or_default();
            if !caught.ends_with(": Throwable") {
                continue;
            }
            seen += 1;
            // The `catch` that ends where this one begins, if there is one.
            let first = text[..at]
                .rmatch_indices("catch (")
                .next()
                .is_some_and(|(other, _)| {
                    let other_block = block(&text[other..]);
                    other_block
                        .split(')')
                        .next()
                        .is_some_and(|caught| caught.ends_with("CancellationException"))
                        && text[other + other_block.len()..at].trim().is_empty()
                });
            let line = text[..at].lines().count();
            assert!(
                first || block(rest).contains("is CancellationException) throw "),
                "{name}:{line} takes a screen that was left for a failure"
            );
        }
    }
    assert!(seen > 5, "only {seen} were read");
}

/// A row chosen by a gesture alone cannot be chosen with `TalkBack`, which
/// makes no gesture but asks each row what it does: Rename and Versions, shown
/// once a file is chosen, were out of reach. Sabotage: drop the row's
/// `onLongClick`.
#[test]
fn red_team_a_file_is_chosen_without_a_gesture() {
    let mut rows = 0;
    for (name, text) in kotlin() {
        let lines: Vec<&str> = text.lines().collect();
        for (at, _) in lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("detectTapGestures(onLongPress"))
        {
            rows += 1;
            // The modifiers that follow, on the same element.
            let near = lines[at..(at + 12).min(lines.len())].join("\n");
            assert!(
                near.contains("onLongClick(") && near.contains("selected = "),
                "{name} has a long press that only a finger can make"
            );
        }
    }
    assert_eq!(
        rows, 1,
        "another row takes a long press: hold it to this too"
    );
}

/// The recovery words shown over Unlock lifted its protection from captures as
/// they left; copied, they stayed in the clipboard, the application told nothing
/// of it from the background; and a release made where the key is not was signed
/// with another, which every phone refuses. Sabotages: lift it at the first that
/// leaves; clear only what can be read; build it all the same.
#[test]
fn red_team_words_are_not_left_in_sight_nor_a_release_signed_with_another_key() {
    let sources = kotlin();
    let (_, fields) = sources
        .iter()
        .find(|(name, _)| name.ends_with("Fields.kt"))
        .expect("Fields.kt");
    assert!(fields.contains("if (left == 0) window.clearFlags("));
    assert!(fields.contains("if (description == null || description.label"));
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let read = |name: &str| std::fs::read_to_string(scripts.join(name)).expect("script");
    let build = read("build-apk.sh");
    let refused = build
        .find("${ITSANAS_PUBLISH:-}")
        .expect("the key is asked");
    let builds = build.find("assemble${variant^}").expect("the build");
    assert!(refused < builds, "found out after the build");
    assert!(read("sign-release.ps1").contains("$env:ITSANAS_PUBLISH = '1'"));
}

/// The policy says why in English, and the Files screen showed it as it came to
/// a person who reads French. Sabotage: show what it says.
#[test]
fn red_team_why_a_round_moved_nothing_is_said_in_the_phones_language() {
    use itsanas_policy::{Attention, Conditions, Network, Power, Settings, plan};
    let sources = kotlin();
    let files = sources
        .iter()
        .find(|(name, _)| name.ends_with("FilesScreen.kt"));
    let (_, screen) = files.expect("FilesScreen.kt");
    assert!(!screen.contains("?: plan.because)\n"), "said as it came");
    for network in [Network::None, Network::Metered, Network::Unmetered] {
        for content_on_metered in [false, true] {
            let conditions = Conditions {
                network,
                power: Power::Charging,
                attention: Attention::Foreground,
            };
            let settings = Settings {
                content_on_metered,
                ..Settings::default()
            };
            let why = plan(conditions, settings).because;
            assert!(
                screen.contains(&format!("\"{why}\" -> R.string.why_")),
                "{why}"
            );
        }
    }
}
