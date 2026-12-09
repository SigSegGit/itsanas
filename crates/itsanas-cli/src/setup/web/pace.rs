//! The round-pace slider of Settings, on every platform: the steps come from
//! the one table (`control::STEPS`), the choice goes back through the same
//! function as `itsanas interval`, into this machine's control file.

use std::path::Path;

use super::json::{array, object, quote};
use crate::control::{Control, Every, STEPS};

/// What the slider shows: the choice in force (`at`, as posted back, and in
/// words), whether this machine is in application mode, and the steps it may
/// choose. The last two steps, 30 s and live, are sent only in application
/// mode: outside it they would be refused.
pub(super) fn pace_json(home: &Path) -> String {
    let control = Control::read(home).unwrap_or_default();
    let app = control.app_mode();
    let steps = STEPS
        .iter()
        .filter(|step| app || !step.needs_app_mode())
        .map(|step| {
            object(&[
                ("every", quote(&step.word())),
                ("words", quote(&words(*step))),
            ])
        });
    object(&[
        ("at", quote(&control.every().word())),
        ("at_words", quote(&words(control.every()))),
        ("app", app.to_string()),
        ("steps", array(steps)),
    ])
}

/// A step in the words the page translates.
pub(super) fn words(every: Every) -> String {
    match every {
        Every::Auto => "automatically".to_owned(),
        other => other.describe(),
    }
}
