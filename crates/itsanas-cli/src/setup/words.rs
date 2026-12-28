//! The 24 words asked of a person who reads them off a sheet: one misread
//! letter is asked again, not a reason to begin the setup anew.

use itsanas_crypto::{MasterSecret, PhraseProblem};
use zeroize::Zeroizing;

use super::{Secret, SecretPrompt};
use crate::error::{CliError, Result};

/// How many times the words are asked for before the whole thing stops.
pub(crate) const TRIES: usize = 3;

/// The words as typed, and the account they open. `again` is told why they are
/// asked for once more: by the number of a word, never by the word.
pub(crate) fn ask(
    prompt: &mut dyn SecretPrompt,
    mut again: impl FnMut(&str),
) -> Result<(Secret, MasterSecret)> {
    let mut typed = prompt.recovery_phrase()?;
    for left in (0..TRIES).rev() {
        let words = Zeroizing::new(crate::phrase_words(&typed));
        let Some(problem) = MasterSecret::phrase_problem(&words) else {
            let master = MasterSecret::from_recovery_phrase(&words)?;
            return Ok((words, master));
        };
        let why = said(problem);
        if left == 0 {
            return Err(CliError::Usage(why));
        }
        again(&why);
        typed = prompt.recovery_phrase_again(&typed, &why)?;
    }
    Err(CliError::Usage("no words were given".to_owned()))
}

/// Where to look on the sheet.
pub(crate) fn said(problem: PhraseProblem) -> String {
    match problem {
        PhraseProblem::UnknownWord(at) => {
            format!("word {at} is in no recovery phrase: read it again on your sheet")
        }
        PhraseProblem::WordCount(count) => {
            format!("24 words are needed, in order; this has {count}")
        }
        PhraseProblem::Checksum => {
            "each word is a real one, and together they open nothing: one is misread, or two are swapped"
                .to_owned()
        }
    }
}
