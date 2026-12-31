//! The private folders open in this process: the page's server, which on a
//! phone is the app itself. Closed when nothing was done in them for a while.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use itsanas_crypto::folder::{FolderKey, RandomId};
use itsanas_store::now_unix;
use zeroize::Zeroizing;

use super::{Door, Locked, Open, Result, all, check_password, params, tries, usage};

/// A folder nobody looks at closes after this.
pub(crate) const IDLE: Duration = Duration::from_secs(5 * 60);

/// How long the hidden folders read for a search are known: typing reads the
/// account no more often.
const KNOWN: Duration = Duration::from_secs(60);

/// What was typed and opens nothing, not to be tried or counted again.
const MOST_WRONG: usize = 256;

struct Kept {
    home: PathBuf,
    open: Arc<Open>,
    used: Instant,
}

/// Typed within this of its beginning, a word is one try: its password was
/// tried in the middle of the typing.
const TYPING: Duration = Duration::from_secs(30);

/// What searches in `home` need: the hidden folders, and what opened none.
struct Searched {
    home: PathBuf,
    hidden: Arc<Vec<Locked>>,
    read: Instant,
    wrong: HashSet<[u8; 32]>,
    last: Option<Last>,
}

/// The last word that opened nothing.
struct Last {
    word: Zeroizing<String>,
    at: Instant,
    counted: tries::Counted,
}

static OPEN: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
static SEARCHED: Mutex<Vec<Searched>> = Mutex::new(Vec::new());
/// One password at a time: each takes a lot of memory for a moment.
static TRYING: Mutex<()> = Mutex::new(());
/// The files chosen on another screen, to be put in a folder.
static CHOSEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Close what nobody used lately.
pub(crate) fn sweep() {
    held(&OPEN).retain(|kept| kept.used.elapsed() < IDLE);
}

/// Keep `open` until it is closed, in the place of the same folder.
pub(crate) fn keep(home: &Path, open: Open) -> Arc<Open> {
    let open = Arc::new(open);
    let mut folders = held(&OPEN);
    folders.retain(|kept| kept.home != home || kept.open.id() != open.id());
    folders.push(Kept {
        home: home.to_owned(),
        open: Arc::clone(&open),
        used: Instant::now(),
    });
    drop(folders);
    changed(home);
    open
}

/// A folder is new, or opens otherwise: the next search reads them again.
pub(crate) fn changed(home: &Path) {
    held(&SEARCHED).retain(|searched| searched.home != home);
}

/// The folder `id`, when it is open.
pub(crate) fn get(home: &Path, id: &RandomId) -> Result<Arc<Open>> {
    sweep();
    let mut folders = held(&OPEN);
    let mut found = folders.iter_mut();
    let found = found.find(|kept| kept.home == home && kept.open.id() == id);
    let kept = found.ok_or_else(|| usage("this private folder is closed: open it again"))?;
    kept.used = Instant::now();
    Ok(Arc::clone(&kept.open))
}

/// Every folder open in `home`.
pub(crate) fn open_here(home: &Path) -> Vec<Arc<Open>> {
    sweep();
    let folders = held(&OPEN);
    let mine = folders.iter().filter(|kept| kept.home == home);
    mine.map(|kept| Arc::clone(&kept.open)).collect()
}

/// Close the folder `id`, or every one of `home`.
pub(crate) fn close(home: &Path, id: Option<&RandomId>) {
    held(&OPEN).retain(|kept| kept.home != home || id.is_some_and(|id| kept.open.id() != id));
}

/// Remember files for the page that opens next.
pub(crate) fn choose(paths: Vec<String>) {
    *held(&CHOSEN) = paths;
}

/// The files chosen, given once.
pub(crate) fn chosen() -> Vec<String> {
    std::mem::take(&mut *held(&CHOSEN))
}

/// Open the folder `locked` with `password`, or say why not.
pub(crate) fn unlock(home: &Path, locked: &Locked, password: &str) -> Result<Arc<Open>> {
    if let Err(wait) = tries::begin(home, &locked.id, now_unix())? {
        return Err(usage(format!(
            "too many wrong passwords. Seconds to wait before the next: {wait}"
        )));
    }
    let _one = held(&TRYING);
    let open = locked.open(password);
    let open = open.ok_or_else(|| usage("that is not the password of this private folder"))?;
    tries::opened(home, &locked.id)?;
    Ok(keep(home, open))
}

fn hidden(home: &Path, door: Door<'_>) -> Result<Arc<Vec<Locked>>> {
    if let Some(known) = held(&SEARCHED)
        .iter()
        .find(|known| known.home == home && known.read.elapsed() < KNOWN)
    {
        return Ok(Arc::clone(&known.hidden));
    }
    let (mut folders, _) = all(door)?;
    folders.retain(Locked::is_hidden);
    let folders = Arc::new(folders);
    let mut searched = held(&SEARCHED);
    let (wrong, last) = searched
        .iter()
        .position(|known| known.home == home)
        .map(|at| searched.swap_remove(at))
        // Another folder came, or another password: what was wrong may be it.
        .filter(|known| ids(&known.hidden) == ids(&folders))
        .map(|known| (known.wrong, known.last))
        .unwrap_or_default();
    searched.push(Searched {
        home: home.to_owned(),
        hidden: Arc::clone(&folders),
        read: Instant::now(),
        wrong,
        last,
    });
    Ok(folders)
}

fn ids(folders: &[Locked]) -> Vec<(RandomId, Vec<Vec<u8>>)> {
    let locks = |folder: &Locked| {
        folder
            .locks
            .iter()
            .map(|lock| lock.sealed.clone())
            .collect()
    };
    folders
        .iter()
        .map(|folder| (folder.id, locks(folder)))
        .collect()
}

/// What [`Searched`] keeps of `home`, to `body`.
fn searched<T>(home: &Path, body: impl FnOnce(&mut Searched) -> T) -> Option<T> {
    let mut all = held(&SEARCHED);
    all.iter_mut().find(|known| known.home == home).map(body)
}

/// The hidden folders whose password is `typed`, opened: several, when they have
/// the same. Or how many seconds to wait first, which says nothing of what there
/// is: it is counted the same with no hidden folder.
pub(crate) fn look(
    home: &Path,
    door: Door<'_>,
    typed: &str,
) -> Result<std::result::Result<Vec<Arc<Open>>, u64>> {
    if check_password(typed).is_err() {
        return Ok(Ok(Vec::new()));
    }
    let word = Zeroizing::new(*blake3::keyed_hash(secret()?, typed.as_bytes()).as_bytes());
    let _one = held(&TRYING);
    let folders = hidden(home, door)?;
    if searched(home, |known| known.wrong.contains(&*word)) == Some(true) {
        return Ok(Ok(Vec::new()));
    }
    // The beginning of this very word, tried while it was typed, was no try.
    let begun = searched(home, |known| {
        let longer =
            |last: &mut Last| last.at.elapsed() < TYPING && typed.starts_with(last.word.as_str());
        known.last.take_if(longer)
    });
    if let Some(begun) = begun.flatten() {
        tries::give_back(home, begun.counted)?;
    }
    let counted = match tries::search(home, now_unix())? {
        Ok(counted) => counted,
        Err(wait) => return Ok(Err(wait)),
    };
    let found: Vec<_> = folders
        .iter()
        .filter_map(|folder| folder.open(typed))
        .collect();
    if folders.is_empty() {
        // As long as with one: how soon the answer comes would tell.
        let none = FolderKey::new([0; 16]).and_then(|key| key.lock(typed, params()));
        none.map_err(usage)?;
    }
    if found.is_empty() {
        searched(home, |known| {
            if known.wrong.len() >= MOST_WRONG {
                known.wrong.clear();
            }
            known.wrong.insert(*word);
            known.last = Some(Last {
                word: Zeroizing::new(typed.to_owned()),
                at: Instant::now(),
                counted,
            });
        });
        return Ok(Ok(Vec::new()));
    }
    tries::give_back(home, counted)?;
    Ok(Ok(found.into_iter().map(|open| keep(home, open)).collect()))
}

/// Under what [`look`] remembers what was typed: this process's own.
fn secret() -> Result<&'static [u8; 32]> {
    static SECRET: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    if let Some(secret) = SECRET.get() {
        return Ok(secret);
    }
    let mut fresh = [0; 32];
    getrandom::fill(&mut fresh).map_err(usage)?;
    Ok(SECRET.get_or_init(|| fresh))
}
