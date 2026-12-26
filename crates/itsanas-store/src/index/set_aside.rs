//! The versions this device set aside at each path, until something is written
//! there over them ([`crate::Store::note_set_aside`]).

use redb::TableDefinition;
use serde::{Deserialize, Serialize};

use super::Index;
use crate::{error::Result, oplog::FileEntry};

/// Path -> postcard-encoded `Vec<SetAside>`.
pub(super) const SET_ASIDE: TableDefinition<'_, &str, &[u8]> = TableDefinition::new("set_aside");

/// A version that lost its path to another made apart from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetAside {
    /// The name of its copy ([`crate::conflict::sibling_path`]); empty once
    /// that was edited or deleted, which settled it: it stays noted, or one of
    /// the same content that comes later would take the path. The trace of the
    /// delete does not stay, so the copy is not asked again.
    pub(crate) copy: String,
    pub(crate) entry: FileEntry,
}

impl SetAside {
    pub(crate) fn of(path: &str, entry: &FileEntry) -> Self {
        let (author, sequence) = entry.authorship();
        Self {
            copy: crate::conflict::sibling_path(path, author, sequence),
            entry: entry.clone(),
        }
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.copy.is_empty()
    }
}

impl Index {
    pub(crate) fn set_aside(&self, path: &str) -> Result<Vec<SetAside>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SET_ASIDE)?;
        Ok(match table.get(path)? {
            Some(value) => postcard::from_bytes(value.value())?,
            None => Vec::new(),
        })
    }

    /// The paths beginning with `start` something was set aside at.
    pub(crate) fn set_aside_from(&self, start: &str) -> Result<Vec<String>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SET_ASIDE)?;
        let mut out = Vec::new();
        for row in table.range(start..)? {
            let (path, _) = row?;
            if !path.value().starts_with(start) {
                break;
            }
            out.push(path.value().to_owned());
        }
        Ok(out)
    }

    /// Keep `rows` for `path`; none takes its row away.
    pub(crate) fn keep_set_aside(&self, path: &str, rows: &[SetAside]) -> Result<()> {
        let encoded = postcard::to_stdvec(rows)?;
        let txn = self.db.begin_write()?;
        {
            let mut table = txn.open_table(SET_ASIDE)?;
            if rows.is_empty() {
                table.remove(path)?;
            } else {
                table.insert(path, encoded.as_slice())?;
            }
        }
        txn.commit()?;
        Ok(())
    }
}
