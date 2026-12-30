//! The private folders open in this process: the page's server, which on a
//! phone is the app itself. Closed when nothing was done in them for a while.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use itsanas_crypto::folder::RandomId;
use itsanas_store::now_unix;
use itsanas_store::private::id_text;
use zeroize::Zeroizing;

use super::{Door, Locked, Open, Result, all, check_password, tries, usage};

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

/// What searches in `home` need: the hidden folders, and what opened none.
struct Searched {
    home: PathBuf,
    hidden: Arc<Vec<Locked>>,
    read: Instant,
    wrong: HashSet<[u8; 32]>,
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
    let wrong = searched
        .iter()
        .position(|known| known.home == home)
        .map(|at| searched.swap_remove(at))
        // Another folder came, or another password: what was wrong may be it.
        .filter(|known| ids(&known.hidden) == ids(&folders))
        .map(|known| known.wrong)
        .unwrap_or_default();
    searched.push(Searched {
        home: home.to_owned(),
        hidden: Arc::clone(&folders),
        read: Instant::now(),
        wrong,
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

/// The hidden folders whose password is `typed`, opened. It is what a person
/// types in a search: asked apart from the search and after it, it answers the
/// same nothing whether there is no such folder, a wrong password, or too many.
pub(crate) fn look(home: &Path, door: Door<'_>, typed: &str) -> Result<Vec<Arc<Open>>> {
    if check_password(typed).is_err() {
        return Ok(Vec::new());
    }
    let folders = hidden(home, door)?;
    if folders.is_empty() {
        return Ok(Vec::new());
    }
    let word = Zeroizing::new(*blake3::keyed_hash(secret()?, typed.as_bytes()).as_bytes());
    let known = |body: &mut dyn FnMut(&mut Searched)| {
        let mut searched = held(&SEARCHED);
        searched
            .iter_mut()
            .filter(|known| known.home == home)
            .for_each(body);
    };
    let _one = held(&TRYING);
    let mut before = false;
    known(&mut |searched| before |= searched.wrong.contains(&*word));
    if before || !tries::search(home, typed, folders.len() as u64, now_unix())? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for folder in folders.iter() {
        if let Some(open) = folder.open(typed) {
            tries::found(home, typed, &folder.id)?;
            found.push(keep(home, open));
        }
    }
    if found.is_empty() {
        known(&mut |searched| {
            if searched.wrong.len() >= MOST_WRONG {
                searched.wrong.clear();
            }
            searched.wrong.insert(*word);
        });
    }
    Ok(found)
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

/// What a search says of [`look`].
pub(crate) fn found_json(found: &[Arc<Open>]) -> String {
    let row =
        |open: &Arc<Open>| serde_json::json!({ "id": id_text(open.id()), "title": open.title });
    serde_json::json!({ "found": found.iter().map(row).collect::<Vec<_>>() }).to_string()
}
