//! How a change is written: on its own, as one of a block's, or to see only.

use redb::{Database, Durability, WriteTransaction};

use crate::error::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// On disk before it is answered.
    Alone,
    /// One change of a block: on disk with the block's last write, in order,
    /// so a crash leaves the first changes of the block and none after.
    Block,
    /// Nothing is kept: only whether the rules would take it.
    Try,
}

impl Pass {
    pub(crate) fn open(self, db: &Database) -> Result<WriteTransaction> {
        let mut txn = db.begin_write()?;
        if self == Self::Block {
            txn.set_durability(Durability::None);
        }
        Ok(txn)
    }

    pub(crate) fn close(self, txn: WriteTransaction) -> Result<()> {
        if self == Self::Try {
            txn.abort()?;
        } else {
            txn.commit()?;
        }
        Ok(())
    }
}
