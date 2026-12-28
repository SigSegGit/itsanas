//! What the store lost of a file that is still in the folder, taken from there:
//! no other machine may have it, and none has to be reached.

use std::{collections::BTreeMap, fs::File, sync::atomic::Ordering};

use itsanas_store::Store;

use crate::{Folder, ReconcileReport, Result, scan};

impl Folder {
    /// Take back from the files `on_disk` the chunks this machine's disk lost,
    /// and note in `report` how many, and the files that could not be read:
    /// each is for itself, and the pass goes on. Tried once for each number of
    /// losses, and at each `deep` pass: a file that no longer has what was lost
    /// is not read at every pass.
    pub(crate) fn take_back(
        &self,
        store: &Store,
        on_disk: &BTreeMap<String, scan::DiskFile>,
        deep: bool,
        report: &mut ReconcileReport,
    ) -> Result<()> {
        let losses = store.loss_count()?;
        if losses == 0 || (self.losses_tried.load(Ordering::Relaxed) == losses && !deep) {
            return Ok(());
        }
        for (path, lost) in store.files_with_losses()? {
            if !on_disk.contains_key(&path) {
                continue;
            }
            let real = scan::to_filesystem(&self.root, &path)?;
            // One that cannot be opened is said by the pass itself.
            let Ok(file) = File::open(real) else {
                continue;
            };
            match store.take_back(file, &lost) {
                Ok(back) => report.taken_back += back,
                Err(error) => report.failed.push((path, error.to_string())),
            }
        }
        self.losses_tried
            .store(store.loss_count()?, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_store::ChunkerConfig;

    use super::*;

    /// A chunk of two files is lost, and one of the two cannot be read in the
    /// folder either: it opens, and its bytes do not come. Every pass ended
    /// there, so no new file reached the account and nothing that arrived was
    /// written out. The other files go on, and the pass names that one.
    /// Sabotage: end the pass at the first file that cannot be read.
    #[test]
    fn red_team_one_file_that_cannot_be_read_stops_no_other() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            ChunkerConfig::default(),
        )
        .expect("store");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        let film: Vec<u8> = (0_u32..200_000).flat_map(u32::to_le_bytes).collect();
        let song: Vec<u8> = film.iter().rev().copied().collect();
        for (path, content) in [("film.bin", &film), ("song.bin", &song)] {
            std::fs::write(folder.root().join(path), content).expect("write");
        }
        folder.reconcile(&store, false).expect("pass");
        for path in ["film.bin", "song.bin"] {
            let chunk = store.stat(path).expect("stat").expect("entry").chunks[1];
            store.blobs().spoil(&chunk).expect("spoil");
            assert!(store.read_file(path).is_err());
        }
        let on_disk = scan::scan(folder.root()).expect("scan");
        let unread = unreadable(&folder.root().join("film.bin"));

        let mut report = ReconcileReport::default();
        folder
            .take_back(&store, &on_disk, false, &mut report)
            .expect("the pass ended at one file");
        assert_eq!(report.taken_back, 1, "{report:?}");
        assert_eq!(report.failed.len(), 1, "{report:?}");
        assert_eq!(report.failed[0].0, "film.bin");
        assert_eq!(store.read_file("song.bin").expect("read"), Some(song));

        // The whole pass, where another program can hold the bytes of a file.
        if cfg!(windows) {
            std::fs::write(folder.root().join("new.txt"), b"since").expect("write");
            folder.reconcile(&store, true).expect("pass");
            assert!(store.stat("new.txt").expect("stat").is_some());
        }
        drop(unread);
    }

    /// Have the file at `path` open and not be read, until the answer goes.
    #[cfg(windows)]
    fn unreadable(path: &Path) -> File {
        let file = File::open(path).expect("open");
        file.lock().expect("lock");
        file
    }

    /// As above: a directory in its place opens too.
    #[cfg(not(windows))]
    fn unreadable(path: &Path) -> File {
        std::fs::remove_file(path).expect("remove");
        std::fs::create_dir(path).expect("directory");
        File::open(path).expect("open")
    }
}
