use std::path::PathBuf;

use itsanas_store::StoreError;

/// Everything that can go wrong mirroring a directory.
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("store: {0}")]
    Store(Box<StoreError>),

    #[error(
        "refusing to act on {0}: it resolves outside the synced folder. \
         A path arriving from a peer must never be able to reach the rest of \
         the filesystem."
    )]
    Escapes(PathBuf),

    #[error(
        "{0} cannot be a file on Windows: its name holds one of : * ? \" < > |. It stays in the account, untouched; rename it on another machine to have it here."
    )]
    NotOnThisSystem(String),

    #[error("the synced folder {0} does not exist")]
    NoFolder(PathBuf),

    #[error(
        "storage unreachable: {root} is there but {why}. Nothing was deleted. \
         If a disk or a network share is not mounted, mount it and run this \
         again. If it was emptied to make room here, `itsanas folder --only-here` \
         keeps the files in the account; `itsanas folder --confirm` deletes \
         them from every machine."
    )]
    StorageUnreachable { root: PathBuf, why: String },

    #[error("file watcher: {0}")]
    Watch(#[from] notify::Error),

    /// A file freed only once the account holds it as this folder does.
    #[error(
        "{0} is not freed: this folder's copy is not the account's, and an unsynced edit would be lost"
    )]
    NotSynced(String),
}

impl From<StoreError> for FolderError {
    fn from(error: StoreError) -> Self {
        Self::Store(Box::new(error))
    }
}

pub type Result<T> = std::result::Result<T, FolderError>;

impl FolderError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
