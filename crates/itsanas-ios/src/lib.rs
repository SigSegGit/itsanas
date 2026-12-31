//! The C boundary: everything Swift is allowed to ask the core.
//!
//! The iPhone's twin of `itsanas-android`, and shaped the same way for the same
//! reasons. The calls are whole operations that answer one JSON string; the
//! work behind them is `itsanas_cli::phone`, the very lines Android calls, so a
//! file listed, fetched or added on either phone takes the same path. What is
//! left here is converting C strings and wrapping the answer.
//!
//! **Every answer is an envelope.** `{"ok": "<answer>"}` or
//! `{"error": "<sentence>"}`, where the sentence is the one the command line
//! prints for the same fault. C has no exceptions, and a shell that has to
//! check a return code beside the string will one day forget; the envelope is
//! one string to decode, and the error is in it.
//!
//! **Every string returned is freed once, with [`itsanas_free`].**
//! `include/itsanas.h` says so beside each declaration, and the Swift wrapper
//! (`ios/ITSaNAS/Core.swift`) is the only caller and does it in one place.
//!
//! **One node, behind a lock**, as on Android: the store permits one writer.
//!
//! # Unsafe
//!
//! The entry points carry `#[unsafe(no_mangle)]`, as Android's do, and C
//! strings are read in `c.rs`, the one file `scripts/check-unsafe.py` lets
//! write an `unsafe` block in this crate, each with its `SAFETY:` argument.
#![allow(unsafe_code)]

mod c;
mod host;
mod keychain;

use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use itsanas_cli::phone::{
    bring_back, find, find_over, get_file, list_at, network_in, offload_done, offload_prove,
    offload_read, one_round, open_into, passphrase_rule, private_choose, private_look,
    private_search, put_beside, put_file, rename, roll_free, roll_import, roll_say, roll_state,
    roll_wanted, shared, status_of, sync_node, trash_delete, trash_list, trash_put,
    trash_restore_in, use_coordinator, versions_of,
};
use itsanas_cli::shell::{
    Answer, Backends, Failure, Features, Held, Mode, Network, SecretPrompt, Server, Stop,
};
use itsanas_node::Node;
use zeroize::Zeroizing;

/// The node this application has open, if any.
static NODE: Mutex<Option<Arc<Node>>> = Mutex::new(None);

/// Set by the UI tests (`ios/ITSaNASUITests`), and nothing else: see
/// [`itsanas_use_coordinator_for_tests`].
static TEST_NETWORK: Mutex<Option<Network>> = Mutex::new(None);

/// The coordinator this process's nodes belong to: the official one, unless
/// a UI test said otherwise.
fn network() -> Result<Network, Failure> {
    network_in(&TEST_NETWORK)
}

/// Run `body` and wrap what it answers. A panic must not cross into Swift,
/// where it is undefined behaviour: it is caught and told as a fault.
fn answer(body: impl FnOnce() -> Answer) -> *mut c_char {
    // `AssertUnwindSafe` for the reason `itsanas-android` gives: the only state
    // shared across the boundary is behind locks whose poisoning is detected.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    c::give(&envelope(outcome))
}

fn envelope(outcome: std::thread::Result<Answer>) -> String {
    match outcome {
        Ok(Ok(text)) => serde_json::json!({ "ok": text }).to_string(),
        Ok(Err(failure)) => serde_json::json!({ "error": failure.message() }).to_string(),
        Err(_) => serde_json::json!({
            "error": "the core panicked; see the device log for the message"
        })
        .to_string(),
    }
}

/// Do something with the open node, without holding its lock for the call.
fn with_node<T>(body: impl FnOnce(&Node) -> Result<T, Failure>) -> Result<T, Failure> {
    itsanas_cli::phone::with_node(&NODE, body)
}

fn home_of(home: *const c_char) -> Result<PathBuf, Failure> {
    c::text(home, "the home directory").map(PathBuf::from)
}

/// Give back a string an entry point returned. Null is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_free(answer: *mut c_char) {
    c::free(answer);
}

// ---------------------------------------------------------------- lifecycle

/// Whether a node already exists at `home`: create an account, or unlock one.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_exists(home: *const c_char) -> bool {
    home_of(home).is_ok_and(|home| Node::exists(&home))
}

/// The rule for a new passphrase: `{"min":6,"max":128}`.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_passphrase_rule() -> *mut c_char {
    answer(|| Ok(passphrase_rule()))
}

/// Debug builds and the UI tests only: every node this process creates,
/// restores or opens is pinned to this coordinator instead of the official
/// one. A release build refuses it.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_use_coordinator_for_tests(
    address: *const c_char,
    device: *const c_char,
) -> *mut c_char {
    let address = c::text(address, "the coordinator's address");
    let device = c::text(device, "the coordinator's device");
    answer(move || use_coordinator(&TEST_NETWORK, &address?, &device?, cfg!(debug_assertions)))
}

/// Unlock the node at `home`.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_open(home: *const c_char, passphrase: *const c_char) -> *mut c_char {
    OPENS.fetch_add(1, Ordering::SeqCst);
    let home = home_of(home);
    let passphrase = c::text(passphrase, "the passphrase").map(Zeroizing::new);
    answer(move || {
        open_and_remember(
            &NODE,
            &home?,
            &passphrase?,
            &network()?,
            itsanas_cli::phone::unix_now(),
        )
    })
}

/// Unlock, and remember a passphrase that did open the account: iOS ends the
/// app whenever it likes, and asking again each time would be the whole app.
fn open_and_remember(
    slot: &Mutex<Option<Arc<Node>>>,
    home: &Path,
    passphrase: &str,
    network: &Network,
    now: u64,
) -> Answer {
    let opened = open_into(slot, home, passphrase, network, now)?;
    // Best effort: an account that opened is not refused for this.
    let _ = keychain::set(passphrase);
    Ok(opened)
}

/// Open the account with the passphrase the Keychain holds:
/// `{"opened":false}` when it holds none.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_open_remembered(home: *const c_char) -> *mut c_char {
    OPENS.fetch_add(1, Ordering::SeqCst);
    let home = home_of(home);
    answer(move || open_remembered(&NODE, &home?, &network()?, itsanas_cli::phone::unix_now()))
}

fn open_remembered(
    slot: &Mutex<Option<Arc<Node>>>,
    home: &Path,
    network: &Network,
    now: u64,
) -> Answer {
    let Some(passphrase) = keychain::unlock() else {
        return Ok(serde_json::json!({ "opened": false }).to_string());
    };
    open_into(slot, home, &passphrase, network, now)?;
    // Best effort: an item kept by an older build was bound to the finger, and
    // no round could read it. Writing it again gives it today's protection.
    let _ = keychain::set(&passphrase);
    Ok(serde_json::json!({ "opened": true }).to_string())
}

/// Whether the unlock screen must have a finger before it opens the account.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_finger_needed() -> bool {
    keychain::guarded()
}

/// Whether the fingers enrolled now are those Touch ID was turned on with:
/// `state` is the system's `evaluatedPolicyDomainState`, in base64. Refused,
/// the passphrase still opens the account.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_finger_matches(state: *const c_char) -> bool {
    c::text(state, "the fingers' state").is_ok_and(|state| keychain::same_fingers(&state))
}

/// How many times the app asked to open the account: a close asked before
/// the last of them leaves what it opened alone.
static OPENS: AtomicU64 = AtomicU64::new(0);

/// Close the node and stop the page, releasing the store. The app calls it
/// off the main thread when it leaves the screen, where it waits for a round
/// to end: a person back on the screen meanwhile keeps the account open.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_close() -> *mut c_char {
    let asked = OPENS.load(Ordering::SeqCst);
    answer(move || {
        close_unless_reopened(&NODE, &OPENS, asked, itsanas_cli::account::ALONE_PATIENCE)
    })
}

/// Empty `slot`, unless the account was asked open again since `asked` (what
/// `opens` counted when the close was asked). Nobody hears a close that gives
/// up, so one that finds the node held waits `patience` again until it is not.
fn close_unless_reopened(
    slot: &Mutex<Option<Arc<Node>>>,
    opens: &AtomicU64,
    asked: u64,
    patience: Duration,
) -> Answer {
    while opens.load(Ordering::SeqCst) == asked {
        stop_page();
        // A round still running holds the node too: a node opened again at once
        // would find its store still held.
        match itsanas_cli::account::lock_alone(slot, patience, || {}) {
            Ok(mut guard) => {
                if opens.load(Ordering::SeqCst) == asked {
                    itsanas_cli::phone::let_go(&mut guard);
                }
                break;
            }
            Err(Failure::Usage(why)) if why == itsanas_cli::account::STILL_SYNCING => {}
            Err(why) => return Err(why),
        }
    }
    Ok("{}".to_owned())
}

// -------------------------------------------------------------------- files

/// One folder of the account: its folders and the files directly in it.
/// `""` is the top.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_list_at(folder: *const c_char) -> *mut c_char {
    let folder = c::text(folder, "the folder");
    answer(move || {
        let folder = folder?;
        with_node(|node| list_at(node, &folder))
    })
}

/// The files that every one of some words names ([`find`]): the account is
/// listed when `again` says so, not at each letter.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_find(asked: *const c_char, again: bool) -> *mut c_char {
    let asked = c::text(asked, "the words");
    answer(move || {
        let asked = asked?;
        with_node(|node| find(node, &asked, again))
    })
}

/// The hidden private folders a password typed in a search opens ([`private_look`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_private_look(typed: *const c_char) -> *mut c_char {
    let typed = c::text(typed, "the words");
    answer(move || {
        let typed = typed?;
        with_node(|node| private_look(node, &typed))
    })
}

/// What the search is for, files again when `files` ([`private_search`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_private_search(files: bool) -> *mut c_char {
    answer(move || with_node(|node| private_search(&node.home, files)))
}

/// Files for the page of the private folders to move in ([`private_choose`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_private_choose(paths: *const c_char) -> *mut c_char {
    let paths = c::text(paths, "the files");
    answer(move || private_choose(&paths?))
}

/// The search is over: what it kept in memory goes ([`find_over`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_find_over() {
    find_over();
}

/// What the person does with a folder or files shared between accounts, as
/// JSON ([`shared`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_shared(asked: *const c_char) -> *mut c_char {
    let asked = c::text(asked, "the share");
    answer(move || {
        let asked = asked?;
        with_node(|node| shared(node, &asked))
    })
}

/// Write one file of the account to `destination`, fetching it first if it is
/// not on this phone.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_get(path: *const c_char, destination: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    let destination = c::text(destination, "the destination");
    answer(move || {
        let (path, destination) = (path?, destination?);
        with_node(|node| get_file(node, &path, &destination))
    })
}

/// Let this phone's copy of a file go, once other machines have proved they
/// hold it ([`itsanas_cli::freeing::release_here`]): `{"freed","said"}`.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_release(path: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| itsanas_cli::freeing::release_here(node, &path))
    })
}

/// Have a file or a folder always on this phone, or, `on` 0, no longer
/// ([`itsanas_cli::always::set`]): what to tell the person.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_always(path: *const c_char, on: bool) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| itsanas_cli::always::set(node, &path, on))
    })
}

/// The files that came or changed last, the newest first
/// ([`itsanas_cli::phone::recent`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_recent() -> *mut c_char {
    answer(|| with_node(|node| itsanas_cli::phone::recent(node, itsanas_cli::phone::unix_now())))
}

/// Put the file at `source` into the account as `path`.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_put(path: *const c_char, source: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    let source = c::text(source, "the source file");
    answer(move || {
        let (path, source) = (path?, source?);
        with_node(|node| put_file(node, &path, &source))
    })
}

/// Put the file at `source`, which another application shared, at the top of
/// the account under a name no file has.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_put_beside(name: *const c_char, source: *const c_char) -> *mut c_char {
    let name = c::text(name, "the name");
    let source = c::text(source, "the source file");
    answer(move || {
        let (name, source) = (name?, source?);
        with_node(|node| put_beside(node, &name, &source))
    })
}

/// Make a folder, empty until a file is in it.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_new_folder(path: *const c_char) -> *mut c_char {
    let path = c::text(path, "the folder");
    answer(move || {
        let path = path?;
        with_node(|node| itsanas_cli::phone::new_folder(node, &path))
    })
}

/// Put a file of the account in this phone's trash for `days`.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_trash_put(path: *const c_char, days: u64) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| trash_put(node, &path, days))
    })
}

/// Delete a folder: every file below it, by this machine's rules.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_trash_put_folder(folder: *const c_char) -> *mut c_char {
    let folder = c::text(folder, "the folder");
    answer(move || {
        let folder = folder?;
        with_node(|node| itsanas_cli::phone::trash_put_folder(node, &folder))
    })
}

/// Move `paths`, a JSON list, into `folder`, all of them or none
/// ([`itsanas_cli::phone::move_into`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_move_into(paths: *const c_char, folder: *const c_char) -> *mut c_char {
    let paths = c::text(paths, "the paths");
    let folder = c::text(folder, "the folder");
    answer(move || {
        let (paths, folder) = (paths?, folder?);
        let paths: Vec<String> = serde_json::from_str(&paths)
            .map_err(|_| Failure::Usage("the paths are a JSON list of strings".to_owned()))?;
        with_node(|node| itsanas_cli::phone::move_into(node, &paths, &folder))
    })
}

/// What is in the trash. Deletes what is due first.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_trash_list() -> *mut c_char {
    answer(|| with_node(trash_list))
}

/// Take a file out of the trash, wherever it waits: the account's trash
/// brings it back on every machine. `_home` is kept for the app's call.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_trash_restore(_home: *const c_char, path: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| trash_restore_in(node, &path))
    })
}

/// Give a file a new name, or a folder a new place, on every machine.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_rename(from: *const c_char, to: *const c_char) -> *mut c_char {
    let from = c::text(from, "the old name");
    let to = c::text(to, "the new name");
    answer(move || {
        let (from, to) = (from?, to?);
        with_node(|node| rename(node, &from, &to))
    })
}

/// Every version of a file the account knows, newest first.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_versions(path: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| versions_of(node, &path))
    })
}

/// Make the version of a file named `id` (its `id` in the versions list) the
/// file again, everywhere.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_bring_back(path: *const c_char, id: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    let id = c::text(id, "the version");
    answer(move || {
        let (path, id) = (path?, id?);
        with_node(|node| bring_back(node, &path, &id))
    })
}

/// Delete a file from every machine now.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_trash_delete(path: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    answer(move || {
        let path = path?;
        with_node(|node| trash_delete(node, &path))
    })
}

/// One round with the account's machines. `metadata_only` is the metered
/// case: the listing arrives, the contents do not.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_sync(metadata_only: bool) -> *mut c_char {
    answer(move || {
        one_round(|| {
            with_node(|node| sync_node(node, metadata_only, itsanas_cli::phone::unix_now()))
        })
    })
}

/// What this node is and what it holds.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_status() -> *mut c_char {
    answer(|| with_node(status_of))
}

/// What iOS grants while the app is off the screen: one round with the account's
/// machines. `{"ran":false}` when nothing can open the account without a person.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_background_pass(home: *const c_char, metadata_only: bool) -> *mut c_char {
    let home = home_of(home);
    answer(move || {
        background_pass(
            &NODE,
            &home?,
            &network()?,
            itsanas_cli::phone::unix_now(),
            metadata_only,
        )
    })
}

/// Open the account if it is closed and do what Android's worker does: the
/// trash, then a round. The node stays open: only the app knows whether a
/// person came back meanwhile, and closing it then would pull it from under them.
fn background_pass(
    slot: &Mutex<Option<Arc<Node>>>,
    home: &Path,
    network: &Network,
    now: u64,
    metadata_only: bool,
) -> Answer {
    let poisoned = |_| Failure::Usage("the node lock was poisoned by a panic".to_owned());
    let closed = slot.lock().map_err(poisoned)?.is_none();
    if closed {
        // Not `for_the_engine`: the finger locks the screen, and nobody sees
        // a screen here. Only a phone not unlocked since it started gives nothing.
        let Some(passphrase) = keychain::unlock() else {
            return Ok(serde_json::json!({ "ran": false }).to_string());
        };
        open_into(slot, home, &passphrase, network, now)?;
    }
    let Some(node) = slot.lock().map_err(poisoned)?.clone() else {
        return Ok(serde_json::json!({ "ran": false }).to_string());
    };
    // What the trash has held long enough leaves with the app closed too.
    let _ = trash_list(&node);
    let round = one_round(|| sync_node(&node, metadata_only, now))?;
    Ok(serde_json::json!({ "ran": true, "round": round }).to_string())
}

// ------------------------------------------------------------ the library

/// Which photos of the library, listed as [`roll_wanted`] says, the app should
/// copy next.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_roll_wanted(listing: *const c_char) -> *mut c_char {
    let listing = c::text(listing, "the library");
    answer(move || {
        let listing = listing?;
        with_node(|node| roll_wanted(node, &listing))
    })
}

/// Put what the app copied out of the library into the account ([`roll_import`]).
/// Between two rounds: a round has the folder's records open too.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_roll_import(batch: *const c_char) -> *mut c_char {
    let batch = c::text(batch, "the photos");
    answer(move || {
        let batch = batch?;
        one_round(|| with_node(|node| roll_import(node, &batch)))
    })
}

/// What the settings page is to say of the library ([`roll_say`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_roll_say(said: *const c_char) -> *mut c_char {
    let said = c::text(said, "what to say");
    answer(move || {
        let said = said?;
        with_node(|node| roll_say(node, &said))
    })
}

/// Whether the library is sent, and how far it is ([`roll_state`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_roll_state() -> *mut c_char {
    answer(|| with_node(|node| Ok(roll_state(node))))
}

/// The photos taken before `before` that could leave the library ([`roll_free`]).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_roll_free(before: u64, listing: *const c_char) -> *mut c_char {
    let listing = c::text(listing, "the library");
    answer(move || {
        let listing = listing?;
        with_node(|node| roll_free(node, before, &listing))
    })
}

/// Read an original again, from the copy at `source`, for the next
/// [`itsanas_offload_prove`].
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_offload_read(path: *const c_char, source: *const c_char) -> *mut c_char {
    let path = c::text(path, "the path");
    let source = c::text(source, "the source");
    answer(move || {
        let (path, source) = (path?, source?);
        let original = std::fs::File::open(&source)
            .map_err(|error| Failure::Usage(format!("the photo could not be read: {error}")))?;
        with_node(|node| offload_read(node, &path, original))
    })
}

/// What the other machines prove, now, of the originals read.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_offload_prove() -> *mut c_char {
    answer(|| with_node(offload_prove))
}

/// The app erased these photos of the account, a JSON list of paths, from the
/// library.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_offload_done(paths: *const c_char) -> *mut c_char {
    let paths = c::text(paths, "the paths");
    answer(move || {
        let paths: Vec<String> = serde_json::from_str(&paths?)
            .map_err(|error| Failure::Usage(format!("not a list of paths: {error}")))?;
        with_node(|node| offload_done(node, &paths))
    })
}

// -------------------------------------------------------------------- page

/// Nobody touched the page for this long: it stops, as Android's does.
const PAGE_IDLE: Duration = Duration::from_secs(30 * 60);

/// How to stop the page that is being served, if one is.
static PAGE: Mutex<Option<Stop>> = Mutex::new(None);

/// Which page is current (see `itsanas-android`): a page stopped or replaced
/// ends without a word, and its engine stops waiting for answers.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Serve the setup engine's page on 127.0.0.1 and answer its address, the key
/// in the fragment. `mode` is `setup` or `settings`. The page's secrets are
/// asked through the mailbox (`itsanas_next_request`).
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_page_start(
    home: *const c_char,
    mode: *const c_char,
    biometric: bool,
) -> *mut c_char {
    let home = home_of(home);
    let mode = c::text(mode, "the mode");
    answer(move || start_page(&home?, &mode?, biometric))
}

fn start_page(home: &Path, mode: &str, biometric: bool) -> Answer {
    let mode = match mode {
        "setup" => Mode::Setup,
        "settings" => Mode::Settings,
        other => return Err(Failure::Usage(format!("no page is called {other}"))),
    };
    stop_page();
    host::forget_old_news();
    let network = network()?;
    let mine = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let backends = Backends::of_a_phone(
        Box::new(move || {
            let prompt: Box<dyn SecretPrompt> = Box::new(host::PhonePrompt::of_page(mine));
            Ok(prompt)
        }),
        Box::new(|| Box::new(host::PhoneService)),
        Arc::new(host::PhoneHost),
        Arc::new(Held(&NODE)),
        (network.address, network.device),
    )
    .with_features(Features {
        biometric,
        ..Features::IPHONE
    });
    let server = Server::bind(home, None, mode, home, backends)?;
    let url = server.url();
    *PAGE
        .lock()
        .map_err(|_| Failure::Usage("the page lock was poisoned by a panic".to_owned()))? =
        Some(server.stopper());
    std::thread::Builder::new()
        .name("page".to_owned())
        .spawn(move || {
            let done = server.serve(PAGE_IDLE);
            if GENERATION.load(Ordering::SeqCst) == mine {
                host::tell("event", &["closed", if done { "done" } else { "left" }]);
            }
        })
        .map_err(|error| Failure::Usage(format!("the page could not start: {error}")))?;
    Ok(url)
}

fn stop_page() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let stop = PAGE.lock().ok().and_then(|mut page| page.take());
    if let Some(stop) = stop {
        stop.stop();
    }
}

/// The app was opened with `link`: whether it can be an invitation, which the
/// next page then shows.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_invited(link: *const c_char) -> bool {
    c::text(link, "the link").is_ok_and(|link| host::invited(&link))
}

/// The person left the page: the engine stops and the port closes.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_page_stop() -> *mut c_char {
    answer(|| {
        stop_page();
        Ok("{}".to_owned())
    })
}

/// The next question or piece of news from the page, as
/// `{"id":..,"kind":..,"args":[..],"reply":..}`, or `{}` when there is none.
/// The app polls this while the page is on screen.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_next_request() -> *mut c_char {
    answer(|| Ok(host::next_request()))
}

/// Answer question `id`. `text` null means the person went Back. Answers
/// `{"taken":false}` for a question nobody is waiting on any more.
#[unsafe(no_mangle)]
pub extern "C" fn itsanas_reply(id: u64, text: *const c_char) -> *mut c_char {
    let said = (!text.is_null()).then(|| c::text(text, "the answer"));
    answer(move || {
        let said = said.transpose()?.map(Zeroizing::new);
        Ok(serde_json::json!({ "taken": host::reply(id, said) }).to_string())
    })
}

#[cfg(test)]
mod tests;
