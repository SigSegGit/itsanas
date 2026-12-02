//! A copy of ITSaNAS that lives on a drive and runs wherever it is plugged
//! in: `itsanas portable DIR`, or the Settings page.
//!
//! What it is, said in its own README so nobody has to guess:
//!
//! - **Every system's program.** The signed release's, so a drive carried
//!   between Windows and a Mac opens on both; offline, this system's only.
//! - **Explicit, not detected.** The launcher passes `--home` next to itself.
//!   Nothing in the program looks for a marker beside its own file to change
//!   where its keys are: a rule like that redirects an installed copy too.
//! - **A client, never a host.** A drive in a different house every week is
//!   no place to keep other people's data, and counting it as one would
//!   distort durability. Its home holds a `portable` file, and a daemon
//!   started on such a home refuses to host anybody (`daemon/pledge.rs`).
//! - **The keys travel with it.** They are sealed by the passphrase; a lost
//!   drive is an offline attack on that passphrase, which Argon2 slows and
//!   does not stop. The README and the command both say so.

use std::path::{Path, PathBuf};

use crate::{
    config::Config,
    error::{CliError, Result},
    node::Node,
};

pub(crate) mod refresh;

/// The directory made on the drive.
pub const DIR: &str = "ITSaNAS";

/// The file in a portable home that makes its daemon a client only.
pub const MARKER: &str = crate::config::PORTABLE_MARKER;

/// Whether the node at `home` is a portable one.
pub fn is_portable(home: &Path) -> bool {
    home.join(MARKER).is_file()
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Refuse `path` when it is a link. A hostile key could hold one where the
/// copy writes -- `README.txt` to `~/.bashrc`, `ITSaNAS` or `home` to `~` --
/// and every write through it would land on the person's own files.
/// `symlink_metadata` reads the link, never what it points at. Missing is
/// fine: it will be made.
///
/// # Errors
///
/// When `path` is a link (a junction on Windows reads as one too).
pub(crate) fn no_link(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() || is_reparse(&meta) => {
            Err(CliError::Usage(format!(
                "{} on this drive is a link to somewhere else, which a copy would write \
                 through; nothing was written there. Remove it, or use another drive",
                path.display()
            )))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io(path)(error)),
    }
}

#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse(_: &std::fs::Metadata) -> bool {
    false
}

/// [`no_link`] for `dir` and everything directly in it.
///
/// # Errors
///
/// When `dir` or one of its entries is a link.
pub(crate) fn no_links_in(dir: &Path) -> Result<()> {
    no_link(dir)?;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io(dir)(error)),
    };
    for entry in entries {
        no_link(&entry.map_err(io(dir))?.path())?;
    }
    Ok(())
}

/// Write `path` whole, through a new file beside it renamed over it: the
/// rename replaces whatever is at `path` (a link included) rather than
/// writing through it, and the new file is made with `create_new`, which
/// refuses a link planted at the temporary name rather than following it.
fn replace(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<()> {
    replace_with(path, &mut std::fs::OpenOptions::new(), write)
}

/// [`replace`], with how the new file is opened (its attributes on Windows).
fn replace_with(
    path: &Path,
    options: &mut std::fs::OpenOptions,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<()> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staging = path.with_file_name(format!(".{name}.itsanas-new"));
    // A leftover of a run that stopped here. Removing a link removes the
    // link, never what it points at.
    let _ = std::fs::remove_file(&staging);
    let written = options
        .write(true)
        .create_new(true)
        .open(&staging)
        .and_then(|mut file| {
            write(&mut file)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&staging, path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&staging);
        return Err(io(path)(error));
    }
    Ok(())
}

/// [`replace`], with text.
fn replace_text(path: &Path, text: &str) -> Result<()> {
    replace(path, |file| {
        std::io::Write::write_all(file, text.as_bytes())
    })
}

fn system() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn readme() -> String {
    "ITSaNAS, portable copy, for every computer\r\n\
     \r\n\
     Windows: double-click ITSaNAS.cmd\r\n\
     Mac:     double-click itsanas.command (or `sh itsanas.command` in the Terminal)\r\n\
     Linux:   sh itsanas.sh\r\n\
     \r\n\
     With no arguments it opens the setup page, or, once an account is on this key,\r\n\
     runs it in that window: closing the window stops it. With arguments it runs\r\n\
     that command, e.g. `sh itsanas.command status`.\r\n\
     \r\n\
     Your files are in the Fichiers folder, which opens by itself: an ordinary\r\n\
     folder, where you open, add, change and delete files as anywhere else. Your\r\n\
     other machines follow while the window is open. The first start, with the\r\n\
     network, brings the files there: wait until the window says UP TO DATE.\r\n\
     To stop: press Ctrl-C in the window, wait for \"stopped.\", eject the drive.\r\n\
     Two accounts on one drive can run at the same time.\r\n\
     \r\n\
     To update this drive: on a computer with ITSaNAS, Settings, \"USB keys and\r\n\
     drives\", \"Update the drives plugged in\". Without one: when a newer version is\r\n\
     out, this window asks at its next start, press Enter. Your files and your keys\r\n\
     are not touched.\r\n\
     \r\n\
     Your keys live in the home folder next to it, sealed by your passphrase.\r\n\
     Whoever finds this drive can try passphrases offline for as long as they\r\n\
     like: use a long one, and keep your 24 words away from the drive.\r\n\
     \r\n\
     This copy syncs your files and hosts nobody else's: a drive that moves\r\n\
     from house to house is not a safe place for other people's data.\r\n"
        .to_owned()
}

/// The Windows launcher. No parenthesised block: a `)` in an argument
/// would end it. With no arguments: the account on the key, run in this
/// window (`daemon`, which asks its passphrase here), or `setup` when the key
/// holds none yet. Double-clicked, the window closes with the program, so an
/// error would be gone before it is read: it waits for a key. Code 75
/// ([`RESTART_EXIT`](crate::lifecycle::RESTART_EXIT)) asks for another start.
/// The program can replace this very file (`refresh`), which `cmd` reads again
/// by position after each line: so a line that runs it also leaves it.
const CMD: &str = "@echo off\r\n\
    if \"%~1\"==\"\" goto plain\r\n\
    \"%~dp0bin\\itsanas-x86_64-pc-windows-msvc.exe\" --home \"%~dp0home\" %* & goto given\r\n\
    :given\r\n\
    exit /b %errorlevel%\r\n\
    :plain\r\n\
    setlocal\r\n\
    title ITSaNAS - \"%~dp0\"\r\n\
    :again\r\n\
    if exist \"%~dp0home\\keystore.bin\" goto account\r\n\
    \"%~dp0bin\\itsanas-x86_64-pc-windows-msvc.exe\" --home \"%~dp0home\" setup & goto ended\r\n\
    :account\r\n\
    \"%~dp0bin\\itsanas-x86_64-pc-windows-msvc.exe\" --home \"%~dp0home\" daemon --open-folder & goto ended\r\n\
    :ended\r\n\
    set ended=%errorlevel%\r\n\
    if \"%ended%\"==\"0\" exit /b 0\r\n\
    if \"%ended%\"==\"75\" goto again\r\n\
    echo.\r\n\
    echo ITSaNAS stopped: the reason is above. Double-click ITSaNAS.cmd to start it again.\r\n\
    pause\r\n\
    exit /b %ended%\r\n";

/// The Mac and Linux launcher (`itsanas.command`, double-clicked in the
/// Finder, and `itsanas.sh`): picks this computer's program. A key mounted
/// without the right to run programs (FAT32 on Linux, `noexec`) runs a copy
/// from the temporary folder instead. With no arguments: the account on the
/// key in the foreground (`daemon`), or `setup` when the key holds none.
const SH: &str = r#"#!/bin/sh
# ITSaNAS portable: picks the program for this computer, keeps the home on the key.
here=$(cd "$(dirname "$0")" && pwd)
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) b=itsanas-aarch64-apple-darwin ;;
  Darwin-x86_64) b=itsanas-x86_64-apple-darwin ;;
  Linux-x86_64) b=itsanas-x86_64-unknown-linux-gnu ;;
  Linux-aarch64|Linux-arm64) b=itsanas-aarch64-unknown-linux-gnu ;;
  *) echo "ITSaNAS: no program on this key for $(uname -s) $(uname -m)"; exit 1 ;;
esac
exe="$here/bin/$b"
if [ ! -x "$exe" ]; then
  # A fresh private directory: a predictable name in a shared /tmp could be
  # made first by another user, with their program in it.
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/itsanas-portable.XXXXXX") || exit 1
  cp "$exe" "$tmp/$b" && chmod 700 "$tmp/$b" && exe="$tmp/$b" || exit 1
fi
[ $# -eq 0 ] || exec "$exe" --home "$here/home" "$@"
# Ctrl-C stops the program, which takes a moment: wait for it, then end.
trap : INT
while :; do
  if [ -f "$here/home/keystore.bin" ]; then run="daemon --open-folder"; else run=setup; fi
  "$exe" --home "$here/home" $run
  ended=$?
  # 75 asks for another start: an update was installed.
  [ $ended -eq 75 ] || break
done
if [ $ended -ne 0 ]; then
  echo; echo "ITSaNAS stopped: the reason is above."
  # Double-clicked, the window may close with the program.
  if [ -t 0 ]; then printf 'Press Enter to close. '; read -r _; fi
fi
exit $ended
"#;

/// The launchers, by name.
const LAUNCHERS: [(&str, &str); 3] = [
    ("ITSaNAS.cmd", CMD),
    ("itsanas.command", SH),
    ("itsanas.sh", SH),
];

/// The icon of the folder on the drive, beside the launchers.
const ICON: (&str, &[u8]) = (
    "itsanas.ico",
    include_bytes!("../../../docs/assets/itsanas.ico"),
);

/// The file Explorer reads a folder's icon and shown name from.
const FOLDER_LOOK: &str = "desktop.ini";

/// What Explorer shows for the folder: the icon, and the account's name when
/// one is on the drive. A name the directory would not accept is left out: it
/// is read from the drive, and a line break in it would add lines here.
fn folder_look(username: Option<&str>) -> String {
    let name = username
        .filter(|name| itsanas_coord::directory::validate_username(name).is_ok())
        .map_or_else(|| "ITSaNAS".to_owned(), |name| format!("ITSaNAS {name}"));
    format!(
        "[.ShellClassInfo]\r\nIconResource={},0\r\nLocalizedResourceName={name}\r\n",
        ICON.0
    )
}

/// Whose account is in the home on the drive, if one is. Read from a drive
/// that may be hostile: a link (to `/dev/zero`, to a pipe) or a file larger
/// than any configuration is not opened.
fn account_in(home: &Path) -> Option<String> {
    const MAX_CONFIG: u64 = 1024 * 1024;
    let config = Node::config_path(home);
    let meta = std::fs::symlink_metadata(&config).ok()?;
    if !Node::exists(home) || !meta.is_file() || is_reparse(&meta) || meta.len() > MAX_CONFIG {
        return None;
    }
    Config::load(&config).ok().map(|config| config.username)
}

/// Give the folder its icon and its account's name. A `.cmd` file cannot
/// carry an icon, and a shortcut names a drive letter that changes from one
/// computer to the next; a folder's is read from inside it.
///
/// # Errors
///
/// A link at one of the names, or the disk.
pub(crate) fn dress(root: &Path, username: Option<&str>) -> Result<()> {
    no_link(root)?;
    no_link(&root.join(ICON.0))?;
    no_link(&root.join(FOLDER_LOOK))?;
    replace(&root.join(ICON.0), |file| {
        std::io::Write::write_all(file, ICON.1)
    })?;
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const HIDDEN_AND_SYSTEM: u32 = 0x2 | 0x4;
        options.attributes(HIDDEN_AND_SYSTEM);
    }
    replace_with(&root.join(FOLDER_LOOK), &mut options, |file| {
        std::io::Write::write_all(file, folder_look(username).as_bytes())
    })?;
    // Explorer reads `desktop.ini` only in a folder marked read-only, which
    // on a folder means this and stops no write in it. Looks only: a drive
    // that keeps no attributes still has its copy.
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(root).map_err(io(root))?.permissions();
        permissions.set_readonly(true);
        let _ = std::fs::set_permissions(root, permissions);
    }
    Ok(())
}

/// Let the owner run the program or launcher being written.
#[cfg(unix)]
fn executable(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as the Unix one"
)]
const fn executable(_file: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}

/// Write the launchers and the README, over the ones of an older version.
/// `ITSaNAS.cmd` only when `cmd_too` (`refresh::may_replace_cmd`).
fn launchers(root: &Path, cmd_too: bool) -> Result<()> {
    // The layout before every system had its program.
    for old in ["itsanas.exe", "itsanas", "itsanas.copy"] {
        let _ = std::fs::remove_file(root.join(old));
    }

    for (name, text) in LAUNCHERS {
        if name == LAUNCHERS[0].0 && !cmd_too {
            continue;
        }
        // The mode is set through the new file's own handle, before it takes
        // the launcher's name: a chmod by name would follow a link.
        replace(&root.join(name), |file| {
            std::io::Write::write_all(file, text.as_bytes())?;
            executable(file)
        })?;
    }
    replace_text(&root.join("README.txt"), &readme())
}

/// Make (or refresh) the portable copy in `dir`, with the programs of every
/// system of this version's signed release; what to tell the person.
///
/// Refreshing replaces the programs and the launchers, never the home: the
/// keys on the drive are not touched.
///
/// # Errors
///
/// A path that is not a full one, a drive that is not there, or the disk.
pub fn make(dir: &Path) -> Result<String> {
    make_with(dir, |bin| {
        let curl = crate::update::releases();
        crate::update::Updater::of_this_build(&curl)?.release_binaries(bin)
    })
}

/// [`make`], with where the release's programs come from passed in.
pub(crate) fn make_with(
    dir: &Path,
    fetch: impl FnOnce(&Path) -> Result<Vec<String>>,
) -> Result<String> {
    let dir = crate::jobs::check_path(dir).map_err(CliError::Usage)?;
    // A drive letter that is not plugged in gave the system's own words
    // ("the specified path is not found", os error 3): say which.
    if crate::drives::existing_ancestor(&dir).is_none() {
        return Err(CliError::Usage(format!(
            "{} does not exist: no drive or folder there (is the key plugged in, and is \
             this its letter?)",
            dir.display()
        )));
    }
    let root: PathBuf = dir.join(DIR);
    let home = root.join("home");
    let bin = root.join("bin");
    // Nothing is written through a link the drive holds: every name written
    // below is checked, right before the first write.
    no_link(&root)?;
    no_link(&home)?;
    no_link(&home.join(MARKER))?;
    no_links_in(&bin)?;
    for name in LAUNCHERS
        .iter()
        .map(|(name, _)| *name)
        .chain(["README.txt", ICON.0, FOLDER_LOOK])
    {
        no_link(&root.join(name))?;
    }
    std::fs::create_dir_all(&home).map_err(io(&home))?;
    // First: a copy that stops halfway must never leave a program that would
    // host other people's data from a drive that travels.
    replace_text(&home.join(MARKER), "this node hosts nobody: it travels\n")?;

    // Every system's program, so the key starts on any computer, not only
    // on the kind that made it (Nicolas, 2026-10-22). Without the network or
    // a release (a build from source), this one program, and it says so.
    let systems = match fetch(&bin) {
        Ok(names) => {
            refresh::mark(&root, Some(itsanas_release::Version::running()))?;
            format!(
                "every system ({} programs, each checked against the signed release)",
                names.len()
            )
        }
        Err(why) => {
            let me = std::env::current_exe().map_err(io(Path::new("itsanas")))?;
            let name = format!(
                "itsanas-{}{}",
                crate::update::this_target().unwrap_or("this-system"),
                std::env::consts::EXE_SUFFIX
            );
            std::fs::create_dir_all(&bin).map_err(io(&bin))?;
            no_links_in(&bin)?;
            refresh::mark(&root, None)?;
            let mut program = std::fs::File::open(&me).map_err(io(&me))?;
            replace(&bin.join(&name), |file| {
                std::io::copy(&mut program, file)?;
                executable(file)
            })?;
            format!(
                "{} only, because the other systems' programs could not be fetched ({why})",
                system()
            )
        }
    };
    launchers(&root, true)?;
    dress(&root, account_in(&home).as_deref())?;

    let mut said = format!(
        "portable copy written to {} for {systems}: ITSaNAS.cmd on Windows, itsanas.command on \
         a Mac, itsanas.sh on Linux. Its keys will be sealed by your passphrase only, so choose \
         a long one, and it syncs your files without hosting anybody's",
        root.display()
    );
    if let Some(warning) = crate::drives::warning_for(&root, "the portable copy") {
        said = format!("{said}. Note: {warning}");
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: [&str; 5] = [
        "itsanas-x86_64-unknown-linux-gnu",
        "itsanas-aarch64-unknown-linux-gnu",
        "itsanas-x86_64-pc-windows-msvc.exe",
        "itsanas-aarch64-apple-darwin",
        "itsanas-x86_64-apple-darwin",
    ];

    #[allow(clippy::unnecessary_wraps)] // the shape `make_with` takes
    fn served(bin: &Path) -> Result<Vec<String>> {
        std::fs::create_dir_all(bin).expect("bin");
        for name in RELEASE {
            std::fs::write(bin.join(name), name).expect("program");
        }
        Ok(RELEASE.map(str::to_owned).to_vec())
    }

    #[test]
    fn red_team_a_portable_copy_starts_on_every_system_and_hosts_nobody() {
        let drive = tempfile::tempdir().expect("drive");
        let said = make_with(drive.path(), served).expect("made");
        let root = drive.path().join(DIR);
        assert!(said.contains("every system"), "{said}");
        for name in RELEASE {
            assert!(
                root.join("bin").join(name).is_file(),
                "no {name} on the key"
            );
        }
        // Each launcher names the program it starts, for every release target.
        assert!(
            CMD.contains(RELEASE[2]),
            "the Windows launcher starts another program"
        );
        for name in RELEASE.iter().filter(|name| **name != RELEASE[2]) {
            assert!(SH.contains(name), "no launcher picks {name}");
        }
        for launcher in ["ITSaNAS.cmd", "itsanas.command", "itsanas.sh"] {
            let text = std::fs::read_to_string(root.join(launcher)).expect("launcher");
            assert!(text.contains("--home"), "{launcher} names no home: {text}");
        }
        assert!(
            is_portable(&root.join("home")),
            "the home is not client only"
        );
        let readme = std::fs::read_to_string(root.join("README.txt")).expect("readme");
        assert!(
            readme.contains("passphrase") && readme.contains("Mac"),
            "{readme}"
        );

        // Made again, over the old one-system layout: the keys stay, the old
        // program at the root goes.
        let keys = root.join("home").join("keystore");
        std::fs::write(&keys, b"sealed").expect("keys");
        std::fs::write(root.join("itsanas.exe"), b"old layout").expect("old");
        make_with(drive.path(), served).expect("refreshed");
        assert_eq!(std::fs::read(&keys).expect("keys"), b"sealed");
        assert!(
            !root.join("itsanas.exe").exists(),
            "the old layout was left"
        );
    }

    #[test]
    fn without_the_release_the_copy_says_it_serves_this_system_only() {
        let drive = tempfile::tempdir().expect("drive");
        let said =
            make_with(drive.path(), |_| Err(CliError::Usage("offline".to_owned()))).expect("made");
        assert!(said.contains("only") && said.contains("offline"), "{said}");
        let bin = drive.path().join(DIR).join("bin");
        assert_eq!(std::fs::read_dir(bin).expect("bin").count(), 1);
    }

    /// Double-clicked with an account on the key, the launcher runs it in
    /// its window (closing the window stops it); with none, it opens setup.
    /// Run for real through `sh`, with a stand-in program that prints what
    /// it was given. The Windows launcher says the same in its own words.
    #[cfg(unix)]
    #[test]
    fn the_launcher_runs_the_account_on_the_key_or_opens_setup() {
        if !matches!(std::env::consts::OS, "linux" | "macos") {
            return;
        }
        let drive = tempfile::tempdir().expect("drive");
        // The stand-in under every unix name: the launcher asks `uname`, and
        // under an emulator (the ARM CI job runs aarch64 tests in qemu) the
        // `sh` it runs is the host's, which answers x86_64.
        make_with(drive.path(), |bin| {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::create_dir_all(bin).expect("bin");
            let names = [
                "itsanas-x86_64-unknown-linux-gnu",
                "itsanas-aarch64-unknown-linux-gnu",
                "itsanas-aarch64-apple-darwin",
                "itsanas-x86_64-apple-darwin",
            ];
            for name in names {
                let program = bin.join(name);
                std::fs::write(&program, "#!/bin/sh\necho \"$@\"\n").expect("program");
                std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                    .expect("executable");
            }
            Ok(names.iter().map(|name| (*name).to_owned()).collect())
        })
        .expect("made");
        let root = drive.path().join(DIR);
        let launched = || {
            let output = std::process::Command::new("sh")
                .arg(root.join("itsanas.sh"))
                .output()
                .expect("sh");
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        let home = root.join("home");
        assert!(launched().ends_with("/home setup"), "{}", launched());
        std::fs::write(home.join("keystore.bin"), b"sealed").expect("account");
        assert!(
            launched().ends_with("/home daemon --open-folder"),
            "{}",
            launched()
        );

        // Asked to restart (an update was installed), it starts again; on an
        // error it says so and keeps the program's code.
        let twice = concat!(
            "#!/bin/sh\n",
            "n=$(cat \"$2/runs\" 2>/dev/null)\n",
            "echo \"${n}x\" > \"$2/runs\"\n",
            "[ -n \"$n\" ] && exit 3\n",
            "exit 75\n",
        );
        for program in std::fs::read_dir(root.join("bin")).expect("bin").flatten() {
            std::fs::write(program.path(), twice).expect("program");
        }
        let output = std::process::Command::new("sh")
            .arg(root.join("itsanas.sh"))
            .output()
            .expect("sh");
        let runs = std::fs::read_to_string(home.join("runs")).expect("runs");
        assert_eq!(runs.trim(), "xx", "an update's restart was not started");
        assert_eq!(output.status.code(), Some(3));
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("the reason is above"),
            "an error closes the window unsaid"
        );

        assert!(
            CMD.contains("if exist \"%~dp0home\\keystore.bin\" goto account")
                && CMD.contains("--home \"%~dp0home\" daemon --open-folder"),
            "{CMD}"
        );
    }

    /// Double-clicked, `ITSaNAS.cmd` keeps its window when the program fails,
    /// whose reason would otherwise go with it; given a command, it never
    /// waits, so a script is not stuck. Run for real, with a system program
    /// that refuses the arguments as the stand-in.
    #[cfg(windows)]
    #[test]
    fn the_windows_launcher_keeps_its_window_on_an_error() {
        let drive = tempfile::tempdir().expect("drive");
        make_with(drive.path(), |bin| {
            std::fs::create_dir_all(bin).expect("bin");
            let system = std::env::var("SystemRoot").expect("SystemRoot");
            std::fs::copy(
                Path::new(&system).join("System32").join("where.exe"),
                bin.join(RELEASE[2]),
            )
            .expect("program");
            Ok(vec![RELEASE[2].to_owned()])
        })
        .expect("made");
        let run = |args: &[&str]| {
            let output = std::process::Command::new(drive.path().join(DIR).join("ITSaNAS.cmd"))
                .args(args)
                .output()
                .expect("cmd");
            let said = String::from_utf8_lossy(&output.stdout).into_owned();
            (output.status.code(), said.contains("the reason is above"))
        };
        assert_eq!(run(&[]), (Some(2), true), "the window closes on an error");
        assert_eq!(run(&["status"]), (Some(2), false), "a command waits");
    }

    /// Both launchers start the program again on the code it asks that with.
    #[test]
    fn the_launchers_restart_on_the_programs_own_code() {
        let code = crate::lifecycle::RESTART_EXIT;
        assert!(CMD.contains(&format!("==\"{code}\" goto again")), "{CMD}");
        assert!(SH.contains(&format!("-eq {code} ] || break")), "{SH}");
    }

    /// The folder on the drive shows the icon and whose account it is, and
    /// nothing a hostile drive calls its account adds a line (an icon on a
    /// server makes Windows log in to it).
    #[test]
    fn red_team_the_folder_shows_its_account_and_nothing_a_drive_adds() {
        let drive = tempfile::tempdir().expect("drive");
        make_with(drive.path(), served).expect("made");
        let root = drive.path().join(DIR);
        let look = || std::fs::read_to_string(root.join(FOLDER_LOOK)).expect("desktop.ini");
        assert!(look().contains("LocalizedResourceName=ITSaNAS\r\n"));
        assert!(look().contains("IconResource=itsanas.ico,0"));
        assert_eq!(std::fs::read(root.join(ICON.0)).expect("icon"), ICON.1);

        // Made again once an account is there: its name, unless what the drive
        // gives as its configuration is no configuration.
        let home = root.join("home");
        Node::create(&home, "a passphrase", "camille").expect("account");
        make_with(drive.path(), served).expect("refreshed");
        assert!(look().contains("LocalizedResourceName=ITSaNAS camille\r\n"));
        let config = Node::config_path(&home);
        let mut huge = std::fs::read(&config).expect("config");
        huge.resize(2 * 1024 * 1024, b'\n');
        std::fs::write(&config, huge).expect("config");
        assert_eq!(account_in(&home), None, "a config of any size is read");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            let attributes = |path: &Path| std::fs::metadata(path).expect("meta").file_attributes();
            assert_eq!(attributes(&root) & 0x1, 0x1, "Explorer ignores desktop.ini");
            assert_eq!(attributes(&root.join(FOLDER_LOOK)) & 0x6, 0x6);
        }

        let hostile = "x\r\nIconResource=\\\\evil.example\\a.ico";
        dress(&root, Some(hostile)).expect("dressed");
        assert!(!look().contains("evil"), "{}", look());
    }

    /// A HOSTILE KEY: a link planted on it, where the copy writes, would
    /// have it overwrite (or chmod) whatever the link points at -- a
    /// `README.txt` to `~/.bashrc`, an `ITSaNAS` or a `home` to `~`. Each is
    /// refused, and what the link points at is left as it was.
    #[cfg(unix)]
    #[test]
    fn red_team_a_portable_copy_never_writes_through_a_link_on_the_key() {
        use std::os::unix::fs::PermissionsExt as _;
        // Each name, and whether it points at the victim's file or folder.
        for (planted, at_file) in [
            ("ITSaNAS", false),
            ("ITSaNAS/README.txt", true),
            ("ITSaNAS/itsanas.sh", true),
            ("ITSaNAS/ITSaNAS.cmd", true),
            ("ITSaNAS/itsanas.ico", true),
            ("ITSaNAS/desktop.ini", true),
            ("ITSaNAS/home", false),
            ("ITSaNAS/home/portable", true),
            ("ITSaNAS/bin", false),
            ("ITSaNAS/bin/itsanas-x86_64-unknown-linux-gnu.part", true),
        ] {
            let drive = tempfile::tempdir().expect("drive");
            let victim = tempfile::tempdir().expect("victim");
            let bashrc = victim.path().join(".bashrc");
            std::fs::write(&bashrc, "the victim's own").expect("victim file");
            let link = drive.path().join(planted);
            std::fs::create_dir_all(link.parent().expect("parent")).expect("parents");
            let points_at = if at_file {
                bashrc.clone()
            } else {
                victim.path().to_path_buf()
            };
            std::os::unix::fs::symlink(&points_at, &link).expect("link");
            let made = make_with(drive.path(), served);
            assert!(made.is_err(), "{planted} as a link was written through");
            assert_eq!(
                std::fs::read_to_string(&bashrc).expect("victim file"),
                "the victim's own",
                "{planted}: the file the link points at was changed"
            );
            let left: Vec<_> = std::fs::read_dir(victim.path())
                .expect("victim")
                .flatten()
                .map(|entry| entry.file_name())
                .collect();
            assert_eq!(
                left,
                [".bashrc"],
                "{planted}: written into the victim's folder"
            );
            let permissions = std::fs::metadata(&bashrc).expect("meta").permissions();
            assert_ne!(
                permissions.mode() & 0o777,
                0o755,
                "{planted}: the victim's file was made executable"
            );
        }
    }

    #[test]
    fn a_portable_copy_needs_a_full_path() {
        assert!(make(Path::new("relative")).is_err());
    }
}
