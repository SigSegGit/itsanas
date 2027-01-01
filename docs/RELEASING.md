# Releasing ITSaNAS

A release is five binaries and a manifest listing their sizes and hashes,
**signed by Nicolas's release key**. CI builds; Nicolas signs on his PC; the
key never reaches the repository or CI (decided 2026-10-06: a key in GitHub
Actions would let whoever takes the GitHub account push a binary onto every
member's machine).

The manifest format, the verification order and the red-team tests are in
`crates/itsanas-release` (its `lib.rs` header says why each step comes where it
does).

**File names.** Since 0.1.27 every file of a release is named
`ITSaNAS-<version>-<platform>[.<extension>]`, and no other name is published:

| File | For |
|---|---|
| `ITSaNAS-<version>-Android.apk` | a phone, by hand or by its own updater |
| `ITSaNAS-<version>-Windows-Setup.exe` | a PC, by hand (the installer) |
| `ITSaNAS-<version>-Windows-x64.exe` | `get.ps1` and the updater |
| `ITSaNAS-<version>-macOS-AppleSilicon`, `-macOS-Intel` | `get.sh` and the updater |
| `ITSaNAS-<version>-Linux-x64`, `-Linux-ARM64` | `get.sh` and the updater |

The build names each program `itsanas-<target>`; `itsanas-release manifest`
renames it (`release_file_name`), and a manifest naming a file any other way is
refused (`a_release_file_says_the_program_the_platform_and_the_version`). A
portable key still keeps each program as `itsanas-<target>` in its `bin/`.
Releases up to 0.1.26 used `itsanas-<target>` and `itsanas-android-apk` (still
read in their own manifests): a machine on one of them refuses a newer manifest and is installed once more by
hand (decided 2026-12-07). The release notes (`install/release-notes.md`) link
each device's file directly; the signing scripts fill in `{tag}` and
`{version}`.

## Once: the release key (Nicolas)

Double-click `scripts\sign-release.cmd` (or `sh scripts/sign-release.sh`). With
no key yet, it offers to create one:

- it asks a passphrase twice, hidden (12 characters or more);
- it writes the sealed key to `%USERPROFILE%\itsanas-release-key\release-signing.key`
  (`~/itsanas-release-key/` elsewhere; `ITSANAS_RELEASE_KEY` to change it --
  never under `.itsanas*`, which the uninstallers delete);
- it prints the **public key**.

Then, before anything else:

1. copy the key file to a USB stick and put the stick in a drawer;
2. write the passphrase on paper, kept somewhere else than the stick;
3. paste the public key into `RELEASE_KEY` in `crates/itsanas-release/src/lib.rs`
   and update the test `the_release_key_is_pinned_until_nicolas_changes_it_on_purpose`
   in the same pull request. Until then every build says "no release key
   pinned yet" and trusts no download. **Done 2026-10-07**: the key is
   `5b951b5d5df151b4598b11ce2a7ec6599710fbd61897aff013a1645b0bc5101b`.

The file is sealed with the node keystore's own scheme (Argon2id, then
XChaCha20-Poly1305): useless without the passphrase. Losing both copies, or the
passphrase, means nodes can no longer be updated by a signed release until each
is reinstalled by hand. Key rotation is not built: the manifest format has a
`next-key` line and `Trust::learn` can add the key it names, but nothing calls
it, nothing remembers a learned key, and the old key is never dropped. Changing
keys today means pinning the new one in a release and reinstalling by hand any
node that does not take that release.

## Each version (Nicolas)

All of it is one command in PowerShell, `scripts\release.ps1 -Pr <the PR
bumping the version>` (or double-click `scripts\release.cmd` to release `main`
as it is). It lists every commit since the last release, and apart those that touch what builds,
signs or installs one: read them, or whoever can write to `main` ships what they like under
this key. It turns on the PR's auto-merge and waits until GitHub has merged it, updates `main`, tags the
version `Cargo.toml` says, deletes a tag of that version left on another
commit and its draft, waits for the workflow (a job no runner took, as GitHub's Mac runners
sometimes leave one, runs again, three times at most; a job that failed stops
it; the Android application excepted, which the signing PC then builds), then runs `sign-release.ps1`:
the only questions come at the end, after a beep. The steps by hand:

1. Bump `version` under `[workspace.package]` in `Cargo.toml`, merge.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
3. Wait for the **Release** workflow (about 20 minutes). It refuses a tag that
   does not match the workspace version, builds the five targets, and leaves a
   **draft** release with the binaries and `manifest.txt`. Testers see nothing
   yet.
4. Double-click `scripts\sign-release.cmd`. It downloads the draft's binaries
   and runs `itsanas-release check`, which refuses unless every binary matches
   `manifest.txt` and the manifest's version is the tag's, and prints each
   binary's SHA-256. A draft is writable by anyone with write access to the
   repository, and a manifest rewritten together with the binaries passes that
   check: it then downloads what the workflow's run for the tag kept (thirty
   days) and `itsanas-release same-as-built` refuses unless every file of the
   draft, the Windows installer included, is one of them byte for byte. The run is the one of the commit the tag is on, named by
   `-Commit` when `release.ps1` starts it: a tag moved to another commit, before
   or during the signing, stops it. What is signed is compared a second time, with
   the files downloaded again, right before it is published. It then shows the
   draft's version and targets, asks "Sign it and publish it?", asks the passphrase, signs, uploads
   `manifest.txt.sig`, publishes, and says what it published. Keys pressed
   before the question (during `release.ps1`'s wait, or at the previous run's
   "press a key") are dropped first, and an empty answer asks again ("type y
   to sign and publish, n to stop"), three times at most, instead of stopping.

Publishing starts `.github/workflows/image.yml`, which puts the release's two Linux
programs, checked against the signed manifest, in the image a NAS runs
([install/nas](../install/nas/README.md)). If it fails: `gh workflow run image.yml -f
tag=v0.2.0`.

It needs `gh` logged in (`gh auth login`) and Rust (it builds the signing tool
from the checkout, so the code that touches the key is the reviewed code).

**Unattended.** `release.ps1 -Unattended` asks nothing: the passphrase is
read from `ITSANAS_RELEASE_PASSPHRASE`, typed hidden into that PowerShell
window only (never into a profile or a file), and checked against the key file with `itsanas-release check-key`
before anything is tagged. It refuses without `-Commit <the head of main>`: whoever starts it
says which commit they read the changes of. `sign-release.ps1 -Unattended` then signs and
publishes without the question. `keygen` never reads the variable, and an
unattended run with no key file stops: a key is made by hand. Close the
window afterwards; the variable goes with it.

**The Android application** is built by the workflow too, unsigned, and
`sign-release.ps1` signs it with the key only this PC holds. `-Local`, given to
`release.ps1` or `sign-release.ps1`, builds it on this PC instead (about ten
minutes); so does a release whose workflow has none.

5. Last, `sign-release.ps1` runs `scripts\mirror-release.ps1`, which copies
   the published release to the **mirror**: `releases/` on the official
   coordinator's host, over HTTPS, for networks that cannot reach GitHub.
   It reads `ITSANAS_MIRROR` (`<ssh host>:<directory>`) on the signing PC and
   does nothing without it. The directory has GitHub's layout,
   `download/vX.Y.Z/` with every file of the release and
   `latest/download`, a link moved to the new version in one rename once
   every file is there; any web server on the coordinator's host that serves
   it as static files at `/releases/` will do. Run it again by hand
   (`mirror-release.ps1 -Tag vX.Y.Z`) after a failure, or to copy an older
   release.

## Installing a release (testers)

Windows, by clicking: `ITSaNAS-<version>-Windows-Setup.exe` from the release
(Inno Setup, built by `release.yml` around the release's own Windows binary,
byte for byte, so it updates itself like one from `get.ps1`; not code-signed,
so SmartScreen warns once). Or in PowerShell:

    irm https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.ps1 | iex

Linux (x86_64, Raspberry Pi 64-bit) and macOS (Apple silicon, Intel):

    curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh

Each downloads the latest published release for the machine, checks the size
and SHA-256 against the manifest, installs where the build-from-source
installers do (`%LOCALAPPDATA%\Programs\itsanas\bin`, `~/.local/bin`), puts
that on the PATH, and runs `itsanas setup`.

**What that first download trusts:** HTTPS to github.com. The scripts cannot
check an Ed25519 signature with what a fresh machine has, so their hash check
catches a damaged download, not a forged release. Self-update is where the
installed binary checks every later release's signature against the key
compiled into it.

## The coordinator: open, and updating itself

**Before tagging a release that raises `COORD_VERSION`** (`git diff
<last tag> -- crates/itsanas-coord/src/protocol.rs`), rebuild the network's
coordinator from `main` first. A client falls back to `MIN_COORD_VERSION`
when an older coordinator refuses its version
(`red_team_a_coordinator_from_before_the_window_still_answers_an_updated_client`),
but what the new version adds (an email address, for 2) works only once the
coordinator speaks it. The Docker coordinator is rebuilt by the fleet's row U
after a release is published, or by hand:
`docker compose -f install/docker/compose.yml up -d --build` on its checkout.

The network's coordinator admits anybody who installs ITSaNAS (Nicolas,
2026-10-07): `install/coordinator.sh` starts it open, and `--invite-only`
makes a private one.

Or in Docker, with memory, CPU and process limits so it cannot slow the rest
of the machine: [install/docker/README.md](../install/docker/README.md).

### Its self-update

Releases carry the member binary only. On the coordinator's machine,
`sudo sh install/coordinator.sh --auto-update` (run from a git checkout owned
by a normal user) installs a systemd timer that, each night, fast-forwards the
checkout to `origin/main`, rebuilds `itsanas-coordinator` as that user, and
restarts the service only if the binary changed
(`itsanas-coordinator-update.timer`, `journalctl -u itsanas-coordinator-update`).
A build that failed is made up the next night, moved checkout or not. A
checkout set up before that needs the command above once more to have it.
A local commit or a rewritten `main` stops it rather than being merged.
`install/clean.sh` removes the timer with the service.

## What a version brings

After an update people read, once, a few lines of what is new: on the Settings
page, in a window of the phone's app, and behind an entry of the tray's menu.
The text is `crates/itsanas-cli/src/news.txt`, one entry per version, three to
six lines in English, French and Chinese, in everyday words, bundled in the
program. The pull request that bumps the version writes it, or renames the
entry of the coming one to the version released. `scripts/check-news.py`
refuses a version without it: in CI, in `release.ps1` before the tag, and in
the Release workflow before the builds.

## How a node updates itself

A person presses one button: the tray's "ITSaNAS X is ready", or the same on
the Settings page. Both run `itsanas update` apart and follow the note it keeps
in `<home>/update-state` (`update/gesture.rs`). One update works at a time on a
machine. The first start of the new version then brings what surrounds the
program up to date: the Windows task and wrapper, the Mac's application, and
the icon's script on the three systems. `install/get.sh` and `get.ps1`, run over
an older version that has accounts, restart them on the new one
(`itsanas update --installed`) instead of starting the setup.

`itsanas update [--check]`, and the daemon once a day (jittered, a first look
5 to 65 minutes after it starts) under the `updates` setting -- `notify` by
default (log, and "update available: X" in `itsanas status`), `auto`
(installs), `off` (never looks). Setup's "Updates" step and Settings set it;
`updates = "auto"` in an answers file too. In `crates/itsanas-cli/src/update.rs`:

1. no key pinned (`RELEASE_KEY = None`, every build before 2026-10-07):
   says so, fetches nothing;
2. a binary under a cargo `target/` directory, or on a platform no release
   covers, never updates itself;
3. `releases/latest/download/manifest.txt` and `.sig`, from GitHub, or from
   the mirror when GitHub does not answer (HTTPS through `curl`,
   which every supported system ships; the workspace has no HTTP client and
   the signature, not the transport, is what is trusted), verified by
   `itsanas-release`: signature, format, newer than the running version;
4. the running program must be the binary its own version's signed manifest
   lists (`download/vX.Y.Z/manifest.txt`): a source build copied by an
   installer is not, and is never replaced;
5. the binary for this target is downloaded beside the program, checked
   (size, BLAKE3, SHA-256), then put in place by two renames -- the running
   program aside to `.old`, the new one in -- with the first undone if the
   second fails. Never written over: a running file is never modified (#240);
6. `itsanas update` restarts the background service; the daemon under `auto`
   exits with a failure code instead, which its service (the Windows wrapper,
   systemd `Restart=on-failure`, launchd `KeepAlive`) answers by starting the
   new program -- stopping its own service from inside would kill it half way.
   `itsanas update` asks each daemon to exit 75, which the Windows wrapper
   restarts at once (other failures after a pause); a daemon that stopped and
   is not back within a minute has its service started by `update`
   (`ServiceControl::start`), because a wrapper written by an older `setup`,
   which `update` does not rewrite, may still be waiting out a long failure
   pause.

**Not verified:** never run against the real GitHub (no signed release exists
yet; the key is pinned since 2026-10-07); the Windows rename of a running `itsanas.exe` and
the service restarts were never exercised on a real machine.
