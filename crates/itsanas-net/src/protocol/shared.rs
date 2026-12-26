//! What two accounts say of a folder they share (`docs/SHARED-FOLDERS.md`):
//! small, bounded pieces of [`Request`](super::Request) and
//! [`Response`](super::Response).

use itsanas_crypto::DeviceId;
use itsanas_store::VersionVector;
use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

pub use itsanas_store::sharing::{GROUPS, MAX_PAST};

/// Most shares one answer says.
pub const MAX_SAID: usize = 256;
/// Most paths one page lists.
pub const MAX_SHARED_ROWS: usize = 512;
/// Longest path or name read.
pub const MAX_SHARED_TEXT: usize = itsanas_store::path::MAX_PATH_LEN;
/// Most devices one version names.
pub const MAX_SHARED_DEVICES: usize = 256;

/// Where a share stands, for the side that says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SharedState {
    /// "I give you this folder."
    Given,
    /// "I took the folder you gave."
    Accepted,
    /// "It is over", from either.
    Ended,
}

/// One share between the two accounts, as the answering one has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedSaid {
    pub share: [u8; 16],
    pub state: SharedState,
    /// The answering account's name.
    pub name: String,
    /// The folder's own name, not where it is.
    pub folder: String,
    pub may_edit: bool,
}

/// A file of the folder as the answering account has it now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    pub size: u64,
    /// How many chunks it is cut in there, which is how it is read.
    pub chunks: u32,
    pub modified_unix: u64,
    pub content_hash: [u8; 32],
    pub version: VersionVector,
    /// What its account says wrote that version: with it, a version that came
    /// from the other side is the same one when it goes back.
    pub author: DeviceId,
}

/// One path of the folder: what it holds and held
/// ([`itsanas_store::sharing::Row`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedRow {
    pub path: String,
    pub now: Option<SharedFile>,
    pub at: u64,
    #[serde(deserialize_with = "past")]
    pub past: Vec<Option<[u8; 32]>>,
}

impl SharedRow {
    /// Whether it is short enough to be one.
    #[must_use]
    pub fn is_acceptable(&self) -> bool {
        self.path.len() <= MAX_SHARED_TEXT
            && self.now.as_ref().is_none_or(|file| {
                file.version.len() <= MAX_SHARED_DEVICES && file.version.can_grow()
            })
    }
}

/// Read a list of at most `MOST`, given up at the first one too many: a frame
/// holds many small things that are large here.
fn at_most<'de, D, T, const MOST: usize>(from: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct List<T, const MOST: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const MOST: usize> Visitor<'de> for List<T, MOST> {
        type Value = Vec<T>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(out, "at most {MOST} of them")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
            let mut found = Vec::new();
            while let Some(one) = list.next_element()? {
                if found.len() == MOST {
                    return Err(A::Error::invalid_length(MOST + 1, &self));
                }
                found.push(one);
            }
            Ok(found)
        }
    }
    from.deserialize_seq(List::<T, MOST>(std::marker::PhantomData))
}

fn past<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Option<[u8; 32]>>, D::Error> {
    at_most::<D, _, MAX_PAST>(from)
}

pub(super) fn said<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<SharedSaid>, D::Error> {
    at_most::<D, _, MAX_SAID>(from)
}

pub(super) fn rows<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<SharedRow>, D::Error> {
    at_most::<D, _, MAX_SHARED_ROWS>(from)
}

/// Most paths of a group one answer lists ([`super::Request::Compare`]).
pub const MAX_COMPARED: usize = 512;

pub(super) fn compared<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<Vec<(String, [u8; 8])>, D::Error> {
    at_most::<D, _, MAX_COMPARED>(from)
}

pub(super) fn groups<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<[u8; 8]>, D::Error> {
    at_most::<D, _, GROUPS>(from)
}
