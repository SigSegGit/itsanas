//! `itsanas update`, and the daemon's daily look for a newer release
//! (HANDOVER §8 0w (6), 0t part 4).
//!
//! A release is trusted only through `itsanas-release`: the manifest's
//! signature against the key compiled into this build, then its format, then
//! a version newer than this one (no downgrade), then the downloaded binary's
//! size, BLAKE3 and SHA-256. Nothing here re-implements a step of that; this
//! module fetches the files, decides whether this build may replace itself at
//! all, and puts the new program in place.
//!
//! **Only a binary installed from a release updates itself.** One run from a
//! cargo `target/` directory, built for a platform no release covers, or whose
//! bytes are not the binary its own version's signed manifest lists (built
//! from source, then copied by an installer), reports and changes nothing: a
//! developer's or a source-installed build replaced behind their back by a
//! downloaded one is a surprise, never a fix.
//!
//! **The program is replaced by rename, never written over** (the #240 rule:
//! a running file written in place is a crash, or on Windows a refusal). The
//! new binary is downloaded beside the old one, so the rename stays on one
//! filesystem; the running file is renamed aside to `.old` -- Windows allows
//! renaming a running program, not replacing it -- then the new one is renamed
//! in, and if that second rename fails the first is undone.
//!
//! **HTTPS by `curl`.** The workspace has no HTTP client (rustls is there,
//! under QUIC, with no HTTP above it), and adding one for two small files a
//! day is a dependency tree in a security-sensitive binary for nothing: the
//! transport is not what is trusted -- the signature is. `curl` ships with
//! Windows 10 and later, macOS and every Linux this project targets, and
//! `install/get.sh` already relies on it.
//!
//! **Two sources, GitHub first.** The same files are copied, after signing,
//! to `releases/` on the official coordinator's host
//! (`scripts/mirror-release.ps1`), for a network that cannot reach GitHub: a
//! phone in China (HANDOVER §8 19). The mirror is trusted exactly as GitHub
//! is -- not at all: the signature decides.

use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use itsanas_release::{Manifest, ReleaseError, Trust, Version};

use crate::{
    config::{Config, Updates},
    error::{CliError, Result, io_at},
    node::Node,
};

mod command;
mod download;
pub(crate) mod gesture;
pub(crate) use command::{command, installed, said_plainly};
pub(crate) use download::Curl;
#[cfg(test)]
pub(crate) use {
    command::{came_back_on, restart_line},
    download::curl_command,
};

// What `on_disk` was asked for, by the test that runs.
#[cfg(test)]
thread_local! {
    pub(crate) static ON_DISK: std::cell::RefCell<Vec<PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// After a look that failed: an hour, and up to one more.
const AGAIN_AFTER: Duration = Duration::from_secs(3600);

/// Where published releases are. `latest/` is GitHub's newest published,
/// non-draft release: a draft nobody signed is never offered.
const RELEASES: &str = "https://github.com/SigSegGit/itsanas/releases/";

/// The second source: the same layout (`latest/download/`,
/// `download/v<version>/`) under `releases/` on the official coordinator's
/// host, over HTTPS. Derived from [`DEFAULT_COORDINATOR`] rather than
/// written, so the network keeps one name, repointable by DNS.
///
/// [`DEFAULT_COORDINATOR`]: itsanas_node::coordinator::DEFAULT_COORDINATOR
pub(crate) fn mirror() -> String {
    let address = itsanas_node::coordinator::DEFAULT_COORDINATOR;
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    format!("https://{host}/releases/")
}
const MANIFEST: &str = "manifest.txt";
const SIGNATURE: &str = "manifest.txt.sig";
/// A manifest is a few hundred bytes; a server sending more is not sending one.
const MANIFEST_MAX: u64 = 64 * 1024;
/// In a node's home: the newer version the daemon found, for `status`.
pub(crate) const NOTICE_FILE: &str = "update-available";
/// What a refusal for lack of room, or of the right to write, says: read back
/// by [`gesture::Trouble::of`].
const NO_ROOM: &str = "there is not enough room for the update";
const NOT_WRITABLE: &str = "which this account cannot write";
/// Left free beside a download.
const MARGIN: u64 = 16 << 20;
/// Where downloads go, beside the program so the final rename is on one disk.
const SCRATCH: &str = ".itsanas-update";

/// How the files are fetched. A trait so the tests serve a temporary directory
/// and never touch the network.
pub(crate) trait Fetch {
    /// Fetch `path` (relative to the releases URL) into `to`, refusing more
    /// than `max_bytes`.
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> std::result::Result<(), String>;
}

/// Several sources tried in turn, starting from the one that answered last,
/// so a manifest, its signature and its binary come from one place when it
/// answers.
pub(crate) struct Mirrored {
    sources: Vec<Box<dyn Fetch>>,
    last: Cell<usize>,
}

impl Mirrored {
    pub(crate) fn new(sources: Vec<Box<dyn Fetch>>) -> Self {
        Self {
            sources,
            last: Cell::new(0),
        }
    }
}

impl Fetch for Mirrored {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> std::result::Result<(), String> {
        let count = self.sources.len();
        let start = self.last.get();
        let (mut missing, mut failed) = (Vec::new(), Vec::new());
        for step in 0..count {
            let at = (start + step) % count;
            match self.sources[at].get(path, to, max_bytes) {
                Ok(()) => {
                    self.last.set(at);
                    return Ok(());
                }
                Err(error) if is_missing(&error) => missing.push(error),
                Err(error) => failed.push(error),
            }
        }
        // "Not there" only when every source said so. A mirror that lacks an
        // old release while GitHub cannot be reached says nothing about
        // whether that release exists, and taking its 404 for an answer
        // called a release install a source build that never updates.
        Err(if failed.is_empty() { missing } else { failed }.join("; "))
    }
}

/// GitHub, then the mirror on the coordinator's host.
#[cfg(not(test))]
pub(crate) fn releases() -> Mirrored {
    Mirrored::new(vec![
        Box::new(Curl::at(RELEASES)),
        Box::new(Curl::at(mirror())),
    ])
}

/// In a unit test, a closed local port: no test hangs on a slow mirror or
/// changes outcome when a release is published.
#[cfg(test)]
pub(crate) fn releases() -> Mirrored {
    Mirrored::new(vec![Box::new(Curl::at("https://127.0.0.1:9/"))])
}

/// Whether a fetch failed because the server answered that the file is not
/// there (HTTP 404, as `curl --fail` reports it), not because nothing answered.
fn is_missing(error: &str) -> bool {
    error.contains("returned error: 404") || error.contains("404 ")
}

/// Read a downloaded file, refusing one larger than `max`: the cap `curl`
/// enforces is not the only way a file reaches that path.
fn read_capped(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::Error::other(format!("larger than {max} bytes")));
    }
    Ok(bytes)
}

/// The release target this build is, or `None` on a platform no release
/// covers (then it never updates itself).
pub(crate) const fn this_target() -> Option<&'static str> {
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(
        target_os = "linux",
        target_arch = "aarch64",
        target_env = "gnu"
    )) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        Some("x86_64-pc-windows-msvc")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else {
        None
    }
}

/// What a check found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// No release key compiled in: nothing can be trusted, so nothing is fetched.
    NoKey,
    /// This build never replaces itself; why.
    NotFromRelease(String),
    /// The newest signed release is not newer than this one.
    UpToDate(Version),
    /// A newer signed release.
    Available(Manifest),
}

/// One build's view of the releases: what it trusts, what it is, where it is.
pub(crate) struct Updater<'a> {
    pub(crate) fetch: &'a dyn Fetch,
    /// `None` when this build pins no key.
    pub(crate) trust: Option<Trust>,
    pub(crate) running: Version,
    pub(crate) target: Option<&'static str>,
    /// The running program, the file that gets replaced.
    pub(crate) exe: PathBuf,
}

fn refused(error: &ReleaseError) -> CliError {
    CliError::Usage(error.to_string())
}

impl<'a> Updater<'a> {
    /// This program, fetching with `curl`, trusting the pinned key.
    pub(crate) fn of_this_build(fetch: &'a dyn Fetch) -> Result<Self> {
        Ok(Self {
            fetch,
            trust: Trust::pinned().ok(),
            running: Version::running(),
            target: this_target(),
            exe: std::env::current_exe().map_err(io_at(Path::new("<this program>")))?,
        })
    }

    /// This one, its files coming by `fetch`.
    fn fetching<'b>(&self, fetch: &'b dyn Fetch) -> Updater<'b> {
        Updater {
            fetch,
            trust: self.trust.clone(),
            running: self.running,
            target: self.target,
            exe: self.exe.clone(),
        }
    }

    fn scratch(&self) -> PathBuf {
        self.exe
            .parent()
            .map_or_else(|| PathBuf::from(SCRATCH), |dir| dir.join(SCRATCH))
    }

    /// The file a new program arrives in.
    pub(crate) fn download(&self) -> PathBuf {
        self.scratch().join("itsanas.new")
    }

    /// Whether this account can put a new program beside this one: the swap
    /// is a rename, so the download goes into the program's own directory.
    /// A `--prefix` it cannot write (`/usr/local`) cannot, and an `auto`
    /// machine failed its install there every day, saying so only in a log.
    fn can_replace_itself(&self) -> bool {
        let scratch = self.scratch();
        let made = std::fs::create_dir_all(&scratch).is_ok();
        if made {
            let _ = std::fs::remove_dir(&scratch);
        }
        made
    }

    /// Why this build must not replace itself, from what it can see without
    /// the network.
    fn local_refusal(&self) -> Option<String> {
        if self.target.is_none() {
            return Some(
                "no release is built for this platform, so this program never updates itself"
                    .to_owned(),
            );
        }
        // A cargo build directory: a developer's binary, never replaced by a
        // download.
        if self
            .exe
            .ancestors()
            .any(|dir| dir.file_name().is_some_and(|name| name == "target"))
        {
            return Some(format!(
                "{} is a build from source (it runs from a target/ directory), so it never \
                 updates itself; install a release, or rebuild",
                self.exe.display()
            ));
        }
        None
    }

    /// Fetch `dir`'s manifest and its signature, unchecked: the caller hands
    /// both to `itsanas-release`, which checks before it parses.
    fn fetch_manifest(&self, dir: &str) -> Result<(Vec<u8>, String)> {
        let beside = self.scratch();
        // A program under a prefix this account cannot write (`/usr/local`)
        // failed even the daily check, every day. A manifest is small and
        // signed, and needs no rename onto the program's disk: a private
        // directory with a fresh random name does, never a fixed name in a
        // shared one, which another user could plant a link at.
        let (scratch, _private) = if std::fs::create_dir_all(&beside).is_ok() {
            (beside, None)
        } else {
            let private = tempfile::Builder::new()
                .prefix("itsanas-manifest-")
                .tempdir()
                .map_err(io_at(&beside))?;
            (private.path().to_owned(), Some(private))
        };
        let manifest_path = scratch.join(MANIFEST);
        let signature_path = scratch.join(SIGNATURE);
        // Another version's, left by a program that was killed.
        for old in [&manifest_path, &signature_path] {
            let _ = std::fs::remove_file(old);
        }
        let fetched = self
            .fetch
            .get(&format!("{dir}/{MANIFEST}"), &manifest_path, MANIFEST_MAX)
            .and_then(|()| {
                self.fetch
                    .get(&format!("{dir}/{SIGNATURE}"), &signature_path, MANIFEST_MAX)
            });
        let read = fetched.map_err(CliError::Usage).and_then(|()| {
            let bytes = read_capped(&manifest_path, MANIFEST_MAX).map_err(io_at(&manifest_path))?;
            let signature = String::from_utf8(
                read_capped(&signature_path, MANIFEST_MAX).map_err(io_at(&signature_path))?,
            )
            .map_err(|_| CliError::Usage("the release signature is not text".to_owned()))?;
            Ok((bytes, signature))
        });
        let _ = std::fs::remove_file(&manifest_path);
        let _ = std::fs::remove_file(&signature_path);
        let _ = std::fs::remove_dir(&scratch);
        read
    }

    /// Is there a newer signed release? Changes nothing on this machine.
    pub(crate) fn check(&self) -> Result<Found> {
        let Some(trust) = &self.trust else {
            return Ok(Found::NoKey);
        };
        if let Some(why) = self.local_refusal() {
            return Ok(Found::NotFromRelease(why));
        }
        let (bytes, signature) = self.fetch_manifest("latest/download")?;
        match itsanas_release::verify_release(&bytes, &signature, trust, self.running) {
            // A build `install` will refuse is not told of an update: a source
            // build outside `target/` used to hear "update available" every
            // day, then be refused by `itsanas update` (HANDOVER §9). The
            // price is this second manifest, and only when one is newer.
            Ok(manifest) => {
                match self.installed_from_release(trust, self.target.unwrap_or_default()) {
                    Ok(()) => Ok(Found::Available(manifest)),
                    Err(why) if why.to_string().contains("not installed from a release") => {
                        Ok(Found::NotFromRelease(why.to_string()))
                    }
                    Err(failed) => Err(failed),
                }
            }
            Err(ReleaseError::NotNewer { .. }) => Ok(Found::UpToDate(self.running)),
            Err(other) => Err(refused(&other)),
        }
    }

    /// The running program is the binary its own version's signed manifest
    /// lists for this target: proof it was installed from a release.
    fn installed_from_release(&self, trust: &Trust, target: &str) -> Result<()> {
        let not_ours = |why: String| {
            CliError::Usage(format!(
                "this program was not installed from a release ({why}), so it never updates \
                 itself; install a release (install/get.ps1 or get.sh) to get updates"
            ))
        };
        let (bytes, signature) = self
            .fetch_manifest(&format!("download/v{}", self.running))
            .map_err(|error| {
                // Only an answer from the server ("no such release") says the
                // program is not a release's. A network that failed between
                // two fetches said nothing, and calling that "never updates
                // itself" told a release install the opposite of the truth
                // (Rodin, 2026-10-13).
                if is_missing(&error.to_string()) {
                    not_ours(format!("no release {}: {error}", self.running))
                } else {
                    CliError::Usage(format!("could not check for an update: {error}"))
                }
            })?;
        let own = itsanas_release::verify_signed(&bytes, &signature, trust)
            .map_err(|error| not_ours(format!("release {}: {error}", self.running)))?;
        let entry = own
            .file_for(target)
            .ok_or_else(|| not_ours(format!("release {} has no {target}", self.running)))?;
        entry
            .check_file(&self.exe)
            .map_err(|_| not_ours(format!("its bytes are not release {}'s", self.running)))
    }

    /// The bytes this program's own signed release programs take together,
    /// from its manifest: what `itsanas copy-to-key` needs on the key for
    /// them.
    ///
    /// # Errors
    ///
    /// No pinned key, no such release, or a manifest that is not the signed
    /// one.
    pub(crate) fn release_bytes(&self) -> Result<u64> {
        let Some(trust) = &self.trust else {
            return Err(refused(&ReleaseError::NoKeyPinned));
        };
        let (bytes, signature) = self.fetch_manifest(&format!("download/v{}", self.running))?;
        let manifest =
            itsanas_release::verify_signed(&bytes, &signature, trust).map_err(|e| refused(&e))?;
        Ok(manifest
            .files
            .iter()
            .fold(0u64, |sum, entry| sum.saturating_add(entry.size)))
    }

    /// Every binary of this program's own signed release, each checked
    /// against the manifest, written into `dir` under its release name
    /// (`itsanas-<target>[.exe]`). What `itsanas portable` puts on a key, so
    /// it starts on any computer, not only on the kind that made it.
    ///
    /// # Errors
    ///
    /// No pinned key, no such release, a binary that is not the signed one
    /// (nothing of it is left in `dir`), or the disk.
    pub(crate) fn release_binaries(&self, dir: &Path) -> Result<Vec<String>> {
        let Some(trust) = &self.trust else {
            return Err(refused(&ReleaseError::NoKeyPinned));
        };
        let (bytes, signature) = self.fetch_manifest(&format!("download/v{}", self.running))?;
        let manifest =
            itsanas_release::verify_signed(&bytes, &signature, trust).map_err(|e| refused(&e))?;
        std::fs::create_dir_all(dir).map_err(io_at(dir))?;
        let mut names = Vec::new();
        for entry in &manifest.files {
            if !safe_name(&entry.name) {
                return Err(refused(&ReleaseError::Damaged(format!(
                    "binary name {:?}",
                    entry.name
                ))));
            }
            // Kept under the program's own name, whatever the release calls
            // it: a portable key's launchers pick `itsanas-<target>`.
            let local = itsanas_release::program_name(&entry.target);
            let partial = dir.join(format!("{local}.part"));
            let _ = std::fs::remove_file(&partial);
            let checked = self
                .fetch
                .get(
                    &format!("download/v{}/{}", manifest.version, entry.name),
                    &partial,
                    entry.size.saturating_add(1),
                )
                .map_err(CliError::Usage)
                .and_then(|()| entry.check_file(&partial).map_err(|e| refused(&e)))
                .and_then(|()| make_executable(&partial))
                .and_then(|()| {
                    // Before it has the name: a key is pulled out as soon as
                    // the copy is said written.
                    let final_path = dir.join(&local);
                    on_disk(&partial)
                        .and_then(|()| std::fs::rename(&partial, &final_path))
                        .map_err(io_at(&final_path))
                });
            if let Err(error) = checked {
                let _ = std::fs::remove_file(&partial);
                return Err(error);
            }
            names.push(local);
        }
        // Not every drive has such a wait; the programs are on it either way.
        let _ = on_disk(dir);
        Ok(names)
    }

    /// Download `manifest`'s binary for this target, check it, and put it in
    /// place of the running program. The running program is untouched unless
    /// every check passed.
    pub(crate) fn install(&self, manifest: &Manifest) -> Result<Version> {
        let Some(trust) = &self.trust else {
            return Err(refused(&ReleaseError::NoKeyPinned));
        };
        if let Some(why) = self.local_refusal() {
            return Err(CliError::Usage(why));
        }
        let target = self.target.unwrap_or_default();
        if manifest.version <= self.running {
            return Err(refused(&ReleaseError::NotNewer {
                offered: manifest.version,
                running: self.running,
            }));
        }
        self.installed_from_release(trust, target)?;
        let entry = manifest.file_for(target).ok_or_else(|| {
            CliError::Usage(format!(
                "release {} has no binary for {target}: nothing to install",
                manifest.version
            ))
        })?;
        // The name goes into a URL path: a signed manifest is Nicolas's, but a
        // name that could climb out of the release is refused anyway.
        if !safe_name(&entry.name) {
            return Err(refused(&ReleaseError::Damaged(format!(
                "binary name {:?}",
                entry.name
            ))));
        }
        let scratch = self.scratch();
        std::fs::create_dir_all(&scratch).map_err(|error| {
            CliError::Usage(format!(
                "this program is in {}, {NOT_WRITABLE} ({error}): update it as \
                 the account that installed it (`sudo itsanas update` on Linux and macOS, an \
                 administrator's terminal on Windows), or install it where this account can",
                self.exe.parent().unwrap_or(&self.exe).display()
            ))
        })?;
        // Said before a download that would fill the disk, not after it.
        let free = fs4::available_space(&scratch).unwrap_or(u64::MAX);
        if free < entry.size.saturating_add(MARGIN) {
            let _ = std::fs::remove_dir(&scratch);
            return Err(CliError::Usage(format!(
                "{NO_ROOM}: it takes {} and this disk has {} free; nothing was changed",
                crate::config::format_size(entry.size),
                crate::config::format_size(free)
            )));
        }
        let download = self.download();
        let _ = std::fs::remove_file(&download);
        let checked = self
            .fetch
            .get(
                &format!("download/v{}/{}", manifest.version, entry.name),
                &download,
                entry.size.saturating_add(1),
            )
            .map_err(CliError::Usage)
            .and_then(|()| entry.check_file(&download).map_err(|e| refused(&e)))
            .and_then(|()| make_executable(&download))
            .and_then(|()| {
                replace(
                    &self.exe,
                    &download,
                    &mut |from, to| std::fs::rename(from, to),
                    &mut on_disk,
                )
            });
        // Whatever happened, no half download stays behind to be mistaken
        // for a program.
        let _ = std::fs::remove_file(&download);
        let _ = std::fs::remove_dir(&scratch);
        checked.map(|()| manifest.version)
    }
}

/// A binary name fit for a URL path and a file name: a signed manifest is
/// Nicolas's, but a name that could climb out of the release is refused anyway.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(io_at(path))
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as the Unix one"
)]
const fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

/// Where the replaced program goes: `itsanas.exe.old`.
pub(crate) fn aside(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".old");
    PathBuf::from(name)
}

/// Every name [`replace`] may set a program aside under.
fn asides(exe: &Path) -> impl Iterator<Item = PathBuf> {
    let first = aside(exe);
    let others = (2..=9).map({
        let first = first.clone();
        move |n| {
            let mut name = first.clone().into_os_string();
            name.push(n.to_string());
            PathBuf::from(name)
        }
    });
    std::iter::once(first).chain(others)
}

/// Remove the programs previous updates set aside. On Windows one could not be
/// deleted while it ran; by the next start it no longer does.
pub(crate) fn forget_the_old_program(exe: &Path) {
    for old in asides(exe) {
        let _ = std::fs::remove_file(old);
    }
}

/// Put `new` in place of `exe` by two renames, undoing the first if the
/// second fails. `rename` and `on_disk` are parameters so a test can make any
/// of them fail.
pub(crate) fn replace(
    exe: &Path,
    new: &Path,
    rename: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
    on_disk: &mut dyn FnMut(&Path) -> io::Result<()>,
) -> Result<()> {
    // Before it has the name: cut by the power after, a machine was left an
    // empty program and none to update it with.
    on_disk(new).map_err(|error| {
        CliError::Usage(format!(
            "the new program could not be written to the disk ({error}); nothing was changed"
        ))
    })?;
    forget_the_old_program(exe);
    // One still there still runs, as on a drive whose program updated itself
    // twice in one sitting: the next name, since nothing can take that one's.
    let old = asides(exe)
        .find(|old| !old.exists())
        .unwrap_or_else(|| aside(exe));
    rename(exe, &old).map_err(|error| {
        CliError::Usage(format!(
            "could not move {} aside ({error}); nothing was changed",
            exe.display()
        ))
    })?;
    if let Err(error) = rename(new, exe) {
        return Err(match rename(&old, exe) {
            Ok(()) => CliError::Usage(format!(
                "could not put the new program in place ({error}); the old one is back"
            )),
            Err(again) => CliError::Usage(format!(
                "could not put the new program in place ({error}) nor the old one back \
                 ({again}): rename {} to {} by hand",
                old.display(),
                exe.display()
            )),
        });
    }
    // Elsewhere the running process keeps its file open by inode; on Windows
    // it is still running and cannot be deleted until it exits.
    // Kept when the disk does not say it has the names.
    let named = exe.parent().is_none_or(|bin| on_disk(bin).is_ok());
    if named && !cfg!(windows) {
        let _ = std::fs::remove_file(&old);
    }
    Ok(())
}

/// Have the disk hold what was written at `path`, a file or a directory.
pub(crate) fn on_disk(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    ON_DISK.with_borrow_mut(|asked| asked.push(path.to_owned()));
    if !path.is_dir() {
        // For writing: Windows flushes no other handle.
        return std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .sync_all();
    }
    if cfg!(unix) {
        std::fs::File::open(path)?.sync_all()?;
    }
    Ok(())
}

/// The newer release the daemon found, if it still is one.
pub(crate) fn notice_version(home: &Path) -> Option<Version> {
    let text = read_capped(&home.join(NOTICE_FILE), 64).ok()?;
    let version = Version::parse(std::str::from_utf8(&text).ok()?.trim()).ok()?;
    (version > Version::running()).then_some(version)
}

/// The line `status` shows when the daemon found a newer release.
pub(crate) fn notice(home: &Path) -> Option<String> {
    notice_version(home)
        .map(|version| format!("update available: {version} ({})", how(of_an_image())))
}

/// Set by the image a NAS runs (`install/nas/Dockerfile`).
pub(crate) const IMAGE_ENV: &str = "ITSANAS_IMAGE";

/// Whether this program is a container image's: the next container starts from
/// the image again, so a program replaced here would come back old.
pub(crate) fn of_an_image() -> bool {
    std::env::var_os(IMAGE_ENV).is_some()
}

/// What installs the release just announced.
pub(crate) const fn how(image: bool) -> &'static str {
    if image {
        "pull this container's image again, then start it: your NAS calls it update, pull or rebuild"
    } else {
        "`itsanas update` installs it"
    }
}

/// What one daily look did, for the daemon's log and for the tests.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Daily {
    Off,
    Nothing(String),
    Notified(Version),
    Installed(Version),
}

/// One daily look, under `setting`: `notify` writes the notice `status`
/// shows; `auto` installs. The caller restarts.
pub(crate) fn daily(home: &Path, updater: &Updater<'_>, setting: Updates) -> Result<Daily> {
    let notice_file = home.join(NOTICE_FILE);
    if setting == Updates::Off {
        let _ = std::fs::remove_file(&notice_file);
        return Ok(Daily::Off);
    }
    match updater.check()? {
        Found::NoKey => Ok(Daily::Nothing(ReleaseError::NoKeyPinned.to_string())),
        Found::NotFromRelease(why) => Ok(Daily::Nothing(why)),
        Found::UpToDate(version) => {
            // A source that answers with an older release, for want of a newer or
            // to keep this machine on it, does not make the one seen before unseen.
            let seen = std::fs::read_to_string(&notice_file).unwrap_or_default();
            let seen = Version::parse(seen.trim()).ok();
            if let Some(seen) = seen.filter(|seen| *seen > updater.running) {
                return Ok(Daily::Notified(seen));
            }
            let _ = std::fs::remove_file(&notice_file);
            Ok(Daily::Nothing(format!("{version} is the newest release")))
        }
        Found::Available(manifest) if setting == Updates::Auto && updater.can_replace_itself() => {
            let Ok(_alone) = gesture::alone(&gesture::homes()) else {
                return Ok(Daily::Nothing("another update is at work".to_owned()));
            };
            let version = updater.install(&manifest)?;
            let _ = std::fs::remove_file(&notice_file);
            Ok(Daily::Installed(version))
        }
        Found::Available(manifest) => {
            std::fs::write(&notice_file, format!("{}\n", manifest.version))
                .map_err(io_at(&notice_file))?;
            Ok(Daily::Notified(manifest.version))
        }
    }
}

/// A random duration in `[base, base + spread)`. Jittered so a network of
/// nodes started by the same release never asks GitHub in the same second.
fn jittered(base: Duration, spread: Duration) -> Duration {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let spread = spread.as_secs().max(1);
    base + Duration::from_secs(u64::from_le_bytes(bytes) % spread)
}

/// The daemon's thread: a first look 5 to 65 minutes after start (not at once,
/// so a daemon that restarts in a loop does not hammer GitHub), then once a
/// day, give or take an hour. Sets `updated` and `shutdown` when it installed
/// a new program: the daemon then exits with a failure code, which every
/// service this project installs answers by starting the program again --
/// now the new one. Stopping the service from inside it would kill this very
/// process half way.
pub(crate) fn watch(home: &Path, shutdown: &AtomicBool, updated: &AtomicBool) {
    if let Ok(exe) = std::env::current_exe() {
        forget_the_old_program(&exe);
    }
    // A drive is plugged in for minutes, and nothing restarts its window in a
    // loop.
    let portable = crate::portable::is_portable(home);
    let mut wait = if portable {
        jittered(Duration::from_secs(60), Duration::from_secs(60))
    } else {
        jittered(Duration::from_secs(5 * 60), Duration::from_secs(60 * 60))
    };
    // Said once, however long the network is away.
    let mut failing = false;
    while crate::daemon::pause(wait, shutdown) {
        wait = jittered(
            Duration::from_secs(23 * 3600),
            Duration::from_secs(2 * 3600),
        );
        let setting = setting_of(
            std::env::var("ITSANAS_UPDATES").ok().as_deref(),
            Config::load(&Node::config_path(home)).map(|config| config.updates),
            portable,
        );
        let curl = releases();
        let outcome =
            Updater::of_this_build(&curl).and_then(|updater| daily(home, &updater, setting));
        match outcome {
            Ok(Daily::Off | Daily::Nothing(_)) => {}
            Ok(Daily::Notified(version)) if portable => println!(
                "itsanas: version {version} is out: this window offers to update the drive at \
                 its next start"
            ),
            Ok(Daily::Notified(version)) if of_an_image() => {
                println!("itsanas: update available: {version} ({})", how(true));
            }
            Ok(Daily::Notified(version)) => println!(
                "itsanas: update available: {version} (`itsanas update` installs it, or set \
                 updates = auto)"
            ),
            Ok(Daily::Installed(version)) => {
                println!("itsanas: updated to {version}; restarting into it");
                restart_the_others(
                    home,
                    &crate::config::node_homes(&crate::config::user_home()),
                );
                updated.store(true, Ordering::SeqCst);
                shutdown.store(true, Ordering::SeqCst);
                return;
            }
            Err(error) => {
                wait = jittered(AGAIN_AFTER, AGAIN_AFTER);
                if !std::mem::replace(&mut failing, true) {
                    eprintln!(
                        "itsanas: could not look for an update; it is tried again within two \
                         hours ({error})"
                    );
                }
                continue;
            }
        }
        failing = false;
    }
}

/// One program serves every account of this machine: the daemon that replaced
/// it asks the others to start again on the new one, and each then brings what
/// surrounds it up to date (`Platform::refresh_around`).
fn restart_the_others(home: &Path, homes: &[(String, PathBuf)]) {
    use crate::setup::ServiceControl as _;
    for (name, other) in homes.iter().filter(|(_, at)| at != home) {
        // Only where a service starts it again on the exit it makes.
        if itsanas_store::Store::is_locked(crate::node::Node::store_path(other))
            && crate::setup::service::Platform::of_home(other).is_some_and(|its| its.installed())
            && let Err(error) = crate::lifecycle::ask(other, crate::lifecycle::Request::Restart)
        {
            eprintln!("itsanas: {name} could not be asked to restart: {error}");
        }
    }
}

/// The daemon's update setting: `ITSANAS_UPDATES` when it names one, else
/// the node's configuration. A container's version is its image's, so its
/// image says `off` (`install/docker/Dockerfile.client`): the fleet's
/// containers looked every day, with no curl to look with, and logged a
/// failure each time.
///
/// A drive's copy never installs while it runs: that is one program of five,
/// and a restart that asks the passphrase again. Its next start offers it.
fn setting_of(
    env: Option<&str>,
    configured: itsanas_node::Result<Updates>,
    portable: bool,
) -> Updates {
    match env
        .and_then(Updates::parse)
        .unwrap_or_else(|| configured.unwrap_or_default())
    {
        Updates::Auto if portable => Updates::Notify,
        setting => setting,
    }
}

#[cfg(test)]
mod tests;
