//! What goes with a question and must be in no file: the question itself is
//! written in the home, where a disk keeps what was deleted.

use std::io::{Read, Write};

use serde_json::Value;
use zeroize::Zeroizing;

/// The most of it: ten thousand files, with a key and two names each.
const MOST: usize = 16 * 1024 * 1024;

/// A JSON value that no log shows and that is wiped when it goes.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Unsaid(Zeroizing<String>);

impl std::fmt::Debug for Unsaid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unsaid(..)")
    }
}

impl Unsaid {
    pub(crate) fn new(value: &Value) -> Self {
        Self(Zeroizing::new(value.to_string()))
    }

    pub(crate) fn value(&self) -> Value {
        serde_json::from_str(&self.0).unwrap_or_default()
    }

    /// Its length, then itself.
    pub(super) fn send(&self, to: &mut impl Write) -> std::io::Result<()> {
        let long = u32::try_from(self.0.len()).map_err(std::io::Error::other)?;
        to.write_all(&long.to_le_bytes())?;
        to.write_all(self.0.as_bytes())
    }

    /// What [`Self::send`] wrote; `None` when it was cut or is too long.
    pub(super) fn heard(from: &mut impl Read) -> Option<Self> {
        let mut long = [0; 4];
        from.read_exact(&mut long).ok()?;
        let long = usize::try_from(u32::from_le_bytes(long)).ok()?;
        if long > MOST {
            return None;
        }
        let mut text = Zeroizing::new(vec![0; long]);
        from.read_exact(&mut text).ok()?;
        let text = String::from_utf8(std::mem::take(&mut *text)).ok()?;
        Some(Self(Zeroizing::new(text)))
    }
}
