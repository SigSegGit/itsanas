# Roadmap vs Current State

This file is updated in the same change as the
code it describes. If it disagrees with the code, the code is right and this is
a bug. For picking the project up cold, read [HANDOVER.md](HANDOVER.md) first.

## Current state at a glance

| Milestone | Crate | Status |
| --- | --- | --- |
| M0 Repository, CI, licence | — | ✅ **done**, and the CI has now actually run |
| M1 Cryptographic core | `itsanas-crypto` | ✅ **done** |
| M1b Published test fixtures | `itsanas-testkit` | ✅ **done** |
| M2 Chunking and local store | `itsanas-store` | ✅ **done** |
| M3 Sync engine | `itsanas-sync` | ✅ **done** |
| M4 Network transport | `itsanas-wire`, `itsanas-tls`, `itsanas-net` | ✅ **done** |
| M4b Local discovery | `itsanas-discover` | ✅ **done** |
| M5 Placement and repair | `itsanas-placement` | 🟨 **placement by measured availability built behind `placement = measured` (default `everyone`); not run on the fleet** |
| M6 Coordinator | `itsanas-coord`, `itsanas-coordinator` | ✅ **done** |
| M7 Daemon, CLI, synced folder | `itsanas-cli`, `itsanas-folder` | ✅ **done** (2026-11-18): a folder that syncs, alerts that fire when copies run short or rounds reach nobody, and no command refused while the service runs |
| M8 Three-device bring-up | — | 🟨 the fleet runs every night since 2026-10-24 (`FLEET-CI.md`): the laptop, the VM and a runner away from home; the Pi skipped on its host key, and no power cut of all three yet |
| M11 A catalogue of known-but-absent files | `itsanas-store` | ✅ **done** |
| M12 Android shell | `android/`, `crates/itsanas-android` | 🟨 **the app is on phones and signed**: what it does is in [PARITY.md](PARITY.md), what is left to see on real phones in HANDOVER §8 29 and 28 |
| M9 Measurement | `itsanas bench` | ✅ **done**, and it corrected its own conclusion |
| M10 Pack files | `itsanas-store` | 🟨 a new store starts in packs since 2026-11-17 (`ITSANAS_PACKS=0` keeps one file per chunk); an existing store converts with `itsanas convert-packs`, run on the laptop's fleet node by the nightly run since 2026-11-18 (`FLEET-CI.md` row Q), and since 2026-11-24 on its own at the daemon's start when its disk has room for the copy (`red_team_an_old_store_converts_itself_but_never_fills_its_disk`) |
| M13 One-click install | `install/` | 🟨 six scripts; run end to end on Windows, Linux x86-64, **Linux aarch64 (the Freebox VM)** and macOS in CI, and on a **Raspberry Pi 4B on an SSD** by hand — `linux.sh`, `coordinator.sh` and the new `provision.sh`, which takes a freshly imaged machine to a running node in one command. No phone |

This table used to carry a per-milestone test count. Those numbers were a second
copy of what [TESTING.md](TESTING.md) already holds, and a second copy is what
drifts: the store row claimed 115 unit tests against a real 138, the transport
row was short by 19, and the coordinator row by 17. The counts live in one place
now, and `scripts/check-counts.py` reads that place back against the source on
every push.

**3093 test functions, 29 of them `#[ignore]`d into the slow job, and 1693 of
them red-team tests that pass when an attack fails.**

**Nothing here should hold data you care about yet**, but the reason has
narrowed. The cryptography, the local store, the merge rules, the transport and
the synced folder all work and are tested, and two daemons genuinely keep two
folders identical over an encrypted, mutually authenticated connection.

What is missing before this is a *network* rather than a personal sync tool:

- ~~**No coordinator server.**~~ Built. `itsanas-coordinator` serves the address
  book and the escrow locker; `itsanas coordinator`, `itsanas register` and
  `itsanas login --from` are wired. **Recovering an account from a passphrase
  alone works** — verified with the real binaries, not only in tests.
- 🟨 **Placement acts, behind a setting, and has never run on the fleet.** A
  node knows which peers hold each of its chunks, records it on every sync
  round, and `itsanas status` says whether the data exists anywhere else. By
  default (`placement = everyone`) every holder takes everything, which is
  right while there are fewer peers than copies wanted; `placement = measured`
  (2026-10-19, HANDOVER §8 7) chooses hosts by measured availability and lets
  surplus copies go (`MayEvict`). It becomes the default only after a week of
  its figures on the fleet (§8 7(a)).
- 🟨 **Where the account's machines are** (2026-12-03, HANDOVER §8 23): off by
  default, each machine says one point of itself to the account's others, sealed
  and signed, with no history (`itsanas locate`, Settings). Android and Windows
  read it from the system; a Mac, Linux and an iPhone are told by hand. Not yet
  watched on a real phone over a day.
- 🟨 **Application mode** (2026-11-25, HANDOVER §8 00): `itsanas app on` for a
  machine that backs up a program's data. A new file goes out two seconds after
  it is written; the other machines in the mode that are of the account or hold
  its data are dialled first in every round and alone every minute (peer
  protocol 13, `Request::AppMode`), and the snapshot's first line names the
  newest file its copies count covers (`newest M`).
- ~~**Nothing challenges a host on a schedule.**~~ Built. The daemon audits
  every peer it contacts on chunks **drawn at random** from what the ledger says
  that peer took, and a host that cannot prove it still holds one has that
  record withdrawn — after which the chunk counts as under-replicated and the
  same round re-uploads it. Unpredictability is the whole mechanism, and it took
  three attempts: least-recently-confirmed order was a *constant* (the sixteen
  lowest chunk ids, every round), and a plain random cursor was still guessable
  because seeking to the next record weights by the gap before it and the host
  knows every gap. The ledger is now ordered under a keyed hash the host cannot
  compute — measured, that is the difference between a host losing 10% of
  your data and passing 92% of audits, and passing 18%.

  **Watched working between two machines, 2026-09-01.** Two separate accounts,
  a Windows laptop and an aarch64 VM. The host's blob was deleted from its disk
  behind its back; the owner's next daemon round printed `FAILED 1 of 1 storage
  challenges — it is not holding what it said` and re-uploaded the chunk in that
  same round, after which rounds went back to 208 bytes of nothing-new. The
  host's store still contained neither the plaintext canary nor the file's name
  afterwards. Detection, sanction and repair, on hardware rather than in a test
  binary.

  Found while doing it: **the coordinator only found your own devices.**
  `daemon.rs` looks peers up as `coordinator::peers(node, node.store.owner())`,
  so a member could not discover *other members* to host with -- Alice had to be
  told `itsanas peer add` before she could reach Bob at all. Confirmed again on
  2026-09-06 between `nicolas` on the Pi and `voisin` on the VM: both registered
  with the same coordinator, and neither saw the other until an address was
  typed on each.

  **Half of this is fixed.** `itsanas peer find <username>` looks a member up by
  name and remembers where their machines are. It uses two requests the
  coordinator had always answered and nothing had ever sent -- `Lookup` turns a
  name into an account, `Peers` turns an account into published addresses -- and
  between them they are the difference between "I need my friend's IP address
  and port" and "I need my friend's name". Verified by removing the manually
  configured address for `partner` and recovering it from the username alone.

  **The guarantee is now measured, and measured honestly.** The question this
  project exists to answer is "could I get all of it back without this
  machine", and until 2026-09-06 nothing computed it. `status` reported chunks
  below a target, which buries the only number that matters.

  `Store::coverage` returns the **minimum** holder count across every live
  chunk, not counting this machine. A file is reconstituted from every one of
  its chunks, so a set of copies is complete only if each chunk is in it:
  ninety-nine per cent of chunks on three machines and one per cent on none is
  not 2.97 copies, it is **zero**. An average hides exactly the failure that
  matters and hides it in the direction of reassurance.

  `status` now leads with it:

  ```text
  could you get it all back without this machine?
    3 copies      any 3 other machines could rebuild all of it
  ```

  **And the number of copies is not the number of copies you can reach.** Two
  holders that are online a tenth of the time give, on average, 0.2 reachable
  copies. To have two reachable with any confidence at that availability you
  need on the order of thirty holders, not three. The arithmetic is a binomial:
  with `n` independent holders each up with probability `a`, the chance that at
  least `k` are up is the tail of `Binomial(n, a)`, and the target has to be
  solved from the availability rather than written down as a constant.

  `REPLICATION_TARGET = 3` is a placeholder that suits a household of machines
  that are nearly always on. It is wrong for a network of laptops, and wrongly
  reassuring, which is worse. With `placement = measured` the number of copies
  is no longer that constant (the three steps below, built 2026-10-19); with
  the default, `placement = everyone`, nothing has changed and the placeholder
  is still what `under_replicated` counts against.

  **Independence is the harder half.** Thirty holders in one timezone, on one
  ISP, or on one power grid are not thirty independent chances -- they go dark
  together, and a binomial computed as if they were independent overstates
  availability exactly when it matters. The coordinator measures per-device
  availability (`AvailabilityRecord`,
  `staying_up_raises_availability_and_going_away_lowers_it`), and placement
  does not read it: what it reads is what *this device* measured from its own
  sessions (`hours_this_node_did_not_try_are_not_counted_against_a_device`).

  Three things had to exist, in this order, and all three are now built behind
  `placement = measured` (2026-10-19, HANDOVER §8 item 7):

  1. ✅ **Report reachable copies, not copies.** `miss_ppm` is the probability
     that none of a chunk's proven holders is reachable
     (`unknown_availability_counts_as_unreachable`); `status` prints each
     device's measured share, longest absence and presumed-lost window
     (`a_device_with_weeks_of_history_reads_its_share_its_gap_and_its_window`),
     and, in `measured`, how many chunks are short of their target
     (`measured_shows_the_short_queue_and_the_census_slice`).
  2. ✅ **Derive the target from measured availability** instead of a constant.
     The goal is copies on at least two other accounts and a miss probability
     of at most 1 % (10 000 ppm), capped at 12 remote copies
     (`two_proven_reliable_accounts_satisfy_the_goal`, `the_cap_stops_the_search`),
     so a network of laptops asks for more copies than a network of servers.
  3. ✅ **Select for independence.** The worse of the independent product and
     the share of hours when none of the holders was seen
     (`correlated_hosts_need_more_copies_than_independent_ones_with_the_same_averages`),
     and distinct accounts first (`distinct_accounts_come_first`). Hosts seen
     lately from one network (/24, /48; overlays and loopback excluded) are
     one availability unit worth their best member, and a new network is
     tried after a new account
     (`red_team_two_holders_behind_one_router_count_as_one_for_availability`,
     `red_team_a_second_copy_goes_to_another_network_before_the_same_one`).

  Built, and not yet run on the fleet: `placement` defaults to `everyone`,
  which behaves as before. Placement only adds copies; the one removal, a
  host's permission to evict (peer protocol 10, `MayEvict`), marks chunks and
  never deletes (`red_team_eviction_deletes_nothing_when_the_marks_cannot_cover_the_need`).

  **A device can now say how much of its own account to hold.** `itsanas keep
  2G` sets a budget, and content beyond it is *never downloaded* rather than
  downloaded and deleted: the fetch declines before asking, the merge engine
  defers the operation exactly as it does for a sleeping peer, and
  `itsanas_store::catalogue` lists the file as known-but-absent for a client to
  fetch when it is opened. On a mobile connection the difference between those
  two designs is the whole point.

  This is deliberately **not** a cache with eviction. What is already stored
  stays; the limit stops more arriving, and `itsanas keep` says so out loud when
  the store is already over it. Eviction is a harder problem than it looks --
  dropping a live file's content means either writing a tombstone, which
  propagates a deletion nobody asked for, or forgetting the index entry, which
  the next sync round would simply undo. Recorded rather than half-built.

  `keep` and `pledge` are separate settings on purpose and are not
  interchangeable: one is room for your own data, the other room you offer
  others. Having a terabyte free is not agreeing to lend a terabyte, and wanting
  two gigabytes of your own says nothing about either.

  Since 0.1.38 a folder or a file can be kept always, before anything the
  budget chooses (`what_is_always_here_is_kept_before_anything_the_limit_chooses`),
  and `itsanas sizes` and Settings say what takes the space.

  A phone sends as many folders as its owner grants, each under its own name in
  `Phone/`: Settings lists them, adds and stops one, and the line that named the
  folder on the Files screen is an option, off by default (2026-12-02).

  What is still missing around this, and the user has asked for all of it:

  - **Choosing what to keep when it does not all fit.** The budget currently
    stops at whatever the sync round reached, which is arrival order, not
    importance. A selection -- newest first, a chosen folder, pinned files --
    is the difference between a budget and a useful budget.
  - **Network budgets.** `itsanas_policy::hosting` has the allowance per period;
    the bytes moved are not counted yet, and `metered` is not the same as cellular.
  - **Recovery by e-mail: not for now.** It would be the first identifying data at
    the coordinator, and it helps only someone who still knows their passphrase.
  - **The fleet's laptop.** `agent.ps1` has no `update` step for it.
  - **A pledge checked against real free space.** Nothing verifies that a node
    offering 100G has 100G, so the first honest failure happens when a peer's
    data will not fit.
  - **Ratio, paid capacity and copy count as settings.** Deliberately deferred,
    but the shape above is chosen so they fit: they are all numbers attached to
    the same two budgets.

  What this does **not** yet do, and it is the next thing:  What this does **not** yet do, and it is the next thing:  What this does **not** yet do, and it is the next thing:

  - **The ledger is optimistic.** A holder that vanished months ago still
    counts until an audit reaches it. So the number is an upper bound, and a
    node that has been away is indistinguishable from one that is gone.
  - **Nothing acts on it.** Falling below two complete copies is reported, not
    repaired: repair still chooses no peers, and nothing seeks new hosts when
    an old one leaves. That is the difference between a system that measures
    the promise and one that keeps it.
  - **Availability is not weighted**, as above. The replication target being
    three rather than two is not a fix for this; it is the same guess with one
    more copy.

  **And hosting is now mutual over one outbound connection**, which is the
  thing that actually decides whether somebody outside a network can take part.
  A round was push and pull, both started by whoever dialled, and in both of
  them the *dialled* side was the one that ended up holding data. So a member
  behind a router they do not control could be hosted and could host nobody --
  which in a system built on members holding each other's data is not an
  inconvenience, it is being unable to keep half of the bargain.

  Nothing about networks required that. It was a question nobody asked. The
  peer protocol gains `WantHosted` ("have you anything you would like me to
  hold?") and `Hosted` ("I have taken these"), and a round gains a third half.
  **One reachable side per pair is now enough**, and the reachable side can be
  the one machine somebody has a port forwarded to.

  Bounded on the side that matters: the peer names what it wants and the caller
  decides what it takes, checking its own pledge rather than trusting the
  request. The placement is recorded by the owner and then *checked* -- the
  storage challenges already in place are what turn a host's claim into
  evidence, exactly as they do for a chunk pushed the other way.

  Protocol version 1 becomes 2. An older peer answers `Refused` to the new
  question, which the caller treats as "this one cannot host for me" and not as
  a failed round.

  **What is still missing is the automatic half**, and deliberately so:  **What is still missing is the automatic half**, and deliberately so: nothing
  decides *who* to host with. `peer find` answers a question somebody asked by
  name. Choosing partners on its own is a policy this project has not settled --
  everyone on the coordinator? a quota? reciprocity? -- and guessing at it in
  the discovery code would settle it by accident.

  A host that fails three rounds in a row stops being sent new content, keeps
  receiving the log so it can still relay, and is handed one chunk a round —
  chosen by the owner, and the only thing it is then audited on. Each answered
  round pays off one failure, so coming back costs as long as falling did.
- **You cannot ask a running node anything except what it is doing.** Fixed by
  half on 2026-09-06: the daemon now writes what `itsanas status` would say to
  `<home>/status.snapshot` after every round, and `status` reads it when the
  store is locked, prefixed with how old it is -- "what it reported four minutes
  ago". The rendering is shared, so the snapshot cannot drift from the live
  output, and it is written to a temporary name and renamed so a reader never
  sees half of it.

  **`ls`, `put`, `get`, `pledge` and `folder` still refuse**, and a snapshot
  cannot help them: `ls` would be listing a stale copy of something that
  changes, and the other three need to write. Those need the real fix, which is
  the daemon answering over a local socket -- a request to the process that
  already holds the store rather than a second opening of it.

  The original entry, for what it was:

  The store allows one writer, and the daemon is it, so with the service up
  every command refused:

  ```
  itsanas: store: ~/.itsanas/store/index.redb is already open in another process.
  ```

  `status`, `ls`, `put`, `get`, `pledge`, `folder` -- all of them. On the three
  machines set up on 2026-09-06 the only way to see what a node holds is to
  stop it, look, and start it again, and `install/provision.sh` had to grow a
  stop-and-restart around its own configuration steps for the same reason.

  This is the most visible thing wrong with the product as it stands. Somebody
  who drops a file in the synced folder gets what they wanted; somebody who
  then types `itsanas status` gets a sentence about redb. The fix is not more
  locking: it is for the daemon to answer questions over a local socket, so
  `status` and `ls` are requests to the process that already holds the store
  rather than second openings of it. `put` and `get` follow the same way.

  Recorded here rather than in a comment because it is a product decision with
  a size, not a bug with a patch.

- ✅ **Fixed 2026-10-13: a coordinator killed outright keeps every account and enrolment it confirmed** (`crates/itsanas-coordinator/tests/crash.rs`, `red_team_a_coordinator_killed_mid_round_keeps_every_account_it_confirmed`: the real binary, killed after a non-durable announce, its state reopened from the test; sabotaged by making every write non-durable: red). Was: **Nothing tests the coordinator against a crash.** `announce` was changed on
  2026-09-06 to commit without waiting for the disk, on the reasoning that a
  presence announcement is a heartbeat the next round restores, while the
  writes that cannot be reconstructed -- accounts, enrolments, escrow,
  invitations -- keep the default durability. The reasoning is sound and
  **unverified**: an attempt to test it was written and thrown away because it
  could not fail. redb flushes when the `Database` is dropped, so an in-process
  reopen returns everything even when *every* transaction is made
  non-durable -- which was measured by making them all non-durable and watching
  the test pass anyway.

  Telling the two apart needs what `crates/itsanas-cli/tests/crash.rs` does for
  the store: kill the process mid-write and reopen from a different one. There
  is no equivalent for the coordinator, so the durability of everything it
  holds rests on reading the code.

- ~~**A device that is gone stays in the directory for ever.**~~ **Fixed**
  2026-09-06. The capability was already there and unreachable: `NodeClaim`
  carries a `revoked` flag, the directory has honoured it since it was written
  (`a_revoked_device_leaves_the_live_set`), and nothing could send one. So a
  device that was lost, reinstalled or sold stayed listed, and every other
  machine on the account dialled it every round and was correctly refused by
  the pinning.

  `itsanas device list` shows them and `itsanas device forget <id>` withdraws
  one. The claim is signed by the *user* key rather than the device's, which is
  what makes it possible at all: a machine that has been lost cannot sign its
  own withdrawal. It takes the twelve-character short form as well as the full
  id, because the short form is what the error naming a dead device prints.

  Measured on the laptop that had the problem: eleven mentions of the dead
  device in the log before, none in the log after.

  What remains: nothing ages an entry out on its own, so a device whose owner
  never runs the command stays listed. That is a smaller problem than having no
  way at all, and the automatic version needs a decision about how long absent
  is gone.

  **2026-09-15: the list could not show the device it existed to find.** It was
  built on `Peers`, which drops anything silent for a week — the lost laptop
  is exactly that. `Request::Devices` lists every live enrolment with its
  pledge and how long the coordinator has not heard from it, and answers only a
  live device of the same account
  (`a_member_s_device_list_includes_a_machine_that_has_gone_quiet`,
  `red_team_a_stranger_cannot_list_another_member_s_devices`). A coordinator
  older than the client closes the connection on it; the CLI then says it is
  showing only the reachable devices rather than passing the short list off as
  the account.

- **A username belongs to a key, and losing the key loses the name.** Same
  session, same cause: re-registering `sigseg42` from a fresh keystore is
  refused with `the username "sigseg42" is already registered to a different
  key`. That is the correct defence — otherwise anyone could take a name by
  claiming it louder — and it is also, today, unrecoverable without the 24
  words. The recovery path exists (`login --phrase-file`, and `login --from`
  through the escrow) and worked here; what does not exist is any way for the
  legitimate owner to give up a name they can no longer prove.

- ~~**Tombstones are never pruned.**~~ Decided by Nicolas, 2026-11-24, and
  built: the account keeps the traces of deletes for one of thirteen durations,
  ten days to five years, or for ever; a year by default, set in Settings'
  Trash section (`/api/traces`) or with `itsanas trash traces`. The daemon lets
  older traces go once a day (`traces::sweep`). The trade stays what it was: a
  machine switched off for longer than the account keeps traces may bring back
  a file deleted meanwhile, which the page says beside the choice. A delete
  dated before 2025 by a clock never set keeps its trace. Proved by the five
  tests named in TESTING.md under `traces`, `index` and `deletion.rs`.
- ~~**Anyone who can reach the coordinator is a member.**~~ Built.
  `--invite-only` admits a stranger only with a secret an existing member
  signed; the coordinator holds the hash, never a working code, and can refuse
  but not admit. This was the front door, and its absence meant every other
  defence in the project — audits, the reliability pause, the probation
  ladder, the keyed audit order — was aimed at an adversary with no way in.
  ECONOMICS.md §6 had named invitation as the answer and left it as a sentence.

  ✅ **Built 2026-11-25: a limit on how many people one member may invite.** A
  member offers at most `INVITED_PLACES` (10) places per 30 days, every use of
  a code counted; past that a new code is refused and a code already given still
  works (`red_team_a_member_invites_at_most_ten_places_a_month`). It slows a
  member inviting themselves; ten accounts a month each, from many members
  acting together, is still possible, and attribution is what shows it.
- ~~**Recovery from username plus passphrase is not wired.**~~ Wired:
  `itsanas login --username` fetches the container from the coordinator and
  opens it with the passphrase (`recover_from_coordinator`), end to end in
  `red_team_a_wrong_name_and_a_wrong_passphrase_read_the_same`.
- ~~**Never run on ARM.**~~ Done, twice over. **The Freebox Delta VM has run
  it**: aarch64 Ubuntu 26.04, 2 vCPU, installed on 2026-09-01 by the `curl | sh`
  one-liner on a machine with no compiler and no Rust, built in 5m37s, then
  **the whole suite passing with none failing** — 640 tests on 2026-09-01, a
  figure that moves as tests are added — the smoke check, and a benchmark that
  saves a document in a third of the laptop's time. `Test (macos-latest)` had
  also been running the whole suite on Apple silicon since CI first ran.

  ~~**Still never run on a Raspberry Pi.**~~ **It has, on two disks.** A Pi 4
  Model B, Debian 13, aarch64, first on an SD card on 2026-09-01: installed by
  the same one-liner on a machine with no Rust on it, smoke check passing
  natively. The test suite could not be run there — `rustc` died with `SIGBUS`
  on assorted small dependencies, varying between runs, on a Pi whose `ext4`
  had reported six `EFSCORRUPTED` block-bitmap errors at boot. That filesystem
  failed within the hour.

  **The same board, reimaged onto a 119 GB SSD, runs everything.** The whole
  suite passes natively, every binary, no failures — the first time it has run
  on a Pi — and so do all three `#[ignore]`d tests, including the crash test
  that kills a store mid-write a dozen times and the real 64 MiB Argon2id
  derivation. So the `SIGBUS` crashes were the card, as suspected, and said
  nothing about ARM.

  `itsanas bench` there is in M9 below. **The Pi saves a note in 0.7 ms, the
  fastest of the three machines, and the whole 256 MiB benchmark peaks at
  7.5 MiB of memory** — within a tenth of a millisecond and a tenth of a
  megabyte of what the failing card reported, which discharges the caveat that
  those figures needed repeating. The constants were chosen for a machine
  nobody had measured, and the machine turns out to be comfortable.

  The numbers surviving does not make it correct to have run that load on a
  filesystem already logging corruption; the check made beforehand was a single
  reading of an error counter, which cannot show a direction.
  `scripts/disk-health.sh` now takes two readings and reports what moved, with
  a control so a zero from a broken search is not read as a clean machine.

  What that leaves untested everywhere: **redb on an SD card under sustained
  write**. This fleet no longer contains an SD card, so answering it now needs
  hardware nobody here has.

- CI also cross-builds
  the workspace for aarch64 and then runs **the whole test suite** on that
  architecture under `qemu-user-static` — the whole suite bar the three
  `#[ignore]`d, none fail —
  followed by `scripts/smoke.sh`: an account, a 24-word phrase, a 350 KB file
  across five chunks read back byte for byte, `doctor` clean.

  That answers all three things ARM changes *at the level of instruction
  semantics*: blake3's NEON path hashed every chunk in every store test, redb's
  memory mapping wrote and reopened the index 167 times, and `ring`'s aarch64
  assembly ran a real TLS handshake over a real socket in `itsanas-tls` — which
  the smoke test alone would not have touched, since it never opens one.

  It is not the same as running on ARM, and the first version of this paragraph
  said "settles", which is too strong. `qemu-user` executes aarch64 instructions
  on this runner's x86 kernel, and reports an emulated CPU's features to any
  library that picks its code path from them. `docs/PORTING.md` §3 lists what
  that leaves open.

  **Real ARM silicon was already covered and nobody had noticed.**
  `Test (macos-latest)` runs the whole suite on Apple silicon and has since CI
  first ran — a genuinely weakly-ordered machine with genuine NEON — and
  `install/macos.sh` now runs there too, finishing with
  `PASS: ITSaNAS stored and returned a file -- native arm64`. The job is called
  "Test (macos-latest)", which is why it never read as an ARM job. What the
  emulated Linux run adds is the *Linux* half of `aarch64-unknown-linux-gnu`:
  glibc, ext4, and a kernel that pages differently.

  What emulation cannot touch is the part that made the Pi worth worrying about:
  a 4B has 1 GB of RAM and a runner has 16, and nothing here says the index
  fits. Nor has anything met an SD card. `install/linux.sh` now ends by running
  the same smoke script on the machine it just installed on, so the answer for a
  real Pi is one command away from whoever has one.

---

## Done

### M0 — Repository, CI, licence ✅

- Cargo workspace, Rust 2024 edition, MSRV pinned and enforced.
- AGPL-3.0-or-later.
- CI with 14 jobs: one that decides what a pull request tests (see
  "Selective CI" under Known ceilings), lint (format, clippy at `-D warnings`, rustdoc, and the
  five checking scripts), tests on Linux/Windows/macOS, expensive `#[ignore]`d
  tests, **the installers actually installing** on a machine of each kind, an
  aarch64 build that then runs the whole suite under emulation, an Android
  compile check, MSRV check, dependency advisories and licence audit
  (`cargo-deny`), coverage, and the MVP acceptance kit run between three local
  nodes, where every check must pass once and fail once, and a last job that
  fails the run on any warning annotation. Dependabot proposes action and
  crate patch updates weekly.
- Daily scheduled CI run, always in full, so a new advisory -- or a new rustc,
  or a new runner image -- surfaces without waiting for a push.

**It had never run.** The workflow was written in the first week and the
repository was not published until 2026-08-31, so the first execution was also
the first time any of it was tested. Six jobs passed on the first attempt,
including two that had never had any evidence behind them: the macOS test run
and the aarch64 cross-build for the Raspberry Pi. Three failed, and all three
were real:

- **clippy.** The CI toolchain was five releases ahead of the machine this was
  written on, so three of its lints had never been seen here. Six errors: four
  `chunks_exact(2)` on hex digits, now `as_chunks::<2>()`, which reads the pair
  as a `[u8; 2]` and drops two bounds checks with it; one redundant borrow; and
  one `map(...).unwrap_or(true)` in the test asserting a host cannot read its
  guest's files. That last one was worth the trip: the assertion read
  `read_file("anything")` — a name no store would ever hold — inside a loop,
  with an error counted as a pass. It now reads the paths the fixture actually
  wrote and fails on an error, and it was checked by making the host gain the
  file and watching it fail. The local toolchain is updated to match CI,
  because a gate that is weaker on the developer's machine is not a gate.
- **Android.** The job's own comment claimed the crates it checks were "pure
  Rust" and needed no NDK. `blake3` compiles C for its SIMD backends, so even
  `cargo check` needs a cross compiler. The job now resolves one from the
  runner's NDK and fails with a readable message if there is none.
- **`cargo-deny`.** `chacha20 0.10.1` had been yanked. The reason is an SSE4.1
  intrinsic in the SSE2 backend of the RNG and 64-bit-counter variants — code
  this project never calls, since it uses `XChaCha20Poly1305` only, so the
  exposure was nil. Updated to 0.10.2 regardless: `yanked = "deny"` is the
  policy precisely so the question gets asked.

The same pass found the Android step running with its line continuations eaten
and thirteen literal spaces in their place, from the day it was written — the
third time that has happened here, and the first time it was in a file
`cargo fmt` never touches. `check-messages.py` now reads commands as well as
messages, and the step is written as a YAML folded scalar so there is no
backslash left to lose.

### M13 — One-click install 🟨 (`install/`)

Five scripts: `linux.sh` (which covers the Raspberry Pi and the Freebox VM),
`macos.sh`, `windows.ps1`, `android-termux.sh`, and `coordinator.sh` for the
machine with the public address. `install/README.md` carries a table saying, for
each one, whether anybody has run it on the system it claims to install --
because an installer nobody has run is a hypothesis with a shebang.

Three have been run end to end. **Linux on aarch64**, on the Freebox VM, through
the one-liner, on a machine with nothing on it — the case the script was written
for and the first time it met one. **Windows**: built the workspace,
installed both binaries, put them on PATH, changed nothing on a second run, and
stored a 341 KiB file and read it back byte for byte, under PowerShell 5.1 rather
than 7 because 5.1 is what the script promises to support. **Linux**: twice on a
bare Ubuntu with no toolchain, and then through the `curl | sh` one-liner the
script has advertised on its fourth line since the week it was written and which
nobody had ever run.

That one line was broken three ways, and every one of them was invisible from
reading it. The URL was a placeholder. `ITSANAS_REPO` was required rather than
defaulted, so the piped path — which has no checkout — died at "nothing to
build". And under a pipe **stdin is the script**, so the first `read` would have
consumed the lines the shell had not executed yet and run a truncated program.

Running it then found two more. The systemd unit is written with an unquoted
heredoc, and a comment inside it explained the leading dash on
`ReadWritePaths` using the phrase "created by `itsanas init`" — in backticks.
The shell ran it: a usage error appeared in the middle of the install and the
unit on disk read "created by , so enabling the service". And the smoke step
read `$SOURCE_DIR`, which only `--source` sets, so the verification every
installer supposedly ends with was skipping itself on both of the usual paths
and announcing "not in this checkout" from inside a checkout.

Five defects on the primary entry point, none of them findable by reading.

The architecture refusals are exercised by faking `uname`, and the coordinator's
`--check` against a free port, a busy one, a present binary, an absent one and an
all-private address list. What none of that touches is the machines the project
is for: the Mac, the Pi, the phone and the Freebox VM are all untried, and
`install/README.md` says so in the column that exists to say it.

Every member installer now ends by proving its own work rather than by running
`itsanas --version`, which only says the kernel can execute the file.
`scripts/smoke.sh` creates an account, checks the recovery phrase is still 24
words, stores a file across several chunks, reads it back and runs `doctor`; CI
runs the same script under aarch64 emulation, so what a person sees on their own
Pi is what CI checked. Windows has no `sh`, so `windows.ps1` writes the same
steps out. The coordinator is the exception: it has no store to exercise.

What `scripts/check-installers.sh` refuses, each item because it happened:

- a script that does not parse, or that uses bash syntax while declaring POSIX
- a script missing from `install/README.md` -- the first version of the checker
  named two files by hand, so `coordinator.sh` was written and checked by
  nothing, which is the failure the checker exists to prevent, committed inside
  the checker
- a Rust version that disagrees with `Cargo.toml`, because a machine that passes
  the installer's check and then fails to compile is the worst possible order
  for those two to disagree
- a systemd `ReadWritePaths` without the leading dash that lets a unit start
  before the path exists -- the member unit listed `~/.itsanas`, which
  `itsanas init` creates, so enabling the service before initialising failed
  with an error about mount namespaces
- a 32-bit userland that `linux.sh` does not refuse. Its list was
  `armv7l|armv6l`, and a 64-bit Raspberry Pi running a 32-bit image reports
  **armv8l** -- the exact case the error message describes, waved through with
  "untested architecture" and left to fail an hour into the build. 32-bit x86
  was let through too. The checker now fakes `uname` and tries all seven
  spellings.

### M1 — Cryptographic core ✅ (`itsanas-crypto`)

Implemented:

- **Identity.** 32-byte master secret ⇄ 24-word BIP-39 recovery phrase.
  Domain-separated key schedule via BLAKE3 `derive_key`: Ed25519 signing,
  X25519 agreement, chunk root, blinding key, oplog root.
- **Device keys.** Generated per machine, independent of the master secret, so a
  lost laptop is withdrawn without rotating the user's identity. Not a stolen
  one whose passphrase is known: every keystore also holds the master secret,
  and nothing rotates an identity (DESIGN.md, "Device keys sit outside the
  tree").
- **Sealing.** XChaCha20-Poly1305 in two modes — deterministic (content-addressed
  chunks, enabling deduplication and remote audit) and randomised (log segments).
  Ciphertext bound to owner, purpose, address and format version.
- **Blinded addressing.** Chunk ids are keyed hashes of the content hash, so they
  deduplicate for the owner and reveal nothing to a host.
- **Keystore.** Argon2id-sealed container for the master secret, used both as the
  on-device keystore and as the coordinator-hosted escrow blob. KDF parameters
  are bound into the associated data, so cost downgrade attacks fail.
- **Published-identity ban list.** Production refuses the three fixture users
  whose keys are printed in the docs.

Device certificates and revocation moved to `itsanas-coord` (`claim.rs`), where
they belong: they are statements a coordinator records, not primitives. Key
wrapping to other users is deliberately unbuilt — mutual *storage* needs no key
exchange, so `UserKeys::agree` is kept, tested and unused until sharing exists.

### M1b — Published test fixtures ✅ (`itsanas-testkit`)

Alice, Bob and Carol, with real recovery phrases published in
[TEST-USERS.md](TEST-USERS.md), a generated and digest-pinned data corpus, and
per-user canary strings for on-disk plaintext-leak detection.

---

### M2 — Chunking and local store ✅ (`itsanas-store`)

Implemented:

- **FastCDC chunking** with normalised cut masks, 16 KiB / 64 KiB / 256 KiB by
  default. The 256-entry gear table is *derived* from BLAKE3 under a fixed
  domain string rather than pasted in as a magic constant, and pinned by a
  digest test — because if two devices ever disagree about chunk boundaries,
  deduplication silently stops working across the whole network.
- **Content-addressed blob store**, two-level 256-way fan-out, atomic
  write-then-rename, staging swept on open so a power cut leaks nothing.
  It only ever sees ciphertext; it has no access to a key.
- **Operation log** with sealed bodies in signed plaintext envelopes, so a blind
  host can order and serve segments it cannot read. Segments are **chained** —
  each names its predecessor — so a host cannot drop one from the middle of a
  chain undetected.
- **Transactional index** (`redb`): path → chunk list and chunk → refcount move
  in one transaction, because a crash between them would let garbage collection
  delete live data.
- **Garbage collection** with a grace period, and an integrity check that
  reassembles and re-hashes every file.
- **Path validation** that rejects traversal, absolute paths, backslashes and
  Windows device names — the paths in a peer's log are attacker-controlled input
  the moment the sync engine starts materialising files.

**Exit criteria — met.** `alices_entire_corpus_round_trips_byte_identical`,
`no_users_plaintext_ever_touches_the_disk` (both canaries scanned against both
stores, with a vacuity check proving the canary is really in the plaintext), and
`an_insertion_at_the_start_of_a_large_file_reuses_almost_every_chunk`.

Known gap, deliberately deferred: a host can still truncate the *tail* of a
segment chain and serve an internally consistent prefix. Detecting that needs
signed, timestamped head records gossiped between peers, which is M3/M4 work.
The limitation is documented at the top of `oplog.rs` rather than papered over.

---

### M3 — Sync engine ✅ (`itsanas-sync`)

Implemented:

- **Version vectors** with happens-before comparison and concurrency detection.
  Ordering never consults a clock: the machines disagree about the time, and the
  cost of getting the order wrong is silently discarding someone's work.
- **Log merge and replay** across devices, driven by a decision table covering
  every combination of local state and incoming claim.
- **Conflict materialisation** as sibling files. Both versions always survive.
  The winner of the original path is chosen by a deterministic total order on
  `(device, sequence)`, because a rule two devices could disagree about would
  make them overwrite each other forever instead of converging.
- **Tombstones**, so a device that was asleep during a delete does not resurrect
  the file when it returns.
- **Delete/edit races** resolved asymmetrically: a delete that demonstrably saw
  the edit is honoured, a delete merely concurrent with one loses. An unexpected
  resurrection costs a second to undo; a lost edit is unrecoverable.
- **Deferred operations**, for when a segment arrives before the chunks it names.
  Local state is left untouched and the operation is retried, rather than
  materialising a file whose content cannot be read.
- **A deterministic multi-device simulation** (`sim`) with injectable partitions
  and power cycles. Real stores, real chunking, real sealing, real signatures;
  only the network is simulated, by a `Cloud` that stands in for blind hosts.

**Exit criteria — met.** 19 convergence scenarios, including
`a_device_that_never_comes_back_still_gets_its_work_to_everyone_else`,
`the_final_state_does_not_depend_on_the_order_devices_sync_in`, and
`a_long_run_of_alternating_partitions_still_converges`. Nothing uses randomness
or wall-clock time, so a failure reproduces exactly.

One bug the tests caught while being written: a resolved conflict was re-resolved
on every subsequent sync round, so a settle loop that stops when nothing changes
would never have stopped.

**Still outstanding for M3:**

- File watching (`notify`) with debounce and a periodic full rescan. Deferred to
  M7, where the daemon that would own the watcher actually exists — until then
  there is no long-running process for it to run inside.

---

### M4 — Network transport ✅ (`itsanas-wire`, `itsanas-tls`, `itsanas-net`)

Implemented:

- **Framing** with a fixed header, an explicit length and a hard ceiling.
  Every byte comes from a stranger's computer, so the decoder is deliberately
  boring: no recursion, and no allocation sized by a number the peer chose until
  that number has been checked.
- **Peer protocol**: hello with version negotiation, head announce, segment
  fetch with resume, chunk fetch, batched *which of these do you lack*, chunk
  and segment push, and storage challenges.
- **A service layer** that answers requests from a store and a vault, with no
  sockets in it, so every rule about what a peer may obtain is tested directly.
- **A vault** (`itsanas_store::Vault`) holding other users' sealed objects. It
  takes no keys in any constructor, so there is no code path from "a peer asked
  me something" to "I decrypted something of theirs".
- **A TCP transport** with timeouts, which refuses to bind a non-loopback
  address unless explicitly overridden.
- **Sessions**: push and pull halves that compose into a full sync round.
  Fetched segments are retained in the vault, which is what lets a node relay
  one device's work to another and gives the next pull a free resume point.

**Encryption and authentication** (`itsanas-tls`). Every connection is TLS 1.3,
with both ends proving which device they are.

Authentication sits *above* TLS rather than in the certificate. The obvious
design puts the device's Ed25519 key in its certificate and compares it against
the expected id, which needs X.509 parsing in the trusted path to get the key
back out. Instead the certificates are anonymous and regenerated every start-up,
and each side signs the TLS session's **exporter value** with its device key. A
man in the middle who terminates TLS has two sessions with two different
exporters, so a proof from one is worthless in the other and they cannot make
their own. Two things fall out: no certificate parser anywhere, and an observer
cannot correlate two connections by their certificates.

`ring` rather than the default `aws-lc-rs` provider: aws-lc-rs needs cmake and a
full C toolchain, which makes cross-compiling for the Pi markedly harder.

This removed `Exposure` and the CLI's `--allow-public`. Both existed only
because the transport leaked chunk identifiers, sizes and timing; keeping them
would be cargo cult. The default listen address is now `0.0.0.0:9797`, because a
node in a network has to be reachable.

**Exit criteria — met.** Two processes sync a real file over a real socket; a
host stores a stranger's data and cannot read a byte of it; a host relays one
device to another it never met; concurrent edits converge over the wire; a
recording of everything written to the socket contains no plaintext; dialling a
device and reaching a different one is refused.

**Still outstanding for M4:**

- **A real fuzzing campaign** (`cargo-fuzz`) against the decoder. 🟨 Since
  2026-11-24 every peer and coordinator message is decoded in tens of
  thousands of damaged copies on every CI run, deterministically
  (`itsanas_testkit::mutate`; `red_team_no_damaged_frame_crashes_or_stalls_the_decoder`,
  `red_team_no_damaged_message_crashes_or_stalls_the_decoder`), on top of every
  truncation and single-bit corruption of a valid frame. Not coverage-guided:
  a fuzzer that steers by the code it reaches finds inputs these seeds never
  draw, and needs a nightly toolchain CI does not run.
- ~~**An address lookup costs the coordinator a full table scan.**~~ **Fixed
  2026-09-18, the same day it was measured.** `peers_of`, `devices_of` and
  `contributions` walked `live_claims()`, which deserialises every claim in the
  directory and then filters by account: one member's lookup cost O(devices in
  the whole network), so the coordinator's work grew with the square of the
  fleet. Claims are now kept in a second table keyed by **account then device**
  (`CLAIMS_BY_OWNER`), written in the same transaction as the claim itself, and
  a lookup is one range scan over that account's own rows.

  Measured with `cargo test -p itsanas-coord -- --ignored --nocapture`
  (`measure_what_one_lookup_costs_across_a_fleet`), on the laptop:

  | devices in the directory | before | after |
  | --- | --- | --- |
  | 0 | 5.2 µs | 6.4 µs |
  | 500 | 575 µs | 7.6 µs |
  | 1500 | 1.51 ms | 6.8 µs |
  | 3000 | **2.58 ms** | **~8 µs** |

  The curve was linear in the size of the whole network and is now flat. A fleet
  of 3000 machines on the default 300-second round asks about 10 lookups a
  second, which went from 2.6 % of a core to about a ten-thousandth of one. The
  after column is the median of four runs; one run reported 23 µs, which is
  machine noise rather than a number to plan against, and it is recorded here
  rather than dropped.

  What this did **not** fix: every round still dialled the coordinator once, so
  the *number of requests* was O(nodes × rounds). Since 2026-09-29 (§8 0o
  phase 2a) a round dials it only at start, when the address changes, and
  hourly: O(nodes × hours), 24 connections a day for a machine that does not
  move instead of 288, with the read on the same connection. Since phase 2b.1
  (the same day) that read is signed: each address carries its device's
  signature, a client drops and reports any that fails, and it reads the old
  unsigned list only from a coordinator it has not yet seen sign -- once it
  has, a coordinator hanging up on the signed question is a failed read, not
  a reason to believe it. Since phase 2b.2 that memory, and the signed
  addresses with which of them last worked from here, survive a restart in
  `<home>/address-book`, checked again on load as on the wire, and since
  2b.3 each with the owner's claim when the coordinator sent one -- what a
  peer may be handed. Since peer protocol 6 (2b.3, the same day) peers of one
  account exchange them (`Request::Presences`), each row checked for both
  signatures and this account, only for a machine the book already holds, and
  never older than what it holds. The hourly read stays unconditional, by
  decision: only it learns a machine enrolled later, and it rides on the
  hourly publication's connection. A presence dated more than
  `MAX_CLOCK_SKEW` ahead no longer blinds the relay (2026-09-30): it is
  refused when relayed and ignored as "the latest" when held.

- **The disk bound (1b) on pulls: what it covers and what it does not.**
  Since 2026-09-30 a pull asks `Store::pull_room` per file, before its first
  chunk, and a file that would take this device past `local_ceiling` is left
  on the other machines (`Applied::NoRoom`, counted as deferred) -- nothing
  of it fetched. Only the disk half applies: a pulled file is already in the
  account. `held` now counts other accounts' bytes only
  (`Node::held_for_others`): our own devices' pushes land in the vault too,
  and counted as hosted they loosened the reserve by their own size. What is
  left, each named by the `itsanas-redteam` pass on this change:
  - **`itsanas get` of a released file is not bounded, by decision**: it runs
    in a fresh process whose ceiling is the one `Node::open` sets (none), and
    a person asking for their own file back should get it, not a refusal
    worded as "no machine would serve it". Same for `itsanas-drive`.
  - **A file refused for room freezes the applied-markers** (`session/pulling.rs`,
    `note_applied` only after a round with nothing deferred), so every
    round replays the peers' chains until the disk is freed. Required -- an
    advanced marker would never retry the file -- and it costs a replay a
    round; `red_team_a_file_refused_for_room_is_fetched_once_room_is_made`
    drives it through `session::pull` over a socket.
  - **The refresh fails open**: the daemon and `itsanas sync` print a
    `bound_writes` error and pull under the last bound (none if there never
    was one); Android's sync stops on it instead.
  - **A pull into a synced folder writes two copies** (store + folder):
    charged both since 2026-10-01 when the folder shares the home's volume,
    and bounded by the folder volume's free space when it does not
    (`FolderCopy`, `red_team_a_pull_charges_the_folder_copy_too`). A volume
    mounted inside a folder on Windows reads as the same drive: charged twice.
  - **Chunks are charged in plaintext and again when already here** (dedup),
    which errs towards refusing; chunks fetched for a file then deferred for
    a *missing* chunk are on disk and uncounted, as before.
  - The wiring (daemon loop without a folder, `sync_folder`, Android sync)
    has no test of its own: the engine and node halves are tested, the three
    call sites are read, not run.

- **Named instances (0p): what `itsanas migrate` does not do.** It renames
  `~/.itsanas` to `~/.itsanas-<account>` and *prints* the service changes
  rather than making them; that advice has not been run on systemd or the
  Task Scheduler. A daemon started between the lock check and the rename
  keeps writing, through its open files, into the renamed home (no loss; on
  Windows the rename fails instead). After a migration, `clean.sh` without
  `--instance` looks at `~/.itsanas` only and leaves the named homes' data
  in place -- the safe direction, but it does not say so.

- **NAT traversal.** 🟨 Since 2026-10-07 the daemon asks the home router to
  open its port by `UPnP` IGD (`upnp.rs`, HANDOVER §8 0w (6b) 5a) and
  announces the router's public address when nothing was written; a router
  that refuses, a box behind a box and NAT-PMP-only routers are still the
  case below, except that since 2026-10-13 such a node with a global IPv6
  address announces it instead of its private IPv4 (`prefer_global_ipv6`;
  on Windows too since 2026-10-30, which listens on `0.0.0.0` and `[::]`
  as two std sockets, and macOS and Windows keep the address announced
  last through a temporary-address rotation, `sticky_ipv6`, never across
  a renumbered prefix). A global IPv6 address is not taken as proof of a
  way in: a firewall (Windows Defender's, a home router's) may drop every
  caller, so such a node still parks on a relay until a caller from
  outside has arrived over IPv4, the family an IPv4-only caller needs
  (fleet run 48122608388)
  (`red_team_a_global_ipv6_address_alone_does_not_stop_a_machine_parking`,
  `red_team_a_neighbour_on_the_same_ipv6_network_is_not_a_caller_from_outside`); NAT-PMP is tried after
  UPnP; every dialler accepts a list of addresses, and announcing a router's
  port together with the global IPv6 address is ready for the next release
  (2026-10-13). A router's yes is not proof: since 2026-10-23 a port it
  opened that the coordinator's probe disproves (a hand-made forward of the
  same port to another machine answered, or nothing did) stops being
  published, and the machine parks on a relay like one whose router refused
  (`red_team_a_router_port_that_reaches_another_machine_is_withdrawn`). A node behind NAT can push but cannot be dialled. Partly
  mitigated already: `session::drain_vault` means a node that only ever accepts
  connections still learns what was pushed to it. Hole punching and relay
  fallback would want QUIC, which is now an optimisation rather than a
  prerequisite for security.

  **2026-09-18, second half of the same day: the client now says what is
  wrong.** A node cannot tell whether anything can reach it, and a member whose
  forward is broken looked exactly like a member who was switched off. The
  listener now counts connections by whether they came from a public address --
  free evidence, because they arrived anyway -- and `Request::CheckMe` makes the
  coordinator dial the address this device *announced* and complete a
  device-authenticated handshake, so "an open port" is not mistaken for "you are
  reachable". `itsanas doctor` prints out, in, and what it would dial. Asked on
  change rather than on a timer, one per device per hour, four at once, three
  seconds each. A round also stopped dialling the coordinator twice: 576
  connections per node per day became 288, and §8 0o phase 2a (2026-09-29) took
  a machine that does not move to 24 -- a healthy round no longer dials it.

  **2026-09-18 narrowed the gap without closing it.** A machine that *can* be
  reached now says so and is reached: `itsanas announce <host:port>` publishes
  the address that works from outside, verbatim and with its own port, so a
  forwarded port or a global IPv6 address is usable; the wildcard listener takes
  a dual-stack socket, so IPv6 -- the one route between two houses that costs
  nothing per machine and asks nobody for anything -- reaches a node at all; a
  name is dialled at every address it resolves to; and the addresses that cannot
  work from where a node stands are dialled last, with a five-second timeout
  instead of thirty. What is still missing is the case where *neither* side can
  be dialled, which is two machines that both move. That is hole punching, and
  it is [HANDOVER.md](HANDOVER.md) §8 0o phase 3.

---

### M4b — Local discovery ✅ (`itsanas-discover`)

The first piece of the decentralisation decision recorded in
[DESIGN.md](DESIGN.md) §8: the job the coordinator does *not* need to do.

A node broadcasts a **fixed 147-byte announcement**, signed by its device key,
on UDP 21037. Because a `DeviceId` is the Ed25519 verifying key, a receiver
checks the signature with no prior contact and no key distribution, so nobody
can advertise a device they do not hold.

Deliberate properties, each with a test:

- **The address is not in the packet.** Only the port is; the address comes from
  the UDP source, so a node cannot advertise a different machine.
- **The sender's clock decides nothing.** A Raspberry Pi 4 has no RTC and
  announces itself believing it is 1970. Superseding by sender clock would make
  a rebooted Pi unreachable until NTP ran.
- **The table is bounded and known peers are protected.** Device ids are free
  keypairs, so a flood is cheap; a flood can deny discovery of *new* peers and
  cannot evict one that has already answered.
- **The owner field is a hint, never an authorisation.** Binding a device to a
  user needs an owner-signed claim, which a bare LAN cannot supply. It orders
  the dial list and nothing else.

Verified by running it, not only by tests: a daemon on this machine reported
`found another user's device d56e4ff7dca9 at 192.168.19.1:9797` from a real
IPv4 broadcast sent by `cargo run -p itsanas-discover --example probe`.

**One bug found by running rather than testing.** `Lan::bind(0)` used the same
number for the local port and the broadcast target, so an ephemeral bind sent
every announcement to `255.255.255.255:0` — accepted by the operating system,
delivered to nobody, reported as five successful sends. Now
`announcing_to_port_zero_is_refused_rather_than_sent_into_the_void`.

**Not covered:** IPv6 multicast, and interface selection — IPv4 global broadcast
leaves by the default route only, which is right for a house and wrong for a
machine with several networks.

**2026-09-15: the port is shared between nodes on one machine.** It used to
refuse a second bind, on the reasoning that two nodes on a machine were a
mistake; the second node then ran with discovery silently off. Two accounts on
one machine is now supported (named instances in the provisioners), so every
node binds 21037 with `SO_REUSEADDR` (and `SO_REUSEPORT` on macOS and the
BSDs, which need it for a wildcard broadcast port) and each hears every broadcast
(`two_nodes_on_one_machine_both_hear_the_discovery_port`). Sound only because
nothing is sent unicast to the port. **A node on an older build still takes
the port exclusively**, and on Windows a sharing bind beside it fails with
"access denied" (error 10013): every node on a machine has to be upgraded
before a second one can share.

---

### M5a — The placement ledger ✅ (`itsanas-store`)

The coordinator's hardest job, removed rather than implemented.

Placement was going to come from a coordinator-published **signed node-set
epoch**, so every peer computed identical rendezvous placement "with no
agreement protocol". That phrasing hid the problem: requiring every peer to hold
the same membership list *is* an agreement protocol. It was consensus by decree.

It is also unnecessary. A global content store must answer "who holds this
block?" for an arbitrary asker; ITSaNAS never asks that. Every chunk has exactly
one owner, who already keeps an operation log of it — so the owner can simply
record where they put it.

- `HOLDERS` table, keyed `chunk_id || device_id`, so every holder of one chunk
  is a contiguous range.
- Filled by `session::push`, from information the round already had: whatever a
  peer did *not* ask for, it already holds. The ledger therefore **converges on
  every sync** rather than only recording new uploads, which is what lets a
  restored device learn where its data lives by asking instead of re-uploading.
- `under_replicated(target)` counts this device, so a target of three asks for
  two elsewhere. That convention is pinned by a test, because off-by-one here is
  invisible until two machines die instead of three.
- `itsanas status` answers the question a backup tool exists for:

```text
is it anywhere else?
  NO             1 of 1 chunks exist only on this machine
  below target   1 chunks are on fewer than 3 machines
                 run `itsanas sync`, or add a peer, to spread it
  placements     0 recorded
```

Verified by running two real nodes: before a sync the answer is `NO`, after one
it is `partly`, and a second round sends nothing while the ledger stays intact.

**Cancelled as a result:** signed node-set epochs. Nothing needs them.

---

### M5b — Placement and repair 🟨 (`itsanas-placement`)

The **hosting** half arrived early, because M4's protocol needed somewhere to put
other people's data: `Vault` stores and serves foreign sealed objects, verifies
segment signatures before accepting them, refuses a segment that does not
continue the chain it already holds, and enforces a pledged-capacity limit.

Implemented:

- **Rendezvous hashing with capacity weights**, and **no floating point**.
  `DESIGN.md` originally specified `weight / -ln(uniform_hash(…))`, which is
  correct mathematics and a latent bug: `f64::ln` is libm-dependent, two
  platforms can differ in the last ulp, and when two candidates land that close
  the Pi and the laptop disagree about where a chunk lives — silently, with no
  error and no way to notice except by losing data. The weighting is done with
  integer slots instead: a node's score is the highest hash across its slots,
  and the chance of holding the swarm's highest hash is exactly its share of the
  slots. Same proportionality, computed identically everywhere.
- **A slot cap**, so one enormous pledge cannot concentrate the network's data
  on the single machine most worth attacking.
- **Owner affinity**: a user's own devices always appear in their own replica
  sets, so a user whose peers have all left can still read their own files.
- **Repair planning**: which chunks are short of the replication floor, what to
  send where, and what is still at risk afterwards. Pure — no sockets, no store,
  no clock — so the cases that matter (nothing holds this chunk; the swarm is
  too small to meet its own floor; a holder has left) are ordinary unit tests.
- **Repair never plans a deletion.** An over-replicated chunk is wasted space; a
  wrongly deleted one is gone. Reclaiming excess needs certainty the other
  copies exist, which needs scheduled storage challenges.
- **An offline node is not a reason to move data.** Placement is computed over
  the whole swarm and only the *sending* is restricted to what is reachable, so
  the network does not churn every time somebody shuts a laptop.

**Exit criteria — met for the decision, not the execution.** Removing a node
from a 20-node swarm disturbs only chunks that node held, and *zero* chunks move
between two surviving nodes; distribution tracks pledged capacity within 20%
across a 1:8 capacity spread. Repair correctly plans the restoration of a chunk
below the floor — but nothing runs that plan yet.

**Still outstanding for M5:**

- ~~**Getting back what this disk lost.**~~ Built. `session::repair` asks a
  peer for chunks whose bytes are gone from local storage — a dropped block, an
  inode lost to a power cut, a partial restore. That is the failure the
  placement ledger exists to survive, and the one `push` cannot reach: push
  offers a peer what the peer lacks and can put nothing back here.

  Three rules make it safe rather than merely useful:

  - **A peer is asked only about chunks the ledger records it as holding.** A
    repair request says "I no longer have this", and while the ids are blinded,
    which chunks exist only on hosts is exactly the list to delete to destroy
    somebody's data.
  - **Every byte is opened and re-addressed before it is written.** A host
    cannot read what it stores, so answering with noise is its one route to
    destroying data: written unverified it would set `has_chunk`, stop the scan
    looking, and make a recoverable loss permanent.
  - **A reply longer than the chunker can emit is refused on its length**,
    before decryption, so a peer cannot make this node decrypt a quarter of a
    gigabyte a round for nothing.

  Detection has two speeds and one queue. `doctor` finds every loss in a single
  pass — that is a person asking because a file would not open, and it is the
  fastest signal this system has. The daemon also samples 2048 live chunks a
  round, which reaches a given chunk in nine hours on a ten-gigabyte store and
  in **fifty-five days** on a terabyte. Both write to the same queue and repair
  drains it before it samples anything.
- ~~**Executing the plan.**~~ Done: the daemon's round runs `session::repair`
  on every peer it reaches (`REPAIR_SCAN_PER_ROUND`), loss found by `doctor`
  first (`what_doctor_finds_is_what_repair_fixes_first`,
  `red_team_a_host_cannot_answer_a_repair_request_with_rubbish`).
- ~~**Scheduled proof-of-storage.**~~ Done: each round challenges what a host
  holds (`session::audit`, `CHALLENGES_PER_ROUND`) and records the result
  (`an_audit_confirms_a_host_that_is_still_holding_the_data`,
  `red_team_an_audit_answered_away_is_no_failed_audit`); a failed challenge
  reaches the icon and `status`
  (`red_team_a_failed_challenge_reaches_the_icon_and_status_and_clears`).
- Fair-share accounting beyond the single pledged-bytes ceiling.

---

### M7 — Daemon, CLI and synced folder ✅ (`itsanas-cli`, `itsanas-folder`)

The **CLI** landed early, because without it none of the layers below could be
exercised by a human. See [QUICKSTART.md](QUICKSTART.md) for a walkthrough whose
output was copied from a real session.

`itsanas init | login | whoami | status | ls | put | get | rm | pledge | peer |
serve | sync | doctor | gc`

- Identity created or restored from a 24-word phrase, sealed under a passphrase
  at production Argon2id cost, with the device seed sealed alongside it.
- The recovery phrase is never written to disk in clear — enforced by a
  test that scans the whole node directory for it.
- Published test identities are refused as real accounts, with an explanation.
- `serve` refuses a non-loopback address unless explicitly overridden.
- `pledge` warns rather than silently dropping data when lowered below what is
  already stored.

The **daemon** (`itsanas daemon`) serves peers and syncs on a timer in one
process. That it is one process is not a convenience: the index is held under an
exclusive lock, so `serve` and `sync` cannot run simultaneously against the same
node and two cron entries would fight. It also means the passphrase is entered
once rather than paying a full Argon2id derivation on every scheduled sync.

Verified: two daemons on one machine, a file written before either started, and
the second node had it without anyone running `sync`.

- An unreachable peer is logged, not fatal — the whole design is built around
  machines that are usually off.
- A quiet round prints nothing. Saying "nothing happened" every five minutes
  fills a journal with noise and trains the operator to ignore it.
- The listener stopping does not take sync down with it: a node that cannot
  accept connections can still push to its peers.

The **synced folder** (`itsanas-folder`) is the thing that makes this a product
rather than a set of commands. Point it at a directory with `itsanas folder
<path>`, and files put in it are uploaded, files deleted from it are deleted
everywhere, and changes from other devices appear in it.

Verified by running two daemons: a file dropped into one folder appeared in the
other, an edit propagated, a file created on the *other* side came back, and a
deletion removed it from both. Both folders ended byte-identical.

- **The ledger.** A file missing from disk means either "the user deleted it" or
  "this device never downloaded it", and the filesystem cannot tell them apart.
  `LocalState` records what this device last put on disk, and a delete is only
  ever acted on for a path that record covers. Without it, a brand-new device
  would announce the deletion of every file its owner has on its first pass —
  and every other device would obey.
- **File watching** (`notify`) with debounce, plus a periodic rescan, because
  every platform's watcher drops events under load and none report changes made
  while the process was stopped. A slower **deep** rescan re-hashes everything
  hourly, catching a file rewritten within the same second at the same length,
  which size-and-mtime comparison cannot see.
- **Conflicts keep both.** A local edit colliding with an incoming one moves the
  local version aside rather than overwriting it.
- **A pass names the files it touched, and a move reads as one move**
  (2026-10-01, `tests/reports.rs`). `itsanas scan` lists every file, `itsanas
  sync` and the daemon's log every deletion and conflict, then the first
  `LINES_IN_A_LOG` (20) renames, imports and exports, and count the rest. A
  deletion and an addition of the same non-empty bytes in one pass, one of
  each, with no other live file holding those bytes, are reported as `mv from
  -> to` -- here or on another device -- and counted once as "renamed". Recognised only: the log still carries a delete and
  a create, and a file renamed *and* edited in one pass, or one of two identical
  copies, still reads as a deletion and an addition, because the bytes do not
  say which became which. On a phone, a round's message names up to five files
  that arrived, changed or left, and counts the rest (`phone::changes`).
  A file name cannot forge or disguise a line (2026-10-13,
  `red_team_a_file_name_cannot_forge_or_disguise_a_line_in_the_log`): the
  store refuses a name with a control character, and the report escapes
  bidirectional overrides, which the store accepts.
- **Symlinks are skipped, never followed** — a link inside the folder pointing
  at `~/.ssh` would otherwise quietly upload a private key.
- **Atomic writes.** A torn file in a synced folder is worse than a missing one:
  the next scan would hash the partial content and replicate the truncation.

Two bugs found by running it rather than by reasoning about it, both now with
regression tests:

1. The reconciler wrote to the store but never called `flush_segment`, so
   imports were never sealed into a log segment. Files looked perfectly synced
   on the machine that had them and existed nowhere else.
2. A push lands in the receiving node's *vault*, and only `pull` applies
   segments to the store — so a node that never dialled anybody held its own
   data and never looked at it. `session::drain_vault` fixes it. Not a corner
   case: a device behind NAT can push and cannot be dialled.

**A file the account has no room for is refused before it is copied**
(2026-09-28). `itsanas put`, the synced folder and the phone stop a write that
would take the account past what the pledges of all its machines earn, joining
allowance included -- the other machines' pledges as the coordinator last listed
them -- and ask the file's size before reading it. A refusal part-way through a stream removes what that stream had stored.
The account counts the files other devices hold too, read from the vault.
A host bounds what one owner stores on its side too, since HANDOVER §8 1c
(`red_team_a_host_that_bounds_accounts_asks_before_every_store`). Not built: refusing a write that would
eat into the disk room pledged to others, and the operating system seeing the
quota (Explorer still believes the volume's free space).

Still to build:

- ~~**Repair execution.**~~ Done in the daemon's round, see M5 above.
- ~~**Scheduled storage challenges**~~ Done in the daemon's round, see M5 above.
- ~~Windows service and systemd unit definitions.~~ Done: `itsanas setup` writes
  the scheduled task, the user unit or the launch agent
  (`itsanas-cli/src/setup/service.rs`).
- Alerting on the conditions in
  [ARCHITECTURE.md §7](ARCHITECTURE.md#7-operational-behaviour). One is
  wired (2026-10-23, MVP.md test L): fewer than two complete copies
  elsewhere turns the tray red or orange and raises one notification
  (`safety.rs`). Two more (2026-10-30): a daemon whose rounds reached no
  other machine for the larger of six hours and twelve intervals reads
  `isolated` -- orange, "not synced with any machine for 7 h", one
  notification -- from the `reached T` its snapshot header carries across
  restarts (`red_team_a_daemon_that_reaches_nobody_is_never_drawn_green`,
  `red_team_the_last_contact_outlives_a_round_and_a_restart_that_reached_nobody`),
  stamped by the real `sync_loop` when its round reaches the account
  (`red_team_a_round_that_reaches_the_account_stamps_the_contact`), not by a
  LAN stranger that only authenticated
  (`red_team_a_stranger_that_only_answered_is_no_contact`; through two
  daemons, `red_team_a_host_that_pledges_nothing_hosts_nothing_and_says_so`
  and, a host that kept the chunks counting,
  `red_team_another_account_found_by_discovery_alone_hosts_the_chunks`), never
  kept from a clock in the future
  (`red_team_a_contact_dated_in_the_future_is_not_kept`), and aged from
  `reached never since T` on a node no round has reached anybody from
  (`red_team_a_node_that_never_reached_anybody_turns_isolated`); and a vault
  that refuses the daemon's once-a-round write probe reads `unwritable`,
  orange, while `status` says CANNOT KEEP and why
  (`red_team_a_vault_that_takes_no_write_fails_the_probe`,
  `red_team_a_vault_that_cannot_be_written_is_never_drawn_green`,
  `red_team_the_round_probe_says_unwritable_while_the_vault_refuses_and_stops_after`,
  and through the running daemon
  `red_team_a_running_daemon_says_when_its_vault_takes_no_write`); a refused
  removal of the probe's file is no refusal
  (`red_team_a_probe_whose_file_could_not_be_removed_still_passes`). A
  contact is a round this node dialled out on, or, since 2026-11-17, a
  machine of the account presenting its claim to the listener, which a
  scanner cannot (`red_team_a_sibling_presenting_here_is_a_contact_and_a_stranger_is_not`).
  Three more (2026-11-03): a machine that failed its last storage challenge
  reads `failing`, orange, one notification, and `status` names it
  (`red_team_a_failed_challenge_reaches_the_icon_and_status_and_clears`), for
  a week after its last failure, so a machine that left does not keep it orange
  (`red_team_a_machine_that_failed_and_left_does_not_keep_the_icon_orange`); a
  disk below the reserve reads `lowdisk`
  (`red_team_a_disk_below_the_reserve_says_how_little_is_left`,
  `red_team_a_failing_machine_and_a_full_disk_are_never_drawn_green`), measured
  on both the home's disk and the vault's; `status` says the silence in words
  (`red_team_status_says_in_words_that_no_round_reached_anybody`). The phone
  says the first two
  (`red_team_a_phone_says_a_machine_failed_its_storage_check`), and a day
  without reaching a machine (`red_team_a_phone_says_it_has_reached_nobody`).
  The online-node floor needs no word of its own: a write made while a machine
  is off reads `exposed` past its grace
  (`red_team_a_write_made_while_a_machine_is_off_reads_exposed`). Left: the
  phone does not say `unwritable` (its store is app-private, and nothing probes
  it); nothing fills a real disk to prove the daemon's call to `low_on_disk`.
- ✅ While the daemon runs, no command refuses any more (2026-11-17): the file
  commands, `trash` and `convert-packs` are handed to it, and any other command
  that opens the store stops it for its length and starts its service again
  (`red_team_a_command_that_opens_the_store_stops_the_daemon_first`). Pausing, resuming, asking for a round and changing the interval do not
  need the store and work while it runs (`itsanas pause|resume|sync-now|interval`,
  through a file the daemon reads), and since 2026-11-17 `ls`, `put`, `get`,
  `rm`, `free` and `trash` (list, restore, delete, empty) are handed to the daemon, which does them on the node it holds
  (`red_team_the_file_commands_work_while_the_daemon_holds_the_store`).

**Exit criteria:** the folder-that-just-syncs experience, plus an alert that
actually fires when node count drops below the replication floor or a sync round
stops completing.

**Met 2026-11-18.** The folder syncs both ways on the fleet every night; the tray
and `status` say `exposed` when a write has fewer copies than wanted past its
grace (`red_team_a_write_made_while_a_machine_is_off_reads_exposed`) and
`isolated` when rounds reach nobody
(`red_team_a_node_that_never_reached_anybody_turns_isolated`); and no command refuses while the service runs
(`red_team_a_command_that_opens_the_store_stops_the_daemon_first`). Left, and not
in the criteria: the phone does not say `unwritable`; no real disk was filled to
watch `lowdisk`.

---

### M9 — Measurement, and what it found ✅ then ❌ (`itsanas bench`)

`itsanas bench` ships as a command rather than living in `cargo bench`, because
the question was never "is the laptop fast enough". It generates incompressible
data on the fly, pushes it through chunking, sealing, a real store write and a
real store read, checks the round trip by hash, and prints how long a full disk
would take.

It was run once and immediately found two things, which is what it was for.

#### Finding 1 — the write path is dominated by per-chunk file operations

Windows laptop, 256 MiB, 3585 chunks. Sealing alone runs at 229 MiB/s, so
cryptography is not the bottleneck by a factor of twelve:

| Configuration | Write | Extrapolated to 1 TB |
| --- | --- | --- |
| `fsync` + staging file + rename (**what ships**) | 19.0 MiB/s | 15.3 hours |
| `fsync`, written straight to its final path | 27.9 MiB/s | 10.4 hours |
| staging + rename, no `fsync` | 37.0 MiB/s | 7.9 hours |
| straight to final path, no `fsync` | 66.9 MiB/s | 4.4 hours |

Both costs are per **chunk**, and a chunk averages 73 KiB.

**Nothing was changed on the strength of this.** Each variant was measured and
then reverted: `blob.rs` is the write path of a backup system, and a 47 % gain is
not a reason to alter its durability argument at the end of a long session.
Dropping the staging file needs the existence check to become size-aware, or a
half-written blob is silently accepted as complete and never rewritten.

#### Finding 2 — the layout does not reach a terabyte, and that is the real one

At a 73 KiB average, **1 TB is 14.7 million files**. Two consequences, neither of
which any amount of tuning fixes:

- `session::push` calls `blobs().addresses()` **on every sync round**, which
  walks the whole tree and returns every identifier in one `Vec` — about 470 MB
  of resident memory at that scale, on a machine chosen partly because it is
  cheap. This directly contradicts the bounded-memory property the store claims
  everywhere else.
- 14.7 million inodes on the Pi's array, every one of them touched by a full
  verification pass.


#### Finding 3 — the correction: saving a document *is* instant

The first two findings were measured with the wrong question. Throughput on
256 MiB answers "how long does the archive take"; nobody waits for the archive.
What a person waits for is a save. Nicolas put it exactly: *if copying a film
takes two hours I do not care; if you cannot save a Word document on the fly,
that is serious.*

So `itsanas bench` now measures that too — repeated saves of realistic sizes,
each to a fresh path so deduplication cannot answer for free, timed from the
caller handing over bytes to the change being sealed into a log segment peers
can pull. Same laptop:

| What | Size | Typical | p95 | Worst |
| --- | --- | --- | --- | --- |
| a note | 4 KiB | 6.6 ms | 7.8 ms | 11 ms |
| a spreadsheet | 64 KiB | 7.8 ms | 11 ms | 12 ms |
| a Word document | 512 KiB | 28 ms | 32 ms | 34 ms |
| a big PDF | 4 MiB | 167 ms | 187 ms | 204 ms |
| a photo burst | 32 MiB | 1.45 s | 1.56 s | 1.56 s |

**Everything a person saves by hand is under 200 ms, and most of it is under
30 ms.** The per-chunk `fsync` that costs a factor of two on a 256 MiB archive
costs four milliseconds on a spreadsheet, which is nothing.

### The same benchmark on ARM, and the surprise in it

Run again on 2026-09-01 on the Freebox Delta VM — aarch64 Ubuntu 26.04, 2 vCPU,
11 GB — and on the laptop, from the same commit and the same release profile, so
the two columns are comparable:

> **The Pi column was measured on a machine that failed within the hour**, and
> has since been repeated on the same board reimaged onto an SSD. The two runs
> agree: store write identical to three significant figures, the Word document
> identical, the note within a tenth of a millisecond, peak memory within a
> tenth of a megabyte. The caveat that used to stand here is discharged.
> `docs/PORTING.md` §3 has both runs and the reason the agreement does not
> excuse how the first was taken.

| | laptop, x86-64 | VM, aarch64 2 vCPU | **Pi 4B, aarch64** |
| --- | --- | --- | --- |
| chunking | 848.5 MiB/s | 185.0 MiB/s | 142.5 MiB/s |
| **store write** | **27.2 MiB/s** | **54.1 MiB/s** | **44.1 MiB/s** |
| store read | 436.6 MiB/s | 96.0 MiB/s | 74.8 MiB/s |
| a note, 4 KiB | 9.2 ms | 1.1 ms | **0.8 ms** |
| a Word document, 512 KiB | 29 ms | 10 ms | **12 ms** |
| a big PDF, 4 MiB | 159 ms | 75 ms | **93 ms** |
| a photo burst, 32 MiB | 1.29 s | 617 ms | **731 ms** |
| 1 TB, extrapolated | 10.7 h | 5.4 h | 6.6 h |
| peak memory | — | 9.2 MiB | **7.6 MiB** |

The small machines win on the number that matters and lose on everything else.
The laptop chunks six times faster than the Pi and reads six times faster, and
still takes 29 ms to save a document where the Pi takes 12. Writing is what a
save is made of.

**The Pi is comfortable, which was the open question.** Every constant in this
repository that says "on a Raspberry Pi" was chosen against a machine nobody had
measured. Saving a note takes 0.8 ms there — the fastest of the three — and the
whole 256 MiB benchmark peaks at 7.6 MiB of memory, on a machine with 3.8 GB.
The worry was whether a Pi could keep up. It is not close.

The store puts **one file per chunk**, so a 256 MiB archive is 3585 file
creations. That is the operation NTFS is expensive at and ext4 is not, and it is
the only stage where the ordering flips — if this were CPU, read and write would
move together, and they move opposite ways. Real-time virus scanning on every
newly created file is the obvious additional suspect on Windows and has not been
isolated here, so it stays a suspect.

Two consequences worth writing down. **Pack files (M10) are a Windows problem
before they are a scale problem** — the same change buys roughly twice as much
there. And the figure this project has quoted since M9, "a document saves in
28 ms", was measured on the slower of the two platforms without ever saying
which, which is how a number becomes a fact by repetition.

That reorders the plan. Pack files remain the right answer to 14.7 million
files, and they are an **archive** problem — the first terabyte, and the
`blobs().addresses()` walk on every sync round — not a "cannot use it" problem.
The daily experience is already good, and the first two findings were quietly
scoped as though it were not.

**Built 2026-10-13, opt-in (🟨):** `crates/itsanas-store/src/pack.rs`, behind
`BlobStore` unchanged. A new store starts in packs when `ITSANAS_PACKS=1`; a
store keeps the layout it was created with, and nothing converts one. Each
record is `[address][length][sealed bytes]`, appended and flushed before its
row; rows are committed without waiting for the disk except every 256 puts
or 64 MiB, on every removal, and after a torn append, and the rows a crash
took are rebuilt at open from the records after the last durable mark (a
removal moves the mark, so a removed chunk never comes back). Compaction
rewrites a closed pack under half live, from `Store::collect_garbage`. The
whole store, net, node, sync and folder suites pass in packs except the 13
tests that damage a blob *file* by path. Measured on the Linux VM: no
conclusion (both layouts 53-99 MiB/s run to run); the gain expected is on
Windows, unmeasured. Rodin on the batch (2026-10-13) found three
faults, fixed before merge: compaction removed a row before writing its copy
(a crash between lost the chunk; now copy, then move the row in one durable
commit, `red_team_compaction_never_leaves_a_chunk_without_bytes_its_row_names`);
the vault never compacted (now once per full disk-check pass); one unreadable
record stopped every later compaction (now skipped). **Since 2026-10-13 (second batch):**
a damaged record reads as missing and its row is dropped (`get` and
`contains`, which now reads the record's header back as the file layout
stats the file), so repair and the disk check treat it as a lost blob; the
tests that lost a blob by deleting its file now go through
`BlobStore::damage`, and every one passes in packs too -- left failing in
packs are only the four about blob files themselves (their path, their
staging). **The default for new stores since 2026-11-17**
(`red_team_a_new_store_starts_in_packs_and_an_old_one_keeps_its_blob_files`;
`ITSANAS_PACKS=0` keeps one file per chunk), so the whole test suite now runs
in packs but for the tests about blob files themselves, which open that layout
(`BlobStore::open_files`). A store made before keeps its blob files. Switching found the
vault reopening an owner's pack index for every chunk received (14 ms a put on
the laptop against 3 in blob files): it keeps each owner's store open now
(`red_team_a_vault_opens_an_owners_packs_once_not_once_a_chunk`).
**Open:** conversion of an existing store is built (`itsanas convert-packs`, `BlobStore::convert_to_packs`: copy into a staging directory, one rename switches the layout, then the blob files go; red-team tested at each crash point) but never run on a real node; **measured on Windows 11 with Defender on (Nicolas,
2026-10-14, `itsanas bench --size 256M`, three runs each): packs write 44-55
MiB/s against 20-24 MiB/s for blob files (2.2x), read 468-534 against
299-431 MiB/s, a 32 MiB photo burst 0.8-0.9 s against 1.5-1.75 s;** and the
store and net suites pass in packs on Windows but for the four tests about
blob files themselves, which settles the open-index-while-deleting question
the vault tests exercise.

**Decision: pack files, and not urgently.** Chunks append into large segment files, with an index
in redb mapping chunk to (pack, offset, length). One `fsync` per closed pack
rather than per chunk; the have/missing exchange reads the index instead of the
filesystem; garbage collection becomes compaction. This is what git packfiles,
restic, Borg and casync all converged on, for these reasons.

It is not the next piece of work. Finding 3 showed the daily experience is
already fine, so packs are scheduled for when the archive matters: before the
Pi's 1 TB array is filled, and before `blobs().addresses()` walks a tree that
large on every round. The coordinator comes first, because escrow recovery is an
acceptance test and this is not.

---

### M6 — Coordinator 🟨 (`itsanas-coord`)

**This is where the next session should start.** The library is complete and
tested; nothing serves it, so no member can yet learn that another exists.

Implemented:

- **Device certificates** (`claim.rs`) — the piece M1 listed as missing. Two
  signatures because they change at different rates: a *claim* ("this device is
  mine, it pledges this much") signed by the master key and changing rarely, and
  a *presence* ("reachable here, now") signed by the device key and changing
  constantly. One message carrying both would put the key that can revoke every
  device into use every few minutes.

  Revocation falls out of it: claims are signed by the user's key, not the
  device's. **This paragraph said a stolen laptop could not un-revoke itself,
  and until 2026-09-15 it could**: every keystore holds the master secret, so a
  thief with the passphrase signed a newer claim and `itsanas register` put the
  device back. A withdrawal is now final for its device id and wins whatever the
  signing clocks say — a withdrawal from a machine whose clock ran behind the
  enrolling one used to be dropped while the CLI printed "withdrew". The
  one-hour clock-skew ceiling still bounds live claims (a pledge update).

- **Accounting** (`accounting.rs`) — [ECONOMICS.md](ECONOMICS.md) made
  executable, in integers for the same reason placement is. A quarter-uptime
  laptop earns a quarter of what the same disk earns always-on. Availability has
  a floor so a holiday is not a default and a ceiling so a dishonest coordinator
  cannot mint entitlement. Only the harshest state permits reclaiming, and even
  then a member's data survives on their own machines.

- **Directory** (`directory.rs`) — accounts, claims, presence, escrow, usage.
  Availability is *measured* (did I hear from you since the last tick, folded
  into a weighted average), not asserted, so a node cannot inflate its uptime by
  saying so; a single heartbeat buys only the floor. A coordinator that was
  itself offline for a year does not come back and annihilate everyone's
  standing. Usernames are lowercase ASCII only, because a directory is read
  aloud and typed back in. Escrow is opt-in and off by default.

**Still outstanding for M6, in order:**

1. **A protocol and a server.** Request/response enum, a `service.rs` handling
   requests against `Directory`, and a TLS server reusing `itsanas-tls` and
   `itsanas_wire::Connection`. Then an `itsanas-coordinator` binary.
2. **Signed node-set epochs.** Does not exist yet. The coordinator signs, peers
   pin, `itsanas-placement` consumes. This is what makes placement usable.
3. **CLI wiring**: `itsanas register`, a coordinator address in the config, peer
   lookup by username, and passing the discovered device id as `PeerClient`'s
   `expect` argument — currently always `None`.
4. **Escrow recovery**: `itsanas login --username X` fetching the blob. The
   container works and is tested; only the wiring is missing. This is the
   recovery story originally asked for.

**Exit criteria:** a new device logs in with username plus passphrase and
recovers the full account; a test proves the coordinator's stored state contains
no plaintext and no usable key material.

---

### M11 — Knowing about a file you have not downloaded ✅ (`itsanas-store`)

The behaviour everyone expects from a phone: everything listed, tap one to
download it. `catalogue.rs`.

A metadata round keeps the signed log segments without downloading content, so
every operation comes back deferred — nothing half-written. But deferred means
no index entry, so `Store::list` reported nothing and a client on a metered
connection could show an empty screen for an account full of files.

**Derived from the vault, not recorded.** A table updated as segments arrive
would read faster and would drift, and the day the two disagreed the one the
user sees is the wrong one. The walk is read-only, cannot be stale, and has no
repair path to write because there is nothing to repair.

Deliberately *not* done: writing an index entry for an absent file. Faster
still, and it breaks the invariant the rest of the store leans on — a listed
file is a readable file, which the conflict and delete logic both assume.

The listing applies the same delete-versus-edit asymmetry as the merge engine,
because a listing that hid a file the engine is about to keep would tell
somebody their edit was lost.

`itsanas ls` now shows it, and `itsanas sync --metadata-only` reaches the mode
from the command line — a laptop tethered to a phone wants it as much as a phone
does:

```text
         8 B  not here  notes/todo.txt
   292.9 KiB  not here  photos/holiday.jpg

2 file(s) are known but not downloaded. `itsanas sync` fetches them.
```

Verified by running it: two real devices of one account, a metadata round
reporting two deferred operations and downloading nothing, the listing above,
then a full round after which both files are local and the content matches by
SHA-256.

**Cost:** O(history) of segment decoding, no network, once for each change of
a log: the last walk is kept in memory until one moves, up to about 64 MB of it
(some twenty thousand photos; a larger account's is made again each time).
Measured on a sibling's log of 20,000 one-file segments, files of 48 chunks
(`measure_a_log_of_one_file_segments`, 2026-12-22, release build on a
Windows laptop; the process holds 32 MB before):

| | Before | After |
| --- | --- | --- |
| A listing | 1.1 s, 105 MB at most | 1.1 s, 113 MB at most |
| The same, nothing changed | 1.1 s, 106 MB | 0.025 s, 111 MB |
| A round's replay | 3.6 s, 227 MB | 3.5 s, 168 MB |
| The next round's, one file left out | 3.6 s, 227 MB | 0.001 s, 108 MB |

Since 2026-12-28 a replay reads the logs one segment at a time, each checked and
opened once, and a question about an account past the bound walks the logs once
however many times it asks for the listing (`Store::hold_listing`). Same
measurement, 20,000 segments, on a Linux virtual machine; and 60,000 files in
segments of 50 (`measuring.rs`):

| | Before | After |
| --- | --- | --- |
| A round's replay, 20,000 segments | 4.5 s, 148 MB at most | 2.8 s, 144 MB at most |
| The photos of 60,000 files | 4.8 s | 0.9 s |
| Its duplicates | 3.6 s | 0.7 s |
| Its status | 4.2 s | 1.7 s |

What is left: a replay holds every entry of the logs, opened, until the last is
applied, which is most of its memory; and opening a file that is not here replays every log
once for each machine asked.

---

## Known ceilings, with the arithmetic

Three limits that are fine at the size this runs at today and are not fine at
the size it is aimed at. Written with the number where each one breaks, because
a limit described in words gets rediscovered as a surprise.

### What a member inside the rules can cost the others — 2026-11-29

Rodin's pass before the tester pool grows, on attacks that break no rule:

- **Traffic over time** was unbounded: an account writing, deleting and
  rewriting inside the room it earns on a host never filled it and made the
  host receive without end. Fixed in 0.1.23: an account is always let send a
  host twice the room it earns there a day (`DAILY_SENDS`, never less than
  1 GiB, `DAILY_FLOOR`); past it, it uses what the host has spare, until all
  accounts together have sent four times the host's pledge that day
  (`HOST_DAILY_SENDS`), and never another account's share. A host in
  application mode, chosen for bandwidth, takes four times more: eight times
  the room guaranteed, sixteen times its pledge in all (`APP_DAILY_SENDS`). A heavy honest use
  on an idle host is not held back; a loop on a busy one is. The sender reads
  the refusal as its own kind, stops offering to that host for the round and
  asks it to evict nothing
  (`red_team_a_host_whose_day_is_spent_is_asked_to_evict_nothing_and_offered_nothing_more`,
  `red_team_an_account_that_rewrites_in_a_loop_spends_its_day_not_the_hosts_bandwidth`,
  `an_account_past_its_share_uses_what_the_host_has_spare_and_never_anothers_share`).
- **Filling a host on promises**: bounded. What all accounts together hold on
  a host beyond what their proof earns is at most `UNPROVEN_SHARE` of its
  pledge (`red_team_throwaway_accounts_share_one_quota_lent_on_promises`). On
  an invite-only coordinator a new account also needs an invitation, at most
  ten a month per member; the network's open coordinator relies on that
  share alone.
- **A host that answers its audits and refuses real reads**: open. Only the
  owner's own measure of who answers sees it, slowly; nothing pays or ranks a
  host by served reads yet.
- **The coordinator** is one machine: a flood of traffic at it stops new
  members joining and new addresses being learnt; machines that know each
  other keep syncing (the address book, the local network). Several
  independent coordinators is the answer, not a limit in code.
- **A stolen copy of the coordinator's database** is attacked offline against
  each recovery container's passphrase and the Argon2id cost; a verified email
  address protects recoveries asked through the coordinator, not a copy.
- **Another coordinator, or a rebuilt client**: a coordinator forges no claim
  (claims are signed by the account) and a member pins the one it trusts; a
  client that skips the rules meets the same host-side bounds as everybody.

### Names a stranger can list, and a censored path — 2026-11-24

Asked by Nicolas: a member in China on a Huawei, and no list of accounts drawn
up from the coordinator's errors or their timing. Done, each with the test that
shows it:

- `GetEscrow` never answers `Missing`. A name with no container, unknown or
  deleted, gets a decoy of a real container's length and header that opens
  under no passphrase, the same bytes on every ask and across a restart
  (`red_team_a_recovery_fetch_reads_the_same_whether_the_name_exists_or_not`);
  the client says one sentence, `NOTHING_OPENS`, for a wrong name and a wrong
  passphrase, after the same Argon2id run, an older coordinator's `Missing`
  included (the client opens a decoy of its own)
  (`red_team_a_wrong_name_and_a_wrong_passphrase_read_the_same`).
- On an invite-only coordinator, the code is checked before the name: no code
  or a made-up one reads the same for a taken, a retired and a free name
  (`red_team_without_a_valid_code_a_taken_a_retired_and_a_free_name_read_the_same`).
- `NAME_QUESTIONS` (30) questions about names per address per hour, an IPv6
  address counted by its /64 (`red_team_one_address_cannot_draw_up_a_list_of_names`)
  and four times that per /48, all its /64s together
  (`red_team_many_ipv6_blocks_of_one_site_share_its_budget`),
  and no such answer leaves before `NAME_ANSWER_FLOOR`, 200 ms
  (`red_team_no_answer_about_a_name_leaves_before_the_floor`).
- A client hello names no server (`red_team_a_hello_names_no_server_a_filter_could_match`):
  every hello carried `itsanas.invalid` in clear.
- A coordinator client has `COORD_SESSION_BUDGET` (120 s) for everything,
  handshake included (`red_team_a_coordinator_trickled_by_the_path_is_given_up_at_the_deadline`),
  and that is enough across 250 ms each way at 4 KiB/s
  (`red_team_a_coordinator_behind_a_slow_throttled_path_still_answers`).
  `itsanas_testkit::path` is the simulated censor: delay, throttle, trickle,
  cut, and a record of what the client sent.

Still open, each with its reason:

- On an open coordinator, `Register` says a name is taken: that is the name
  being claimed. A refused registration counts against the address's budget;
  an accepted one does not, since machines refresh their own entry
  (`red_team_machines_registering_their_own_names_never_run_out`).
- Anybody can `Lookup` a name, within the same budget and floor. A
  members-only rule was tried in this change and dropped: setup asks whether
  a name is free before the machine has any identity, and on an open
  coordinator (the default of `install/coordinator.sh`) membership costs one
  registration and one claim. So the budget is what slows a list down; it
  does not stop one, it prices it in addresses.
- The budget is per address, so people sharing one (carrier-grade NAT, a
  campus, a VPN exit, common in China) share it: somebody spending it there
  makes a member's recovery wait up to an hour.
- A decoy never changes; a real container changes when its owner lodges a
  new one (a new passphrase, recovery switched off and on). Somebody asking
  about one name now and then, inside both budgets, can see that change and
  learn the name is real.
- The floor levels what the coordinator does in under 200 ms. A registration
  that writes the directory on a slow disk (a Pi's SD card) can take longer;
  on an open coordinator its refusal names a taken name anyway.
- The address table holds `NAME_TRACKED` (65 536) addresses; full, it refuses
  a new one until an entry's window runs out, rather than forget a count. The
  /48 budget means filling it from IPv6 takes over five hundred /48s. An
  attacker with that many
  /64s denies name questions to newcomers for that hour.
- The escrow table holds `ESCROW_TRACKED` (4096) names per `ESCROW_WINDOW`
  (15 minutes), in memory and on disk (`escrow_tries`); full, it refuses a
  name it is not already counting. Inventing names at `NAME_QUESTIONS` an
  hour, 547 IPv4 addresses or 137 IPv6 /48s keep it full, and while it is
  full every recovery of a name not yet counted is refused.
- What a censor sees besides the hello: a TLS 1.3 handshake to a fixed port
  (9898, 9797) whose cipher and extension order are rustls's own (a JA3-style
  fingerprint), and a server that answers any prober with a TLS handshake. An
  active prober can recognise a coordinator; no obfuscated transport exists.
- Peer sessions outside the daemon (`itsanas sync` typed by hand) have no
  whole-session budget, on purpose: the person watching can stop them. The
  daemon's own rounds fit a 250 ms, 64 KiB/s path in `PEER_SESSION_BUDGET`
  (`red_team_a_file_crosses_a_slow_throttled_path_within_the_round_budget`).
- What the simulated censor does not do: packet loss (a userspace proxy on
  loopback cannot drop TCP segments; `tc netem` on Linux could), and residual
  blocking, where a censor that cut a flow refuses that address and port for
  minutes. A member keeps syncing with the machines it already knows while
  the coordinator cannot be reached: the address book outlives a round and a
  restart that reached nobody
  (`red_team_the_last_contact_outlives_a_round_and_a_restart_that_reached_nobody`),
  a sibling relays where a machine moved
  (`red_team_a_machine_a_sibling_relays_is_dialled_next_round_and_a_forged_one_never`),
  and a machine that did not answer waits before it is dialled again
  (`red_team_a_machine_that_did_not_answer_waits_before_it_is_dialled_again`).
  The coordinator itself is asked once a round.
- HarmonyOS 5 runs no APK (§8 19 (b)); nothing here was run on one. Which
  version the tester's Huawei runs decides whether any of this reaches them.

### Pledges are not reserved: two instances can promise the same disk — 2026-10-08

Found on the Freebox VM: two Docker clients (`test`, `nicolas`) each pledged
30 GB on a disk that cannot hold 60. The setup compares a pledge with the
disk's free space at that moment only; it neither counts what the other
instances on the same disk already promised nor holds anything back, so a
member can fall short of a pledge without having done anything, once the
chunks arrive.

Decided by Nicolas, in this order:

1. ✅ **Done 2026-10-12 — the check, and a watch** (`itsanas-node` `pledges.rs`; the Docker clients share `install/docker/pledges`; `status` says CANNOT KEEP; the tray turns orange, state `short`). When a pledge is set or changed, the
   free space it is compared with is: free space + what the instances on the
   same filesystem already store − what they pledged; refused beyond it,
   saying which instances hold the rest. The node also watches real free
   space: when it can no longer honour its pledge it says so in `status` and
   the tray, and stops accepting chunks rather than failing silently.
   Covers Windows, native Linux and Docker (data directories on one disk).
   Does not protect against another program filling the disk.
   **`space --apply` skipped the check until 2026-10-29**, and it is the
   installers' path (`provision.sh` pledges through it), so two instances set
   up one after the other could still promise one disk twice. It now asks the
   same question as `pledge` (`Node::disk_refusal`) and publishes the
   promise at once (`red_team_space_apply_cannot_promise_what_another_node_on_the_disk_promised`).
   The Settings page asks the same in both of its forms, on a phone too
   (`red_team_the_space_forms_refuse_what_is_not_earned_or_does_not_fit`).
2. ✅ **Done 2026-11-23 — reservation**, opt-in at first, **on by default
   since 2026-12-06** (`reserve = off` in the node's config gives it back; `pledges::reserve`, called before each round). A file of
   "pledged − held − one round's intake (1 GB)", allocated with `fs4`
   (`fallocate` on Linux and Android, `F_PREALLOCATE` on macOS, the file's
   allocation on Windows), shrunk as chunks arrive, never grown into the
   256 MB kept free; every check of free space against the pledge counts it
   back (`free_for_pledge`, the room for incoming chunks, `status`'s "held on
   disk"). Costs the space on day one and is unreliable on copy-on-write or
   compressing filesystems
   (`red_team_the_reserve_holds_the_pledge_and_never_the_owners_last_space`).

Rejected: a Docker volume of fixed size (Docker does not enforce volume size
on plain ext4; Windows and native installs untouched).
Major step: Rodin on the plan before the code.

### Next, asked by Nicolas — 2026-10-08

- ✅ **The vault on another disk** (2026-10-13, HANDOVER §8 0s): `itsanas vault PATH`; a dropped mount is refused, never recreated empty.
- ✅ **Export an account to a new key from the tray icon, on every system**
  (Nicolas, 2026-10-22; the Settings section 2026-10-23). The design question is settled: a **local** copy, no
  coordinator escrow and no 24 words. Done: `itsanas copy-to-key DIR
  [--detach]` (`copy_to_key.rs`) asks this machine's passphrase and a new one
  for the key in the system's own windows (12 characters at least, not a
  pattern, not the username; this machine's own is allowed since 2026-12-02), checks the room (the signed
  release's size plus the account's content from the daemon's status), writes
  the all-systems portable copy, and seals the account in its home under the
  key's passphrase with a **device of its own**, the coordinator, and a synced
  folder `ITSaNAS/Fichiers` written relative to the home so it follows the
  drive to any mount point. It enrols at once, or, offline or with the
  account full, at the key's first daemon start (`enrol_at_start`). The
  launchers run the key's account in their window (`daemon`) when it has one.
  The three trays have *Copy this account to a USB key...*, which opens
  `settings --section key`. That section lists the USB keys and external
  disks (`drives::candidates`: `Get-Volume` Removable or Fixed on USB on
  Windows, `/Volumes` on macOS, `/media/$USER`, `/run/media/$USER` and `/mnt`
  on Linux) with their free room and format, greys out with the reason a key
  without room or holding an account, warns of NTFS and FAT32, offers
  "Another folder…" and Refresh, then starts `copy-to-key PATH --detach`
  (`POST /api/copy-to-key`, one at a time) and follows
  `<home>/copy-to-key.status` step by step; no command line, and the
  passphrases only in the copy's own windows. Hardened after a red team
  (2026-10-23): nothing is written through a link on the key (`ITSaNAS`,
  `home`, `bin` and their entries, the launchers, README, marker, keystore;
  a dangling `keystore.bin` link counts as an account), replaced files go
  through a new file renamed over them and the keystore is `create_new`;
  the inside check compares canonical paths and refuses any `..`; a
  `.copy-lock` holds the key for one copy at a time, and the page counts a
  child it started as running for two minutes until it writes a status; a
  failure after the keystore removes what the run wrote in the key's home;
  a drive whose free space cannot be read is refused; `/mnt` lists only
  local disk file systems (no NFS, SMB, SSHFS, `fuse.*`); the key's
  passphrase may not be the machine's in another case, hold it or be held
  in it, nor a common base with digits around it. Proven by the fifteen
  `red_team_*` tests of `copy_to_key/tests.rs` and the three of `web/tests/`;
  the drive parsers are tested on samples of each system's output, and the
  real listing on Windows and macOS is still to be seen by hand. Not in it: a
  device label (no field in the config or the claim carries one).
  **Open problem:** the key's keystore holds the account's master secret, so a
  lost key with its passphrase is the whole account, and `device forget` stops
  the other machines dialling it, not its holder reading and writing. The real
  fix is a device that receives device and data keys, never the master.
- ⬜ **The MCP server** Nicolas is creating on GitHub: to be improved with him
  once it is in the repository (scope to be written down then).
- 🟨 **Setup, reliable with several accounts on one machine** (2026-10-12: the page offers "set up another account" under a new instance name, never an existing home; done steps hide their fields). Seen on Windows
  and on the VM: an old account's node makes every step "Already done", a
  second account needs `--instance` that the web setup does not offer, and a
  pledge ignores the other instances (above). The setup should list the
  instances it finds, offer "add another account" or "replace this one",
  and never mix two.
- ✅ **Account removal that removes everything** (2026-10-12: `clean --purge-account --purge-folder`; and `itsanas delete-account` deletes the account itself, name retired a year). Today `clean.ps1` / `clean.sh`
  keep the account unless `-PurgeAccount`, and the synced folder always.
  Since 2026-10-12 `clean.sh --purge-account` / `clean.ps1 -PurgeAccount`
  run `itsanas leave --drain-for` first (§8 0w (7)); the tray entry is not
  built. Wanted: one removal (tray and `itsanas uninstall`) that, after the drain
  (§10 item 15), deletes the node's data and storage directory, with one
  clear confirmation saying what goes and that the synced folder's own files
  stay or go as chosen.

### Selective CI: a pull request tests what it touches — 2026-10-06

Asked for by Nicolas on 2026-10-06. Until then every pull request ran every
job: over the ten pull-request runs before the change, a completed run took
**6.5 min of wall-clock and 25 runner-minutes** on average (seven completed,
22.9--26.9 runner-minutes each; `python scripts/ci-cost.py 10`), and the
docs-only #225 cost 22.9 like the others.

Now a first job, `changes` (`scripts/ci_scope.py`), reads
`git diff origin/main...HEAD`, maps each path to a workspace crate, and adds
**every crate that depends on one, transitively, dev-dependencies included**.
The tests, the expensive tests, ARM and MSRV run on that set; installers only
when `install/`, `scripts/smoke.sh` or `itsanas-cli` is affected; acceptance
only for the two binaries or its scripts; android-app whenever `itsanas-android` is affected; ios-app (a macOS runner) whenever `itsanas-ios`, `ios/` or `scripts/build-ios.sh` is; android-core only for the crates it
checks; coverage only on full runs. Lint, every doc gate and `cargo deny`
always run. A docs-only or scripts-only PR runs no Rust test job. A PR asks for
a Mac only when it touches Mac code (`MAC_PATHS`, or a changed file with a
`target_os = "macos"` branch), so a Mac break in anything else shows on `main`,
after the merge: GitHub's Macs took no job through four re-runs on 2026-11-04.

**The full suite still runs, unconditionally**, on every push to `main`, the
nightly schedule, a PR labelled `milestone`, and a PR touching `Cargo.lock`,
`Cargo.toml`, the toolchain file, `.config/`, `.cargo/`, any workflow, or
`ci_scope.py` itself. A path the script does not classify also means full.
`scripts/check-ci-scope.py` tests all of this hermetically, and reads `ci.yml`
to check each job obeys its gate.

**Measured on 2026-10-06** (`python scripts/ci-cost.py --runs <id>`, the first
runs after #228; wall-clock / runner-minutes, baseline 6.5 / 25):

| Change | Crates tested | Wall | Runner-min | Run |
| --- | --- | --- | --- | --- |
| a comment in `itsanas-crypto` (draft #229, closed) | 15 of 17 -- all but `wire` and `policy`, which do not depend on it | 6.7 | 27.4 | 37598742440 |
| a comment in `itsanas-placement` (draft #230, closed) | `placement`, `cli` | 3.7 | 16.5 | 37598752533 |
| docs only (this measurement's own PR) | none | 1.4 | 2.1 | 37599432250 |

So: a primitive change costs what it did (it should, since it reaches everything). A
leaf change saves about 40 %. A docs-only PR drops from 22.9 runner-minutes (#225) to 2.1. What a leaf still pays
is mostly fixed cost: `itsanas-cli` depends on every crate but two, so any
change reaching it runs the three installers (about 5 runner-minutes), and
the Windows test leg spends most of its 2.4 minutes setting up the
RAM disk and the toolchain, not testing. The ARM job fell from 5.5 to 1.6
minutes for the placement change, which is the one big variable cost.

**What it cannot catch, and that is the price.**

- A break on a platform whose crate did not change is still caught, *if* the
  cause is in the diff: a Windows-only path in `itsanas-drive` that breaks
  because `itsanas-store` changed runs on the Windows leg, because
  `itsanas-drive` depends on `itsanas-store`. That is the dependents rule, and
  it is why a change to `itsanas-crypto` or `itsanas-store` still tests nearly
  the whole workspace.
- A break that comes from **the environment** is not in any diff: a new
  stable rustc with a new lint or a changed inference, a runner image that
  drops a tool, a dependency yanked upstream. A PR touching only `itsanas-wire`
  will not see it in `itsanas-node`. **Only the push to `main` and the nightly
  run catch those**, so such a break shows as a red `main` after a merge rather
  than on the PR that would otherwise have shown it first. Whoever sees a red
  `main` or a red nightly fixes it before the next step.
- A pull request is tested against `main` as it was when it ran, and branch
  protection does not require it to be up to date (`strict: false`). A PR
  touching `itsanas-wire` that stays open while a crypto change merges is not
  re-run; the full run used to cover its whole tree against the older `main`,
  the selective one covers less. The push to `main` catches the combination.
- `verify` checks that every skip was *planned and explained*, not that the
  plan is *right*. A `Test (...)` leg that tested nothing because the plan
  said so reports "pass" and is never looked at by `verify`. What keeps the
  plan right is `check-ci-scope.py`, and nothing else.
- A test that reads a file outside its own crate breaks the mapping. One does
  (`itsanas-android` includes the Kotlin `Native.kt` with `include_str!`), and
  `android/` is mapped to that crate for that reason. A new one must be added
  to `ci_scope.py` the same way, and nothing detects that it was not.

### Named by the final verification pass, not fixed — 2026-10-01

The `itsanas-redteam` pass over the autonomous run of 2026-09-30/10-01 found
eight; five were fixed with red-team tests (PR of 2026-10-01). These three are
open, each with the scenario that hurts:

- ✅ **Fixed 2026-10-13 (0.1.7): the rebuild streams in batches of 4096 rows** (`red_team_a_rebuild_in_batches_agrees_with_the_disk_across_every_boundary`). Was: **The vault rebuild after an unclean exit holds every blob in one map.**
  `Vault::open` walks every owner's blobs into a `BTreeMap` (64-byte key + 8
  bytes each) before it writes: about 16 million entries, 1.2 GB of RAM plus
  map overhead, for a terabyte hosted in 64 KiB chunks. On a 4 GB Pi after a
  power cut the open fails or swaps, `Node::open` fails, and the service
  crash-loops. Streaming the rebuild in batches is the fix.
- ✅ **Fixed 2026-10-13 (0.1.7) at the source: a machine never dates a presence before the last one it signed** (`presence.last`; `red_team_a_machine_rebooted_into_1970_still_dates_its_presence_after_the_last`). Was: **The relay orders presences by the device's own clock on the behind
  side** (DESIGN §6 clock rule): a Pi rebooted with no RTC into 1970 announces
  presences dated before the one held for it, and stays relay-blind until its
  clock passes the held value -- i.e. until NTP comes back.
- ✅ **Bounded 2026-11-25 by the signed roster** (`red_team_ids_a_refusal_names_are_checked_against_the_signed_roster`): an id the machine's roster knows withdrawn is not offered, and one it holds no claim for is shown as named by the coordinator alone. A machine whose roster is still empty cannot check, and says so beside each id. Was: **Android's cap-named ids live in process memory and come from the
  coordinator's text** (`coordinator::cap_named`). A hostile coordinator can
  name arbitrary ids and the app offers Disconnect buttons for them; withdrawing
  still needs the account's signature, so the harm is a person withdrawing a
  device they did not mean to, on a coordinator's word.

### Filenames across three operating systems — 2026-09-16

Found by asking what a real person's folder contains rather than what a test
writes into one. `docs/MVP.md` test N is the fleet version of this.

**Already handled, and it is the same list Syncthing and Drive arrived at.**
`crates/itsanas-store/src/path.rs` rejects trailing spaces and dots — Windows
strips them, so `evil.txt ` and `evil.txt` would be one file on one machine and
two on another — plus Windows reserved device names, backslashes, drive-letter
prefixes, control characters and `..`.
`crates/itsanas-folder/src/scan.rs` ignores `.DS_Store`, `Thumbs.db`,
`desktop.ini`, `ehthumbs.db`, the `~$` and `.~lock.` prefixes Office and
LibreOffice leave beside an open document, and the `.tmp`, `.crdownload` and
`.part` suffixes of a download in flight.

**This entry first listed three open problems. Two of them were wrong, and
running them on the laptop is what showed it** — they had been inferred from
the absence of code, which turned out to be the wrong evidence. Kept here in
corrected form, because the correction is more useful than the claim was.

* **Case-only pairs: one spelling kept on a disk that folds case, the other
  left alone in the account and reported.** `Camera/IMG.JPG` and
  `Camera/img.jpg` are two distinct logical paths, and on Linux they are two
  files. On NTFS or APFS, which fold case, they are one. The first run of
  this entry (2026-09-16) saw the conflict machinery keep **both**, naming a
  copy `Camera/img.local-<id>.jpg`; that is no longer what happens, because it
  rewrote the second spelling for the whole account as an edit of the first.
  Since the red-team sweep (2026-11-27), a pass on Windows or macOS keeps one
  spelling here (the one on the disk, else one this folder already synced,
  else the first), leaves the others in the account untouched, makes no
  `.local-` copy, reads no delete from their absence, and lists each in
  `report.failed` with the reason. The test is
  `red_team_a_case_only_pair_from_another_machine_is_not_rewritten_by_one_that_joins`
  (`crates/itsanas-folder/tests/folder.rs`, compiled on Windows and macOS only).
  Still open: the skipped spelling is not visible as a file on that machine, so
  its content cannot be reached from there.
* **Long paths: fine.** A 305-character logical path — over 400 absolute — was
  stored and written to NTFS without complaint, well past the traditional 260.
* **Unicode normalisation: the third prediction, and it was wrong too.** This
  entry said a Mac would duplicate every accented filename. Run on an M4
  MacBook Air (APFS) on 2026-09-16 — write the decomposed spelling, then the
  composed one:

      FILES: 1
      CONTENT Café.txt -> B-was-NFC

  One file, holding the second write, under the first spelling's bytes. **APFS
  is normalisation-insensitive and normalisation-preserving.** A Mac therefore
  matches an existing accented name whatever its form, and does not re-upload
  what it received from Linux — which was the whole basis of the warning.

  Nothing here still normalises, so the store can hold both spellings as two
  logical paths, and on a Mac those collide into one file. That is the **case
  collision above**, not a new failure: one spelling is kept on the Mac and the
  other stays in the account, reported.
  Canonicalising to NFC on ingest is still the tidier design; it is no longer
  urgent, and it was never the emergency this entry claimed.

  Three predictions made from the absence of code, three refuted by running
  them. The lesson is cheaper to write than to keep relearning: **absence of
  code is evidence about code, not about behaviour.**

None of this is a security hole and none blocks the A–M and O verdict.

### What an adversarial sweep found and what is still open — 2026-09-09

Eight attack surfaces, each read by an agent told that returning nothing was an
acceptable answer, and told not to report anything the code already defends
against or the docs already state as a limit. Five of the eight produced
findings. **Four were fixed the same day and carry red-team tests**; what
follows is what is *not* fixed, written down so the absence is a decision
rather than a gap somebody discovers.

The four that were fixed, for the record, are in the git log: uninitialised heap
reaching a user's file through the ProjFS binding; one key minting accounts and
renewing its joining allowance on a coordinator; forged holder records letting a
stranger talk a node out of its only copy; and log segments escaping the pledge
entirely. Plus two in the installers — `--clean` piped from the network ran
`./clean.sh` from the current directory, which is arbitrary code execution in a
script that removes a service and a passphrase file, and the unsafe-code gate
was never in CI.

**A refused request cost the host a full walk of its vault — fixed
2026-09-30.** `would_exceed_pledge` read `Vault::stats()`, which lists every
owner's blobs and stats each file, under the storing lock. Measured on the
laptop (release build, warm cache, 64-byte chunks): 70 ms at 1,000 chunks,
686 ms at 10,000, 3.4 s at 50,000 — per refused offer, with every honest store
queued behind it. It and `host_for` now read `Vault::held_bytes`, a total of
`vault_chunks` kept in the same transaction as each row (about 1 µs at any
size). A crash between a blob and its row is caught by a mark set at open and
cleared on a clean drop -- and left set by a write that failed after its blob,
or an open whose rebuild failed; finding it set, the next open rebuilds index
and total from the directories and sweeps staging leftovers. The cost: one
walk per start after an unclean stop, which is most starts on Android and a
Windows daemon stopped by the Task Scheduler. `Node::held_for_others` reads
the running totals too (`Vault::held_bytes` less `held_bytes_for` our own
account), no longer `stats_for`; `itsanas status` still walks, on purpose —
it is the check the total is tested against.

**One peer could hold the inbound listener — fixed 2026-09-17, with what is
left.** The peer server handled one connection at a time, so a single silent
TCP connection shut out every other inbound peer for the thirty-second read
timeout, renewable for free. It was tolerable while every node sat behind a
home router and became the first thing to fix once Nicolas asked to reach the
network from outside. The listener now runs a thread per connection, capped at
32 overall, 8 per IP address and 4 per proven device key
(`itsanas_tls::limits`, IPv6 counted by its /64, and a /48 at twice that; callers a node does not know hold three quarters of the slots at most), and a caller has 15 seconds *in total* to finish TLS
and prove its key (`accept_within`); a per-read timeout alone let a caller
trickle bytes for ever. The coordinator takes the same deadline and a cap of 16
per address. Storing is serialised under one lock so concurrent offers cannot
overfill a pledge. Red-team tests: `red_team_connections_that_say_nothing_do_not_stop_a_node_serving_others`,
`red_team_a_handshake_trickled_a_byte_at_a_time_is_cut_off_at_the_deadline`,
`red_team_one_address_cannot_take_every_slot`,
`red_team_one_device_key_cannot_hold_more_than_its_share`,
`red_team_concurrent_stores_cannot_take_a_host_past_its_pledge`.

Still open, and why: **an attacker with many addresses** fills the 32 slots with
handshakes renewed every 15 seconds — per-address caps do nothing against a
botnet, and nothing at this size will, save that a quarter of the slots stays free for the
machines the node knows. (IPv6 is counted by its /64 and its /48, so one
household cannot pose as many addresses.) **A household behind hairpin NAT is
one address**: machines at home dialling the house's public name may all arrive
from the router's address, and then share the 8 (node) or 16 (coordinator)
slots. Not measured on the Freebox. **An `accept` that fails** -- a connection
reset before it was taken -- used to stop the node's listener for good while the
daemon carried on without one; it now waits 200 ms and carries on, as the
coordinator always did. That error was not reproduced and has no test. **An authenticated stranger** (a free
keypair) can keep a session busy with valid requests; there is still no
per-connection request cap on the peer protocol, and a round pushing a large
account legitimately needs many requests on one connection. **Refused stores
queue behind the storing lock**, but since 2026-09-30 (HANDOVER §8 3b) the
pledge check under it reads the running total rather than walking the vault,
so a refused offer costs a lookup, not a walk.

✅ **`itsanas pledge` and the Android setters keep the split** (2026-09-30,
HANDOVER §8 3a). `keep`, `pledge`, `space --apply` and the Settings page all ask `Node::check_split` before saving, so `keep 70G` then
`pledge 1G` is refused with the `space --pledge .. --keep .. --apply` command
and the file is left as it was; `pledge` counts only other accounts' bytes as
hosted (`Node::held_for_others`). Tested through `set_pledge` / `set_keep`,
not through the JNI shims. Still only the honest client: a rebuilt one skips
it, which is host-side enforcement (§8 1c, deferred).

**A chunk-size sequence is a fingerprint of the plaintext.** Content-defined
chunking means the boundaries are a function of the bytes, so the sequence of
sizes a host stores identifies a known file to anyone who has a copy of it —
which is the confirmation attack blinded addressing exists to prevent, arriving
by a different door. Today the scheme protects *contents* against a host and
does not protect *which file it is* against a host that already has a
candidate. **Padding does not fix it -- measured 2026-10-06** on 30.2 GiB of
real files (`cargo run --release -p itsanas-store --example padding_cost --
<folder>`): of files of two chunks or more, 98.2 % have a size sequence no
other file shares; Padmé (+1.5 % disk) leaves 77.8 %, powers of two (+59.8 %)
19.2 %, every chunk at 256 KiB (+265.6 %) still 4.7 %, by chunk count alone.
**Decided 2026-10-06 (Nicolas): keyed chunking** -- ✅ built 2026-10-20
(HANDOVER §8 3c). Not a secret gear table: Truong, Merz, Scarlata, Gunther and
Paterson, "Breaking and Fixing Content-Defined Chunking" (CCS 2025, ePrint
2025/558) recover keyed gear tables (Bupstash, about 1 GiB of known plaintext)
and the keyed schemes of Borg, Restic, Duplicacy and Tarsnap. Built instead is
the paper's provably secure Chk-PHTE: a rolling polynomial hash over a 64-byte
window at a secret point of GF(2^61-1), then SipHash-2-4 (a PRF) under a second secret
key, cut where the masked bits are zero; both keys derive from the account's
master secret, so every device of one account cuts alike. Proved by
`red_team_a_host_cannot_recognise_a_file_by_its_chunk_sizes`. Its ceilings
(paper section 5): equal chunks stay equal (deduplication within an account
needs it) and a file's total length stays visible; files stored before it keep
their old public chunks, recognisable, until rewritten (re-cut on the next
write, re-uploaded once); a device on an older version cuts differently and
stops deduplicating with upgraded ones until it upgrades. Cost, measured
(`examples/phte_cost.rs`, Xeon 2.1 GHz, 256 MiB): public FastCDC about 1.9 GB/s, keyed about 75 MB/s, keyed plus seal about 65 MB/s. The PRF is SipHash-2-4 and not AES because AES without hardware instructions ran 16 MB/s against 180 with AES-NI, and every device of an account must use one PRF; SipHash runs about 60-75 MB/s either way. A Pi 4 and phones are not measured: `itsanas bench` on them
is Nicolas's next measurement.

**The LAN beacon grouped an account's machines** -- ✅ fixed 2026-09-30
(§8 3d). The version 1 owner tag was a plain hash of a public key, so anyone on
the same network could tell which machines belong to one account, and anyone
who knew a user id could recognise it. Not by a tag rotated per epoch, as this
entry once said: a Pi 4 boots in 1970 and would stop recognising its household.
Version 2 carries a fresh 16-byte nonce and a 16-byte hash keyed on a secret
derived from the account's master secret, over nonce and device: two beacons
of one account are unrelated, only the account's own machines recognise them,
and a tag copied onto another device fails
(`red_team_two_beacons_of_one_account_carry_unlinkable_tags`,
`red_team_a_stranger_holding_the_user_id_cannot_recognise_the_tag`,
`red_team_a_tag_lifted_onto_another_device_is_not_recognised`). Version 1 is
still read, as a stranger that is dialled
(`red_team_an_upgraded_listener_still_learns_a_not_yet_upgraded_sender`), so a
mixed fleet loses LAN grouping during an upgrade, not LAN discovery; the
coordinator path never reads the tag. **Still open, named:** a whole v2 beacon
replayed from elsewhere reads as "mine" (one wasted dial; TLS device pinning
refuses it); the device id is still in the clear, so one machine stays
linkable across networks; and a version 1 build refuses version 2, so a
not-yet-upgraded machine hears nobody and is found only because the upgraded
ones dial it. A replayed *version 1* beacon of an upgraded machine no longer
demotes it (`red_team_a_replayed_version_1_beacon_does_not_demote_an_upgraded_machine`,
found by `itsanas-redteam`). Also named by it: a machine whose system refuses
randomness sends no beacon and now says so at once, untested for want of a
seam to fail the RNG; and the household key is copied into BLAKE3's keyed
hasher, which does not zeroize it -- the same residue `chunk_id` leaves with the
blinding key.

**The integrity surface, by hand -- 2026-09-30 (HANDOVER §8 2a).** What a
hostile host or peer can make this node believe. Each attack, the code that
refuses it, and the test:

| Attack | Refused by | Test |
| --- | --- | --- |
| Alter any envelope field | device signature | `tampering_with_any_envelope_field_invalidates_the_signature` |
| Sign as another device | `verify` against `envelope.device` | `a_segment_signed_by_another_device_is_rejected` |
| Envelope lies about the body's range | `open` cross-checks first/last | `an_envelope_that_lies_about_its_body_is_caught_on_open` |
| Drop a segment from the middle, skip sequences | `validate_chain` | `a_host_dropping_a_segment_from_the_middle_is_detected`, `a_sequence_gap_is_detected_even_when_the_chain_links_up` |
| Re-serve old segments | versions in the sealed body; idempotent merge | `syncing_repeatedly_changes_nothing`, `re_resolving_a_conflict_is_idempotent`, `an_offline_device_does_not_resurrect_a_file_deleted_while_it_slept` |
| Noise under a real chunk address | `accept_chunk` (open + `chunk_id`) | `red_team_a_relay_cannot_poison_a_chunk_on_the_ordinary_pull_path`, `red_team_a_host_cannot_answer_a_repair_request_with_rubbish` |
| Oversized chunk | length check before decryption | `a_reply_too_large_to_be_a_chunk_is_refused_without_decrypting_it` |
| **Lift a genuine body into an envelope signed by its own key** | ✅ **fixed** 2026-10-19: the account's roster; a chain from a key no claim of the account names is not applied | `red_team_an_armed_roster_applies_no_chain_from_a_key_the_account_never_claimed`, `red_team_an_open_node_admits_to_its_roster_only_what_its_account_signed` |
| **Serve noise: the file adopted with a hole, the round "finished"** | ✅ **fixed**: a refused chunk counts as missing | `red_team_a_chunk_that_does_not_match_its_address_leaves_the_file_deferred` |
| **Serve noise: recorded as a holder** | ✅ **fixed**: only chunks on disk afterwards are recorded | `red_team_a_relay_that_serves_noise_is_not_written_down_as_a_holder` |

**Fixed 2026-10-19 by the account roster (HANDOVER §10 7); what follows is the hole as it was.** A host can re-sign a lifted body. The seal binds
a segment body to its owner and segment id (`SealContext.address`), not to the
device that signs the envelope. A host holding any genuine segment of an
account keeps id, owner and sealed bytes, names its own free keypair as
`device`, and signs: the envelope verifies and the body opens. Served back to
the owner's own machine, that "stranger's chain" is applied past the rule that
skips a device's own log (`apply_replaying`, `Replay::OthersOnly`), so the
owner replays its own operations -- and every release it made is undone, the
content pulled back onto its disk up to the pull ceiling. Other devices'
operations replayed this way are idempotent (their versions are sealed). A
check was written and withdrawn in the same session: "every entry's version
names the signing device at its sequence" is true of everything
`write_stream` and `remove_file` log, but a keystore replaced over a kept store
seals entries written under the old key, segments already on hosts from such
a node would then stall every peer's round, and restamping at flush makes the
announced version differ from the index (two sides disagree on whether a later
edit conflicts) -- all found by `itsanas-redteam`. The fix is a protocol
change: the device id in the seal context of new segments, or an account
device roster to check `envelope.device` against.

How it is closed: every node keeps its account's **roster** (`account_roster`
in the store), armed when the node opens. A device joins it on a claim signed
by the account's key, presented in a session, returned by a host, or handed
over by a host that kept it (`Request::Claims`, peer protocol 11, answered
only to a device that presented a claim for the same account). A chain whose
signer is not on the roster is deferred (`unrostered_chains`), so a lifted body
under a host's key is never applied; a revocation removes a device for good.
What it does not cover: a thief holding the passphrase signs claims too.

**Not examined or not tested here, named:** a segment for another owner is
refused twice (`open_segment`'s owner check, then the AEAD) and no test can
tell the two apart; a body moved under a *new* segment id fails the AEAD
(`red_team_a_body_moved_under_a_new_segment_id_does_not_open`); a chain served out of order is refused by
`validate_chain` as a break, which refuses that chain rather than reordering
it; a hostile host stalling a round with one segment that fails any check
above is fixed on the ordinary pull by §8 2c (next paragraph); a version vector that wins over or
resurrects a delete needs the owner's log key, which is the identity surface,
not this one; a coordinator is not in the integrity path for data (it hands
out addresses; TLS pins device keys) and was not re-read; tail truncation (caught
since 2026-11-18 by the chain length each presence signs, `Store::behind`) is
§9, deliberate. From `itsanas-redteam` on the noise fixes: a liar is still
recorded as a holder if the chunk reaches this disk by another route during the
same pull (a concurrent write of identical content), because the record is
"present afterwards", not "accepted from this peer" -- a narrow window, not
reproduced; and noise on a chunk several files share is fetched and refused
once per file in a round.

**One refused chain no longer stalls a pull -- 2026-10-01 (HANDOVER §8 2c).**
`session::pull_scoped` takes and applies each device chain on its own: a
segment `put_segment` refuses drops the rest of that chain and keeps its
genuine prefix (`keep_chain`), and a chain that fails `validate_chain` or
whose body does not open is left out (`apply_per_chain`); the other chains
are applied, `SyncReport::refused_chains` counts the chains left out, and
`itsanas sync` and the daemon print it. The forgery needs no compromised
host: a free device key signing a segment under someone's user id is kept by
any vault (signature, not membership) and was enough to stop that account's
pull on every node that fetched it, round after round. Tests:
`red_team_one_forged_chain_does_not_stall_the_pull_of_the_others`,
`red_team_a_host_serving_a_forged_segment_loses_that_chain_not_the_call`.

On 2026-10-30 the other doors. `drain_vault` (the daemon's only intake from a
sibling behind NAT, and `backup restore`'s) and `fetch_only` (`itsanas get`,
the phone's open, a budgeted `keeping::round`) apply per chain through the
same `apply_per_chain`, and the catalogue walk behind `chunks_for`,
`chunks_for_all` and `catalogue` leaves out a device chain whose body does
not open, where one forged segment used to fail every listing and every
on-demand open. `SyncReport::refused_devices` names the first three refused
devices (`REFUSED_DEVICES_NAMED`) and the refused line prints their short ids,
`and N more` past that, worded by where the chain was met (`from this peer`,
`pushed into this vault`, `on the backup`); the daemon says a refused set at
the drain once per half hour and a new one at once, and `backup restore`
says it in the foreground and as the daemon's disk job alike
(`backup::restore_summary`). A chain the catalogue walk leaves out makes the
listing incomplete and is named in `Catalogue::left_out`, which `itsanas ls`
prints: a genuine sibling's segment damaged on this disk lands there too. This
device's own chain is never refused: in `apply_per_chain`, as in the walk, it
failing to open is an error. Tests:
`red_team_a_forged_chain_pushed_into_the_vault_does_not_stall_drain_vault`,
`red_team_a_forged_chain_does_not_stop_fetch_only`,
`red_team_a_forged_chain_does_not_stop_a_budgeted_round`,
`a_report_names_the_first_refused_devices_and_counts_them_all`,
`a_refused_chain_is_said_on_the_sync_line`,
`red_team_a_chain_the_listing_leaves_out_marks_it_incomplete_and_is_named`,
`this_devices_own_chain_failing_to_open_is_an_error_not_a_refusal`,
`a_restore_says_the_chains_it_refused_on_the_backup`,
`a_listing_that_left_a_chain_out_says_so`,
`the_drain_says_a_new_refused_chain_at_once_and_the_same_one_once_a_window`.
Named, not done, one line each:
- The budgeted `keeping::round` now refreshes through `refresh_tolerant`, untested end to end for the reason above; its forgery test goes red on the catalogue walk and on `fetch_only`, not on that switch.
- The refresh stage is tested on `keep_chain` directly, not end to end: no test server can serve a tampered segment.
- A refused chain stays in the vault: relayed onward, re-opened and re-refused on every content round; no quarantine.
- The prints themselves are not under test: the daemon's drain line (its throttle `drain_refusal_due` is), `backup restore`'s line (its text `restore_summary` is), `itsanas ls`'s note (its text `describe_left_out` is).
- The phone's listing carries `complete` (now false when a chain is left out), not the device ids; `itsanas-drive` and the callers of `fetch_only` do not show a refused set.
- Keeping strangers' segments out of an account at all is the roster of HANDOVER §10 question 7.

**The confidentiality surface, by hand -- 2026-09-30 (HANDOVER §8 2b).**
What a host learns, alone or comparing notes with another host. Read, not
fuzzed: `SealContext` and `seal_chunk`, `SegmentEnvelope`, every `Request` and
`Response` and the `PeerService::handle` that answers them. Each attack, what
stops it, and the test:

| Attack | Stopped by | Test |
| --- | --- | --- |
| Two hosts of two accounts match equal chunk addresses | address keyed on the account's blinding key | `chunk_ids_deduplicate_within_a_user_but_not_across_users` |
| Two hosts of two accounts match equal sealed bytes | per-account root and owner in the seal's key and nonce | ✅ **newly tested**: `red_team_two_accounts_sealing_one_file_share_no_sealed_bytes` |
| Confirm a guessed file from its address | address is not the content hash | `chunk_id_does_not_expose_the_plaintext_hash` |
| Read a path or a byte of content on a host | sealed chunk and sealed segment body | `the_sealed_body_does_not_leak_the_path_in_plaintext`, `the_hosts_hold_everything_and_can_read_none_of_it` |
| Learn from a repair request which chunks exist only on hosts | asked only of peers the ledger records as holders | `red_team_a_stranger_is_not_told_which_chunks_this_node_has_lost` |
| Two accounts' identical files matched by chunk sizes | nothing | ✅ keyed chunking (Chk-PHTE) 2026-10-20, the fingerprint above; ceilings: equal chunks, total length, old files until rewritten; padding measured and rejected 2026-10-06 (HANDOVER §8 3c) |
| **A stranger reads any account's metadata from any host** | the account roster: every read is answered only to a device whose presented claim names the account | ✅ **fixed** 2026-10-19, `red_team_nobody_but_the_account_reads_what_a_host_holds_for_it` |
| Operation count per publish | nothing: `first_sequence`..`last_sequence` in the clear | ⬜ **by design**, `validate_chain` needs them |
| Size and time of each edit | nothing: body length, chunk count and when they arrive | ⬜ **by design**, ARCHITECTURE §8 |
| An error a peer provokes echoes a local path | refusal texts are fixed strings or `put_segment`'s errors, none of which carries a path (`StoreError::Io` is not returned there) | read, no test |

**Fixed 2026-10-19 (peer protocol 11): reads are scoped to the account.** Every read (`read_owner` in `service.rs`) is answered only to a device whose presented claim names its account, a service with no `Owners` reads to nobody, and an older client that presents nothing is told to update. What follows is the hole as it was: `handle`
answers `Heads`, `Segments`, `Chunk`, `HaveChunks` and `ChunkSummary` for
whatever `owner` the request names, and TLS proves only a device key that
anybody can generate (`itsanas-tls` asks no client certificate). So anyone
who knows an account's user id -- and every host of that account does --
reads from any host of it the device list, every envelope (operation counts,
body sizes, cadence), which addresses exist, and the sealed chunks. Contents
stay sealed; the metadata ARCHITECTURE §8 concedes to *hosts* is conceded to
*everyone*. Not a one-function fix: the only rule a host could apply is "a
device of that account", and a brand-new device recovering an account has
signed nothing yet. It needs the account device roster that HANDOVER §10
question 7 asks about; one roster would close both.

**Two hosts of one account** hold byte-identical chunks under identical
addresses and see the same user id in every request: they can tell they hold
the same account's data, which is what replication and audits need. Blinding
hides content equality *across* accounts, not account identity from hosts.

**Not tested here, named:** the two residues of the integrity pass. The
has_chunk race in `session/fetching.rs` `kept` needs a second writer injected between
the fetch and the check, and no seam exists for that -- not a five-line test.
✅ Repeated fetches of one noisy chunk shared by several files cost one
chunk-sized download per file per round; since 2026-11-17 an address is asked
for at most once per application of a round's segments (`AskedOnce`,
`a_chunk_that_came_back_as_noise_is_asked_for_once_a_round_not_once_a_file`).

**And the thing the sweep could not check.** Three of the eight surfaces —
losing data through the store and garbage collector, secrets in the repository
and its history, and the wire protocol — ran out of budget before finishing.
They are unexamined, not clean.

### The identity surface, examined 2026-09-15

By hand, one surface: accounts, enrolment, withdrawal, escrow recovery and a
second machine joining. Four findings, all fixed in the same change.

- **A withdrawn device came back with one command.** Every keystore holds the
  master secret, so a stolen machine with its passphrase signed a claim dated
  after the withdrawal and the directory, ordering by timestamp, took it. Now
  final (`red_team_a_machine_holding_the_master_key_cannot_bring_a_withdrawn_device_back`,
  `a_later_enrolment_does_not_supersede_a_withdrawal`).
- **A withdrawal lost to a faster clock.** Same ordering, other direction, and
  the coordinator answered `Done` either way
  (`red_team_a_withdrawal_signed_on_a_slow_clock_still_withdraws`).
- **`itsanas login --from` forgot the coordinator it recovered from**, so the
  `itsanas register` it told the reader to run had nowhere to go. The bench never
  saw it because its restored machines sync by explicit address; it now checks
  the setting and enrols, lists, withdraws and fails to re-enrol a machine.
- **`device list` could not show a machine silent for a week.** See M6.

Also added: `itsanas passphrase`, because a passphrase that cannot be changed
stays wherever it was first typed; and a test pinning the coordinator's wire
numbers (`red_team_coordinator_messages_keep_their_wire_numbers`), since this
change is the first to add a message since the coordinator was deployed and
the peer protocol has already lost a week to a renumbered enum.

A fifth, found by the audit of the change rather than the sweep: **`itsanas sync`
with no address read only configured peers**, so a freshly restored machine had
nothing to sync with unless an address was typed — which test A forbids. It now
also dials the account's devices the coordinator lists, pinned; the bench checks
it from a machine with nothing configured.

**What finality costs.** Whoever holds the master secret can now withdraw the
owner's legitimate devices, and the owner cannot answer with a newer claim:
each machine removes its node directory and logs in again, re-downloading its
share. The trade is deliberate and written in `claim.rs`. "Whatever the clocks
say" holds within the one-hour skew: a withdrawal signed on a clock more than an
hour ahead is refused as from the future.

**Still open, and not fixable by a patch:** a stolen node with its passphrase is
the whole account, because the master secret lives in every keystore; the
remedy is a new account and nothing rotates identities. Withdrawal does not
reach the peer protocol, so a withdrawn machine on the same LAN still syncs.
The escrow container carries the lodging machine's device seed beside the
master secret — no extra exposure, since the master secret already outranks
it, but the restore discards it and it need not be there.

### A local change goes out in seconds; a portable copy rounds every minute — 2026-10-22

Hand test: a file written on the laptop reached a portable key five minutes
later, the key's own round. A change the daemon takes in from its folder now
makes the next round due 5 s later (`SETTLE`, `control.rs`), never sooner than
30 s (`MIN_INTERVAL`) after the last round, so a folder rewritten every second
costs a round per half minute at most; only files taken in or deleted here
count, not what a peer's push wrote out. A portable copy's base interval is
60 s instead of 300 s (`PORTABLE_INTERVAL`, `daemon.rs`), and its banner says
`portable  yes` on stdout. The daemon publishes the port it really listens on,
but `register` announces `config.listen`, and a peer read the coordinator only
at its hourly publication (`PUBLISH_EVERY`), so a peer that read before the
key's daemon started dialled the registered port for up to an hour.
**The stale address is now handled (2026-10-22):** a machine of the account
that answers at none of the addresses held for it makes the next round read
the coordinator again, two minutes after the last read (`REREAD_AFTER_MISS`,
`contact.rs`), so the new port is dialled within two rounds; while it stays
missing the wait doubles up to the hour (2026-10-23), so a machine that stays
off costs about four extra reads, not 288 a day; the daemon's
snapshot gives the port it is bound to, and `register` beside a running daemon
names that port before asking for a passphrase instead of failing on the lock.
**Hosts of other accounts too (2026-11-17):** a host the coordinator names
that answers nowhere waits before its next dial, a minute doubling to the half
hour, where it was dialled at every round for the week the coordinator keeps
its address (`Contact::introduced_due`,
`red_team_an_introduced_host_that_is_off_is_not_dialled_every_round`); an answer
ends the wait (`an_introduced_host_that_answers_is_due_again_at_the_next_round`).
**Two houses on 192.168.1.x, and virtual adapters (2026-10-23):** the laptop
and a Mac in another house dialled each other's 192.168.1.x address from the
coordinator at every round; a private (RFC 1918) address of the account's
machines is now dialled only when local discovery heard that machine here
(`Contact::dialable`), or when discovery is off. The laptop's log also said the
portable key beside it "moved" every round between 192.168.1.142 and its VMware
host networks 192.168.19.1 and 192.168.117.1: a beacon copy heard over a virtual
network no longer moves a device heard on a real one, and an address on a
virtual adapter (Hyper-V, VMware, VirtualBox, WSL, Docker, Tailscale-like
overlays) is not published when a real one exists (`itsanas_discover::interfaces`,
through the new `if-addrs` dependency). Still open: "same public address" as
evidence of one LAN needs the coordinator to record where a publication came
from, a protocol change.
**Red-team pass on those fixes (2026-10-23):** the private-address gate also
dropped reachable machines (another VLAN, a VPN at 10.x, a Wi-Fi filtering
multicast, the first seconds after a start); it now opens while discovery warms
up (60 s), one round in six as a probe, and for an address that answered until
it fails, and "heard here" means heard within the expiry. A beacon copy over a
virtual adapter refreshes nothing, so a replay there keeps no machine alive.
The routed address is swapped for a real adapter's only when its adapter is
virtual by name, and a Hyper-V external switch counts as real, so neither
`vEthernet (External)` nor a CGNAT address on a network card is replaced. (The
brief said "only when the replacement is on the same /24"; that never holds
for a host-only or overlay network, so it would have undone the 2026-10-22 fix,
and was not done.) The wait after a miss falls back to two minutes at most once
per ten minutes. A key enrolling at its first daemon start announces the
address the daemon is bound to, a `registered` marker naming another
coordinator makes the node enrol with the configured one, and
`register_only` registers without announcing anything (for `copy-to-key`, whose
call site is still `register_and_announce`). The Windows wrapper restarts at
once after exit 75 at most three times in 60 s.

### At most 20 live devices per account — 2026-09-30, raised 2026-10-22 and 2026-11-20

20 is the current limit, raised from 10 on 2026-11-20. The limit was 10 from
2026-10-22 (ephemeral devices such as portable keys and test machines filled
five slots quickly: « je trouve que 5 machines max est trop faible, il
faudrait au moins 10 avec l'utilisation de devices ephemères ») and 5 from
2026-09-30 ("5 max"). The tests derive every count from the constant.
`MAX_DEVICES_PER_ACCOUNT` in `crates/itsanas-coord/src/claim.rs`;
`scripts/check-bargain.py` holds every current document to it. Before the
bound, any holder of the master secret could mint device ids for free and each
became a live claim the coordinator kept and handed every machine of the
account to dial.

- **On the coordinator** (`Directory::claim`), the bound a rebuilt client
  cannot remove: a live claim for a device it has no claim for is refused when
  the account already has that many live ones, and nothing is written
  (`red_team_one_device_too_many_is_refused_and_nothing_is_written`). The count is
  read inside the write transaction, and redb runs one write transaction at a
  time, so two enrolments racing for the last slot should not both pass; no
  test races them. A withdrawn
  device frees its slot and stays out
  (`red_team_a_withdrawn_slot_lets_one_more_in_and_the_withdrawn_device_stays_out`);
  re-signing a live device takes none
  (`red_team_re_signing_a_live_device_on_a_full_account_takes_no_slot`).
- **On the machine being enrolled** (`coordinator::register_with`), before
  anything is signed, naming the devices to choose from
  (`red_team_one_machine_too_many_refuses_to_enrol_itself_even_where_the_coordinator_would_not`).
  Its count can be short: a machine not enrolled yet cannot ask `Devices` and
  sees only the devices heard from within the week (`ClaimedPeers`). The
  coordinator's count is the one that binds.
- **Mixed versions.** The refusal is `Response::Refused` text, which every
  client prints, and names `itsanas device forget`, which every client has
  (`red_team_a_client_older_than_the_bound_is_refused_in_words_on_the_wire`).
  An account above the bound keeps its devices and cannot add one
  (`an_account_already_above_the_bound_keeps_its_devices_and_cannot_add_one`).

- **A full account whose machines were all lost was locked out for good**
  (found by `itsanas-redteam` before merge). The new machine, not enrolled,
  was refused `register` for want of a slot and `device forget` for want of
  being enrolled, because `forget` listed the account's devices first. Now
  the refusals carry full ids and `forget` with a full id lists nothing; the
  coordinator always took a withdrawal signed by the account from any
  connection
  (`red_team_a_new_machine_of_a_full_account_whose_machines_are_all_lost_can_free_a_slot`;
  the CLI half checked by hand both ways, not by a test).

- **The Android app withdraws a device** (2026-10-01, HANDOVER §8 2e), so an
  account whose machines are all phones is not stuck at the bound. Settings,
  "This account's devices": the coordinator's list with this phone marked, a
  Disconnect button beside every other device, and a confirmation that says
  the consequence (final for that device, its slot freed, what it already
  holds not erased). Joining at the bound opens that screen on the devices
  the refusal named instead of naming `itsanas device forget`. Same core as
  the CLI (`coordinator::withdraw_device`, which refuses the device asking),
  plus a phone rule: only a full id the listing shows
  (`red_team_the_phone_withdraws_only_a_listed_full_id_and_never_itself`,
  `red_team_an_all_phone_account_at_the_limit_can_free_a_slot_from_the_phone`).
  **Not verified:** no screen was opened; the Kotlin compiles
  (`scripts/build-apk.sh debug`, by hand) and nothing runs it.

**Not closed by this:** withdrawn rows are never removed, so the bound caps
live devices, not rows (20 live and any number withdrawn, as before); a device silent for more than a week
re-registering through a coordinator older than `Devices` reads only
`ClaimedPeers` and can be refused by its own client on an account at the
bound. Reads are scoped to the account since 2026-10-19
(`red_team_nobody_but_the_account_reads_what_a_host_holds_for_it`), and a thief with the master secret can still fill the slots, as they could
already withdraw every device. The account device roster of HANDOVER §10
question 7, option 2, was built on it on 2026-10-19 (see "Lift a genuine body
into an envelope signed by its own key").

### The have/missing sweep was going to kill the process before it cost bandwidth

The bandwidth table below was the second problem. The first was that the sweep
built its list with `BlobStore::addresses`, whose own documentation says it walks
the fan-out directories and is "only used by garbage collection and integrity
checking, **never on a hot path**". It was on the hottest path there is: every
round, per peer. At a terabyte that is a recursive `readdir` over sixteen
million files every five minutes, and a `Vec` of sixteen million chunk ids —
**537 MB resident, allocated in one go, against a measured peak of 17 MiB**. The
account size at which the sweep becomes expensive on the wire is far past the
size at which it kills a Raspberry Pi.

**Fixed**: it pages from the index, in chunk order, bounded. That leaves the
bandwidth, below, which is real and still unsolved.

### ✅ A restore depends on chunks that garbage collection will take

**Fixed 2026-11-17:** a replay applies the entries a later one supersedes last
(`engine::superseded_upserts`), so each finds the later version or its
tombstone in place and is passed over without a fetch. A restore downloads what
the account holds now, not its history, and ends in one round when the old
chunks are gone (`a_replay_applies_the_last_operation_of_each_path_and_fetches_nothing_older`).
The network's rounds apply every chain that verified in one call
(`apply_per_chain`), so a version another machine superseded is passed over
too (`a_version_another_machine_superseded_is_not_fetched_by_a_replay`).
Not covered: an old version whose later one is itself unavailable is still
fetched and shown until the later one arrives, as before. The finding as it
stood:

Found by the paging change, which briefly narrowed the sweep to *referenced*
chunks and made `a_replacement_device_pulls_a_whole_corpus_back_from_a_stranger`
defer two operations out of thirteen. The reason is worth keeping: a replay
applies operations one at a time, so restoring an account needs the chunks of
every operation in its log — including a version that a later edit superseded
and a file that was deleted. Those chunks live on only until collection takes
them.

So a device restoring *today* works because the superseded chunks are still
around, and a device restoring after the origin has collected them defers those
operations for ever, never marking the replay applied. The sweep now includes
chunks awaiting collection, which preserves today's behaviour and does not fix
the underlying thing: the replay wants the **last** operation per path when the
earlier ones cannot be completed, and does not know it.

### An idle node's disk writes: 962 KB a round, now 447

Measured over seven hours on three machines with an account of about a
megabyte: **313 MB/day on the Pi, 296 on the VM**. Then a controlled experiment
on a test node — two six-minute phases, repeated after each change:

| | written per round |
| --- | --- |
| daemon with no peer configured | 61 KB |
| with two peers, at the start | 962 KB |
| after re-stamping only aged ledger rows | 780 KB |
| after replacing the O(account) listing with a summary | 788 KB |
| after writing the audit's sixteen answers once instead of sixteen times | **447 KB** |

**94% of it is the sync round**, and the hypothesis those numbers pointed at was
right: the cost is the **number of transactions**, not their content. Writing
fewer rows bought 19%. Removing the whole chunk listing from the wire bought
*nothing at all* on disk — it is a network saving, and reporting it as anything
else would have been the failure this project keeps catching itself in.
Collapsing sixteen commits into two bought 43%.

A copy-on-write engine charges by the commit: some tens of kilobytes whatever
the transaction contains. That is now measured rather than supposed.

**What is left, and it is the same shape.** A round still opens a transaction
for contact, one for the applied markers, one per accepted segment, one for the
probe, one for the reliability record, and `refresh_released` and
`take_on_hosting` open their own. One transaction per round is the end state and
is a real refactor of the index API; 129 MB/day is where this sits until then,
against 313 when it was found.

**2026-10-23: the commits of a round that changes nothing, removed.** Counted
first, on a bench anyone can rerun (`scripts/idle-writes.sh`: a coordinator
and two accounts hosting each other on one machine, idle): **eleven commits
an idle round**, four of them `clear_loss` from the local-loss sweep, which
committed once per chunk it looked at whether or not a loss was recorded,
and the rest rows rewritten with what they already held -- a member
admitted again, the contact stamp moved by seconds, a disk-check cursor
put back where it was, the pledge file rewritten seven times a round with a
new `updated`. Now each reads before it writes: the sweep settles in one
transaction or none, `clear_loss` and `admit_member` leave a row that
already says it, the contact stamp moves in steps of `SEEN_STEP` (15
minutes, against readers that ask in days, and the hourly uptime ring
untouched within its hour), `check_disk` aborts a pass that changed
nothing, and `pledges::publish` rewrites an unchanged promise once an hour
(`PUBLISH_STEP`, against a seven-day staleness). **218 KB a round on the
bench before, about 100 after**, two commits left: the audit's reliability
record, which does change, and the claim a host keeps, re-signed by its
device every round (`issued_unix`). **2026-10-27: that second one is gone,
84 to 60 KB a round** on the bench, measured twice under WSL -- the level
of a daemon with no peer at all (61 KB above), so an idle sync round now
writes nothing of its own. The reason given here for keeping it was wrong:
the kept claims feed only `admit_roster` (membership) and are ordered by
date only against each other (`supersedes`), so a copy up to
`KEEP_CLAIM_STEP` (15 min) old says the same; a new pledge, a later step,
are written, and an older claim never replaces a newer one
(`Owners::adds_nothing`, `red_team_a_claim_presented_again_unchanged_is_not_written_again`).
**The same evening, the floor itself: the snapshot.** The bench at a
ten-second round hid it; inotify on node 1's home (no strace in WSL) showed
`status.snapshot` rewritten at every pass of the loop, every two seconds
whatever the interval, beside one commit of each database a round. At a
one-minute round: **164 KB a round**, 30 rewrites of some 4 KB of journal
each; at the default five minutes that is 150 rewrites, about 600 KB a
round, on the order of the 129-313 MB/day sampled on the fleet. Now
written after a round, when the folder or the interval changes, and
otherwise at most every half minute (`snapshot_due`, `SNAPSHOT_EVERY`):
**50 KB a round at one minute**, measured; ten rewrites a round at five
minutes, extrapolated, not measured. Its stamp keeps every reader's
meaning: `stale` past two intervals, the fleet's S row, the steering
tests' heartbeat (all nine pass under WSL). **What is left, counted** (every
store commit instrumented, over the measured rounds only): two commits a
round, both real changes -- the disk check's cursor (`check_disk`, kept on
disk so a pass survives restarts) and the audit's reliability record
(`note_audit`) -- and two snapshots. Two other no-op commits were found in
the first rounds after a start, and removed (`put_chunk` re-indexing a
chunk held at its size, `forget_holders` forgetting nothing); they do not
show in an idle round, so they changed its 50 KB by nothing. Then the
cursor: written at most every `CHECK_CURSOR_STEP` (15 min) and moved in
memory between, **36-40 KB a round** (measured twice). What is left is the
audit's reliability record, one commit a round, and two snapshots. Below
this, the end state is still one transaction per round. Also measured, and a dead end:
`Durability::None` costs the same bytes as a durable commit on redb 2
(`crates/itsanas-store/examples/commit_cost.rs`: 24 KB per one-row commit
either way; the same 200 writes cost 4.8 MB one per commit, 1.4 MB seven per
commit, 0.6 MB in one). Not yet measured on the fleet, whose rounds touch
more peers; what is left there is the same shape, and the end state is
still one transaction per round.
**2026-12-17: the snapshot's fault again, in the trash's note.** The bench does
not count an empty file, so it never showed `trash-shared`, written again at
every look of the loop with two syncs of the disk each time. Counted on a real
daemon under WSL: 30 rewrites a minute, 43 000 a day, for a trash that had not
moved; none since (`red_team_the_noted_trash_is_written_only_when_it_changes`).
In a minute with nothing to do, only the snapshot and the index are written,
twice each.

### The have/missing sweep was O(account) per round, per peer — reconciled now

`push_scoped` listed every chunk it held to ask a peer which were missing: 32
bytes per chunk, per round, per peer. One two-thousandth of the account each
round.

| Account | Per round, per peer | Per day at the five-minute interval |
| --- | --- | --- |
| 1 GB | 512 KB | 144 MB |
| 10 GB | 5 MB | 1.4 GB |
| 1 TB | 512 MB | 147 GB |

It bought an exact answer to a question whose answer is almost always "nothing
has changed", and paid in full for it every five minutes.

**A round now asks for a summary first**: one hash over the chunk id space,
split into 256 buckets. Agreement ends the exchange — the ordinary round costs
8 KB of bucket digests whatever the account weighs (written as "about a hundred
bytes" here until 2026-10-04; the host sends all 256 digests). Disagreement names the
buckets that differ and only those are listed, so the cost follows the
*difference* rather than the size. That is the property that makes this
affordable at a scale nobody has arbitrated.

Three things it deliberately does not do:

* **It does not judge.** A differing hash is a question. What follows is the
  same have/missing exchange as before, over a slice. Nothing is withdrawn,
  sanctioned or repaired on the strength of a summary — an aggregate-challenge
  design considered first would have destroyed sixty healthy holder records for
  every real one, on nothing worse than a disk going soft.
* **It does not let the ledger rot.** A round that touches nothing would let
  every holder record age past `CONFIRMED_FOR` in silence, and `release`
  destroys local data on the strength of those records. The full walk still
  happens, once every `REFRESH_AFTER` per peer rather than every round.
* **It does not assume the peer can answer.** Below `PROTOCOL_WITH_CHUNK_SUMMARY`,
  or on any unexpected answer, the round lists everything exactly as before. An
  optimisation that can break a sync is not one.

**Within a named bucket, only what the peer has not confirmed lately is asked
(2026-10-04).** Listing a named bucket whole cost 2.1 MB per bucket at a
terabyte, so one saved photograph cost 2.1 MB a peer. A narrowed round now asks
only about chunks with no record for that peer younger than `REFRESH_AFTER`,
and reads only those buckets' ranges of the index; the full walk, due every
`REFRESH_AFTER`, still asks about everything and is what finds a chunk the peer
dropped silently. Arithmetic in `docs/DESIGN.md` §6.5.

**Hosts bound accounts (2026-10-04, HANDOVER §8 1c, first part).** Until
then a host bounded only itself, so a client that pledged nothing was served
until every host was full. Peer protocol 7: a device presents its account's
claim (`Request::Claim`), the host answers with its own, and `ClaimBook`
(`itsanas-node/src/owners.rs`) admits a store only within
`room_earned(pledged)` -- `room_earned(proved)` once this host's audit has
paused one of the account's devices -- with what goes beyond what proof earns
drawn from one share, 3/10 of the host's pledge, for all accounts. The pull
path (`host_for_bounded`) is held to it too. Proof is the account's devices'
holder records in this node's ledger (`holder_counts`) times the mean size of
this node's chunks: an estimate, never the peer's word. **Tested since
2026-10-05 (§8 1c (i)):** a device that refused this host's own chunks for a
full pledge within `FULL_RETRY` counts for `min(pledged, proved)`, not its
claim; the push path, which offers every dialled device what it lacks, is the
test. **Open:** a device this host never dials (behind a router) is never
tested, its credit stays a promise inside the 3/10 share -- and the share is
first come, first served, so one untested account (or several devices of one,
none dialled) can take all of it, after which a newcomer stores on that host
only what it has proved there (AI review on #222); an account can keep its paused device away from
a host; the book is in memory, by decision (HANDOVER §8 1c (iii)), so a
host restart forgets every claim until devices present them again (they do,
every round); `admits` reads the
reliability of each of an account's devices per offer, at most five.

**Hosts read the coordinator's withdrawals (2026-10-05, HANDOVER §8 1c
(ii)).** Every node holds its account key, so a withdrawn device signed itself
a fresh live claim and stored. Now a host stores for another account's device
only once its coordinator has answered `Request::Standing` (coordinator
request 15, response 12: the presented claim in, the coordinator's own claim
for that device out) with a live claim, within `STANDING_FOR` (2 h; asked
again after 1 h). Asked when a device first presents (at most 30 a minute,
`ASKS_PER_MINUTE`, 4 at once, `ASKING_AT_ONCE`), and each daemon round for up
to 64 devices due (`coordinator::standing`; 768 an hour at the default
five-minute round), ageing confirmations first, then newcomers by arrival,
then devices the coordinator disowned, after an hour (`ASK_AGAIN_AFTER`).
Answers are taken only from a **pinned** coordinator (`coordinator_device`):
unpinned, the withdrawn device on the path could echo its own claim as the
answer. A `Refused` reply is no answer. **No answer, no storing** (Nicolas,
2026-10-05): a coordinator unpinned, unconfigured, or down for longer than
`STANDING_FOR`, and a host stores for its own account only. A withdrawal it
has heard is final in its book. The redteam agent on the first version found
the id-ordered round (junk devices took every question), the 8-a-round cap
(a host with ~100 foreign devices let them lapse), the unpinned answer and
the `Refused` reading; all four fixed, each with a test. **Open:** a device
confirmed live keeps storing until the next question -- up to an hour after
its withdrawal, two if the coordinator stops answering; `Instant` does not
count a suspended machine's sleep on Linux, so a host that slept keeps its
confirmations for the time it slept; this host's own account is exempt, so
its own withdrawn devices still replicate to it; the book is in memory, by decision
(HANDOVER §8 1c (iii)), so a restart asks again, about five minutes for 200
devices of other accounts; a flood of new junk devices is asked
about once each and delays a real newcomer behind them (bounded by
`MAX_CLAIMS`, about an hour at 64 a round); a coordinator can withhold the
answer to cut an account off on every host it serves, the denial of service
it could always do; an inline ask holds a connection's thread for a
coordinator round trip, up to its I/O timeout.

**The walk itself no longer lists an idle account (2026-10-04, HANDOVER §8
4c).** It listed 537 MB per peer every three and a half days at a terabyte,
about 150 MB a day. A due walk now lists only the buckets where the peer's
summary differs and re-stamps the agreeing ones locally, after recomputing each
bucket's digest from the rows it re-stamps; every daemon round checks a slice
of the vault's index and of its own chunks against the disk, so a summary stops
counting a blob that is gone. Tested by
`red_team_an_idle_due_walk_lists_nothing_and_keeps_the_records_fresh` and
`red_team_a_host_that_lost_a_blob_behind_its_index_is_caught_by_the_next_due_walk`.
**Not measured at size.** The price, decided: a replayed summary is believed
past `REFRESH_AFTER`, with the audit the only check left. **Ceilings named, not
fixed:** a host on an older version, or running `itsanas serve` alone, does
not check its disk and is believed the same way; a due walk holds one bucket
of ids in memory at a time -- 2 MB at a terabyte, about 20 MB at ten, past the
17 MiB peak measured on a Pi; and the disk check costs about 16 000 file
lookups a round at a terabyte on an SD card, never timed.

**A peer with a smaller budget was re-offered what it refused, bytes and all,
every round -- fixed 2026-10-04 (HANDOVER §8 4b).** A round now stops at the
first pledge refusal, and for an hour (`FULL_RETRY`) asks that peer only about
what it is recorded as holding; then one ordinary round probes. What it was: A host that refuses
a chunk (`Offer::Refused`) leaves no record for it, so the next round finds it
stale, asks about it, and sends it again; `ask` in
`itsanas-net/src/session/sweep.rs` does not stop at the first refusal and nothing
remembers one. Against a phone holding a slice of a large account that is the
whole unheld remainder uploaded and refused every five minutes -- far above
anything the listing costs. Now tested by
`red_team_a_full_peer_is_not_sent_what_it_refused_round_after_round`.

**What a round still costs locally, stated because "one hash on the wire" hides
it.** A quiet round performs two O(account) scans of the local index — one to
compute the summary, one for `refresh_released` to page the ledger for this peer
— and neither touches the network. At the sizes measured that is nothing; at a
terabyte it is sixteen million rows read twice, every five minutes, on a machine
with an SD card. ✅ **The first is built (2026-11-25):** the index keeps the last
summary against a count bumped after every write to `CHUNK_REFS`, so a quiet
round reads it from memory
(`red_team_the_summary_is_read_once_while_quiet_and_again_after_every_write`).
✅ **The second is built for a machine that released nothing (2026-12-23):** once a
walk found every recorded chunk on this disk, it is not made again until one may
have left it (`red_team_a_chunk_that_leaves_this_disk_is_asked_about_again`).
Giving a machine that did release some the ledger walk's schedule is not: it is
what notices, on the next round, that a host threw away a chunk this machine
released (`a_release_rests_on_two_real_peers_and_notices_when_one_stops_holding`),
and on the walk's schedule that would take up to `REFRESH_AFTER`, three and a
half days. A cost at a terabyte against a detection delay at any size:
Nicolas's call.

**Two things a hostile peer can still do.** It can replay an old summary and be
believed for up to `REFRESH_AFTER`, which makes the storage challenge the only
thing checking it — sixteen chunks per round, and that was already the case for
the self-reported have/missing answer it replaces. And a peer that simply never
agrees forces a listing every round; the round now refuses a summary of the
wrong length outright, so eight bytes of nonsense cannot buy it, but a peer
willing to answer plausibly and wrongly can. Neither is counted or remembered.
`chunks_asked_about` exists and no decision reads it.

### The audit is a deterrent, not a detector, above a few gigabytes

Sixteen challenges per peer per round is 4,608 chunks a day: 3.5 days to cover a
1 GB account, 36 days for 10 GB, ten years for 1 TB. It is why holder freshness
asks whether the *machine* has been heard from rather than whether that chunk
was re-challenged — a per-chunk rule reports "no copies" on a perfectly healthy
account above about 4 GB, purely because the audit could not have got round to
it. See `docs/DESIGN.md` §6.5.

Raising the rate does not fix it; the ratio does not change. What would fix it
is making a *disagreement* cheap to detect in bulk rather than one chunk at a
time — a Merkle summary over what each side believes the other holds. Not
started, and not needed below tens of gigabytes.

### A verifier has to hold the bytes it challenges — no longer a future ceiling

**This was filed as a consequence of the sharded future, with a note saying it
would not bite below tens of gigabytes. That was true when it was written and
was false six commits later:** `keep` made "this node does not hold what it
released" ordinary, today, on a Raspberry Pi, at 300 KiB. A documented ceiling
that has become an active defect is worse than an undocumented one, because it
looks watched.

`session::audit` re-derives the expected ciphertext from this device's own copy,
so a device that has released content reports those challenges as `unverifiable`
rather than failing the peer. Correct, and it means:

* a phone holding a slice of its account can only audit that slice, and
* the sharded future in `docs/DESIGN.md` §5 — where by design nobody holds a
  whole copy of anybody else's account — has no verification story yet.

**Half of the damage is repaired, and it is worth being precise about which
half.** A round now asks each peer about the chunks the ledger says that peer
holds and this device does not, so a holder that threw released content away is
still heard saying "missing" — the *no* is back, including in the three-machine
case where A tells B and C never hears. What is still missing is the *yes*: a
released chunk's holders can be contradicted but not challenged, so a peer that
claims to still have it cannot be made to prove it.

Two options for the remaining half, neither built. **Precomputed challenges**: while the owner still
holds a chunk, compute *n* (nonce, answer) pairs and keep the answers; 8-byte
answers and four per chunk is 32 bytes per 64 KiB, or half a gigabyte per
terabyte, and they run out. **Cross-checking**: send the same fresh nonce to two
independent holders and compare their answers, which needs no local copy at all
and detects silent loss — the dominant failure — while not detecting two holders
who collude. The second is cheap and partial, the first is expensive and sound.

---

## Not started

### The `dataSync` budget and Doze, measured rather than remembered

`docs/PORTING.md` says Android 14 caps foreground data-sync at about six hours a
day. Read on a Galaxy S25, Android 17, 2026-11-12: `data_sync_fgs_timeout_duration`
is unset there, so the platform's default applies (six hours; since 0.1.29 the
app has no such service). What actually rations the background is the standby bucket: the
app was ACTIVE (10) when opened at noon and RARE (40) a few hours later, not on the
Doze allow-list, its WorkManager job pending; in RARE the fifteen-minute worker runs
a few times a day. Settings now offers, on a phone, to work without the system's
battery limits (`Battery.kt`, the system's own dialog); an exempt app leaves those
buckets. The idle cost of a phone over a day is still not measured.

### M8 — Three-device bring-up

Windows laptop (local SSD), Raspberry Pi 4B+ (1 TB RAID1 via Freebox Delta), and
a VMware Workstation VM on dedicated external SSDs. Real NAT, real power cycles,
real network.

---

## Deferred beyond v1

| Item | Why it is deferred |
| --- | --- |
| Reed–Solomon erasure coding | Needs ≥6 independent nodes to beat replication; the interface is already shaped for it |
| Virtual drive mount, writing into it | **Reading and writing work on Windows** — `itsanas-drive` shows the whole account in Explorer and downloads a file when it is opened; since 2026-11-03 a file saved, renamed or deleted there is, on every machine (`writes.rs`), run by hand against real ProjFS on a throwaway account: new file, edit, rename never opened, deletion, a save the way Office does it, a move between folders. Not run in CI, and no real Explorer or Office session has driven it. Windows refuses to rename a projected folder (error 50). A file deleted there follows this machine's rules, like every delete made on a machine (`itsanas_store::trash::delete`, HANDOVER §8 13), whether or not it is on this machine; no test has driven that through real ProjFS. Since 2026-12-24 the drive follows what the other machines change and keeps an edit made over a version it had not seen beside the other (`folder.rs`, `served.rs`, tests `red_team_a_stale_file_saved_leaves_the_other_machines_edit_beside_it` and three more). FUSE on Linux is untouched and low value: the Pi and the VM are servers nobody browses |
| Tray / desktop GUI | 🟨 Three trays, one menu: Windows `scripts/itsanas-tray.ps1`, macOS `scripts/itsanas-menubar.js` (JXA menu-bar item), Linux `scripts/itsanas-tray.py` (AppIndicator) -- open the folder, pause 1 h / 8 h / until resumed, sync now, sync every, Settings..., Sign out..., Remove this machine... (stops the service, then `itsanas leave` in a visible window), log, restart. `check-installers.sh` parse-checks all three and holds their printed menus equal; the timed pause is proven by `red_team_a_timed_pause_ends_by_itself_without_resume`. Autostart per node on all three (2026-10-06). None of the three icons has been seen on screen; the macOS and Linux ones have never run on a real desktop. Disconnect is Sign out; decommission is Remove this machine (HANDOVER §8 0w (7)), never run from a real tray. |
| Setup wizard | 🟨 Built 2026-10-06 (HANDOVER §8 0w (2), (4)): `itsanas setup` walks the steps in a local web page (127.0.0.1, random port, one-time token) or `--text` in the terminal, or unattended with `--answers`; the 24 words and the passphrase go through a native window, never the page. Proven by tests: a second run never remakes the account (`red_team_setup_run_again_never_remakes_the_account_or_touches_the_keystore`), no response ever carries a recovery word (`red_team_no_response_ever_carries_a_recovery_word_or_the_passphrase`), a rebinding Host is refused (`red_team_a_rebinding_host_with_the_right_token_is_refused`). Never run: the real native windows, a real service install, the browser launch, macOS and Linux. |
| Signed releases | 🟨 Built 2026-10-06 (HANDOVER §8 0t parts 1-3): `crates/itsanas-release` signs a manifest Ed25519 (refusals proven by `tests/release.rs`), `release.yml` builds 5 targets into a draft, `scripts/sign-release.*` signs and publishes, `install/get.ps1` / `get.sh` install without a compiler. The release key is pinned since 2026-10-07 (`RELEASE_KEY`, held by `the_release_key_is_pinned_until_nicolas_changes_it_on_purpose`). Not yet: `release.yml` has never run, no signed release exists, and the self-update that checks it on every node (`itsanas update`, HANDOVER §8 0w (6), proven against a fake release by `update::tests`) has never fetched a real one. |
| Fully decentralised discovery (DHT) | The coordinator is control-plane only and swappable; building both at once doubles the surface |
| Traffic padding and cover traffic | Would hide object sizes and access timing, currently accepted as visible |
