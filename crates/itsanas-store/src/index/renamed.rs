//! The files this device renamed knowing them from a log alone, until it is
//! seen that nobody had edited them meanwhile
//! ([`crate::catalogue::follow_edits`]).

use redb::{ReadableTable, TableDefinition};

use super::Index;
use crate::{error::Result, oplog::FileEntry};

/// New name -> postcard-encoded [`Renamed`].
pub(super) const RENAMED: TableDefinition<'_, &str, &[u8]> = TableDefinition::new("renamed");

/// What was renamed: its old name, and the version that was listed there.
pub(crate) type Renamed = (String, FileEntry);

impl Index {
    pub(crate) fn note_renamed(&self, new: &str, renamed: &Renamed) -> Result<()> {
        let encoded = postcard::to_stdvec(renamed)?;
        let txn = self.db.begin_write()?;
        txn.open_table(RENAMED)?.insert(new, encoded.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    pub(crate) fn forget_renamed(&self, new: &[String]) -> Result<()> {
        let txn = self.db.begin_write()?;
        {
            let mut table = txn.open_table(RENAMED)?;
            for new in new {
                table.remove(new.as_str())?;
            }
        }
        txn.commit()?;
        Ok(())
    }

    /// Every one of them, by its new name.
    pub(crate) fn renamed(&self) -> Result<Vec<(String, Renamed)>> {
        let txn = self.db.begin_read()?;
        let mut out = Vec::new();
        for row in txn.open_table(RENAMED)?.iter()? {
            let (new, renamed) = row?;
            out.push((
                new.value().to_owned(),
                postcard::from_bytes(renamed.value())?,
            ));
        }
        Ok(out)
    }
}
