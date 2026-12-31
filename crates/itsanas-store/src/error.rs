use std::path::PathBuf;

use itsanas_crypto::CryptoError;

/// Everything that can go wrong below the sync engine.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("i/o error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("i/o error: {0}")]
    BareIo(#[from] std::io::Error),

    /// Nothing is destroyed for good on what part of the logs say.
    #[error(
        "nothing was destroyed: this machine does not have the whole log of another of yours. Have both on, sync, and try again"
    )]
    LogsNotWhole,

    #[error("cryptographic failure: {0}")]
    Crypto(#[from] CryptoError),

    #[error("index database: {0}")]
    Database(Box<redb::Error>),

    #[error("encoding: {0}")]
    Encoding(#[from] postcard::Error),

    #[error("chunk {0} is referenced by the index but missing from the blob store")]
    MissingChunk(String),

    #[error("segment {segment} is signed by a device that does not match its envelope")]
    SegmentSignature { segment: String },

    #[error(
        "segment {segment} claims to follow {expected}, but the previous segment on this chain is {found}"
    )]
    SegmentChainBroken {
        segment: String,
        expected: String,
        found: String,
    },

    /// Another disk holds this machine's identity and wrote ahead of it: a
    /// copy of the same key image, both in use (`Store::note_twin`).
    #[error(
        "another disk holds this machine's identity and has written its own changes ({0}): what this one wrote would never reach the account's other machines, so it writes nothing more until one of the two is set up afresh as a machine of its own. A disk put back to an older image that was written on before it met the others is one too. Nothing was deleted"
    )]
    Twin(String),

    #[error("path {0:?} is not valid for a store: {1}")]
    InvalidPath(String, &'static str),

    /// Its list of chunks would not fit one entry of the log
    /// (`MAX_FILE_SIZE`).
    #[error("{0} is too large for the account: a file may hold up to 32 GiB, in 240,000 chunks")]
    FileTooLarge(String),

    #[error("invalid chunker configuration: {0}")]
    ChunkerConfig(&'static str),

    #[error(
        "{0} is already open in another process.\n\
         Only one process at a time may hold a node's state — most likely \
         its daemon (or `itsanas serve`) is running. Commands that change \
         the node need it stopped: stop it and try again."
    )]
    Locked(PathBuf),

    #[error(
        "refusing to open a store for published test identity {0}: its recovery \
         phrase is printed in the documentation, so its data is public"
    )]
    PublishedTestIdentity(String),

    #[error(
        "{path} would bring this account to at least {total} bytes, over the \
         {allowed} bytes it may hold (it holds {account} without it). Nothing \
         was stored."
    )]
    OverBudget {
        /// The logical path that was being written.
        path: String,
        /// The account's bytes before this write, not counting whatever the
        /// write would have replaced.
        account: u64,
        /// What the account would have held. A lower bound when the refusal
        /// came part-way through a stream: the rest was never read.
        total: u64,
        /// What the account may hold.
        allowed: u64,
    },

    #[error(
        "{path} needs at least {incoming} bytes on this disk, and only {room} are \
         free once the space this machine pledged to others is set aside. \
         Nothing was stored. Free some disk, or lower the pledge with \
         `itsanas space`."
    )]
    DiskFull {
        /// The logical path that was being written.
        path: String,
        /// The bytes this write would have added. A lower bound when the
        /// refusal came part-way through a stream.
        incoming: u64,
        /// What the disk could take without eating into the pledge.
        room: u64,
    },

    #[error("{0}")]
    Corrupt(String),
}

/// Result type used throughout the store.
pub type Result<T> = std::result::Result<T, StoreError>;

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

macro_rules! from_redb {
    ($($ty:ty),* $(,)?) => {
        $(
            impl From<$ty> for StoreError {
                fn from(error: $ty) -> Self {
                    Self::Database(Box::new(error.into()))
                }
            }
        )*
    };
}

from_redb!(
    redb::Error,
    redb::DatabaseError,
    redb::TransactionError,
    redb::TableError,
    redb::StorageError,
    redb::CommitError,
);
