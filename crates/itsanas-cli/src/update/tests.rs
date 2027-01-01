//! The self-update against a fake release served from a temporary directory:
//! no network, no real program replaced. Each red-team test checks that the
//! "installed" program is byte for byte what it was.

use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
};

use itsanas_release::{FileEntry, Manifest, ReleaseKey, Trust, Version};

use super::{
    Daily, Fetch, Found, Mirrored, NOTICE_FILE, Updater, aside, curl_command, daily, mirror,
    read_capped, replace, setting_of, this_target,
};
use crate::config::Updates;

const TARGET: &str = "x86_64-unknown-linux-gnu";
const OLD_PROGRAM: &[u8] = b"the program that runs today, release 0.1.0";
const NEW_PROGRAM: &[u8] = b"the program of release 0.2.0, a little longer than the old";

/// Serves `root/<path>` as GitHub would serve `releases/<path>`, and records
/// what was asked.
struct Served {
    root: PathBuf,
    asked: RefCell<Vec<String>>,
}

impl Fetch for Served {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> Result<(), String> {
        self.asked.borrow_mut().push(path.to_owned());
        let from = self.root.join(path);
        let bytes = std::fs::read(&from).map_err(|e| format!("404 {path}: {e}"))?;
        if bytes.len() as u64 > max_bytes {
            return Err(format!("{path} is larger than {max_bytes} bytes"));
        }
        std::fs::write(to, bytes).map_err(|e| e.to_string())
    }
}

/// A machine with release 0.1.0 installed, and a server.
struct World {
    _dir: tempfile::TempDir,
    exe: PathBuf,
    home: PathBuf,
    served: Served,
    key: ReleaseKey,
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let bin = dir.path().join("bin");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::create_dir_all(&home).expect("home");
        let exe = bin.join("itsanas");
        std::fs::write(&exe, OLD_PROGRAM).expect("old program");
        let world = Self {
            exe,
            home,
            served: Served {
                root: dir.path().join("served"),
                asked: RefCell::new(Vec::new()),
            },
            key: ReleaseKey::generate().expect("key"),
            _dir: dir,
        };
        // The running program's own release, which proves it came from one.
        world.publish_as("0.1.0", OLD_PROGRAM, &world.key, false);
        world
    }

    /// Publish `program` as release `v`, signed by `key`; `latest` makes it
    /// the release GitHub calls latest.
    fn publish_as(&self, v: &str, program: &[u8], key: &ReleaseKey, latest: bool) -> Vec<u8> {
        let release = self.served.root.join(format!("download/v{v}"));
        std::fs::create_dir_all(&release).expect("release dir");
        let binary = release.join(itsanas_release::release_file_name(version(v), TARGET));
        std::fs::write(&binary, program).expect("binary");
        let manifest = Manifest {
            version: version(v),
            files: vec![FileEntry::measure(TARGET, &binary).expect("measure")],
            next_key: None,
        };
        let text = manifest.to_text().into_bytes();
        let (_, signature) = key.sign_manifest(&text).expect("sign");
        let mut dirs = vec![release];
        if latest {
            dirs.push(self.served.root.join("latest/download"));
        }
        for dir in dirs {
            std::fs::create_dir_all(&dir).expect("dir");
            std::fs::write(dir.join("manifest.txt"), &text).expect("manifest");
            std::fs::write(dir.join("manifest.txt.sig"), &signature).expect("signature");
        }
        text
    }

    fn publish(&self, v: &str, program: &[u8]) -> Vec<u8> {
        self.publish_as(v, program, &self.key, true)
    }

    fn updater(&self) -> Updater<'_> {
        Updater {
            fetch: &self.served,
            trust: Some(Trust::from_pinned(Some(self.key.public_bytes())).expect("trust")),
            running: version("0.1.0"),
            target: Some(TARGET),
            exe: self.exe.clone(),
        }
    }

    /// The installed program is exactly what it was, nothing set aside, no
    /// download left beside it.
    fn assert_untouched(&self, why: &str) {
        assert_eq!(
            std::fs::read(&self.exe).expect("the program is still there"),
            OLD_PROGRAM,
            "{why}: the running program was replaced by a release that should have been refused"
        );
        assert!(
            !aside(&self.exe).exists(),
            "{why}: the program was moved aside for a refused release"
        );
        let leftovers: Vec<_> = std::fs::read_dir(self.exe.parent().expect("bin"))
            .expect("bin")
            .map(|e| e.expect("entry").file_name())
            .filter(|name| name != "itsanas")
            .collect();
        assert!(
            leftovers.is_empty(),
            "{why}: a refused download was left beside the program: {leftovers:?}"
        );
    }

    /// Check, then install what was found: what `itsanas update` does.
    fn update(&self) -> crate::error::Result<Version> {
        let updater = self.updater();
        match updater.check()? {
            Found::Available(manifest) => updater.install(&manifest),
            other => Err(crate::error::CliError::Usage(format!("found {other:?}"))),
        }
    }
}

fn refusal(result: crate::error::Result<impl std::fmt::Debug>) -> String {
    match result {
        Ok(found) => panic!("accepted ({found:?}) a release that must be refused"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_signed_newer_release_replaces_the_program() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let installed = world
        .update()
        .expect("a newer release signed by the key installs");
    assert_eq!(installed, version("0.2.0"));
    assert_eq!(
        std::fs::read(&world.exe).expect("program"),
        NEW_PROGRAM,
        "the update said it installed and the old program still runs: members never get fixes"
    );
}

#[test]
fn red_team_an_update_signed_by_another_key_is_refused() {
    let world = World::new();
    let stranger = ReleaseKey::generate().expect("key");
    world.publish_as("0.2.0", NEW_PROGRAM, &stranger, true);
    let said = refusal(world.update());
    assert!(
        said.contains("not signed"),
        "whoever can upload to the release page could push a program onto every machine: {said}"
    );
    world.assert_untouched("another key");
}

#[test]
fn red_team_a_modified_manifest_with_a_valid_signature_is_refused() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    // Point the signed manifest at a different binary: same signature file,
    // one line changed.
    let latest = world.served.root.join("latest/download/manifest.txt");
    let text = std::fs::read_to_string(&latest).expect("manifest");
    let evil = b"a different program of exactly the same length as release 0.2.0's";
    let forged = FileEntry {
        target: TARGET.to_owned(),
        name: itsanas_release::release_file_name(version("0.2.0"), TARGET),
        size: evil.len() as u64,
        blake3: *blake3::hash(evil).as_bytes(),
        sha256: [7; 32],
    };
    let changed = Manifest {
        version: version("0.2.0"),
        files: vec![forged],
        next_key: None,
    }
    .to_text();
    assert_ne!(text, changed);
    std::fs::write(&latest, changed).expect("tamper");
    let said = refusal(world.update());
    assert!(
        said.contains("not signed"),
        "a signature that does not cover the bytes read lets anyone rewrite the hashes: {said}"
    );
    world.assert_untouched("modified manifest");
}

#[test]
fn red_team_an_older_release_is_never_installed() {
    let world = World::new();
    world.publish("0.0.9", NEW_PROGRAM);
    assert_eq!(
        world.updater().check().expect("check"),
        Found::UpToDate(version("0.1.0")),
        "an old signed release with a known bug offered as an update could be replayed"
    );
    // And install refuses it on its own, whoever calls it.
    let old =
        Manifest::parse(&String::from_utf8(world.publish("0.0.9", NEW_PROGRAM)).expect("text"))
            .expect("manifest");
    let said = refusal(world.updater().install(&old));
    assert!(
        said.contains("not newer"),
        "a downgrade was installed: {said}"
    );
    world.assert_untouched("downgrade");
}

#[test]
fn red_team_a_download_whose_hash_differs_is_refused() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let binary = world.served.root.join(format!(
        "download/v0.2.0/{}",
        itsanas_release::release_file_name(version("0.2.0"), TARGET)
    ));
    let mut swapped = NEW_PROGRAM.to_vec();
    swapped[0] ^= 1;
    std::fs::write(&binary, swapped).expect("swap");
    let said = refusal(world.update());
    assert!(
        said.contains("not the file that was signed"),
        "a binary swapped on the server after signing would run on every machine: {said}"
    );
    world.assert_untouched("hash mismatch");
}

#[test]
fn red_team_a_truncated_update_is_never_put_in_place() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let binary = world.served.root.join(format!(
        "download/v0.2.0/{}",
        itsanas_release::release_file_name(version("0.2.0"), TARGET)
    ));
    std::fs::write(&binary, &NEW_PROGRAM[..NEW_PROGRAM.len() / 2]).expect("truncate");
    let said = refusal(world.update());
    assert!(
        said.contains("incomplete"),
        "half a program put in place is a machine that no longer starts: {said}"
    );
    world.assert_untouched("truncated");
}

#[test]
fn red_team_a_build_not_installed_from_a_release_never_updates_itself() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    // Built from source: its bytes are not release 0.1.0's.
    std::fs::write(&world.exe, b"built from source by a developer, not 0.1.0").expect("own");
    let said = refusal(world.update());
    assert!(
        said.contains("not installed from a release"),
        "a source build was replaced behind its developer's back: {said}"
    );
    assert_eq!(
        std::fs::read(&world.exe).expect("program"),
        b"built from source by a developer, not 0.1.0"
    );
    // Nor is it told of one: it heard "update available" daily, then was
    // refused (HANDOVER §9).
    assert!(
        matches!(world.updater().check(), Ok(Found::NotFromRelease(_))),
        "a source build was told of an update it will refuse"
    );
    // A release install still hears of it.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    assert!(
        matches!(world.updater().check(), Ok(Found::Available(_))),
        "a program installed from a release was not told of a newer one"
    );

    // And one running from a cargo target/ directory does not even look.
    let in_target = world
        .exe
        .parent()
        .expect("bin")
        .join("target")
        .join("itsanas");
    std::fs::create_dir_all(in_target.parent().expect("dir")).expect("target dir");
    let updater = Updater {
        exe: in_target,
        ..world.updater()
    };
    assert!(
        matches!(updater.check(), Ok(Found::NotFromRelease(_))),
        "a binary in target/ would be replaced by a download while being developed"
    );
}

/// A network that answers the first fetch and drops the rest.
struct Dropping<'a>(&'a Served);

impl Fetch for Dropping<'_> {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> Result<(), String> {
        if path.starts_with("download/v") {
            return Err(format!(
                "could not download {path}: Could not resolve host: github.com"
            ));
        }
        self.0.get(path, to, max_bytes)
    }
}

#[test]
fn red_team_a_network_drop_never_calls_a_release_install_a_source_build() {
    // Rodin, 2026-10-13: the second fetch failing for want of a network made
    // `check` answer "not installed from a release, never updates itself" to
    // a program that was. It must fail the check instead, to be retried.
    // Sabotage: treat every fetch error as "missing".
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let dropping = Dropping(&world.served);
    let updater = Updater {
        fetch: &dropping,
        ..world.updater()
    };
    match updater.check() {
        Err(error) => assert!(error.to_string().contains("could not check"), "{error}"),
        other => panic!("a network drop was reported as {other:?}"),
    }
}

#[test]
fn red_team_a_program_beside_which_nothing_can_be_written_still_hears_of_a_release() {
    // A prefix the daemon's account cannot write: here a file where the
    // scratch directory would go, which fails the same way on every system.
    // The check must still answer; only the install needs the program's disk.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let blocked = world.exe.parent().expect("bin").join(super::SCRATCH);
    std::fs::write(&blocked, b"not a directory").expect("block");
    match world.updater().check() {
        Ok(Found::Available(manifest)) => assert_eq!(manifest.version, version("0.2.0")),
        other => panic!(
            "a program installed where its account cannot write never hears of an update, and logs the failure every day: {other:?}"
        ),
    }
}

/// `updates = auto` on a program its account cannot replace (a `--prefix`
/// like `/usr/local`): the install failed every day, said only in a log, and
/// the person never heard of the release. Told as `notify` tells it now, and
/// `itsanas update` says what to type. Sabotage: auto installs whatever the
/// directory allows.
#[test]
fn red_team_an_auto_update_where_the_program_cannot_be_replaced_is_told_not_failed() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let blocked = world.exe.parent().expect("bin").join(super::SCRATCH);
    std::fs::write(&blocked, b"not a directory").expect("block");
    let updater = world.updater();
    match daily(&world.home, &updater, Updates::Auto) {
        Ok(Daily::Notified(found)) => assert_eq!(found, version("0.2.0")),
        other => panic!(
            "an auto update where the program cannot be replaced is not told to the person: {other:?}"
        ),
    }
    assert!(
        world.home.join(NOTICE_FILE).exists(),
        "the tray is not told a release waits"
    );
    let manifest = match updater.check().expect("check") {
        Found::Available(manifest) => manifest,
        other => panic!("{other:?}"),
    };
    let said = updater
        .install(&manifest)
        .expect_err("installed where nothing can be written")
        .to_string();
    assert!(
        said.contains("sudo itsanas update"),
        "the refusal does not say what to type: {said}"
    );
    std::fs::remove_file(&blocked).expect("unblock");
    world.assert_untouched("a program that cannot be replaced");
}

#[test]
fn without_a_pinned_key_nothing_is_fetched() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let updater = Updater {
        trust: None,
        ..world.updater()
    };
    assert_eq!(updater.check().expect("check"), Found::NoKey);
    assert!(
        world.served.asked.borrow().is_empty(),
        "a build with no key asked the network for releases it cannot trust"
    );
    world.assert_untouched("no key");
}

#[test]
fn red_team_a_failed_swap_puts_the_old_program_back() {
    let world = World::new();
    let new = world.exe.parent().expect("bin").join("itsanas.new");
    std::fs::write(&new, NEW_PROGRAM).expect("new");

    // The second rename (new into place) fails.
    let mut calls = 0;
    let result = replace(
        &world.exe,
        &new,
        &mut |from, to| {
            calls += 1;
            if calls == 2 {
                Err(io::Error::other("disk full"))
            } else {
                std::fs::rename(from, to)
            }
        },
        &mut super::on_disk,
    );
    assert!(result.is_err(), "a failed swap was reported as installed");
    assert_eq!(
        std::fs::read(&world.exe).expect("the program is back"),
        OLD_PROGRAM,
        "a failed swap left no program where the service starts one: the machine is down"
    );
    assert!(!aside(&world.exe).exists());

    // The first rename fails: nothing moves.
    let result = replace(
        &world.exe,
        &new,
        &mut |_, _| Err(io::Error::other("in use")),
        &mut super::on_disk,
    );
    assert!(result.is_err());
    assert_eq!(std::fs::read(&world.exe).expect("program"), OLD_PROGRAM);
}

/// Second audit, 2026-12-26: the new program had the name before the disk had
/// its bytes, and the old one was gone: the power cut left an empty file where
/// the service starts one. Sabotages: do not wait for the bytes; remove the old
/// one before the names are on the disk.
#[test]
fn red_team_the_new_program_is_on_the_disk_before_the_old_one_goes() {
    use std::cell::RefCell;
    let world = World::new();
    let new = world.exe.with_file_name("new");
    std::fs::write(&new, b"the new one").expect("new");
    let old = aside(&world.exe);
    let did = RefCell::new(Vec::new());
    let mut rename = |from: &std::path::Path, to: &std::path::Path| {
        did.borrow_mut().push("rename");
        std::fs::rename(from, to)
    };
    let mut on_disk = |path: &std::path::Path| {
        did.borrow_mut()
            .push(if path.is_dir() { "names" } else { "bytes" });
        assert!(
            !path.is_dir() || old.exists(),
            "the old one is gone already"
        );
        Ok(())
    };
    replace(&world.exe, &new, &mut rename, &mut on_disk).expect("replaced");
    assert_eq!(did.into_inner(), ["bytes", "rename", "rename", "names"]);

    std::fs::write(&new, b"another").expect("new");
    let mut full = |_: &std::path::Path| Err(io::Error::other("disk full"));
    let result = replace(&world.exe, &new, &mut |_, _| panic!("moved"), &mut full);
    assert!(result.is_err());
    assert_eq!(std::fs::read(&world.exe).expect("there"), b"the new one");
}

/// Audit, 2026-12-23: the program set aside last time may still run, as from a
/// key whose copy updated itself, and Windows then lets nothing take its name:
/// the update failed for as long. Sabotage: `replace` with one name.
#[test]
fn red_team_a_program_set_aside_that_still_runs_stops_no_update() {
    let world = World::new();
    // What cannot be deleted, on every system: a folder with something in it.
    std::fs::create_dir_all(aside(&world.exe).join("in use")).expect("still there");
    let new = world.exe.with_file_name("new");
    std::fs::write(&new, b"the new one").expect("new");
    replace(
        &world.exe,
        &new,
        &mut |from, to| std::fs::rename(from, to),
        &mut super::on_disk,
    )
    .expect("replaced");
    assert_eq!(std::fs::read(&world.exe).expect("there"), b"the new one");
    super::forget_the_old_program(&world.exe);
    let left = std::fs::read_dir(world.exe.parent().expect("bin")).expect("bin");
    assert_eq!(
        left.count(),
        2,
        "one set aside under another name stays for ever"
    );
}

#[test]
fn the_daily_look_follows_the_setting() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let updater = world.updater();

    assert_eq!(
        daily(&world.home, &updater, Updates::Off).expect("off"),
        Daily::Off
    );
    assert!(
        world.served.asked.borrow().is_empty(),
        "updates = off still asked GitHub: the member said never look"
    );

    assert_eq!(
        daily(&world.home, &updater, Updates::Notify).expect("notify"),
        Daily::Notified(version("0.2.0"))
    );
    assert_eq!(
        std::fs::read_to_string(world.home.join(NOTICE_FILE)).expect("notice"),
        "0.2.0\n",
        "notify found a release and status would not say so"
    );
    world.assert_untouched("notify must not install");

    assert_eq!(
        daily(&world.home, &updater, Updates::Auto).expect("auto"),
        Daily::Installed(version("0.2.0"))
    );
    assert_eq!(std::fs::read(&world.exe).expect("program"), NEW_PROGRAM);
    assert!(!world.home.join(NOTICE_FILE).exists());
}

/// THE ATTACK: a source that gives an old signed release for the newest: the
/// notice of the one seen the day before went, and the person read that
/// nothing was newer. Sabotage: take it away whatever version it names.
#[test]
fn red_team_an_older_release_served_again_hides_no_newer_one() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let mut updater = world.updater();
    let notified = daily(&world.home, &updater, Updates::Notify).expect("notify");
    assert_eq!(notified, Daily::Notified(version("0.2.0")));
    world.publish("0.0.1", NEW_PROGRAM);
    let again = daily(&world.home, &updater, Updates::Notify).expect("again");
    assert_eq!(again, Daily::Notified(version("0.2.0")));
    // Installed since, by hand.
    updater.running = version("0.2.0");
    daily(&world.home, &updater, Updates::Notify).expect("after");
    assert!(!world.home.join(NOTICE_FILE).exists());
}

/// The target an update downloads is the machine's own: a wrong answer
/// installs a binary that cannot run, or never updates a covered machine.
/// Checked against the standard library's own reading of the platform, on
/// each system CI runs (Linux, Windows and macOS).
#[test]
fn this_target_names_the_machine_it_runs_on() {
    let expected = match (std::env::consts::ARCH, std::env::consts::OS) {
        ("x86_64", "linux") if cfg!(target_env = "gnu") => Some("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") if cfg!(target_env = "gnu") => Some("aarch64-unknown-linux-gnu"),
        ("x86_64", "windows") if cfg!(target_env = "msvc") => Some("x86_64-pc-windows-msvc"),
        ("aarch64", "macos") => Some("aarch64-apple-darwin"),
        ("x86_64", "macos") => Some("x86_64-apple-darwin"),
        _ => None,
    };
    assert_eq!(
        this_target(),
        expected,
        "this machine would download another platform's binary, or none"
    );
}

/// A download goes only over HTTPS, redirects included, capped in size, to
/// this project's releases: a redirect to plain HTTP, or a path that leaves
/// the release, would let someone on the network choose what is installed.
#[test]
fn red_team_the_download_command_is_https_only_capped_and_under_the_releases() {
    let command = curl_command(
        super::RELEASES,
        "/latest/download/manifest.txt",
        Path::new("out"),
        65_536,
    );
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let after = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
            .cloned()
    };
    assert_eq!(
        after("--proto").as_deref(),
        Some("=https"),
        "plain HTTP allowed: {args:?}"
    );
    assert_eq!(
        after("--proto-redir").as_deref(),
        Some("=https"),
        "a redirect to plain HTTP allowed: {args:?}"
    );
    assert_eq!(
        after("--max-filesize").as_deref(),
        Some("65536"),
        "no size cap: {args:?}"
    );
    let url = args.last().expect("a URL");
    assert!(
        url.starts_with(super::RELEASES) && !url[super::RELEASES.len()..].starts_with('/'),
        "the URL leaves this project's releases: {url}"
    );
}

/// A source nothing answers at: GitHub from a network that blocks it.
struct Unreachable;

impl Fetch for Unreachable {
    fn get(&self, path: &str, _to: &Path, _max_bytes: u64) -> Result<(), String> {
        Err(format!(
            "could not download {path}: Failed to connect to github.com port 443"
        ))
    }
}

/// A source serving `World`'s files as they are, so a test can hand it to a
/// [`Mirrored`] that owns its sources.
struct Folder(PathBuf);

impl Fetch for Folder {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> Result<(), String> {
        Served {
            root: self.0.clone(),
            asked: RefCell::new(Vec::new()),
        }
        .get(path, to, max_bytes)
    }
}

#[test]
fn red_team_a_machine_that_cannot_reach_github_updates_from_the_mirror() {
    // A phone or a machine in China: GitHub never answers, the coordinator's
    // host does. With GitHub as the only source it never heard of a release.
    // Sabotage: `Mirrored::get` tries only its first source.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let sources = Mirrored::new(vec![
        Box::new(Unreachable),
        Box::new(Folder(world.served.root.clone())),
    ]);
    let updater = Updater {
        fetch: &sources,
        ..world.updater()
    };
    let manifest = match updater.check() {
        Ok(Found::Available(manifest)) => manifest,
        other => panic!("GitHub unreachable left this machine on its old release: {other:?}"),
    };
    updater
        .install(&manifest)
        .expect("installed from the mirror");
    assert_eq!(
        std::fs::read(&world.exe).expect("program"),
        NEW_PROGRAM,
        "the mirror's signed release was not installed"
    );
}

#[test]
fn red_team_a_mirror_without_an_old_release_does_not_call_a_release_install_a_source_build() {
    // GitHub unreachable, and the mirror began after this machine's release:
    // it answers 404 for `download/v0.1.0`. That is not "no such release",
    // and `check` must fail to be retried, never say "never updates itself".
    // Sabotage: return the 404s whenever there is one.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let mirror_root = world.served.root.join("../mirror");
    std::fs::create_dir_all(mirror_root.join("latest")).expect("mirror");
    copy_dir(
        &world.served.root.join("latest/download"),
        &mirror_root.join("latest/download"),
    );
    let sources = Mirrored::new(vec![Box::new(Unreachable), Box::new(Folder(mirror_root))]);
    let updater = Updater {
        fetch: &sources,
        ..world.updater()
    };
    match updater.check() {
        Err(error) => assert!(error.to_string().contains("could not check"), "{error}"),
        other => panic!("a mirror's missing old release was reported as {other:?}"),
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("entry");
        std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
    }
}

/// The phone asks the same two places in the same order: GitHub, then the
/// coordinator's host. A phone that only knows GitHub never updates in China.
#[test]
fn the_phone_asks_github_then_the_same_mirror_as_the_desktop() {
    let kotlin = include_str!("../../../../android/app/src/main/java/fr/ngas/itsanas/Updater.kt");
    let github = format!("\"{}latest/download\"", super::RELEASES);
    let mirror = format!("\"{}latest/download\"", mirror());
    let (Some(first), Some(second)) = (kotlin.find(&github), kotlin.find(&mirror)) else {
        panic!("Updater.kt must name {github} and {mirror}");
    };
    assert!(first < second, "Updater.kt must ask GitHub first");
    assert!(mirror.starts_with("\"https://") && !mirror.contains(":9898"));
}

/// A file at the download path larger than the cap is refused, not read whole.
#[test]
fn a_downloaded_file_over_the_cap_is_refused_not_read_whole() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("manifest.txt");
    std::fs::write(&file, vec![b'x'; 100]).expect("write");
    assert!(read_capped(&file, 100).is_ok());
    assert!(
        read_capped(&file, 99).is_err(),
        "a file over the cap was read whole"
    );
}

/// A stand-in for a node's background service: whether it is installed,
/// whether starting it works, and what was asked of it.
struct Service {
    installed: bool,
    starts: bool,
    calls: RefCell<Vec<&'static str>>,
}

impl Service {
    fn new(installed: bool, starts: bool) -> Self {
        Self {
            installed,
            starts,
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl crate::setup::ServiceControl for Service {
    fn passphrase_file(&self) -> PathBuf {
        PathBuf::from("/nowhere/passphrase")
    }
    fn installed(&self) -> bool {
        self.installed
    }
    fn install(&self, _: bool) -> crate::error::Result<String> {
        self.calls.borrow_mut().push("install");
        Ok(String::new())
    }
    fn start(&self) -> crate::error::Result<()> {
        self.calls.borrow_mut().push("start");
        if self.starts {
            Ok(())
        } else {
            Err(crate::error::CliError::Usage("schtasks said no".to_owned()))
        }
    }
    fn stop(&self) -> crate::error::Result<()> {
        self.calls.borrow_mut().push("stop");
        Ok(())
    }
    fn set_autostart(&self, _: bool) -> crate::error::Result<()> {
        self.calls.borrow_mut().push("autostart");
        Ok(())
    }
    fn log_hint(&self) -> String {
        "the daemon log".to_owned()
    }
}

/// `itsanas update` left one of three laptop daemons stopped (hand test,
/// 2026-10-22). A daemon that stops for the restart and that nothing starts
/// again has its service started by `update`, which says so; every other
/// outcome leaves the service alone. Sabotage: answer `StoppedOnly` with the
/// old "start it with signin" line and no `start()` -- this goes red.
#[test]
fn red_team_a_node_left_stopped_by_an_update_has_its_service_started() {
    use crate::lifecycle::Restarted;
    let home = Path::new("/home/n/.itsanas-test");
    let line = |outcome, service: &Service, back: bool| {
        let mut asked = 0;
        let said = super::restart_line("test", home, "0.1.11", outcome, service, &mut || {
            asked += 1;
            back
        });
        (said, asked)
    };

    let service = Service::new(true, true);
    let (said, asked) = line(Restarted::StoppedOnly, &service, true);
    assert_eq!(*service.calls.borrow(), ["start"], "{said}");
    assert_eq!(asked, 1, "the comeback is watched after the start");
    assert!(said.starts_with("test: restarted on 0.1.11"), "{said}");
    assert!(
        said.contains("started the service"),
        "it says it did: {said}"
    );

    let (said, _) = line(Restarted::StoppedOnly, &Service::new(true, true), false);
    assert!(
        said.contains("has not come back") && said.contains("the daemon log"),
        "{said}"
    );
    assert!(said.contains("signin"), "{said}");

    let refusing = Service::new(true, false);
    let (said, asked) = line(Restarted::StoppedOnly, &refusing, true);
    assert_eq!(*refusing.calls.borrow(), ["start"]);
    assert_eq!(asked, 0, "a start that failed is not waited for");
    assert!(
        said.contains("could not be started (schtasks said no)") && said.contains("signin"),
        "{said}"
    );

    let absent = Service::new(false, true);
    let (said, _) = line(Restarted::StoppedOnly, &absent, true);
    assert!(absent.calls.borrow().is_empty(), "no service to start");
    assert!(said.contains("signin"), "{said}");

    for (outcome, starts_with) in [
        (Restarted::Yes, "test: restarted on 0.1.11"),
        (Restarted::WasNotRunning, "test: not running"),
        (Restarted::No, "test: still running the old version"),
    ] {
        let service = Service::new(true, true);
        let (said, asked) = line(outcome, &service, true);
        assert!(
            service.calls.borrow().is_empty() && asked == 0,
            "{outcome:?} touched the service: {said}"
        );
        assert!(said.starts_with(starts_with), "{outcome:?}: {said}");
    }
}

/// `copy-to-key` asks how much room the programs take before it writes one:
/// the signed manifest's sizes, added up, and nothing from a manifest
/// another key signed.
#[test]
fn the_release_size_is_the_signed_manifests_sum() {
    let world = World::new();
    assert_eq!(
        world.updater().release_bytes().expect("size"),
        OLD_PROGRAM.len() as u64
    );
    let stranger = ReleaseKey::generate().expect("key");
    world.publish_as("0.1.0", NEW_PROGRAM, &stranger, false);
    assert!(world.updater().release_bytes().is_err());
}

/// The fleet's containers looked for a release every day, with no curl to
/// look with, and logged a failure each time: their version is their image's.
/// The image says `ITSANAS_UPDATES=off`, which wins over the node's own
/// setting; a word that is not a setting changes nothing. Sabotage: the
/// environment ignored.
#[test]
fn the_environment_turns_the_daily_look_off_in_a_container() {
    let auto = || Ok(Updates::Auto);
    assert_eq!(setting_of(Some("off"), auto(), false), Updates::Off);
    assert_eq!(setting_of(None, auto(), false), Updates::Auto);
    // A drive's copy offers it at its next start instead of installing one
    // program of five under a window.
    assert_eq!(setting_of(None, auto(), true), Updates::Notify);
    assert_eq!(setting_of(Some("off"), auto(), true), Updates::Off);
    assert_eq!(setting_of(Some("sometimes"), auto(), false), Updates::Auto);
    assert_eq!(
        setting_of(
            None,
            Err(itsanas_node::NodeError::Config("unreadable".to_owned())),
            false
        ),
        Updates::Notify,
        "an unreadable configuration no longer falls back to the default"
    );
}

/// On a NAS the program is the image's: `itsanas update` there would be undone
/// by the next start, so what is said is to pull the image. Sabotage: one
/// sentence for both.
#[test]
fn a_container_is_told_to_pull_its_image_not_to_update_itself() {
    assert!(super::how(true).contains("image"));
    assert!(!super::how(true).contains("itsanas update"));
    assert!(super::how(false).contains("itsanas update"));
}

/// A portable key keeps each system's program under `itsanas-<target>`, the
/// name its launchers pick, whatever the release calls the file
/// (`ITSaNAS-<version>-<platform>` since 0.1.27). Sabotage: keep
/// `entry.name` in `release_binaries` -- the launchers then find nothing.
#[test]
fn a_key_keeps_each_program_under_the_name_its_launchers_pick() {
    let world = World::new();
    let key = tempfile::tempdir().expect("key");
    let names = world
        .updater()
        .release_binaries(key.path())
        .expect("the running release's programs");
    let local = itsanas_release::program_name(TARGET);
    assert_eq!(names, std::slice::from_ref(&local));
    assert_eq!(
        std::fs::read(key.path().join(&local)).expect("the program under its own name"),
        OLD_PROGRAM
    );
    assert_eq!(std::fs::read_dir(key.path()).expect("key").count(), 1);
}

/// A key pulled out once "written" was said held empty programs beside a
/// VERSION that vouched for them. Each program is on the key before it has its
/// name, and the names before the end. Sabotage: rename without waiting.
#[test]
fn red_team_a_keys_programs_are_on_it_before_they_are_said_written() {
    let world = World::new();
    let key = tempfile::tempdir().expect("key");
    super::ON_DISK.take();
    world
        .updater()
        .release_binaries(key.path())
        .expect("programs");
    let local = itsanas_release::program_name(TARGET);
    assert_eq!(
        super::ON_DISK.take(),
        [
            key.path().join(format!("{local}.part")),
            key.path().to_owned()
        ]
    );
}

/// What every unit test fetches from is a closed local port, whatever is
/// published: the latest manifest, which a real release server always has,
/// does not arrive. Sabotage: `releases()` on the real server.
#[test]
fn unit_tests_reach_no_release_server_whatever_is_published() {
    let dir = tempfile::tempdir().expect("tempdir");
    let got = Fetch::get(
        &super::releases(),
        "latest/download/manifest.txt",
        &dir.path().join("manifest.txt"),
        1 << 20,
    );
    assert!(got.is_err(), "a unit test fetched the published manifest");
}

mod pressed;
