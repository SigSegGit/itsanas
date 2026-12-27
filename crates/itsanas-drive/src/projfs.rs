//! The Windows Projected File System, bound directly.
//!
//! # Why this is written here rather than taken from crates.io
//!
//! It was taken from crates.io. `projfs 0.1.2` is MIT, three hundred lines, and
//! it worked: the account appeared in Explorer and a file opened. Then
//! `cargo deny` failed the build on **RUSTSEC-2022-0040** — `projfs` depends on
//! `chashmap`, which depends on `owning_ref 0.3.3`, which is unsound in four
//! documented ways, has no patched version, and whose maintainer is
//! unresponsive. It was there for one type alias: a concurrent map holding one
//! directory cursor per enumeration.
//!
//! So the choice was between shipping a known use-after-free in a program whose
//! entire posture is `unsafe_code = "forbid"`, dropping a feature that works, or
//! writing the two hundred lines that call five documented Win32 functions. The
//! third is the only one that keeps both the feature and the claim.
//!
//! `projfs-sys` is kept — it is the generated header, MIT, with no dependencies
//! of its own and nothing to be unsound about.
//!
//! # Three faults in the original that are fixed here
//!
//! Not a criticism of a useful crate; the point is that owning this code means
//! owning these, and they are the reason a wrapper is not a formality.
//!
//! 1. **A panic could unwind into Windows.** No callback caught one, and
//!    `CallbackDataFlags::from_bits(data.Flags).unwrap()` panics the moment
//!    Windows sets a flag bit the crate does not know about. Unwinding across
//!    an `extern "C"` boundary is undefined behaviour. Every callback here runs
//!    inside `catch_unwind` and answers with an error code, the same discipline
//!    `itsanas-android` uses at the JVM boundary.
//! 2. **The instance was freed before virtualization stopped.** `Drop` ran
//!    `Box::from_raw(self.this)` and *then* `PrjStopVirtualizing`, so a callback
//!    arriving in that window read freed memory. Here the order is reversed,
//!    which is the only order that is correct.
//! 3. **Unknown flags were fatal rather than ignored.** A flag this code does
//!    not understand means "there is a feature here we do not use", not "stop".
//!
//! # Writing
//!
//! `NotificationCallback` hands each report to [`Source::changed`] and returns:
//! it runs on a thread Windows is waiting on. What a report means for the
//! account is `crate::writes`, which needs no driver to test.

#![cfg(windows)]
// The one place in this crate where unsafe is allowed, and every use of it is
// a call into a documented Win32 function or a dereference of a pointer that
// function just handed us. `scripts/check-unsafe.py` names this crate.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr;
use std::sync::Mutex;

use projfs_sys as sys;

use crate::names::shown;
use crate::served::{Forgotten, Left};
use crate::writes::{Event, change_of};

/// One entry as Windows wants to hear about it.
///
/// Deliberately smaller than `PRJ_FILE_BASIC_INFO`: the fields left out are the
/// ones an account has no honest answer for. A creation time invented from the
/// clock is worse than a zero, because a zero is visibly absent and an invented
/// timestamp is believed.
#[derive(Debug, Clone)]
pub struct Info {
    /// The name within its directory, not a path.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Last write, in Windows FILETIME units. Zero when unknown.
    pub written: i64,
}

/// What the folder shows, asked one question at a time.
///
/// `Sync` because Windows calls these from its own threads and may have several
/// enumerations open at once.
pub trait Source: Sync {
    /// Everything directly inside `directory`, which is `""` for the root and
    /// otherwise a backslash-separated path relative to it.
    ///
    /// # Errors
    ///
    /// Whatever the account could not answer. It reaches Windows as an error
    /// code and Explorer shows an empty or unopenable folder, so `NotFound`
    /// for a directory that is not there is worth more than a generic failure.
    fn list(&self, directory: &str) -> io::Result<Vec<Info>>;

    /// One entry.
    ///
    /// # Errors
    ///
    /// `NotFound` when the account has no such path. Windows asks this before
    /// showing anything, so any other error hides the file rather than
    /// reporting it.
    fn stat(&self, path: &str) -> io::Result<Info>;

    /// Fill `into` with the bytes of `path` starting at `offset`, and say how
    /// many were written.
    ///
    /// **The count is the whole point of this signature.** It used to return
    /// `io::Result<()>`, which made a short fill indistinguishable from a full
    /// one -- and the caller then handed the entire buffer to Windows anyway.
    /// The buffer was uninitialised heap, so the difference reached the user's
    /// file. See the `Aligned` type in this module for the whole account.
    ///
    /// # Errors
    ///
    /// If the bytes cannot be produced -- not held here and no peer has them,
    /// or the fetch failed. The read fails in the application that asked, which
    /// is the honest outcome: a short read would be silent corruption.
    fn read(&self, path: &str, offset: u64, into: &mut [u8]) -> io::Result<usize>;

    /// Something other than this process changed the folder. Called on a thread
    /// Windows is waiting on, so this must queue the change and return.
    fn changed(&self, _change: crate::writes::Change) {}
}

/// What is reported: files made, saved, renamed and deleted, and not every open.
const NOTIFY: sys::PRJ_NOTIFY_TYPES = sys::PRJ_NOTIFY_TYPES_PRJ_NOTIFY_NEW_FILE_CREATED
    | sys::PRJ_NOTIFY_TYPES_PRJ_NOTIFY_FILE_RENAMED
    | sys::PRJ_NOTIFY_TYPES_PRJ_NOTIFY_FILE_HANDLE_CLOSED_FILE_MODIFIED
    | sys::PRJ_NOTIFY_TYPES_PRJ_NOTIFY_FILE_HANDLE_CLOSED_FILE_DELETED;

/// Where one open enumeration has got to.
///
/// `Peekable`, and that is load-bearing: a directory listing is handed to
/// Windows a buffer at a time, and the entry that does not fit must stay
/// unconsumed for the next call. Taking it and putting it back would drop one
/// file per buffer, invisibly, and only on directories large enough that
/// nobody counts.
type Cursor = std::iter::Peekable<std::vec::IntoIter<Info>>;

/// A running projection. Dropping it stops the folder.
pub struct Mount<S: Source> {
    context: sys::PRJ_NAMESPACE_VIRTUALIZATION_CONTEXT,
    state: *mut State<S>,
    // Windows holds a pointer to this for the lifetime of the mount, so it must
    // not move. Keeping it boxed beside the context rather than inline is what
    // makes that true.
    _callbacks: Box<sys::PRJ_CALLBACKS>,
}

// There is deliberately no `unsafe impl Send` here, and the first version had
// one. It was written as `impl<S: Source> Send`, with no `S: Send` bound --
// which would have let a `Mount` carry a thread-bound `Source` across a thread
// boundary, and dropping it there would free that `Source` on the wrong
// thread. Nothing needs it: the mount is created and dropped on the thread that
// asked for it, and the callbacks come from Windows's own threads through the
// raw pointer rather than through this value. It was caught by the gate that
// asks for a reason next to every unsafe claim -- on its first run, which is
// the argument for that gate in one line.

struct State<S: Source> {
    source: S,
    /// One cursor per open enumeration.
    ///
    /// A plain `Mutex<HashMap<..>>`, and the lock is held across the call that
    /// produces a listing. That is a real serialisation and it is the right
    /// trade here: a listing is an in-memory lookup over an already-fetched
    /// catalogue, and the alternative — taking the cursor out, unlocking,
    /// filling, and putting it back — is a dance with a window in it, written
    /// in a callback that must never panic.
    cursors: Mutex<HashMap<[u8; 16], Option<Cursor>>>,
}

/// What went wrong starting the projection.
#[derive(Debug)]
pub enum Error {
    /// The directory could not be resolved to an absolute path.
    Root(io::Error),
    /// `PrjMarkDirectoryAsPlaceholder` refused, with its HRESULT.
    Mark(i32),
    /// `PrjStartVirtualizing` refused, with its HRESULT.
    Start(i32),
    /// The system has no entropy to make an instance id from.
    Entropy,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Root(why) => write!(f, "the folder could not be opened: {why}"),
            // 0x80070002 is ERROR_FILE_NOT_FOUND wrapped as an HRESULT, and
            // 0x800700C1 is what a machine without the ProjFS feature answers.
            // Printing the number is not enough on its own, but it is what the
            // documentation is indexed by.
            Self::Mark(hr) => write!(f, "Windows would not mark the folder (0x{hr:08X})"),
            Self::Start(hr) => write!(f, "Windows would not start the projection (0x{hr:08X})"),
            Self::Entropy => write!(f, "no entropy for the instance id"),
        }
    }
}

impl std::error::Error for Error {}

/// What Windows answers of a folder marked before.
const REPARSE_POINT_ENCOUNTERED: u32 = 4395;

/// Show `source` at `at`, until the returned mount is dropped.
///
/// # Errors
///
/// If the directory cannot be resolved, or Windows refuses to mark it or to
/// start virtualizing — most often because the Projected File System feature is
/// not enabled on this machine.
pub fn mount<S: Source + 'static>(at: &Path, source: S) -> Result<Mount<S>, Error> {
    let root = at.canonicalize().map_err(Error::Root)?;
    let root = wide(root.as_os_str());

    let mut id = [0_u8; 16];
    getrandom::fill(&mut id).map_err(|_| Error::Entropy)?;
    let guid = guid_from(id);

    let state = Box::into_raw(Box::new(State {
        source,
        cursors: Mutex::new(HashMap::new()),
    }));

    let callbacks = Box::new(sys::PRJ_CALLBACKS {
        StartDirectoryEnumerationCallback: Some(Bind::<S>::start_enum),
        EndDirectoryEnumerationCallback: Some(Bind::<S>::end_enum),
        GetDirectoryEnumerationCallback: Some(Bind::<S>::get_enum),
        GetPlaceholderInfoCallback: Some(Bind::<S>::placeholder),
        GetFileDataCallback: Some(Bind::<S>::file_data),
        QueryFileNameCallback: None,
        NotificationCallback: Some(Bind::<S>::notified),
        CancelCommandCallback: None,
    });

    // SAFETY: `root` is a NUL-terminated wide string that outlives the call,
    // and `guid` is a GUID by construction. The two null pointers are the
    // documented "no target, no version info" arguments.
    let marked = unsafe {
        sys::PrjMarkDirectoryAsPlaceholder(root.as_ptr(), ptr::null(), ptr::null(), &raw const guid)
    };
    // Marked already: the folder this program showed before it stopped.
    if marked != 0 && marked != from_win32(REPARSE_POINT_ENCOUNTERED) {
        // Nothing has been handed to Windows yet, so the state is ours to free.
        // SAFETY: `state` came from `Box::into_raw` above and has not escaped.
        drop(unsafe { Box::from_raw(state) });
        return Err(Error::Mark(marked));
    }

    // The empty string is the whole folder. Read during the call only.
    let everywhere = [0_u16];
    let mut mappings = [sys::PRJ_NOTIFICATION_MAPPING {
        NotificationBitMask: NOTIFY,
        NotificationRoot: everywhere.as_ptr(),
    }];
    let options = sys::PRJ_STARTVIRTUALIZING_OPTIONS {
        Flags: 0,
        PoolThreadCount: 0,
        ConcurrentThreadCount: 0,
        NotificationMappings: mappings.as_mut_ptr(),
        NotificationMappingsCount: 1,
    };

    let mut context: sys::PRJ_NAMESPACE_VIRTUALIZATION_CONTEXT = ptr::null_mut();
    // SAFETY: `root`, `callbacks`, `options` and what it points at outlive the
    // call; `state` outlives the mount, which is what `Drop` below guarantees.
    let started = unsafe {
        sys::PrjStartVirtualizing(
            root.as_ptr(),
            &raw const *callbacks,
            state.cast::<c_void>(),
            &raw const options,
            &raw mut context,
        )
    };
    if started != 0 {
        // SAFETY: virtualization did not start, so no callback can be running
        // and nothing else holds this pointer.
        drop(unsafe { Box::from_raw(state) });
        return Err(Error::Start(started));
    }

    Ok(Mount {
        context,
        state,
        _callbacks: callbacks,
    })
}

/// `PRJ_UPDATE_TYPES`, and the call `projfs-sys` leaves out.
const DIRTY_METADATA: u32 = 0x1;
const DIRTY_DATA: u32 = 0x2;
const TOMBSTONE: u32 = 0x4;
const READ_ONLY: u32 = 0x20;

/// `PRJ_FILE_STATE`, two of its bits: a file with its own content, no longer the
/// one it was given, and one deleted here, which Windows hides.
const STATE_FULL: u32 = 0x8;
const STATE_TOMBSTONE: u32 = 0x10;

#[link(name = "ProjectedFSLib")]
unsafe extern "C" {
    fn PrjDeleteFile(
        context: sys::PRJ_NAMESPACE_VIRTUALIZATION_CONTEXT,
        path: sys::PCWSTR,
        flags: u32,
        cause: *mut u32,
    ) -> sys::HRESULT;

    fn PrjGetOnDiskFileState(path: sys::PCWSTR, state: *mut u32) -> sys::HRESULT;
}

/// What the disk itself has of the file at `path` under `root`; nothing where it
/// has none. Asked before [`mount`]: while it runs, asking is opening, and a
/// file never opened gets a place on the disk.
fn state_of(root: &Path, path: &str) -> u32 {
    let name = wide(root.join(path.replace('/', "\\")).as_os_str());
    let mut state = 0;
    // SAFETY: `name` is NUL-terminated and outlives the call with `state`.
    let hr = unsafe { PrjGetOnDiskFileState(name.as_ptr(), &raw mut state) };
    if hr == 0 { state } else { 0 }
}

/// The files the disk has under `root` before it is shown again, and what could
/// not be looked into.
#[must_use]
pub fn left_in(root: &Path) -> (Vec<Left>, Vec<(String, io::Error)>) {
    let (files, unread) = crate::writes::files_to_keep(root, "");
    let left = files.into_iter().map(|path| Left {
        written: state_of(root, &path) & STATE_FULL != 0,
        path,
    });
    (left.collect(), unread)
}

/// Those of `paths` that were deleted under `root`, which Windows hides.
#[must_use]
pub fn hidden_in(root: &Path, paths: &[String]) -> Vec<String> {
    let hidden = |path: &&String| state_of(root, path) & STATE_TOMBSTONE != 0;
    paths.iter().filter(hidden).cloned().collect()
}

impl<S: Source> Mount<S> {
    /// Have Windows drop what it keeps at `path`, a name of the account, so
    /// that it asks for it again. Not a file somebody wrote into unless
    /// `edited`: then what they wrote is dropped with it.
    ///
    /// # Errors
    ///
    /// If Windows refuses, as while a program has the file open.
    pub fn forget(&self, path: &str, edited: bool) -> io::Result<Forgotten> {
        let name = wide(std::ffi::OsStr::new(&path.replace('/', "\\")));
        let data = if edited { DIRTY_DATA } else { 0 };
        let flags = DIRTY_METADATA | TOMBSTONE | READ_ONLY | data;
        let mut cause = 0;
        // SAFETY: `context` is the running mount's, `name` is NUL-terminated,
        // and both outlive the call with `cause`.
        let hr = unsafe { PrjDeleteFile(self.context, name.as_ptr(), flags, &raw mut cause) };
        let absent = [2, 3].map(from_win32);
        if hr == 0 || absent.contains(&hr) {
            Ok(Forgotten::Yes)
        } else if cause & DIRTY_DATA != 0 {
            Ok(Forgotten::Edited)
        } else {
            Err(io::Error::from_raw_os_error(hr))
        }
    }
}

impl<S: Source> Drop for Mount<S> {
    fn drop(&mut self) {
        // **Stop first, free second.** The crate this replaces did the
        // opposite, so a callback arriving between the two read freed memory.
        // `PrjStopVirtualizing` is documented to return only once every
        // callback has finished, which is what makes the next line safe.
        if !self.context.is_null() {
            // SAFETY: `context` came from a successful `PrjStartVirtualizing`
            // and is stopped exactly once.
            unsafe { sys::PrjStopVirtualizing(self.context) };
        }
        // SAFETY: no callback can be running now, and this pointer came from
        // `Box::into_raw` in `mount`.
        drop(unsafe { Box::from_raw(self.state) });
    }
}

/// The callbacks, one set per `S`.
///
/// A struct rather than free functions because each needs to know which
/// `Source` it is calling, and `extern "C"` function pointers carry no context
/// beyond what Windows hands back.
struct Bind<S: Source>(std::marker::PhantomData<S>);

impl<S: Source> Bind<S> {
    /// The state Windows was given, and the path the callback is about.
    ///
    /// # Safety
    ///
    /// `data` must be the pointer Windows passed to a callback of this
    /// instance, so `InstanceContext` is the `State<S>` from `mount`.
    unsafe fn unpack<'a>(data: *const sys::PRJ_CALLBACK_DATA) -> Option<(&'a State<S>, String)> {
        // SAFETY: the caller's contract. `as_ref` answers `None` rather than
        // trusting a null, which is what a defensive read of a C pointer looks
        // like even when the documentation says it cannot be null.
        let data = unsafe { data.as_ref() }?;
        // SAFETY: same.
        let state = unsafe { data.InstanceContext.cast::<State<S>>().as_ref() }?;
        // SAFETY: `FilePathName` is a NUL-terminated wide string owned by
        // Windows for the duration of the callback.
        let path = unsafe { from_wide(data.FilePathName) };
        Some((state, path))
    }

    unsafe extern "C" fn notified(
        data: *const sys::PRJ_CALLBACK_DATA,
        is_directory: sys::BOOLEAN,
        notification: sys::PRJ_NOTIFICATION,
        destination: sys::PCWSTR,
        _parameters: *mut sys::PRJ_NOTIFICATION_PARAMETERS,
    ) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, path) = unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: same.
            let data = unsafe { data.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;
            // This process reading a file through the folder, or writing into
            // it, is not a person saving one: answering it would loop.
            if data.TriggeringProcessId == std::process::id() {
                return Ok(());
            }
            let event = match notification {
                sys::PRJ_NOTIFICATION_PRJ_NOTIFICATION_NEW_FILE_CREATED => Event::Created,
                sys::PRJ_NOTIFICATION_PRJ_NOTIFICATION_FILE_HANDLE_CLOSED_FILE_MODIFIED => {
                    Event::Modified
                }
                sys::PRJ_NOTIFICATION_PRJ_NOTIFICATION_FILE_HANDLE_CLOSED_FILE_DELETED => {
                    Event::Deleted
                }
                sys::PRJ_NOTIFICATION_PRJ_NOTIFICATION_FILE_RENAMED => Event::Renamed,
                // Flags this code does not understand are not faults (see above).
                _ => return Ok(()),
            };
            // SAFETY: a NUL-terminated wide string owned by Windows for the
            // duration of the callback, or null, which `from_wide` answers.
            let destination = unsafe { from_wide(destination) };
            if let Some(change) = change_of(event, &path, &destination, is_directory != 0) {
                state.source.changed(change);
            }
            Ok(())
        })
    }

    unsafe extern "C" fn start_enum(
        data: *const sys::PRJ_CALLBACK_DATA,
        id: *const sys::GUID,
    ) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, _) = unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: Windows passes a valid enumeration id.
            let id = unsafe { id.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;
            lock(&state.cursors).insert(guid_bytes(id), None);
            Ok(())
        })
    }

    unsafe extern "C" fn end_enum(
        data: *const sys::PRJ_CALLBACK_DATA,
        id: *const sys::GUID,
    ) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, _) = unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: Windows passes a valid enumeration id.
            let id = unsafe { id.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;
            lock(&state.cursors).remove(&guid_bytes(id));
            Ok(())
        })
    }

    unsafe extern "C" fn get_enum(
        data: *const sys::PRJ_CALLBACK_DATA,
        id: *const sys::GUID,
        pattern: sys::PCWSTR,
        handle: sys::PRJ_DIR_ENTRY_BUFFER_HANDLE,
    ) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, directory) =
                unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: the caller's contract; needed for the restart flag.
            let flags = unsafe { data.as_ref() }.map_or(0, |data| data.Flags);
            // Testing the bit rather than parsing the word. A flag this code
            // does not know is a feature it does not use, not a reason to fail.
            let restart =
                flags & sys::PRJ_CALLBACK_DATA_FLAGS_PRJ_CB_DATA_FLAG_ENUM_RESTART_SCAN != 0;
            // SAFETY: Windows passes a valid enumeration id.
            let id = unsafe { id.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;
            let key = guid_bytes(id);

            let mut cursors = lock(&state.cursors);
            let cursor = cursors.get_mut(&key).ok_or(io::ErrorKind::InvalidData)?;
            if cursor.is_none() || restart {
                let asked = |name: &str| {
                    let name = wide(std::ffi::OsStr::new(name));
                    // SAFETY: `name` is NUL-terminated and outlives the call, and
                    // `pattern` is Windows's own for this callback, or null.
                    pattern.is_null()
                        || unsafe { sys::PrjFileNameMatch(name.as_ptr(), pattern) } != 0
                };
                let list = shown(state.source.list(&directory)?, |one| &one.name, asked);
                *cursor = Some(list.into_iter().peekable());
            }
            let Some(cursor) = cursor.as_mut() else {
                return Ok(());
            };

            // Stop at the first entry Windows will not take: the buffer is
            // full, and the next call continues from here. `peek` before
            // `next` is what makes that true, and getting it wrong drops one
            // file per buffer -- invisibly, and only on large directories.
            while let Some(entry) = cursor.peek() {
                let name = wide(std::ffi::OsStr::new(&entry.name));
                let mut basic = basic_info(entry);
                // SAFETY: `name` is NUL-terminated and lives to the end of the
                // iteration; `basic` is a fully initialised struct; `handle` is
                // the buffer Windows passed to this callback.
                let hr =
                    unsafe { sys::PrjFillDirEntryBuffer(name.as_ptr(), &raw mut basic, handle) };
                if hr != 0 {
                    break;
                }
                cursor.next();
            }
            Ok(())
        })
    }

    unsafe extern "C" fn placeholder(data: *const sys::PRJ_CALLBACK_DATA) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, path) = unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: the caller's contract.
            let data = unsafe { data.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;
            let entry = state.source.stat(&path)?;
            // Under the account's own name, whatever the case it was asked in: a
            // file saved goes back under the name it has here.
            let folder = path.rsplit_once('\\').map_or("", |(folder, _)| folder);
            let name = Path::new(folder).join(&entry.name);
            let name = wide(name.as_os_str());

            // SAFETY: `PRJ_PLACEHOLDER_INFO` is a plain-old-data struct of
            // integers, arrays and a union of integers, for which an all-zero
            // value is what the API documents as "nothing but the basic info".
            let mut info: sys::PRJ_PLACEHOLDER_INFO = unsafe { std::mem::zeroed() };
            info.FileBasicInfo = basic_info(&entry);
            let size = u32::try_from(size_of_val(&info)).unwrap_or(u32::MAX);

            // SAFETY: the context is Windows's own, valid for this callback;
            // `name` is NUL-terminated and outlives the call; `info` is
            // initialised above and `size` is its real size.
            let hr = unsafe {
                sys::PrjWritePlaceholderInfo(
                    data.NamespaceVirtualizationContext,
                    name.as_ptr(),
                    &raw const info,
                    size,
                )
            };
            if hr == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(hr).into())
            }
        })
    }

    unsafe extern "C" fn file_data(
        data: *const sys::PRJ_CALLBACK_DATA,
        offset: sys::UINT64,
        length: sys::UINT32,
    ) -> sys::HRESULT {
        guard(|| {
            // SAFETY: called by Windows with this instance's data.
            let (state, path) = unsafe { Self::unpack(data) }.ok_or(io::ErrorKind::InvalidData)?;
            // SAFETY: the caller's contract.
            let data = unsafe { data.as_ref() }.ok_or(io::ErrorKind::InvalidData)?;

            let wanted = usize::try_from(length).unwrap_or(usize::MAX);
            let mut buffer = Aligned::new(data.NamespaceVirtualizationContext, wanted)
                .ok_or(io::ErrorKind::OutOfMemory)?;
            fill(&state.source, &path, offset, buffer.as_mut())?;

            // SAFETY: `buffer` is a ProjFS-aligned allocation of `length` bytes
            // from this context, filled above, and still alive here.
            let hr = unsafe {
                sys::PrjWriteFileData(
                    data.NamespaceVirtualizationContext,
                    &raw const data.DataStreamId,
                    buffer.raw,
                    offset,
                    length,
                )
            };
            if hr == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(hr).into())
            }
        })
    }
}

/// A buffer allocated the way `PrjWriteFileData` requires, and **zeroed**.
///
/// # The zeroing is not belt-and-braces, it is the fix for a real defect
///
/// The first version of this file allocated the buffer, handed it to
/// `Source::read` as `&mut [u8]`, and passed the whole thing to
/// `PrjWriteFileData`. Two things were wrong with that, and the comment sitting
/// on it argued the second one away:
///
/// 1. **`&mut [u8]` over uninitialised memory is undefined behaviour**, on its
///    own, on every read, whether or not anybody looks at the bytes. `u8` has
///    no invalid bit pattern but *uninitialised* is not a value, which is the
///    entire reason `MaybeUninit` exists.
/// 2. **The unwritten tail reached the user's file.** `Source::read` returned
///    `io::Result<()>`, so a short fill was invisible, and `PrjWriteFileData`
///    was given `length` bytes regardless. The tail was whatever the allocator
///    handed back -- most likely the plaintext of a file hydrated a moment
///    earlier through the same allocation.
///
/// It is reachable in the ordinary case this program exists for, not a corner:
/// the placeholder's size is written once from the catalogue, while the sync loop
/// in the same process keeps adopting newer versions from peers, and
/// [`Mount::forget`] comes only after. A file that shrinks on another machine
/// leaves Windows asking for the old length. The manual test that "proved" the
/// binding used a 716,800-byte file -- 700 KiB exactly -- which is precisely the
/// shape where the tail is fully written and the fault cannot appear.
///
/// So: zeroed at birth, which makes the reference sound and bounds the worst
/// case to zeros rather than to process memory; and [`fill`] refuses a short
/// read outright, so the worst case is an error the user sees rather than a
/// file that quietly grew a tail.
struct Aligned {
    raw: *mut c_void,
    len: usize,
}

impl Aligned {
    fn new(context: sys::PRJ_NAMESPACE_VIRTUALIZATION_CONTEXT, len: usize) -> Option<Self> {
        // SAFETY: `context` is the one Windows passed to the callback, and
        // `len` is the length it asked for.
        let raw = unsafe { sys::PrjAllocateAlignedBuffer(context, len as sys::size_t) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` is a live allocation of exactly `len` bytes, just
        // returned by the allocator and not yet aliased by anything. Writing
        // zeros over all of it is what makes every later `&mut [u8]` over it a
        // reference to initialised memory.
        unsafe { std::ptr::write_bytes(raw.cast::<u8>(), 0, len) };
        Some(Self { raw, len })
    }
}

impl AsMut<[u8]> for Aligned {
    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: `raw` is a live allocation of `len` bytes owned by this
        // value and zeroed by `new`, so every byte is initialised; `&mut self`
        // means nothing else is looking at it.
        unsafe { std::slice::from_raw_parts_mut(self.raw.cast::<u8>(), self.len) }
    }
}

/// Ask the account for a range, and refuse to serve less than was asked for.
///
/// Separated from the callback so it can be tested without a filesystem
/// driver: everything above it is `unsafe` and needs Windows, and this is where
/// the decision lives.
///
/// Refusing rather than padding is deliberate. A short fill means Windows
/// believes the file is longer than the account now says it is, and the two
/// honest answers are "error" or "update the placeholder". Zeros are not an
/// answer -- they are a file that opens, looks plausible, and is wrong.
fn fill<S: Source + ?Sized>(
    source: &S,
    path: &str,
    offset: u64,
    into: &mut [u8],
) -> Result<(), Fault> {
    let wanted = into.len();
    let filled = source.read(path, offset, into)?;
    if filled == wanted {
        return Ok(());
    }
    Err(Fault::from(io::Error::new(
        io::ErrorKind::UnexpectedEof,
        format!("{path}: asked for {wanted} bytes at {offset}, the account gave {filled}"),
    )))
}

impl Drop for Aligned {
    fn drop(&mut self) {
        // SAFETY: allocated by `PrjAllocateAlignedBuffer` and freed once.
        unsafe { sys::PrjFreeAlignedBuffer(self.raw) };
    }
}

/// Run a callback body, and never let anything out of it but a code.
///
/// A panic unwinding across `extern "C"` is undefined behaviour, so the one
/// thing this must not do is propagate. The crate this replaces had no such
/// guard and three `unwrap`s inside the boundary.
fn guard<F>(body: F) -> sys::HRESULT
where
    F: FnOnce() -> Result<(), Fault>,
{
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => 0,
        Ok(Err(fault)) => fault.0,
        // No message: there is nobody to tell, and Windows wants a number.
        // `E_FAIL`.
        Err(_) => -1_i32,
    }
}

/// An error on its way back to Windows, already as an HRESULT.
struct Fault(sys::HRESULT);

/// `HRESULT_FROM_WIN32`. A bare Win32 code is positive, and a positive HRESULT
/// means success: "not found" answered as 2 told Windows a placeholder had been
/// written, and creating any new file in the folder failed with "invalid
/// argument". Nothing had ever tried until writing was bound.
fn from_win32(code: u32) -> sys::HRESULT {
    (0x8007_0000_u32 | (code & 0xFFFF)).cast_signed()
}

impl From<io::Error> for Fault {
    fn from(why: io::Error) -> Self {
        if let Some(code) = why.raw_os_error() {
            // Negative is an HRESULT handed back to us; positive a Win32 code.
            return Self(if code < 0 {
                code
            } else {
                from_win32(code.cast_unsigned())
            });
        }
        Self(match why.kind() {
            io::ErrorKind::NotFound => from_win32(sys::IO_ERROR_FILE_NOT_FOUND),
            io::ErrorKind::WouldBlock => from_win32(sys::IO_ERROR_IO_PENDING),
            io::ErrorKind::InvalidData => from_win32(sys::IO_ERROR_INSUFFICIENT_BUFFER),
            _ => -1_i32,
        })
    }
}

impl From<io::ErrorKind> for Fault {
    fn from(kind: io::ErrorKind) -> Self {
        io::Error::from(kind).into()
    }
}

/// A mutex whose poisoning is not an event.
///
/// The only thing a panicking callback could have left behind is a half-updated
/// cursor for one enumeration, and Explorer's answer to a bad enumeration is to
/// ask again. Refusing to serve the folder ever again because one listing
/// panicked would be the larger fault.
fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn basic_info(entry: &Info) -> sys::PRJ_FILE_BASIC_INFO {
    sys::PRJ_FILE_BASIC_INFO {
        IsDirectory: u8::from(entry.is_dir),
        FileSize: i64::try_from(entry.size).unwrap_or(i64::MAX),
        CreationTime: entry.written.into(),
        LastAccessTime: entry.written.into(),
        LastWriteTime: entry.written.into(),
        ChangeTime: entry.written.into(),
        FileAttributes: if entry.is_dir {
            0x0000_0010 // FILE_ATTRIBUTE_DIRECTORY
        } else {
            0x0000_0080 // FILE_ATTRIBUTE_NORMAL
        },
    }
}

/// A NUL-terminated UTF-16 copy, which is what every one of these calls wants.
fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// Read back one of Windows's own NUL-terminated wide strings.
///
/// # Safety
///
/// `raw` must be null, or point at a NUL-terminated sequence of `u16` that
/// stays alive for the duration of this call.
unsafe fn from_wide(raw: sys::PCWSTR) -> String {
    if raw.is_null() {
        return String::new();
    }
    let mut len = 0_usize;
    // SAFETY: the caller's contract guarantees a NUL within the allocation, so
    // this walk stops inside it.
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` units are readable, having just been walked.
    let units = unsafe { std::slice::from_raw_parts(raw, len) };
    OsString::from_wide(units).to_string_lossy().into_owned()
}

/// Sixteen random bytes as a GUID, laid out the way Windows reads one.
const fn guid_from(bytes: [u8; 16]) -> sys::GUID {
    sys::GUID {
        Data1: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        Data2: u16::from_le_bytes([bytes[4], bytes[5]]),
        Data3: u16::from_le_bytes([bytes[6], bytes[7]]),
        Data4: [
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ],
    }
}

/// A GUID back as sixteen bytes, so it can key a map without a uuid crate.
fn guid_bytes(guid: &sys::GUID) -> [u8; 16] {
    let mut out = [0_u8; 16];
    out[0..4].copy_from_slice(&guid.Data1.to_le_bytes());
    out[4..6].copy_from_slice(&guid.Data2.to_le_bytes());
    out[6..8].copy_from_slice(&guid.Data3.to_le_bytes());
    out[8..16].copy_from_slice(&guid.Data4);
    out
}

#[cfg(test)]
mod tests {
    /// Sabotage: answer the bare Win32 code.
    #[test]
    fn red_team_a_refusal_reaches_windows_as_a_failure() {
        let not_found: super::Fault = std::io::Error::from(std::io::ErrorKind::NotFound).into();
        assert_eq!(
            not_found.0,
            0x8007_0002_u32.cast_signed(),
            "\"not found\" read as success: no new file can be created in the folder"
        );
        let denied: super::Fault = std::io::Error::from_raw_os_error(5).into();
        assert!(denied.0 < 0, "a Win32 error read as success");
        let already: super::Fault = std::io::Error::from_raw_os_error(-5).into();
        assert_eq!(already.0, -5, "an HRESULT was wrapped a second time");
    }

    use super::{Info, Source, basic_info, fill, guid_bytes, guid_from, wide};
    use std::io;

    /// An account that knows one file and will answer honestly about how much
    /// of it there is.
    struct Shrunk {
        content: Vec<u8>,
    }

    impl Source for Shrunk {
        fn list(&self, _directory: &str) -> io::Result<Vec<Info>> {
            Ok(Vec::new())
        }

        fn stat(&self, _path: &str) -> io::Result<Info> {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }

        fn read(&self, _path: &str, offset: u64, into: &mut [u8]) -> io::Result<usize> {
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(self.content.len());
            let end = start.saturating_add(into.len()).min(self.content.len());
            let slice = &self.content[start..end];
            into[..slice.len()].copy_from_slice(slice);
            Ok(slice.len())
        }
    }

    #[test]
    fn red_team_a_file_shorter_than_windows_believes_is_refused_not_padded() {
        // The defect this replaced: Windows asks for the length in the
        // placeholder, which was written once from the catalogue and is never
        // updated, while the sync loop in the same process keeps adopting
        // newer versions from peers. A file that shrinks elsewhere leaves
        // Windows asking for the old length, `read` filling only part of the
        // buffer, and -- before this -- the whole buffer being written to disk
        // regardless. The tail was uninitialised heap: most likely the
        // plaintext of a file hydrated a moment earlier through the same
        // allocator, arriving inside a different file.
        //
        // A test with a stub rather than a driver, because the decision is
        // here and ProjFS needs an administrator, a Windows feature and a
        // reboot. What it pins is that a short answer stops.
        let account = Shrunk {
            content: b"only a hundred bytes, in spirit".to_vec(),
        };

        let mut asked_for = vec![0_u8; 4096];
        let refused = fill(&account, "journal.txt", 0, &mut asked_for);
        assert!(
            refused.is_err(),
            "a buffer the account could not fill was served anyway"
        );

        // And the case that is not an error: exactly what is there.
        let mut exact = vec![0_u8; account.content.len()];
        assert!(fill(&account, "journal.txt", 0, &mut exact).is_ok());
        assert_eq!(exact, account.content);
    }

    #[test]
    fn red_team_a_read_past_the_end_serves_nothing_rather_than_zeros() {
        // The same fault at its extreme: an offset beyond the content fills no
        // bytes at all. Padding would hand back a block of zeros that looks
        // like a legitimate hole in a sparse file.
        let account = Shrunk {
            content: b"short".to_vec(),
        };
        let mut buffer = vec![0_u8; 512];
        assert!(fill(&account, "gone.bin", 4096, &mut buffer).is_err());
    }

    #[test]
    fn a_guid_survives_the_round_trip_that_keys_the_cursor_map() {
        // Enumeration cursors are keyed by these bytes. If the conversion were
        // not injective, two open enumerations could share a cursor and
        // Explorer would show one directory's entries inside another -- with
        // nothing in the logs, because both lookups succeed.
        let bytes: [u8; 16] = core::array::from_fn(|i| u8::try_from(i * 7 % 251).unwrap_or(0));
        assert_eq!(guid_bytes(&guid_from(bytes)), bytes);

        let other: [u8; 16] = core::array::from_fn(|i| u8::try_from(i).unwrap_or(0));
        assert_ne!(guid_bytes(&guid_from(other)), bytes);
    }

    #[test]
    fn a_directory_is_flagged_as_one_and_a_file_is_not() {
        // Windows decides whether to offer a folder or a file from this bit
        // alone. Getting it wrong makes a directory unopenable rather than
        // wrong-looking, so it is worth a line.
        let dir = Info {
            name: "notes".to_owned(),
            is_dir: true,
            size: 0,
            written: 0,
        };
        let file = Info {
            name: "top.txt".to_owned(),
            is_dir: false,
            size: 27,
            written: 0,
        };
        assert_eq!(basic_info(&dir).IsDirectory, 1);
        assert_eq!(basic_info(&file).IsDirectory, 0);
        assert_eq!(basic_info(&file).FileSize, 27);
    }

    #[test]
    fn every_string_handed_to_windows_ends_in_a_nul() {
        // Every one of these calls takes a PCWSTR and walks it until it finds a
        // zero. A `Vec<u16>` without one is a read past the end of the
        // allocation, and it would work by accident most of the time.
        assert_eq!(wide(std::ffi::OsStr::new("a")), vec![b'a'.into(), 0]);
        assert_eq!(wide(std::ffi::OsStr::new("")), vec![0]);
    }
}
