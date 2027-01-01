<p align="center"><img src="docs/assets/logo.png" alt="ITSaNAS" width="360"></p>

# ITSaNAS

**A peer-to-peer cloud where people trade disk space, and hosting someone's data
gives you no way to read it.**

## Install

A prototype: keep another copy of anything you put in it (below).

| Your device | What to do |
|---|---|
| **Android phone** | Open the **[latest release](https://github.com/SigSegGit/itsanas/releases/latest)** and tap the **Android** link at the top (`ITSaNAS-<version>-Android.apk`), then see the three steps below. |
| **Windows PC** | Open the **[latest release](https://github.com/SigSegGit/itsanas/releases/latest)**, click the **Windows** link at the top (`ITSaNAS-<version>-Windows-Setup.exe`) and open it. If Windows says it protected your PC: **More info**, then **Run anyway**. |
| **Mac** | Open **Terminal** (Applications, Utilities) and paste: `curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh \| sh` |
| **Linux** | In a terminal: `curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh \| sh` |
| **NAS** (OpenMediaVault, Synology, Unraid, TrueNAS, QNAP, CasaOS…) | One file to fill in and paste in its Docker or compose page, nothing to compile: **[install/nas](install/nas/README.md)**. |
| **iPhone** | Not downloadable yet: it is built on a Mac ([docs/IOS.md](docs/IOS.md)). |

Each one ends on the setup page, which asks the rest. Every file of a release
is named `ITSaNAS-<version>-<platform>`; the others are for the installers and
the automatic updates. A machine on 0.1.26 or older is installed once more the
same way, over the old version: its account and files stay, and on a Mac or Linux
the same line restarts it on the new version and shows what is new.

**Android, the three steps.** (1) When the download ends, open it from the
notification, or from the **Files** app, **Downloads**. If the phone offers a
list of apps to open it with, choose **Package installer**; if none fits, open
it from Files. (2) The phone asks to allow installing from that app (your
browser or Files): allow it. (3) A phone warns about any app that does not come
from its store; some (Xiaomi) offer to block it or to scan it first: choose to
**install anyway**. An app installed this way offers its own updates
when it is opened: press **Install**, then **Update** when Android asks.

You pledge some of your disk and bandwidth. Other members do the same. Your
files live encrypted on their machines, theirs live encrypted on yours, and
nobody can open anybody else's. Devices come and go — laptops sleep, a Pi
reboots — and your data stays in sync.

> ## ⚠️ Under construction. Do not put data you care about in this.
>
> This is a working prototype being built in the open, not a product. **Releases
> are tagged so they can be tested**, not because anything here is finished, and
> the on-disk format may change without a migration. **Treat anything you store
> with it as already lost**, and keep another copy.
>
> Start at [FIRST-STEPS.md](FIRST-STEPS.md).
>
> **Try it** from the latest release, or build from source as FIRST-STEPS says. Windows:
> `irm https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.ps1 | iex` -- Linux and macOS:
> `curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh`. Both install the binary and start
> `itsanas setup`, which walks you through the rest in your browser.
>
> **What runs today.** Two machines keep a folder in sync over an encrypted,
> mutually authenticated connection: drop a file in, it appears on the other;
> delete it, it goes from both. Machines on one network find each other with
> nothing configured; machines elsewhere find each other through a coordinator
> that holds no keys and no file data. An account is recovered on a fresh
> machine from a passphrase alone — **and the files come back**, verified end
> to end with the real binaries. Hosts are audited on chunks drawn in an order
> they cannot predict, and a peer that cannot answer stops being sent data. A
> disk that quietly loses a block gets it back from a peer that still has it —
> **watched happening between two machines**: a host's blob was deleted from its
> disk behind its back, and the owner's next round printed
> `FAILED 1 of 1 storage challenges` and re-uploaded the chunk in the same round.
> Joining is by invitation from an existing member, also tested between two
> machines through a real coordinator.
>
> **What a person sees.** Photos day by day on every device, those of a phone and
> of an iPhone kept in the account; a folder or an archive of Google Photos
> brought in with its dates; who changed what and when; a folder, or the whole
> account, put back to a date; a folder shared by two accounts; and one look at
> what each machine keeps. How to do each: [docs/QUICKSTART.md](docs/QUICKSTART.md).
>
> 3119 tests, 1712 of them red-team — a red-team test **passes when the attack
> fails**. See [docs/TESTING.md](docs/TESTING.md), which lists every one of them
> with the property it establishes.
>
> **Saving is fast, and faster on the small machine.** A 512 KiB document is
> stored, sealed and announced in **29 ms on an x86-64 laptop and 10 ms on a
> 2-vCPU aarch64 VM** — same binary, same commit, measured by `itsanas bench`.
> The laptop chunks 4.6× faster and reads 4.5× faster, and still loses, because
> what a save costs is dominated by writing one file per chunk and that is where
> NTFS is expensive. It is also why a new store is now written in pack files:
> filling a terabyte one file per chunk means 14.7 million of them.
>
> **What is missing, and it is not small.** It has never run on four real
> machines for a week. It **has** now run on real ARM: the whole suite passes on
> Apple silicon in CI on every push, and on an aarch64 Ubuntu VM on a Freebox
> Delta — every test, none failing, on 2026-09-01, installed there by its own
> one-liner, and on a **Raspberry Pi 4B** — where the whole suite passes
> natively, including the `#[ignore]`d tests, and where it saves a note
> faster than the laptop. The first Pi's filesystem failed an hour after its
> numbers were taken; the board was reimaged onto an SSD and the numbers came
> back the same, which settles them.
> Repair chooses no peers. The traces of deletes are kept a year by default (ten
> days to five years, or for ever, per account): a machine off for longer may
> bring back a file deleted meanwhile. There is an Android app (Kotlin and Compose
> over the Rust core, a signed APK, no store listing), run end to end on a real
> phone by `scripts/android-e2e.sh`, and an iPhone app tested on a simulator. See
> [docs/ROADMAP.md](docs/ROADMAP.md) for the list and
> [docs/MVP.md](docs/MVP.md) for what would make it worth trusting.

## The idea in one picture

```
        Alice's laptop                 Bob's Raspberry Pi           Carol's VM
   ┌──────────────────────┐        ┌──────────────────────┐   ┌──────────────────────┐
   │ Alice's files  (read)│        │ Bob's files    (read)│   │ Carol's files  (read)│
   │ Bob's chunks  (blind)│  ⇄     │ Alice's chunks(blind)│ ⇄ │ Alice's chunks(blind)│
   │ Carol's chunks(blind)│        │ Carol's chunks(blind)│   │ Bob's chunks  (blind)│
   └──────────────────────┘        └──────────────────────┘   └──────────────────────┘
```

Everyone holds everyone's data. Everyone can only read their own. "Blind" is
literal: a host sees opaque blobs with opaque names, and cannot tell what a
chunk contains, what the file it is from is called, or even whether two of its
users are storing the same file. It does see how many chunks there are, how large
each one is and when it is asked for.

It does know **whose** data it holds — the blobs are filed under the owner's
public identifier — because the accounting is bilateral and you cannot charge
for space without knowing who is using it. Verified on two machines rather than
asserted: a document with a canary string written on a Windows laptop, pushed to
a separate account on an ARM VM, whose whole store then contains neither the
canary nor the file's name.

## Design goals

- **Zero-knowledge hosting.** A host is treated as actively malicious. It may
  read everything it stores, keep it forever, return corrupted or stale bytes,
  serve one chunk when asked for another, and collude with other hosts. None of
  that yields plaintext, and all of it is detected.
- **Survives churn.** Most people do not leave machines on. Data must remain
  readable and writable when an arbitrary subset of the swarm is offline.
- **Recoverable from nothing.** A 24-word recovery phrase reconstructs your
  entire identity on a brand-new machine, and your data is pulled back from
  whichever peers are up.
- **Fair.** A **30/70** split — three parts yours for every seven you lend —
  weighted by how reliably your machines are actually reachable. The rules are in [docs/ECONOMICS.md](docs/ECONOMICS.md).
- **Small trusted surface.** Machines on one network need no server at all. A
  coordinator is optional, holds no data, no keys and no plaintext, and carries
  nothing that would be lost if it vanished — the reasoning is in
  [docs/DESIGN.md](docs/DESIGN.md) §8.

## How live sync works when the peer is asleep

This is the part that makes ITSaNAS different from both a backup tool and from
Syncthing.

Each of your devices keeps an **append-only operation log**: `Put{path, meta,
chunks}`, `Delete{path}`, each stamped with a device id and a Lamport clock.
Those log entries are batched into small segments, encrypted, signed, and
replicated to blind hosts exactly like file data. Hosts can order segments by
their signed sequence numbers without being able to read a single field.

So when your Raspberry Pi writes a file and then powers down, its log segments
are already sitting on other people's machines. Your laptop wakes up hours
later, pulls those segments from whoever happens to be online, replays them, and
converges — without the Pi ever coming back. Concurrent edits are detected by
version vector and materialised side by side as
`report.conflict-<device>-<sequence>.pdf`; nothing is silently overwritten and
nothing is lost.

## Repository layout

| Crate | What it does | Status |
| --- | --- | --- |
| `itsanas-crypto` | Identity, key schedule, sealing, blinded addressing, keystore | **implemented** |
| `itsanas-testkit` | The three published test users, their generated corpus and canaries | **implemented** |
| `itsanas-store` | Content-defined chunking, blob store, operation log, local index | **implemented** |
| `itsanas-sync` | Version vectors, log merge, conflict materialisation, convergence simulation | **implemented** |
| `itsanas-wire` | Length-prefixed framing and a stream-agnostic connection | **implemented** |
| `itsanas-discover` | Serverless discovery: signed announcements on the local network | **implemented** |
| `itsanas-tls` | TLS 1.3 with device authentication bound to the channel, no certificate authority | **implemented** |
| `itsanas-net` | Peer protocol, encrypted transport, sync sessions, proof-of-storage challenges | **implemented** |
| `itsanas-placement` | Rendezvous hashing, replication targets, repair planning | **implemented**: rendezvous order, repair planning, and availability-aware targets behind `placement = measured` (default `everyone`) |
| `itsanas-ledger` | The blocks several coordinators agree on | **implemented** |
| `itsanas-coord` | Device claims and revocation, measured availability, accounting, directory, coordinator protocol and server | **implemented** |
| `itsanas-coordinator` | The coordinator binary: address book and escrow locker | **implemented** |
| `itsanas-policy` | When and how much to sync: metered connections, battery, attention | **implemented** |
| `itsanas-folder` | A real directory mirrored into the store and back: import, export, delete, file watching | **implemented** |
| `itsanas-cli` (`itsanas`) | Command line and daemon: init, login, folder, put, get, sync, serve, daemon, doctor | **implemented** |

## Documentation

| Document | What is in it |
| --- | --- |
| [docs/LEDGER.md](docs/LEDGER.md) | Several coordinators, the blocks they agree on, and copies kept in chosen countries |
| [docs/HANDOVER.md](docs/HANDOVER.md) | **Start here to pick the project up cold** — state, decisions that must not be reversed, what is next |
| [docs/MVP.md](docs/MVP.md) | **What has to be true before this is worth using**, as tests you run on your own machines |
| [docs/ECONOMICS.md](docs/ECONOMICS.md) | **The bargain**: what a member gives, what they get, and what happens when they stop |
| [docs/PORTING.md](docs/PORTING.md) | **Which machines this runs on**, what is verified on each, and what a phone would still need |
| [FIRST-STEPS.md](FIRST-STEPS.md) | **Start here**: one command per kind of machine, then the five steps to two machines in step |
| [docs/REMOTE-SETTINGS.md](docs/REMOTE-SETTINGS.md) | A NAS or a server changed from your phone or another computer: how to choose it, use it, end it, and what it cannot do |
| [docs/QUICKSTART.md](docs/QUICKSTART.md) | **Get two machines syncing** — every command shown has been run, with its real output |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Global architecture: layers, data model, placement, coordinator, transport |
| [docs/ROADMAP.md](docs/ROADMAP.md) | **Roadmap versus current state** — what is built, what is not, with exit criteria |
| [Wiki](https://github.com/SigSegGit/itsanas/wiki) | **The roadmap as a picture**: milestone map, MVP acceptance grid, how a file travels. Drawn from ROADMAP.md and MVP.md; sources in `docs/wiki/` |
| [docs/DESIGN.md](docs/DESIGN.md) | Every mechanism explained in detail, including what was rejected and why |
| [docs/TESTING.md](docs/TESTING.md) | **Every test catalogued** with the property it proves, and what each CI job is for |
| [docs/TEST-USERS.md](docs/TEST-USERS.md) | The three published test identities, keys in plaintext |
| [SECURITY.md](SECURITY.md) | Threat model and how to report a vulnerability |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Build requirements, the CI gates, and the three house rules |

## Test users

Three test users — **Alice**, **Bob** and **Carol** — ship with the project,
with real identities and real data. Their recovery phrases are printed in full
in [docs/TEST-USERS.md](docs/TEST-USERS.md) so anyone can clone the repository
and reproduce every encryption, sync and adversarial test byte for byte.

Publishing working private keys is safe here because of three enforced
mechanisms: `Store::open` **refuses** those identities outright — the fixtures
have to go through an explicitly named testing constructor — the corpus is
**generated from source** so there is no data file to tamper with, and every
byte is **pinned by digest** and checked in CI.

```bash
cargo run -p itsanas-testkit --bin generate-fixtures
```

## Installing

On a Linux machine with nothing on it, including a Raspberry Pi:

```sh
curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/linux.sh | sh
```

Or from a checkout. One script per system, each of which checks the machine
before it changes anything, says what it found, and finishes by storing a file
and reading it back to prove the result works there:

```sh
sh install/linux.sh          # Linux, Raspberry Pi, the Freebox VM
sh install/macos.sh          # macOS, Apple silicon and Intel
sh install/android-termux.sh # Android, through Termux — a command line, not an app
sudo sh install/coordinator.sh   # the machine with a public address
```

```powershell
powershell -ExecutionPolicy Bypass -File install\windows.ps1
```

[install/README.md](install/README.md) has a column saying which of those has
actually been executed on the system it claims to install, because an installer
nobody has run is a hypothesis with a shebang.

The Termux script installs the **command line tool**, not the app
(`scripts/build-apk.sh` builds that), and Android will kill a daemon left running
overnight under Termux whatever you do about it. What it is for is the one thing
a phone is good for here — half the constants in this project are chosen for ARM
devices, and a phone is the ARM device most people own.
[install/android.md](install/android.md) says how to build the app, and
[docs/PARITY.md](docs/PARITY.md) what it does.

## Building

**Requires Rust 1.88 or newer** — the code uses let-chains, so edition 2024 on
its own is not enough and an older toolchain fails with a parse error rather
than a version message.

```bash
cargo install cargo-nextest --locked
cargo nextest run --workspace --all-features
cargo test --doc --workspace --all-features
```

`nextest` rather than `cargo test` because it runs each test in its own process
and can time it out: **one minute per test, terminating**, so a hang becomes a
failed test with a name instead of a job nobody stops. `cargo test --workspace`
still works and still passes; it just has no such limit.

Tests that pay the real 64 MiB Argon2id cost, stream 64 MiB, kill a store
mid-write or start daemons are marked `#[ignore]` so the normal suite stays fast
(their count is in [docs/TESTING.md](docs/TESTING.md)). CI runs them separately, in release:

```bash
cargo nextest run --release --workspace --all-features --run-ignored ignored-only
```

## Contributing

Bug reports and patches welcome. [CONTRIBUTING.md](CONTRIBUTING.md) has the
build requirements, the CI gates you can run locally, and four house rules
— a test that would fail without the change, an entry in
[docs/TESTING.md](docs/TESTING.md) saying what each proves, documentation
updated in the same commit as the code, and nothing merged that no code calls.

The last three are enforced by scripts rather than by review, because each was
written the day something shipped broken and nothing in the toolchain noticed:

```bash
bash scripts/check-catalogue.sh    # every test named in the docs exists
python scripts/check-messages.py   # `cargo fmt` eats line continuations in strings
python scripts/check-wired.py      # every public function has a caller
bash scripts/check-installers.sh   # the installers parse, and agree with Cargo.toml
```

## Licence

[GNU Affero General Public License v3.0 or later](LICENSE).

AGPL rather than a permissive licence on purpose: ITSaNAS is a networked storage
system, and the copyleft should follow it when it is run as a service, not only
when the source is redistributed.

Contributions are accepted only under the [Contributor Agreement](CLA.md),
which assigns their rights to the maintainer. The maintainer may also license
ITSaNAS on other terms.
