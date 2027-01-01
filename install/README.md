# Installing ITSaNAS

One script per system. Each one checks the machine before it changes anything,
says what it is doing, and can be run twice without harm.

| System | Script | Tested on |
| --- | --- | --- |
| Linux, including Raspberry Pi and the Freebox VM | [`linux.sh`](linux.sh) | Ubuntu **x86-64** from a checkout; Ubuntu 26.04 **aarch64** on a Freebox Delta VM through the `curl \| sh` one-liner, on a machine with no compiler and no Rust on it; and **a Raspberry Pi 4B on an SSD**, the same way. All three ended in a real store-and-read-back, and on both ARM machines the whole test suite then passed natively — on the Pi including the three `#[ignore]`d tests. This row used to end "never on a Raspberry Pi, which has a tenth of that VM's memory": both halves were wrong by then, the Pi having 3.8 GB against the VM's 11 GB, and the sentence survived because nothing checks a claim written in prose |
| Windows 10 and 11 | [`windows.ps1`](windows.ps1) | Windows 11, PowerShell 5.1, **full run, twice**: built, installed, stored and read back a file, and on 2026-09-06 created the account `sigseg42`, joined the Raspberry Pi's coordinator, and exchanged data with a second account on another machine in both directions. The second run is what found the bug below |
| macOS, Apple silicon and Intel | [`macos.sh`](macos.sh) | macOS 26.5.2 **Apple silicon**, in CI on every push: built, installed, and stored and returned a file natively on arm64. Never on Intel |
| Android, through Termux | [`android-termux.sh`](android-termux.sh) | **not yet run on a phone**; refuses correctly outside Termux and under `--check` |
| Android, as an app | [`android.md`](android.md), built by `scripts/build-apk.sh` | runs on phones and, in CI, on an Android 15 emulator through its interface (`scripts/android-e2e.sh`) |
| Any Linux, from nothing to a running member | [`provision.sh`](provision.sh) | **Run end to end on a freshly imaged Raspberry Pi 4B (Debian 13, SSD) on 2026-09-01**, and again on the Freebox VM to create a second account by invitation. From a machine with no compiler: toolchain, build, install, account, pledge, synced folder, coordinator, registration, systemd unit, and a smoke test that stores and returns a file. Run twice on the same machine to check it changes nothing. Three faults it had are in the git log — the service branch was unreachable, the idempotence guard could not tell "no node" from "node busy", and `systemctl --user` failed in the detached context a reinstall script actually runs in. All three needed a machine it had already succeeded on |
| Windows, from nothing to a running member | [`provision.ps1`](provision.ps1) | **Run on Windows 11 on 2026-09-06**: refuses without a passphrase and without a username, and its idempotent path was exercised against an already-provisioned node. It is the Windows half of `provision.sh` and carries the same three corrections — the passphrase from the environment only, the secret file locked down before the secret goes in, and idempotence decided by looking for the keystore rather than by asking a program that cannot tell "no node" from "node busy" |
| A NAS, or anything that runs containers | [`nas/`](nas/README.md): an image made from the signed release, and one compose file | `scripts/nas-image.sh` in CI on Ubuntu, and by hand on a Raspberry Pi 4 on 2027-01-01. Not yet on a NAS of any maker |
| A coordinator on a machine with a public address | [`coordinator.sh`](coordinator.sh) | **Run for real twice**: on the Freebox VM (2026-09-01, service enabled at boot, admitted the first member) and on the Raspberry Pi (2026-09-01, `--check` first, then `--admit-first`, which founded the account `nicolas` and then admitted `voisin` on an invitation). `--check` also exercised on Linux with a busy port and a missing binary |

That last column is the point of this table. Say plainly which of these has been
executed on the system it claims to install, because an installer nobody has run
is a hypothesis with a shebang.

Every installer for a member node now ends by proving its own work: it creates
an account, checks the recovery phrase is still 24 words, stores a file across
several chunks and reads it back byte for byte. On Linux, macOS and Termux that
is `scripts/smoke.sh`, which also runs `doctor`; Windows has no `sh`, so the
same steps are written out in `windows.ps1`. The coordinator is the exception
and stays a `--version` check, because it has no store to exercise -- it holds
addresses and sealed blobs it cannot open.

What that replaced was a final `itsanas --version`, which proves the kernel can
execute the file and nothing else. On a Pi or a phone the difference is the whole question, so the answer
arrives on the machine rather than being inferred from a laptop. Skip it with
`--no-smoke` if you need the install regardless.

## For testers: no compiler needed

A phone or a Windows PC installs from the file of the latest release whose
name says its platform: `ITSaNAS-<version>-Android.apk` or
`ITSaNAS-<version>-Windows-Setup.exe` (the README's "Install" table). Each release
says the same per device: `install/release-notes.md` is its text, published by
`scripts/sign-release.ps1` and `scripts/sign-release.sh`.

One line installs the latest signed release and starts `itsanas setup`:

```powershell
irm https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.ps1 | iex
```

```sh
curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh
```

`install/get.ps1` (options `-Prefix`, `-NoSetup`, `-NoPath`, `-Clean`) and
`install/get.sh` (POSIX sh; `--prefix`, `--no-setup`, `--yes`, `--clean`) find
the latest *published* release through the GitHub API, download `manifest.txt`
and the binary for this platform, check its size and SHA-256 against the
manifest, install it where `windows.ps1` / `linux.sh` / `macos.sh` put it by
renaming over the old one (never writing into a running binary, #240), add it
to PATH, then run `itsanas setup`. **Trust, honestly:** HTTPS from GitHub is
the trust root of this first download, and only of it (every later one is
checked against the release key by the installed binary, below); the SHA-256 check
catches a truncated or damaged file, not a forged release. See
[docs/RELEASING.md](../docs/RELEASING.md).

**After that, it updates itself.** `itsanas update` (or the daemon once a day
with `updates = auto`; `notify`, the default, only shows "update available" in
`itsanas status`) checks every later release's manifest signature against the
key compiled into the binary, refuses an older or equal version, checks the
download's size, BLAKE3 and SHA-256, and replaces the program by renaming it
aside (`itsanas.exe.old` on Windows, removed at the next start), then restarts
the service (every node on the machine, by asking each daemon to exit with code 75, which the Windows wrapper loop, systemd `Restart=on-failure` and launchd `SuccessfulExit=false` all restart). A binary built from source never updates itself.

## A test bed, in one command per machine

To *see* it work across your own machines, with a throwaway account that
leaves any real one alone: [`testbed.sh`](testbed.sh) (Linux, Pi, VM, macOS)
and [`testbed.ps1`](testbed.ps1) (Windows). Each one installs or updates,
creates or joins the account `essai` (instance `essai`, folder
`~/ITSaNAS-essai`, 10G pledged, 3G kept), starts the daemon (on macOS a
LaunchAgent of its own, `net.itsanas.essai`, which `--clean` removes), drops `bonjour-depuis-<machine>.txt` and a 50 MB file
into the folder, and ends with a table where every line is OK or FAIL plus the
fix:

```sh
sh install/testbed.sh --coordinator HOST:PORT --coordinator-device ID --invite CODE   # the first machine
sh install/testbed.sh --coordinator HOST:PORT --coordinator-device ID                 # every other one: asks for the 24 words
sh install/testbed.sh --coordinator HOST:PORT --coordinator-device ID --phrase-file F # unattended (SSH): words from your mode-600 file, which stays
sh install/testbed.sh status                                                          # any time; changes nothing
```

```powershell
powershell -ExecutionPolicy Bypass -File install\testbed.ps1 -Coordinator HOST:PORT -CoordinatorDevice ID [-Invite CODE | -PhraseFile F]
powershell -ExecutionPolicy Bypass -File install\testbed.ps1 -Status
```

It works when the table says so: the other machines' `bonjour` files have
arrived, and at least one of their 50 MB files is there whole (a greeting
proves a path; a complete 50 MB file proves it carries data). `--fresh` (`-Fresh`) starts over and **archives** the earlier bed to
`~/itsanas-archive-DATE/`; `--clean` (`-Clean`) removes it through the usual
uninstaller. The passphrase is drawn at random per machine and kept only where
the service reads it; the 24 words are typed at a hidden prompt, never on a
command line (or read from `--phrase-file`, which the script never deletes).
The bed is one more instance, so it takes the next free port (9798, 9799...):
a firewall or a router forward that names only the real account's port keeps
it off the network, and nothing here opens one.

**Away from home** a machine syncs only with one reachable from outside. Since
2026-10-07 the daemon asks the box to open its port by UPnP and announces the
box's public address by itself; where the box refuses, a machine that stays at
home needs a port forwarded on the box and
`--announce PUBLICNAME:PORT` (`-Announce`), the port as seen from outside.
Machines that move announce nothing; they call out. Without it the bed works
on the home network only -- how it was first deployed on 2026-10-06, and why
the laptop, away that day, received nothing until the Pi and the VM announced.

Android has no script: install the APK and restore `essai` from
the 24 words in the app. **Run on the Pi, the VM and Windows on 2026-10-06; never on a Mac** (HANDOVER §8 0r);
`check-installers.sh` checks, in a throwaway home, that a real account is left
untouched and an earlier bed is archived.

## From nothing to a running node, in one command

`linux.sh` compiles and installs. It touches no keys, creates no account and
writes no secret — deliberately. Getting from *installed* to *a member of
something* was five more commands in an order nobody had written down, half of
them needing values from another machine.

[`provision.sh`](provision.sh) is that order, written down:

```sh
curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/provision.sh |
  ITSANAS_PASSPHRASE='...' sh -s -- \
    --username nicolas --pledge 100G --keep 10G --folder ~/Sync \
    --coordinator 192.168.1.11:9898 --coordinator-device <its id>
```

On Windows the same thing, with the same flags under PowerShell names:

```powershell
$env:ITSANAS_PASSPHRASE = 'a long one you have written down'
powershell -ExecutionPolicy Bypass -File install\provision.ps1 `
  -Username nicolas -Pledge 100G -Keep 10G -Folder "$env:USERPROFILE\ITSaNAS-Cloud" `
  -Coordinator 192.168.1.10:9898 -CoordinatorDevice <its-id> -Invite <code>
```

It ends by registering a scheduled task that starts the daemon at logon, which
needs the passphrase in a file only your account can read. `-NoTask` skips that
and leaves you to run `itsanas daemon` yourself.

For a new account the passphrase is 6 to 128 characters, and a shorter one is
refused before anything is built; a node already there keeps the one it has.

It installs, creates or restores the account, sets the pledge and the folder,
pins and registers with the coordinator, writes the passphrase where systemd can
read it, enables the service, and finishes by storing a file and reading it back.
Run it twice and the second run changes nothing — `itsanas init` refuses to
overwrite an existing node, which is what makes that safe.

**It handles the passphrase, and that is why it is a separate script.** A daemon
cannot be prompted, so the passphrase goes into
`~/.config/itsanas/environment` with mode 600, and anything running as you can
read that file. That is the trade a background service makes. It belongs in a
script you read before running rather than in an installer's last step.

For a second machine on the same account, add `--phrase-file` with the
twenty-four words in it, and `--invite` if the coordinator admits by invitation.

**Not a container**, and the reasoning is in
[docs/PORTING.md](../docs/PORTING.md) §3b. The short version: for "one service
must not take the machine down with it" a container and a systemd unit are the
same mechanism, and the reproducibility a container would add needs a published
image, which does not exist — so on ARM you would build it on the Pi, for
exactly what building the binary costs. This script is the reproducible artefact
instead.

## Linux, Raspberry Pi, the Freebox VM

One line, on a machine with nothing on it:

```sh
curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/linux.sh | sh
```

It clones, builds, installs, writes a systemd user unit, and then stores a file
and reads it back to prove the result works on that machine. Or from a checkout
you already have:

```sh
sh install/linux.sh
```

Or look at the machine without changing anything:

```sh
sh install/linux.sh --no-build
```

That one line had been printed at the top of `linux.sh` since the day it was
written and had never been run. It was broken twice over: the URL was a
placeholder, and under a pipe **stdin is the script**, so the first prompt would
have eaten the lines the shell had not executed yet. Both are fixed and the
line above is what was actually run.

It refuses rather than guesses when it matters:

- **32-bit ARM.** A Pi 3 or 4 running a 32-bit Raspberry Pi OS is 64-bit
  hardware with the wrong image. It says so and how to fix it, rather than
  building for an hour and failing at the link.
- **Not enough memory.** `cargo build --release` peaks near 1.5 GB. On a 1 GB Pi
  with no swap, rustc is killed by the OOM reaper and cargo reports `signal: 9`
  or a linker error that has nothing to do with the cause. The script measures
  RAM plus swap first and prints the `dphys-swapfile` commands.
- **A missing C compiler.** blake3 assembles NEON code on aarch64 through `cc`,
  and its build script fails with "failed to find tool", which nobody connects
  to `build-essential`.

It installs a **systemd user unit**, not a system one: the daemon needs the
passphrase that unlocks the keystore and writes into the user's home. Running it
as root would put the keys where the user cannot read them and give a storage
daemon privileges it has no use for. On a headless Pi you also want
`sudo loginctl enable-linger <user>`, or the daemon stops when you log out — the
script checks and tells you.

## Windows

```powershell
powershell -ExecutionPolicy Bypass -File install\windows.ps1
```

`-ExecutionPolicy Bypass` on that one command, rather than the script changing
your policy permanently. An installer that loosens a security setting to run
itself is teaching a habit worth not having.

The check that matters here is the **linker**. Rust on Windows links with
Microsoft's `link.exe`, which does not ship with Windows and is not part of
Rust. Without it the build runs for twenty minutes and then fails with
``linker `link.exe` not found`` — which reads like a Rust problem and sends
people to reinstall Rust. The script looks for the Build Tools with `vswhere`
before starting, and prints the `winget` line if they are absent.

It does **not** register a scheduled task automatically. The daemon needs a
passphrase, and storing one in your registry hive where anything running as you
can read it is a decision to make on purpose. The script prints the two commands
and says what the trade is.

## macOS

```sh
sh install/macos.sh
```

Run on a real Apple-silicon Mac on 2026-10-05 (tools and Rust probably
already there) and in CI on every push. It handles the things that differ — the
Xcode command line tools that a fresh Mac lacks, which it triggers and then
waits for (at most an hour) so a fresh Mac is one command; Rosetta making an
Apple-silicon machine claim to be x86_64; a LaunchAgent instead of a systemd
unit; and `~/.local/bin`, which is on nobody's PATH on a Mac.

**The PATH.** `macos.sh` and `linux.sh` offer to add one line to the login
profile (`~/.zprofile` for zsh, `~/.bash_profile` or `~/.profile` otherwise),
ending in `# added by the ITSaNAS installer`, and do it under `--yes`. A second
run adds nothing, a Debian `~/.profile` that already covers `~/.local/bin` is
left alone, and `clean.sh --yes` removes that line and nothing else.
`check-installers.sh` runs all of this in a throwaway HOME.

The LaunchAgent is written and deliberately **not loaded**: same reason as
Windows. Everything in `~/Library/LaunchAgents` is readable by anything running
as you.

## A coordinator, on the machine with the public address

A different role, so a different script:

```sh
sudo sh install/coordinator.sh
```

A coordinator is a notice board. It holds usernames, device addresses and
sealed escrow blobs it cannot open — no file data, no user keys, nothing it can
read. It erases a device's address after thirty days of silence, as it starts and
once a day. If it disappears, members keep syncing with the peers they already
know; they simply cannot find new ones.

That is why its setup differs from a member node's in three ways, and the script
does all three:

- **A system service under its own user.** It is the only machine in a fleet a
  stranger can reach unprompted, so it owns nothing but its own state directory
  and gets a systemd sandbox to match. A member node's daemon holds your keys
  and runs as you; this one holds nothing and must not.
- **`--invite-only` from the start.** Otherwise "who is a member" means "anyone
  who can open a socket". The script prints what to do about the first member,
  which needs `--admit-first` once because an invitation to admit them would
  have no author.
- **It prints its device id.** Members pin it: a coordinator supplies addresses
  and is never trusted to say who lives at one.

It needs no passphrase, which is what lets it be a system service at all. It
holds only its own device key.

Before running it, check the machine can actually be reached:

```sh
sh install/coordinator.sh --check
```

That looks at whether the port is free and whether any of this machine's
addresses is routable, and says what to forward if not — on a Freebox that is
Paramètres > Gestion des ports.

Run it again to change a flag — dropping `--admit-first` once the first member
is in is the usual one. It finds the binary it installed last time at
`/usr/local/bin/itsanas-coordinator` and leaves it where it is; pass `--binary`
to install a newer build over it.

### Operating the coordinator without a password

Upgrading and restarting a coordinator needs root, and an agent working on the
fleet over SSH must never be given a password to type. `install/sudoers-itsanas`
is the rule that removes the need: it lets the fleet's user run **nine fixed
commands** as root and nothing else. Installed on the Pi and the VM on
2026-09-17. On a new machine, once, with a password (change `itsanas` in the
file first to the user that runs the coordinator):

```sh
sudo install -m 0440 -o root -g root install/sudoers-itsanas /etc/sudoers.d/itsanas
sudo visudo -cf /etc/sudoers.d/itsanas     # must print "parsed OK"
sudo -n /usr/bin/systemctl --no-pager status itsanas-coordinator
```

If `visudo` does not say `parsed OK`, remove the file at once: a broken
sudoers file can lock you out of `sudo` entirely.

Upgrading a coordinator is then, without a password:

```sh
cp target/release/itsanas-coordinator ~/itsanas-coordinator.new
sudo -n /usr/bin/systemctl stop itsanas-coordinator
sudo -n /usr/bin/cp --no-dereference --remove-destination /home/itsanas/itsanas-coordinator.new /usr/local/bin/itsanas-coordinator
sudo -n /usr/bin/systemctl start itsanas-coordinator
sudo -n /usr/bin/journalctl --no-pager -u itsanas-coordinator -n 200
```

Sudo matches the arguments exactly, so every command has to be typed as it
appears in the file -- `sudo -n systemctl status itsanas-coordinator` without
`--no-pager` asks for a password. Why each line is shaped as it is:

- **`--no-pager` is fixed on `status` and `journalctl`.** Without it they open
  `less` as root, and `!sh` inside `less` is a root shell.
- **`cp --no-dereference`, not `install`.** The source is in the user's home,
  so the user can make it a symlink. `install` follows it: pointed at
  `/etc/shadow`, it would copy the password hashes to `/usr/local/bin` with mode
  0755. `cp --no-dereference` copies a symlink as a symlink, which discloses
  nothing. Hard links to root's files are refused by `fs.protected_hardlinks = 1`,
  the default on Debian, Ubuntu and Raspberry Pi OS (checked on both machines).
- **What it does give away, stated:** whoever can write to the user's home can
  install any binary as the coordinator. It runs as `itsanas-coord`, not root
  (`User=` in the unit), and so it reaches the coordinator's state -- accounts
  and sealed escrow blobs -- and nothing else. That is the cost of upgrading
  without a password.

Still done by hand, with a password, because each needs arbitrary root commands
and allowing them would be allowing root: running `coordinator.sh` itself
(creating the service user, **rewriting the unit** -- which is how
`--admit-first` is dropped), and archiving or removing
`/var/lib/itsanas-coordinator`.

On the Pi, `sudo -n` may also succeed for other commands for a few minutes
after somebody has typed the password: its sudoers sets
`timestamp_type=global`, so a cached credential is shared across terminals. That
is not this rule.

## Android

There are two things here and they are not the same thing.

**The app.** Kotlin and Compose over the same Rust core, through a JNI boundary
in `crates/itsanas-android`. It restores an account from its twenty-four words,
adds a machine, syncs with the app closed, lists the account and
opens a file. Build it in one command:

```sh
sh scripts/build-apk.sh
```

The signed application of each release is `ITSaNAS-<version>-Android.apk`. What
it does and does not do is in [`docs/PARITY.md`](../docs/PARITY.md); installing
and updating it, in [`docs/ANDROID-RELEASE.md`](../docs/ANDROID-RELEASE.md).

**The command line, through Termux**, which is a different and older answer:

```sh
pkg install git && git clone https://github.com/SigSegGit/itsanas && cd itsanas
sh install/android-termux.sh
```

This builds `itsanas` for the phone's own processor and stores a file and reads
it back on it. It is worth having even now the app exists: half the constants in
this project are chosen for ARM devices, and this is the check that runs the
real test suite on the real silicon rather than under emulation.

Termux's package mirror is down or stale often enough that "E: Unable to locate
package rust" is the most common way this fails, and it reads as if the package
does not exist. The script handles that case by name and tells you to run
`termux-change-repo`.

Install Termux from **F-Droid**. The Google Play build is unmaintained and
ships a 32-bit userland on some devices, which the script detects and refuses.

## How much space, and for whom

Two numbers, and they are not the same number. **The pledge** is room you offer
other members; **keep** is room this machine may use for your own data. A disk
has to hold both.

They are bound to each other and to the disk:

- Keeping three bytes of your own costs **seven pledged**: a **30/70** split of
  everything this machine commits. That split is the whole bargain — a network
  where everyone stores and nobody hosts has no storage in it — and it is stated
  once, as `itsanas-coord::accounting::Split::DEFAULT`. A node may tighten it
  with a `split = own/network` line in its configuration file, and never loosen
  it: a split keeping more than 30/70 for the owner is refused.
- Where a chunk's copies go is the `placement` line of the same file:
  `placement = everyone` (the default, and what a file without the line means)
  offers every chunk to every host reached; `placement = measured` offers a host
  only the chunks that, by what this machine has measured of the hosts, still
  need a copy there. Anything else is refused when the file is read. The
  measurement and the `status` lines that show it run in both.
- For the first thirty days a new member may keep **10 GiB** whatever they
  pledge, so a machine can be useful before it has earned anything.
- Neither number may exceed what the disk the node sits on can actually give,
  counting what is already there.

So offering 70 GiB earns 30 GiB, and asking for 31 GiB is refused:

```sh
itsanas space --pledge 70G --keep 31G
```

```
that does not fit:
  keeping 31.0 GiB needs 73G pledged; you are offering 70.0 GiB
```

`itsanas space` on its own reports the current bargain and changes nothing.
Add `--apply` to set the numbers, and it refuses to set any it has just said do
not fit.

The provisioners take both and hand them to the same command, so an installer
cannot accept numbers a coordinator will reject later:

```sh
sh install/provision.sh --username nicolas --pledge 100G --keep 10G
```

```powershell
powershell -ExecutionPolicy Bypass -File install\provision.ps1 `
  -Username nicolas -Pledge 100G -Keep 10G
```

`--remote-settings on` (`-RemoteSettings on`) lets your other machines and your phone change
the space this one offers, and pause it; without it, only this machine does
([docs/REMOTE-SETTINGS.md](../docs/REMOTE-SETTINGS.md)).

Leaving `--keep` out means "keep everything here", which is the right answer for
a laptop that is the only copy and the wrong one for a phone. It is bounded by
the split all the same.

**The vault on another disk** (`itsanas vault PATH`, see FIRST-STEPS): the
service must start after that disk is mounted. On Linux add
`RequiresMountsFor=/the/mount` to the unit (`systemctl --user edit itsanas`);
the installers do not write it. Without it the node refuses to start until the
mount is there, and systemd's restart retries. `clean --purge-account` removes
`<home>`, not a vault configured elsewhere: delete that directory by hand.

## Removing it

Every installer takes `--clean` (`-Clean` on Windows), and every one of them
hands the work to a single uninstaller — [`clean.sh`](clean.sh) and
[`clean.ps1`](clean.ps1). Three lists of paths that drift apart is how a machine
ends up with a service pointing at a binary something else removed.

It is a dry run by default, because the first thing anybody does with an
unfamiliar clean-up script is run it to see what it says:

```sh
sh install/linux.sh --clean          # list what would go
sh install/linux.sh --clean --yes    # do it
```

```powershell
powershell -ExecutionPolicy Bypass -File install\windows.ps1 -Clean
powershell -ExecutionPolicy Bypass -File install\windows.ps1 -Clean -Yes
```

It takes the service or scheduled task first — removing a binary out from under
a running daemon leaves a process with a deleted executable — then the binaries,
the passphrase file, the wrapper script and the logs.

**It leaves the account alone unless asked twice.** `~/.itsanas` holds this
machine's sealed copy of the master secret and the only copy of anything not yet
replicated elsewhere; removing it is losing data, not uninstalling a program, so
it takes its own flag:

```sh
sh install/clean.sh --yes --purge-account
```

Before deleting the account it runs `itsanas leave --drain-for N` (default 30
minutes, at most 120; `sh install/clean.sh --yes --purge-account --drain-for 10`,
`clean.ps1 -PurgeAccount -DrainFor 10`, also with `--instance` / `-Instance`):
each owner is asked to re-place what rests on this machine alone, then told it
has left. It prints counts only, and never refuses to finish, so a thin network
does not keep anybody from switching off. If there is no `itsanas` program or the
drain fails, it says so and goes on. An owner that could not be asked still counts
this machine as holding its data until its next audit withdraws it. If this machine
was a host for somebody, tell them.

**It asks the account's passphrase first** (2026-10-14), typed or from
`ITSANAS_PASSPHRASE`, never from the service's file, and removes nothing when it
is wrong: on a machine several people share, one of them must not remove
another's account by mistake. It is a guard against mistakes, not a lock: a
person logged in as the same user can delete the directory by hand, which is
what separate system accounts are for. `--without-passphrase`
(`-WithoutPassphrase`) skips it, for a scripted wipe of one's own machine;
`itsanas check-passphrase` is the check on its own, and runs beside the daemon.

The synced folder stays unless asked for, with a flag of its own that only goes
with the account: `sh install/clean.sh --yes --purge-account --purge-folder`,
`clean.ps1 -Yes -PurgeAccount -PurgeFolder`. Only a folder holding the
`.itsanas-folder` marker is removed, so a configuration pointing at a home
directory or a drive root is never emptied (held by `check-installers.sh`).

## Two accounts on one machine

Each account is a named **instance**: its own node (`~/.itsanas-NAME`), its own
passphrase file, its own service, and its own listen port, which `itsanas init`
and `login` pick when another node on the machine is configured for 9797. The
instances share the discovery port, so each finds the network on its own.

```sh
ITSANAS_PASSPHRASE='...' sh install/provision.sh --no-install --instance voisin \
  --username voisin --pledge 5G --folder ~/ITSaNAS-voisin
systemctl --user status itsanas@voisin
sh install/clean.sh --instance voisin          # that instance only; --yes to do it
```

```powershell
$env:ITSANAS_PASSPHRASE = '...'
powershell -ExecutionPolicy Bypass -File install\provision.ps1 -NoInstall -Instance voisin `
  -Username voisin -Pledge 5G -Folder "$env:USERPROFILE\ITSaNAS-voisin"
powershell -ExecutionPolicy Bypass -File install\clean.ps1 -Instance voisin
```

On Linux the service is the template `itsanas@.service` that `linux.sh` writes
beside `itsanas.service`; on Windows the task is `ITSaNAS-NAME`. Commands aimed
at an instance by hand take `itsanas --instance NAME …` (or
`ITSANAS_INSTANCE=NAME`), which opens `~/.itsanas-NAME`, the same home. A clean-up without
`--instance` removes the programs, every instance's service and passphrase, and
keeps every node directory unless told otherwise. macOS has no named instances:
its launch agent is one.

These instances live under **one** operating-system account. A second
*Windows* account (another person signing in to the same PC) is a different
profile: `-NoInstall` looks for `itsanas.exe` in that account's own
`%LOCALAPPDATA%\Programs\itsanas\bin`, finds nothing, and stops. Run
`install\windows.ps1` once in that account (or copy `itsanas.exe` there).
Then provision it **with** `-Instance NAME` all the same: scheduled-task names
are machine-wide, so a second account's plain `ITSaNAS` task is the first
account's task. With `-Instance sam` the task is `ITSaNAS-sam` and the node
`%USERPROFILE%\.itsanas-sam`, in Sam's own profile. Not yet tried with two
real Windows accounts (HANDOVER §8 0i).

## A tray icon on Windows

```powershell
powershell -ExecutionPolicy Bypass -WindowStyle Hidden -File scripts\itsanas-tray.ps1              # the default node
powershell -ExecutionPolicy Bypass -WindowStyle Hidden -File scripts\itsanas-tray.ps1 -Instance sam
```

One icon per node: blue while its daemon runs and reported within two
intervals, yellow when it is silent longer (`stale`) or has not reported
yet, red when stopped or departed -- exactly what `itsanas status --brief`
says, and a shield while syncing is paused. Under the state, the menu says
what this machine holds for other accounts against its pledge and what the
account keeps against what it may: the two lines of `itsanas space --brief`.
Left click opens the synced
folder; the right-click menu opens the log, pauses or resumes syncing (pausing
says first that nothing is lost and that the machine keeps hosting), asks for
a round now, sets how often to sync (1 min to 1 h, or automatic), restarts the
daemon's task, or closes the icon (the daemon keeps running). The four in the
middle are `itsanas pause`, `resume`, `sync-now` and `interval`.

`provision.ps1` starts it at every logon: it copies the script beside
`itsanas.exe` (`%LOCALAPPDATA%\Programs\itsanas\bin`) and puts a shortcut
in your Startup folder, `ITSaNAS tray.lnk` for the default node and
`ITSaNAS tray (sam).lnk` for `-Instance sam`, each running the icon for
that node only. A shortcut rather than a second scheduled task: every task
named `ITSaNAS*` is read as a node, and it needs no administrator. It
shows in Task Manager's Startup apps, where you can switch it off;
`-NoTray` skips it. `clean.ps1 -Instance sam` removes Sam's shortcut and
no other; `clean.ps1` without `-Instance` removes them all with the
programs. An icon already on screen stays until you log off or quit it.
Since 2026-10-06 the menu also offers a pause of 1 hour or 8 hours, Settings... and Sign out... (behind a dialog; Sign in brings it back); since 2026-10-12, Remove this machine... (behind a dialog) stops the service and runs `itsanas leave` in a visible window, which drains for up to 30 minutes.

### The tray on macOS and Linux

Tray autostart, one per node. macOS uses
`~/Library/LaunchAgents/net.itsanas.menubar[.NAME].plist`, which runs
`osascript -l JavaScript scripts/itsanas-menubar.js [NAME]` (a menu-bar item).
Linux desktops use `~/.config/autostart/itsanas-tray[-NAME].desktop`, which
runs `python3 scripts/itsanas-tray.py [NAME]` (needs python3-gi and
AyatanaAppIndicator3 or AppIndicator3; GNOME needs the AppIndicator extension;
without them it points to `itsanas settings`). `provision.sh` and `macos.sh`
write these through `scripts/tray-autostart.sh`; on Linux nothing is written
when neither `DISPLAY` nor `WAYLAND_DISPLAY` is set (a Pi, a server). An
existing `net.itsanas.menubar*.plist` that does not run the menu-bar script is
never overwritten (it is the daemon agent of an instance named "menubar").
On a Mac the menu-bar item is shown at once, and the application
`~/Applications/ITSaNAS.app` (`ITSaNAS-NAME.app` for an instance) is written
beside it: Launchpad and Spotlight list it, and opening it starts that node's
menu-bar item if it is not running and opens Settings. `itsanas setup` writes
the same bundle, and `itsanas update` writes it on a Mac whose menu-bar item
is installed. A bundle whose `Info.plist` does not name `net.itsanas.app` is
another program, never replaced or removed. To add it to a Mac already set up,
with the program as it is, from a checkout:
`sh scripts/tray-autostart.sh install [NAME]`.
On Windows and Linux the icon, the first time it starts, adds "ITSaNAS
settings" to the Start menu (`ITSaNAS settings (NAME).lnk` for an instance) or
to the desktop's list of programs
(`~/.local/share/applications/itsanas-settings[-NAME].desktop`). Opening it
opens Settings and starts that node's icon if it is not running. Delete the
entry and it stays deleted: a mark named `app-entry[-NAME]` remembers that it
was made. The clean scripts and "Remove this machine" on
the Settings page take both away.
`clean.sh --instance NAME` removes only that node's autostart; `clean.sh --yes`
removes all of them. **Neither has run on a real Mac or Linux desktop yet**:
only their parse checks and printed menus run in `check-installers.sh`.

All three trays (Windows, macOS, Linux) offer the same menu: open the folder,
pause for 1 hour, 8 hours or until resumed, sync now, sync every, Settings...,
Sign out... and Remove this machine... (each behind a dialog), open the log, restart, quit the icon.

## Setting up: `itsanas setup`

After any installer, `itsanas setup` opens the setup page in the default
browser (served by the binary on 127.0.0.1 on a random port, with a one-time
token in the URL fragment). The 24 words and the passphrase are never typed into
the page: a separate ITSaNAS window asks for them. On a headless machine (SSH,
no display) setup asks in the terminal; `--text` forces that. `itsanas settings`
opens the same page later; over SSH it prints `ssh -L PORT:127.0.0.1:PORT
<machine>` -- forward the same port number so the Host check passes.

#### Unattended setup: `itsanas setup --answers FILE.toml`

Every non-secret answer goes in a TOML file with these keys: instance, folder,
account = "new"|"join", username, from, coordinator, coordinator_device,
invite, pledge, announce, service, tray, remote_settings, verify_seconds. An unknown key is
refused. The passphrase comes from `ITSANAS_PASSPHRASE`, and the 24 words of an
account being joined from `--phrase-file FILE`. A new account's 24 words are
printed once to standard output, as `itsanas init` does. `service = false` sets
the node up without installing the background service. The service setup
installs uses the installers' names (scheduled task `ITSaNAS[-NAME]`, systemd
user unit, LaunchAgent), so `clean.ps1` / `clean.sh` remove it unchanged.

## After installing, on any of them

```sh
itsanas init --username <your-name>   # writes down 24 words; keep them
itsanas pledge 100G                   # space you offer other members
itsanas folder ~/Sync                 # the directory kept in step
itsanas listen 0.0.0.0:9797           # only if 9797 is taken here
```

To host with somebody on another network, you need their name and nothing else:

```sh
itsanas peer find partner
```

The coordinator turns the name into their machines' addresses. On one network
the discovery beacons do this without being asked.

`itsanas device list` shows every machine the coordinator has for your account,
and `itsanas device forget <full-id>` withdraws one that is gone for good.
Without it a laptop that was reinstalled or sold stays in the directory and
every other machine you own keeps dialling it. Copy the full id from the list
or from a registration refusal:

```sh
itsanas device forget '<full-id>'
```

(`itsanas device withdraw` is the same command.) An account has at most 20 live
devices; a withdrawn one frees its slot, and a twenty-first is refused at
`register` with the full ids of the twenty until one is withdrawn -- from any
machine of the account, the refused one included. An account enrolled above
that before the limit existed keeps every device; it just cannot add one.

`listen` matters when something else already holds 9797 on the machine —
another program, say. A second ITSaNAS node needs nothing: `init` and `login`
give it the first free port no other node here is configured for. Set it *before* `register`, because
registering is what publishes the address: change it afterwards and the
coordinator keeps handing other members a port this node does not answer on.
`itsanas listen` with no argument prints the current one.

Then either a coordinator, so machines on different networks find each other:

```sh
itsanas-coordinator --identity            # on the coordinator, prints its id
itsanas coordinator <host:port> --device <that-id>
itsanas register
```

or a peer on the same network, directly:

```sh
itsanas peer add <host:port>
```

And run it: `itsanas daemon`, or the service the installer set up.

`docs/QUICKSTART.md` goes further, including what `itsanas status` is telling
you and how invitations work once the coordinator is somewhere strangers can
reach it.

## If something goes wrong

Every failure in these scripts prints what it was doing, what it expected, and
what to try. If one of them prints something that leaves you stuck, that is a
bug in the script and worth reporting — an installer whose error message needs
a person to interpret it has not finished its job.
