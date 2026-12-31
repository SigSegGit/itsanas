//! A private folder: a part of an account that opens with a password of its
//! own (`docs/PRIVATE-FOLDERS.md`).
//!
//! Its key is random and sealed under the password, so changing the password
//! seals nothing else again. Each file has a key of its own, derived from the
//! folder's and from the file's random identifier: whoever is handed one file's
//! key has that file, and no other.
//!
//! A content is cut into records so that a film opens at its middle. Each is
//! bound to its place and to whether it is the last: one that is moved,
//! repeated, dropped, or taken from another file does not open.

use std::io::{Read, Write};

use zeroize::Zeroizing;

use crate::{
    error::{CryptoError, Result},
    kdf,
    keystore::{KdfParams, Keystore},
    seal::{self, RANDOM_OVERHEAD},
    secret::{SecretBytes, SymmetricKey},
};

/// How much of a content one record holds.
pub const RECORD: usize = 64 * 1024;

/// What one full record takes sealed.
pub const SEALED_RECORD: usize = RECORD + RANDOM_OVERHEAD;

/// A name is padded to a multiple of this: its length says little.
const NAME_STEP: usize = 64;

/// What names a folder, or a file in one: random, and in clear.
pub type RandomId = [u8; 16];

/// A new random identifier.
///
/// # Errors
///
/// When the system has no randomness to give.
pub fn random_id() -> Result<RandomId> {
    Ok(*SecretBytes::<16>::random()?.expose())
}

/// The key of a private folder, wiped when it goes.
#[derive(Clone, Debug)]
pub struct FolderKey {
    id: RandomId,
    key: SymmetricKey,
}

impl FolderKey {
    /// A new folder's.
    ///
    /// # Errors
    ///
    /// When the system has no randomness to give.
    pub fn new(id: RandomId) -> Result<Self> {
        Ok(Self {
            id,
            key: SymmetricKey::random()?,
        })
    }

    /// The folder it opens.
    #[must_use]
    pub const fn id(&self) -> &RandomId {
        &self.id
    }

    /// The key sealed under `password`, for that folder alone.
    ///
    /// # Errors
    ///
    /// When it cannot be sealed.
    pub fn lock(&self, password: &str, params: KdfParams) -> Result<Vec<u8>> {
        let lock = Keystore::lock(password, &label(&self.id), self.key.expose(), params)?;
        let mut out = blake3::hash(self.proof().expose()).as_bytes().to_vec();
        out.extend_from_slice(&lock.to_bytes());
        Ok(out)
    }

    /// What shows that its holder opened the folder, to somebody who has its
    /// lock alone ([`is_proof`]). It opens nothing.
    #[must_use]
    pub fn proof(&self) -> SecretBytes<32> {
        kdf::expand(&self.key, &labelled(b"proof", &self.id))
    }

    /// The key of folder `id`, from what [`Self::lock`] gave.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Decrypt`] for another password, or another folder's lock.
    pub fn unlock(id: RandomId, password: &str, lock: &[u8]) -> Result<Self> {
        let sealed = lock.get(PROVES..).unwrap_or_default();
        let opened = Keystore::from_bytes(sealed)?.unlock(password, &label(&id))?;
        let opened = Zeroizing::new(opened);
        Ok(Self {
            id,
            key: SymmetricKey::from_slice(&opened)?,
        })
    }

    /// The key of the content of one file.
    #[must_use]
    pub fn file(&self, file: &RandomId) -> FileKey {
        FileKey(kdf::expand(&self.key, &labelled(b"content/", file)))
    }

    fn names(&self, file: &RandomId) -> SymmetricKey {
        kdf::expand(&self.key, &labelled(b"name/", file))
    }

    /// Seal what `file` is called.
    ///
    /// # Errors
    ///
    /// When it is too long, or cannot be sealed.
    pub fn seal_name(&self, file: &RandomId, name: &[u8]) -> Result<Vec<u8>> {
        let long = u16::try_from(name.len())
            .map_err(|_| CryptoError::Malformed("name of a private file"))?;
        let mut padded = Zeroizing::new(long.to_le_bytes().to_vec());
        padded.extend_from_slice(name);
        let whole = padded.len().next_multiple_of(NAME_STEP);
        padded.resize(whole, 0);
        seal::seal_with_key(&self.names(file), &self.id, &padded)
    }

    /// What [`Self::seal_name`] sealed.
    ///
    /// # Errors
    ///
    /// When it is not a name of that file of this folder.
    pub fn open_name(&self, file: &RandomId, sealed: &[u8]) -> Result<Vec<u8>> {
        let padded = Zeroizing::new(seal::open_with_key(&self.names(file), &self.id, sealed)?);
        let bad = || CryptoError::Malformed("name of a private file");
        let (long, rest) = padded.split_first_chunk::<2>().ok_or_else(bad)?;
        let name = rest.get(..usize::from(u16::from_le_bytes(*long)));
        Ok(name.ok_or_else(bad)?.to_vec())
    }
}

/// How much of a lock tells a proof.
const PROVES: usize = 32;

/// Whether `proof` is that of the folder `lock` is the lock of.
#[must_use]
pub fn is_proof(lock: &[u8], proof: &[u8]) -> bool {
    lock.split_at_checked(PROVES)
        .is_some_and(|(proves, _)| blake3::hash(proof) == *proves)
}

fn label(id: &RandomId) -> String {
    id.iter()
        .fold("itsanas/private-folder/".to_owned(), |mut label, byte| {
            use std::fmt::Write as _;
            let _ = write!(label, "{byte:02x}");
            label
        })
}

fn labelled(kind: &[u8], file: &RandomId) -> Vec<u8> {
    [b"itsanas/private-folder/".as_slice(), kind, file].concat()
}

/// The key of the content of one file of a private folder.
#[derive(Clone, Debug)]
pub struct FileKey(SymmetricKey);

impl FileKey {
    /// The key itself, to hand this file to somebody else.
    #[must_use]
    pub const fn expose(&self) -> &[u8; 32] {
        self.0.expose()
    }

    /// The key [`Self::expose`] gave.
    ///
    /// # Errors
    ///
    /// When it is not as long as one.
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        Ok(Self(SymmetricKey::from_slice(bytes)?))
    }

    /// Seal all that `clear` holds into `sealed`, a record at a time; how much
    /// there was.
    ///
    /// # Errors
    ///
    /// When one cannot be read or the other written.
    pub fn seal(&self, clear: impl Read, sealed: impl Write) -> std::io::Result<u64> {
        let mut into = Sealing::new(self.clone(), sealed);
        let mut buffer = Zeroizing::new(vec![0; RECORD]);
        let mut clear = clear;
        loop {
            let read = match clear.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            into.write_all(&buffer[..read])?;
        }
        into.finish()?;
        Ok(into.taken)
    }

    /// Open record `number` of a content `sealed_size` long.
    ///
    /// # Errors
    ///
    /// When it is not that record of that file, whole and as it was sealed.
    pub fn open(&self, number: u64, sealed_size: u64, record: &[u8]) -> Result<Vec<u8>> {
        let last = number + 1 == records(sealed_size);
        seal::open_with_key(&self.0, &place(number, last), record)
    }

    /// A reader of the content sealed in `sealed`, `sealed_size` long.
    #[must_use]
    pub const fn reader<R: Read>(&self, sealed: R, sealed_size: u64) -> Opening<'_, R> {
        Opening {
            key: self,
            sealed,
            sealed_size,
            next: 0,
            clear: Vec::new(),
            given: 0,
        }
    }
}

fn place(number: u64, last: bool) -> [u8; 9] {
    let mut place = [0; 9];
    place[..8].copy_from_slice(&number.to_le_bytes());
    place[8] = u8::from(last);
    place
}

/// How many records a sealed content of that size is.
#[must_use]
pub const fn records(sealed_size: u64) -> u64 {
    sealed_size.div_ceil(SEALED_RECORD as u64)
}

/// How long the content is that takes `sealed_size` sealed; `None` when none
/// does.
#[must_use]
pub const fn clear_size(sealed_size: u64) -> Option<u64> {
    let overhead = records(sealed_size) * RANDOM_OVERHEAD as u64;
    if overhead == 0 {
        return None;
    }
    sealed_size.checked_sub(overhead)
}

/// A content being sealed as it comes, piece by piece.
#[derive(Debug)]
pub struct Sealing<W: Write> {
    key: FileKey,
    sealed: W,
    held: Zeroizing<Vec<u8>>,
    number: u64,
    /// How much came so far.
    pub taken: u64,
}

impl<W: Write> Sealing<W> {
    /// Seal into `sealed` with `key`.
    pub fn new(key: FileKey, sealed: W) -> Self {
        Self {
            key,
            sealed,
            held: Zeroizing::new(Vec::with_capacity(RECORD)),
            number: 0,
            taken: 0,
        }
    }

    fn record(&mut self, last: bool) -> std::io::Result<()> {
        let record = seal::seal_with_key(&self.key.0, &place(self.number, last), &self.held)
            .map_err(std::io::Error::other)?;
        self.sealed.write_all(&record)?;
        self.held.clear();
        self.number += 1;
        Ok(())
    }

    /// Seal the last record: without it the content does not open.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn finish(&mut self) -> std::io::Result<()> {
        self.record(true)?;
        self.sealed.flush()
    }
}

impl<W: Write> Write for Sealing<W> {
    fn write(&mut self, clear: &[u8]) -> std::io::Result<usize> {
        // A full record waits for more to come: the last one says it is.
        if self.held.len() == RECORD && !clear.is_empty() {
            self.record(false)?;
        }
        let taken = clear.len().min(RECORD - self.held.len());
        self.held.extend_from_slice(&clear[..taken]);
        self.taken += taken as u64;
        Ok(taken)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What [`FileKey::reader`] gives.
#[derive(Debug)]
pub struct Opening<'a, R: Read> {
    key: &'a FileKey,
    sealed: R,
    sealed_size: u64,
    next: u64,
    clear: Vec<u8>,
    given: usize,
}

impl<R: Read> Read for Opening<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        while self.given == self.clear.len() {
            if self.next == records(self.sealed_size) {
                return Ok(0);
            }
            let before = self.next * SEALED_RECORD as u64;
            let left = (self.sealed_size - before).min(SEALED_RECORD as u64);
            let mut record = vec![0; usize::try_from(left).unwrap_or(SEALED_RECORD)];
            self.sealed.read_exact(&mut record)?;
            let opened = self.key.open(self.next, self.sealed_size, &record);
            self.clear = opened.map_err(std::io::Error::other)?;
            self.given = 0;
            self.next += 1;
        }
        let taken = into.len().min(self.clear.len() - self.given);
        into[..taken].copy_from_slice(&self.clear[self.given..self.given + taken]);
        self.given += taken;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHEAP: KdfParams = KdfParams::INSECURE_FOR_TESTS;

    fn folder() -> FolderKey {
        FolderKey::new([1; 16]).expect("randomness")
    }

    fn content(size: usize) -> Vec<u8> {
        (0..=250u8).cycle().take(size).collect()
    }

    fn sealed(key: &FileKey, clear: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let taken = key.seal(clear, &mut out).expect("seal");
        assert_eq!(taken, clear.len() as u64);
        out
    }

    fn opened(key: &FileKey, sealed: &[u8]) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        key.reader(sealed, sealed.len() as u64)
            .read_to_end(&mut out)?;
        Ok(out)
    }

    /// Sabotage: the same label for every folder; or the key derived from the
    /// folder's id.
    #[test]
    fn red_team_a_private_folder_opens_with_its_own_password_alone() {
        let key = folder();
        let lock = key.lock("one", CHEAP).expect("lock");
        let again = FolderKey::unlock([1; 16], "one", &lock).expect("its password");
        let name = key.seal_name(&[2; 16], b"a").expect("seal");
        assert_eq!(again.open_name(&[2; 16], &name).expect("open"), b"a");
        for (id, password) in [([1; 16], "two"), ([1; 16], ""), ([9; 16], "one")] {
            assert!(FolderKey::unlock(id, password, &lock).is_err());
        }
        let other = FolderKey::new([1; 16]).expect("randomness");
        assert!(is_proof(&lock, again.proof().expose()));
        for wrong in [other.proof().expose().as_slice(), &lock[..32], b""] {
            assert!(!is_proof(&lock, wrong), "proved without the key");
        }
        assert!(
            other.open_name(&[2; 16], &name).is_err(),
            "two folders have one key"
        );
    }

    /// Sabotage: seal the name with no padding, or unbound from its file.
    #[test]
    fn red_team_a_private_name_is_bound_to_its_file_and_hides_its_length() {
        let key = folder();
        let short = key.seal_name(&[2; 16], b"a").expect("seal");
        let long = key.seal_name(&[2; 16], &[b'b'; 60]).expect("seal");
        assert_eq!(short.len(), long.len(), "the length of a name is seen");
        assert!(key.open_name(&[3; 16], &short).is_err());
        let accents = "Vacances/été à la mer.jpg".repeat(20);
        let name = key.seal_name(&[2; 16], accents.as_bytes()).expect("seal");
        assert_eq!(
            key.open_name(&[2; 16], &name).expect("open"),
            accents.as_bytes()
        );
    }

    /// Sabotage: a last record that does not say so; or count the records of a
    /// content that ends on a full one wrongly.
    #[test]
    fn a_private_content_comes_out_whole_whatever_its_size() {
        let key = folder().file(&[2; 16]);
        for size in [0, 1, RECORD - 1, RECORD, RECORD + 1, 3 * RECORD, 200_000] {
            let clear = content(size);
            let kept = sealed(&key, &clear);
            assert_eq!(clear_size(kept.len() as u64), Some(size as u64), "{size}");
            assert!(opened(&key, &kept).expect("open") == clear, "{size}");
        }
        assert_eq!(clear_size(0), None);
        assert_eq!(clear_size(RANDOM_OVERHEAD as u64 - 1), None);
    }

    /// Sabotage: bind no place, or not the end; or one key for every file.
    #[test]
    fn red_team_records_moved_cut_or_taken_from_another_file_do_not_open() {
        let folder = folder();
        let key = folder.file(&[2; 16]);
        let kept = sealed(&key, &content(3 * RECORD));
        let (first, rest) = kept.split_at(SEALED_RECORD);
        let (second, third) = rest.split_at(SEALED_RECORD);
        for (why, wrong) in [
            ("swapped", [second, first, third].concat()),
            ("cut at a record", [first, second].concat()),
            ("repeated", [first, first, second, third].concat()),
            ("the first dropped", [second, third].concat()),
            ("cut inside a record", kept[..kept.len() - 1].to_vec()),
        ] {
            assert!(opened(&key, &wrong).is_err(), "{why}");
        }
        assert!(opened(&folder.file(&[3; 16]), &kept).is_err());
        let handed = FileKey::from_slice(key.expose()).expect("a key");
        assert_eq!(opened(&handed, &kept).expect("open"), content(3 * RECORD));
    }
}
