# First steps

Fifteen minutes from nothing to two machines keeping a folder in step. Pick your
machine, run one command, then follow **After the install** at the bottom.

> **Read this first.** Releases are tagged so they can be
> tested, not a product. The on-disk format may change without a migration.
> **Keep another copy of anything you put in it.**

From a clone, build the newest tag rather than `main` (`git tag --sort=-v:refname`
lists them, newest first): `git clone --branch <that tag> https://github.com/SigSegGit/itsanas`.

**No compiler? Install a release.** Windows:
`irm https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.ps1 | iex`. Linux/macOS:
`curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh`. It downloads the latest release, checks it, installs it and starts
`itsanas setup`.

The commands below build from source on the machine they run on instead. Expect
the first run to take ten to forty minutes, mostly compiling.

---

## Linux, Raspberry Pi, a VM

```sh
TAG=$(git ls-remote --tags --sort=-v:refname https://github.com/SigSegGit/itsanas 'v*' | head -1 | sed 's#.*refs/tags/##')
curl -fsSL "https://raw.githubusercontent.com/SigSegGit/itsanas/$TAG/install/linux.sh" | ITSANAS_REF="$TAG" sh
```

Installs a toolchain if there is none, builds, installs to `~/.local/bin`
(and offers to put it on your PATH in your login profile), writes a systemd user unit, and finishes by storing a file and reading it back
so you know it works on that machine rather than in principle.

Refuses a 32-bit userland — including the 64-bit Pi running a 32-bit image,
which is the common case and fails an hour into the build without the check.

## Windows 10 and 11

```powershell
powershell -ExecutionPolicy Bypass -File install\windows.ps1
```

From a clone. `-ExecutionPolicy Bypass` on that one command rather than a
permanent change to your machine.

It checks for the **linker** before anything else. Rust on Windows links with
Microsoft's `link.exe`, which does not ship with Windows and is not part of
Rust; without it the build runs twenty minutes and then fails with a message
that sends people to reinstall Rust rather than the Visual Studio Build Tools
they actually need.

## macOS

```sh
sh install/macos.sh
```

Installs the Xcode command line tools a fresh Mac lacks and waits for them
(at most an hour), then offers to add one marked line to `~/.zprofile` so
`itsanas` is found in a new terminal (`--clean` removes it). Built and
smoke-tested on Apple silicon in CI on every push, and on a real Apple-silicon
Mac on 2026-10-05; **never run on an Intel Mac**, and the wait for the tools
has not yet been seen on a fresh Mac.

## Android

Two different things, and only the first is an app.

```sh
sh scripts/build-apk.sh          # needs the Android SDK and NDK 27.3
```

Kotlin and Compose over the same Rust core. Restores an account from its
twenty-four words, adds a machine, syncs with the app closed, opens a file.
There is no Play Store listing, so installing it means enabling unknown sources.
Run end to end on an emulator in CI and on a real phone by `scripts/android-e2e.sh`.
See [`install/android.md`](install/android.md) for what it does not do.

The other is the command line inside [Termux](https://termux.dev), which is how
you run the real test suite on real ARM silicon:

```sh
pkg install git && git clone https://github.com/SigSegGit/itsanas && cd itsanas
sh install/android-termux.sh
```

## A coordinator

Only if you have a machine with a public address and want members to find each
other without typing addresses. It is a directory of addresses and sealed blobs;
it cannot read anything.

```sh
sudo sh install/coordinator.sh --check     # look first
```

A test account holds its username until the operator frees it: stop the
coordinator, run `itsanas-coordinator --state <its state dir> --forget-account
NAME`, start it again. Withdrawn devices stay withdrawn.

---

## After the install

### The easy way: `itsanas setup`

On Windows, the easiest is **`ITSaNAS-<version>-Windows-Setup.exe`** from the
[latest release](https://github.com/SigSegGit/itsanas/releases/latest): it
installs for your account only and opens the setup page (not code-signed yet,
so Windows SmartScreen says "unknown publisher" the first time: *More info*,
then *Run anyway*). Otherwise run `itsanas setup`. On a computer with a screen
it opens a page in your browser, in your system's language (English, French
and Simplified Chinese for now), with three questions: the account (new, or one you already have; a
username already taken is said while you type it), then the folder (with a
*Browse* button) and the space you offer (a slider that says what it earns
you). The network is built in and open to anybody: nothing to type. Then it
sets itself up: connection, background service, final check. If no page opens, paste the address it prints into
your browser; it only works on that computer and only while the command runs.

At the end the icon near the clock is there, and a **`welcome.txt`** file is
in your folder: open it on your other machines to see that they sync. On a
first machine the icon is **red, "only on this machine"**, and says so once
in a notification: your files are not anywhere else yet. It turns orange
with one copy elsewhere and green with two -- add your other machines, or
join a member who hosts, before you trust the folder with anything. The
last page opens the folder and adds it to the file manager's favourites.
ITSaNAS also asks your home router to open its port by itself (UPnP), so most
homes need no port forwarding; a machine whose router refuses still syncs by
calling out.

**Somebody invited you?** Install ITSaNAS, choose **I was invited** on the first
page and paste the whole message they sent, or open its link on a phone that has
the app. It says who invites you and what they give; after your yes it asks a name,
a passphrase and a folder, and no address or code. In a terminal:
`itsanas setup --invitation 'THE MESSAGE'`. To invite somebody yourself: Settings,
**Invite somebody**. Send the message to one person: the first account that uses it
has the room, and the list there says which.

**A second account on the same computer** (somebody else in the family, or a
test account) is a second *instance*: `itsanas setup --instance NAME`. It has
its own folder, its own port, its own background service and its own icon
near the clock, so the two never mix; `itsanas instances` lists them.

A passphrase you choose is 6 to 128 characters; one chosen before that rule keeps
working.

**Your 24 recovery words and your passphrase are never typed into the page:** a
separate ITSaNAS window asks for them (look in your taskbar / Dock if you
cannot see it). **Never type your recovery words into a web page.** A new
account shows the 24 words once and asks three of them back before anything is
written. Keep them in a password manager rather than on paper: the window lets
you copy them (the clipboard is emptied after 60 seconds) or save them to a
file, and says the risk of each. If a step fails, it says the one thing to do; run `itsanas setup` again
afterwards: it skips what is done and never makes a second account.

Lost the words but still have a machine of the account and its passphrase?
`itsanas words` (with `--instance NAME` where there are several) asks that
passphrase and shows the 24 words again, even while ITSaNAS runs: numbered
for paper, then on one line to copy and paste. A machine recovered with
`itsanas login --from` holds the same account, so its words are the same and
`itsanas words` shows them there too.

`itsanas setup --text` asks the same questions in the terminal, and an SSH
session uses the terminal by itself. Later, `itsanas settings` opens the same
page to pause or resume, sync now, change how often it syncs, the space you
offer, your folder or your coordinator, or to sign out (changing space, folder
or coordinator restarts ITSaNAS, a few seconds).

### Updates

When a new version is ready, the icon near the clock (the menu bar on a Mac)
and the top of `itsanas settings` say "ITSaNAS X is ready", with one button. It
downloads, checks, installs and restarts ITSaNAS, says how far it is and when it
is done, then shows what is new. If something stops it, it says what, that
nothing was lost, and offers **Try again**. On an Android phone the app offers it
when you open it: press **Install**, then **Update** when Android asks; the first
time, Android also asks you to allow ITSaNAS to install its updates.

**My machines**, in Settings and in `itsanas status`, names each machine of the
account with its version, when it was last heard from, and which ones wait for
an update.

Setup asks what to do when a new version is out: **install it by itself**
(once a day; ITSaNAS restarts in a few seconds), **tell me** (the default), or
**never look**. Change it in `itsanas settings`, or with
`updates = auto|notify|off` in an answers file. In a terminal,
`itsanas update --check` says whether there is one and `itsanas update` installs
it and restarts every account of the machine (no `--instance` needed), with a
line for each: restarted, not running, or still on the old version. An update
cut half way is finished by running it again: it restarts what was left on the
version before. `itsanas bench` is machine-wide in the same way.

A new version is installed only if it is newer than yours and carries the
signature of the ITSaNAS release key compiled into your copy, and its download
matches that signed list byte for byte. Only a copy installed from a release
(`install/get.ps1` / `get.sh`) updates itself; one built from source says so
and changes nothing. A copy built before 2026-10-07, when the release key was
pinned in the code, answers "this build has no release key pinned yet" and
installs nothing: install a release once to get updates.

The numbered steps below are the same thing done by hand, the alternative.

### 1. Make an account, on your first machine

```sh
itsanas init --username you
```

It prints **twenty-four words**. They are the only way to recover this account
once no machine has its passphrase, and no server keeps them; they are sealed in
the keystore, and `itsanas words` shows them again for the passphrase. Write them
down on paper now.

### 2. Decide how much space, and for whom

Two numbers, bound to each other. What you **pledge** is room for other people's
data; what you **keep** is room this machine may use for your own. Keeping
three bytes of your own costs seven pledged — a **30/70** split of everything
this machine commits, because a network where everyone stores and nobody hosts
has no storage in it — with a 10 GiB allowance for the first thirty days so a
new member is useful before it has earned anything.

Ask before committing to either:

```sh
itsanas space --pledge 100G --keep 30G
```

It reports the free space on the disk this node actually sits on, what the
pledge earns, and which limit binds. It changes nothing without `--apply`, and
it refuses to apply numbers it has just said do not fit. Then run it again with
`--apply`: **a new node pledges nothing, and a node that pledges nothing stores
nothing for other accounts.** What your own machines send it, it takes all the
same, up to `keep` and its disk. Until it pledges, a `sync` from another
account towards it says `refused ... its pledge is full or zero`.

```sh
itsanas space --pledge 100G --keep 30G --apply
```

**This bargain is enforced by your own client and, since 2026-10-04, by each
host:** a host stores for your account at most three sevenths of what your
devices' claims pledge. The pledge is still your account's own word, so a
modified client can claim space it does not have; each host lends on such
promises only a shared 30 % of its own pledge. Fine among your own machines,
not yet among strangers. See `docs/ECONOMICS.md` §1. **Every machine must run
the same version:** a host now refuses to store for a device that does not
present its claim.

**What you host for others can live on another disk** (a NAS, a second
drive): `itsanas vault /mnt/nas/itsanas-vault`, while the vault is still
empty. The pledge is then checked against that disk. Use a disk that locks
files (a local disk, iSCSI, NFS v4 with locking); SMB is not supported until
measured. If that disk is not there (a USB disk unplugged, a NAS not
mounted), `itsanas daemon` writes nothing on it: it says this machine is
away, keeps syncing your own files from a stand-in vault in `home/vault-while-away`,
and refuses to host for others ("this machine's hosting disk is away; ask again
later"). When the disk comes back it says "hosting again" and carries on by itself.

**To move a vault that already holds data** to another disk, run
`itsanas vault /new/place --move`, or use Settings, section Disks. If the
daemon is running, the command hands the job to it: the daemon does it between
two rounds, copies, checks the copy, switches and carries on from the new
place; no passphrase is asked. The old directory stays for you to delete.
Paths must be absolute and on one line. Before copying anything, the move is
refused if the new disk has less free room than the vault plus a tenth; the
message says how much it needs. A copy that fails leaves no half-copied folder
behind on the new disk.

**A copy in a drawer.** `itsanas backup export /media/usb/itsanas` (or
Settings, Disks) writes your whole account there, sealed as hosts hold it;
`itsanas backup restore /media/usb/itsanas` brings it back with no other
machine online. On a new machine, set up first with your account (your 24
words), then restore. Keep the words apart from the disk: the copy is useless
without them. While the daemon runs, both are done by the daemon, and Settings
or the command waits for its answer; Settings refuses when the daemon is not
running.

**A portable copy.** `itsanas portable /media/usb` (or Settings, Disks) writes
`/media/usb/ITSaNAS/`: the five signed release programs in `bin/` (each
checked against the signed manifest, so the key starts on Windows, macOS and
Linux, Intel or ARM), a launcher per system that picks the right program and
keeps the home next to itself (double-click `ITSaNAS.cmd` on Windows,
`itsanas.command` on a Mac, `itsanas.sh` on Linux; if the key forbids running
programs, the launcher copies the program to a temporary folder first), and a
`README.txt`. Offline or from a source build there is no signed release to
copy: the copy then serves this system only, and the command says so. A drive
that is not there is reported as such. That copy is a client only: it hosts
nobody. Its keys are sealed by the passphrase alone, so anyone holding the
drive and guessing the passphrase holds your account; choose a long one and
keep the drive with you.

**Your account on a USB key.** Plug the key in, then the ITSaNAS icon ->
*Copy this account to a USB key...*: Settings opens at that section, which
lists the USB keys and external disks plugged in, each with its free room and
format, and says how much the copy needs. Click **Copy here** beside the key.
A key without room, or that already holds an account, has its button greyed
with the reason beside it; an NTFS or FAT32 key is offered with a warning (see
below). A key the list does not show (plugged in after the page opened):
**Refresh**; a folder elsewhere: **Another folder...**. Two windows then ask,
in turn, this machine's passphrase and a NEW one for the key (typed twice): at
least 12 characters, not `123456789012`, not your username; this machine's
will do. The page never asks a passphrase; it shows each step of the copy
and, at the end, where the key's files are. Nothing is written before both
passphrases are right and the key has room for the programs and your files.
(In a terminal, `itsanas copy-to-key /media/usb` does the same.) The key
then holds a portable copy (above) with your account already in it, as a
device of its own, and a synced folder `ITSaNAS/Fichiers`. It enrols itself
with the coordinator at once, or the first time it is started if the
coordinator could not be reached; it says which. On another computer:
double-click `ITSaNAS.cmd` (Windows) or `itsanas.command` (Mac), or run
`sh itsanas.sh` (Linux); type the key's passphrase, and the window shows the
sync until you close it. **The key holds none of your files until that first
start**, which brings them into `ITSaNAS/Fichiers`: wait until the window says
`UP TO DATE`.

That folder opens by itself each time, and is an ordinary one: open, add, change
and delete files in it, and your other machines follow while the window is open.
To stop, press Ctrl-C in the window, wait for `stopped.`, and eject the drive. On
a computer that already has the account, use its own synced folder: the drive is
not needed there.

On Windows the drive's folder carries the ITSaNAS icon and the account's name, and an error stays on screen until you press a key. Several
accounts can share a drive, each in a folder of its own, and run at the same
time: a copy whose port is taken uses the next free one. **Whoever has the key and its passphrase has your
account**, and removing the key from your devices later does not lock them
out: keep it like a house key. A key that already holds an account is never
written over.

**Updating your drives.** Plug them in, close their ITSaNAS window, then
Settings → *USB keys and drives* → **Update the drives plugged in** (or
`itsanas portable --update`). Every portable copy on them, whichever folder it
is in, gets this computer's version for Windows, Mac and Linux; its account and
its files are not touched. So update the computer first. With only the drive:
when a newer version is out, its window says so, and asks at its next start;
press Enter.

**On a USB key, format it exFAT.** Moving the vault, `backup export` and
`portable` ask the system what the target drive is formatted as, and say so in
their result when it limits you. NTFS: a Mac reads the drive but cannot write to
it. FAT32 (most keys of 32 GB or less ship that way): no file over 4 GiB, and a
backup or vault can grow past that. exFAT works on Windows, Mac and Linux; copy
what the key holds elsewhere before reformatting it. If the system cannot tell,
nothing is said.

### 3. Point it at a folder, and run it

```sh
itsanas folder ~/Sync
itsanas daemon
```

The daemon watches the folder, syncs with peers, answers storage challenges and
serves what it hosts. On Linux the installer already wrote a systemd unit:
`systemctl --user enable --now itsanas`.

While it runs it holds the node: `status` still answers, but commands that
change the node (`space --apply`, `pledge`, `folder`, `peer add`, `ls`, `put`)
say the store is open in another process. Stop it first -- `systemctl --user
stop itsanas`, or on Windows `Stop-ScheduledTask ITSaNAS` -- and start it again
after.

### 4. Add a second machine

Install there, then restore the **same** account from the twenty-four words:

```sh
itsanas login --username you --phrase-file words.txt
itsanas folder ~/Sync
itsanas peer add 192.168.1.42:9797
itsanas sync
```

`words.txt` holds the twenty-four words: on one line, one per line, or the
numbered grid `init` printed, pasted as it is. `login` then asks for a
passphrase for *this* machine's keystore; it need not be the first machine's
(`ITSANAS_PASSPHRASE` supplies it to scripts). For `peer add`, use the first
machine's LAN address and the port it listens on -- 9797, or the next free one
if another node took it: the `listen` line of `itsanas status` there shows it,
daemon running or not. `sync` writes what it received into the folder. For it to keep happening
without you, run `itsanas daemon` on **both** machines (or enable their
services): a machine with no daemon never dials anybody, and the other side
only dials the peers it knows -- give each the other's address with `peer add`
when they do not find each other on the network.

An account has **at most 20 live devices** at once. One more is refused when
it registers, with the full ids of the twenty; withdraw one that is gone with
`itsanas device forget <full-id>`, from any of your machines -- the refused one
included -- which frees its slot.

**A second account on the same computer** -- somebody else in the house, or a
separate account of yours -- is a named instance, with its own home, port and
passphrase: `itsanas --instance sam init --username sam`, then every command
with `--instance sam` (or `ITSANAS_INSTANCE=sam` once in the shell).
`itsanas instances` lists every node on the machine. The installers set one up
with `provision.sh --instance sam` / `provision.ps1 -Instance sam`; see
`install/README.md`.

Both machines now hold the same account. Drop a file in the folder on one; it
appears on the other.

For a machine that cannot hold everything — a phone, a laptop you do not want to
give the whole account to:

```sh
itsanas keep 2G --order newest
```

Everything is still listed; what is not held says so, and asking for one fetches
it.

### 4b. A machine somewhere else

Everything above assumes one network, where machines find each other by
themselves. Across two houses, one side of each pair has to be dialable, and
nothing can guess which:

```sh
itsanas announce ngas.example:9801    # what reaches THIS machine from outside
itsanas register                      # republish it to the coordinator
```

That is the outside name and the **outside** port -- a router forward maps one
port to another, and this is the one somebody else dials. A global IPv6 address
works the same way and needs no forward: `itsanas announce [2001:db8::1]:9797`.

Nothing here can check that the address reaches this machine. That is a forward
or a firewall rule on your router, and a wrong one makes this node quietly
unreachable rather than noisy -- `itsanas status` shows what is being published,
which is the first thing to look at.

A laptop or a phone wants none of this: it has no address another network can
dial, it takes part by dialling out, and one reachable side per pair is enough.

### 5. Check on it

```sh
itsanas status
itsanas doctor
```

`doctor` checks the stored data and then the network, in the order that makes
the next line worth reading: whether this machine can reach the coordinator,
whether anything can reach *it* -- which only somebody outside can answer, so it
asks the coordinator to try -- and whether the addresses it was given are ones it
could dial from where it is standing. If nothing is syncing, that is the command
that says whose problem it is.

While the daemon runs:

```sh
itsanas pause        # stop syncing here; this machine keeps hosting for the others
itsanas resume       # start again, and sync at once
itsanas sync-now     # don't wait for the next round
itsanas interval 10m # how often it syncs: 30s to 1d, or auto
itsanas app on       # application mode (see below)
```

A machine that backs up a program's data -- small files written every few
minutes -- can run in application mode: `itsanas app on`. A new file then
goes out two seconds after it is written, and the other machines in
application mode are dialled first and every minute. The first line of
`status.snapshot` then ends with `newest M`: the newest modification time
among the files its `copies HAVE of WANT` counts.

Nothing is lost while paused: what you change waits until you resume.
`itsanas pause --for 2h` (1 min to 30 days) pauses with an end, and syncing
resumes by itself; `itsanas status` then says "PAUSED until <time> (in N
min)".

```sh
itsanas signout      # stop ITSaNAS here and forget the passphrase; keys and files stay
itsanas signin       # ask the passphrase again and start it
itsanas settings     # the same choices in a page in your browser
```

While signed out this machine does not answer the others' checks.

An ITSaNAS icon starts at login: in the notification area on Windows, in the
menu bar on a Mac, and as an indicator on a Linux desktop (it needs
python3-gi and AppIndicator; without them, use `itsanas settings`). Its menu
has the same choices: open the folder, pause for 1 hour, 8 hours or until you
resume, sync now, sync every, Settings..., Copy this account to a USB key...,
Sign out..., Remove this machine..., open the log, restart.
Its colour: green when your files have two complete copies on other
machines, orange with one ("not safe yet"), red with none ("only on this
machine", or a stopped node), blue when paused, grey when signed out.
The Mac and Linux icons, and the notifications on every system, have not yet
been run on a real desktop.

---

## Removing it

Every installer takes `--clean` (`-Clean` on Windows) and hands the work to one
uninstaller. It is a dry run by default:

```sh
sh install/linux.sh --clean          # list what would go
sh install/linux.sh --clean --yes    # do it
```

It leaves your account alone unless asked twice: `~/.itsanas` holds this
machine's sealed copy of the master secret and the only copy of anything not yet
replicated elsewhere. `--purge-account` removes it, and that is losing data
rather than uninstalling a program.
`--purge-folder`, with it, also removes the synced folder (only one ITSaNAS
marked as its own).

To delete the **account itself**, everywhere and for good, run
`itsanas delete-account --confirm YOURNAME` on one of its machines: it hands
what this machine keeps for others to other machines, then asks the
coordinator to delete the account. The other members' machines free its data
seven days after they hear of it, its other machines stop, and the name stays reserved for a year so nobody can
pass for you under it.

---

## When it does not work

`itsanas doctor` first — it checks the things that are usually wrong and says
what to do. Then:

| Longer | Where |
| --- | --- |
| Every install path, and which have been run on real hardware | [`install/README.md`](install/README.md) |
| Using it: budgets, conflicts, three machines, unattended | [`docs/QUICKSTART.md`](docs/QUICKSTART.md) |
| Why it is built this way | [`docs/DESIGN.md`](docs/DESIGN.md) |
| What is not built, with the arithmetic | [`docs/ROADMAP.md`](docs/ROADMAP.md) |

## What this version is not

Stated plainly, because a version number invites the opposite assumption:

- **Not tested at scale.** Three machines and two accounts, all belonging to one
  person. Nothing here has met a stranger.
- **Not proven at a terabyte.** A quiet round costs 8 KB, a change lists about
  its own chunks, and since 2026-10-04 the ledger walk every three and a half
  days lists only the buckets where the peer's summary differs, re-stamping the
  rest without the wire. By arithmetic an idle terabyte is now inside the
  100 MB a day budget; nothing has been measured at that size, and each machine
  now reads a slice of its disk every round to keep its summary honest. The
  arithmetic is in `docs/DESIGN.md` §6.5 rather than in a reassurance.
- **Not yet safe among strangers.** Hosts now hold each account to 30/70 of
  the pledge its devices claim, but the claim is the account's own word: a
  rebuilt client can still claim space it does not have, inside the 30 % of
  each host lent on promises.
  `docs/ROADMAP.md` lists what an adversarial sweep found and did not fix.
- **Not a backup.** Two copies on machines you know is not an archive, and
  nothing here is off-site by default.
