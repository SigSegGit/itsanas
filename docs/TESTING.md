# Test Catalogue

**Last updated: 2026-12-30 — 3119 test functions across 59 binaries, 29 of them
`#[ignore]`d, plus 2 doctests. 1712 are red-team tests.**

**2835 of the 3119 tests have an entry of their own on this page** — an *entry*,
meaning a row in one of the tables below whose last cell says something, not a
name dropped into a sentence. Forty-seven of
the rest are the `itsanas-coord` section that says outright it catalogues by
property rather than test by test; the remaining sixty-odd are ordinary
omission, concentrated in `itsanas-store`'s unit tests and `itsanas-folder`.
CONTRIBUTING.md says every test gets an entry saying what it proves, so that is
a debt rather than a policy, and it is written here because a page that lists
some tests reads exactly like a page that lists all of them. Nothing had ever
counted: the section headings added up to 627 while the file named 522.

Every number on this page is checked against the source by
`scripts/check-counts.py` on each push, including each row of the table below
and each section heading — the headings naming one crate have to add up to that
crate's real test count, which five of them did not.
That check exists because these numbers were wrong: this header said 637 and
twenty-nine, the README said 637 and 29, `ROADMAP.md` said 589 and sixteen, and
the table below said `itsanas-folder` had 31 unit tests when it had 32 — which
is where the missing one in the totals had gone. The sentence that used to
stand here claimed three of the counts were already checked mechanically, and
named three checks that verify names, messages and wiring, and no count at all.

Those three exist too, and each because the thing it checks had already gone
wrong: `check-catalogue.sh` (every test named here exists), `check-messages.py`
(no message or command has had a line continuation collapsed into it), and
`check-wired.py` (every public method has a call site somewhere in the
workspace).

## What is verified by hand, and why

`scripts/acceptance.ps1`, test H on Windows, is verified by running it, not by
a test: it reads a live daemon's CPU time, memory and I/O, the system power
log and `powercfg`, none of which a CI runner has in a meaningful state.
`check-installers.sh` parses it. It was run against the laptop's daemon before
it was committed: a real sample, `H report` refusing a window shorter than a
day with the numbers, and `H sleep` refusing a verdict without elevation.
That run found two faults: one sample read back as no count at all (Windows
PowerShell returns a single object, not a list, for a one-row file), and the
numbers written with decimal commas on a French system.

One command sends requests to a coordinator with no automated test of the
sending:

- `itsanas peer find <username>` — `Lookup` then `Peers`

`itsanas device list`, `itsanas device forget`, `itsanas login --from` keeping
its coordinator and `itsanas passphrase` were in the same position until
2026-09-15. They are now driven through the real binaries by
`scripts/acceptance-local.sh` (the `acceptance-local` CI job), which enrols a
restored machine, finds it in the list, withdraws it by its short id, checks it
leaves the list and cannot enrol again, and changes a passphrase and opens the
node with the new one and not the old.

The **protocol** behaviour both rely on is covered.
`a_member_registers_enrols_a_device_and_is_then_findable_by_name` in
`itsanas-coord/tests/coordinator/members.rs` runs the exact Lookup-then-Peers sequence
from a machine that knows only the name, and
`a_revoked_device_leaves_the_live_set` covers the directory honouring a
revocation. What is untested is the glue: turning a `Response::Missing` into a
sentence, refusing your own account, and not adding an address twice.

The dangerous halves *are* tested. `resolve_device` refuses a prefix that names
no device, because a revocation filed against an identifier nobody holds would
be silent, permanent and impossible to notice.

Testing the rest would mean a coordinator harness inside the CLI crate for
about ten lines of glue. That is written here rather than papered over with a
test that cannot fail: both commands were run against the real coordinator on
the Raspberry Pi, and both were checked by taking the thing away first — the
configured address for `partner` was removed and recovered from the username
alone, and the dead device was counted in the daemon log eleven times before and
zero times after.

## Every test has one minute
## Every test has one minute

Tests are run with **`cargo nextest`**, not `cargo test`, and the reason is a
timeout. `cargo test` has none: a test that blocks — on a socket that never
answers, a lock nobody releases, a loop whose exit condition is wrong — blocks
the run, and the only thing that ends it is a person noticing. One job in this
project ran for five hours before it was stopped by hand.

nextest gives each test its own process, so it can time it and kill it. The
budget is in [`.config/nextest.toml`](../.config/nextest.toml): warnings at
twenty and forty seconds, **termination at sixty**, which turns a hang into a
failed test with a name.

```sh
cargo nextest run --workspace --all-features    # the suite, with the budget
cargo test --doc --workspace --all-features     # the doctests nextest does not run
cargo nextest run --profile measure ...         # report everything over a second
```

Measured on 2026-09-01, Windows x86-64:

| | slowest single test | total |
| --- | --- | --- |
| the suite, debug | 11.1 s (`a_long_run_of_alternating_partitions_still_converges`) | 26.6 s |
| the three `#[ignore]`d, release | 16.4 s (`a_store_killed_mid_write_never_lists_a_file_it_cannot_read`) | 16.4 s |

So the limit sits at about five times the slowest thing in the suite. That is
deliberate. A timeout that fires on a loaded runner teaches people to press
re-run rather than to look, and a limit nobody trusts protects nothing.

**There are no exceptions, and there was nearly one.** The crash test takes
**66 seconds in a debug build** — it kills a store mid-write a dozen times, and
each of those dozen processes pays a full 64 MiB Argon2id derivation, which is
slow on purpose. Writing it a timeout override was the obvious move and the
wrong one: the same test takes 5.9 seconds in release, so the cost was an
artefact of the build profile rather than of anything it asserts.

That was half right, and CI said so. In release the test's *own* guard fired:
it times one complete write and refuses to continue if that write is too fast
to interrupt, because otherwise every kill lands after the write has finished
and the test proves nothing. On a release build on a CI runner a whole write
finished in under 200 ms. The payload size was a constant picked against a
debug build, so the test now **calibrates it**: it doubles the payload until a
whole write crosses 400 ms, and asserts that it got there. That makes the test
independent of the optimisation level and of how fast the machine is, which is
what it should have been. It costs 16.4 s in release.

The `slow-tests` job therefore runs the `#[ignore]`d tests **in release**, and the
exception disappears instead of being documented. Before adding an override,
the question is whether the test is slow for a reason connected to what it
checks.

**One profile is exempt, and it is not about this code.** The ARM job
cross-builds for aarch64 and runs the suite under `qemu-user-static` on an x86
runner. At sixty seconds that job reported **eight tests timed out and 724
seconds for the suite** — while the same suite on a real Raspberry Pi 4, slower
silicon on an SSD, has nothing anywhere near a minute. The limit there was
measuring an instruction-set emulator, so the `ci-emulated` profile allows three
minutes -- and three minutes is also the ceiling no profile may pass, exempt or
not: `HARD_CEILING` in the gate below. It allowed five until 2026-09-24; by then
the whole emulated suite took 123 seconds, so no single test was near either
limit. The exemption and its reason live in `scripts/check-test-budget.py`
itself, which prints them on every run, so it cannot become the norm by sitting
somewhere nobody reads.

`scripts/check-test-budget.py` keeps this true. It checks that the profiles
still *terminate* rather than merely warn, that retries stay off, that any
override carries a comment justifying itself, and that every test invocation in
`.github/workflows` still goes through nextest — with `cargo test --doc` named
as the one exception, because nextest does not run doctests and moving to it
without that line would have stopped running two tests while the summary still
said everything passed. A timeout configured in a file nothing uses reads like a
guarantee and is not one.

| Binary | Tests |
| --- | --- |
| `itsanas-crypto` unit | 81 (1 `#[ignore]`d) |
| `itsanas-crypto` property (`tests/properties.rs`) | 15 |
| `itsanas-wire` unit | 20 |
| `itsanas-tls` unit | 31 |
| `itsanas-tls` handshake (`tests/handshake.rs`) | 5 |
| `itsanas-store` unit | 399 |
| `itsanas-store` keyed chunking (`tests/keyed_chunking.rs`) | 3 |
| `itsanas-store` integration (`tests/store/main.rs`) | 64 (1 `#[ignore]`d) |
| `itsanas-store` packs (`tests/packs.rs`) | 3 |
| `itsanas-sync` unit | 13 |
| `itsanas-sync` convergence (`tests/convergence/main.rs`) | 43 |
| `itsanas-sync` deletion rules (`tests/deletion.rs`) | 14 |
| `itsanas-sync` replay from nothing (`tests/replay.rs`) | 4 |
| `itsanas-net` unit | 104 |
| `itsanas-net` two-node (`tests/two_nodes/main.rs`) | 135 (1 `#[ignore]`d) |
| `itsanas-net` relay (`tests/relay.rs`) | 7 |
| `itsanas-net` eviction (`tests/eviction.rs`) | 6 |
| `itsanas-net` placement (`tests/placement/main.rs`) | 26 |
| `itsanas-placement` unit | 87 |
| `itsanas-ledger` unit | 5 |
| `itsanas-ledger` agreement (`tests/agreement.rs`) | 10 |
| `itsanas-ledger` book (`tests/book/main.rs`) | 63 |
| `itsanas-coord` unit | 240 (1 `#[ignore]`d) |
| `itsanas-coord` integration (`tests/coordinator/main.rs`) | 44 |
| `itsanas-coordinator` unit | 7 |
| `itsanas-coordinator` crash (`tests/crash.rs`) | 2 |
| `itsanas-discover` unit | 52 |
| `itsanas-policy` unit | 34 |
| `itsanas-folder` unit | 46 |
| `itsanas-folder` integration (`tests/folder.rs`) | 34 |
| `itsanas-folder` many changes at once (`tests/rush.rs`) | 15 |
| `itsanas-folder` names that differ by case (`tests/case.rs`) | 6 |
| `itsanas-folder` what cannot be read (`tests/unreadable.rs`) | 5 |
| `itsanas-folder` copies no log names (`tests/leftovers.rs`) | 1 |
| `itsanas-folder` private folders (`tests/private.rs`) | 2 |
| `itsanas-folder` storage-vanished (`tests/storage_vanished.rs`) | 7 |
| `itsanas-folder` reports (`tests/reports.rs`) | 7 |
| `itsanas-cli` unit | 909 (3 `#[ignore]`d) |
| `itsanas-android` unit | 38 |
| `itsanas-ios` unit | 30 |
| `itsanas-drive` unit | 41 |
| `itsanas-node` unit | 375 |
| `itsanas-node` away-from-home (`tests/away_from_home.rs`) | 6 |
| `itsanas-node` says-what-is-wrong (`tests/says_what_is_wrong.rs`) | 4 |
| `itsanas-node` five devices (`tests/five_devices.rs`) | 4 |
| `itsanas-node` withdrawals (`tests/withdrawals.rs`) | 4 |
| `itsanas-node` suspension (`tests/suspension.rs`) | 3 |
| `itsanas-node` several coordinators (`tests/many_coordinators.rs`) | 2 |
| `itsanas-node` account pledges (`tests/account_pledges.rs`) | 3 |
| `itsanas-node` recovery by name (`tests/recovery_by_name.rs`) | 1 |
| `itsanas-node` recovery with a mailed code (`tests/email_recovery.rs`) | 1 |
| `itsanas-cli` crash (`tests/crash.rs`) | 1 (1 `#[ignore]`d) |
| `itsanas-cli` steering (`tests/steering/main.rs`) | 17 (17 `#[ignore]`d) |
| `itsanas-cli` route (`tests/route.rs`) | 3 (3 `#[ignore]`d) |
| `itsanas-cli` idle (`tests/idle.rs`) | 1 |
| `itsanas-cli` restore memory (`tests/restore_memory.rs`) | 1 |
| `itsanas-cli` setup (`tests/setup.rs`) | 1 (1 `#[ignore]`d) |
| `itsanas-release` release (`tests/release.rs`) | 21 |
| `itsanas-testkit` unit | 13 |

These counts are mechanical — regenerate them with
`cargo test --workspace -- --list`. If this table disagrees with that command,
the table is the bug.

## Red-team tests by attack surface

Every `red_team_*` test belongs to one surface, by the file it lives in
(`scripts/redteam_surfaces.py`; HANDOVER §8 6b). `check-counts.py` fails when
a file with red-team tests is on no surface, or on two, or when a count below
is wrong. Run one surface, ignored tests included, with
`python3 scripts/redteam_surfaces.py run <surface>`. A file that mixes surfaces
counts for the one most of its tests attack: `itsanas-net/tests/two_nodes/`
is `peers-sync`, `itsanas-cli/src/lib.rs` is `local-control`.

| Surface | What it attacks | Red-team tests |
| --- | --- | --- |
| **`red_team_an_edit_the_fast_path_misses_is_not_written_over_nor_deleted`** | An edit of the same size within the same second is read before a change, a delete or the trash of another machine touches the file: it is kept. Sabotaged (`attack-folder.json`): red. |
| `wire` | peer and coordinator framing, versions, verb numbering | 16 |
| `tls` | handshakes, session limits | 9 |
| `identity` | keys, accounts, devices, claims, invitations, where the account's machines are | 123 |
| `coordinator` | directory, presences, accounting, the coordinator as an adversary | 164 |
| `host-storage` | what a host stores for whom: pledges, owner caps, eviction | 172 |
| `placement-audit` | where copies go, audits, reliability, release | 76 |
| `ledger` | what several coordinators agree on | 93 |
| `reach` | LAN discovery, UPnP and NAT-PMP, relays, address classes | 33 |
| `peers-sync` | two nodes over sockets, logs and convergence | 266 |
| `local-store` | the index, packs, folders, the virtual drive, crash | 157 |
| `local-control` | setup, secrets, the control socket, the daemon, updates | 603 |

Every automated test in ITSaNAS is listed here with the property it establishes.
The rule this project holds itself to: **if you cannot state in one sentence
what a test would catch, it should not exist.** A test that passes whether or
not the system works is worse than no test, because it buys false confidence.

Where a security claim is made anywhere in the documentation, there is a test
here that would fail if the claim were false.

## Red-team tests

A test whose name begins `red_team_` describes an **attack**. It passes when the
attack fails. Each one names the attacker, what it costs them, and what they get
if the test ever goes green for the wrong reason — because a security test whose
failure message is `assertion failed: !x` teaches nobody anything at three in the
morning.

They exist because an ordinary test found nothing here. The eviction protection
in `itsanas-discover` had a test that passed while the daemon above it was
handing protection to every stranger that dialled: the test **confirmed the
honest peer and nobody else**, encoding the assumption instead of checking it.
The attack was found by reading the code, not by running the suite. These tests
are the answer to that.

| Test | The attack it defeats |
| --- | --- |
| **`red_team_a_flood_of_authenticating_strangers_cannot_take_over_the_table`** | A device id is a free keypair. Mint 600, have every one claim the victim's owner tag so they sort to the front of the dial order, answer every dial correctly and store nothing. If merely authenticating earned protection, they would all become unevictable, fill the table, and the real Raspberry Pi would be refused entry forever while every node reported discovery as working. One laptop on the same wifi could silently stop a household syncing. |
| **`red_team_dialling_strangers_is_rationed_so_a_flood_cannot_eat_the_interval`** | Three hundred minted identities announce themselves. Without a cap the daemon opens three hundred connections per round and spends the whole sync interval shaking hands with machines that store nothing. |
| **`red_team_a_peer_that_only_answered_the_phone_has_earned_nothing`** | The rule underneath both of the above: completing a mutually authenticated handshake proves possession of a keypair generated a second earlier. It identifies a peer; it vouches for nothing. |
| **`red_team_a_failed_round_earns_nothing`** | Offering data a peer never took is not the peer storing it. |
| **`red_team_a_host_that_refuses_everything_is_not_reported_as_nothing_to_send`** | A host takes the connection, answers every question and refuses every byte — pledge 0, a full disk, or a leech. The owner's round printed `sent 0 B, 0 segments`, the line an idle round prints, so the owner believed nothing was pending. The report now counts refusals and keeps the first reason. |
| **`red_team_a_host_that_keeps_discarding_stops_getting_free_uploads`** | The follow-up attack: keep doing it, and let the owner's own repair drain their uplink forever. |
| **`red_team_a_host_that_keeps_discarding_stops_costing_bandwidth`** | The rule underneath it. |
| **`red_team_a_host_that_threw_the_data_away_stops_counting_as_a_holder`** | Accept everything, delete it, keep claiming the space. Free, undetectable without audits, and fatal to the replication guarantee. |
| **`red_team_the_user_id_never_appears_on_the_wire`** | Sit on a café or hotel network and listen. A user id is a public key; broadcasting it every thirty seconds would tell the room whose machine this is. Neither it, nor the household key, nor the version 1 tag of it is in a version 2 packet. |
| **`red_team_two_beacons_of_one_account_carry_unlinkable_tags`** | Listen and group. Version 1 sent one tag per account for ever, so anyone could tell which machines belong together. Two beacons of one machine, and of two machines of one account, now carry unrelated tag fields (neither half repeats) and the household still recognises each. Sabotaged with a fixed nonce: red. |
| **`red_team_a_stranger_holding_the_user_id_cannot_recognise_the_tag`** | A user id is public. Version 1's tag was a hash of it, so knowing who you are was enough to pick out your machines. Recognising a version 2 tag needs the account's master secret: another account's key does not, an unkeyed hash does not match, a hash keyed on the user id does not match. Sabotaged with an unkeyed hash and with the user id as the key: red. |
| **`red_team_a_tag_lifted_onto_another_device_is_not_recognised`** | Copy a household member's tag into a beacon signed by your own minted device and sort to the front of their dial order. The device is inside the keyed hash, so the copy fails. Sabotaged by dropping the device from the hash: red. A whole beacon replayed from another address still reads as "mine"; that costs one dial, which TLS device pinning refuses. |
| **`red_team_a_version_1_beacon_is_still_heard_and_never_counted_as_mine`** | Two failures at once. Refuse version 1 and an upgrade makes the household blind to its not-yet-upgraded machines on the LAN; count its unkeyed tag as ours and the old format is a downgrade path back to the forgeable tag. Sabotaged with a version check accepting only 2, and with a legacy tag read as ours: red. |
| **`red_team_an_upgraded_listener_still_learns_a_not_yet_upgraded_sender`** | The mixed fleet over a real socket: a version 1 Pi's beacon reaches an upgraded laptop, which records its device and port and dials it among the strangers. Sabotaged with a version check accepting only 2: red. |
| **`red_team_a_copied_tag_does_not_sort_a_stranger_among_my_machines`** | The copied-tag attack at the layer the daemon dials from: the table checks each tag against the device it stored. Sabotaged by checking against any stored device: red, while every beacon-level test stayed green. Found by `itsanas-redteam`. |
| **`red_team_a_replayed_version_1_beacon_does_not_demote_an_upgraded_machine`** | Nothing in a beacon is fresh, so an old version 1 beacon of an upgraded laptop, replayed, replaced its version 2 tag and dropped it among the strangers, its silence no longer reported. A device heard on version 2 keeps its tag. Sabotaged by removing that rule: red. Found by `itsanas-redteam`. |
| **`red_team_grinding_one_account_is_cut_off_after_a_few_attempts`** | The escrow blob is fetchable by anyone with a username, because a machine recovering from nothing has nothing to prove with. Grinding it is the attack, and the rate limit is the only defence — the single job a central component does better than a distributed one. |
| **`red_team_flooding_invented_names_cannot_reset_a_real_account_counter`** | The limiter is a table a stranger writes into. Evicting to make room would let an attacker clear their own counter. |
| **`red_team_reconnecting_does_not_reset_the_escrow_attempt_budget`** | A per-connection budget is no budget: reconnecting costs a handshake and buys a fresh one. |
| **`red_team_an_unenrolled_device_cannot_overwrite_someone_elses_escrow`** | Substituting a container whose passphrase you chose. |
| **`red_team_a_machine_holding_the_master_key_cannot_bring_a_withdrawn_device_back`** | Steal a laptop whose daemon reads its passphrase from a file. The owner withdraws it; the thief runs `itsanas register`, which signs a newer claim with the master secret every keystore holds. By timestamp that claim won and the device was enrolled again. |
| **`red_team_a_withdrawal_signed_on_a_slow_clock_still_withdraws`** | The same ordering the other way: an enrolment dated by a laptop forty minutes fast outranked a withdrawal issued later from a Pi with the right time, and `device forget` printed "withdrew" over a device still enrolled. |
| **`red_team_a_stranger_cannot_list_another_member_s_devices`** | A user id is public. The device list tells how much each machine pledges and how long each has been silent — which household's NAS has been off for a month — so only a live device of that account may ask. |
| **`red_team_coordinator_messages_keep_their_wire_numbers`** | Insert a message mid-enum and every deployed client or coordinator reads the ones after it as other messages. The peer protocol lost a week to exactly that; this protocol had no pin until it grew its first new message. |
| **`red_team_a_device_cannot_publish_an_address_for_a_device_it_does_not_own`** | Black-holing a member's machines through the address book. |
| **`red_team_a_name_cannot_be_taken_over_by_a_different_key`** | Sending everyone who looks a member up to an impostor. |
| **`red_team_an_oversized_username_is_refused_before_the_directory_sees_it`** | A megabyte where a name is expected. |

## How to run

```bash
cargo test --workspace                    # the fast suite (~9s)
cargo test --workspace -- --ignored       # expensive tests, real cost parameters
cargo clippy --workspace --all-targets -- -D warnings
cargo deny --all-features check           # advisories and licences
```

## What CI runs, and why each job exists

Defined in [`.github/workflows/ci.yml`](../.github/workflows/ci.yml).

| Job | What it runs | Why it is there |
| --- | --- | --- |
| **changes** | `scripts/ci_scope.py plan`: the files a pull request changed, mapped to crates, plus every crate depending on them | Since 2026-10-06 a pull request tests what it touches (ROADMAP "Selective CI"). Every job below except lint and supply-chain takes its crates, or its skip, from this one. Push to `main`, the nightly run, a `milestone` label and a change to Cargo.lock, a manifest, the toolchain, `.config/` or a workflow run everything. |
| **lint** | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo doc` with `RUSTDOCFLAGS=-D warnings`, and the five checking scripts below | Style drift and lint debt compound, and clippy catches real bugs in crypto code — sign confusion, lossy casts, misused ranges. Broken intra-doc links are the quietest kind of rot: the documentation keeps claiming a relationship the code no longer has and nothing fails until a reader clicks it. |
| **test** | `cargo nextest run` and the doctests, on the affected crates (the workspace on a full run), on Ubuntu and Windows, and on macOS for `main`, the nightly run, the `milestone` label and a change to Mac code; gated per step, never skipped as a job, because a skipped matrix job reports under an unexpanded name | ITSaNAS must run on a Windows laptop and a Linux Pi at once. Path handling, endianness assumptions and filesystem semantics differ; a Linux-only suite would not notice. macOS also catches things the other two share — a watcher test that assumed a folder is quiet the instant it is created passes on both and is a race there. |
| **slow-tests** | `cargo test -- --ignored --test-threads 1` | The year of `daemon/ageing` is left out: it takes forty minutes. Three others are marked `#[ignore]`: the real 64 MiB Argon2id cost, a 64 MiB streaming round trip that takes ~45s in a debug build, and the crash-consistency test that spawns a dozen processes each paying a full derivation. Too slow for every push, far too important to never run. |
| **cross-build** | `cargo build --release` for `aarch64-unknown-linux-gnu`, then `cargo test --workspace` for that target under `qemu-user-static`, then `scripts/smoke.sh` | The Raspberry Pi 4B+ and the Freebox VM are first-class targets, and a cross-*build* only says the types line up. aarch64 is where blake3 switches to its NEON backend, which links cleanly and hashes wrong. Emulation runs the instruction set on the host's kernel, so it does not reproduce aarch64's weaker memory ordering and asks an emulated CPU which features it has. The smoke script is the same one an installer runs at the end of a real install, so what CI checks is what a person sees on their own machine. |
| **android-core** | `cargo check --target aarch64-linux-android` for the data-path crates | The app is built from these crates, so this job is what stops a change breaking the phone build a week before anybody opens Gradle. `ring` is excluded because it assembles its own primitives, which is a build-tool question rather than a code one. The job needed an NDK it did not have for two weeks, because its own comment claimed the crates were pure Rust and blake3 compiles C. |
| **android-app** | `android.yml`, called from `ci.yml`: the APK, the lint a release runs, and the end-to-end protocol on an emulator | A pull request that affects the phone app does not merge without this verdict: beside `ci.yml` it merged while the emulator was still running (#378) |
| **minimum-rust-version** | `cargo check` on the pinned MSRV | Prevents accidentally requiring a newer toolchain than the documented minimum, which would break users on distro Rust. |
| **supply-chain** | `cargo deny check` | Fails on any unpatched advisory, any yanked crate, and any licence not compatible with AGPL-3.0. For a system whose entire value is "your host cannot read your data", a vulnerable crypto dependency is a release blocker. |
| **coverage** | `cargo llvm-cov`, on full runs only | Not a target to game — used to spot whole modules or error paths with no test at all. |
| **acceptance-local** | `scripts/acceptance-local.sh`: B, D, E, F and G of `docs/MVP.md` (C, H, I and J by their negative controls only) between three nodes of one account and a throwaway coordinator, then every phase of `scripts/acceptance.sh` pointed at a situation it must refuse | The MVP verdict is taken with that kit on four real machines, in a morning that is expensive to waste, so a check that cannot pass — or cannot fail — has to show up on a push instead. Its first runs found two checks that printed FAIL and exited 0, and F "passing" on a file that had never arrived. It is still one machine with no power cycle: laboratory evidence, not a fleet result. |
| **no-warnings** | `ci_scope.py verify` -- every job passed, or was skipped by the plan with a reason written down -- then reads the annotations of every check run in the run and fails on any at warning or failure level | On 2026-09-14 every run carried fourteen Node.js 20 deprecation warnings and passed, so nobody read them. A warning allowed to stay teaches people to skip warnings, and the next one is the one that matters. One allow-listed line: the retry `install-action` prints when a Windows runner's bash fails to start. |

The five checking scripts in **lint**, each of which exists because the thing it
checks had already gone wrong:

| Script | What it refuses |
| --- | --- |
| `check-catalogue.sh` | A test named in this file or in HANDOVER.md that does not exist in `crates/`. Three deleted `transport` tests survived here as evidence, one of them in bold as the security property that mattered. |
| `prune-caches.py --self-test` | The cache pruner `prune-caches.yml` runs after each CI on `main` deletes only a `main` cache that a newer cache of the same Rust family or Gradle home replaced; Gradle's extracted entries, the fleet's home and other refs' caches stay (red when nothing is pruned). |
| `check-ci.py` | A gate in `scripts/` that no workflow runs, or names only in a comment. And a `Swatinem/rust-cache` step, in a workflow a pull request runs, that saves off `main`: each pull request's run saved about 2.3 GB, GitHub evicts past 10 GB, and on 2026-12-08 that took the fleet runner's sealed home (red against the workflows before `save-if`). |
| `check-ci-scope.py` | A scope decision that tests less than it must: a change to `itsanas-crypto` that does not reach every dependent (checked against a fixpoint over the real workspace), a docs- or scripts-only PR that runs a Rust test job, a Cargo.lock, manifest, toolchain, `.config/` or workflow change that is not a full run, an unclassified path that is not a full run, a verdict that accepts an unplanned skip. And `ci.yml` disobeying the plan: a gated job without its gate, the test matrix skipped by job (its required checks would never report), a job testing `--workspace` instead of the plan's crates, android-core checking other crates than the plan assumes. Sabotaged eight ways through `scripts/sabotage.py`, red each time; the Cargo.lock sabotage first went green through the unknown-path fallback, and the check now demands the named reason (HANDOVER §0, 2026-10-06). |
| `check-counts.py` | Any number about tests in README.md, ROADMAP.md or this file that the source does not support. All three disagreed with the tree and with each other. |
| `check-news.py` | A version with nothing to say to the people who use it: no text for the workspace version in `crates/itsanas-cli/src/news.txt`, a language missing or shorter than another, fewer than three lines or more than six, a line too long or with a word of the trade. `release.ps1` runs it before tagging and `release.yml` before building. |
| `check-messages.py` | A line continuation collapsed into a message or a command. `cargo fmt` eats them in string literals and the scripts that write large edits eat them everywhere else; the Android job ran with thirteen literal spaces in it from the day it was written. |
| `check-fleet.sh` | A fleet agent that runs what a leaked key asks: 21 requests (`;`, `$(...)`, backquotes, a pipe, `..`, an option, a file the kit did not write, the test account's own home, an unknown account, a shell, an empty or 300-character request) must be refused with exit 64 and leave the folder as it was, and past `MAX_FILES` a write is refused. And a fleet run that cannot fail: each scenario of `scripts/fleet/run.sh` run once where it passes and once where it must not (a machine whose daemon runs another build, a file that never arrives, a canary readable in another account's home, a daemon ten intervals late, one machine alone). Sabotaged three ways (any file name accepted, a wait that always passes, a stale snapshot ignored): red each time. And that `fleet.yml` runs on a schedule or by hand only, every job in the `fleet` environment, and that no other workflow reads a fleet secret (sabotaged: a `pull_request` trigger, another environment: red). Where pwsh is installed, also that `scripts/fleet/agent.ps1` refuses the same 18 requests and leaves the folder as it was, and that `acceptance.ps1` and `acceptance.sh` agree: each finds the other's write by its code, the Windows kit fails a code no file has, a canary planted on Windows has the digest `run.sh` works out. Both agents refuse a second request while one holds the lock (held shared, so an agent taking a shared lock itself shows; sabotaged: the refusal removed, a share mode other than none: red). And `scripts/fleet/setup.ps1` run on a profile laid out as the laptop's (a space in its path, a home emptied by `clean`, the passphrase file, another key and an older line of this one in the keys file), twice: `agent.json` names the two nodes and the test folder, the other key is untouched, the CI key is there once behind `restrict,command=`, and that line, run by `sh -c` as sshd runs it, reaches the installed agent, which refuses `sh` and writes through the kit it copied; an RSA key or a key with a quote in it, a profile whose path holds a `%` (which cmd.exe would expand in the forced command), and a profile without a test node, are refused with the keys file unchanged (sabotaged: the keystore test, the replace of an older line, the quotes round the path, the key pattern, the path guard, the test-node check: red each time). And a SKIP nobody planned turns FAIL on its seventh night in a row (six still SKIP, a PASS between restarts the count, a row in `scripts/fleet/planned-skips` stays SKIP eight nights and names its item), and every planned skip names an item still under "Waiting on Nicolas" in HANDOVER §0 (sabotaged four ways: the FAIL dropped, the count never cleared, the plan ignored, the item check skipped: red each time). docs/FLEET-CI.md. |
| `check-fleet-member.sh` (run by `check-fleet.sh`) | Fake-binary lifecycle tests verify that fresh startup withdraws only valid saved Fleet IDs before registration, preserves the state file when registration fails, withdraws only a newly registered ID on later initialization failure or TERM, never withdraws a restored device, and leaves unrelated account devices untouched. And that the daemon's lines the member prints to the run's log, which is public, carry no address: a fake daemon logs IPv4 and IPv6 peers, bracketed and bare, and `member.sh stop` must print `<addr>` and none of them (red before the filter in `member.sh`: the last lines printed a home's address on 2026-12-07). |
| `check-wired.py` | A `pub fn` with no call site. Four mechanisms were designed, implemented, tested, documented and wired to nothing. |
| `check-installers.sh` | A start of the NAS image that makes keys inside the container, sets a machine up again over what was changed since, mails a second code at once, takes a network that is down for a wrong passphrase, or gives a setting nothing reads (`check-installers/nas.sh`; `scripts/nas-image.sh` runs the real image). An installer that does not parse, uses bash syntax while claiming POSIX, is missing from `install/README.md`, demands a Rust version Cargo.toml does not, writes a systemd `ReadWritePaths` without the leading dash that lets a unit start before the path exists, cannot be re-run over the coordinator binary it installed (the copy step is cut out of `coordinator.sh` and run against a file that is already its destination, and against an older one it must still replace), or cannot undo itself — every entry point is *run* with `--clean` and has to reach the uninstaller's dry run. A grep for the flag would have passed on all three ways that delegation breaks: a missing sibling, a case arm that shifts and falls through, and a script that never had the arm at all. Two instances are provisioned with `provision.sh --instance` in a throwaway HOME (a stub `itsanas`, a `systemctl` that only logs), `b` is cleaned with `--purge-account`, and `a`'s home, passphrase file, enablement and the shared unit template must survive while nothing stops or disables `itsanas@a` (HANDOVER §8 0i; sabotaged by globbing `*.environment` and by disabling `itsanas@*`, red both times). The tray's logon shortcut (§8 0f): the shortcut's name and arguments are read out of `provision.ps1` as written and evaluated for two instances and the default node -- each must run the installed script through `conhost --headless` with its own `-Instance`, under a name of its own -- then `clean.ps1 -Instance zz-check-b -Yes` runs against a throwaway Startup folder holding all three and must remove b's alone (sabotaged by dropping `-Instance`, by globbing `ITSaNAS tray*.lnk` in the clean, and by one name for every node; red all three times). The PATH line (§8 3e): the `path-line` block must be identical in `linux.sh` and `macos.sh`, and is run in a throwaway HOME under zsh -- two installs leave one marked line in `~/.zprofile` without gluing it onto a last line that has no newline, `clean.sh --yes` removes that line and leaves the person's untouched, and a Debian `~/.profile` that already puts `$HOME/.local/bin` on the PATH gets no second entry (sabotaged by dropping the duplicate check, by a clean that keeps the line, by dropping the Debian check, and by editing one copy of the block; red all four times). Red-team pass on the release batch: `tray-autostart.sh` refuses an `ITSANAS_BIN` holding a newline or `%` and writes no `.desktop` entry (sabotaged by dropping the pattern: red); `get.ps1` puts the old `itsanas.exe` back when the new one cannot be renamed in (a mocked `Rename-Item` throws; sabotaged by dropping the restore: red), and on Windows adds to the user PATH in a throwaway HKCU key keeping `%USERPROFILE%` and REG_EXPAND_SZ (sabotaged by writing it expanded as REG_SZ: red); `sign-release.sh`, against a fake `gh` and the checkout's `itsanas-release`, reaches the signing question for an untouched draft and stops before it, with nothing uploaded or published, for a draft with a binary byte changed, a manifest version that is not the tag's, or a tag that is not on the commit checked out (sabotaged by skipping `check`: red). The signing question (hand test, 2026-10-22: twice an empty answer, a keypress made during `release.ps1`'s wait or after a previous run's `pause`, stopped the release): `sign-release.sh`'s `confirm()` runs with its terminal swapped for a file and must ask again on an empty line, saying "type y to sign and publish, n to stop", three times at most (empty, empty, y signs; three empty lines stop; n stops at once); `sign-release.ps1`'s `Confirm-Yes` must call `FlushInputBuffer()` before its first `Read-Host`, and where `pwsh` is (the CI runner) runs with `Read-Host` and `Write-Host` stood in for, to the same four cases. Sabotaged by hand (the sh empty-line arm removed; the PowerShell flush removed): red both times. And every `scripts/*.ps1` and `scripts/fleet/*.ps1` parses, and what the night run executes with `powershell.exe` 5.1 (`acceptance.ps1`, `scripts/fleet/*.ps1`) is ASCII or carries a BOM, since 5.1 reads a file without one as the ANSI code page (sabotaged: a non-ASCII comment in `agent.ps1`: red). The Mac's menu-bar item and application (hand report, 2026-12-07: a Mac showed no ITSaNAS anywhere): `tray-autostart.sh install` bootstraps the menu-bar item at once against a `launchctl` that logs, writes `ITSaNAS.app` and `ITSaNAS-b.app`, and opening `ITSaNAS-b.app` kickstarts its item and runs `itsanas --instance b settings`; red team: an `ITSANAS_BIN` holding a `'` (`macos.sh --prefix "Nico's apps"`) still gives a launcher that runs it; `clean.sh --instance b` removes `ITSaNAS-b.app` alone and `clean.sh --yes` the rest; red team: a `~/Applications/ITSaNAS.app` that is the person's survives install and clean. Sabotaged by hand (no bootstrap; no kickstart; every bundle taken for ours; a quote left unescaped; the clean removing a bundle with `rm -f`): red all five times. The three trays draw the same menu for `isolated` and `unwritable` too: `isolated 30 25200` is orange, says "not synced with any machine for 7 h" and what to check, and notifies once, not again while it lasts; `unwritable 30` is orange and points at `itsanas status` (sabotaged: the macOS tray without the case; the Linux one notifying at every poll: red both times). The space lines: what `itsanas space --brief` says (two lines, one, or none) is drawn as status entries right under the state, the same on the three trays (sabotaged: the Windows tray without the lines: red). The coordinator's nightly update (`nightly.sh`), by systemd and by docker, with stand-ins for cargo, docker and systemctl against a throwaway repository: a commit whose build failed one night is built the next though the checkout moved no more, then nothing is built until something new. Accents (`accents.sh`, `accents.ps1`, in Windows PowerShell 5.1 and PowerShell 7): `provision.ps1` writes a passphrase with accents so that both PowerShells and the program read it back, and one that does not read back never replaces the file that works; `clean.ps1 -PurgeFolder` plans the removal of a folder named with an accent and names one it leaves; the sentence `get.ps1` shows after an update keeps its accents in a window of code page 850, which it leaves as it was. Sabotaged (`scripts/sabotage/audit-3-ship.json`: seven defences): red each. |

The workflow also runs **daily on a schedule, in full**, so a newly published
advisory against a dependency -- or a new rustc, or a new runner image --
surfaces even when nobody has pushed for a month.

---

# `itsanas-crypto` — unit tests (81)

## `secret` — secret hygiene (4)

| Test | What it proves |
| --- | --- |
| `debug_never_reveals_bytes` | Formatting a secret prints `SecretBytes<32>(redacted)` and no key bytes. Daemon logs on an ITSaNAS node are readable by the machine's owner, who is explicitly not the person whose keys those are. |
| `equality_is_value_based` | Secret comparison is by value via constant-time `ct_eq`, so tests comparing keys are meaningful and comparison does not leak timing. |
| `random_secrets_differ` | Two freshly drawn secrets differ and neither is all-zero. Catches a miswired CSPRNG returning a constant — the failure mode that silently makes every key identical. |
| `from_slice_rejects_wrong_length` | 31- and 33-byte inputs are refused. Prevents a truncated key being silently zero-padded into a weak key. |

## `kdf` — key derivation (7)

| Test | What it proves |
| --- | --- |
| `context_strings_are_unique` | No two derivation contexts collide. A collision would mean two different purposes share a key — for example the signing key equalling the data key. |
| `context_strings_carry_a_version` | Every context contains a version marker, so a future v2 key schedule derives entirely different keys instead of silently reinterpreting v1 material. |
| `different_contexts_yield_different_keys` | All pairs of contexts produce distinct keys from identical input. The empirical counterpart to the uniqueness check above. |
| `derivation_is_deterministic` | Same input, same key, every time. This is what makes recovery from a phrase work at all. |
| `one_bit_of_master_change_changes_every_subkey` | Flipping one bit of the master secret changes every derived subkey. Catches a derivation that accidentally ignores part of its input. |
| `expansion_separates_by_label` / `expansion_separates_by_root_key` | Per-object key expansion is separated by both label and root key, so two objects never share a (key, nonce) pair. |

## `ids` — identifier encoding (4)

| Test | What it proves |
| --- | --- |
| `hex_round_trips` | An identifier survives rendering and re-parsing exactly. These strings appear in CLI output, config and the coordinator API. |
| `short_form_is_twelve_chars` | The abbreviated form used in logs is stable, so log output stays greppable across versions. |
| `parsing_rejects_bad_input` | Empty, non-hex, too-short and too-long inputs are all refused rather than being silently padded or truncated into a valid-looking identifier. |
| `hex_rendering_is_lowercase_and_zero_padded` | Encoding is canonical. Without this, `0x05` could render as `5` and produce a 63-character identifier that fails to round trip. |

## `identity` — identity and signatures (19)

| Test | What it proves |
| --- | --- |
| `recovery_phrase_round_trips` | A generated master secret produces a 24-word phrase that reconstructs it exactly. The single most important recovery path in the system. |
| `recovery_phrase_tolerates_untidy_input` | A phrase retyped in capitals, with line breaks and stray whitespace, still works. **This test found a real bug**: raw BIP-39 parsing rejected it, which would have locked out a user typing 24 words off paper correctly. |
| `a_corrupted_recovery_phrase_is_rejected_not_silently_accepted` | Transposed words, non-words and an empty string are refused rather than producing a valid-but-wrong identity. |
| **`red_team_a_wrong_word_is_named_by_the_number_on_the_sheet`** | `MasterSecret::phrase_problem`, what the phone's restore screen reads: an unknown word by its position counted from 1, as the sheet is numbered (`bip39` counts from 0), a wrong count, a checksum that fails, and nothing at all for the capitals `from_recovery_phrase` accepts. Sabotaged (`bip39`'s own index): red. |
| `short_phrases_are_rejected` | A valid *12-word* BIP-39 phrase is refused. 12 words carries 128 bits; ITSaNAS requires 256. Without this check a user could unknowingly halve their key strength. |
| `identity_is_a_pure_function_of_the_master_secret` | The same master secret always yields the same user id and public keys, on any machine. If this failed, recovery on a new device would produce a stranger. |
| `different_masters_give_different_identities` | Distinct masters give distinct identities — no accidental collapse to a shared identity. |
| `signatures_verify_and_reject_tampering` | Valid signatures verify; altered messages and flipped signature bits do not. |
| `a_signature_cannot_be_replayed_under_another_domain` | A signature over an oplog head is **not** accepted as a device certificate. Without domain separation, any signature could be replayed in any other context. |
| `domain_prefix_is_unambiguous` | `("ab", "c")` and `("a", "bc")` hash differently. Catches the classic concatenation ambiguity that makes domain separation decorative. |
| `one_users_signature_does_not_verify_under_another` | Alice's signature fails under Bob's key. Basic, and the thing that stops a host forging log entries. |
| `chunk_ids_deduplicate_within_a_user_but_not_across_users` | One user gets a stable address for identical content (deduplication works) while two users get unrelated addresses for the *same* content (a host cannot tell they hold the same file). |
| **`red_team_two_accounts_sealing_one_file_share_no_sealed_bytes`** | Two hosts of two accounts compare what they hold: the same 4 KiB file sealed by two accounts shares no 16-byte run of sealed bytes and no address, while one account's seal is byte-stable (the vacuity guard). Equal sealed bytes would let two hosts prove two people hold one file, and a host with a candidate copy confirm it. Sabotaged by a convergent seal (unblinded address, one root and one owner for all accounts): red. The chunk-size sequence still links them; that is ROADMAP's fingerprint, not this test. |
| `chunk_id_does_not_expose_the_plaintext_hash` | The chunk id is not the raw content hash. Otherwise a host holding a guess of the plaintext could confirm it by hashing — a confirmation-of-file attack. |
| `diffie_hellman_agrees_in_both_directions` | X25519 agreement is symmetric, the prerequisite for wrapping keys to another user. |
| `device_keys_are_independent_of_the_user_master` | Device keys are independently random and restorable from their seed, so revoking a stolen laptop never requires rotating the user's identity. |
| `secrets_are_redacted_in_debug_output` | `MasterSecret` and `UserKeys` never print key material even when logged wholesale. |

## `seal` — authenticated encryption (17)

The security core. Most of these assert that an **attack fails**.

| Test | What it proves |
| --- | --- |
| `deterministic_seal_round_trips` | Content-addressed sealing recovers the plaintext exactly, with the documented overhead. |
| `deterministic_seal_is_byte_stable` | Sealing identical content twice gives identical bytes. Deduplication depends on it, and so does remote audit — an owner re-derives what a host should hold rather than storing a second copy. |
| `random_seal_round_trips_and_is_never_byte_stable` | Randomised sealing round trips and never repeats a nonce. Nonce reuse under XChaCha20-Poly1305 is catastrophic. |
| **`another_user_cannot_open_your_chunk`** | Bob, holding Alice's sealed chunk, cannot decrypt it. **This is the load-bearing test of the entire project.** If it fails, ITSaNAS has no reason to exist. |
| `a_host_cannot_substitute_one_chunk_for_another` | A chunk sealed for address A does not open at address B, so a host cannot serve stale or swapped content undetected. |
| `purpose_confusion_is_rejected` | A chunk is not accepted where an oplog segment is expected. Type confusion across object kinds is a real source of protocol attacks. |
| `owner_confusion_is_rejected` | Ciphertext is bound to its owner, so objects cannot be attributed to the wrong user. |
| `every_single_bit_flip_is_detected` | **Exhaustive**: every bit of every byte of a sealed object is flipped in turn, and every one is rejected. Not sampled — all of them. A malicious host cannot corrupt a single bit silently. |
| `truncation_is_detected` | Cutting the ciphertext at any length fails to open, so a host cannot serve a partial chunk. |
| `an_unknown_format_version_is_refused_not_guessed_at` | An unknown version byte produces an explicit version error rather than a misparse. Forward compatibility that fails loudly. |
| `empty_and_undersized_inputs_do_not_panic` | Empty and short inputs at every length below the minimum return errors instead of panicking. A panic here is a remote denial of service, since these bytes come from an untrusted peer. |
| `empty_plaintext_is_a_valid_object` | A zero-byte file is a legitimate object, not an edge case that errors. |
| `associated_data_encoding_is_unambiguous` | Length-prefixing makes `("ab","c")` and `("a","bc")` distinct contexts, so binding cannot be bypassed by shifting a field boundary. |
| **`red_team_the_cipher_and_argon2_wipe_their_copies_of_a_key`** | `XChaCha20Poly1305` implements `ZeroizeOnDrop` and `argon2::Block` implements `Zeroize`, so the cipher and Argon2 wipe their own copies of a key; the test is a compile-time check that fails to build if either crate's `zeroize` feature is turned off. |

## `keystore` — passphrase-protected storage (14)

| Test | What it proves |
| --- | --- |
| `round_trips_a_master_secret` | The primary use: a master secret sealed under a passphrase comes back intact. |
| `survives_serialisation` | The on-disk encoding round trips and still opens. Catches a header layout bug that would brick every existing keystore. |
| **`red_team_a_keystore_sealed_by_an_older_build_still_opens`** | A keystore sealed by `argon2` 0.5.3, stored as bytes in the test, must open in every later build. Every local keystore and escrow container is one Argon2id derivation from its keys, and a test that seals and opens in the same build cannot see a dependency that derives differently -- both halves change together. Written before moving to `argon2` 0.6.0, which it then passed; sabotaged by switching Argon2 to version 0x10. |
| `a_wrong_passphrase_fails` | Wrong, empty, and trailing-whitespace passphrases all fail. |
| **`downgrading_the_kdf_cost_is_detected`** | An attacker rewriting `memory_kib` from 64 MiB down to 8 KiB in a stolen container cannot then open it. Without binding the KDF parameters into the associated data, a stolen escrow blob could be made trivially brute-forceable. |
| `an_escrow_blob_cannot_be_passed_off_as_a_local_keystore` | Container labels are bound, so a stolen escrow blob cannot be dropped in as a device keystore. |
| `one_users_escrow_blob_cannot_be_served_for_another` | A malicious coordinator cannot hand Bob's client Alice's blob and have it open, even if they share a passphrase. |
| `tampering_with_the_salt_is_detected` | Salt modification is caught. |
| `tampering_with_the_ciphertext_is_detected` | Ciphertext modification is caught. |
| `each_lock_uses_a_fresh_salt` | Two locks of the same payload under the same passphrase differ. Salt reuse would let an attacker attack many containers with one dictionary pass. |
| `malformed_input_is_rejected_without_panicking` | Every truncation length, and unknown version and KDF bytes, produce errors not panics. This parser reads data supplied by the coordinator. |
| `recommended_parameters_actually_work` *(`#[ignore]`)* | The real 64 MiB / 3-pass Argon2id parameters function end to end. Fast tests use deliberately weak parameters; this is the one that exercises what ships. Runs in CI's **slow-tests** job. |

## `wellknown` — published-identity ban list (3)

| Test | What it proves |
| --- | --- |
| **`the_ban_list_matches_the_actual_fixture_identities`** | The three banned user ids are exactly the fixture identities, derived independently in this test. If the test kit and the ban list drift apart, the ban list would silently protect nothing while appearing to work. |
| `ordinary_identities_are_not_banned` | Normal users are unaffected — the ban list is not accidentally matching everything. |
| `the_ban_list_has_no_duplicate_or_empty_entries` | No all-zero or duplicated entries, so the list covers as many identities as it appears to. |

---

## `folder` — what a private folder seals with ([PRIVATE-FOLDERS.md](PRIVATE-FOLDERS.md)) (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_private_folder_opens_with_its_own_password_alone`** | Another password, or the lock of another folder, opens nothing; what proves that a folder was opened is not in its lock. Sabotaged (`scripts/sabotage/private-1-crypto.json`): red. |
| **`red_team_a_private_name_is_bound_to_its_file_and_hides_its_length`** | A sealed name does not open for another file, and two names a few letters apart in length seal to the same size. Sabotaged (`scripts/sabotage/private-1-crypto.json`): red. |
| `a_private_content_comes_out_whole_whatever_its_size` | Empty, one byte, a full record and one byte around it: the content comes out as it went in, and its size is told from the sealed one. Sabotaged (`scripts/sabotage/private-1-crypto.json`): red. |
| **`red_team_records_moved_cut_or_taken_from_another_file_do_not_open`** | A record out of its place, a content cut at a record, and a record of another file are all refused. Sabotaged (`scripts/sabotage/private-1-crypto.json`): red. |

# `itsanas-crypto` — property tests (15)

Unit tests pin down specific known-dangerous cases; property tests check the
same guarantees hold across randomly generated inputs, which is where encoding
and length bugs hide. 256 cases each, in
[`tests/properties.rs`](../crates/itsanas-crypto/tests/properties.rs).

| Test | What it proves |
| --- | --- |
| `sealing_round_trips_for_any_plaintext` | Both sealing modes round trip for arbitrary content up to 4 KiB and arbitrary address lengths. |
| **`a_host_can_never_open_what_it_stores`** | For arbitrary key pairs and arbitrary content, a host cannot decrypt what it holds — with either of its own root keys. The generalised form of the project's central claim. |
| `any_single_byte_corruption_is_detected` | Corruption at a random position with a random non-zero delta is always caught. |
| `truncation_at_any_point_is_detected` | Truncation at any random offset is always caught. |
| `chunk_ids_are_stable_and_content_separating` | Addresses are stable per content and never collide across distinct content for one user. |
| `chunk_ids_never_align_across_users` | Two arbitrary users never derive the same address for the same content. |
| `signatures_bind_signer_domain_and_message` | Across arbitrary domains and messages, a signature verifies only for its signer and only under its own domain. |
| `recovery_phrases_round_trip` | Every possible 32-byte master secret produces a 24-word phrase that reconstructs it. |
| `a_mistyped_recovery_phrase_never_reconstructs_the_original_identity` | A transposed phrase never decodes back to the original master secret. **Documents a real limitation found by this test**: BIP-39 gives a 24-word phrase only an 8-bit checksum, so roughly 1 transposition in 256 decodes cleanly to a *different* valid identity. That cannot be fixed in this crate; the mitigation is at the CLI layer — see [DESIGN.md](DESIGN.md#recovery-must-be-verified-not-assumed). |
| `keystores_round_trip_and_reject_wrong_passphrases` | Arbitrary passphrases including empty and Unicode round trip, and any different passphrase fails. |
| `keystores_are_bound_to_their_label` | Arbitrary distinct labels never open each other's containers. |
| `keystore_encoding_round_trips` | The on-disk encoding is exact for arbitrary payloads. |
| `arbitrary_bytes_never_panic_the_keystore_parser` | Fuzz-style: random bytes never panic the parser. This input arrives from the coordinator. |
| `arbitrary_text_never_panics_the_identifier_parser` | Random text never panics identifier parsing. This input arrives from peers and config files. |
| `identifier_hex_round_trips` | Hex encoding round trips for every possible 32-byte value. |

---

# `itsanas-testkit` — fixture integrity, and damage for decoders (13)

These protect the test data itself. See [TEST-USERS.md](TEST-USERS.md).

| Test | What it proves |
| --- | --- |
| `the_same_seed_damages_the_same_way_and_a_message_is_damaged` | `mutate::mutations` is the same for a seed on every run and platform, and damages: most copies differ from the honest message, some shorter, some longer. A mutator that left messages whole would make the decoder fuzz test only honest bytes. |
| **`corpus_matches_its_published_digests`** | Every fixture file hashes to its pinned digest, and the corpus digest matches. The tamper check: since the corpus is generated from seeds in source, altering the test data requires editing reviewed code *and* moves a digest published in the documentation. |
| **`every_fixture_identity_is_banned_in_production`** | All three published users are refused by production. Their keys are printed in [TEST-USERS.md](TEST-USERS.md); this is what stops that being an attack. Enforcement is tested at the store layer by `the_published_test_identities_are_refused_by_the_normal_constructor`. |
| `recovery_phrases_rebuild_the_documented_identities` | Each phrase in the docs reconstructs exactly the user id claimed beside it. Ties documentation to code — a stale doc fails CI. |
| `canaries_are_unique_and_actually_present_in_plaintext` | Each canary is unique, genuinely present in its owner's plaintext, and absent from everyone else's. Without this, the on-disk plaintext-leak tests would pass **vacuously** — searching for a string that was never there. |
| `the_shared_document_gets_a_different_address_for_every_user` | On real corpus data: three users holding byte-identical content derive three unrelated chunk ids. |
| `filler_is_deterministic_and_seed_separated` | Generated content is reproducible and seed-separated, without which every pinned digest is meaningless. |
| `the_corpus_covers_edge_case_sizes` | The corpus contains an empty file, a file over 512 KiB, and a file whose size is not a multiple of 1 KiB. Guards the *test data* against becoming too tidy to catch boundary bugs. |

## `badlink` — a poor network on purpose (5)

The proxy the tests of a poor network put between two real nodes.

| Test | What it proves |
| --- | --- |
| `a_fair_link_carries_every_byte_and_counts_them` | With no weather set, what goes in comes out, and both directions are counted. |
| `a_slow_link_takes_the_time_its_rate_and_latency_say` | 50 kB at 100 kB/s with 100 ms each way takes 600 ms at least. |
| `cuts_fall_at_the_same_bytes_for_the_same_seed` | Four connections are cut at the same bytes for one seed, at others for another. |
| `silence_closes_nothing_and_kills_the_lines_it_caught` | A silent line times out rather than closes, stays dead once the link is back, and a new one works. |
| `a_refusing_link_answers_nothing_until_it_stops` | Every connection is reset, then none. |

---

# `itsanas-store` — unit tests (351, plus the 48 vault tests below)

| Test | What it proves |
| --- | --- |
| **`red_team_what_the_store_writes_to_disk_keeps_its_bytes`** | One sample of each type the store writes to its index, its segments and its protected list (`FileEntry`, `Tombstone`, `LogEntry`, `SegmentEnvelope`, `SegmentBody`, `LocalState`, `Reliability`, `Uptime`, the protected map), folded and pinned one row per type and format (`disk_bytes.rs`, §8 17): a format that moves without a reader for the old one is a node that cannot open what it wrote. Sabotaged (two fields of `Reliability` swapped): red. |
| **`red_team_a_holder_silent_past_the_window_stops_counting_as_a_copy`** | The ledger was optimistic in the one direction that loses data. Repair drained `under_replicated`, which counted **every holder record whatever its age** — so a machine that died six months ago still counted as one of your three copies and repair never fired. The only thing that withdraws those records is a *failed audit*, which needs that machine to answer; a dead one never does. The account believed it had three copies, had one, and nothing said otherwise. |
| `a_holder_that_keeps_answering_keeps_counting` | The other half, and what stops the window being a data-loss machine of its own: a window that expired live records would re-replicate a healthy fleet's entire content on a schedule. |

## `store/arriving` — chunks taken in by the handful (2)

| Test | What it proves |
| --- | --- |
| `a_large_file_waits_for_the_disk_a_few_times_not_once_a_chunk` | A 20 MiB file saved waits for the disk six times at most. Once a chunk, a disk that turns took eight minutes to read in a gigabyte (2026-12-26). Sabotaged (write each chunk alone; forget the last ones): red. |
| **`red_team_chunks_that_arrive_are_checked_alone_and_written_together`** | `Arriving`, for what a machine fetches: each chunk is checked against its address as it comes, noise under a real address is refused, and all that was taken is on the disk at the end. Sabotaged (take without a check; never write): red each. |

## `reliability` — remembering that a peer failed (9)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_that_keeps_discarding_stops_costing_bandwidth`** | The decision rule under the test above: three consecutive failures pause new content. |
| `one_failure_is_not_enough_to_stop_sending` | A host mid-restart, a swapped disk, a chunk collected on one side of a race. Reacting to a single failure would make a household stop syncing every time a machine rebooted at the wrong moment. |
| `the_lifetime_totals_survive_a_reset` | Consecutive failures decide the sanction; the totals are for somebody deciding whether to keep a peer at all, and clearing them on every pass would hide a host that fails half the time. |
| `counters_saturate_rather_than_wrapping` | A wrap would turn a peer that failed four billion challenges into a trusted one. |
| `a_paused_peer_explains_itself_and_a_healthy_one_says_nothing` | The message names the way back. |

## `holders` — the placement ledger's key layout (8)

| Test | What it proves |
| --- | --- |
| **`everything_one_device_holds_sorts_together_in_the_other_ordering`** | The reason a second ordering exists at all: without it, "what does this peer hold?" walks every row for every peer on every audit round. |
| `the_two_orderings_describe_the_same_pair` | Both encodings of one fact decode back to it. |
| **`every_holder_of_one_chunk_sorts_together`** | Why the chunk comes first in the composite key. If the device sorted first, "who holds this chunk?" would walk the whole table, which on a Pi with a million chunks is the difference between a repair pass that finishes and one that does not. |
| `a_chunk_held_only_here_is_flagged_as_the_only_copy` | The alert condition is distinguishable from an ordinary shortfall: everything else is background work, this one is a disk failure away from loss. |
| `a_chunk_held_more_widely_than_its_target_has_no_shortfall` | Saturating rather than wrapping. An underflow here would ask the repair loop for four billion pushes. |
| `a_key_round_trips_through_its_two_halves` / `a_key_of_the_wrong_length_is_refused_rather_than_guessed_at` | The encoding, and that a key written by something else is refused rather than reinterpreted. |
| `a_disk_check_pass_fits_in_the_refresh_window_at_any_interval` | §8 4c: `rows_per_round` sizes the rolling disk check so a whole pass fits in `REFRESH_AFTER` at any round interval -- 15 874 rows a round for sixteen million chunks at five minutes, 190 477 at an hour, never more rows than exist. The first plan's fixed 16 384 would take forty-two days a pass on an hourly policy. |

## `index` — the placement ledger (23)

Where this node's data actually went. This is what replaced the coordinator's
signed node-set epoch: an owner who already keeps a log of their own chunks can
record where they put them, and then no global membership list has to be agreed
by anybody. See [DESIGN.md](DESIGN.md) §8.

| Test | What it proves |
| --- | --- |
| **`the_loss_queue_is_read_from_a_moving_start_and_wraps`** | Bounded, because a node that lost a disk has millions of losses and reading them all would allocate a gigabyte before healing anything. From a cursor, because reading from the top of the key order every round lets a run of losses no reachable peer holds sit at the front for ever and starve everything behind it — the chunk that could have been repaired is never reached and nothing says why. |
| `a_loss_is_recorded_once_and_cleared_when_the_chunk_returns` | The queue is a set, not a log, and it shrinks. |
| **`collecting_a_chunk_stops_it_being_a_loss`** | A chunk nothing references cannot be missing. Leaving the entry would have repair asking peers for ever about data this node deliberately threw away — and telling them what it no longer has. |
| **`the_two_orderings_never_disagree_whatever_is_done_to_the_ledger`** | The ledger is kept in two key orders, because "who holds this chunk?" and "what does this peer hold?" are range scans under opposite prefixes and answering one with the wrong ordering is a full table walk — fourteen million rows per audit round at a terabyte. That is denormalised state, which this project refuses everywhere else, and the refusal is only earned if every path writing one writes the other in the same transaction. Exercised across recording, batching, forgetting a holder, forgetting a device, and collecting a chunk. |
| **`red_team_a_host_cannot_work_out_which_of_its_chunks_will_be_asked_about`** | The attack the *first* random version did not stop. Seeking to "the first record at or after a random cursor" is not uniform: it weights each record by the gap before it, and gaps between random ids are exponentially distributed. Harmless only while the host cannot tell which of its chunks sit behind the widest gaps — and ordered by chunk id it could, because it received the chunks. Simulated at sixteen questions a round, a host keeping the best 90% of the data passes **92%** of rounds where keeping 90% at random passes 18%: silently losing a tenth of somebody's files would have been invisible. So the ledger is ordered under a keyed hash, and this measures whether the key does the work. |
| **`the_audit_order_changes_completely_when_the_key_does`** | Two owners must not share an audit order, or a host could learn it from the challenges one owner sends and apply it to another's data. |
| **`a_ledger_ordered_by_chunk_id_is_rebuilt_under_the_audit_key_on_open`** | The dangerous half of the migration, because it looks healthy: right number of rows, wrong ordering. Left alone, every audit on that store stays predictable to the host — the exact weakness the key removes — and nothing anywhere says so. |
| **`red_team_the_same_question_is_not_asked_twice_every_round`** | The attack that broke the audit for six commits: keep the chunks that will be asked about, delete the rest. Selection used to sort by when each record was last confirmed — but a push round re-stamps a whole batch from one clock reading, so every timestamp in a batch was equal and the sort fell through to its tie-break, the chunk id. The same sixteen lowest ids, every round, for ever. Sixteen chunks out of fourteen million bought a spotless record. |
| `the_challenges_for_one_device_never_name_another_device_s_chunks` | Exhaustive over every cursor in the space: no draw may wander out of one peer's range into a neighbour's. Auditing a peer on another peer's records fails an innocent host. |
| **`every_holding_is_reachable_by_some_cursor`** | A cursor past the device's highest id wraps rather than being discarded. Without the wrap the lowest-numbered chunks would be the only ones never asked about — a hole an attacker can park its deletions in. |
| **`a_probe_is_remembered_until_the_peer_answers_for_it`** | The probe survives a failed round (the peer still owes an answer) and is cleared by a passing one (the sanction is over). A marker left standing after the pause lifts would misdirect the next round's questions. |
| **`a_ledger_written_before_the_second_ordering_is_rebuilt_on_open`** | Every write path writes both orderings, so they cannot drift while running — but they can *start* apart, on a store written before the device-first table existed. Left alone that is silent and total: challenge selection reads the second table, so no audit would ever ask anything, and a node that has stopped checking its hosts looks exactly like one whose hosts are honest. |
| **`a_target_counts_this_device_so_three_asks_for_two_elsewhere`** | The counting convention, pinned. Off by one here means the repair loop targets two copies while reporting three, and nothing ever says so — it surfaces as data loss after two machines die instead of after three. |
| **`one_chunk_nobody_holds_makes_the_whole_account_unrecoverable`** | Why the headline number is a minimum and not an average, in one test. Eight of nine holder records exist and not one complete copy does: a file comes back only if every chunk does, so almost-everywhere is nowhere. An average would report 2.0 here and read as comfortable. |
| **`red_team_a_draining_holder_stops_counting_so_repair_starts_before_it_goes`** | §8 0w (7). A holder that told its owner it is draining stays in the ledger (its records are true) but no longer counts towards `under_replicated` or `coverage`, so repair places the replacement while the departing copy still exists as a margin, not after the machine is off. Without it repair waited for `Leaving`, and the one-replica-fewer window opened at the moment of switching off. `Leaving` removes the row with the records. Sabotaged (draining holders still counted): red. |
| **`red_team_a_drain_expires_and_cannot_exclude_a_holder_for_a_week`** | A drain ends by itself and is capped at `holders::MAX_DRAIN` (2 h) whatever number the caller asked for. A Ctrl-C'd drain, or a machine that rejoined, otherwise left its owner ignoring a real holder for ever and over-replicating around it. Sabotaged (cap off; expiry off): red. Renewal is refused while a grant runs and for as long again after it ends, so a holder cannot keep itself ignored for good. Sabotaged (cooldown off): red. |
| **`red_team_a_stranger_draining_writes_nothing`** | A device that holds nothing for this owner gets no `draining_until` row: device keys are free, and a row plus a commit per stranger would be a disk and fsync amplifier on a Pi. Sabotaged (holder check off): red. |
| **`red_team_a_stranger_leaving_writes_nothing`** | "I am leaving" from a machine nobody has a record of writes nothing and has no figure worked out again. Sabotaged (`attack-store.json`): red. |
| **`a_peer_that_holds_every_chunk_is_reported_as_holding_everything`** | The other direction from the copy count, and not the same question. A peer holding a complete set is one broken cipher away from reading the account, and it is also what decides whether this scales: if the unit of hosting were "a whole account", somebody offering four terabytes would need peers who could each take four terabytes. The second half of the test spreads the same three chunks over three machines — same one complete copy, and nobody holding a whole set. |
| **`a_holder_nobody_has_heard_from_stops_counting_as_a_copy`** | A holder record is a memory: it says a device once acknowledged a chunk, not that the device still exists. This fleet had a destroyed machine listed as a holder until somebody read a log. Two claims and one observation must report one copy, not two — and a machine that has gone quiet is not one holding a share of you, it is one nobody can say anything about. |
| **`a_big_account_does_not_report_itself_lost_because_the_audit_is_slow`** | The arithmetic that decided the freshness rule is asked of the *machine* and not of the chunk. The audit re-checks sixteen chunks per peer per round at 300 s a round, so a chunk waits `chunks / 16` rounds for its turn — past ~64,500 chunks, four or five gigabytes, longer than the window. A per-chunk rule would report zero complete copies for a fleet whose every audit passes, at exactly the size this project is for. |
| **`this_machine_is_not_one_of_the_copies`** | The question is what survives losing this machine, so this machine does not count. Pins the difference from `under_replicated`, which counts it on purpose — the two answer different questions, and confusing them is how a backup report says two when the answer is one. |
| `an_account_with_nothing_stored_is_not_reported_as_unsafe` | Zero data is no question, not a failure. Reporting zero copies for an empty account trains somebody to ignore the number that matters. |
| **`the_chunks_closest_to_being_lost_are_reported_first`** | A repair pass on a laptop is interrupted by the lid closing. Ordered by chunk id, the work done before the interruption would be random with respect to risk, and the chunk with one copy left could wait behind a thousand that had two. |
| **`recording_the_same_holder_twice_refreshes_rather_than_duplicates`** | A peer syncing hourly acknowledges the same chunks every hour. One row per acknowledgement would grow the ledger without bound and inflate the replica count — wrong in the direction that hides a real shortage. |
| **`forgetting_a_device_clears_it_from_every_chunk_and_nothing_else`** | A peer that left stops being evidence for every chunk at once, and every other device's records survive. Otherwise losing one peer looks like losing all of them and the node re-uploads its entire store. |
| **`collecting_a_chunk_takes_its_holder_records_with_it`** | Garbage collection does not leave the repair loop working to restore the replication of a chunk that no longer exists. |
| **`the_ledger_survives_reopening`** | It is the only record of where this node put its data. Losing it on restart would make every node re-upload everything after a reboot. |
| `forgetting_a_holder_leaves_the_others_alone` | One failed storage challenge removes one host, not all of them. Removing more would make a single bad answer start a repair storm. |
| `an_unreferenced_chunk_is_not_reported_as_under_replicated` | Deleted and overwritten data is on its way out; restoring its replication is work done to keep something nobody wants. |
| `holders_come_back_sorted_so_two_devices_agree_on_order` | Two nodes comparing ledgers see the same order. |
| `holders_are_kept_apart_by_chunk` / `a_recorded_holder_comes_back` | The basic paths. |
| `recording_a_batch_matches_recording_one_at_a_time` | A sync round commits once rather than once per chunk, which on an SD card is most of the time spent. |
| `recording_an_empty_batch_does_nothing_rather_than_opening_a_transaction` | A quiet round costs no write. |
| **`red_team_the_holder_count_follows_the_ledger_through_every_path`** | §8 1c reads how much an account proved it hosts from `holder_counts`, kept in the transaction that writes each holder row. Record, refresh, every forget path and `forget_device` move it exactly; a refresh is not counted twice; another device's count does not move. Sabotaged by dropping the decrement in `forget_holders`. |
| **`red_team_a_drain_counts_what_this_machine_freed`** | A host that leaves hears of the files freed here whose only other copy it has, though this machine keeps no row of their chunks. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |
| **`red_team_a_host_that_answers_no_challenge_any_more_proves_nothing`** | A host that passed a challenge once and answers none since, though it says at each round that it has everything, stops standing for a proved copy after a week. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |
| **`red_team_a_contact_noted_by_a_clock_that_was_ahead_vouches_for_nothing`** | What a clock years ahead noted of a machine counts as no copy once the clock is right, and the machine is asked again. Sabotaged (`attack-store.json`): red. |
| **`red_team_two_machines_of_one_stranger_are_one_copy`** | Two machines of one other account are one proof, and so are two of nobody known. Sabotaged (`attack-store.json`): red. |

## `placement` — rings, the short queue, the census, releases (26)

What placement needs of the ledger: how long a device has been seen, which chunks are found short, one ordered pass over every live chunk, and which copies were given back. All tables are created on open.

| Test | What it proves |
| --- | --- |
| `note_seen_writes_the_ring_and_the_contact_together` | The uptime ring is written in the transaction that notes the contact, so a crash cannot leave a device seen and unmeasured. |
| `a_ring_is_rewritten_only_when_the_observation_changes_it` | A repeated sighting in the same hour writes nothing. |
| `the_latest_hour_written_never_moves_back_with_the_clock` | `latest_hour_written` is a high-water mark; a release refuses to run when the clock reads earlier than it. |
| **`red_team_a_stranger_leaves_no_network_and_a_stale_one_groups_nothing`** | §8 7c. No network row for an unknown device; a row older than the window asked for reads as none; a move replaces the old network; `forget_device` deletes the row. |
| **`red_team_a_stranger_never_gets_a_ring`** | `note_seen_if_known` and `note_unreached` create nothing for an unknown device, so free keys cannot fill the table. |
| `a_known_device_is_noted_reached_or_not` | A dial that fails counts against a device already known, and a success counts for it. |
| `a_chunk_s_first_reference_queues_it_and_a_second_does_not_add_a_row` | A chunk enters the short queue on its first reference (0 to 1), in the transaction that takes it. |
| `forgetting_holders_queues_only_the_records_really_removed` | `forget_holders` queues the chunks it removed a record for, not the ones it was asked about and did not hold. |
| **`red_team_forgetting_what_was_never_recorded_costs_no_commit`** | The idle bench's commits, counted (2026-10-27): a peer answering "missing" about chunks it never held, in the first rounds after a start, had `forget_holders` commit a transaction that removed nothing, some 24 KB on redb 2. Counted by `crate::commit` (a test-only counter): nothing to forget costs no commit, a real forget one and the record is gone. Sabotaged (always committed): red. |
| `a_device_leaving_queues_every_chunk_it_held` | `forget_device` for a leaving device queues its recorded chunks. |
| `a_draining_device_queues_its_chunks_with_the_grant` | `note_draining` queues the device's recorded chunks. |
| `a_host_paused_by_its_audits_queues_its_chunks_once` | The audit transition into paused queues the host's chunks; a second failed audit does not. |
| **`red_team_a_trigger_walks_a_bounded_number_of_records`** | A device holding a very large number of records cannot make one transaction walk them all. |
| `a_chunk_outside_the_live_set_is_never_queued` | A deleted chunk is not queued. |
| `the_queue_keeps_the_first_time_a_chunk_was_found_short` | Re-queueing keeps the original time, which the 24-hour safety net reads. |
| `collecting_a_chunk_takes_it_off_the_queue_and_the_release_records` | Garbage collection purges the queue entry and the release records. |
| `the_queue_is_read_from_a_random_start_and_wraps` | A session reads a page from a random start and wraps, so a queue longer than a page is eventually all seen. |
| `the_census_starts_at_random_wraps_and_covers_every_chunk_once_a_pass` | The cursor in META, a random start when absent; one pass visits every live chunk once. |
| `two_censuses_with_different_random_starts_begin_in_different_places` | Two fresh stores do not both begin at the first chunk. |
| `census_pages_and_holder_stamps_match_the_ledger` | The merged pages agree with the holder rows and their stamps. |
| `the_placement_tables_are_created_on_open_of_a_store_written_before_them` | An older store opens, and the new tables exist. |
| **`red_team_a_released_copy_is_not_re_recorded_on_the_hosts_word`** | After a release, a summary that still lists the chunk does not put the record back until the release has aged out. |
| **`red_team_a_lone_far_future_note_moves_no_ring_and_no_latest_hour`** | One observation with a clock years ahead resets nothing and does not poison the high-water mark that blocks releases. |
| **`red_team_everyone_mode_never_grows_the_short_queue`** | The queue is a `measured` structure only; what `everyone` does is unchanged. |
| **`red_team_an_inbound_session_does_not_change_everyones_count`** | Noting an inbound session adds no holder record and changes no replica count. |
| `rings_queue_and_releases_survive_reopening` | Rings, the queue and releases are on disk. |
| `a_chunk_whose_last_reference_goes_leaves_the_queue` | A chunk whose last reference goes leaves the short placement queue and is not queued again while it has none. |

## `summary` — do we hold the same chunks? (6)

`src/summary.rs`. One hash instead of one identifier per chunk. The tests are
about the two ways a reconciliation can be worse than none: agreeing about
something nobody looked at, and disagreeing for a reason that is not data.

| Test | What it proves |
| --- | --- |
| **`two_machines_holding_the_same_set_agree_in_one_hash`** | The case that happens on almost every round of almost every day, and the reason this exists: saying "nothing changed" costs thirty-two bytes rather than a two-thousandth of the account. |
| **`one_chunk_missing_is_located_rather_than_merely_noticed`** | A differing hash has to say *where*, or the only possible response is to list everything — which is the cost it exists to avoid. |
| **`order_within_a_bucket_is_part_of_the_contract`** | Both sides scan a table keyed by chunk id, so both are sorted. If one ever were not, two honest machines would disagree for ever and it would look exactly like data loss. |
| `an_empty_set_has_a_defined_answer_on_both_sides` | Two nodes holding nothing agree without a special case, and one holding nothing does not accidentally agree with one holding something. |
| **`a_summary_of_a_different_length_is_all_disagreement`** | Comparing the overlap would report agreement about a part nobody looked at, which is the one answer a reconciliation must never give. |
| `one_bucket_hashed_alone_equals_its_place_in_the_summary` | `bucket_digest` over one bucket's chunks equals that bucket's digest in `buckets`, and chunks of other buckets in the slice change nothing: what lets a due walk re-check each bucket from the rows it re-stamps. |

## `chunker` — content-defined chunking (19)

| Test | What it proves |
| --- | --- |
| **`the_gear_table_is_pinned_forever`** | The 256-entry gear table hashes to a fixed digest. If it ever changes, every chunk boundary in the network moves: existing stores stop deduplicating against new writes and every client re-uploads every file. This is the test that makes deriving the table safer than pasting one in. |
| **`inserting_a_byte_at_the_front_shifts_only_local_boundaries`** | Over 90% of chunks survive a one-byte prefix insertion into 4 MiB. This is the entire reason content-defined chunking exists; with fixed-size chunking it finds zero. |
| `editing_the_middle_leaves_both_ends_intact` | The same property for a mid-file insertion. |
| **`the_average_chunk_size_is_close_to_the_target`** | Empirical mean chunk size is within 2× of the configured average. A mistranscribed cut mask still produces valid, reassembling chunks — just at the wrong size, quietly wrecking the dedup/overhead trade-off. Nothing else would catch that. |
| `chunks_reassemble_into_the_original_bytes` | Chunking loses and reorders nothing, across six sizes from 0 to 1 MiB. |
| `chunking_is_deterministic` | Two runs agree on boundaries, so two devices will too. |
| `size_bounds_are_respected` | Every non-final chunk sits within min and max. |
| **`highly_repetitive_data_still_terminates_and_respects_the_maximum`** | Long runs of one byte are the pathological case for a rolling hash — the hash can settle into a state where the mask never matches. Proves the max-size ceiling stops that producing one enormous chunk. |
| `a_buffer_shorter_than_the_minimum_is_one_chunk` | The minimum is enforced. |
| `offsets_are_contiguous_and_start_at_zero` | Chunk offsets tile the input exactly. |
| `an_empty_buffer_produces_no_chunks` | Zero-length input is not a special case that panics. |
| `invalid_configurations_are_rejected` | Out-of-order or zero bounds fail at construction. |
| **`small_configurations_do_not_panic_on_mask_lookup`** | Extreme averages do not index off the end of the mask table. This test found a real bug: the loose mask index overran for any average above 2^27. |

## `blob` — content-addressed storage (11)

| Test | What it proves |
| --- | --- |
| `round_trips_what_it_was_given` | Sealed bytes come back byte-identical. |
| **`storing_the_same_address_twice_writes_once`** | Deduplication actually saves a write rather than silently rewriting. |
| **`a_blob_lands_at_a_sharded_path_not_a_flat_one`** | Two-level fan-out is real. A flat directory degrades badly at a million chunks on both ext4 and NTFS. |
| **`files_that_are_not_blobs_are_ignored_by_the_scan`** | Garbage collection deletes what the scan reports, so a scan that reported a foreign file would delete a stranger's data. |
| **`no_staging_file_survives_a_successful_write`** | The write-then-rename path cleans up, so writes do not leak a temp file each time. |
| **`sweeping_removes_crash_leftovers_but_not_blobs`** | Crash recovery removes abandoned staging files and touches nothing else. |
| `removal_is_idempotent` | Deleting twice is not an error. |
| `addresses_lists_everything_across_the_fan_out` | The scan finds blobs in every shard directory. |
| `a_missing_address_is_none_not_an_error` | Absence is a value, not a failure. |
| `an_empty_blob_is_storable_and_distinguishable_from_a_missing_one` | Zero-length content is not confused with absence. |
| `total_bytes_counts_stored_bytes` | Size accounting is correct. |

## `index` — transactional metadata, and an idle round that commits nothing (16)

| Test | What it proves |
| --- | --- |
| **`red_team_an_older_version_run_in_between_empties_the_applied_markers`** | A store opened by version 0.1.30 between two runs of this one has its markers of applied chains emptied: that version lets go of files without emptying them, and no replay would bring those back. An ordinary reopening keeps them. Sabotaged: red. |
| **`red_team_the_summary_is_read_once_while_quiet_and_again_after_every_write`** | A quiet round asks for the chunk summary once per peer, and it read every chunk id each time: sixteen million rows at a terabyte, every five minutes. The index keeps the last one against a count bumped after each committed write to `CHUNK_REFS`: asked again with nothing written, nothing is read; after `put_file`, `release_chunk` and `forget_chunk` it is the summary read afresh (`release_file` and `remove_file` only lower counts and leave rows, so they cannot move it, and are counted all the same). Sabotaged (each of those three bumps dropped; the cache never matching): red each. |
| **`red_team_only_traces_older_than_kept_go_and_a_clock_never_set_keeps_its_own`** | `forget_tombstones_between`: a trace older than the account keeps goes; one within its days, one on the day itself and one dated 1970 by a machine whose clock was never set stay (before `traces::CLOCK_FLOOR` a date is not believed). Sabotaged (the floor dropped; the cutoff day let go): red each. |
| `an_idle_round_of_contacts_commits_nothing_and_the_stamp_still_moves` | ROADMAP "An idle node's disk writes": forgetting a loss never recorded, admitting a member already admitted, and a contact inside `SEEN_STEP` (15 min) with nothing new leave the index file's bytes unchanged -- each was a commit a round, about 24 KB on redb. The stamp still moves once the step has passed, a clock set back is written, and a recorded loss is still forgotten. Sabotaged (each of the four read-before-writes removed): red. |
| **`red_team_an_open_racing_a_lock_probe_still_opens`** | `Index::is_locked` (what `status` and the tray ask) probes by opening, which takes the exclusive lock for an instant; a daemon starting in that instant failed with `Locked` and stayed down. `Index::open` now waits out a lock for up to `LOCK_PATIENCE` (2 s). A thread probing every 5 ms while 100 opens run: none fails; a lock held for good is still `Locked`. A probe spinning with no pause starved every open on Linux CI (a load no caller makes; the tray polls every few seconds). Sabotaged (patience 0): red, 78 of 100 opens gave up. |
| **`two_files_sharing_a_chunk_both_hold_it`** | Deleting one of two files that share a chunk does not take the other's data with it. |
| **`a_file_that_repeats_a_chunk_counts_each_occurrence`** | A file of ten identical blocks references one chunk ten times. Getting this wrong frees live data on the first delete. |
| **`a_chunk_can_be_resurrected_before_it_is_collected`** | Restoring identical content before GC runs takes the chunk out of the collection queue, so GC does not delete a blob that is live again. |
| `overwriting_a_file_releases_only_the_chunks_it_stopped_using` | An overwrite computes the right delta rather than releasing everything. |
| `adding_a_file_references_its_chunks` | Reference counts go up on write. |
| `a_fresh_index_reads_as_empty_rather_than_erroring` | A brand-new store reads empty instead of failing on a table that was never written. |
| `state_survives_reopening` | Data is durable across a process restart. |
| `files_come_back_sorted_so_two_devices_agree_on_order` | Iteration order is deterministic, which matters once two devices compare listings. |
| `a_file_round_trips` | Entries store and load unchanged. |
| **`removing_an_absent_file_still_records_the_tombstone`** | A device deleting a file it never downloaded must still record the deletion, or a machine that was away when a file arrived cannot take part in removing it — and the file comes back on the next sync. |
| `forgetting_a_chunk_clears_both_tables` | Post-GC cleanup leaves no half-state. |

## `kept` — what a walk of the index found, kept until something moves (`index/`) (5)

`crates/itsanas-store/src/index/kept.rs`. Plan: `scripts/sabotage/index-kept.json`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_kept_answer_is_never_one_from_before_a_write`** | Coverage, the chunks closest to being lost, the summary of what is held here and the number of chunks in use, each kept in memory, are compared with a fresh read of the tables after each kind of write: a file, a record, a chunk stored, a record forgotten four ways, a drain, a pause, a loss noted, settled and cleared, a chunk collected, a chunk released. Sabotaged (each write no longer counted, but the two a second count also catches; which machines count left out): red each. |
| **`red_team_a_kept_answer_ages_with_the_records_it_counted`** | With nothing written, records pass their week and machines their fortnight, and come back under a clock set back: the kept answers are the tables' at each step. Sabotaged (the age of the counted records, or of the ones left out, ignored): red. |
| **`red_team_a_machine_is_asked_again_as_soon_as_there_is_something_to_ask`** | A bucket found in order for a machine is walked again after a new file, a record it lacks, one a challenge disproved, the machine forgotten, and once its oldest record is due; a new file leaves the other buckets alone, and a walk made while the machine was full says nothing of what it lacks. Sabotaged: red each. |
| **`red_team_a_chunk_that_leaves_this_disk_is_asked_about_again`** | A machine whose recorded chunks were all on this disk has its records read again after a loss, a release, or a record of a chunk that is not here; a new file and an ordinary record do not cause it. Sabotaged: red. |
| `a_question_asked_again_reads_next_to_nothing` | 2 000 chunks on three machines, with next to no cache: the six questions of a snapshot and a session, asked again with nothing moved, read under a tenth of the first time and under 256 KB. Counted in bytes at the storage backend (`itsanas_store::reads`), not in time. |

## `oplog` — the operation log (18)

| Test | What it proves |
| --- | --- |
| **`a_host_can_verify_a_segment_without_being_able_to_read_it`** | The entire bargain: hosts police authenticity, owners read. A stranger's key cannot open the body. |
| **`the_sealed_body_does_not_leak_the_path_in_plaintext`** | A filename does not appear in the encoded segment. Without this, hosts learn what their peers store. |
| **`a_host_dropping_a_segment_from_the_middle_is_detected`** | The concrete attack: a host holds segments 1–3 and serves only 1 and 3, hiding whatever change 2 carried. The chain link catches it. |
| **`a_sequence_gap_is_detected_even_when_the_chain_links_up`** | A compromised device cannot skip sequence numbers while chaining correctly and leave a peer believing its history is complete. |
| **`red_team_a_body_moved_under_a_new_segment_id_does_not_open`** | A genuine sealed body re-signed by its own device key under a fresh segment id: the signature verifies, the seal does not, because it was made for the original id. Without that, one edit replays as many. Sabotage: the seal context's address left empty (red). |
| **`an_envelope_that_lies_about_its_body_is_caught_on_open`** | A validly re-signed envelope claiming the wrong sequence range is still rejected, because the body is cross-checked against the envelope's claims. |
| **`tampering_with_any_envelope_field_invalidates_the_signature`** | Five separate fields, each mutated independently. |
| **`a_segment_signed_by_another_device_is_rejected`** | One device cannot forge a segment attributed to another. |
| **`malformed_bytes_do_not_panic_the_decoder`** | Every truncation and 200 single-byte corruptions of a valid segment return errors rather than panicking. A host controls these bytes entirely. |
| `two_segments_with_identical_entries_are_still_distinct_objects` | Randomised sealing and random object ids stop two identical batches colliding in the blob store. |
| `a_valid_chain_validates` | The honest case passes. |
| `a_chain_whose_first_segment_claims_a_predecessor_is_still_walked` | Starting mid-chain is legitimate for a peer catching up. |
| `an_empty_chain_is_vacuously_valid` | Nothing to check is not an error. |
| `an_empty_segment_is_refused` | No wasting a sequence number and an object id on nothing. |
| `a_segment_round_trips_for_its_owner` | The happy path works. |
| `encoding_round_trips_through_the_wire_format` | Serialisation preserves everything, including verifiability. |
| **`red_team_a_chain_ending_at_the_last_sequence_is_refused_not_panicking`** | `validate_chain` returns an error, without panicking, for a validly signed segment whose last sequence is `u64::MAX`: the next-sequence check no longer overflows. |
| **`red_team_a_signed_segment_ending_before_it_starts_is_refused`** | `verify_signature`, which `put_segment` runs before storing, rejects a validly signed envelope whose last sequence is lower than its first, so a host does not store such a segment. |

## `path` — logical path validation (12)

Paths arrive from a peer's operation log, so they are attacker-controlled the
moment the sync engine starts materialising files.

| Test | What it proves |
| --- | --- |
| `the_two_unicode_spellings_of_one_name_are_two_paths_today` | Pins a contract rather than a defence. macOS returns decomposed filenames (NFD) where Linux and Windows use composed (NFC), and nothing here normalises, so one `Café.txt` is two logical paths. Reproduced on Windows without a Mac on 2026-09-16: two `put`s, two stored files, `scan` printing `out  Unicode/Café.txt` **twice** with `0 conflicts`. Nothing is lost; the person gets a duplicate they cannot tell apart. This test exists so that adding normalisation is a decision somebody takes on purpose, not a silent change that makes every existing accented path unreachable. |
| **`traversal_is_rejected_in_every_position`** | `..` is refused leading, trailing and interior. Without this a peer writes `../../../.ssh/authorized_keys`. |
| **`absolute_paths_are_rejected`** | Unix absolute paths and Windows drive-letter prefixes both refused. |
| **`backslashes_are_rejected_rather_than_translated`** | Translating would make `a\b` and `a/b` name one file on Windows and two on Linux, so the devices would diverge. |
| **`windows_device_names_are_rejected`** | The Pi will happily create `com1.txt`; the laptop must never try to open a serial port. Includes negative cases (`console.txt`, `com10`) so the rule is not over-broad. |
| **`trailing_spaces_and_dots_are_rejected`** | Windows silently strips these, so `evil.txt ` and `evil.txt` would collide on one device and not another. |
| `control_characters_are_rejected` | NUL, newline, carriage return and tab refused. |
| **`red_team_a_name_windows_cannot_hold_gets_one_every_machine_can`** | A trailing dot or space, a device name, a control character or too long a name, as a phone's applications write them: `holdable` gives each a name the store takes, the same every time, its own for each of sixteen files that differ by little, two of them too deep for the store, its extension kept. Sabotaged (no code in the name): red. |
| **`red_team_only_a_name_is_made_holdable_never_a_way_out`** | `..`, an absolute path, an empty part and a backslash come out as they went in and stay refused; a name the store takes already is not touched, so no file enters an account twice. |
| `malformed_separators_are_rejected` | Empty, doubled and trailing separators refused. |
| `oversized_paths_and_components_are_rejected` | Bounds enforced, so one log entry cannot make the index enormous. |
| `ordinary_paths_are_accepted` | The rules are not so strict that normal filenames — including Unicode and dotfiles — break. |

## `chunker::keyed` and `chunker::field` — the keyed cut (5)

| Test | What it proves |
| --- | --- |
| `the_keyed_cut_is_pinned_forever` | The keyed cut (rolling polynomial hash at a secret point of GF(2^61-1), then SipHash-2-4, cut where the masked bits are zero) of fixed bytes under a fixed key hashes to a pinned digest. A changed cut re-chunks and re-uploads every file of every account, so it may change only on purpose. Sabotaged by removing the PRF step and by ignoring the byte leaving the window: red. |
| `the_rolled_hash_is_the_window_polynomial_wherever_it_stands` | The hash rolled byte by byte equals the polynomial of the 64-byte window computed from scratch at every offset, so the incremental update loses nothing. |
| `a_point_is_always_inside_the_field_and_off_the_trivial_ones` | Whatever raw word the key yields (0, 1, the field prime, above it, the maximum), the secret evaluation point lands in 2..P, never 0 or 1, where the polynomial hash would be constant or a plain sum and the universal-hash bound would fail. |
| `the_word_hash_is_standard_siphash_2_4` | The word hash equals the standard library's SipHash-2-4 on several keys and words, so the PRF is the standard one and not a look-alike. |
| `the_field_agrees_with_plain_integer_arithmetic` | Addition and multiplication in GF(2^61-1) agree with plain 128-bit integer arithmetic modulo 2^61-1. The universal-hash bound (collisions at most 63/2^61) rests on this being a field. |

## `pack` — sealed chunks appended into pack files (4)

`crates/itsanas-store/src/pack.rs` (M10). A chunk is a record
`[address][length][sealed bytes]` appended to the current pack, found through a
redb index; removal drops the row and compaction reclaims the bytes. Sabotaged
with `scripts/sabotage.py`: each defence below turned its test red.

| Test | What it proves |
| --- | --- |
| `chunks_round_trip_deduplicate_and_survive_a_reopen` | A chunk reads back, a second put of the same address appends nothing, a removed chunk stays removed, and all of it survives a reopen. |
| **`red_team_a_damaged_record_reads_as_missing_so_repair_can_replace_it`** | A damaged pack record (`BlobStore::damage` overwrites its header), or a row pointing where another record now is, reads as missing rather than serving one chunk's bytes as another's; its row is dropped, and a `put` stores the chunk again. Sabotaged (no header check): red. |
| **`red_team_a_record_whose_bytes_never_reached_the_disk_has_no_row`** | A power cut that left a record its length and zeros at its end: the replay at open gives it no row, so the chunk is stored again rather than taken for present. Sabotaged (give any whole record a row) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_damaged_row_never_allocates_what_it_claims`** | An index row claiming a 4 GiB record, or an offset before any header, is damage: it reads as no record and is never allocated or seeked (it used to take the node down, and the offset underflowed the seek). Sabotaged (no filter in `place`): red. |
| `two_opens_of_one_directory_share_one_index` | redb refuses a second database on one file and the vault opens a store per call, so two opens share one index. |

## `replay` — the rows a crash took, rebuilt at open (3)

`crates/itsanas-store/src/pack/replay.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_torn_append_is_dead_space_not_a_shifted_pack`** | A crash (or a full disk) mid-append leaves bytes no row names; the next record must land after them at the offset its row records, not at the store's idea of the length. Sabotaged (ignore the file's real end): red. |
| **`red_team_rows_a_crash_took_are_rebuilt_and_removed_chunks_stay_removed`** | Rows are committed without waiting for the disk between marks; at open, the records after the last durable mark are replayed, so none is lost, a removed chunk never returns, and a cut-short tail invents nothing. Sabotaged (no replay; removal not moving the mark; mark before the torn tail): red each. |

## `compaction` — a mostly dead pack rewritten (7)

`crates/itsanas-store/src/pack/compaction.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_compaction_frees_a_dead_pack_and_keeps_every_live_chunk`** | A closed pack eight tenths dead is rewritten and deleted, every live chunk still reads, and the byte total is exact. Sabotaged (drop the copy): red. |
| **`red_team_a_pack_number_compaction_removed_is_never_reused`** | A pack compaction removed, the newest, is never written to again after a reopen: the durable mark still names it and the replay starts there, so records appended to a lower number would never be read back after a crash. Sabotaged (reuse the highest pack left): red. |
| **`red_team_compaction_closes_a_current_pack_that_is_mostly_dead`** | The pack being written to, eight tenths dead, is closed and rewritten by compaction rather than kept until it fills; the live chunks still read. Sabotaged (never close it): red. |
| **`red_team_dead_packs_go_before_one_the_disk_has_no_room_to_copy`** | On a full disk, the packs with nothing alive are deleted though the first pack looked at has a chunk no room is left to copy; that chunk still reads, and its pack goes once there is room. A compaction that gives nothing back still fails. Sabotaged (stop at the first pack that fails) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_compaction_never_leaves_a_chunk_without_bytes_its_row_names`** | Compaction used to remove a chunk's row before writing its copy, so a crash between the two lost the chunk. Now the copy is appended and the row moved in one durable commit. The test simulates a crash after the copy is appended but before its commit, reopens, and the chunk still reads; a full compaction then keeps it and frees the dead pack. Rodin's finding. |
| `a_read_from_a_place_compaction_moved_does_not_drop_the_moved_row` | A read from a place taken before a chunk was relocated, with the old pack file deleted, returns the relocated bytes and leaves the chunk count at one: a read that finds its record gone drops the row only if it still names the place read. |
| `a_relocation_after_a_remove_brings_nothing_back` | Compaction relocating a chunk that was removed after it read the chunk leaves the chunk count and total bytes at zero, and `get` returns nothing: a row that was removed is not moved back. |

---

## `traces` — how long the traces of deletes are kept (2)

| Test | What it proves |
|---|---|
| `every_choice_reads_back_and_the_default_is_a_year` | Each of the thirteen durations and `never` reads back as written; zero days is no choice; the default, a year, is one of those offered. |
| `every_choice_of_copies_reads_back_and_two_read_as_the_stricter` | Every level with every place reads back as written; a word of another build is no choice; two choices made apart on two machines read as the stricter of each part. |
| **`red_team_two_choices_read_as_the_one_that_keeps_more`** | Choices written apart read as the one that keeps more, `never` above all; none written reads as a year; a shorter choice is a loosening. |
| **`red_team_where_a_log_ends_is_said_by_its_account_of_one_device`** | In `log_end.rs`. The end of a log is refused under another account's key, for another device, or with its length changed. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |

## `sending` — what goes first when much is left to send (1)

| Test | What it proves |
| --- | --- |
| `photos_go_before_films_and_the_newest_first_in_each` | Films and files of 64 MiB or more wait for the others; in each the newest go first. Sabotaged (a film with the others): red. |

## `duplicates` and `origins` — the same content at several paths, and what is not the owner's own (5)

`src/duplicates.rs`, by the whole-file hash each entry records (PHONE-LIBRARY.md, part B).

| Test | What it proves |
|---|---|
| `the_same_content_at_two_paths_is_one_duplicate_and_the_oldest_is_kept` | Two paths with one hash are one group, the oldest first (the one to keep), and it frees one copy; a file of the same size and another hash is no duplicate. Sabotaged (single files kept as groups; the newest first): red. |
| `only_photos_films_and_recordings_go_all_at_once` | What one click may take is told by the ending of the name, case ignored; a licence, a logo, a note, a folder named like a photo or a name with no ending are not it, and go file by file. |
| `the_largest_gain_comes_first_and_empty_files_are_no_duplicates` | Groups come by the space they free, three copies free two, and empty files, which all share one hash, are left out. |
| `messaging_screenshots_and_downloads_are_told_from_the_camera_by_their_path` | WhatsApp, Telegram and Signal folders are forwarded media, a `Screenshots` folder or a `Screenshot` name a screenshot, `Download(s)` a download, case ignored; the camera's folder and a file merely named after an application are none. Sabotaged (the messaging row dropped): red. |
| `the_totals_count_each_origin_and_leave_out_the_owners_own` | One total per origin that has files, in a fixed order, the camera's photos counted in none. Sabotaged (the filter inverted): red. |


## `always` — folders and files kept on this machine whatever its limit (3)

| Test | What it proves |
| --- | --- |
| `a_folder_always_here_keeps_what_is_in_it_and_nothing_that_begins_like_it` | `Trip` keeps `Trip/a` and not `Trip-old/a`; what was kept below it is one with it, and it is taken out by its own name. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_folder_always_here_takes_back_what_was_freed_in_it` | A folder kept always takes the files freed in it off the list of freed files, and those alone. Sabotaged (`scripts/sabotage/always.json`): red. |
| `what_is_always_here_stays_so_under_its_new_name` | Renamed, a folder kept always is kept under its new name, with what was kept below it. Sabotaged (`scripts/sabotage/always.json`): red. |

## `made` — folders made here before any file is in them (1)

| Test | What it proves |
| --- | --- |
| `a_folder_made_here_goes_with_what_is_below_it_alone` | Renamed or taken out, a folder made here takes those made below it and not `Tripod` beside `Trip`; a name that climbs or that no machine can hold is refused. Sabotaged (`scripts/sabotage/outside.json`): red. |

## `kinds` — photo, film, document, by the ending of the name (1)

| Test | What it proves |
| --- | --- |
| `a_file_is_of_the_kind_its_name_ends_with` | The ending decides, case ignored; a name with none, or a folder that ends like a photo, is of no known kind. |

## `bursts` — shots a second apart, the largest kept (2)

| Test | What it proves |
|---|---|
| **`red_team_shots_a_second_apart_are_one_burst_the_largest_kept`** | Four shots of one folder within two seconds are one burst, the largest first; a photo five seconds later, the same second in another folder and a film are not in it. Sabotaged (`batch-2.json`): red. |
| **`red_team_two_shots_and_a_copied_folder_are_not_bursts`** | Two photos are a photo taken again, and a hundred sharing one second are a folder copied at once: neither is offered. Sabotaged (`batch-2.json`): red. |

## `albums` — albums of photos, and the favourites (1)

Two machines filling and deleting them apart: `albums` in `phone/`. Plan `scripts/sabotage/albums.json`.

| Test | What it proves |
| --- | --- |
| `a_name_is_kept_as_typed_whatever_a_path_may_hold` | An album is called what the person typed, `con`, `AC/DC 100%` and 200 emoji included (60 letters kept), in a path every system holds; a path nobody wrote so is no photo. Sabotaged (the name written as it is): red. |

## `gallery` — the photos and films, newest first and by month (8)

| Test | What it proves |
| --- | --- |
| `every_day_goes_to_a_date_and_back` | Each day from 1967 to 2134 is one date and that date is that day. |
| `a_name_that_says_another_day_wins_over_the_date_carried` | A photo restored or received again carries today's date: the day its name says (camera, Samsung, Pixel, WhatsApp, screenshot) is the one shown, and a name that says the same day leaves the hour carried. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `digits_that_are_no_day_change_nothing` | The 30th of February, a thirteenth month, nine digits, a folder named like a day or a date past any clock leave the date the file carries. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `a_pixel_names_its_photos_in_utc` | A Pixel's name is in UTC and any other's in the person's hour: late in the evening the two are not the same day. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `the_gallery_is_newest_first_and_counted_by_month` | Photos and films only, the newest first, the camera's numbers deciding within one second, and the months counted on the person's clock. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `the_memories_are_of_these_days_of_other_years` | The photos of the week around this day, one year ago or more, over the new year too and never a screenshot. Sabotaged (`scripts/sabotage/albums.json`: a week and a half; the screenshots): red. |
| **`red_team_only_the_moving_part_of_a_photo_leaves_the_list`** | An iPhone's photo that moves is a picture and a film of one name, one folder and one moment: one item of the gallery. A film of that name taken another day, in another folder, or as long as a film is still one. Sabotaged (`scripts/sabotage/photos-page.json`: the name alone; any length; the film left in the list): red. |
| **`red_team_the_film_of_a_photo_is_its_own_whatever_its_ending`** | The `.mp4` or `.m4v` Google gives beside a photo of the same name and moment is its film; one beside a drawing, or dated seconds later, is an item of its own. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |

## `search` — a file found by the words of its name (2)

| Test | What it proves |
| --- | --- |
| `accents_and_case_are_ignored_whatever_machine_spelled_them` | `ete` finds `Été` as Windows writes it and as a Mac does, `coeur` finds `Cœur`, and Chinese names are found as typed. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `every_word_in_any_order_the_names_before_the_folders` | Every word must be there, in any order; a file whose own name has them comes before one a folder's name helped, the newest first; nothing asked finds nothing. Sabotaged (`scripts/sabotage/photos.json`): red. |

## `part` — a part of a file, without the rest (`store/`) (1)

| Test | What it proves |
| --- | --- |
| `any_part_of_a_file_is_the_same_bytes_as_in_the_whole` | Reads across the edges of chunks, at the end and past it give the bytes of the whole file, so a frame of a film is drawn without the film. Sabotaged (`scripts/sabotage/photos.json`): red. |

## `rooms` — room given and taken, as the account's files say it (4)

| Test | What it proves |
| --- | --- |
| `room_given_twice_apart_reads_as_the_smaller_and_the_first_to_end` | Two machines that gave room apart to one account: the smaller, and the one that ends first. |
| **`red_team_a_long_list_of_sources_is_cut`** | At most eight accounts are taken room from, since a round dials the machines of each. Sabotaged (no bound): red. |
| **`red_team_room_ended_is_not_given_again_by_a_machine_that_did_not_know`** | Room ended on one machine while another raised it: it stays ended, and the most ever given is remembered. Sabotaged (the larger read): red. |
| **`red_team_an_account_named_as_a_windows_device_can_be_taken_room_from`** | An account called `con` is written behind a sign, so every system can hold the file. |

## `promises` — room promised to whoever shows a secret first, as the account's files say it (3)

`src/promises.rs`. Plan `scripts/sabotage/invite-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_one_invitation_used_twice_apart_gives_the_room_to_one`** | Two accounts showed one secret to two machines that did not see each other: in whatever order the files are read, the earlier has the room and the other none; taken back, nobody has. Sabotaged (`scripts/sabotage/invite-36.json`: the uses left in the order they came): red. |
| `an_invitation_used_by_somebody_given_room_already_gives_the_larger` | An account given room by name that uses an invitation has the larger of the two, on its terms, and not both. |
| **`red_team_the_word_saying_whom_an_invitation_is_for_is_a_path_every_machine_holds`** | Whatever a person types for whom an invitation is, a way out of the folder and a Windows device name among it, is written as a path every system holds, and reads back. Sabotaged (`scripts/sabotage/invite-36.json`: a slash kept): red. |

## `sharing` — a folder shared by two accounts: the agreements (5)

`src/sharing.rs`. Files of the account, one a share, as for rooms. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| `an_agreement_reads_as_it_was_written_and_its_last_word_stands` | What a side agreed to is read back whole on another machine of the account, a folder and a name with signs in them included, and the last word replaces the one before. |
| **`red_team_a_share_ended_on_one_machine_stands_on_none_whatever_another_said`** | Ended on one machine while another raised its rights: it has ended, and read only wins over editing. Sabotaged (the last one listed wins): red. |
| **`red_team_a_path_the_other_names_never_leaves_the_folder`** | `..`, an absolute path, a drive, a name no system holds, the account's own files: none of them is a path of the folder. Sabotaged (the joined path looked at alone): red. |
| **`red_team_the_account_itself_and_folders_within_shared_ones_are_not_shared`** | Not the root, not `.itsanas`, not a folder inside or around a shared one, not one that was received; the same folder to a second account is. Sabotaged (the same folder looked for only): red. |
| `an_id_is_read_back_and_nothing_else_is` | Thirty-two hexadecimal digits, and nothing else. |

## `rule` — which side of a path has the newer word (`sharing/`) (2)

`src/sharing/rule.rs`, a pure function of two histories. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_each_case_of_two_sides_apart_ends_as_it_should`** | The five cases by name, a file put back as it was, an edit against a delete, and a folder given to read. Sabotaged (a delete stands before an edit that did not know of it; the dates alone): red. |
| **`red_team_of_any_two_histories_one_side_takes_once_and_both_end_the_same`** | Every pair of histories of up to four steps over three contents and deletes: at most one side takes, once, both then say the same, and nothing moves after. |

## `past::tests` — what a path of a shared folder held before (`catalogue/`) (7)

`src/catalogue/past/tests.rs`. Read from the logs, for the shared folders alone. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_the_past_of_a_path_is_all_that_was_there_in_order`** | Edits, a delete, the trash and what came out of it, on two machines whose clocks differ: told in the order they were made. Sabotaged (the trash left out): red. |
| **`red_team_a_conflict_of_ones_own_is_settled_before_it_is_told`** | Two machines of one account edited apart: the conflict copy is not told under its own name, takes the one its content gives, and the same on both machines. Sabotaged (nothing settled): red. |
| **`red_team_what_is_kept_beside_is_the_newest_version_not_the_one_here`** | This machine has an old version and heard of the newer one another machine wrote: the copy kept beside is the newer. Sabotaged (the one here kept): red. |
| **`red_team_a_file_taken_out_of_the_trash_was_there_whatever_the_clocks_say`** | Put in the trash by one machine and taken out by another whose clock is behind, or in the same second, a file was deleted and put back in the history told. Out of order it was not, and of three accounts two had the third delete it and take it again at every session. Sabotaged (the dates alone; no order within a second): red. |
| **`red_team_a_file_the_account_says_is_over_does_not_stay_where_it_was_written`** | Two machines wrote a file apart, one that had not heard of the other deleted the one that kept the name, and the copy was deleted elsewhere: the machine that wrote the other deletes it too, once the logs say so, and never on logs that moved since they were read. It kept it, and nothing the other account sent was written over it. Sabotaged (left there; the logs not looked at again): red. |
| `the_folders_are_read_again_when_a_log_moved_and_only_then` | The same reading serves until a log moves. |
| **`red_team_two_machines_that_take_one_after_the_other_make_no_conflict`** | Two machines of an account take two versions of the other's file: the later is the file on both, with no copy beside. Sabotaged (each stamps its own version): red. |
| **`red_team_a_version_that_claims_what_this_account_never_wrote_hides_no_edit`** | An account that says it has seen what this machine will only write later does not make its next edit old. Sabotaged (believed): red. |
| **`red_team_only_the_content_said_is_written_and_never_over_a_newer_edit`** | Other bytes than the content said leave no file and no chunk; an edit made since the folder was read is not written over. Sabotaged (the content not looked at): red. |
| `what_was_here_is_kept_beside_once` | The version that gives way is kept beside the file, and the second time writes nothing. |

## `whole` — small files replaced whole (3)

| Test | What it proves |
| --- | --- |
| `a_sweep_takes_what_another_process_left_and_nothing_else` | A write cut short by another process is removed at the next start; a file of this process, or one somebody named alike, stays. |
| `many_files_are_written_whole_and_one_that_fails_is_said` | `replace_many` waits for the disk with eight files at a time: twenty are whole under their names, one whose place is taken makes the call fail, and nothing is left beside them. Sabotaged (`scripts/sabotage/audit-3-ship.json`: only the first share's answer read): red. |
| `a_directory_that_cannot_be_synced_is_no_failed_write` | A filesystem with no sync of a directory does not make a write that is in place read as failed; any other error still does. Sabotaged (`trash-records.json`): red. |

## `walk` — the last walk of the logs, kept (`catalogue/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_the_logs_are_walked_again_when_they_moved_and_only_then`** | A listing with nothing changed opens no segment; an entry written and not sealed, a segment sealed here and one of a sibling's are each in the next listing. Sabotaged (no walk kept; the kept one answered whatever the logs are): red both times. |
| **`red_team_a_large_account_is_read_once_a_question_and_not_kept_after`** | A listing over the bound is made at each ask; while a question holds it, once for each change of a log, what is written meanwhile is in it, the end of one question does not end another's, and nothing of it stays in memory after the last; the offers told are read in one walk. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| **`red_team_many_files_named_again_read_the_logs_once`** | Forty files named a second time, as an album shared does, read the logs once; two asked under one name are one file, and a name taken stays as it is. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_copy_is_of_the_newest_version_whatever_is_held_here`** | A file edited on another machine, whose log came before its content, is copied as it is now, not as this machine still holds it. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| **`red_team_a_path_reads_the_same_in_whatever_order_the_logs_come`** | Three histories of one path (an edit of the version that had won a conflict; a file written anew once the trace of its delete was gone; a delete of one of two edits made apart), by three devices in each of their six roles, read in every order: one version keeps the name and the same ones are set aside. Sabotaged (no contest, a version that one set aside had seen, the deletes forgotten): red. |

## `compared::tests` — do two machines show the same files (`catalogue/`) (3)

| Test | What it proves |
| --- | --- |
| **`red_team_two_machines_with_the_same_logs_say_the_same`** | Two machines that heard the same say the same of every file, whether its content came or not and whether a delete was applied or waits for the person; while one has something written that the other cannot know, there is nothing to compare. Sabotaged (`scripts/sabotage/compared.json`): red. |
| **`red_team_a_machine_that_shows_something_else_than_its_logs_is_found`** | A file one machine shows otherwise than the logs both have, or that no log names, is found, named, and laid to that machine. Sabotaged (`scripts/sabotage/compared.json`): red. |
| **`red_team_a_group_cut_short_names_no_file_it_did_not_reach`** | An answer that stops before the end of a group accuses no file that comes after. Sabotaged (`scripts/sabotage/compared.json`): red. |

## `leftovers::tests` — the conflict copies an older version left in no log (`catalogue/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_copies_no_log_names_are_let_go_of_when_their_file_holds_the_same`** | Two machines with copies alike their files, in their index and in no log, as a version before 0.1.34 left them, and a third that lists: each lets go of its own in one go, writes nothing in its log, and the three then say the same. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_copy_whose_content_is_nowhere_else_becomes_a_file_of_every_machine`** | The copy of a file since deleted, edited over the other version, or put in the trash is never let go of: both machines that have it name it at once, the third lists it, and the next day changes nothing. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_the_copy_of_an_earlier_version_goes_with_the_edit_of_its_file`** | Two versions alike, then edited: the copy of the first goes. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_no_copy_is_judged_by_a_log_cut_short`** | While a device signed more of its log than is here, no copy is touched; it is looked at again within the hour. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_copies_that_cannot_be_named_from_here_hold_up_no_other`** | Two thousand copies whose content is on another machine fill no batch: the one after them is settled at once. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_machine_that_holds_the_copy_alone_keeps_the_content`** | A machine that has the copy and not its file has the file afterwards, from the same chunks. Sabotaged (`scripts/sabotage/core-36.json`): red. |

## `rewind` — a folder as it was at a time (`catalogue/`) (6)

| Test | What it proves |
| --- | --- |
| **`red_team_what_one_machine_did_is_undone_and_nothing_of_the_others`** | A machine rewrites and deletes files and dates it all earlier: what came of its log since is undone, edits and deletes, and what another machine wrote after it, or beside it, stays. Sabotaged (`scripts/sabotage/by-machine-39.json`): red. |
| **`red_team_weeks_of_work_heard_at_once_were_not_done_at_once`** | How close together the files of a log were written is read from its dates, and none counts as written before the rest of that log came here. Sabotaged (`scripts/sabotage/by-machine-39.json`): red. |
| **`red_team_a_folder_goes_back_whole_and_forward_again`** | Whatever became of the files of a folder (edited, deleted, moved, added, in the trash then or now), it is as it was at the time asked, dates included, and nothing outside it moved; going back to just before undoes that. Sabotaged (`scripts/sabotage/rewind.json`): red. |
| **`red_team_a_version_whose_content_is_gone_is_not_written_back`** | A file whose content of then nobody here holds is left as it is and said, never written as a file that opens nowhere. Sabotaged (`scripts/sabotage/rewind.json`): red. |
| **`red_team_a_move_half_undone_is_undone_by_the_next_call`** | Cut once the old names are back, going on takes the new ones away all the same. Sabotaged (a file written again since is not counted as gone) |
| **`red_team_an_edit_not_applied_here_yet_is_seen_to_have_changed`** | An edit made on another machine, here in its log and not applied yet, is a change. Sabotaged (the newer version of the log is not looked at) |

## `taking_over` — a new device takes over the store of the one it replaces (`catalogue/`) (6)

`src/catalogue/taking_over.rs`, behind "I forgot my passphrase".

| Test | What it proves |
|---|---|
| **`red_team_what_a_replaced_device_wrote_is_said_again_by_the_new_one`** | A photo the old device had sent to a host is in the listing of a machine that reads the new device's log alone. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_what_only_the_replaced_device_held_comes_whole_or_stays_counted`** | With no room, the files nobody else holds are counted and stay; with room they come whole, a delete not sent yet stays one, and doing it again takes nothing back over an edit. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_the_store_of_another_account_is_not_taken_over`** | A store whose log is another account's is refused and nothing comes of it. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_file_left_in_the_old_store_and_renamed_since_still_comes`** | A file with no room to come is renamed in the account: it still counts as left, and comes at its new name once there is room. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_what_the_replaced_device_protected_is_protected_here`** | A file deleted elsewhere and protected by the old device counts as left with no room, is protected here with room, and is brought back whole; the old device's own rules are this one's, unless they were taken away since. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_delete_sealed_before_the_keys_were_replaced_is_said_again`** | A delete in the old log is in the new device's: a machine that reads that one alone lists the file no more. Said once. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
## `dating` — the date of a file learnt after it came (`catalogue/`) (1)

| Test | What it proves |
|---|---|
| **`red_team_a_file_held_elsewhere_gets_its_date_and_stays_there`** | A photo whose content is on another machine alone gets its date and its folder, and is still said to be there; a name already taken keeps its own file. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |

## `private::tests` — private folders in the store (`catalogue/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_private_folder_is_in_no_ordinary_listing`** | A folder, its lock and its files are in no listing, search or count of the account; asked for by name, they are what was put there. |
| **`red_team_a_file_moved_in_while_its_folder_was_deleted_is_still_shown`** | Deleted on one machine while another put a file in: the folder is said to be there, with its file, to be deleted again. Sabotaged (`scripts/sabotage/private-2-store.json`): red. |
| **`red_team_only_files_of_private_folders_are_touched_here`** | A rename, a delete or a write that names an ordinary file, or another folder, does nothing; a private file is never written over. Sabotaged (`scripts/sabotage/private-2-store.json`): red. |
| **`red_team_a_file_moved_in_cannot_be_brought_back`** | What a file was before it went in is not in its versions, in what changed, nor in the folder as it was at a date. Sabotaged (`scripts/sabotage/private-2-store.json`): red. |
| **`red_team_an_edit_arriving_while_a_file_is_sealed_is_kept`** | A file edited while its old content was being sealed stays where it is, with its whole history. Sabotaged (`scripts/sabotage/private-2-store.json`): red. |

## `apart` — what a file was before it went private (`catalogue/`) (4)

| Test | What it checks |
| --- | --- |
| **`red_team_nothing_a_file_was_before_it_went_private_is_given_to_anybody`** | The chunks of every version up to the move are offered to nobody, while what another file holds stays live. Sabotaged (`private-2-store.json`): red. |
| **`red_team_a_chunk_a_file_names_again_is_there_and_live`** | A chunk set apart that a file names again, made here or listed, is served and counted as before. Sabotaged (`private-2-store.json`): red. |
| **`red_team_a_new_file_of_the_same_name_is_not_set_apart_when_it_is_deleted`** | A file made later under the same name is another: deleted, it keeps its history. Sabotaged (`private-2-store.json`): red. |
| **`red_team_what_is_destroyed_leaves_no_byte_on_the_disk`** | Destroyed, none of the old bytes is in the store or in the vault, and the rest of the store is whole. Sabotaged (`private-2-store.json`): red. |
| **`red_team_nothing_is_destroyed_that_a_version_not_taken_yet_is_made_of`** | What another machine wrote again, listed here and not taken yet, is not destroyed with the old copies of a private folder; and nothing is, while a log of the account is not whole here. Sabotaged (`scripts/sabotage/attack-store.json`): red. |
| `what_a_listed_file_is_made_of_is_never_set_apart_even_for_a_moment` | What a file listed here and held elsewhere is made of is not set apart and taken back in the same round. Sabotaged (`scripts/sabotage/private-2-store.json`): red. |

## `activity` — which machine changed what, and when (`catalogue/`) (2)

| Test | What it proves |
| --- | --- |
| `a_change_is_told_by_what_was_there_before` | Added, edited, trashed, restored, deleted, added anew: each said once, by the machine that did it first; a file written again as it was is no change. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `a_move_and_the_end_of_the_trash_are_one_line_each` | A move is one line that names both paths, whichever half comes first, twice moved is two, and two machines apart moved nothing; a wait in the trash that ends is a delete, not a file restored. Sabotaged (`scripts/sabotage/photos-page.json`): red. |

## `peers` — what a replay may mark as applied (`store/`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_release_under_way_when_a_replay_starts_voids_its_mark`** | A replay begun while a file is being let go of saw it still here; its mark changes nothing, so the file stays in the next replay. Sabotaged (the release counted before it is written): red. |

## `reading` — a long log on its way (`store/`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_the_rest_of_a_log_is_awaited_and_not_for_ever`** | What is missing of a log said longer is waited for until it comes, or an hour after the last segment came, whatever the clock did; the listing says it is partial and names the device; a machine off the roster is not waited for. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |

## `conflict` — where versions made apart go (3)

| Test | What it proves |
| --- | --- |
| **`red_team_versions_alike_are_one_file_in_whatever_order_they_come`** | Two versions of one content beside a third are two files in the six orders they can be met in, the one file at a version that has seen both; an edit of it is told from it. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| `a_copy_of_this_accounts_is_known_by_its_name_and_a_shared_one_is_not` | A name that ends a version of this account is told from the one two accounts give a file both edited, and from a name a person typed. |
| **`red_team_the_copy_of_a_file_with_a_long_name_has_a_name_that_fits`** | The copy of a file whose name is as long as a name may be has a name every machine takes, tells which file it is of, and is the one an older version's too long name is read as. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `write` — a file and what the log says of it (`store/`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_file_the_log_does_not_name_is_not_here_either`** | A write, a delete, a rename or a version brought back that the log refuses changes nothing in the index: both go in one transaction (`store/write.rs`). Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `set_aside` — what a write comes after (`store/`) (2)

`src/store/set_aside.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_write_cut_short_still_comes_after_what_was_set_aside`** | A delete that failed after reading the versions set aside, and is tried again, still comes after them, so none takes the name back. Sabotaged: red. |
| **`red_team_a_copy_whose_name_was_cut_is_known_for_its_files`** | The copy of a file with a long name, once edited, settles the version it was made of, as for a short name. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `trash` — the record every delete on a machine goes through (5)

| Test | What it proves |
|---|---|
| **`red_team_files_freed_at_once_all_stay_freed`** | Eight threads free files and keep others at once: every freed file stays in the record. The freed, protected and noted-trash records share the trash's one edit at a time. Sabotaged (no turn in `freed::add`): red. |
| **`red_team_records_written_at_once_all_land`** | Eight threads put files in the trash and set its days at once: no write fails and no put is lost. Each write has a temporary name of its own and an edit of the record is one at a time (phone e2e: two calls renaming one temporary file, the second found nothing). Sabotaged (one shared temporary name; no turn): red. |
| **`red_team_a_line_nothing_proves_is_never_due`** | A line of the trash record with no proof, or with its date changed, is shown and never due until it is given a proof; a put or a restore keeps the proof of the others. Sabotaged (a proof that leaves the date out): red. |
| `a_trashed_file_comes_due_after_its_days_and_not_before` | A delete waits for its delay, and then happens: earlier loses a file the person could still want, never keeps taking their space. |
| `a_restored_file_never_comes_due` | Restoring cancels the delete: otherwise a file brought back would vanish when the delay ran out. |
| `the_wait_is_thirty_days_until_a_person_sets_it_and_stays_in_bounds` | Thirty days by default; zero is kept as "off", not turned into one; a wait past `MAX_DAYS` is cut to it; a path with a line break is refused rather than trashing another file. |

## `database` — a file that was not closed cleanly (2)

| Test | What it proves |
| --- | --- |
| `a_database_not_closed_cleanly_says_so_once_when_it_is_checked` | A redb file that was not closed cleanly is repaired on open, and this is said in one line. |
| **`red_team_a_database_the_disk_failed_is_named_until_it_is_opened_again`** | redb uses no file again once one write of it failed, room or not. The database is named as failed until it is opened again, and then has all that was committed. Sabotaged (note no failure) (`scripts/sabotage/audit-4-core.json`): red. |

## `countries` — the countries copies may be in, as the account chose (4)

| Test | What it proves |
| --- | --- |
| **`red_team_two_choices_of_countries_allow_only_what_both_do`** | Two machines that chose at once leave what both allow; "anywhere" beside a list is the list; two lists with nothing in common, or a word of a later version, allow nobody. Sabotaged (`scripts/sabotage/countries.json`: what either does): red. |
| **`red_team_the_fence_keeps_out_who_said_nothing_and_shuts_when_damaged`** | Only a host that said an allowed country is let in; one that said nothing or was not asked about stays out, and a damaged record lets nobody in. It is asked again after six hours. Sabotaged (`scripts/sabotage/countries.json`: a host nobody asked about let in; a damaged record is no fence): red. |
| `any_choice_of_countries_is_a_path_and_reads_back` | Every choice, from none to all countries, is written as a name every disk takes and reads back the same. |
| **`red_team_the_country_of_a_host_is_believed_as_far_as_the_account_says`** | One that says nothing, one that says it and is not seen, one seen elsewhere and one seen there: each is let in at the levels that allow it and no other. Sabotaged (`scripts/sabotage/countries.json`): red. |

# `itsanas-store` — a whole store in packs (`tests/packs.rs`) (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_new_store_starts_in_packs_and_an_old_one_keeps_its_blob_files`** | A store with nothing in it yet opens in pack files, the default since 2026-11-17; one with a blob shard opens in blob files, so its chunks are found. Sabotaged (new stores in blob files): red. |
| `a_store_in_packs_writes_reads_checks_collects_and_reopens_with_no_file_per_chunk` | Through the real `Store`: write, remove, garbage-collect, deep integrity check and reopen all work on a store created in packs, and no blob file is written. |
| `red_team_a_store_converted_to_packs_keeps_every_file_and_survives_a_crash_at_each_step` | A store in blob files converted by `BlobStore::convert_to_packs`: a half-made staging directory never switches the layout, the converted store reopens in packs with every file, and blob files left by a crash after the rename are cleared by the next call. Sabotage: skipping the copy turns it red. |

---

# `itsanas-store` — keyed chunking (`tests/keyed_chunking.rs`) (3)

Chk-PHTE of Truong, Merz, Scarlata, Gunther and Paterson, "Breaking and Fixing
Content-Defined Chunking" (CCS 2025, ePrint 2025/558): the cut points are a
keyed function of the bytes, so a host cannot compute the sizes of a file it
holds a copy of.

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_cannot_recognise_a_file_by_its_chunk_sizes`** | A host with a candidate copy cuts it with the public chunker and compares sizes with the account's chunks: fewer than one in ten sizes match. Two accounts cut the same file differently, two devices of one account identically (deduplication kept). Sabotaged by a store that does not key its chunker, and by a chunking key not derived from the master: red. Ceilings (paper section 5): equal chunks stay equal, total length stays visible. |
| `keyed_chunks_keep_the_configured_bounds` | Keyed chunks stay between the minimum and maximum size, and their average stays within a factor of two of the target, so keying did not wreck the chunk-size economics. |
| `keyed_streaming_and_slicing_agree_on_every_boundary` | A file cut as a stream and as a slice has the same boundaries, so a file imported by one path deduplicates against itself imported by the other. |
| **`red_team_a_very_large_file_is_cut_coarse_past_the_threshold_only`** | A file's list of chunks is one log entry, and an entry travels in one frame. Past `COARSE_FROM` every chunk but the last is at least half the maximum, before it every cut is where it was, and the stream and the slice agree. Sabotaged (`backlog.json`): red. |

---

# `itsanas-store` — integration tests (64)

Full path from plaintext to disk and back. `tests/store/`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_rename_over_a_file_never_logs_its_delete`** | A file not here renamed onto one that is: the log deletes the old name only, and the listing shows the new content as not here. The replaced name was logged as deleted first, and a stop before the next step had every machine delete it. Sabotaged (deleted first; or its old content left showing): red. |
| `a_loss_sweep_over_a_healthy_disk_writes_nothing` | `missing_locally`, run every round, over a store whose blobs are all there: the index file is unchanged. It committed once per chunk it looked at (four of an idle round's eleven commits); now it settles in one transaction, or none. Sabotaged (`settle_losses` always writing): red. |
| **`alices_entire_corpus_round_trips_byte_identical`** | M2 exit criterion. Every fixture file survives chunking, sealing, storage and reassembly unchanged. |
| **`no_users_plaintext_ever_touches_the_disk`** | M2 exit criterion, and the single most important property in the project. Both canaries are scanned against both stores — a user's own store must not leak their plaintext either, because that laptop can be stolen. Includes a vacuity check proving the canary really is in the plaintext, so the scan cannot pass by scanning nothing. |
| **`an_insertion_at_the_start_of_a_large_file_reuses_almost_every_chunk`** | M2 exit criterion, end to end through the real store. |
| **`red_team_a_machine_silent_past_a_week_is_named_resting_the_most_silent_first`** | `Store::dormant_members`: members of the roster not heard from within `LIVE_FOR`, never heard first, then the oldest contact; not this machine, not one heard from yesterday. What `status` names as resting, so a key in a drawer reads as what it is rather than as copies lost (§8 0e step 4). Sabotaged (`<` for `>`): red. |
| **`two_users_storing_the_same_document_produce_unrelated_chunk_ids`** | Two users storing byte-identical content get disjoint addresses. If addresses were plain content hashes a host could correlate users and confirm guessed files. |
| **`one_users_store_cannot_be_opened_with_another_users_keys`** | Sealing is bound to the owner, not merely to the directory. |
| **`red_team_a_write_past_the_budget_leaves_no_chunk_no_entry_and_no_log`** | A 1 MiB file offered to an account with 344 KiB left, through `write_file`, so nothing asks its size first and the refusal can only come part-way through the stream -- after chunks were sealed and stored. It must be refused with the account, the limit and the total it would have reached, and leave no blob, no index entry and no log entry behind. A folder pass retries a refused file every round, so debris here is a disk filling with the first part of the same file again and again. Sabotaged twice: without the in-stream check the file is accepted; without the clean-up the blobs stay. (HANDOVER §8 0n.) |
| **`red_team_a_write_past_the_disk_room_is_refused_and_leaves_nothing`** | The account may have room while the disk has not: what this machine's pledge still owes is space promised to others. A 1 MiB write against a 300 KiB local ceiling (100 KiB already held) is refused as `DiskFull` with the numbers and leaves no chunk and no index entry; a 100 KiB write inside it succeeds, so a store that refuses everything cannot pass. Sabotaged (the disk check never fires): red. (HANDOVER §8 1b.) |
| **`red_team_a_pull_charges_the_folder_copy_too`** | A pull writes the file twice when a folder is synced: the store's chunks and the folder's plaintext. The ceiling charged one, so a pull of X under a room of X put 2X on the disk. With the folder on the home's volume a 100 KiB pull under 100 KiB of room is refused and 50 KiB fits; bytes pulled since the budget was set count twice too (25 here + 25 fits, + 26 does not); with the folder on another volume, its free space bounds the pull. Sabotaged twice (charged once; other volume ignored): red. |
| **`red_team_many_small_writes_cannot_pass_the_disk_ceiling_together`** | The disk bound is a ceiling on the account's local bytes, not a room each write is checked against alone: a folder pass imports many files after one `bound_writes`, and the first version let a hundred 1 GB files into 10 GB of room (found by the `itsanas-redteam` agent before merge). Five 100 KiB files against 300 KiB: three fit, the fourth is refused; an edit in place is charged its growth. Sabotaged (per-write room again): red. |
| **`a_write_inside_the_budget_succeeds_and_an_edit_is_charged_only_its_growth`** | Keeps the test above from passing on a store that refuses everything, and pins what is charged: growing a 600 KiB file to 700 KiB in a 1 MiB account succeeds (the old version is not counted twice), 400 KiB more is refused naming 700 KiB held, and deleting the file makes the room back. Sabotaged on the replaced-size subtraction and on the cached-total adjustments of `put_file` and `remove_file`. `release_file`'s adjustment is the same line as `remove_file`'s and was broken with it; no test isolates it. |
| **`red_team_what_the_account_holds_elsewhere_counts_against_it`** | A phone keeping 2 GB of a 40 GB account holds 2 GB locally. Counting only that would let it write 38 GB past what the account may hold: bytes known only from other devices' logs count too. |
| **`the_published_test_identities_are_refused_by_the_normal_constructor`** | The claim README.md and SECURITY.md both make. Before this test the ban-list function was defined, exported, and called by nothing. |
| **`red_team_a_held_store_says_so_before_anybody_is_asked_for_a_key`** | `itsanas status` prints the daemon's snapshot when the store is locked -- the normal state of a working machine. It used to reach that arm through an open that resolves the passphrase *first*, so on the laptop the command answered "no terminal to prompt on": it demanded the keystore secret in order to print a plaintext file lying beside it. If the probe regresses, the owner of a running node cannot ask whether their data is safe without unsealing their keys, and `MVP.md` test L cannot pass. |
| **`a_chunk_served_under_the_wrong_address_does_not_decrypt`** | The substitution attack, with two genuine chunks from the same user. |
| **`a_corrupted_blob_is_detected_and_never_returned_as_content`** | A flipped bit in stored ciphertext surfaces as an error, not as data. |
| **`red_team_a_chunk_this_disk_spoilt_is_a_loss_until_a_good_one_comes`** | A chunk whose bytes went bad on this disk stops counting as present the first time it is read, in packs and in files alike; it is queued as a loss, and a good copy takes its place. Sabotaged (keep the row of a chunk that does not open) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_every_spoilt_chunk_of_a_file_is_found_and_replaced`** | `doctor --deep` finds every spoilt chunk of a file, not the first; a good copy that arrives replaces bytes still here by their name; the file saved again opens. Sabotaged (stop at the first; keep the bytes that are here) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_store_under_the_wrong_key_loses_nothing`** | Opened with the keys of another account, nothing opens, and nothing is let go of. Sabotaged (drop what does not open whatever the key) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_a_power_cut_left_half_written_is_not_taken_for_present`** | The chunks a crash left without a row are each opened once at the next start: one half written, with zeros or with what the disk had there, is not taken for present, and the file saved again is stored. Sabotaged (look at none of them) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_waits_for_a_machine_that_is_gone_is_sealed_in_the_end`** | A change that waits for this machine's log to be compared is sealed an hour after it was made once another machine was met, and three days after where this machine is known to have signed more; with nobody met its age does not count. Sabotaged (wait for ever) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_machine_that_meets_nobody_goes_on_after_a_day`** | A store that knows other machines and meets none seals nothing and empties no trash for 24 hours from its first start, counted over restarts, then does both at every start. Compared since, it is held for a day again; a disk seen to have been put back waits longer. Sabotaged (hold again at each start; keep the date once compared) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_an_end_only_named_holds_the_log_for_days_and_once`** | A machine of the account that names an end unknown here holds the log three days, for whoever can show that end and is off; the same one does not hold it again, after a restart either. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_a_wait_dated_by_a_clock_that_was_wrong_begins_again`** | A wait dated from before the clock was set, or in the future, begins again at the next start. Sabotaged (go by the date as it is) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_withdrawn_machine_is_not_waited_for_on_a_disk_put_back`** | On a disk put back, every member was heard and a withdrawn machine is still recorded as holding pieces: the log goes on. Sabotaged (wait for all who hold something) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_version_that_counts_this_machine_ahead_ends_no_file`** | A machine that holds the account's key writes a version, or a delete, that names a number of this one still to come: the next edit made here is newer, and is applied on every machine. Sabotaged (`attack-store.json`): red. |
| **`a_deleted_blob_is_reported_rather_than_silently_returning_short_data`** | A missing chunk fails the read instead of returning a truncated file. |
| **`garbage_collection_honours_the_grace_period`** | Nothing is deleted inside the grace window — a peer may still be fetching it — and everything is once the window passes. |
| **`deleting_one_of_two_identical_files_keeps_the_other_readable`** | GC with shared chunks does not destroy live data. |
| **`unsealed_writes_survive_a_restart_and_are_announced_afterwards`** | Simulates a power cut between a write and the next flush. The entry is not lost, so the peer still learns the file exists. |
| **`every_write_is_announced_in_the_log_exactly_once`** | Sequence numbers are dense from 1, and a second flush re-emits nothing — so a peer never replays an entry twice. |
| **`red_team_a_large_batch_is_sealed_in_segments_a_frame_can_carry`** | Eleven megabytes of entries, some twenty gigabytes of files added at once, were one segment no machine could be sent, and the chain waited behind it. They are several, each within `SEGMENT_FILL`, linked, with no entry lost and none sealed twice. Sabotaged (`backlog.json`): red. |
| **`the_segment_chain_links_up_across_many_flushes`** | Five flushes produce a chain with no gaps and non-overlapping sequence ranges. |
| **`red_team_flushes_at_the_same_moment_seal_each_entry_once`** | Four threads write then flush together: every flush succeeds, the chain validates and each entry is sealed once; sealed twice, every other machine refuses the log for good. Sabotaged (no lock over the flush): red. |
| **`red_team_a_store_with_a_twin_changes_nothing_at_all`** | A rename, a version brought back, a protected file restored and a delete of a file not held here all refuse on a store whose identity runs elsewhere too, and leave the index and the log as they were. Sabotaged (each without its check): red. |
| `identical_files_stored_twice_occupy_one_copy_on_disk` | Deduplication measured in bytes on disk, not merely in chunk ids. |
| `overwriting_a_file_eventually_reclaims_the_bytes_it_stopped_using` | 1 MiB overwritten by 1 KiB drops below a tenth of the original size after GC. |
| `a_store_reopens_with_everything_intact` | Everything survives a restart, and the reopened store reports healthy. |
| `a_healthy_store_reports_healthy` | The integrity check does not cry wolf on a good store, and writing files leaves no orphan blobs. |
| `the_store_rejects_paths_that_would_escape_the_sync_root` | Path validation is wired into the store, not merely available. |
| `a_file_larger_than_one_chunk_uses_several_and_still_verifies` | Multi-chunk files reassemble and hash correctly. |
| `an_empty_file_is_stored_and_distinguishable_from_a_missing_one` | Zero chunks is a valid file, distinct from absence. |
| `a_non_default_chunker_still_round_trips` | The tuning knob does not produce unreadable data. |
| `a_refused_write_does_not_remove_a_chunk_repair_brought_back_meanwhile` | After a `write_stream` refused by its budget that shares a lost chunk with another file, and an `accept_chunk` of that chunk while the stream is paused, the chunk is still stored or still queued as lost and the other file reads back intact: `accept_chunk` takes the store's write lock. |
| **`red_team_a_mass_delete_writes_one_segment_and_keeps_the_listing_complete`** | Putting many files in the trash at once seals one segment, and the listing still shows every file left. Sabotaged (`flush_segment` inside the loop of `trash::delete_many`): red. |
| **`red_team_an_edit_outlives_a_delete_made_where_the_file_was_only_listed`** | A file deleted on a machine that lists it without holding it goes in the trash at the version listed, so an edit made elsewhere meanwhile takes it out. The trash held no version for it: the edit was hidden everywhere, and deleted with it thirty days later. Sabotaged (the version read from what is held): red. |
| **`red_team_a_machine_behind_on_a_file_leaves_it_in_the_trash`** | A machine that holds an older version than the one deleted, or has read only the start of a log, took that older version for an edit made since, and the deleted file came back on every machine. It is now told from the logs, once they name the version deleted. Sabotaged (compared with what is held; the version deleted not looked for): red. |

---
| **`red_team_a_node_does_not_tell_its_own_account_it_holds_what_its_disk_lost`** | Found by Rodin on the 4c plan: a machine answers its own account's summary from its index, so a Pi whose disk lost a blob kept agreeing with the laptop, which re-stamped it as a copy. `Store::check_disk` records the loss and `held_summary` leaves it out, while `chunk_summary` -- the set this node wants held -- keeps it. Sabotaged by counting losses in `held_summary`. |
| **`red_team_each_holder_is_counted_by_the_rule_status_uses`** | `held_by_each` lists every machine recorded as holding this account's chunks with its count, from the per-device totals (no scan of the records), and calls its copies counted by the rule `status` uses: heard within 14 days, not draining, not paused. A silent machine and a draining one are listed and not counted. Sabotaged (every holder counted): red. |
| **`red_team_a_file_s_holders_count_each_chunk_once`** | Of one file, `holders_of_chunks` gives its distinct chunks and how many each machine holds: a chunk the file uses twice counts once, so no machine is shown holding more of a file than the file has. Sabotaged (no deduplication): red. |

# `itsanas-sync` — unit tests (13)

## `conflict` — deciding who keeps the original path (10)

| Test | What it proves |
| --- | --- |
| **`the_winner_is_the_same_whichever_side_asks`** | The rule is antisymmetric. If it were not, both devices would each believe they won, both would write to the original path, and they would overwrite each other forever. |
| **`the_higher_device_id_wins_regardless_of_write_count`** | A device that has written a thousand times does not thereby beat one that wrote twice — the outcome must not depend on unrelated activity elsewhere. |
| **`the_order_is_total_so_no_pair_is_ever_undecided`** | Strict and antisymmetric across every pair, including a version against itself. |
| **`the_marker_goes_before_the_extension`** | `report.pdf` → `report.conflict-….pdf`, not `report.pdf.conflict`, which Windows would associate with nothing. |
| **`a_dotfile_keeps_its_leading_dot`** | `.bashrc` does not become `.conflict-….bashrc`, which would be a different, no-longer-hidden file. |
| **`only_the_final_component_is_examined_for_an_extension`** | A directory called `my.files` does not swallow the marker. |
| **`two_different_devices_produce_two_different_siblings`** | Three-way conflicts are rare but real; two losers colliding on one sibling path would destroy one of them. |
| **`the_sibling_path_is_a_valid_logical_path`** | The generated name survives the store's own path validation — it is about to be written to a real store. |
| `a_file_with_no_extension_gets_the_marker_appended` | Extension-less names are handled. |
| `a_multi_dot_name_splits_on_the_last_dot` | `archive.tar.gz` splits sensibly. |

## `engine` — sync reporting (3)

| Test | What it proves |
| --- | --- |
| `a_report_counts_every_outcome_kind` | Each of the seven outcomes is tallied, a file with no room counts as deferred as well as `no_room`, and a deferred operation asks for another round. |
| **`a_quiet_round_reports_no_work_and_no_retry`** | A round that only recognised things it already knew reports no progress. If it reported progress, the settle loop would never terminate. |
| `a_report_names_the_first_refused_devices_and_counts_them_all` | Five refused devices: all five counted, the first `REFUSED_DEVICES_NAMED` (3) named. A device key is free, so naming every one would let a host set the length of the owner's sync line. And `absorb` leaves the refused set to `note_refused`: two reports that each refused the same stranger summed to "2 device chain(s) ... and 1 more" of a device that is not there. Sabotaged (every device named; the refused counts summed in `absorb`): red. |

---

# `itsanas-sync` — deletes between machines with different rules (13)

Two machines of one account, each with its own rules (HANDOVER §8 13): the
account's trash, Protect, and rules every machine reads alike.

| Test | What it proves |
|---|---|
| **`red_team_a_file_trashed_on_one_machine_is_restored_from_another`** | A file the phone puts in the account's trash is in the computer's trash list and still a file of the account; a restore on the computer takes it out of the phone's trash too. Sabotaged (no marker written): red. |
| **`red_team_an_edit_made_elsewhere_takes_a_trashed_file_out_of_the_trash`** | The account trash's marker keeps the version deleted (`device@date.size`); a file edited on another machine before the delay ran out is a newer file, taken out of the trash each round before the purge (`deletion::untrash_edited`), and a file nobody touched stays in. Before, the purge deleted the edit. Sabotaged (no edit found): red. |
| **`red_team_a_direct_delete_elsewhere_is_kept_by_a_machine_that_protects`** | A file the phone deletes outright is kept by the computer, which protects by default; publishing it again brings it back on the phone. Sabotaged (nothing protected): red. |
| **`red_team_a_file_restored_then_deleted_outright_is_protected_before_the_next_note`** | A machine that downloads nothing reads the trash it last noted. A file restored elsewhere stayed in that note until the next one, so an outright delete before it read as the trash being emptied and was let go. A marker leaving while its file stays is a restore (a purge takes the file first): the path leaves the note at once, and the delete is protected. Sabotaged (the note left alone): red. |
| **`red_team_the_noted_trash_is_written_only_when_it_changes`** | The trash noted next to the store was written again at every look of the loop, every two seconds, with two syncs of the disk. Noted as it was, the file keeps its date; changed, emptied or gone, it is written. Sabotaged both ways (`idle-writes.json`): red. |
| **`red_team_a_machine_without_the_marker_still_keeps_nothing_emptied_from_the_trash`** | A machine whose index holds no trash marker (a phone that downloads nothing) reads its noted trash: a delete that emptied the trash is not kept for days there (§8 13). Sabotaged (the noted trash dropped from `deletion::protect`): red. |
| **`red_team_nothing_is_protected_out_of_the_trash_or_on_a_machine_that_applies`** | A file deleted out of the account's trash had its days already and is kept by nobody; a machine set to apply keeps nothing. Sabotaged (the trash check dropped): red. |
| **`red_team_how_long_traces_are_kept_is_one_choice_for_the_whole_account`** | One machine forgetting traces earlier is enough for a machine that was off to bring a deleted file back through it, so the choice is the account's: set on the phone, the computer reads it; two set apart read as the one that keeps more on both. Sabotaged (the least protective read): red. |
| **`red_team_traces_go_after_their_days_once_a_day_and_never_when_kept_for_ever`** | `traces::sweep`: nothing goes while the account keeps traces for ever; once the choice is shorter, the old traces go; a second sweep the same day walks nothing. Sabotaged (sweeping whatever the last sweep; sweeping under `never`): red each. |
| **`red_team_rules_are_read_alike_everywhere_and_a_tie_keeps_more`** | A machine's own rules reach the other machine without changing its rules; two account defaults written apart settle, on both machines, on the one that keeps more. Sabotaged (the looser one taken): red. |
| **`red_team_an_unreadable_protected_record_stops_gc_and_is_not_overwritten`** | When the protected record exists but cannot be decoded, `collect_garbage` returns an error and the protected file's chunks stay, and `deletion::protect` returns an error and leaves the record's bytes as they were. |
| **`red_team_a_delete_read_again_leaves_the_copy_kept_as_it_was`** | A delete read again, a log replayed from its start, after the file was written anew neither lists the live file as deleted nor takes the place of the copy kept. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |
| **`red_team_a_file_put_back_outlives_the_purge_of_a_machine_that_was_off`** | A machine off since before a file was put back from the trash deletes it on its day, before it hears of anything: the file stays, on every machine. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| **`red_team_a_file_gone_into_a_private_folder_is_not_kept_in_clear_elsewhere`** | A machine that protects what others delete keeps no readable copy of a file that went into a private folder, and lists no name of it. Sabotaged (`scripts/sabotage/private-4-elsewhere.json`): red. |

---

# `itsanas-sync` — a replay from nothing (4)

A device that replays an account's log with nothing of its own: a restore, a
new phone, a replacement disk. `tests/replay.rs`.

| Test | What it proves |
|---|---|
| `a_replay_applies_the_last_operation_of_each_path_and_fetches_nothing_older` | A file edited twice and a file deleted, replayed after the writer collected the old chunks: the device ends on the last version and without the deleted file in one round, asks no host for a chunk only a superseded or deleted version named, and does not read as needing another round. Sabotaged (every entry applied in log order): red, two old chunks asked and deferred. |
| `a_chunk_that_came_back_as_noise_is_asked_for_once_a_round_not_once_a_file` | A chunk five files share, served as bytes that are not it: fetched once in the round, not once per file (a chunk-sized download each). Sabotaged (no once-per-address memory): red. |
| `a_version_another_machine_superseded_is_not_fetched_by_a_replay` | The same across machines: a version the laptop wrote and the phone edited after it is not fetched by a third machine replaying the log, the laptop's chain read first. Sabotaged as above: red. |

---

# `itsanas-sync` — convergence tests (44)

The M3 exit criteria. Real stores, real chunking, real sealing, real signatures;
only the network is simulated. Nothing uses randomness or wall-clock time, so a
failure reproduces exactly. `tests/convergence/`, one module per family of scenarios.

| Test | What it proves |
| --- | --- |
| **`red_team_a_file_saved_while_a_round_fetches_is_not_overwritten`** | Every chunk a round fetches finds two files saved again, one new here and one in conflict: both saves are still there, the round says it is not finished, and the next one keeps both versions of each. The round put its own over the save, with no copy. A delete decided on an older version takes nothing either. Sabotaged (no version compared): red. |
| **`red_team_two_machines_deleting_the_same_file_apart_still_settle`** | Two machines delete one file apart and a third hears of both: each trace replaced the other, the third swapped between them every round, and the account never settled (found 2026-11-24). The two are now one trace, the union of what both deletes saw, dated and signed by the same rule everywhere; the file stays deleted on all three. Sabotaged (the incoming trace adopted when concurrent): red. |
| **`red_team_an_armed_roster_applies_no_chain_from_a_key_the_account_never_claimed`** | HANDOVER §10 7. With the roster armed, a chain from a key no claim of the account names is not applied (counted as an unrostered chain), is applied once that device is admitted, and stops being applied for good once it is revoked. Stands in for a host re-signing a lifted body under its own key. |
| `an_unarmed_roster_gates_nothing` | A store no claim was ever admitted to (a fixture, not a node) applies every chain, as before. |
| **`a_host_that_loses_everything_is_survivable_because_the_devices_still_have_it`** | The premise the architecture rests on, as a scenario rather than a sentence in a design document: hosts are blind *and* untrustworthy, so one losing its whole disk must cost nothing but bandwidth. Written because `Cloud::forget_all_chunks` existed for exactly this and nothing called it — an anticipated scenario that was never written down. |
| **`a_device_that_is_offline_publishes_nothing_and_blocks_nobody`** | The ordinary state of this network: most machines are off most of the time. An offline device must not stop the others converging, and must not appear to have published work it never sent. |
| **`a_device_that_never_comes_back_still_gets_its_work_to_everyone_else`** | The scenario the whole architecture exists for. The Pi writes at 3am, publishes, and is switched off permanently; the laptop and VM still converge on its work, having never spoken to it. |
| **`work_propagates_through_a_third_device_that_only_relays`** | The Pi and the VM are never online simultaneously. The work still reaches the VM via the laptop. |
| **`concurrent_edits_produce_both_files_and_lose_neither`** | Two edits during a partition yield two files on every device, with both bodies intact. |
| **`red_team_our_version_is_on_disk_at_every_moment_of_a_conflict`** | A watcher always finds the version written here at its path or at its conflict copy, over twenty conflicts: a power cut between the two writes loses neither. Sabotaged (the two writes swapped): red. |
| **`a_three_way_conflict_produces_three_distinct_files`** | All three versions survive a full partition; none is silently dropped. |
| **`a_sequential_edit_is_not_treated_as_a_conflict`** | The common case stays clean. If ordinary edits produced siblings the folder would fill with junk and the feature would be worse than useless. |
| **`a_delete_racing_an_edit_never_destroys_the_edit`** | The asymmetry rule. A concurrent delete loses, because a lost edit is unrecoverable and an unexpected resurrection takes a second to undo. |
| **`a_delete_that_saw_the_edit_is_honoured`** | The counterpart: a normal delete actually deletes, on every device. Without this the product does not work. |
| **`an_offline_device_does_not_resurrect_a_file_deleted_while_it_slept`** | Tombstones do their job. Without them the returning device re-announces what it still holds and the file comes back from the dead everywhere. |
| **`re_creating_a_deleted_file_works_and_converges`** | A path can go live → deleted → live again without ending up both present and deleted. |
| **`the_final_state_does_not_depend_on_the_order_devices_sync_in`** | The same divergence healed in two opposite orders reaches an identical state. Order dependence here would be a permanent, silent disagreement in production. |
| **`syncing_repeatedly_changes_nothing`** | Hosts re-serve segments freely and there is no acknowledgement telling them to stop, so applying an operation twice must be a no-op. |
| **`re_resolving_a_conflict_is_idempotent`** | Guards the specific bug this suite caught: a conflict re-resolved every round means a settle loop that stops when nothing changes never stops. |
| **`a_long_run_of_alternating_partitions_still_converges`** | Ten rounds of rotating partitions, twenty files, full agreement at the end. More history than a hand-built scenario covers. |
| **`red_team_a_chunk_that_does_not_match_its_address_leaves_the_file_deferred`** | The only host answers with noise of the right length. `accept_chunk` refused it and the engine counted it as fetched: the file was adopted with a hole, the round read as finished and a session moved its markers past the segment. Now deferred, and the honest bytes complete it. |
| **`an_operation_whose_chunks_are_unavailable_is_deferred_not_half_applied`** | A segment can arrive before its chunks. Materialising anyway would create a file that exists but cannot be read. |
| **`a_deferred_operation_completes_once_its_chunks_show_up`** | And the retry actually completes. |
| **`red_team_a_pull_past_the_disk_ceiling_fetches_nothing_and_waits`** | 8.1b's pull half. A laptop with 100 KB of disk ceiling for the account is offered the Pi's 300 KB file: it must come back `NoRoom`, counted as deferred so the round is retried, with **no chunk of it fetched** (a refusal half-way would leave chunks no index entry counts) and no index entry; raised to 400 KB, the next round brings it in whole. Sabotaged on the check in `apply_upsert`: red. |
| **`red_team_a_conflict_is_charged_both_versions_against_the_disk`** | A conflict keeps both files, so the incoming version frees nothing: a 300 KB version against our 1 KB one must be refused by a ceiling with 500 bytes to spare. Then, with room for exactly both, the conflict resolves; replayed on a disk with no room left, it must read as known rather than refused, or the round never finishes. Sabotaged three times (the check in `apply_conflict` removed; the incoming side charged as a replacement; the check moved above the idempotence check): red each time. |
| **`the_hosts_hold_everything_and_can_read_none_of_it`** | Every byte the simulated hosts hold is scanned for Alice's canary *and* for each of her filenames. Includes a vacuity check proving the canary is really in the data. |
| **`every_segment_a_host_holds_is_verifiable_by_that_host`** | Hosts cannot read segments but must be able to authenticate them, or anyone could flood a host with garbage attributed to a peer. |
| **`a_full_corpus_converges_across_three_devices_with_partitions`** | The realistic end-to-end case: a real data set written across three devices that are never all online together, converging byte-identically. |
| **`version_vectors_order_sequential_writes_and_flag_concurrent_ones`** | The underlying primitive, checked at the level of real stores rather than in isolation. |
| **`content_is_not_released_until_two_other_machines_have_it`** | The one store operation that destroys data if it is wrong. A device with a limit has to be able to let go of files, and the difference between that and eating the second copy to make room is this check — one remaining copy is not a floor, it is the last one. Asserts the refusal at zero holders *and* at one. Confirmed by sabotage: removing the guard turns this and the next test red. |
| `gc_counts_the_pack_bytes_a_release_left_behind` | What a release left dead in the packs counts in what `itsanas gc` says it gave back: a gc that freed 100 GB said "reclaimed 0 B". |
| **`a_holder_nobody_has_heard_from_does_not_authorise_letting_go`** | An acknowledgement is evidence about the past. `coverage` already refuses to count a silent machine as a copy; letting go of local content on the strength of one is worse, because it acts on the belief rather than reporting it. Reachable only by moving the clock, because recording a holder *is* contact. |
| **`red_team_a_stranger_that_only_claims_to_hold_a_chunk_cannot_make_it_releasable`** | The worst finding of the sweep, and it needed no bug in the crypto, the transport or the accounting — two throwaway keypairs. `Request::Hosted` records a holder for any device that completes a handshake; the answer to "what stops a liar?" was the owner's storage challenges, and `session::audit` ran only from `sync_once`, which only ever runs against peers this node **dials**. A device that only ever dials in appeared in no peer list and was never challenged once. So: mint two keys, ask `WantHosted` for the chunks with fewest copies, answer `Hosted` holding nothing, and the owner believed two live fresh holders existed. A device over its keep budget then deleted its only copy — free, remote, permanent, and invisible, because `coverage` and `status` both read the same ledger. Releasing now counts **proved** holders: ones that have answered a challenge, which costs holding the bytes. The test asserts all three steps of the ladder — nothing on two liars, still nothing on one proved, gone on two. |
| **`releasing_one_file_leaves_a_chunk_another_file_still_uses`** | Deduplication means two paths can share a chunk. Freeing by path rather than by reference would empty half of a file the device was told to keep, and the damage would surface only the next time somebody opened it. |
| **`a_file_this_device_made_and_released_is_still_listed_and_still_fetchable`** | Found on a Raspberry Pi, not in a test: a file put on a device with a 300 KiB limit, pushed to two hosts, released exactly as designed — and then gone from `itsanas ls` on the machine that made it, with `itsanas get` answering "no such file" for a file two other machines were holding. The catalogue walked only *other* devices' chains, on a rule that stopped being true the day content could be released. Fails when the walk over this device's own log is removed. |
| **`red_team_a_chain_the_listing_leaves_out_marks_it_incomplete_and_is_named`** | §8 2c, the catalogue walk. A vault holding an honest sibling's chain and a chain whose body does not open under the account's key: `catalogue` still lists the sibling's file, but answers `complete == false` and names the device in `left_out`. The walk skips such a chain so one forgery cannot fail every listing; a genuine sibling's segment damaged on this disk is skipped the same way, and a listing calling itself complete then showed that sibling's deleted files back and its new ones gone, with nothing to say why. Sabotaged (`complete = false` dropped; the device not pushed to `left_out`): red both times. |
| **`red_team_the_newest_files_of_a_long_log_are_listed`** | A sibling log of 301 segments is listed whole, reads as complete, and its last edit is among the versions. It stopped at the oldest 256. Sabotaged (stopped at 256): red. |
| **`a_deleted_file_is_not_resurrected_by_reading_this_devices_own_log`** | The other half. Reading one's own chain must not bring back everything one has ever deleted. |
| **`a_file_can_be_released_fetched_back_and_released_again`** | A limit has to work more than once. Releasing erased the holder ledger along with the local copy, reusing the rule garbage collection needs — where a chunk goes because its *file* went. A release is the opposite case: the file is still in the account and the copies elsewhere are what made letting go safe. Observed on a Raspberry Pi before it was fixed: a device stuck at 380 KiB against a 300 KiB limit, refusing round after round because it had forgotten the second holder while fetching the file back. Fails when `release_chunk` is put back to `forget_chunk`. |
| **`a_reachable_machine_with_stale_records_does_not_authorise_a_release`** | The case a per-machine liveness rule cannot see, and the one that costs data: a peer that stays online and empties its disk. the count of live holders asked only whether the *device* had been heard from, so such a peer counted as a copy for ever — and after a release there is no audit left to contradict it. Two bars now, and the per-`(chunk, device)` timestamp that tells them apart was already being written and read by nothing. Fails when the second bar is removed. |
| **`the_chunks_a_device_holds_can_be_paged_without_walking_the_directories`** | The push sweep built its list with `BlobStore::addresses`, which walks the fan-out directories and says in its own documentation that it is never on a hot path. It was on the hottest one: every round, per peer — at a terabyte, a recursive `readdir` over sixteen million files every five minutes and 537 MB allocated in one go, against a measured peak of 17 MiB. The replacement pages from the index in chunk order; the test checks the paging is exact, and that chunks awaiting collection stay in it, because a replay needs the chunks of the operation it is applying and not only of the current state. |
| **`red_team_a_replayed_conflict_keeps_an_edit_made_to_the_conflict_copy`** | After a settled two-device conflict, an edit made to the conflict copy on the device that kept the original path survives the next sync, which counts no new conflict: a host re-serving the loser's segment does not put the old version back. |
| **`red_team_a_replayed_conflict_does_not_bring_back_a_deleted_conflict_copy`** | After a settled two-device conflict, a conflict copy deleted on the device that kept the original path stays deleted after the next sync, which counts no new conflict. |
| **`red_team_a_conflict_everybody_saw_does_not_come_back_with_the_next_edit`** | Once a conflict is applied, the next edit or delete of the file comes after both versions on every machine, and the copy stays, on a machine that slept through it too. It came after the winner alone: the losing version took the name back over the edit, or over the delete, and the machines did not agree. Sabotaged twice: red. |
| **`red_team_an_edit_followed_by_another_is_not_set_aside_beside_a_third`** | Two edits in a row made apart from a third: the first of the two is nobody's conflict, whether they arrive together or a round apart, whether the second is an edit or a delete. Sabotaged twice: red. |
| **`red_team_the_name_is_contested_again_when_its_version_is_edited`** | The version that kept the name is edited by a machine that saw none of the others: which one has the name now is the same on every machine, in the six roles three machines can take. Sabotaged: red. |
| **`red_team_an_edit_followed_by_another_does_not_take_a_name_left_empty`** | A machine that opens one file does not fetch the version at the name and takes the losing one in as a copy: an older version of that one does not take the name. Sabotaged (`scripts/sabotage/aged-logs.json`): red. |
| **`red_team_a_version_settled_as_a_copy_does_not_keep_or_take_its_first_name`** | Two machines edit a file apart, the copy of the one that lost is edited on a third, and the winner is deleted by a machine that had not heard of the other: whoever hears of the edit last lets go of the first name, and one that hears of it first does not take it. It showed for good a file no other machine had. Sabotaged (`scripts/sabotage/aged-logs.json`), each half: red. |
| **`red_team_a_copy_left_out_by_a_limit_is_settled_all_the_same`** | The same on a machine whose limit leaves the copy out: it has the edit from the log alone, and the losing version does not come back once the winner is deleted, nor when every log is read again. Sabotaged (`scripts/sabotage/aged-logs.json`): red. |
| **`red_team_leftover_copies_settled_on_two_machines_at_once_converge`** | The copies a version before 0.1.34 left in two machines and in no log, settled on both at the same moment: through the whole engine every machine ends with the same files, a log read again brings none back, and what only a copy held is on the third. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_whatever_was_edited_apart_a_restored_machine_has_the_same_files`** | Histories of two names on three machines, drawn from a seed, one write in five of a content others wrote too: the three agree, and a fourth set up at the end lists the same from the logs alone, then holds it. Of 6,000 drawn before the fix, 78 did not: two edits alike beside a third gave each machine another copy, by who met whom first. `ITSANAS_DRAWN=<count>` draws more. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_logs_heard_one_at_a_time_end_in_the_same_files`** | The same histories, each machine hearing at times the log of one other alone, as from a peer that has not met the third: they end in the same files, and so does one set up at the end. `ITSANAS_DRAWN=<count>` draws more. The last two seeds drew a content settled through its copy and written alike by a machine heard later, and a copy edited while others were merged into it. Sabotaged (`scripts/sabotage/aged-logs.json`): red. |
| **`red_team_a_copy_found_alike_since_still_follows_its_edit_and_its_delete`** | A conflict copy is edited or deleted on one machine while another merges into it the same content written by a third, met before or after: the edit or the delete still counts, on all three, and no copy of the copy is made. Sabotaged (`scripts/sabotage/aged-logs.json`): red. |
| **`red_team_a_deleted_file_stays_deleted_once_its_trace_is_gone`** | A year on, the traces of deletes go and the logs stay. The machine that had deleted a file replayed the others' logs and not its own delete, and had the file again; a file written anew at a deleted name had the deleted content beside it. Neither happens, on a machine that slept meanwhile either. Sabotaged twice: red. |
| **`red_team_a_deleted_conflict_copy_is_not_made_again_once_its_trace_is_gone`** | The copy a conflict left, deleted, is not worked out again from the logs of the conflict. Sabotaged: red. |
| **`red_team_a_conflict_on_a_long_name_stops_no_machine`** | Two edits of a file with an 80-character Chinese name, then a third: every machine goes on taking in the account's files, and the copy edited or deleted is settled for all. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

---

# `itsanas-store` — the vault (48 of the store's unit tests)

Storage for *other people's* data. The vault holds no keys and no constructor
takes one, so these tests are about accepting, serving and accounting — never
about reading.

| Test | What it proves |
| --- | --- |
| `a_disk_check_that_finds_nothing_to_do_writes_nothing` | `check_disk` runs every round; on a small vault a pass ends where it began, and nothing removed with the cursor unchanged is an aborted write, not a commit (`commit_if`). Sabotaged (always commit): red. |
| **`red_team_the_claims_presented_last_are_handed_out_past_sixteen_devices`** | A host keeps the claim of every device that ever presented one, withdrawn or not, and answered `Request::Claims` with the first `MAX_CLAIMS_PER_ANSWER` (16) by device id: past sixteen devices ever (ten live at the time, plus a few replaced), live ones whose ids sorted last were missing from every answer, and a sibling learning the roster from that host never admitted them. Found 2026-10-23 building the fleet's CI member, which would have added a device a night. `CLAIM_SEEN` in vault.rs numbers each presentation and the answer is the sixteen presented last, so withdrawn devices, which stop presenting, fall out; no protocol change, older clients still get at most sixteen. A device presenting again comes back; another account's claims never count. Sabotaged (no ordering; presentations not recorded): red both. |
| **`red_team_a_vault_whose_disk_went_writes_nothing_on_the_bare_mount_point`** | Unix only, as above. With `vault.redb` gone from its root (the disk unplugged under an open vault), storing refuses and no directory is created on the bare mount point. |
| **`red_team_a_chunk_stored_again_unchanged_costs_no_commit`** | The idle bench's commits, counted: a peer offering a chunk this vault already held, in the first rounds after a start between two accounts hosting each other, re-indexed it and committed ("costs nothing", the comment said; a commit is some 24 KB). Unchanged now costs none; a new chunk does, and so does one marked evictable, which is unmarked (stored again is wanted again). Sabotaged (always committed; an unmark not counted as a change): red each. |
| **`red_team_chunks_that_came_together_are_written_once_and_counted_once`** | `Vault::put_chunks`: a batch waits for the disk once and commits once, where each chunk cost both (a Raspberry Pi with a USB disk took in 0.36 MB/s, 2026-12-26). A name held already, or named twice with other bytes, keeps what is there and counts once. Sabotaged (wait for each; take a name twice): red each. |
| **`red_team_the_disk_checks_cursor_is_not_written_at_every_step`** | One of the two commits an idle round still made (counted over idle rounds only, 2026-10-27): the disk check's cursor, moved and written at every round. Written now at the first step, with a removal, at the end of a pass, and otherwise at most every `CHECK_CURSOR_STEP` (15 min); between writes it moves in memory, so eight rows are checked in order and a blob lost at the fifth is found at the fifth step. 50 to 36-40 KB a round on the idle bench at one minute. Sabotaged (written at every step; the memory not read; no step): red each. Not covered: a restart resuming at the cursor last written, which existing tests of the cursor across `Vault::open` still pass. |
| **`red_team_forgetting_a_deleted_owner_frees_its_bytes_and_nobody_elses`** | `Vault::forget_owner`, run when an account's coordinator hands over its signed deletion: the owner's chunks, chains and blob directory go, the running total the pledge reads stays equal to what is left, another owner's bytes are untouched, and the owner leaves `owners()`. Sabotaged (chain bytes kept): red. |
| **`red_team_held_bytes_for_one_owner_needs_no_walk`** | `Node::held_for_others` runs on every reconcile pass and called `stats_for`, two walks of our own blobs each time. `held_bytes_for` reads a per-owner running total (the vault_owner_chunk_bytes table, changed in the chunk's own transaction) plus the owner's chain rows. It equals the walk after puts and a removal, keeps its answer when a blob file is deleted behind the vault's back (so it did not walk), and an unclean open rebuilds it from the disk. Sabotaged twice (`stats_for` again; the rebuild not writing the per-owner rows): red. |
| **`a_segment_with_a_bad_signature_is_refused_before_it_is_stored`** | A host that stored unverified envelopes would be a convenient way to attribute garbage to someone else's device. |
| **`a_segment_that_does_not_continue_the_chain_is_refused`** | Otherwise a host can be induced to store a chain with a hole and then serve that hole to a peer as though it were complete. |
| **`re_offering_the_current_tip_is_accepted_as_a_no_op`** | Peers re-offer freely — there is no acknowledgement telling them to stop — so this must neither error nor duplicate. |
| **`an_owner_whose_chunks_are_held_but_whose_log_is_not_still_counts`** | Guards a real bug this suite caught: the owner list was derived from the segment table alone, so a host storing chunks but no segments reported zero bytes and its quota was blind to the bulk of what it held. |
| **`red_team_segments_count_against_the_pledge_like_any_other_foreign_byte`** | `would_exceed_pledge` read `stats().bytes` (now `held_bytes`, the same number kept as a running total), and `bytes` summed the chunk blobs alone. Log segments live in their own table and counted for nothing, so `held` stayed at zero however many arrived: **every `StoreSegment` passed the quota, for ever**, on any host whose pledge exceeded one segment. No account and no invitation were needed — a throwaway device key completes the handshake, and a self-signed envelope of random bytes is indistinguishable from a real one because nobody can decrypt either. About 1,280 frames put 10 GiB on the disk; there is no segment-removal API and redb does not shrink, so it was not reclaimable, and `itsanas status` reads the same field so the operator watched a disk fill with no cause. A running byte total per chain now feeds the quota, backfilled once on open for vaults that predate it. |
| **`two_owners_chunks_do_not_collide_even_at_the_same_address`** | Chunk ids are blinded per user so a collision should not happen, but correctness must not depend on that. |
| **`one_owners_segments_are_never_served_under_another_owners_name`** | Owner scoping is real, not incidental. |
| **`resuming_after_an_unknown_segment_returns_nothing_rather_than_everything`** | An unrecognised resume point must not cause the whole chain to be re-sent. |
| **`resuming_after_a_segment_skips_what_the_caller_already_has`** | The resume path works, so a catching-up peer does not re-download its own history. |
| `a_chain_is_stored_and_served_in_order` | What comes back validates as a chain. |
| `the_limit_caps_the_response` | One request cannot ask for unbounded work. |
| `heads_are_reported_per_device_and_scoped_to_one_owner` | Head reporting is per device and does not leak across owners. |
| `stats_account_for_every_owner` | Quota accounting sums correctly. |
| **`red_team_a_summary_kept_for_an_owner_is_never_one_from_before_a_write`** | The summary each machine of a hosted account asks for at every session is kept in memory, and compared with a fresh read after a chunk stored, removed, marked, stored again, evicted, lost by the disk or deleted with its account, at the second a mark lapses, and under a clock set back; asked again with nothing changed it reads nothing. Sabotaged (each write no longer counted; the mark's end or the clock ignored): red each. |
| `a_chunk_round_trips_without_the_vault_ever_holding_a_key` | The basic path. |
| `everything_survives_reopening` | Durable across a restart. |
| **`red_team_the_held_total_is_the_walk_after_every_kind_of_write`** | The pledge reads `held_bytes`, a running total, instead of walking every blob under the storing lock (3.4 s per refused offer at 50,000 chunks on the laptop, about 1 µs now). The total must equal the walk after puts for two owners, re-puts of a held address at a larger and a *smaller* size (the file on disk is kept, so indexing the offered length would let a peer store 8 MiB and have 1 byte counted), deletes repeated and of nothing, a segment, and a clean reopen. Fails when a delete skips the total, a put indexes `sealed.len()`, or a re-put does not subtract the old row. |
| **`red_team_a_crash_between_a_blob_and_its_row_is_rebuilt_at_open`** | A blob is written, then indexed; a crash between the two leaves a blob nobody counts, or a row for a blob gone. A vault not closed cleanly is rebuilt from its directories at the next open, rows removed as well as added, and the crash's staging file swept (counted by nothing, otherwise never reclaimed). Fails when the unclean mark is ignored, stale rows are kept or staging is not swept. |
| **`red_team_a_write_that_fails_after_its_blob_is_rebuilt_after_a_clean_close`** | Found by `itsanas-redteam`: a blob written whose commit then fails (ENOSPC on redb) leaves an uncounted blob, and a later *clean* shutdown cleared the mark and blessed the drift for good. A write that does not reach its commit, by error or panic, now marks the vault suspect and the close stays unclean. Fails when `Drop` ignores the mark or the guard is defused early. |
| **`red_team_an_open_that_fails_mid_rebuild_leaves_the_vault_unclean`** | Also `itsanas-redteam`: an open whose rebuild failed (an antivirus lock, a permission) dropped the half-built vault through the clean close, so the retry trusted the total it never fixed. The vault is suspect until `open` returns. Fails when it starts unsuspect. |
| `a_vault_from_before_the_total_is_totalled_at_open` | An upgraded vault has index rows and no total; reading it as 0 would hand the pledge back in full. Fails when a missing total is not rebuilt. |
| **`red_team_a_mark_on_a_chunk_not_held_marks_nothing`** | Permission to evict covers only chunks this vault holds for that owner. |
| **`red_team_an_expired_mark_is_neither_evicted_nor_answered_marked`** | Marks lapse. |
| **`red_team_eviction_deletes_nothing_when_the_marks_cannot_cover_the_need`** | If marked chunks cannot free enough, nothing is removed. |
| `a_marked_chunk_that_is_stored_again_is_no_longer_evictable` | `put_chunk` of a marked chunk unmarks it. |
| **`red_team_eviction_never_takes_another_owners_chunks`** | `evict_marked(owner, ..)` removes only that owner's marked chunks. |
| `eviction_takes_the_oldest_marks_first_and_stops_when_there_is_room` | Oldest mark first, stopping as soon as the need is covered. |
| **`red_team_an_owner_marks_at_most_a_days_cap_even_with_its_clock_set_back`** | `MAX_EVICTABLE_PER_DAY` (4096) per owner, counted on the host's clock. |
| `forgetting_an_owner_forgets_its_marks_and_its_days_count` | `forget_owner` clears marks and quota. |
| `a_vault_from_before_eviction_opens_and_marks` | The new tables are created on open of an older vault. |
| **`red_team_claims_of_strangers_leave_room_for_this_accounts_own`** | A table of claims full of strangers' still keeps the claims and withdrawals of this vault's own account. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

---
| **`red_team_a_blob_lost_behind_the_index_is_found_within_one_pass`** | §8 4c. The summary an owner compares is read from the vault's index, and since 4c an agreeing summary re-stamps records without asking: a blob gone from the disk behind the index left the summary agreeing for ever. One pass of `Vault::check_disk` removes the row, the summary changes, and the pledge stops counting the bytes. Sabotaged by keeping the row. |
| **`red_team_the_disk_check_resumes_where_it_stopped_after_a_restart`** | The check's cursor is on disk: a daemon restarted more often than a pass takes must not check the first rows for ever. A blob lost at the end is found after a reopen. Sabotaged by not keeping the cursor. |
| **`red_team_a_vault_opens_an_owners_packs_once_not_once_a_chunk`** | Found when packs became the default: every chunk a peer sent reopened its owner's pack index (a database and a replay), 14 ms a put on the laptop against 3 in blob files, and 4106 one-byte chunks took a minute. The vault keeps each owner's store open; twenty chunks open it once at most. Sabotaged (the store not kept): red. |
| **`red_team_one_disk_check_call_holds_at_most_one_batch`** | Found by the CI reviewer on #218: the slice a round owes is 190 477 rows at a terabyte on an hourly policy, 12 MB of keys in one `Vec` on a 17 MiB machine. One call examines at most `MAX_CHECK_BATCH` and the daemon loops. Sabotaged by dropping the cap. |
| **`red_team_a_rebuild_in_batches_agrees_with_the_disk_across_every_boundary`** | The rebuild after an unclean exit streams the index in batches instead of one map; stale rows must be removed in every batch, not only the first, and the total must agree with the disk across each batch boundary. Sabotaged by stopping stale removal after the first batch. |
| `the_disk_check_keeps_every_row_whose_blob_is_there` | A healthy disk loses nothing to the check: every row examined, none removed, the summary unchanged. |

# `itsanas-net` — unit tests (101)

## `protocol` — storage challenges and the version gates (4)

| Test | What it proves |
| --- | --- |
| **`a_proof_for_one_nonce_does_not_answer_another`** | Otherwise a host computes one proof, throws the chunk away, and answers every future challenge from cache. |
| **`a_proof_requires_the_actual_bytes`** | A host that discarded the chunk fails. |
| **`a_single_bit_of_difference_fails_the_challenge`** | Corruption is caught, not just deletion. |
| `eviction_is_a_verb_of_the_current_version_and_of_no_older_one` | `MayEvict` exists from protocol 10 (`PROTOCOL_WITH_EVICTION`), `Claims` from 11 (`PROTOCOL_WITH_ROSTER`), `SummaryRoot` from 12 (`PROTOCOL_WITH_SUMMARY_ROOT`), `AppMode` from 13 (`PROTOCOL_WITH_APP_MODE`), `Places` from 14 (`PROTOCOL_WITH_PLACES`, the current version), appended so older numbers are unchanged. |

## `message_tests` — every peer message on the wire, and its bounds (`protocol/`) (16)

| Test | What it proves |
| --- | --- |
| **`red_team_a_list_of_pieces_is_given_up_at_the_first_one_too_many`** | A list of pieces longer than may be asked is refused while it is read, from a stranger as from a host. Sabotaged (`attack-net.json`): red. |
| **`red_team_a_chunk_of_nothing_is_no_request`** | A sealed chunk that holds no byte is refused, a spare one too; one of a single byte is taken. Sabotaged (`attack-net.json`): red. |
| **`red_team_a_claim_to_hold_things_is_bounded_like_the_claim_to_have_dropped_them`** | `Dropped` withdraws holder records and `Hosted` writes them. The first was bounded at `MAX_HAVE_BATCH` and the second fell through to `_ => true`, so one frame could add rows to a victim's index without limit — permanent rows, in the table `Store::release` reads before deleting the last local copy. The asymmetry was the tell: somebody bounded the message that *removes* records and not the one that *adds* them. Both arms are now one arm, so the next verb added here is compared against both. |
| **`an_unbounded_segment_request_is_not_acceptable`** | One request cannot ask a peer to assemble everything it holds. |
| **`a_maximum_size_chunk_fits_in_one_frame`** | The largest legitimate message fits the frame limit, so normal operation does not hit it. |
| **`red_team_no_damaged_frame_crashes_or_stalls_the_decoder`** | Every peer request and response, a thousand damaged copies each (`itsanas_testkit::mutate`: bytes changed, inserted, removed, cut, repeated, set to the largest varint), through the frame decoder a node runs on what any authenticated stranger sends: each is decoded or refused, none panics, all in bounded time. Sabotaged (an id decoder that slices 32 bytes without checking): red. |
| `every_request_variant_round_trips_through_the_wire` | A variant that fails to encode is a runtime failure on a live connection. |
| `every_response_variant_round_trips_through_the_wire` | The same, for responses. |
| `a_hello_is_accepted_from_the_floor_upwards_and_refused_below_it` | Version negotiation is a window, not a point: anything at or above the floor is answered with what both sides know. |
| **`red_team_every_variant_keeps_its_number_on_the_wire`** | postcard writes a variant as its position. Version 4 inserted `Response::ChunkSummary` before `WantHosted` and `Refused`, so a version-2 peer's `WantHosted` decoded as a `ChunkSummary` — "Hit the end of buffer" on every round of the fleet for a week — and its `Refused` as a `WantHosted`. Round trips cannot see this, since both ends compile the same enum; this pins the deployed numbers. Append, never insert. |
| **`red_team_a_peer_from_before_the_current_wire_order_is_refused_at_hello`** | Versions 2 and 3 share the old order, so the floor is 4: such a peer is refused at the hello with a line naming both versions, instead of every later answer decoding as the wrong message. |
| `a_refusal_carries_no_secret_material` | Documents that `Refused` is operator-facing only. |
| **`red_team_a_list_of_rows_is_given_up_while_it_is_read`** | A list of rows (`Places`, `Presences`, `Claims`) is refused at the row past 256, while it is read: an empty row is one byte on the wire and 24 in memory, so a stranger's 8 MiB frame took about 200 MiB before the list was looked at. Sabotaged (the list read whole): red. |
| **`red_team_a_permission_to_evict_is_bounded_like_every_list_that_changes_a_host`** | `MayEvict` carries at most 1024 chunks; a longer list is refused at decode. |
| **`red_team_a_peer_message_that_changes_its_bytes_changes_the_version`** | The full bytes of one of every peer request and response, folded (FNV-1a), one row per published `PROTOCOL_VERSION` from 12, never edited, the last row the current version: the coordinator's twin. A field added to a message at the same version is read as garbage by every peer of the release before; the number test sees only a variant moved. Sabotaged (a `Head` written without its `length`): red. |
| **`red_team_what_is_said_of_a_shared_folder_is_bounded_while_it_is_read`** | A list of shares, rows, groups or earlier contents longer than its bound is given up at the first one too many, before the rest is read; a row of a longer path or with too many devices is not accepted. |

## `access` — who a node serves at all (`service/tests/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_asking_whether_chunks_are_held_reads_none_of_them`** | `HaveChunks` is answered from the index (`holds`), never by reading each chunk: a batch of 1024 addresses, 32 KB on the wire, cost the host up to 256 MB of disk reads, as often as any peer cared to ask (red team, 2026-11-23; `Vault::chunk_reads` counts them). Sabotaged (answer by reading again): red. |
| **`red_team_a_host_that_bounds_nobody_serves_no_read`** | A service built without an `Owners` refuses every read `read_owner` names (`Heads`, `Segments`, `Chunk`, `HaveChunks`, `ChunkSummary`, `Challenge`, `Claims`) with `NOT_YOUR_ACCOUNT`: the default is the safe side. |
| **`red_team_an_away_node_serves_its_own_account_and_refuses_hosting_as_away`** | A node opened on the stand-in vault (`Node::open_away`, in `home/vault-while-away`) because the real disk is absent still serves its own account's sync, and refuses to host any other account with `HOSTING_AWAY`. Sabotaged (hosts as normal; own account refused): red. |
| **`red_team_no_node_serves_with_the_unscoped_owners`** | `Unscoped`, the test double that lets anyone read, is named nowhere in the CLI, node or Android code outside their test modules. Its first version cut each file at the first `#[cfg(test)]` and missed code after a test helper in `daemon.rs`; sabotage found it. |
| **`red_team_only_a_direct_session_from_a_known_device_records_its_network`** | §8 7c. A session from a stranger, a relayed one (no address) and a loopback one record no network; a direct session from a known device records its /24. The known-device check is the store's: removing the service's own leaves it green, which is the store's test biting. |

## `answers` — what a peer is answered (`service/tests/`) (12)

| Test | What it proves |
| --- | --- |
| **`what_a_peer_fetches_is_useless_without_the_key`** | The reason there is no access-control list. The served bytes contain no plaintext, and a stranger's keys cannot open them. |
| **`a_bad_request_never_becomes_a_local_error`** | A peer must not be able to decide when this node reports a fault. |
| **`an_unknown_chunk_is_none_rather_than_an_error`** | "I do not have it" is ordinary. |
| `heads_for_an_unknown_owner_are_empty_rather_than_an_error` | No invented chains. |
| `hello_reports_this_nodes_device_and_agrees_on_a_version` | The opening exchange. |
| **`a_hello_from_a_newer_peer_is_answered_with_the_version_both_sides_know`** | The version window. Requiring an exact match — which is what this did — meant no node could speak to a node one commit ahead, so every protocol addition partitioned the network until every machine upgraded at the same instant. Survivable in one household; impossible for people who join and leave. |
| `a_hello_from_below_the_floor_is_refused_rather_than_guessed_at` | A window has a bottom. Below it there is no shared vocabulary, and pretending otherwise fails on some later message instead of this one. |
| `a_peer_can_fetch_this_nodes_own_segments_and_chunks` | The basic serving path. |
| `the_segment_limit_is_clamped_to_the_protocol_maximum` | Limits are applied. |
| `a_node_that_keeps_no_book_says_so` | §8 0o 2b.3 (c): a `PeerService` built without `with_relay` answers `Request::Presences` with `NO_BOOK`, which `PeerClient::presences` reads as "cannot tell", not as an error. |
| **`red_team_presences_are_answered_to_the_device_tls_proved_and_no_other`** | `Request::Presences` carries nothing: who may ask is the device the connection proved, handed to the book as `caller`. The member gets its rows; any other device gets `NOT_YOURS`. Sabotaged by asking the book about a fixed device instead of the caller. |
| `an_answer_never_exceeds_what_the_receiver_accepts` | The client refuses a padded answer whole, so the service trims its own to `MAX_RELAYED_ROWS` rows of at most `MAX_RELAYED_ROW_BYTES`: a book past the bounds costs rows, never the answer. |

## `storing` — storing for a stranger (`service/tests/`) (15)

| Test | What it proves |
| --- | --- |
| **`a_node_stores_and_serves_a_strangers_chunk_without_reading_it`** | The mutual-storage bargain in one test: the host serves back exactly what it took, cannot open it, and the guest can. |
| **`a_host_that_discarded_a_chunk_cannot_fake_the_proof`** | Deleting to save space is detected. |
| **`storing_beyond_the_pledge_is_refused`** | Otherwise "pledge 10 GB" is meaningless and the disk fills. |
| **`red_team_concurrent_stores_cannot_take_a_host_past_its_pledge`** | The listener serves connections concurrently since 2026-09-17, and the pledge check is a read before a write. Sixteen offers released at the same instant all saw the same free space and all were stored: a host took on four times its pledge. The check and the write now happen under one lock. Fails when the lock is removed. |
| **`red_team_pledge_zero_takes_the_accounts_log_from_a_member_only`** | A host at pledge 0 stores its account's segment from a member of its roster, and refuses the same segment from a device outside it, on a service with no claim book to refuse it later. #409's iPhone run: a computer at pledge 0 refused its own phone's delete for good. Sabotaged (the pledge asked of siblings too; the roster not asked): red each. |
| **`red_team_a_machine_that_lends_nothing_takes_its_own_accounts_files_once`** | A host at pledge 0 stores the files a member of its roster sends, refuses the same from a device outside it, stops at its `keep` limit, and once they are in the store the vault has none of them: kept once, served all the same. Sabotaged (`scripts/sabotage/own-files.json`): red. |
| **`red_team_a_good_copy_is_not_let_go_of_for_a_damaged_one`** | The vault lets go of a file's chunk only once the store's own copy was read and is whole: one the disk spoilt keeps the good copy a sibling sent. Sabotaged (`scripts/sabotage/own-files.json`): red. |
| **`red_team_ones_own_files_take_no_room_from_guests`** | What the account's own machines keep on a host is not counted in what it lends: a guest still has its room, up to the pledge. Sabotaged (`scripts/sabotage/own-files.json`): red. |
| **`a_forged_segment_is_refused_rather_than_stored`** | Signature checking is wired into the service, not merely available. |
| `a_storage_challenge_passes_when_held_and_fails_when_not` | Both directions. |
| `a_node_that_pledged_nothing_still_serves_its_own_data` | Hosting nothing must not break syncing your own devices. |
| **`a_segment_already_held_is_answered_not_stored`** | `accepted` has to be what happened, not what the call returned. Mapping `Ok(_)` to accepted made every idle round look like a round that had moved something, so the daemon printed a line every five minutes on a quiet fleet — which is how an operator learns to stop reading the log. |
| **`red_team_a_page_of_large_segments_still_fits_one_frame`** | A `Segments` request with the largest limit over three 3 MiB segments is answered with pages that each encode within one frame and hold at most two segments, and paging by `after` still fetches all three. |
| **`red_team_an_oversized_segment_is_refused_before_storing`** | A `StoreSegment` whose sealed body is `MAX_SEGMENT_BYTES` is answered `Refused("malformed request")` and the vault holds no chain for that owner afterwards. |
| `a_host_whose_storage_fails_says_so` | `segment_refusal`: an i/o error on the host's disk is refused as `HOST_STORAGE_FAILING`, without the store's words. A broken chain or a bad signature is refused as `SEGMENT_REJECTED: <the store's words>`. A sender had been told "a segment that does not verify" for a failure of the host's own disk. Sabotaged (every error refused as a segment at fault): red. |

## `notices` — notices a peer sends about itself (`service/tests/`) (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_peer_can_only_withdraw_records_about_itself`** | `Dropped` corrects a ledger, which is the shape of request that becomes an attack if the subject is taken from the message. A host able to say "device B no longer holds these" could make an owner believe its data is unreplicated, or erase the record of the only holder that still has it. The subject is the connection's proven device and cannot be named in the request at all. |
| **`red_team_a_leaving_notice_withdraws_only_the_caller`** | `Leaving` withdraws every record about a device at once, the most destructive notice a peer can send: pointed at the wrong device it would make an owner forget the only holder that still has its data. It carries no device, so the subject is the connection's proven one. Also checks the chunk is then under-replicated, which is what makes the next round repair it instead of waiting the seven days of `LIVE_FOR`. |
| **`red_team_a_draining_notice_uncounts_only_the_caller`** | `Draining { seconds }` carries no device, so the subject is the connection's proven one: pointed at another machine it would make an owner ignore, and replace, a holder that is staying. The answer (`Exposed { chunks }`) counts what rests on the caller alone. Sabotaged (subject taken from elsewhere): red. |
| `a_drop_notice_for_another_account_is_refused` | A node hosting somebody else's sealed data keeps no ledger about it. Accepting silently would look like the record had been withdrawn somewhere. |

## `accounts` — a host that bounds accounts (`service/tests/`) (7)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_that_bounds_accounts_asks_before_every_store`** | §8 1c: with `with_owners`, both `StoreChunk` and `StoreSegment` ask the bound, a claim is credited to the device TLS proved, never another, and a host answers it with its own claim (`claiming`) so a machine that is never dialled can bound what it pulls. Sabotaged four ways: skip the gate on chunks, on segments, credit a fixed device, answer without the host's claim. |
| **`red_team_chunks_taken_together_are_bound_as_one_by_one`** | Chunks written together (`PeerService::handle_all`) pass what each would alone: past the room only what fits is kept, one naming another account is refused, and a machine away from its disk refuses all. Sabotaged (the first's size only; the first's account for all; not asked before reading): red each. |
| **`red_team_what_is_read_past_a_chunk_is_answered_next_and_never_lost`** | The server reads on behind a chunk to write several together (`transport/ahead.rs`): another request, or how the line ended, is kept and comes next; a group has at most `STORED_AT_ONCE` chunks and stops past `STORED_AT_ONCE_BYTES`. Sabotaged (drop what was read past; no end to how many): red each. |
| `a_chunk_that_is_slow_to_come_does_not_hold_those_before_it` | Half a chunk behind a whole one: the whole one is answered, the half is not lost. |
| `more_goes_at_once_only_to_a_peer_that_answers_quickly` | `paced`: up to 64 chunks on the way while each is taken within three seconds, sixteen when it takes six. Sabotaged (no end; as many on a slow line): red each. |
| **`red_team_permission_to_evict_is_refused_from_another_account_a_stranger_and_with_no_bound`** | `MayEvict` is honoured only from a caller the `Owners` gate confirms speaks for `owner`; another account's device, an unconfirmed one, and a host with no gate are refused. |
| **`red_team_a_summary_root_is_the_root_of_the_summary_it_stands_for`** | `SummaryRoot` (protocol 12) answers the root of exactly what `ChunkSummary` would, for a hosted account with a marked chunk and for the host's own: an owner whose root matches re-stamps copies without asking, so a root over another set would have it count copies the host no longer has. Sabotaged (the store's summary for every owner; a constant): red each. |
| **`red_team_a_marked_chunk_is_answered_missing_and_left_out_of_the_summary`** | A chunk its owner released reads as absent to that owner's next audit and summary, so the owner does not count it. |
| **`red_team_eviction_is_asked_for_the_real_overage`** | Evicting for an `ACCOUNT_FULL` store frees what the incoming chunk exceeds the cap by, not a blanket amount. |
| `a_full_account_makes_room_from_its_own_marks_and_never_from_anothers` | A store refused for `ACCOUNT_FULL` evicts that account's marked chunks and is admitted once more; it never touches another account. |

## `transport` — how long a peer may say nothing (1)

After a large message, which the system takes at once and sends at the line's pace.

| Test | What it proves |
| --- | --- |
| **`red_team_a_large_message_on_a_slow_line_is_waited_for_and_no_longer_after`** | 2.5 MB of log at 300 kbit/s is still on its way at thirty seconds: the answer is waited for longer, two minutes at most, and the wait is thirty seconds again once the peer answered. Sabotaged (`bad-network.json`): red. |

## `server` — binding, and who counts as a caller from outside (`transport/`) (4)

| Test | What it proves |
| --- | --- |
| `binding_a_public_address_no_longer_needs_an_override` | Documents a deliberate *removal*. Binding a public address used to be refused, because the transport leaked chunk identifiers and sizes to anyone on the path. TLS closed that, so the refusal became cargo cult and was deleted. The test exists so that nobody restores the refusal believing it was ever a security control. |
| `loopback_still_binds` | The ordinary case did not regress while the above changed. |
| **`red_team_a_caller_over_ipv6_is_no_proof_for_an_ipv4_caller`** | Fleet run 48122608388: a home node reached once over IPv6 from another house took it as proof its way in works and stopped parking, and the IPv4-only runner could not reach it. `Witness::from_outside_v4` counts only outside callers over IPv4, an IPv4-mapped caller on a dual-stack socket included; a LAN caller counts in neither. Sabotaged (every outside caller counted as IPv4; `to_canonical` dropped): red each. |
| **`red_team_a_neighbour_on_the_same_ipv6_network_is_not_a_caller_from_outside`** | `Witness::saw` counts a caller from the IPv6 /64 of the address it reached (`on_link`) as inside: a machine of this house, or the home coordinator's probe, dialling the global IPv6 address used to prove the way in works, and the laptop stopped parking on a relay while the router dropped every other house. A caller from another IPv6 network still counts from outside, and two IPv4-mapped addresses are compared as IPv4 (they share `::ffff:0:0/96`). Sabotaged (`on_link` dropped from `saw`): red; (`to_canonical` dropped): red. |

## `client` — what a refusal reaches the owner as (`transport/`) (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_waiting_on_its_coordinator_is_not_reported_as_rejecting_the_segments`** | A host's `UNCONFIRMED`, `WITHDRAWN` and `CONTRADICTED` refusals reach the owner as their own `Refusal` and not as `Rejected`, whose line says "a segment that does not verify": on 2026-10-30 that line sent an investigation after segments and chains when the host was waiting for its coordinator (`tests/route.rs`). The three texts live once, in `itsanas-net`. Sabotaged (any one arm dropped): red. |
| `a_host_that_has_no_room_for_this_account_is_not_reported_as_rejecting_it` | `Refusal::AccountFull` is distinct from rejection; a full peer is ineligible for both refusals and is not marked as rejecting the account. |
| `a_host_that_had_this_accounts_share_for_today_takes_nothing_more_this_round` | A host's day-share refusal (`DAILY_SHARE`, with its numbers) reads as `Refusal::DailyShare`, not as a full account: the sender stops offering to that host this round and asks it to evict nothing. |
| `every_host_refusal_has_its_own_kind` | `UNPROVEN_FULL`, `UPDATE_REQUIRED`, `HOSTING_AWAY` and `HOST_STORAGE_FAILING` read as `Unproven`, `UpdateRequired`, `Away` and `HostFailing`. Only a `SEGMENT_REJECTED` text reads as `Rejected`. A claim for another account, a raw store error, or an older host's bare chain error reads as `Other`, never as a fault in what was sent. The five lasting kinds say so and `Rejected` does not. |

## `shared` — many questions sent at once about a shared folder (`transport/`) (1)

| Test | What it proves |
|---|---|
| **`red_team_a_line_that_breaks_while_asked_says_so_and_loses_no_answer_read`** | A request that cannot be sent ends it with the reason the line gave, after every answer that came to those sent before it, whether or not one of these is missing; one unanswered on a line that holds ends it after those that came. Sabotaged (the reason not looked at first): red. |

## `asking` — what a peer's answer to the owner's question may be (`transport/`) (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_missing_answer_naming_chunks_not_asked_for_is_refused`** | `PeerClient::missing_chunks` returns `UnexpectedResponse` when the host's `Missing` answer names chunks outside the batch asked about or repeats one, so the owner does not upload or credit them. |
| `a_missing_answer_comes_back_without_repeats` | A `Missing` answer that names an asked chunk twice, to a batch that names it twice, comes back from `missing_chunks` with that chunk once. |
| **`red_team_a_want_hosted_answer_longer_than_asked_is_refused`** | `PeerClient::want_hosted(32)` returns `UnexpectedResponse` when the peer answers with 33 chunk ids. |

## `placed` — which records a session reads, and which queued chunks go first (2)

| Test | What it proves |
| --- | --- |
| **`red_team_a_hosts_records_are_read_from_a_random_start_and_all_reached`** | Release and the released-chunk refresh read one page of a host's records per session; from a fixed start a host holding more than a page would only ever have its first page released or refreshed. The page starts at random and every record is reached. Sabotaged by starting `holdings_from_random` at `None`. |
| **`red_team_a_long_queue_sends_the_newest_file_whole_first`** | A computer placing by measure read its short queue from a random point: a library sent over weeks had hardly a file whole on any host. With a queue longer than a page, half the page is the queued chunks of the files first in sending order: the newest file is in it whole, at every read, never a chunk twice. Sabotaged (`batch-2.json`): red. |

Authentication is not tested here. It lives one layer down, in `itsanas-tls`,
and is catalogued with that crate.

---

## `session` — what a round establishes (5)

| Test | What it proves |
| --- | --- |
| **`red_team_hanging_up_takes_no_wrong_answer_back_and_passes_nothing`** | A host that hangs up after a wrong answer failed the round, and one that hangs up before any has passed nothing. Sabotaged (`attack-net.json`): red. |
| **`red_team_a_peer_that_only_answered_the_phone_has_earned_nothing`** | See **Red-team tests** above. |
| **`red_team_a_failed_round_earns_nothing`** | See **Red-team tests** above. |
| `a_peer_that_already_held_our_data_has_earned_it` | The steady state of a host that has been storing for weeks: nothing to send, nothing to fetch, and still the most valuable peer this node knows. Requiring fresh transfer would demote every long-standing host to stranger the moment it caught up. |
| `a_peer_that_accepted_our_data_has_earned_it` / `a_peer_that_served_us_our_own_work_has_earned_it` | The two ways a peer proves it is real: it stored something, or it gave us something of ours. |

## `pulling` — what one forged chain may not stop (`session/`) (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_serving_a_forged_segment_loses_that_chain_not_the_call`** | The refresh stage of §8 2c, which the honest test server cannot play: a tampered segment in the middle of one device's chain is refused by `put_segment`, the genuine prefix before it is kept, the rest of that chain dropped and the refusal reported -- not an error that ends the pull for every other device's chain. The strict `refresh` other callers use still errors. Sabotaged (the tolerated refusal turned off): red. |
| `this_devices_own_chain_failing_to_open_is_an_error_not_a_refusal` | `apply_per_chain` on this device's own chain sealed under the wrong root: replayed (`Replay::IncludingOwn`, as `fetch_only` does) it is an error and nobody is refused; a pull that never replays it (`OthersOnly`) neither fails nor refuses on it. Refused like a stranger's, `itsanas get` succeeded, named this device as the refused one and told its owner to wait for an honest copy of their own work instead of saying their disk or key is failing -- the catalogue walk is strict on the own chain for the same reason. Sabotaged (the strict block dropped; its `OthersOnly` skip dropped): red both times. |
| **`red_team_a_device_withdrawn_while_a_replay_reads_is_not_applied`** | A machine withdrawn after its log was counted for a replay and before it is read: what it wrote until then is applied, and nothing it wrote since. Sabotaged (`scripts/sabotage/recover-37.json`): red. |

## `sweep` — what a peer is asked about (`session/`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_chunk_written_after_the_summary_is_not_restamped`** | Found by Rodin on the 4c plan: the verdict "this bucket agrees" comes from a summary taken before the re-stamp reads its rows, so a chunk written between would be recorded as held by a peer that never saw it. `restamp_agreeing` recomputes each bucket's digest from the rows it re-stamps and hands a mismatch back to be listed. Sabotaged by skipping the recomputation. |

## `relay` — parks and splices (8)

| Test | What it proves |
| --- | --- |
| **`red_team_one_account_cannot_take_every_park_nor_push_out_the_relays_own`** | §8 0v. A relay's places are finite: one account's spare devices stop at `MAX_PARKED_PER_ACCOUNT`, hosted parks together stop at `MAX_PARKED_HOSTED`, and the relay's own account still parks after strangers filled theirs. |
| **`red_team_a_caller_reaches_only_parks_of_its_own_pool_and_account`** | §8 0v, found by the red team on the diff: a splice joins a park only of the caller's own pool and account, so a hosted account cannot use the relay as an oracle on who else is online, nor use up another account's or the relay owner's parks. Sabotaged (class not compared): red. |
| **`red_team_a_splice_reserved_for_a_park_that_died_gives_its_place_back`** | A splice reserved for a park whose machine went before taking the caller gives its place back; otherwise four such races closed the relay until restart. Sabotaged (no drain on drop): red. |
| **`red_team_a_splice_ends_when_idle_or_out_of_budget_and_carries_both_ways`** | The pump carries bytes both ways over real sockets, closes a splice idle past `SPLICE_IDLE`, and one kept alive by a trickle at its budget. Sabotaged (idle ignored): red. |
| `strangers_holding_their_splices_do_not_starve_the_own_account` | Splices are counted per pool (`MAX_SPLICES_PER_POOL`): hosted callers holding theirs leave the own account's free. |
| `a_dropped_park_frees_its_place_and_a_reparked_device_replaces_its_old_one` | A park ends when its ticket drops; a device parking again replaces its old park, and the stale ticket does not remove the fresh one. |
| `the_shared_rate_holds_all_splices_together` | One byte rate is shared by every splice: four quarter-rate spends take at least 700 ms. |
| `prefixed_gives_back_what_was_read_ahead_first` | Bytes read while recognising a request are handed back before the rest of the stream. |

---

## `reading_tests` — a long log read whole, never on a peer's word (`session/pulling/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_log_cut_in_the_middle_puts_no_deleted_file_back`** | A 700-segment log cut after its first page: that page stays in the vault, nothing of it is applied, a peer that holds less of the log does not end the wait, and the next session asks for the rest only. A file created in the first segment and deleted in the last was put back meanwhile. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_a_log_too_long_for_a_session_goes_on_in_the_next`** | A session reads logs for two minutes and 256 MiB at most; what is left is counted and comes in the next. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_a_peer_that_lies_about_a_log_holds_nothing`** | A peer that says a log is endless and has no more, serves one page for ever, its end again, or another device's log: a few requests, nothing stored that was not asked for, and nothing waited for. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_a_strangers_long_log_is_not_read_whole`** | One page a session of a chain signed by a key off the roster, and the sibling's log is applied without waiting for it. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_a_host_that_invents_devices_fills_nothing`** | Of a hundred chains signed by keys made for it, a host has a few kept, one page of each and once; the sibling's log is read. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

# `itsanas-net` — two-node tests (140)

Real stores, real chunking, real sealing, real signatures, real TCP.
`tests/two_nodes/`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_file_freed_here_does_not_have_the_log_replayed_at_every_round`** | A replay that left a file out is marked with which ones, so the next round reads nothing, and one that keeps the file again gets it. Before, one freed file had the whole history replayed at every round with every peer. Sabotaged: red. |
| **`red_team_a_strangers_chain_is_not_read_to_be_passed_over`** | A chain pushed into the vault by a key off the roster is counted and its segments are not loaded: any device key can push one as long as the pledge. Sabotaged (read all the same): red. |
| **`red_team_a_chain_that_fails_near_its_end_leaves_nothing_of_its_start`** | A log read one segment at a time whose third segment is sealed under another account's key: none of its first two is applied, the segment after it changes nothing, the device is named as refused at each replay, and the other machine's log is applied. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| `measure_a_log_of_one_file_segments` | `#[ignore]`d, a measurement: a listing, the same again, and a round's replay over a sibling's log of 2,000 one-file segments, or as many as `ITSANAS_MEASURE_SEGMENTS` says. The figures for 20,000 are in the ROADMAP, M11. |
| **`red_team_edits_past_the_first_page_of_a_log_are_pulled_and_opened`** | 300 one-file segments all arrive, and the last can be fetched by name on a machine that only lists. Past 256, nothing a sibling wrote was ever applied, and it was marked as applied. Sabotaged (256 read): red. |
| **`red_team_edits_past_the_first_page_of_a_log_are_drained`** | The same for 300 segments pushed here; a file left out at first arrives once wanted. Sabotaged (which files were left out forgotten): red. |
| **`red_team_one_session_restores_the_whole_of_long_logs`** | Two logs of some 300 segments, one deleting what the other wrote: one session with one machine leaves a restored one with the same files and the traces of the deletes. It took a round per 256 segments. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_a_chain_passed_over_or_a_file_let_go_is_not_marked_applied`** | A log from a machine not yet admitted is applied once it is; a released file comes back by an ordinary pull. Sabotaged (each mark moved too far): red. |
| **`red_team_a_rename_onto_a_taken_name_replaces_it_on_every_machine`** | What a program does when it saves: the renamed file replaces the other on every machine, with no conflict copy, and the replaced one stays among the versions. |
| **`a_sync_round_records_which_peer_now_holds_this_nodes_data`** | The replacement for a coordinator-published node set, end to end over a socket. Without it the repair loop has no idea whether a chunk exists anywhere but on this disk, and the honest answer to "is my data safe?" is "no idea". |
| **`a_peer_that_already_had_the_data_is_still_recorded_as_holding_it`** | The property that makes the ledger converge rather than only grow. A device restored from its recovery phrase learns where its data lives by *asking*, instead of re-uploading its whole store to find out — and the answer costs nothing extra, since it is the same round trip that decides what to send. |
| **`a_host_that_refuses_to_store_is_not_recorded_as_holding_anything`** | A node that pledged nothing still answers, because refusing to host does not stop it being a peer. Recording it as a holder would let a node believe its data was replicated onto a machine that declined it — the worst possible error, indistinguishable from safety until the local disk dies. |
| **`red_team_a_host_that_keeps_discarding_stops_getting_free_uploads`** | The attack auditing alone does **not** stop. Accept, delete, wait: the audit catches it every round and the owner re-uploads every round, so the host pays nothing and the owner pays a full upload each time. The more data the owner has, the more it costs them. Detection without memory is not a defence. |
| **`red_team_a_stranger_is_not_told_which_chunks_this_node_has_lost`** | An attack that repair itself introduced. Asking a peer "do you have chunk X?" tells it this node does not. The ids are blinded so nothing about the content leaks — but *which chunks now exist only on hosts* is precisely the list to delete to destroy somebody's data, and the first version asked every peer it connected to, strangers the discovery loop had just dialled included. A peer is now asked only about chunks the ledger already records it as holding, which discloses nothing it did not tell this node itself. |
| **`what_doctor_finds_is_what_repair_fixes_first`** | Two detectors that ignored each other. `doctor` knows every local loss in one pass; the daemon's sampling scan needs fifty-five days to reach a given chunk on a terabyte store. Somebody running `doctor` because a file would not open therefore learned the answer and had no way to act on it. They now share a queue, and a loss `doctor` found is repaired in the next round rather than eventually. |
| **`a_disk_that_quietly_lost_a_block_gets_it_back_from_a_host`** | The half of repair that pushing cannot do. `push` restores *replication* by offering a peer what the peer lacks; it can put nothing back on **this** disk, and a chunk missing here is the one failure the placement ledger was built to survive. A dropped block, an inode lost to a power cut, a partial restore: the file is unreadable, the bytes are on three other machines, and until now nothing reached for them and the only cure was a human running `doctor` and knowing what to do next. |
| **`red_team_one_forged_chain_does_not_stall_the_pull_of_the_others`** | §8 2c, end to end. A host keeps, beside an account's genuine chain, one it made up: a free device key signing a segment under the victim's user id, its body sealed under another account's key. The signature verifies so the vault keeps it; the body does not open, and that used to fail the whole pull -- the genuine file never arrived, on this round or any later one, because the forged segment is replayed from the vault. Now the genuine file is adopted, the round reports `refused_chains: 1`, and does so again on the next round while new honest work still arrives, naming the stranger's device. Sabotaged (the refused chain propagated again; the count reported as 0; the names left empty while the count stays): red. |
| **`red_team_a_forged_chain_pushed_into_the_vault_does_not_stall_drain_vault`** | §8 2c, the push door. A sibling behind NAT is learnt only from what it pushes, and `drain_vault` is what applies it, every daemon loop and in `backup restore`. A stranger's forged segment pushed beside it failed the whole drain, on every loop for good. Now the sibling's file is adopted and the drain reports and names the refused chain. Sabotaged (`drain_vault` back on `apply_segments`): red. |
| **`red_team_a_forged_chain_does_not_stop_fetch_only`** | §8 2c, the on-demand door: `chunks_for` then `fetch_only`, as `itsanas get`, the phone's open and a budgeted round do it. A metadata round leaves the forged segment in the victim's own vault, and both the lookup and the fetch failed on it, so a file the account had could not be opened on any later day. Now the file arrives and the fetch names the refused device. Sabotaged (the catalogue walk strict again; `fetch_only` back on one `apply_replaying`): red both times. |
| **`red_team_a_peer_that_trickles_cannot_hold_the_caller_past_its_budget`** | A peer opens a TLS record announcing 16 KiB and sends it one byte a second, so no single read ever reaches the 30-second timeout. Until `PEER_SESSION_BUDGET` (300 s, the daemon's whole conversation with one peer) such a peer held a daemon's round for as long as it kept going: 45 minutes on a laptop on 2026-10-06, with an older-build node behind a VMware adapter, while none of its files left and none of its peers' were written. With a 2 s budget the caller is refused within 10 s. Sabotaged (the budget ignored): still connected after 20 s, red. |
| **`red_team_a_relay_that_serves_noise_is_not_written_down_as_a_holder`** | Same liar, over the real transport. The pull recorded every chunk a peer *answered* as held by it before anything checked the bytes, so the ledger counted a copy that does not exist and repair would ask the liar first; and the file was adopted. Now only chunks on this disk afterwards are recorded, and the file stays absent. |
| **`red_team_a_file_refused_for_room_is_fetched_once_room_is_made`** | A 300 KB file pulled over the wire by a device whose disk ceiling is 10 KB is deferred, not written, and the chain stays unapplied; with the ceiling lifted the next `session::pull` brings the file. Sabotage: the applied markers moved even after a deferral (red: the file never arrives). |
| **`red_team_a_relay_cannot_poison_a_chunk_on_the_ordinary_pull_path`** | The same attack as the repair one, through the door the repair defence did not cover. `accept_chunk` verifies; a second method wrote peer bytes unverified and argued that a chunk which fails to open is caught later by `read_file`. It is not caught later, and the reasoning against it had already been written fifteen lines away: noise under a real address makes `has_chunk` true, so nothing looks for the real bytes — not the repair scan, which checks presence, and not `doctor`, whose recorded loss the next scan clears because the blob is now there. That path is every chunk of every sync. |
| **`red_team_a_host_cannot_answer_a_repair_request_with_rubbish`** | A host cannot read what it stores, so its one route to destroying data is to wait for a repair request and answer with noise. Written unverified, those bytes would make `has_chunk` true, the scan would stop looking, no other peer would ever be asked, and a **recoverable** loss would become permanent — strictly worse than refusing to answer. The bytes are opened and re-addressed before anything is written, and a host that answers with something else loses that record. |
| **`a_failing_assertion_inside_a_server_scope_fails_rather_than_hangs`** | The harness under every test in this file. A panic used to skip the line that sets the shutdown flag, so `thread::scope` joined an accept loop that never stopped and the suite reported a **hang**. Every red-team test here runs inside `with_server`, so for as long as this was broken, a test that caught an attack reported a timeout — and a timeout is what everybody retries and nobody reads. Found by sabotaging a verification step on purpose and watching the suite hang instead of fail. `itsanas-coord`'s harness has had the guard, and the rationale written above it, since its server was written. |
| **`a_replacement_device_pulls_a_whole_corpus_back_from_a_stranger`** | MVP acceptance test D, the half nobody had checked. Recovery from a passphrase restores the *account* — the user id, the keys, the ability to speak — and says nothing whatever about whether the files come back, which is the only part the user cares about. A machine writes a corpus, edits one file, deletes another, uploads to a host belonging to somebody else, and is destroyed; a replacement built from the same master secret with a **new device id** pulls. Contents byte for byte, the edit rather than the original, and the deletion as a deletion — that last is the one that fails quietly, because a restore which resurrects everything you ever deleted looks exactly like one that worked. It also asserts the restored device knows *where* its data lives, which is what found that a pull recorded no holders at all. |
| **`red_team_a_host_that_keeps_only_what_it_expects_to_be_asked_is_caught`** | The same attack as the unit test above, end to end over a socket, against the exact set the old rule would have named: the host keeps the sixteen lowest chunk ids out of 58 and deletes the rest. Under the old rule it survived every round for ever. |
| **`a_paused_host_that_starts_answering_again_is_sent_data_again`** | The way back, on a store of a hundred chunks rather than one. A paused peer is offered one chunk a round; the first version left the audit to *find* it in the ledger, where it sat as one fresh record among the thousands the peer is paused for, so every question landed on something it had already lost and the sanction never lifted — a ban wearing the words of a suspension. The probe is now written down and is the only thing a paused peer is asked about: accept, answer, cleared, in two rounds. **The earlier version of this test used a 37-byte file** — one chunk, one record, the single case where finding the probe is guaranteed — so it passed while the mechanism it named did not work. |
| **`red_team_an_own_device_that_let_chunks_go_is_not_called_a_liar`** | One of the account's own devices (a roster member: a phone or a key over its budget) that let chunks go loses those holder records and nothing else: no failure, no pause, and a sanction recorded before it joined the roster is neither shown nor kept. Before, such a device turned every machine of the account orange, and nothing it did could lift it. Sabotaged three ways (a member's failure counted, its old sanction shown, membership read as false): red each. |
| **`red_team_bytes_this_disk_spoilt_judge_no_host_and_are_sent_to_none`** | Chunks gone bad on the owner's disk: the host that holds them whole fails no audit, repair brings them back from it, a machine that asks for them is given none, and none is sent to the next host. Sabotaged (compare with what is on the disk; send it; serve it) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_host_that_threw_the_data_away_stops_counting_as_a_holder`** | The attack that costs nothing: accept everything offered, delete it immediately, keep claiming the space. A node trusting its own ledger would believe its files were on three machines while two held nothing, and find out on the day the third disk died. The audit withdraws the record, the chunk shows as under-replicated, and the same round re-uploads it. |
| **`an_audit_never_asks_about_a_chunk_it_could_not_check`** | Verifying a proof means re-deriving the sealed bytes locally. Challenging on a chunk this device has collected would fail for a reason that is nothing to do with the peer, and would withdraw an honest record. |
| `an_audit_confirms_a_host_that_is_still_holding_the_data` | The ordinary path: evidence becomes proof, for the moment it is asked. |
| **`a_metadata_round_makes_the_file_listable_before_it_is_downloaded`** | The behaviour everyone expects from a phone: everything listed, tap one to download it. Before the catalogue, a metadata round left the file invisible — deferred means no index entry, and a client on a metered connection could show nothing at all. |
| **`red_team_a_phone_hosts_another_account_and_in_its_reserve_only_answers`** | The daemon's loop on a phone's node: another account stores chunks on it and audits them, and in its battery reserve (20% or less) it answers the audit and takes in nothing new. |
| **`red_team_the_coordinator_introduces_hosts_that_offer_space_and_nothing_else`** | A member is told of another account's machine that offers space: not their own, not one offering nothing, no address leading to a private network. |
| **`red_team_release_does_not_rest_on_silent_low_presence_holders`** | Holders that passed audits and then went silent for over `LIVE_FOR` no longer allow a release. |
| **`red_team_switching_off_declares_nothing_and_forgets_nothing`** | Switched off, a machine declares no space and keeps the value; every setting survives the file. |
| `a_default_file_says_nothing_of_the_hosting_settings` | A machine that never touched these writes no line an older version would refuse. |
| **`red_team_a_refused_form_changes_nothing_and_the_switch_keeps_the_space`** | One bad value keeps the whole form out, and the switch never forgets the space offered. |
| `the_form_reaches_every_setting` | Each field of the form reaches its setting. |
| **`red_team_a_sealed_passphrase_opens_for_the_person_and_leaves_no_clear_copy`** | Sealed behind the system's unlock: the clear copy is gone, another key opens nothing, and switching off puts the passphrase back. |
| **`red_team_a_seal_that_cannot_be_opened_never_replaces_the_passphrase`** | A refusal, or a system answering differently twice, leaves the passphrase where it was. |
| **`red_team_a_seal_replaces_the_one_before_whole`** | The seal is written beside its place, synced and renamed before the clear passphrase goes: a hard link keeps the old bytes. Sabotaged (written straight over it): red. |
| **`red_team_a_passphrase_changed_while_sealed_is_the_one_the_seal_gives`** | A passphrase changed while sealed is sealed again; a refusal or another key changes neither the keystore nor the seal. |
| **`red_team_three_accounts_at_sign_in_ask_the_system_once`** | Three accounts whose services start at sign-in ask Windows Hello or Touch ID once, the key then kept under the sign-in's own protection; a kept key that no longer opens the seal is dropped and asked again; a refusal opens nothing. Sabotaged (what is kept ignored): red. |
| `a_key_protected_for_this_user_comes_back_and_is_not_kept_in_clear` | Windows only: the key kept for the next start goes through DPAPI for this user and comes back the same, and the protected bytes do not hold it. |
| `the_legal_texts_are_served_and_linked_from_both_screens` | The three texts are in the program, and on the first screen and in Settings. |
| **`red_team_signing_out_stops_the_loop`** | Signing out on the page ends the loop, whichever shell started it. |
| **`red_team_a_chosen_pace_never_beats_hosting_on_battery`** | The hosting loop holds a chosen minute to its hosting pace on battery, in the reserve and on a metered link; charging on Wi-Fi it holds nothing, hosting having taken the choice in. Sabotaged (no floor while hosting): red. |
| **`red_team_a_personal_device_runs_no_loop`** | Switched off with nothing held, the loop stops and no listener stays open. |
| **`red_team_hosting_never_spends_a_low_battery_or_an_unallowed_data_plan`** | Over every combination of conditions and settings: nothing runs at the battery floor or with no network, and a metered link never takes in or goes past its allowance. |
| **`red_team_switching_off_keeps_answering_for_what_it_holds`** | Switched off while holding other members' copies, a machine goes on answering for them. |
| `a_phone_on_battery_takes_in_and_its_reserve_only_answers` | The three modes: charging or on battery above the reserve, on a free connection, a phone takes in; in its reserve (`RESERVE_PERCENT`, 20%) it answers only. |
| `the_floor_decides_low_the_reserve_follows_and_charging_never_is` | The owner's battery floor decides `Low`, the reserve above it up to 20%; charging never is. |
| **`red_team_a_battery_wavering_at_the_reserve_edge_keeps_its_state`** | Red team of 2026-12-09: a reading wavering 20/21 % stopped and restarted the hosting loop at every tick. The state holds until the reading is `POWER_HYSTERESIS` points past the edge it crossed; going down and plugging in or out are at once. Sabotaged (`batch-2.json`): red. |
| **`red_team_a_file_only_listed_here_can_be_deleted_from_the_account`** | A phone that holds only the listing deletes a file: it stops being listed, and the deletion reaches the machine that holds it. |
| **`red_team_a_delete_of_a_listed_file_loses_to_an_edit_it_did_not_see`** | An edit the phone had not seen survives its deletion on the laptop, and is listed on the phone again. |
| `deleting_what_the_account_does_not_have_deletes_nothing` | A path nobody has gets no tombstone. |
| **`red_team_a_folder_renamed_on_a_phone_that_holds_nothing_moves_on_the_laptop`** | `itsanas mv` on a phone that only lists the account: the folder's two files are listed at the new place on the phone, open there on the laptop, and the old names are gone. Sabotaged (no delete of the old name; no upsert of the new): red each. |
| `a_rename_does_not_lose_an_edit_it_did_not_see` | A rename that met an edit it never saw keeps the edit under the old name; the new name has what was renamed. The rule is `remove_unheld`'s, sabotaged in the test above it. |
| **`red_team_a_rename_follows_the_edit_it_did_not_see`** | The phone that renamed a file it only listed learns that it had been edited, and gives the new name the edited version: the one it had renamed may be collected everywhere, a name with no content. A file written at the old name since stays there. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| `a_rename_onto_a_taken_name_moves_nothing_and_a_rename_keeps_the_date` | A rename never replaces a file (the taken name is said, both files unchanged), never moves into the account's own files, answers "no such file" for nothing, and keeps the file's date. Sabotaged (no taken check; the rename's date written): red each. |
| **`red_team_an_earlier_version_brought_back_on_a_phone_replaces_the_newest_everywhere`** | `itsanas versions --restore` on a phone that holds an earlier version and only listed the newest: the laptop then has the earlier one, with no conflict copy beside it. Sabotaged (the version advanced from what the phone holds alone, not what the log shows): red. |
| `a_file_deleted_for_good_comes_back_from_a_machine_that_still_holds_it` | A file deleted for good lists its last version, not current, and comes back on every machine from the one that still holds its chunks: nothing collects them but `itsanas gc`. |
| **`red_team_a_version_never_held_here_comes_back_from_another_machine`** | A phone that only listed a file brings back the earlier version the laptop wrote: `session::fetch_version` asks the laptop for each missing chunk, checks it as any chunk (`accept_chunk`), and the version is the file on both machines (§8 15: a version came back only on a machine that had kept every chunk). Sabotaged (`fetch_version` answers true without fetching): red. |
| `a_version_no_machine_holds_stays_out` | Collected on the laptop too: nothing comes, nothing is published, the file stays as it is. |
| **`red_team_a_machine_of_the_oldest_release_in_the_window_still_syncs`** | A machine offering peer protocol 4, the oldest the window keeps (written out in the test), pulls, pushes, is pulled from and has a host keep its data: a member a month behind is not cut off (§8 18; `PeerClient::connect_offering`). Sabotaged (`MIN_PROTOCOL_VERSION` raised to 12): red. |
| **`red_team_a_version_comes_back_from_a_host_and_never_from_its_noise`** | The account's machines gone, a host of another account that keeps the version's chunks gives them back, and one that answers with noise gives nothing: no chunk is stored, nothing is published (§8 15). Sabotaged (a refused chunk counted as fetched): red. |
| `a_file_only_listed_here_is_fetched_from_a_host` | `fetch_only` against a host of another account: a file the account's machines no longer serve opens from the copies a stranger keeps. `itsanas get` and the phone ask the coordinator's hosts once every machine of the account was tried. |
| **`red_team_a_version_whose_chunks_are_gone_is_never_brought_back`** | After `itsanas gc` collected a deleted file's chunks, its version says `not here` and is never published again: every machine would list a file that opens nowhere. Sabotaged (the check that its chunks are here dropped): red. |
| **`a_metadata_round_learns_what_changed_without_downloading_it`** | The other half: nothing is fetched, nothing is half-written, and a later round on an unmetered connection completes it. Writing this test is what found that deferred work was never retried. |
| **`a_delete_racing_an_edit_still_leaves_the_file_listed`** | The listing applies the same asymmetry as the merge engine. A listing that hid a file the engine is about to keep would tell somebody their edit was lost. |
| **`a_file_deleted_elsewhere_is_never_offered_for_download`** | A client that listed a file deleted last week, and fetched it when tapped, would have resurrected it. |
| `a_metadata_round_offers_the_log_but_sends_no_chunks` | The upload direction: a photo taken on mobile data does not upload itself, and the peer still learns it happened. |
| **`two_nodes_sync_a_file_over_a_real_socket`** | The M4 exit criterion. |
| **`red_team_an_audit_answered_away_is_no_failed_audit`** | A host whose vault disk is away answers an audit with `Refused(HOSTING_AWAY)` ("this machine's hosting disk is away; ask again later"). The audit client maps that refusal to `Err`, the same as an unreachable host, never to a failed audit that would count against it. Sabotaged (refusal read as a failed audit): red. |
| **`red_team_a_trickled_handshake_is_cut_off_by_the_node_listener`** | The deadline is unit-tested in `itsanas-tls`; this proves the node's listener applies it. Going back to plain `accept` left every other test green, which is how the Rodin audit of 2026-09-17 found the gap. Fails when the listener ignores its deadline. |
| **`red_team_one_device_leaves_connections_to_the_others`** | One device key is served eight connections at once, and another device is answered meanwhile. Sabotaged (`scripts/sabotage/attack-connections.json`): red. |
| **`red_team_a_peer_says_its_application_mode_as_it_is_and_an_older_one_is_never_asked`** | `AppMode` (protocol 13, HANDOVER §8 00) answers the host's own switch, on and off, and a host at 12 with the switch on is never asked: the client reads `None`, and the connection still serves the round after the question. A machine that says `on` is dialled every minute by its peers in application mode, so a wrong answer either way costs copies or a dial storm. Sabotaged (the answer `on` whatever the switch; the client's `spoken < 13` gate removed): red each. |
| **`red_team_a_peer_speaking_protocol_5_is_never_asked_for_presences`** | A machine not yet on protocol 6 does not know `Presences`: asking costs a refusal a round, or a dropped connection if it misparses. `PeerService::speaking_at_most(5)` stands in for it and a counting `Relay` records every question: a v6 service is asked once (the control), a v5 one never, and the client reads its silence as `None`. Sabotaged (the client's `spoken < 6` gate removed): red. |
| **`red_team_connections_that_say_nothing_do_not_stop_a_node_serving_others`** | The listener served one connection at a time, so one silent TCP connection held it for the thirty-second read timeout, and one every thirty seconds made the node undialable for everybody, for free. Harmless on a home network, an off switch on a forwarded port. With three silent connections open, an honest peer must authenticate and get an answer within five seconds. Fails, after thirty seconds, when the listener is made serial again. |
| **`a_device_takes_the_files_it_asked_for_and_none_of_the_others`** | The ordinary case for a phone, not an edge case: a few gigabytes free against an account of hundreds. The device names what it wants and the source declines everything else, so the merge engine treats the rest as it treats a sleeping peer — deferred, nothing half-written, still listed for a client to fetch on demand. This was a byte budget inside the pull, which stopped when the allowance ran out and therefore kept whatever the log replayed first; deciding *which* files is now `itsanas_policy::keeping`, and this is the network half. |
| **`a_second_push_offers_nothing_and_says_so`** | Found by reading three machines' daemon logs after an upgrade: "sent 400 B (0 chunks, 1 segments)" every five minutes on a fleet where nothing was happening. A push offered the whole chain every round whatever the peer held, the vault refused each already-held segment with a chain-break, and `store_segment` maps every refusal to `false` — so the waste was invisible from the pushing side and grows without bound as the chain does. Fails when the resume is removed. |
| **`a_round_that_has_nothing_to_say_says_it_in_one_hash`** | The cost that made a terabyte impossible: a round asked its peer about every chunk it held, every time — a two-thousandth of the account per round, a hundred and forty gigabytes a day at a terabyte, to learn what is almost always "nothing has changed". Asserts the idle round lists **zero** chunks, that a change lists a slice rather than the account, and that the periodic ledger walk still happens — because a round that never touches the ledger lets every record age out of countable in silence, and `release` destroys local data on the strength of them. Fails when the reconciliation is bypassed. |
| **`red_team_a_change_asks_only_about_what_the_peer_has_not_confirmed`** | Listing a named bucket whole cost 2.1 MB per bucket at a terabyte, so one saved photograph cost 2.1 MB a peer and the 100 MB/day budget bought three megabytes of change a day. After a full round, a new file must ask about exactly its own new chunks, though confirmed chunks share their buckets (the fixture asserts they do). Red when the freshness filter is removed, and when a bucket's range starts past its first chunk. |
| **`red_team_a_chunk_the_peer_silently_dropped_is_found_by_the_next_full_walk`** | What narrowing gives up, and its bound: a narrowed round does not ask about a chunk the peer confirmed recently and then threw away in silence; the full walk, due every `REFRESH_AFTER` (inside `LIVE_FOR`), must, and puts it back. Red when the freshness filter reaches the full walk -- the drop would then go unseen by the sweep for good. |
| **`red_team_a_full_peer_is_not_sent_what_it_refused_round_after_round`** | A refusal leaves no holder record, so a host with a smaller pledge was asked about every chunk it lacked and sent each one's bytes, refused, every round -- the unheld remainder of a terabyte every five minutes against a phone. Asserts the round stops at the first refusal, the next round sends nothing and asks only about what the host is recorded as holding, and after `FULL_RETRY` one round probes again. Red when any of the four is removed: the in-round stop, the remembered refusal, the record filter, the retry. |
| `a_push_has_several_chunks_on_the_way_and_finds_out_with_one` | One chunk goes first, then one more for each taken, up to `CHUNKS_ON_THE_WAY` (`MOST_ON_THE_WAY` while the answers come quickly); each answer is told of its own chunk, and the connection answers the next question in step. Sabotaged (one at a time; all at once from the start): red both. |
| **`red_team_half_a_library_sent_is_its_last_photos_whole_not_half_of_each`** | A host with room for part of a library holds the last photos whole, and neither the oldest nor the film. Sent by chunk id, half a library on the other side was no photo at all. Sabotaged (the walk by id alone): red. |
| **`red_team_a_backlog_longer_than_a_session_leaves_time_for_the_rest_of_the_round`** | The host hung up at `PEER_SESSION_BUDGET` in the middle of a long sending: the round failed, the machine read as not reached, and what it had was never asked for. With no time left for chunks the log still goes, the pull still runs, the report says `more`, and the next push sends every chunk, so a walk cut short is not noted as done. Sabotaged (`backlog.json`): red. |
| **`red_team_a_batch_stops_in_the_middle_and_the_next_session_goes_on_from_there`** | A batch is up to a thousand chunks, minutes on a slow line: the time is looked at between two chunks. A walk cut short keeps when it began, so the next session asks only what was not heard since, and a long account's walk ends. Sabotaged (`backlog.json`): red. |
| **`red_team_a_log_blocked_by_one_oversized_segment_is_sealed_again_and_sent`** | A chain holding a segment larger than a frame, made before flushes were split, with another after it: the push seals its end again in parts, the host holds the chain to its tip, and no entry is lost. The chain is no shorter than the length already signed, a second sealing changes nothing, and a machine restored from a backup that holds the old end is not taken for a twin. Sabotaged (`backlog.json`): red. |
| **`red_team_a_refused_chunk_is_offered_once_a_round`** | A host where the account's share is spent refuses chunk after chunk: each is sent to it once in the round, not once with its file and once in the walk by id. Sabotaged (the refused ones not left out): red. |
| **`red_team_a_line_that_drops_in_a_batch_keeps_the_record_of_what_was_taken`** | The line is cut half-way through a batch: what the host took is recorded, so the next session goes on from there. Sabotaged (the failure returned before the records): red. |
| **`red_team_chunks_asked_for_ahead_come_in_order_and_a_failure_leaves_no_answer_behind`** | A restore asks for sixteen chunks before the first comes: each is told of its own address, one the host lacks included, and a disk that fails on this side leaves the connection in step. Sabotaged (stop reading at the failure): red. |
| **`a_peer_that_never_agrees_still_gets_its_ledger_walked`** | The defect a review found in the first reconciliation, and the one that would have reached a person as "ITSaNAS says my data is nowhere and refuses to free any space". The freshness guard was consulted only in the branch where the two sides *agree* — and a peer whose storage budget is smaller than the account disagrees on every round, by design, so the walk was never due, never performed and never stamped. Fourteen days later `coverage` reports no copies and `release` refuses, on an account where nothing has gone wrong. Fails when the guard goes back inside the arm. |
| **`a_file_this_device_never_downloaded_can_be_fetched_when_it_is_asked_for`** | The capability the storage budget rests on, and which did not exist when the budget shipped: a device lists a file it does not hold, and opening it goes and gets it — that one file, not the account. Without this, `keep` produces files that are visible and unopenable, and a phone client is a browser for things you cannot read. |
| **`a_file_this_device_made_and_released_can_be_fetched_back_from_a_host`** | The worse half of the same defect, and the one that only showed itself once the listing was fixed: opening a released file still answered "no such file" while two hosts held it. `apply_segments` skips a device's own chain, on the reasoning that its own state already reflects it — untrue the moment content can be released. A listed file that cannot be opened looks like corruption; a file that is not listed looks like a device that has not synced. Fails when the replay mode is put back to `OthersOnly`. |
| **`red_team_a_file_renamed_while_the_log_waits_opens_under_its_new_name`** | A file this machine only lists, renamed while its log waits to be compared, is fetched and opens under the new name; nothing is sealed for it. Sabotaged (read what is sealed alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`a_release_rests_on_two_real_peers_and_notices_when_one_stops_holding`** | The test this repository did not have, and the reason three defects in the release path were found by hand on a Raspberry Pi and none by 683 tests. Every other release test writes the holder ledger directly — a device that never spoke to anything — and reads it back, which is sound for testing the *choice* and useless for testing the release: a release never fails on the choice, it fails on the provenance of the evidence. Here two real hosts take a copy over two real sockets, the release decides from what those exchanges left behind, one host then throws the chunk away, and the next round has to notice — which no audit could, because a challenge is checked against a local copy this device released. Fails when the ledger sweep is removed. |
| **`the_side_that_dialled_ends_up_hosting_too`** | The reciprocal half, and the test that decides whether somebody behind a router they do not control can take part at all. Only one of the two nodes runs a server, which is the same asymmetry NAT produces. Before `host_for` existed the dialling side could only give its data away; now its vault grows. Fails if the offer is emptied. |
| **`the_owner_learns_who_is_holding_after_a_reciprocal_round`** | Taking the chunks is half of it. An owner that does not record where its copies went cannot audit them and will keep asking somebody to hold what is already held. Measured through `under_replicated`, before and after. |
| **`red_team_a_vault_already_at_its_pledge_takes_nothing_more_on`** | `host_for` reads the vault's running total; if it forgot what is held, a full host would be given a whole pledge of room again every round. A vault holding 1 MiB for a stranger on a 1 MiB pledge takes nothing. Fails when `held_bytes` returns 0. |
| `a_pledge_of_nothing_takes_nothing_on` | Hosting stays opt-in over the new path: a node that offered no space must not have its disk filled by a peer that asked nicely. Fails when the pledge is ignored. |
| **`a_host_stores_a_strangers_data_and_cannot_read_a_byte_of_it`** | Alice's whole corpus pushed to Bob's node, then every byte Bob holds scanned for Alice's canary. |
| **`a_host_relays_one_device_to_another_that_it_never_met`** | The architecture's whole reason for existing, over a socket: the Pi pushes and powers off, the VM pulls the Pi's work from a host it has never met. |
| **`syncing_twice_transfers_nothing_the_second_time`** | Without the have/missing exchange this re-uploads everything every round, which at real sizes saturates the link forever. |
| **`concurrent_edits_on_two_machines_converge_over_a_socket`** | The convergence property, through the real protocol, so a transport bug that lost or reordered work shows up. |
| **`a_peer_cannot_push_a_forged_segment_into_a_host`** | End to end, not just at the service layer. |
| **`a_storage_challenge_works_over_the_wire`** | Including that the owner re-derives the expected bytes rather than keeping a second copy — which is what makes remote audit possible at all. |
| **`a_malformed_request_gets_a_refusal_rather_than_a_dropped_connection`** | A peer cannot kill a sync round by sending something silly. |
| **`a_host_that_has_pledged_nothing_refuses_to_store_but_still_answers`** | Refusing to store does not make a node stop being a peer. |
| **`red_team_a_host_that_refuses_everything_is_not_reported_as_nothing_to_send`** | Found by the acceptance bench, whose E, F and G failed on nodes that had pledged nothing while every round said there was nothing to send. The push report counts refusals apart from "already held" and names the reason — `PledgeFull` for the host's `PLEDGE_EXHAUSTED`, which both sides share as one constant. Fails when the count or the reason is dropped. |
| **`red_team_a_cloned_key_image_stops_writing_and_a_copy_behind_does_not`** | One key image on two disks, both in use: the account's log forks on that key and every host refuses the second copy's segments for ever, in silence. The twin finds, in the host's copy of its own chain, a segment signed by its own key at a position where its chain holds another (`forked_segment`), records it (`Store::note_twin`, which checks the signature itself, so no peer's word stops a machine), writes and seals nothing more, and keeps what it held. A copy that is only behind (same key, nothing written) is no twin. Sabotaged (no fork found; a chain only behind called a fork): red each. |
| **`red_team_a_machine_put_back_to_an_older_image_takes_back_its_own_log`** | A machine put back to a snapshot takes from a host the rest of its own log: files added, edited and deleted since are as they were, and what it writes next reaches the account with no twin. Sabotaged (leave the longer log there; take it and never apply it) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_log_taken_back_is_applied_later_and_never_over_what_waits`** | Over a metered line the log is taken and its files come at the next round that moves content; a change written here and not sealed yet goes after it. Sabotaged (take the log over what waits) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_a_machine_put_back_writes_first_goes_after_its_own_log`** | A machine put back to a snapshot writes, deletes and starts again before it meets anybody: nothing is sealed, then all of it goes after the log a host has. The newer version of a file edited on both sides stays beside, one written the same is one file, and another machine sees the same. Sabotaged (seal at once; keep the old numbers) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_was_unsealed_in_the_image_and_sealed_since_is_not_written_twice`** | A snapshot taken while writes wait, which the machine sealed since: put back, it takes them from its log and does not write them again. The newer text keeps its name, a deleted file stays deleted, and an edit made after the restore on a file that waited makes no copy, here and on another machine. Sabotaged (number them again; say the edit did not know them) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_an_image_taken_while_a_log_waited_writes_nothing_twice_either`** | The same of an image taken after a first restore, whose writes were sealed under other numbers: nothing is written twice, and a newer version of a file edited on both sides stays beside. Sabotaged (know them by their number; call its own numbers known) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_file_no_sealed_log_names_is_not_let_go_of`** | Two machines prove they hold a file whose log entry still waits for a third: the copy here is not let go of. It is once the entry is sealed. Sabotaged (ask for proofs alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_an_edit_on_an_old_file_never_replaces_the_newer_one_unread`** | An edit made between a log taken back and its files leaves the newer version beside it, here and on another machine; a file saved as it already is makes no copy. Sabotaged (write after the version that is here alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_host_with_the_start_of_the_log_does_not_have_the_rest_forked`** | On a disk put back, a first host has the start of the log alone: what is written waits for the other that may hold more, and goes after it. Sabotaged (seal once one of them agrees) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_two_live_copies_that_compared_their_logs_are_still_caught`** | Two disks with one key that both compared their log with a host, then write apart: the second to come is a twin. Sabotaged (go past a segment that forks) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_machine_that_met_nobody_yet_works_and_keeps_all_it_writes`** | Forty files written over four restarts with nobody met are all there and in no segment; the first host met, when no other is known, gets them and another machine reads them. Sabotaged (wait for one that holds the log) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_machine_only_dialled_learns_of_its_log_from_who_asks`** | A machine of the account whose copy ends in this log lets it be sealed; one whose copy ends where nothing here does has it wait and be taken back. A stranger's question changes nothing. Sabotaged (learn nothing from what is asked) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_who_is_up_to_date_with_a_machine_only_dialled_lets_its_log_go_on`** | A computer that dials nobody starts again; the phone that has all of its log says so at its next contact, and what the computer wrote meanwhile is sealed then and there at the contact after. Sabotaged (say nothing of being up to date) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_file_crosses_a_slow_throttled_path_within_the_round_budget`** | A member in China syncing with their machine in France, simulated (`itsanas_testkit::path`): 250 ms there and back, 64 KiB/s, the daemon's `PEER_SESSION_BUDGET`. A file of several chunks comes across whole. Sabotaged (a two-second budget): red. |
| `a_larger_file_survives_the_wire_byte_for_byte` | Multi-chunk fetch and reassembly. |
| `a_peer_asking_about_an_unknown_user_gets_an_empty_answer` | No invented chains over the wire either. |
| **`a_node_on_every_interface_serves_an_ipv6_caller_and_an_ipv4_one`** | A `PeerServer` bound to `0.0.0.0:0` serves a caller dialling `[::1]` and one dialling `127.0.0.1` on the same port (skipped with no IPv6). On Windows those are two sockets; red there before the fix (refused), and sabotaged by accepting from the first socket only: red. |
| `a_replacement_device_pulls_a_whole_corpus_back_from_a_stranger_in_measured_mode` | The restore test again with `placement = measured`: a stranger the restored account never measured is outside the roster and still takes every chunk that had no proven copy anywhere. |
| **`red_team_a_version_brought_back_after_a_newer_edit_arrived_is_the_one_shown`** | When the laptop makes a newer edit between the phone listing an essay's versions and bringing one back, the version that reaches the laptop is the one the phone was shown (brought back by its id, not its list position), and an id that names no version brings nothing back. |
| **`red_team_one_version_alone_is_current_when_the_content_is_the_same`** | A file added twice with the same content is two versions with one current, so the earlier one can be brought back; written apart on two machines, it is one file and still one version is current. Found by `VersionsTest` on the emulator: both were called current and neither offered Bring back. Sabotaged (every version of that content called current): red. |
| **`red_team_a_host_lending_no_more_is_offered_one_chunk`** | Over a real socket, a host whose claim book refuses every store with `UNPROVEN_FULL` is offered one chunk of the four waiting, stores nothing, and the push reports `Refusal::Unproven`. In the field, about nine hundred refused chunk bodies went to such a host per round, and the owner read "a segment that does not verify". Sabotaged (`lasting` dropped from `full.yes` in the sweep): red. |
| **`red_team_a_file_pushed_through_cuts_arrives_whole_and_is_not_sent_twice`** | A 6 MB file pushed over a line cut every 200 kB to 1.2 MB, by an end of stream then by resets, arrives whole, and the bytes carried are the file's plus at most the chunk under way at each cut. It held already. |
| **`red_team_a_file_pulled_through_cuts_arrives_whole_and_is_not_sent_twice`** | The same in the other direction, by a pull and by a file asked for on demand (`get`). It held already. |
| **`red_team_a_slow_line_that_moves_is_not_given_up`** | At 32 kB/s and half a second each way, one session longer than `IO_TIMEOUT` ends well: the timeout is for silence. It held already. |
| **`red_team_a_silent_line_is_given_up_within_the_stated_time`** | A line that goes silent without closing is given up within `IO_TIMEOUT` (30 s), and a new session goes through once it is back. |
| **`red_team_a_stop_ends_a_session_that_waits_or_sends_on_a_silent_line`** | `Limits::halt` ends a session within a second or two, blocked reading or blocked writing. A stop or a pause waited for the thirty seconds of a silent machine, or the five minutes of a slow one. On Windows neither a shutdown from another thread nor a write timeout does it, hence the write that never blocks. Sabotaged (`bad-network.json`): red. |
| **`red_team_a_stopping_listener_does_not_wait_for_a_peer_that_says_nothing`** | A stopping listener gives the answers under way two seconds, then ends every session: a caller connected and silent held the stop for thirty. Sabotaged (`bad-network.json`): red. |
| **`red_team_a_session_with_nothing_new_does_not_read_every_record_of_the_machine`** | 300 files and 300 segments on a host that holds them all: once a session has found every recorded chunk on this disk, the next reads under a quarter of its bytes and under 64 KB, counted at the storage backend with next to no cache. Before, each session read every record of the machine and looked for each chunk on the disk, and read this one's whole log. Sabotaged (the records, or the log, read again): red each. Plan: `scripts/sabotage/idle-session.json`. |
| **`red_team_a_copy_the_other_machine_got_by_itself_counts_at_the_next_round`** | A computer gives one file to a phone and to a third machine of the account: at the phone's next round with that machine, the copy it got by itself is recorded, whether the two hold all the same or differ elsewhere, and also when the phone's program was started again in between, with 200 files come meanwhile. Before, a round with nothing to send recorded nothing until the walk of the ledger days later, and a phone warned of a whole account over five chunks. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| **`red_team_a_host_that_refuses_costs_one_chunk_an_hour_and_takes_all_once_it_can`** | A host refusing for lack of proof (`UNPROVEN_FULL`, `CONTRADICTED`) is offered one chunk, then none for `FULL_RETRY`, then one again; the first time it accepts, it gets all four. One that has only not confirmed the device (`UNCONFIRMED`) is tried with one chunk at each round. Either is offered the first segment of the log and not the three chained to it. Sabotaged (the hour dropped, or kept for ever; every chunk; every segment): red each. Plan: `scripts/sabotage/idle-session.json`. |
| **`red_team_a_machine_with_little_left_still_has_something_to_ask`** | A machine with one chunk left among two thousand a host holds for it asks about that one, and the host has proved it. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

---

---
| **`red_team_an_idle_due_walk_lists_nothing_and_keeps_the_records_fresh`** | §8 4c, the number the step exists for: a due walk listed the whole account per peer, 537 MB every 3.5 days at a terabyte. Against an agreeing real host, with every record aged and the walk due, it now asks about zero chunks, re-stamps every one, leaves every record fresh and stamps the walk. Sabotaged by listing everything on a due walk, and by skipping the re-stamp. |
| **`red_team_a_host_that_lost_a_blob_behind_its_index_is_caught_by_the_next_due_walk`** | The downside §10 8 names, closed: a host's blob deleted behind its index, one pass of its disk check, and the owner's due walk lists the bucket that now differs, offers the chunk again and puts it back -- without listing the whole account. Sabotaged by the check keeping the row. |
| **`red_team_a_peer_refused_on_push_cannot_be_hosted_by_being_pulled`** | Found by the redteam agent on §8 1c: the bound sat on `StoreChunk` and `StoreSegment`, and the hosting pull -- the peer naming owner and chunks, this node fetching them -- was checked against this node's pledge only. `host_for_bounded` asks the same bound before each chunk; against a bound that refuses, nothing is taken and the refusal is reported. Sabotaged by skipping it. |

# `itsanas-net` — relay tests (7)

A machine nobody can reach, over real sockets: R listens, B parks on R, A
reaches B only through R. `tests/relay.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_relay_that_closes_the_park_with_nobody_is_told_apart_from_a_caller_served`** | §8 0v, red team on the daemon wiring: `serve_parked` says `true` only once a caller was served; a relay that closes the park with nobody never reads as one, so the daemon backs off and tries the next relay instead of dialling it in a loop. Sabotaged (errors swallowed as a served caller): red. |
| **`red_team_a_caller_that_hangs_up_through_a_park_reads_as_a_caller_served`** | Fleet run 40176979039, §8 0x: no client sends TLS close_notify, so a caller done with a parked machine left `serve_parked` an end of stream rustls reports as an error. The daemon took it for the relay failing ("could not park on ... close_notify"), set the relay aside and stayed unparked for a pause, and callers meanwhile got `NOT_RELAYING` (23 times to 3 splices in that run). A caller served through R and dropped without a goodbye now reads as `Ok(true)`. Sabotaged (the session's end propagated as an error): red, with the run's exact message. |
| **`a_machine_nobody_can_reach_syncs_through_a_relay`** | §8 0v. A full round from A reaches B through R, the session's peer is B (end to end), A holds B's file afterwards, and R kept nothing of what it carried. |
| **`red_team_a_device_parked_on_the_relay_cannot_receive_another_devices_callers`** | Asking R for a device nobody parked as reaches nobody, with the refusal a stranger gets (`NOT_RELAYING`). |
| **`red_team_a_relay_refuses_strangers_the_same_way_whether_or_not_the_target_is_parked`** | A caller outside the relay's account gets `NOT_RELAYING` even when the target is parked, so the refusal does not say who is parked. |
| **`red_team_a_parked_machine_lets_go_at_once_and_the_relay_sees_it_gone`** | A parked machine whose park is closed stops within 3 s, and the relay then refuses a splice to the gone parker. Sabotaged by a relay that ignores a closed park. |
| `a_relay_older_than_the_relay_protocol_is_never_asked_to_splice` | A relay below `PROTOCOL_WITH_RELAY` is refused client-side with `RELAY_TOO_OLD`; no splice request is sent. |

# `itsanas-net` — eviction on the wire (4)

Real sockets. `tests/eviction.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_peer_speaking_protocol_9_is_never_asked_to_evict`** | `PeerClient::may_evict` returns `None` below protocol 10 and sends nothing. |
| **`red_team_only_the_device_tls_proved_speaks_for_the_account_on_the_wire`** | A device presenting another account's name is refused; the account comes from the TLS-proved device, never from the request. |
| **`red_team_every_host_is_told_to_let_go_of_what_went_private`** | The old copies of what went into a private folder are marked for deletion on every host, one that has everything too, and a record of a chunk the host never had holds back none of the others. Sabotaged (`scripts/sabotage/attack-hosts.json`): red. |
| **`red_team_a_chunk_given_to_nobody_is_not_said_to_be_held`** | A machine asked for a chunk it gives to nobody says it lacks it, so nobody counts it as a copy. Sabotaged (`scripts/sabotage/attack-hosts.json`): red. |

# `itsanas-net` — availability-aware placement (`tests/placement/`) (26)

Real stores and sockets, `placement = measured`. `everyone` is covered by the rest of the suite, which is unchanged.

| Test | What it proves |
| --- | --- |
| `chunks_spread_over_five_hosts_about_evenly` | With five eligible hosts the shares are about even. |
| `a_host_full_under_either_refusal_falls_through_to_the_next` | Full under the pledge or under the account cap alike, a host is passed over. |
| `a_chunk_with_no_proven_copy_goes_to_the_first_host_reached` | No delay for a chunk with no proven remote holder: today's first-host behaviour is kept. |
| **`red_team_the_safety_net_waits_a_day_and_serves_only_durability`** | A chunk short for durability goes to any eligible host only after 24 hours short. |
| **`red_team_a_capped_chunk_short_only_on_availability_is_not_sent_everywhere`** | A chunk at the 12-copy cap, or short only on availability, is not offered to all. |
| `the_due_walk_restamps_on_recorded_only_digests_and_asks_only_recorded_chunks` | The due walk compares digests of the chunks recorded for the peer, restamps on agreement, and on a difference asks about those chunks only. |
| **`red_team_a_host_whose_day_is_spent_is_asked_to_evict_nothing_and_offered_nothing_more`** | On the §E fixture (a host where copies would be released on a full account), a host refusing with `DAILY_SHARE` gets `Refusal::DailyShare`, no copy released and one offer only: evicting on a spent day dropped copies that could not come back before tomorrow, and offering on sent every waiting chunk into the refusal. Sabotaged (read as `AccountFull`; or `full.yes \|= day_spent` dropped): red. |
| **`red_team_release_needs_a_local_copy_and_margin_and_happens_once_per_confirmed_window`** | Release requires a local copy, the margin, and at most one release of a (chunk, host) per `CONFIRMED_FOR`. |
| **`red_team_release_is_never_sent_to_a_protocol_9_peer`** | A host below protocol 10 gets no release and no record is dropped. |
| `an_inbound_only_host_is_measured_from_the_sessions_it_opens` | A host behind a NAT, never dialled, is measured from its own inbound sessions. |
| **`red_team_a_stranger_dialling_in_gets_no_ring`** | An inbound session from an unknown device creates no ring. |
| `want_hosted_offers_the_caller_its_share_only_in_measured_mode` | `WantHosted` offers the caller the chunks it is in `want` for, and offers everything as before in `everyone`. |
| **`red_team_release_needs_an_audit_passed_within_live_for`** | A copy on a host that has not passed an audit within `LIVE_FOR` is not released. |
| **`red_team_a_session_that_moves_nothing_evaluates_each_queued_chunk_once`** | A session with no capacity does not re-evaluate the same queued chunk. |
| **`red_team_want_hosted_is_measured_once_a_round_and_never_for_a_stranger`** | The roster is built once per round; a caller outside it is offered only chunks with no proven remote holder. |
| **`red_team_two_hosts_seen_from_one_network_lately_count_as_one_for_availability`** | §8 7c through the store and `Placement::build`: two accounts missed at different sessions satisfy a chunk; recorded on one /24 within `LIVE_FOR` they leave it short on availability and on durability (one household); the same rows older than `LIVE_FOR` change nothing. |
| **`red_team_a_census_counts_the_chunks_no_host_can_make_reachable`** | §8 7d. Two accounts up half the time at the same hours, both already holding: the census counts every chunk `unreachable`; one always-on host added brings it to zero. |
| **`red_team_a_level_for_the_hosts_sends_the_next_copy_to_one_that_meets_it`** | Seven hosts of seven accounts, one measured at every session and six at one in two. Placed in placement's own order the first copy goes wherever rendezvous ranks first; with the level at 99 % it goes to the one host measured at 99 %, and the other hosts are still wanted when one is not enough (an order, not a fence). Sabotage (`self.tier.order` dropped in `evaluate_stamps`): the first copy goes elsewhere. |
| **`red_team_an_application_account_places_on_its_privileged_hosts_first`** | §8 00 (ii): among seven hosts measured alike, the one that answers in application mode takes the first copy, and the number of copies wanted does not change. Sabotaged (`app-placement.json`): red. |
| `copies_asked_for_in_two_bands_get_one_in_the_second_and_then_are_left_alone` | Two proven hosts of one band hold a chunk: safe, and settled for a member who chose nothing. Asked for two bands, the host of another band is wanted and the chunk stays in the queue, which the census does not call unreachable; once it holds a copy the chunk is settled. With no host of another band nothing waits. Sabotaged (settled on the verdict alone): red. |
| **`red_team_no_coordinator_crate_can_reach_the_roster_builder`** | Neither `itsanas-net` nor `itsanas-placement` pulls in `itsanas-coord` or `itsanas-coordinator` through its normal dependencies, so a coordinator's presence figures cannot become a ranked `Uptime`. |

# `itsanas-cli` — crash consistency (1, `#[ignore]`d)

`tests/crash.rs`. Spawns the real binary, kills it mid-write, and checks what
survived. Ignored because every invocation pays a full production Argon2id
derivation and it spawns a dozen; the `slow-tests` CI job runs it.

| Test | What it proves |
| --- | --- |
| **`a_store_killed_mid_write_never_lists_a_file_it_cannot_read`** | MVP acceptance test J for the half a test can reach. A dozen hard kills at measured points inside a real write, each followed by `doctor --deep`, and after every one the store must be readable, undamaged, and need no repair. A file that never appeared is fine; orphaned chunks are fine and expected. A file the store *lists* and cannot read is not. |

Two things this test is careful about, both learned the hard way:

- **It calibrates rather than guesses.** The first version killed at fixed
  millisecond delays, passed, and exercised nothing: every kill landed inside
  the Argon2id derivation that precedes any store access, and zero chunks were
  written in any round. It now times one complete write and kills at fractions
  of it, and an assertion fails the test if no round managed to
  interrupt real work.
- **It does not claim to cover a power cut.** Killing a process discards the
  process, not the kernel's page cache. Verified rather than assumed: the suite
  was re-run with `blob.rs`'s per-chunk `sync_all` removed and passed
  identically, so this cannot distinguish a store that flushes from one that
  does not. `docs/MVP.md` records the ten-second experiment on real hardware
  that would.

---

# `itsanas-cli` — what an idle sync costs (1)

`tests/idle.rs`, built with the `testing` feature. A phone, the computer it
syncs with and a coordinator in one process, every byte between them counted
by a relay: 12 rounds to settle, then 120 idle rounds on Wi-Fi and 20 metered.
Measured 2026-11-23: 13.9 KB a round on Wi-Fi (most of it the peer's 256-bucket
chunk summary), 5.6 KB metered, and 68 KB of resident memory over the 120
rounds (Linux). The daemon-level budgets (disk, CPU, memory, loopback bytes of
two real daemons) are `scripts/idle-writes.sh` with `CHECK=1`, a step of the
`acceptance-local` job.

| Test | What it proves |
|---|---|
| `an_idle_phone_sync_costs_few_bytes_and_keeps_no_memory` | No idle round moves content; one costs at most 8 KiB on Wi-Fi (5.7 KB since peer protocol 12 sends the summary's root first; 13.9 KB before) and 8 KiB metered, coordinator included; the 80 rounds after the 40th keep at most 512 KiB of resident memory (Linux, in a child run with glibc's per-thread arenas and stack cache off, which grew 573 KB on x86 with no leak; 0 B since; not under CI's ARM emulator, whose own translated code grew 28 MB). Sabotaged (32 KB leaked a round; `reconcile` not asking the root): red each. |

# `itsanas-cli` — a restore streamed to disk (1)

`tests/restore_memory.rs`. A phone's `get` (`phone::get_file`, every phone
shell's) writes the file a chunk at a time into a temporary file beside the
destination, renamed over it once the whole content matched its hash
(PHONE-LIBRARY.md, part E).

| Test | What it proves |
|---|---|
| `a_phone_restores_a_large_file_without_holding_it_in_memory` | A 32 MB file restored through `get_file` is the file, and the peak resident memory, reset before the restore, grows by less than 16 MB (Linux, read from `/proc`; skipped elsewhere; the whole test skipped under the ARM job's emulator, where it outlasted the three-minute budget). Red before the change: the whole file was read into memory, 64 MB more for a 64 MB file. |

# `itsanas-cli` — test C's route, two accounts on one machine (3, `#[ignore]`d)

`tests/route.rs`. The fleet's test C rests on one route: another account's node on
the LAN, found by discovery alone (the coordinator lists only the asker's own
account, and a relay introduces nobody), dialled as a stranger, then pushed to
(HANDOVER §8 0x). It was broken for six nights on the fleet and no cargo test
noticed: `acceptance-local.sh` proves hosting between accounts through `peer add`,
`lan.rs` the beacons alone. Each test starts two real daemons of two accounts,
discovery on over real sockets (moved off 21037 by `ITSANAS_DISCOVERY_PORT`),
listening on every address (a beacon names the LAN address it left from), with an
in-process coordinator pinned by `itsanas coordinator --device` where the test
says so -- a host stores for another account only once its coordinator has
confirmed the device (Nicolas, 2026-10-05). Ignored for the Argon2id
derivations; the release job runs them on Linux (about 7 s for the three).

| Test | What it proves |
| --- | --- |
| **`red_team_another_account_found_by_discovery_alone_hosts_the_chunks`** | No `peer add`: after a few five-second rounds the second account's vault holds chunks of the first, and the owner's snapshot header carries `reached T`: a stranger found on the LAN that kept its chunks is a contact for `isolated`. Sabotaged: strangers skipped in `dial_order`'s loop (red, with the two below); the LAN loop of `one_round` counting nobody as a contact (red, under WSL). **Not tested:** the host no longer printing "could not take on hosting" every round between accounts (`NOT_YOUR_ACCOUNT` is now silent there): it shows only after the host has dialled the owner for half a minute or more, and a check waiting for it inside the patience stayed green with the silencing removed. |
| **`red_team_a_host_without_a_coordinator_is_said_to_wait_for_one_not_to_reject_segments`** | Without a coordinator the host stores nothing, and the owner's log says the host waits for its coordinator to confirm the device -- not "a segment that does not verify", which it said before. Sabotaged (the `UNCONFIRMED` arm dropped in `Offer::from_response`): red. |
| **`red_team_a_host_that_pledges_nothing_hosts_nothing_and_says_so`** | A host at pledge 0, confirmed and found, stores nothing, and the owner's log says its pledge is full or zero: the fleet's C row was SKIP six nights over exactly this. And that stranger, which answered and kept nothing, is no contact: the owner's header, read once a snapshot postdates the refusal, still says `reached never since` (the review of #345: a café LAN kept a cut-off laptop green). Sabotaged under WSL (every machine that answered counts): red. |

---

# `itsanas-cli` — the daemon loop, driven (17, `#[ignore]`d)

`tests/steering/main.rs`. The only tests that run `sync_loop`: each starts the real
daemon on a throwaway node and reads the snapshot it writes every time round
its loop -- the stamp says a loop went by, `files` what the store holds. One
test per way a paused node could still move a file. Ignored because `init`, a
`login` and the daemon each pay a full Argon2id derivation; the `slow-tests`
CI job runs them in release (7 s for the three on the laptop). **That job is
Linux only**, so Windows and macOS rest on one run by hand on Windows
(2026-10-06); HANDOVER §10 item 13 has the matrix to add.

| Test | What it proves |
| --- | --- |
| `a_definitive_delete_on_a_sealed_machine_asks_the_passphrase_and_is_done` | Through a real daemon: `rm --now` on a machine whose passphrase is sealed asks for it, pauses the daemon and deletes. |
| **`red_team_an_unplugged_vault_disk_pauses_the_daemon_and_its_return_resumes_it`** | Unix only (Windows will not rename a directory holding an open file; the marker test below runs everywhere). A vault on a USB disk unplugged under a running daemon: the daemon writes nothing on the bare mount point, does not exit, opens a stand-in vault in `home/vault-while-away` (`Node::open_away`), keeps syncing its own files, refuses to host others with `HOSTING_AWAY`, and prints "hosting again" and restarts on the real vault when the disk returns. Sabotaged. Rewritten on 2026-10-19 for away mode. Found two bugs on its first run: `Vault::blobs_for` rebuilt `owners/<id>/blobs` on the mount point, and the second run inherited the stop flag. |
| **`red_team_a_paused_daemon_takes_in_no_file_until_resumed`** | A daemon started paused: a file written into the folder is not taken into the store while it loops (two snapshots three seconds apart both say `files 0`), and is after `itsanas resume`. The unit tests in `control` prove the decisions; this proves the loop obeys them -- the CI reviewer's finding on #243: deleting the loop's guard passed every unit test. Sabotaged (`take_in` called while paused): red, with the two below. |
| **`red_team_an_idle_daemon_leaves_its_snapshot_alone_between_rounds`** | The wiring of `snapshot_due` in the real `sync_loop`, which the unit test above it cannot see: once settled, an idle daemon leaves `status.snapshot`'s stamp alone for ten seconds (five passes), and a file dropped in the folder reaches it within seconds (about one, measured), not at the half-minute heartbeat. Sabotaged under WSL (written at every pass: red; a folder change not passed on as news: 19 s, red). |
| **`red_team_a_daemon_with_nothing_to_do_takes_little_of_a_processor`** | Linux. A real daemon over a folder of 350 000 names to walk past, which nobody touches, takes at most 12 % of a processor over ten seconds, or the ten that follow when two looks fell in the first (3 to 7 % measured), and a file dropped in is taken in within seconds all the same. Sabotaged (a look every turn): red, at 22 to 23 %. |
| **`red_team_a_pause_landing_mid_round_takes_in_no_file`** | A pause asked for while a round is under way. A "peer" the test owns accepts the daemon's connection and says nothing, holding the round open; the pause and a new file arrive; the peer lets go. The folder scans inside and at the end of the round re-read the pause, so the store still holds nothing. Sabotaged (either re-read removed): red. Not covered: `halted` stopping the dials to further peers, which needs a second one. |
| **`red_team_a_paused_daemon_adopts_nothing_its_own_devices_push`** | The paused node's listener keeps serving, by design, so a second device of the account (restored from the 24 words `init` printed) pushes a file into its vault; the store must not adopt it until `resume`. It asserts the push really sent something -- its first run passed on nothing, because a node with no pledge refuses its own account's push. **The test the first version of this guard needed:** a `match` arm that ignored the vault drain's result while the drain ran anyway. Sabotaged (that version put back): red. |
| **`red_team_a_timed_pause_ends_by_itself_without_resume`** | A real daemon paused through a control file with until = now+4 takes in a file written during the pause by itself once the end passes, never before it and without `itsanas resume`, and logs "pause over, syncing resumed"; Sabotaged (until ignored; comparison inverted): red. |
| `disk_jobs_go_through_the_running_daemon_which_carries_on_after_them` | A real daemon, `itsanas backup export`, `backup restore` and `vault NEW --move` while it runs: each writes `<home>/job`, the daemon runs it between rounds (move: closes the node, then restarts on the new vault), writes `job-result`, the CLI reads it and no passphrase is asked; afterwards the daemon still syncs. Sabotaged. |
| **`red_team_a_portable_copy_keeps_its_home_on_the_drive_and_hosts_nobody`** | `itsanas portable DIR` writes `DIR/ITSaNAS/` with the program, a launcher passing `--home` next to itself, and `home/portable`; the daemon started from it keeps every file of its home on the drive and hosts nobody (client only). Sabotaged. |
| **`red_team_a_portable_copy_says_when_it_is_done_and_when_it_was_unplugged`** | A portable copy and another machine of its account, two real daemons: once the round brought the file, its window says `UP TO DATE: the account's 1 file(s) are in …` and that the drive may be ejected. A file put on the drive just before it is stopped is sent first, in one last round, and the window says the drive can be ejected. Started again, its keys and its vault's marker go, as when the drive is pulled out: it says so and exits 0, where it told its owner to run `itsanas init` (2026-12-02). Sabotaged (the machine reached is not counted; no last round): red, both. |
| **`red_team_a_daemon_asked_to_restart_or_stop_exits_with_the_code_that_says_so`** | A real daemon given `restart` in `<home>/lifecycle` exits 75 (the code Windows wrapper loop, systemd `Restart=on-failure` and launchd `SuccessfulExit=false` all start again), given `stop` exits 0 (none does), and the file is removed so the request acts once. From the 2026-10-22 hand test, where `update` said "restarted" and three daemons stayed on 0.1.8. |
| **`red_team_a_daemon_told_to_terminate_finishes_and_exits_cleanly`** | `steering/stopping.rs`, Unix: SIGTERM, what systemd and Docker stop a daemon with, ends it with exit code 0 instead of cutting it. |
| **`red_team_a_round_that_reaches_the_account_stamps_the_contact`** | The wiring of `isolated` in the real `sync_loop`, which every unit test builds by hand (the review of #345: deleting the stamp left them all green and the alert dead). A daemon whose configured peer, a second device of the account, answers its round writes `reached T` on its header, T no earlier than its start; the peer, only dialled into, writes `reached never since T` -- an inbound connection is no contact. Sabotaged under WSL (the stamp dropped; stamped every round): red, both. |
| **`red_team_a_running_daemon_says_when_its_vault_takes_no_write`** | Unix only (mode 0o555; skipped as root). The wiring of `unwritable`: a node pledging 100M whose vault root is made read-only after `init` and one `status` (its database file and the account's directories exist, so the daemon starts and its own `status` runs) has ` unwritable` on its header after the first round and `CANNOT KEEP    the vault at` in the snapshot `status` prints. Sabotaged under WSL (the `probe_vault` call dropped from `sync_loop`): red. |
| **`red_team_application_mode_sends_a_new_file_to_its_peer_and_dials_nobody_else`** | HANDOVER §8 00 through two real daemons of one account, both `itsanas app on`, the full interval an hour: after the first round, a file written on the first is held by the second in a light round at the half-minute floor (the first's header reads `copies 1 of` with `newest`; 33 s in all under the CI profile), and the configured stranger beside it, dialled by the first round, is not dialled again. Sabotaged (no light round; no peer noted): red. |
| **`red_team_a_vault_whose_marker_goes_away_is_left_alone_until_it_returns`** | The unplug test that also runs on Windows: the vault's marker goes away under a running daemon, nothing is written on the bare place, the daemon does not exit, and it resumes when the marker returns. A real disk pulled mid-write remains the manual 8.0c test. Sabotaged. |

---

## `countries` — copies only where the account allows (`tests/placement/countries.rs`, `release.rs`, `tests/two_nodes/holders.rs`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_outside_the_countries_allowed_is_sent_nothing_and_offered_nothing`** | A host the fence keeps out is sent no chunk by a session, and one that dials in is offered none. Sabotaged (`scripts/sabotage/countries.json`: a host outside is sent the files; is offered them): red. |
| **`red_team_no_copy_is_counted_on_from_a_host_outside_the_countries_allowed`** | A host outside is not among those a file is planned on. Sabotaged (`scripts/sabotage/countries.json`: a host outside is counted on): red. |
| **`red_team_two_copies_never_go_to_one_country_when_they_are_kept_apart`** | Asked for copies in countries apart, a file takes one host of each country and leaves the second of one out. Sabotaged (`scripts/sabotage/countries.json`): red. |
| **`red_team_the_only_copy_in_a_country_is_not_let_go`** | With copies kept in countries apart, a full host releases one only when its country has another. Sabotaged (`scripts/sabotage/countries.json`): red. |
| **`red_team_a_choice_of_countries_holds_from_the_pull_that_brings_it`** | A choice made on another machine shuts out a host nobody asked about as soon as it is pulled, and "anywhere" lets it in again. Sabotaged (`scripts/sabotage/countries.json`): red. |

# `itsanas-cli` — unit tests (909)

## `email` — the `itsanas email` command (1)

| Test | What it proves |
| --- | --- |
| `every_email_command_reaches_its_action` | `itsanas email` with no action, `set`, `confirm`, `remove`, `code` and `remind --coordinator` each parse to their action with their arguments; `remind` without `--coordinator` is refused. |
| `an_address_is_bound_by_the_page_once_its_code_comes_back` | From the page: an address waits until the code mailed there is typed, a wrong code verifies nothing, and it can be removed. |

## `bench` — measuring this machine (4)

`itsanas bench` exists because "will this work on a Raspberry Pi" can only be
answered by the person holding one. Its own correctness matters more than most:
a benchmark that measures a broken path produces a confident wrong number.

| Test | What it proves |
| --- | --- |
| **`the_generator_produces_exactly_what_was_asked_for`** | Every throughput figure divides by this. A generator quietly delivering fewer bytes would inflate all of them. |
| **`the_generator_is_deterministic_so_the_check_at_the_end_is_meaningful`** | The round-trip check compares what was read back against a second run of the generator. Non-deterministic and every run fails; constant and the check proves nothing. |
| `a_stage_that_took_no_measurable_time_reports_zero_rather_than_infinity` | Dividing by a zero duration gives `inf`, which formats as a nonsense size and reads as a spectacular result. |
| `durations_are_reported_in_units_a_person_can_act_on` | "15.3 hours" is a decision; "55080 seconds" is arithmetic homework. |

## `discovery` — the daemon's use of local discovery (8)

| Test | What it proves |
| --- | --- |
| **`a_confirmed_device_survives_a_flood_of_strangers`** | The eviction attack at the layer the daemon actually uses. Without confirming a device after a successful authenticated round, anyone on the network can push the Raspberry Pi out of the laptop's table and the two stop finding each other while both believe discovery is working. |
| `a_discovered_device_becomes_something_to_dial` | Discovery produces an address *and* the device to pin, which is what stops an address answering as somebody else being trusted. |
| **`red_team_a_flood_of_authenticating_strangers_cannot_take_over_the_table`** | See **Red-team tests** above. This is the one that found a real bug. |
| **`red_team_dialling_strangers_is_rationed_so_a_flood_cannot_eat_the_interval`** | A flood cannot consume the interval real syncing needs. |
| `a_confirmed_peer_is_still_dialled_every_round_however_many_strangers_arrive` | The ration limits strangers, never work: three real machines still sync every round on a noisy network. |
| `the_neighbourhood_is_empty_until_something_is_heard` | No invented peers. |
| **`red_team_silence_is_no_evidence_while_discovery_warms_up`** | Red team, 2026-10-23: `Neighbourhood::heard_here` answers `None` -- as if discovery were off -- until discovery has listened for `WARM_UP` (two announce intervals, 60 s), so the first rounds after a start dial the coordinator's private addresses; after that, a machine is heard for `EXPIRY` after its last beacon, not for as long as the table keeps it (a machine of the account is never evicted). Sabotaged (no warm-up; heard for ever): red both. |
| `the_poll_is_short_enough_that_shutdown_feels_immediate` | A Ctrl-C must not wait out an announce interval. |

## `control` — the control file: read, written whole, a file that grew (3)

What a tray, a wizard or a terminal asks of the running daemon, through a file
in the home (`crates/itsanas-cli/src/control.rs`). The daemon holds the store's
lock, so nothing else can open it; the file needs no socket and behaves the same
on every platform. The loop's dispatch on these decisions has no test of its
own here; `tests/steering/main.rs` drives the loop for the pause (above). Run end
to end by hand on 2026-10-06 too: `sync-now` refused while paused, `interval 5s`
refused, `1m` taken.

| Test | What it proves |
|---|---|
| **`red_team_hosted_records_only_this_accounts_chunks_and_nothing_from_a_paused_host`** | `Request::Hosted` records only chunks this account uses (`Store::referenced_among`), and nothing for a host paused for lying. Before, any handshaken device wrote rows for any ids, free to mint, for ever. Sabotaged (every id recorded; the pause check dropped): red each. |
| **`red_team_a_paused_host_with_an_old_pass_vouches_for_nothing`** | A host paused for lying is no copy however it once passed and however often it says `Hosted`: `holder_evidence.proved`, `coverage` and `under_replicated` all leave it out (`Reliability::vouches`, `counted_in`). Before, a paused host with an old pass counted towards releasing the last copy and showed as green. Sabotaged (a paused holder counted; an old pass vouching): red each. |
| `the_file_round_trips_and_ignores_keys_it_does_not_know` | What is written reads back; a key from a newer tray does not stop an older daemon reading the rest; `paused yes` is refused rather than read as "not paused". |
| `writing_replaces_the_file_whole_and_a_missing_file_asks_nothing` | No file is "nothing asked"; a write replaces the whole file through a temporary name, and leaves no temporary behind. |
| **`red_team_a_control_file_that_grew_still_says_paused`** | The daemon reads the file every two seconds, so one that grew by accident (a log redirected into it) is read only up to 4096 bytes -- the whole lines that fit -- and still says the `paused 1` written first. The first version refused such a file, which every reader then had to guess about, and three guessed "not paused". A multi-byte character split by the limit changes nothing; exactly 4096 bytes is read whole; UTF-16 (PowerShell 5's `Out-File`) is refused rather than read as nothing asked. Sabotaged (refuse past the limit; skip the NUL check): red. |

## `durations` — durations and dates in words, the pace slider's steps (4)

`crates/itsanas-cli/src/control/durations.rs`.

| Test | What it proves |
|---|---|
| `a_person_types_durations_and_learns_the_bounds` | `10m`, `1h`, `90`, `1d`, `auto` parse; `5s` and `2d` are refused with the bounds named rather than clamped to a number nobody typed: a minute outside application mode, 30 s in it. |
| `thirty_seconds_and_live_need_application_mode` | `30s`, `45` and `live` are refused outside application mode with a sentence naming it, and taken in it; of the fifteen slider steps (`STEPS`), the last two, and only they, need it. Sabotaged (the floor at 30 s without the mode; the `live` refusal dropped): red. |
| `every_slider_step_parses_and_describes_back` | Every step of the one table the page and the phone are served (auto, 1 day … 1 min, 30 s, live) reads back from what the page posts and from its own words, which are listed. |
| `a_pause_is_asked_for_in_words_and_said_back_in_dates` | `pause --for` accepts 1m..30d in the parse_every style and refuses anything else with the bounds and the open-ended alternative; the end is said back as a UTC date plus "in N min", and u64::MAX gives no date and no overflow. |

## `schedule` — when the daemon's next round runs: a pause, a sync now, a change settling, light rounds, live, an answer to an ask, a guard's floor (15)

`crates/itsanas-cli/src/control/schedule.rs`.

| Test | What it proves |
|---|---|
| **`red_team_a_chosen_pace_never_beats_the_guards_floor`** | A minute chosen, under a guard of once a day (metered) or two hours (hosting on battery): the interval and the light interval are the guard's, and a minute after a round nothing is due; a choice of three days is held at a day. Sabotaged (the choice replacing the floor): red. |
| **`red_team_half_a_minute_only_while_application_mode_is_in_force`** | 30 s with application mode on in the file but not in force (not engaged, or paused) is a minute; engaged, it is 30 s. Sabotaged (application mode read from the file alone): red. |
| **`red_team_a_control_file_cannot_make_the_daemon_dial_in_a_tight_loop`** | `interval 0`, `1` or `29` -- typed, or a tray's bug -- is held at the floor, a minute (`PLAIN_MIN`) outside application mode and 30 s in it, so two seconds after a round nothing is due; `interval 45` is a minute without the mode and 45 s with it, and `live` without it a minute; a huge one is held at a day. Without the floor, a daemon dials every machine of the account every two seconds. Sabotaged (no clamp; the 30-second floor without the mode): red. |
| `live_lights_app_peers_every_ten_seconds` | "Live" with application mode in force (on, syncing in full, not paused: `Steering::engage`) is, over a minute, four light rounds (`APP_LIVE`, 10 s) and two full ones (30 s); not in force it is one full round a minute and no light one; outside the mode a minute. Sabotaged (live without the mode in force; the light round at a minute): red. |
| `an_answer_to_an_ask_calls_one_round_at_once` | A machine that answered "where are you" (`Steering::round_soon`) has a full round due at once, and one answer is one round. Sabotaged (`round_soon` doing nothing): red. |
| **`red_team_one_sync_now_is_one_round_never_a_loop`** | One "sync now" is one round: the same stamp read again is not a second, a stamp already in the file when the daemon starts is not replayed, and a stamp from a clock that went back still counts. Sabotaged (any stamp is a request): red. |
| `a_local_change_is_sent_after_a_short_settle_not_a_whole_interval` | A file saved here is due for a round 5 s (`SETTLE`) after the change, not at the end of the interval (hand test, 2026-10-22: five minutes for a laptop's file to reach a key); one change is one round. Sabotaged (no early round; no settle; change not cleared by the round): red. |
| **`red_team_a_folder_that_never_stops_changing_costs_a_round_per_half_minute_at_most`** | A folder rewritten every second for five minutes gives 9 or 10 rounds, not 300: the early round waits at least `MIN_INTERVAL` (30 s) after the last one, and the first change since the last round counts, so a folder that never settles is still sent out. Sabotaged (no floor; last change instead of first): red. |
| **`red_team_a_paused_node_never_runs_a_full_round`** | Paused, a due round, a daemon started paused and a `sync-now` written anyway all give `Publish` -- say where this machine is, move no file -- never `Round`; resuming gives `Round`. Sabotaged (paused runs a round): red. |
| **`red_team_an_unreadable_control_file_never_resumes_a_paused_node`** | A file that cannot be read keeps the last state understood: the default would be "not paused", resuming a node paused on purpose (a metered link) because a backup tool held the file. Said once, not every two seconds. Sabotaged (fall back to the default): red. |
| **`red_team_an_unreadable_control_file_at_start_never_syncs`** | At start there is no earlier state to keep: a file that exists and cannot be read starts the daemon paused -- it most likely holds a pause -- rather than syncing over it. Once the file can be read, it decides. Sabotaged (start from "not paused"): red. |
| **`red_team_a_timed_pause_that_has_expired_syncs_by_itself`** | A pause whose end has passed stops holding by itself: the log says "pause over, syncing resumed" and a round is due at once, with no resume and no wait for the interval; Sabotaged (until ignored; comparison inverted; no immediate round when the pause ends): red. |
| **`red_team_a_timed_pause_holds_until_its_end`** | A paused node whose until is in the future does not sync; until = u64::MAX, typed or from a corrupted file, survives the file round-trip and is a pause that lasts rather than an overflow or panic; Sabotaged (until ignored; comparison inverted; now+1 arithmetic): red. |
| **`red_team_application_mode_sends_a_change_to_its_peers_in_seconds_and_nobody_else`** | In application mode (HANDOVER §8 00), with a privileged host known, a change is due two seconds after it (`APP_SETTLE`) as a light round, not a full one; with none known it is a full round, so the file still leaves; a machine not in the mode keeps the five-second settle. Sabotaged (`SETTLE` always; no light round): red. |
| **`red_team_application_mode_dials_its_peers_every_minute_and_the_rest_at_the_interval`** | Five minutes in application mode at a five-minute interval: four light rounds and one full round, the full one counted from the last full one; paused, not even a light round is due. Sabotaged (no light round; a light round while paused): red. |

## `app_mode` — privileged hosts, bounded (3)

The other machines in application mode a machine dials first and every minute
(`crates/itsanas-cli/src/app_mode.rs`, HANDOVER §8 00).

| Test | What it proves |
|---|---|
| **`red_team_privileged_hosts_are_bounded_and_the_oldest_gives_way`** | Nine peers saying `on` leave eight kept (`MAX_APP_PEERS`), the one heard from longest ago gone, and the one heard from last dialled first: every one is dialled every minute, so a list that grew would turn a light round into a dial storm. Sabotaged (nothing displaced): red. |
| **`red_team_a_peer_that_says_off_or_goes_quiet_is_no_longer_dialled_every_minute`** | A peer that answers `off` leaves at once; one unheard for `FORGET_AFTER` (an hour) is neither counted nor dialled. Sabotaged (`off` kept): red. |
| `a_peer_reached_through_a_relay_is_dialled_through_it_again` | A privileged host reached through a relay keeps its relay and its address for the light round. |

## `desk` — asking the running daemon, which goes on with its rounds (12)

`crates/itsanas-cli/src/desk.rs`: the Settings page and the commands ask the
daemon that holds the store rather than end it. The defences are in
`scripts/sabotage/desk.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_look_at_the_machines_does_not_stop_the_daemon`** | The daemon names a machine, lists the machines and refuses a stranger's id, and still holds its store; nothing of the question stays on the disk. Before, each look ended a round, and no round ever finished. |
| **`red_team_a_setting_saved_through_the_daemon_is_kept_and_read_again`** | Two settings saved one after the other are both in the file and the run starts again for each; a refused one changes nothing. Sabotaged (file not written): red. |
| **`red_team_a_daemon_that_starts_or_is_busy_is_never_ended_for_a_look`** | One still reading its data, or slow to come, is said so, and the caller does not open the store in its place. Sabotaged: red. |
| **`red_team_a_sealed_account_deletes_nothing_on_a_files_word`** | With the passphrase sealed, a file written in the home purges nothing, loosens no rule, removes no duplicate and disconnects no machine, asked as the page does or as a terminal: the daemon does not take such a question up. Sabotaged: red. |
| **`red_team_a_very_long_answer_is_read_whole`** | An answer of 70 MB, the list of a very large account, reaches the terminal whole. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_question_never_takes_the_place_of_another_programs`** | While another program's question waits, this one is not written over it; it is asked, and answered, once that one had its turn. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_deaf_daemon_holds_up_no_question_to_another_home`** | While a question to a daemon that never comes waits, one to another home of the same program is asked and answered. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_nothing_in_clear_stays_for_a_terminal_that_is_gone`** | A terminal interrupted during `get`: what the daemon wrote for it in clear is removed, and so is what one gone for hours left; a file the person named stays. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_name_goes_out_at_once_and_leaves_the_control_file_alone`** | Naming a machine brings a round at once without the daemon writing the control file, where a pause clicked meanwhile was lost. Sabotaged (`audit-cli.json`): red. |
| **`red_team_the_space_forms_refuse_what_is_not_earned_or_does_not_fit`** | The two space forms, on a computer and a phone, refuse a keep not earned, a pledge and a keep past the disk together, and what is no size, and change nothing. Sabotaged (each check, in either form): red. |
| **`red_team_a_question_asked_while_the_run_starts_again_is_answered`** | A second setting saved while the run starts again for the first is answered. Sabotaged (the desk cleared as it opens): red. |
| **`red_team_a_question_its_asker_gave_up_on_is_never_carried_out`** | With no daemon the caller does it itself, and a question whose asker left is dropped: nothing is done twice. |
| **`red_team_an_answer_without_the_word_is_not_believed`** | Another program on the computer that connects without the one-time word is not believed. Sabotaged: red. |

## `terminal/tests` — a command typed while the daemon runs (4)

`crates/itsanas-cli/src/terminal.rs`: the daemon does it beside its round, on
the node it holds, and gives back what it printed. The defences are in
`scripts/sabotage/core-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_look_typed_in_a_terminal_is_answered_during_a_round`** | Fourteen looks, `ls` and `versions`, typed while a round goes on: each has the words the command prints on a store of its own, `--json` to the byte, no job waits for the round, the daemon keeps its store, and no passphrase is there to be typed. Sabotaged: red. |
| **`red_team_a_file_command_does_not_wait_for_the_round`** | `put`, `mv`, `get`, `rm`, `trash` and `trash restore` are done during a round, and nothing in clear stays in the home. Sabotaged: red. |
| **`red_team_a_setting_typed_in_a_terminal_is_kept_or_refused_whole`** | A setting is in the file and the run starts again once for each; one refused changes nothing, even what it had begun with. Sabotaged: red. |
| **`red_team_a_daemon_does_no_command_that_asks_for_the_passphrase`** | The words, the passphrase, leaving, deleting the account, the email, an invitation, withdrawing a machine and the like are never done on a file's word; a command of a later version is not taken for one refused. Sabotaged: red. |

## `setup` — the setup engine: run again, secrets, the service's home, a phone's machine kind, no step without a positive check, a refused passphrase asked again, I forgot my passphrase, a vault on the disk chosen (22)

`crates/itsanas-cli/src/setup/` (`mod.rs`, `steps.rs`, `sign.rs`; tests in
`setup/tests/`). `itsanas setup` walks Machine, Account, Secret,
Registration, Pledge, Folder, Updates, Connectivity, Service and Verify; each step has a
check, an apply and a one-line remedy, so a second run skips what is done.
`signout` / `signin` live here too. These tests drive the engine with a scripted
person and a fake service manager; no real window or service is ever opened.

| Test | What it proves |
| --- | --- |
| **`red_team_an_answer_longer_to_come_than_the_first_word_is_heard`** | An answer that takes longer than the two seconds of the first word is heard, on Windows too, where each handle has a wait of its own. Sabotaged (`scripts/sabotage/private-5-page.json`): red. |
| **`red_team_changing_the_passphrase_reaches_the_copy_a_phone_guards`** | A passphrase changed reaches the copy a phone keeps behind its finger, and a computer that keeps none is left none. Sabotaged (only the readable copy renewed): red. |
| **`red_team_setup_run_again_never_remakes_the_account_or_touches_the_keystore`** | A second setup on a configured node finds every step done, never calls init/login again, and leaves the keystore byte for byte; Sabotaged (Account check skipped): red. |
| **`red_team_no_event_and_no_log_line_carries_a_recovery_word`** | Across two accounts, no progress event and no setup.log line contains a recovery word of its own run; Sabotaged (a word put in an event): red. |
| **`red_team_words_typed_back_wrong_write_no_account`** | Wrong words typed back for the 3 asked positions leave no account written, so nobody leaves with a paper that restores nothing; Sabotaged (engine skips the check / words_match accepts any word): red. |
| **`red_team_joining_from_a_coordinator_refuses_a_passphrase_the_service_file_cannot_hold`** | Joining from a coordinator with the service on refuses, at the Account step and before any network or keystore, a passphrase the service file cannot hold, so no node is left restored with no service; Sabotaged (check removed): red. |
| **`red_team_sign_out_forgets_the_passphrase_and_sign_in_needs_the_right_one`** | Signout deletes the service's passphrase file and keeps the keystore; signin refuses a wrong passphrase and rewrites the file with the right one; Sabotaged (file not deleted / passphrase not checked): red. |
| **`red_team_the_service_is_never_installed_for_a_home_it_would_not_run`** | Setup --home ELSEWHERE refuses to install a service that would run a different node, before installing anything; Sabotaged (home guard removed): red. |
| `the_updates_choice_is_written_and_a_later_run_without_it_keeps_it` | `updates = auto` from setup reaches the node's configuration, a second setup that does not ask leaves it auto (re-running setup never undoes a choice), and the answers file takes `updates = "off"` and refuses a mistyped value instead of defaulting. |
| **`red_team_setup_lets_the_other_machines_only_when_told_to`** | Whether the other machines may change this one is no when nothing is said, kept by a later run that does not ask, undone by one that says no; `remote_settings =` in an answers file is true or false and nothing else. |
| **`red_team_a_username_already_taken_is_refused_before_any_key_is_written`** | With a coordinator that already holds the name, the account step fails before any keystore is written or any word shown, and says the name is taken. Sabotaged (check ignored): red. |
| **`red_team_a_username_no_coordinator_would_take_is_refused_before_any_key_is_written`** | `marie_1` reads as free on a lookup; the page's check may not have answered yet when Next is pressed. The account step refuses it before a word is shown or a key written, saying what a name may be. Sabotaged (no check in `apply_account`): red. |
| **`red_team_setup_refuses_a_new_passphrase_outside_the_rule_before_anything_is_written`** | The rule is asked first in `new_passphrase`, so the person is told the numbers, and no keys are sealed. A short answer with a line break tells the checks apart: the service file's would refuse it too, without saying how long a passphrase may be. Sabotaged (the call dropped): red. |
| **`red_team_setup_puts_the_vault_on_the_disk_chosen_and_never_strands_one_that_holds_data`** | The setup's optional folder for other people's copies (`vault`, the page's *Browse*) becomes the node's vault, marked as its own, and the space offered is measured on that disk. Run again with another folder once the vault holds someone's copy, the step is refused and nothing moves: `itsanas vault --move` is the way, which copies and checks first. Sabotaged (the switch skipped; the held-data refusal dropped): red. |
| **`red_team_the_built_in_coordinator_is_pinned_and_another_address_is_not`** | The built-in coordinator's device id is pinned (and parses), so a machine answering at its name that is not it is refused; another coordinator gets no pin. Sabotaged (pin never applied): red. |
| **`red_team_a_phone_that_signs_out_locks_at_once`** | Signing out on a phone forgets the passphrase, tells the app, and does not wait for the app to let go of its own store: without this the account stayed open on screen. |
| **`red_team_a_phone_finishes_setup_with_no_daemon_to_wait_for`** | `apply_service` returns before the wait for a daemon when `Answers.phone` is set: the app opens the node itself once setup is over, so waiting failed every first run on every phone. |
| **`red_team_a_phone_is_never_given_a_synced_folder_an_updater_or_a_listener_to_dial`** | `Answers.phone` skips the Machine, Folder and Updates steps and creates no folder: a phone's files are in the app, and a folder made for it would hold them twice on a small disk. Sabotaged (each skip removed in turn): red. |
| **`red_team_a_service_that_remembers_the_passphrase_its_own_way_is_never_given_a_file`** | Sign out and sign in go through `ServiceControl::forget_passphrase` and `store_passphrase`, so a service that keeps the passphrase behind a keystore (the phone) is never handed a file: a copy of the secret outside the keystore, readable by whatever runs as the app. Sabotaged (either call made direct): red. |
| `the_default_passphrase_methods_read_write_and_forget_today_s_file` | A desktop's `stored_passphrase`, `store_passphrase` and `forget_passphrase` read, write and delete the file the service reads, and say so in the words signout always used. |
| **`red_team_an_unreachable_coordinator_writes_no_key_on_a_new_account`** | No next step without a positive check: when the name check cannot be answered, a new account is not made, no words are shown and nothing is written, and the person is told the network could not be asked. Sabotaged (`Err` let through): red. |
| **`red_team_the_words_of_another_account_are_refused_before_a_passphrase_is_asked`** | Joining with the words of an account other than the one the coordinator gives the name to is refused before a passphrase is asked and before a key is written; the account's own words, and a coordinator that does not know the name, go on. Sabotaged (comparison dropped): red. |
| **`red_team_a_misread_word_is_asked_again_by_its_number_and_never_shown`** | Joining with a word misread, then one missing, then right ends with the account joined; each refusal says which word to look at by its number, what was typed is in no line, and a third refusal stops the run. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_phone_that_joins_counts_what_the_other_machines_offer`** | A phone that joins an account whose other machine offers 100 GiB keeps the 42 GiB they earn, with nothing remembered before; asked for 49, setup goes on, keeps 42 and says so. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_computer_removed_while_offline_is_withdrawn_at_its_next_setup`** | An account removed from a computer while its coordinator could not be reached leaves its device live; the account set up again at the same place withdraws it. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_setup_asks_a_mistyped_passphrase_again_without_a_second_fetch`** | Setup joining from the coordinator with a typo, then the right passphrase, and one try left at the coordinator for that name: the account is restored from the container fetched once. Sabotaged (one try): red. |
| **`red_team_a_keep_above_what_is_earned_is_refused_and_a_phone_earns_on_the_whole_account`** | The keep is set with the pledge as one pair through one check: a phone with the account's other machines lending 100 GiB may keep 42 GiB and not 43, a computer is held to its own pledge and the joining allowance, no limit is written as none, and a refused pair writes neither. Sabotaged (keep not set with the pledge; a phone counting only itself): red. |
| **`red_team_a_refused_passphrase_is_asked_again_with_the_reason_and_three_refusals_stop_the_run`** | A new passphrase that breaks the rule is asked again, with the reason in an event that never holds what was typed, instead of ending a long setup; three refusals stop it with nothing written. Sabotaged (one attempt; the reason not said): red. |
| **`red_team_forgetting_the_passphrase_replaces_the_keys_only_for_the_account_s_own_words`** | `forgot` leaves the node byte for byte as it was, and the service unstopped, for the words of another account, words that do not parse and a passphrase refused three times; the account's own words give the same account and a new device under the new passphrase, keep what was set up, store the passphrase for the service and start it. Sabotaged (owner comparison, store, stop, attempts): red. |
| **`red_team_forgetting_the_passphrase_keeps_what_is_only_on_this_machine`** | A file added and never sent is read whole after "I forgot my passphrase", and the answer says one file was only there. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_the_words_of_another_account_are_refused_with_the_network_down_too`** | With no answer from the coordinator, words that open another account than the one on the disk change nothing: the log of the store says whose it is. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_forgetting_the_passphrase_keeps_the_vault_where_it_is`** | The vault, on the home's disk or another, stays where it is with the pieces it held and the same offer; an old node with nothing left in it is not kept. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_node_set_aside_stays_until_what_it_holds_is_brought`** | An old store that cannot be read is kept and said; the next opening brings its file over, and only then is it deleted. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_forgetting_the_passphrase_cut_half_way_loses_no_vault`** | Cut once the old node was set aside, on the home's disk or with the vault on another: the pieces and the log it held for others, the coordinator and the offer are there at the next openings, and only then is the old node deleted. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_mistyped_passphrase_is_asked_again_before_the_run_ends`** | A wrong passphrase typed for the keys already on the machine is asked again, and the run goes on with the right one. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_signing_out_and_in_leave_no_way_round_the_seal`** | With the passphrase sealed behind Windows Hello or Touch ID, signing out deletes the seal, and signing in seals again and writes no passphrase in clear. Sabotaged (`scripts/sabotage/audit-0-1-34-cli.json`): red. |
| **`red_team_the_seal_comes_back_with_the_account`** | Signing in after signing out seals the passphrase again instead of leaving it in clear; signed out twice, the seal stays away. Sabotaged (`note_was_on` says no) |

## `update::tests` — the self-update: only a signed, newer, intact release replaces the program, and every node back on it, checked where the program cannot write, never in a container, cut at each step (25)

`crates/itsanas-cli/src/update.rs` (tests in `update/tests.rs`). `itsanas
update [--check]` and the daemon's daily look. The tests serve a fake release
from a temporary directory through the `Fetch` trait -- no network -- with a
key generated per test in place of the pinned one, and a temporary file as the
installed program. Every red-team test checks the program is byte for byte what
it was, nothing was set aside, and no download was left beside it. Sabotaged
with `scripts/sabotage.py`: every defence below turned its test red.

| Test | What it proves |
| --- | --- |
| `this_target_names_the_machine_it_runs_on` | The target an update downloads is the machine's own, checked against the standard library's reading of the platform on each CI system: a wrong answer installs a binary that cannot run, or never updates a covered machine. |
| **`red_team_the_download_command_is_https_only_capped_and_under_the_releases`** | The `curl` call a download makes: HTTPS only, redirects included, a size cap, the URL always under this project's releases with the path passed as one argument -- a redirect to plain HTTP or a path that leaves the release would let someone on the network choose what is installed. Sabotaged (no `--proto-redir =https`; path not anchored): red. |
| `a_downloaded_file_over_the_cap_is_refused_not_read_whole` | The manifest and signature are read with a cap of their own, not only the one `curl` enforces: a file larger than it is refused rather than read whole. |
| `a_signed_newer_release_replaces_the_program` | The path that must work: release 0.2.0 signed by the key, its binary intact, replaces a 0.1.0 installed from a release. |
| **`red_team_an_update_signed_by_another_key_is_refused`** | A release signed by any other key is "not signed by the ITSaNAS release key" and nothing changes: whoever can upload to the release page cannot push a program. Sabotaged (manifest parsed without its signature): red. |
| **`red_team_a_modified_manifest_with_a_valid_signature_is_refused`** | The real signature file beside a manifest with one line changed (another binary's hashes) is refused: the signature covers the exact bytes read. Sabotaged (as above): red. |
| **`red_team_an_older_release_is_never_installed`** | A correctly signed 0.0.9 offered to 0.1.0 is "up to date", and `install` refuses it on its own as not newer: an old release with a known bug cannot be replayed. Sabotaged twice (check's version floor; install's guard): red both. |
| **`red_team_a_download_whose_hash_differs_is_refused`** | A binary swapped on the server after signing (same size, one bit) is "not the file that was signed". Sabotaged (download not checked): red. |
| **`red_team_a_truncated_update_is_never_put_in_place`** | Half the binary is "incomplete", never put in place: half a program is a machine that no longer starts. Sabotaged (as above): red. |
| `a_key_keeps_each_program_under_the_name_its_launchers_pick` | A portable key keeps each system's program as `itsanas-<target>`, the name its launchers pick, though the release calls it `ITSaNAS-<version>-<platform>`. Sabotaged (the release's name kept): red. |
| **`red_team_a_keys_programs_are_on_it_before_they_are_said_written`** | `release_binaries` waits for the disk with each program before it has its name, then with the folder: a key pulled out once the copy is said written holds no empty program. Sabotaged (`scripts/sabotage/audit-3-ship.json`: named without waiting): red. |
| **`red_team_a_build_not_installed_from_a_release_never_updates_itself`** | A program whose bytes are not its own version's released binary (built from source) refuses to update; one running under a cargo `target/` directory does not even look. Sabotaged (origin check removed; target/ test removed): red both. The same test also holds `check()` to the same answer: a source build is told `NotFromRelease`, not "update available" it will then refuse every day, while a release install still hears `Available` (sabotaged: `Available` on error, red). |
| **`red_team_a_network_drop_never_calls_a_release_install_a_source_build`** | `check` fetches the manifest twice: the newest, then the running version's own, to learn whether this program is that release. When the second fetch fails for want of a network, the check fails "could not check for an update", to be retried; it used to answer `NotFromRelease`, telling a release install it never updates itself. Only a 404 (the server answering that there is no such release) means not-from-release. Sabotaged by treating every fetch error as missing: red. |
| **`red_team_a_machine_that_cannot_reach_github_updates_from_the_mirror`** | GitHub does not answer (a network in China), the copy under `releases/` on the coordinator's host does: the update is found and installed from it, signature and hashes checked as from GitHub. With GitHub as the only source the machine stayed on its release for ever. Sabotaged (only the first source tried): red. |
| **`red_team_a_mirror_without_an_old_release_does_not_call_a_release_install_a_source_build`** | GitHub unreachable and a mirror that began after this machine's release answers 404 for it: that is no answer, the check fails to be retried, never `NotFromRelease`. "Not there" only when every source says so. Sabotaged (a 404 from any source wins): red. |
| `the_phone_asks_github_then_the_same_mirror_as_the_desktop` | `Updater.kt` names GitHub's `latest/download` and the mirror's, in that order, and the mirror is the one the desktop derives from the coordinator's name, over HTTPS on its default port. Sabotaged (the mirror on the coordinator's port): red. |
| **`red_team_an_auto_update_where_the_program_cannot_be_replaced_is_told_not_failed`** | `updates = auto` on a program its account cannot replace: the release is told as `notify` tells it (the notice the tray reads), nothing is downloaded or installed, and `itsanas update` refuses with `sudo itsanas update` in its words. It failed every day, said only in a log. Sabotaged (auto installs whatever the directory allows): red. |
| **`red_team_an_older_release_served_again_hides_no_newer_one`** | A source that serves an older signed release as the newest does not take away the notice of a newer one seen before; installed, it goes. Sabotaged (`attack-cli.json`): red. |
| **`red_team_a_program_beside_which_nothing_can_be_written_still_hears_of_a_release`** | The daily check writes its two small signed files beside the program, where the install will need them; a program under a prefix its account cannot write failed the check every day. It now falls back to a private directory with a fresh random name (never a fixed name in a shared one). Sabotaged (the fallback made beside the program): red. |
| `without_a_pinned_key_nothing_is_fetched` | With no key (`trust: None`, as in every build before the key was pinned), `check` answers "no key" without one request: a build that can trust nothing does not ask. |
| **`red_team_a_failed_swap_puts_the_old_program_back`** | The replace is two renames; when the second fails the first is undone and the old program is where the service starts it; when the first fails nothing moved. Sabotaged (no rollback): red. |
| `a_container_is_told_to_pull_its_image_not_to_update_itself` | In the NAS image, a newer release is announced with what installs it there, which is not `itsanas update`. |
| `the_environment_turns_the_daily_look_off_in_a_container` | `ITSANAS_UPDATES=off` (set by the client image) wins over the node's setting; a word that is not a setting changes nothing; an unreadable configuration falls back to `notify`; on a portable copy `auto` is `notify`, since its next start offers the whole drive's update. The fleet's containers looked every day with no curl and logged a failure each time. Sabotaged (the environment ignored): red. |
| `the_daily_look_follows_the_setting` | `off` makes no request and clears the notice; `notify` writes the version `status` shows and installs nothing; `auto` installs and clears the notice. |
| **`red_team_a_node_left_stopped_by_an_update_has_its_service_started`** | After `itsanas update`, a daemon that stopped for its restart and that nothing started again within a minute has its service started by `update` (`schtasks /Run`, `systemctl --user start`, launchd's bootstrap: `ServiceControl::start`, as `signin` does), which then watches it come back and says that it started it; a failed start, a node that does not come back, or no service installed each say so and name `signin`; any other outcome leaves the service alone. One of three laptop daemons stayed down after 0.1.10 to 0.1.11 (hand test, 2026-10-22). Against a stand-in service. Sabotaged (no `start()`): red. |
| **`red_team_a_daemon_back_on_the_old_version_is_not_said_updated`** | `update/tests/pressed.rs`: after a restart, the status the daemon writes since it came back says which version it is; an older one is reported with the program its service does not run, and a status of before the restart is not read. Sabotaged (`scripts/sabotage/audit-3-ship.json`: the restart believed): red. |
| `the_release_size_is_the_signed_manifests_sum` | `copy-to-key` counts the room the programs need from the running version's signed manifest, its sizes added up; a manifest signed by another key gives no figure. |
| `unit_tests_reach_no_release_server_whatever_is_published` | A unit build's release source is a closed local port: the latest manifest, which the real server always has, does not arrive, whatever version is published. Sabotaged (`releases()` on the real server): red. |
| **`red_team_an_update_cut_at_each_step_says_so_and_the_next_press_ends_it`** | `update/tests/pressed.rs`: the connection cut before the list, after it and half way through the program, and a full disk: the program in place is whole, the page reads the right reason and offers "Try again", and the next press installs. A node that stayed down after the install is seen to by the next press, though nothing is newer. Sabotaged (every reason the same; nobody restarted when up to date): red. |
| **`red_team_the_next_press_starts_a_stopped_node_without_a_network`** | The new version in place, its node down and no network: the next press starts the node, and says it is down when it stays so. Sabotaged (`one-press.json`): red. |
| **`red_team_one_press_waits_for_the_line_and_ends_the_update`** | The line down at every second request, as on a train: one press ends the update, and the page says meanwhile that it goes on by itself. A line that never comes back ends the press as a network failure. Sabotaged (`one-press.json`): red. |
| **`red_team_a_version_s_file_goes_on_from_the_try_before`** | A file whose address names its version is gone on from by the next try, instead of starting over; any other starts afresh. Sabotaged (`one-press.json`): red. |
| **`red_team_an_update_the_disk_has_no_room_for_downloads_nothing`** | A release larger than the free space is refused before its download, as a lack of room. Sabotaged (no look at the space): red. |
| **`red_team_a_program_set_aside_that_still_runs_stops_no_update`** | A program set aside by the update before and still running, as from a key whose copy updated itself, leaves the next update another name to use. Sabotaged (`scripts/sabotage/audit-0-1-34-cli.json`): red. |
| **`red_team_the_new_program_is_on_the_disk_before_the_old_one_goes`** | The new program's bytes are on the disk before it takes the name, the names before the old one is removed, and nothing moves when the disk refuses. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

## `update/download` — a download through cuts (3)

A scripted `curl`; the real one is run by hand.

| Test | What it proves |
| --- | --- |
| **`red_team_an_answer_with_no_end_is_cut_and_leaves_nothing`** | An answer that says no size and goes past its cap ends the program that fetches it, whatever `curl` is installed, and leaves nothing on the disk. Sabotaged (`attack-cli.json`): red. |
| **`red_team_a_download_goes_on_after_a_cut_and_never_from_another_file`** | A release in pieces of 9 kB arrives with no byte sent twice, and what an older download left is removed first. Sabotaged (`bad-network-daemon.json`): red. |
| **`red_team_a_line_that_stays_down_is_given_up_in_plain_words`** | Five cuts in a row with nothing received end it, in words before `curl`'s; with nobody there the next source is asked at once. Sabotaged (`bad-network-daemon.json`): red. |
| **`red_team_an_answer_is_not_retried_and_a_server_that_cannot_resume_starts_over`** | A 404 is asked once and still reads as "not there"; a server without ranges is asked for the whole file again. |

## `update/gesture` — one press: its notes, its words, one at a time (9)

`crates/itsanas-cli/src/update/gesture.rs`. The defences are in
`scripts/sabotage/one-press.json`.

| Test | What it proves |
| --- | --- |
| `every_step_reads_back_and_a_damaged_note_says_nothing` | Each step and each reason of a failure reads back from `<home>/update-state` as written; a cut or foreign file is no note. |
| **`red_team_an_update_ended_half_way_is_said_and_never_shown_as_going_on`** | A step nobody writes any more for a minute (the computer slept, the update was killed) reads as interrupted, and as done when the version it brought is the one reading; an ending is forgotten after a while, and a clock set back says nothing. Sabotaged (a note believed at any age): red. |
| `every_failure_says_that_nothing_was_lost_in_plain_words` | Every reason says, in each of the three languages, that nothing was lost or changed, with no word of the trade; a download says how much is here. |
| `a_reason_is_what_a_person_can_act_on` | What `curl`, the disk and the release check answer is told apart as the network, the room, a source build, or neither. |
| `a_tray_is_told_what_is_ready_then_at_work_then_new` | `update --brief`: the version ready, the update at work with its percentage, "Try again" after a failure even when the daily look has not found the version, then the news, then nothing. |
| `a_tray_speaks_the_language_chosen_in_the_page` | The language chosen in Settings wins over the system's; one not spoken here is English. |
| `the_note_follows_the_download_in_every_home` | While a file arrives the note in every home says how much of it is here; the last word stays. |
| **`red_team_two_updates_never_write_one_download`** | A second update, pressed or the daemon's own, is refused while one works, and let in after it. Sabotaged (let in): red. |
| **`red_team_a_daemon_that_starts_ends_the_note_saying_it_did_not`** | A daemon that starts on the version waited for removes the note saying it did not come back; a note about something else stays. Sabotaged (`scripts/sabotage/audit-0-1-34-cli.json`): red. |

## `setup::invited` — setup by the message somebody sent (`setup/tests/`) (3)

`setup/tests/invited.rs`, over a coordinator that admits by invitation. Plan `scripts/sabotage/invite-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_message_alone_makes_a_member_even_after_a_setup_cut_half_way`** | The message gives the coordinator, its device, the code and the room. Cut before it registered, setup run again without the message goes on with it, and what waits is there once. Sabotaged (`scripts/sabotage/invite-36.json`: nothing kept of the message): red. |
| **`red_team_a_false_invitation_leaves_no_account_behind`** | An inviter who is not who the message says, a name taken, a message cut: no words are shown and no account is made. The code admits one account, the next is told. Sabotaged (`scripts/sabotage/invite-36.json`: the account made before asking): red. |
| **`red_team_an_invitation_does_not_move_an_account_to_another_network`** | An account on another network is told, and keeps its coordinator. Sabotaged (`scripts/sabotage/invite-36.json`: the message chooses): red. |
| **`red_team_an_invitation_never_moves_the_coordinator_of_an_account`** | A link that names the coordinator's device beside another address: the account keeps the address it has, and the other is not called. Sabotaged (`scripts/sabotage/invite-36.json`): red. |
| **`red_team_a_message_left_behind_gives_way_to_what_the_person_says_now`** | The message a setup that stopped left is followed when nothing else is said, and gives way to a code or a coordinator of the person's own. Sabotaged (`scripts/sabotage/invite-36.json`): red. |

## `answers` — the unattended answers file (2)

| Test | What it proves |
| --- | --- |
| `an_answers_file_says_everything_but_the_secrets` | Every non-secret key of an answers file is parsed into Answers, and none of them is a secret. |
| `a_mistyped_answer_is_refused_not_ignored` | An unknown or mistyped key in the answers file is refused, never silently ignored (a typo must not leave a machine offering nothing). |
| `an_answers_file_with_an_invitation_names_no_coordinator_beside_it` | An answers file takes `invitation`, refuses one that cannot be read, and refuses a coordinator or a code beside it. |

## `secrets` — the 24 words and the passphrase, never in argv, env or a web page, copied and saved on a Mac and under zenity (12)

The native window per platform (WinForms through PowerShell on stdin, osascript,
zenity, kdialog) or the terminal. Only the built command and the parsing are
tested: no window was opened by a test.

| Test | What it proves |
| --- | --- |
| **`red_team_no_secret_window_carries_a_secret_in_argv_or_env`** | For every backend (PowerShell, osascript, zenity, kdialog) and every ask, the built Command's argv and env hold no recovery word and no passphrase; Sabotaged (phrase put in argv): red. |
| `the_mac_words_window_offers_copy_and_save_and_empties_the_clipboard_it_filled` | The Mac's words window has Copy, Save to a file... and I have written them down, as the Windows one; the words reach the clipboard and the file from AppleScript itself, never a shell; the clipboard is emptied when the check ends if it still holds them. |
| `the_linux_words_window_offers_copy_and_save_on_the_desktops_clipboard` | zenity's words window has Copy and Save to a file... as extra buttons, shown again after each; the clipboard is the desktop's own tool (`wl-copy` under Wayland, else `xclip` or `xsel`), the words on its standard input, emptied when the check ends if it still holds them. |
| **`red_team_typed_back_words_are_checked_not_waved_through`** | Words_match accepts the right words at the asked positions (case and spaces tolerated) and refuses wrong, missing or swapped ones; Sabotaged (any non-empty word accepted): red. |
| **`red_team_a_passphrase_window_goes_with_the_program_that_asked`** | Every window of `secret-window.ps1` watches the program that opened it, and closes when that one is gone. Reads the script; driven for real by hand on 2026-12-24: the asking program killed, the window closed. Sabotaged (`scripts/sabotage/secret-window.json`: not watched): red. |
| **`red_team_the_passphrase_window_states_the_rule_the_core_enforces`** | `secret-window.ps1` refuses a new passphrase with itself still open, so its numbers must be `MIN_PASSPHRASE_CHARS` and `MAX_PASSPHRASE_CHARS`; it counts characters as the core does, not .NET's UTF-16 units; the rule reaches only a passphrase being chosen, never one being asked for; and a Show box exists. Reads the script: no window is opened by a test (the closures were driven for real once, by hand, with a timer clicking OK: 5 characters, three emoji, 129 characters and a mismatch each kept the window open with the right sentence, and a 3-character existing passphrase passed). Sabotaged five ways (either number; the `$Twice` guard; `.Length`; Show on the first box): red. |
| **`red_team_the_words_can_be_seen_and_one_of_them_corrected`** | On Windows, the real script driven with `ShowDialog` replaced, so nothing is shown: the 24 words are hidden until *Show the words*, then on several lines; the count leaves out the numbers of a sheet; two words keep the window open; asked again, it holds what was typed with the wrong word selected, and correcting it changes no other. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| `the_installers_state_the_rule_the_core_enforces` | `provision.sh` and `provision.ps1` say the rule before their build, in the core's numbers, and only for an account about to be made: a machine provisioned again keeps the passphrase it has. |
| `positions_are_three_distinct_words_of_the_twenty_four` | The confirm step asks 3 distinct positions within 1..=24, in order. |
| `the_windows_reply_survives_any_code_page` | The window's reply comes back base64-encoded, so a non-ASCII passphrase is not mangled by the console code page. |
| `the_secret_window_is_the_platforms_own_or_the_terminal` | The backend choice is the platform's own window when there is a desktop and the terminal otherwise (an SSH session included), and gives a clear error naming what to install when there is neither. |
| **`red_team_words_saved_over_an_open_file_are_the_owners_alone`** | On Unix, `save_words` writing the 24 words over an existing 0644 file leaves it with no group or other permission bits and holding exactly the phrase. |

## `service` — the background service under the installers' names, brought up to date by `update` (3)

| Test | What it proves |
| --- | --- |
| `every_name_matches_what_the_installers_and_clean_scripts_use` | Task, unit, plist, passphrase-file, tray-autostart and macOS application names, with and without an instance, match provision.ps1/provision.sh/macos.sh and clean.ps1/clean.sh. |
| `a_mac_app_opens_its_own_nodes_menu_bar_item_and_settings` | `~/Applications/ITSaNAS.app` and `ITSaNAS-b.app`: an `Info.plist` naming `net.itsanas.app` and the launcher, an `.icns` whose length is its own, and a launcher that names its node's menu-bar item and opens its node's Settings, never another's. Sabotaged (the instance dropped from the launcher): red. |
| `the_mac_app_starts_a_stopped_menu_bar_item_and_opens_settings` | (Unix) The launcher run for real against a `launchctl` that says the item is not loaded and an `itsanas` that only logs: it bootstraps the item into `gui/UID`, kickstarts it (loaded is not running after "Quit the icon") and runs `itsanas --instance b settings`; a program path holding `'` and `$( )` runs as it is and no command in it does. |
| **`red_team_a_program_of_the_persons_named_itsanas_is_never_replaced_or_removed`** | A bundle at `~/Applications/ITSaNAS.app` whose `Info.plist` does not name `net.itsanas.app` is left as it was by setup, by update and by removal. Sabotaged (every bundle taken for ours): red. |
| `an_update_gives_a_mac_with_a_menu_bar_item_its_app_and_no_other` | `update` writes the application only where the node's menu-bar item is installed (a server, `--no-service`, gets none), rewrites it when the program moved, leaves an up-to-date one alone, and removal takes it away. Sabotaged (the condition inverted): red. |
| `the_stop_file_is_the_wrappers_and_a_start_lifts_it` | `Paths::stop_flag` names `%LOCALAPPDATA%\itsanas\stopped-NAME`, the path the wrapper reads. `hold_stopped(true)`, used by `stop()`, creates it with its folder. `hold_stopped(false)`, used by `start()` and uninstall, removes it, and a missing file is not an error. |
| **`red_team_a_start_menu_entry_a_person_deleted_stays_deleted`** | Windows: the tray's own script makes "ITSaNAS settings (tester).lnk", which opens that node's settings; deleted by a person, it is not made again. Sabotaged (`menu-37.json`): red. |
| **`red_team_a_link_gives_the_program_no_other_order`** | `itsanas://join#...` as Windows and Linux hand it over: one word after `--`; an option or a command written into it is refused. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| **`red_team_a_link_that_is_no_invitation_opens_nothing`** | Another address, another word than `join`, nothing, or 4 KiB of it: no page opens. Sabotaged: red. |
| `windows_opens_the_links_with_the_program_where_it_is_now` | Windows, in a key of the test's own: the command written names the program with its quotes, and follows it when it moves. |
| **`red_team_a_program_that_runs_is_replaced_by_the_one_that_sets_up`** | `setup` run from a newer download while the program it replaces runs (a real process holds it): the new one takes its place, and nothing is left beside it. Sabotaged (`scripts/sabotage/audit-3-ship.json`: renamed over it): red on Windows. |
| **`red_team_the_program_the_services_run_follows_the_one_updated`** | Installed under a prefix, the program updated is not the copy the services run: that copy is brought to the same version when it is older or answers nothing, never taken back, and never made where there is none. Sabotaged (`scripts/sabotage/audit-3-ship.json`: nothing brought; a newer one replaced): red each. |

## `launchd` — a Mac's service started again (3)

| Test | What it proves |
|---|---|
| **`red_team_a_mac_s_service_is_started_once_the_one_before_is_gone`** | `bootout` returns before launchd has let the job go, and a `bootstrap` meanwhile is refused ("5: Input/output error"), which left a Mac stopped after an update (2026-12-24). The start waits for the job to be gone, asks a refusal again a few times, and says one that lasts. Sabotaged (`one-press.json`): red. |
| **`a_service_turned_off_at_login_starts_when_asked_and_stays_off_at_login`** | launchd refuses a disabled job the same way: it is enabled for the start and disabled again after. Sabotaged (`one-press.json`): red. |
| `a_real_job_slow_to_end_is_started_again` | (macOS) The real launchd and a job that takes three seconds to end: started again while it runs, both starts succeed and it runs. |

## `refresh` — what surrounds the program, brought up to date (2)

| Test | What it proves |
| --- | --- |
| `an_update_brings_an_old_wrapper_up_to_date_and_creates_none` | `update` rewrites each node's `run-daemon*.ps1` that differs from this version's (`refresh_windows_wrapper`, called from `restart_every_node`): the laptop's log after 0.1.12 still showed `NativeCommandError` blocks, because only `setup` wrote the wrapper. An up-to-date wrapper is left alone, a missing one is not created. Takes effect at the next logon: the running loop keeps the text it started with. Sabotaged (never rewritten): red. |
| **`red_team_an_update_brings_the_icon_of_a_mac_and_of_linux_too`** | The first start of a new version rewrites the menu-bar script of a Mac and the Linux tray's, beside the program or in the share directory, once, and makes none where there was none. Sabotaged (beside the program only): red. |

## `texts` — the Windows wrapper's log and restarts, the task, tray, unit and plist as text (9)

| Test | What it proves |
| --- | --- |
| `names_and_paths_are_quoted_where_they_land` | Instance names and paths are quoted in the generated task script, unit and plist, and none of them contains the passphrase. |
| `the_windows_tray_starts_now_and_only_once` | The Windows tray script starts the icon at once, not only at the next logon, and first looks for one already running for that node (default or instance), so a second setup adds no second icon. Sabotaged (no start; check ignoring the instance): red. |
| **`red_team_the_windows_wrapper_logs_plain_utf8_and_restarts_a_requested_restart_at_once`** | The wrapper the logon task runs sets the console's encoding to UTF-8 before the daemon starts, merges stderr with `2>&1` and writes each line as its text (`ForEach-Object { "$_" }`), so `daemon-NAME.log` holds what the daemon wrote: it showed `nÔÇÖa pu ├¬tre` and a `NativeCommandError` block around each stderr line (hand test, 2026-10-22). Exit 0 still ends the loop; exit 75 restarts at once with the failure pause reset, at most three times in 60 s (red team, 2026-10-23: a daemon exiting 75 at every start restarted every second for ever) -- past that it takes the failure path's pause, doubled up to 300 s, and logs one line saying so; any other code restarts after the pause. The script is ASCII (written without a BOM), and `install/provision.ps1` writes the same code. Sabotaged seven times (encoding line, the `ForEach-Object`, the exit-75 branch, the `ForEach-Object` in provision.ps1, the restart limit removed, a restart not counted, the limit widened in provision.ps1 alone): red each time. |
| `every_linux_install_keeps_two_memory_pools_and_the_same_limits` | The unit `itsanas setup` writes, the one of `install/linux.sh` and the client image all set `MALLOC_ARENA_MAX=2`; both units have the same memory limits. |
| `the_windows_scripts_parse` | (Windows) The generated wrapper, task, tray and ACL scripts, the secret window and the tray icon script all pass PowerShell's Parser::ParseFile, with and without an instance. |
| **`red_team_a_stop_on_purpose_survives_the_repetition`** | The task's five-minute repetition must not undo a stop on purpose (red team, 2026-12-06: `itsanas` ends the task to reset a passphrase, sign keys, delete a node or replace the program, and a daemon that exits 0 is done). The wrapper defines `$stopFlag` (`%LOCALAPPDATA%\itsanas\stopped-NAME`). Before its loop it exits when that file is younger than this boot and removes an older one. The loop's first line breaks when the file appears, and exit 0 writes it. Sabotaged twice (the boot check emptied, exit 0 writing nothing): red each time. |
| **`red_team_update_keeps_a_disabled_task_disabled`** | `update` re-registers a task that lacks the new settings with `Register-ScheduledTask -Force`, which enables it. When the old task's state was `Disabled`, the refresh script runs `Disable-ScheduledTask` after registering and before saying `re-registered`, so a node kept off logon stays off (red team, 2026-12-06). Sabotaged (the line removed): red. |
| **`red_team_the_wrapper_rotates_inside_its_loop`** | A daemon log reached 20 MB because the 5 MB rotation ran only when the wrapper started, and a wrapper lives through weeks of restarts. The rotation now sits inside the loop, before each daemon start, and there is only one. The wrapper writes a timestamped `wrapper started` line, and each of its own log lines carries the time. Sabotaged (rotation moved back above the loop): red. |
| `the_windows_task_neither_expires_nor_stays_dead` | The task that `setup` registers, and that `update` re-registers, has `-ExecutionTimeLimit ([TimeSpan]::Zero)` (the default 72 hours stopped the daemon tree) and `-MultipleInstances IgnoreNew`, and repeats every five minutes after logon, so a wrapper killed with its daemon returns. `update` re-registers only a task that exists and lacks `PT0S` or `PT5M`. Sabotaged (time limit removed): red. |

## `passphrase_file` — the service's passphrase file, and whether a launchd agent is disabled (4)

| Test | What it proves |
| --- | --- |
| `a_disabled_launchd_agent_is_read_as_disabled_and_no_other` | Settings' Start at login on a Mac reads `launchctl print-disabled`: `=> disabled` (and the older `=> true`) is off, an enabled or unlisted agent is on, and a label sharing a prefix is another account's. |
| `the_passphrase_file_reads_back_in_both_forms` | A passphrase file written by setup or by the installers reads back as the same passphrase. |
| **`red_team_a_windows_passphrase_starting_with_a_hash_reads_back`** | A bare Windows passphrase such as `#Horse-Battery-9` is not taken for linux.sh's commented placeholder, and is written and read back, so setup does not stop at the Secret step for ever; Sabotaged (any leading # read as the placeholder): red. |
| `the_passphrase_file_is_written_whole_and_alone` | The service's passphrase file is written in full, with owner-only permissions, and holds nothing else. |

## `verify` — the final check (4)

| Test | What it proves |
| --- | --- |
| `the_first_machine_of_an_account_passes_the_daemon_check_while_exposed` | A held store with a snapshot saying `copies 0 of 2` passes "the daemon is healthy": every first machine of an account is exposed by definition, and setup must not end on a failure about a working daemon. Sabotaged (`exposed` not accepted): red. |
| `an_unreachable_laptop_is_not_a_failure_an_unreachable_forward_is` | The dial-back verdict passes a machine behind NAT that announced nothing, and fails one whose announced forward cannot be reached, giving a remedy. |
| `the_snapshot_count_is_read_as_the_daemon_writes_it` | The canary check parses the daemon's snapshot file count in the format the daemon writes; otherwise every setup would fail its last check. |
| `the_folder_check_leaves_a_welcome_file_and_never_a_second_one` | Against a fake daemon counting the folder, the folder check passes, leaves `welcome.txt` (the witness the person opens on another machine), and a second run leaves no second file. |

## `web` — the local setup and Settings page, its features, the name and space rules, the theme and the legal block, the pace slider (66)
## `web` — the local setup and Settings page, its features, the name and space rules, the theme and the legal block, the pace slider, the update and what is new (67)

`crates/itsanas-cli/src/setup/web/` (tests in `web/tests/`). `itsanas setup`
on a desktop and `itsanas settings` serve a page on 127.0.0.1 with a random
port and a 128-bit token, std::net only. The tests run a real server
in-process with stand-in secret windows; no real browser is launched. The page
speaks the language chosen in its list (kept in `<home>/language`, since each
page is a new port and so a new, empty browser storage), else the browser's
`Accept-Language`; the layout was checked by hand with Playwright at 1440, 390
and 375 px (no horizontal scroll), which CI does not run.

| Test | What it proves |
| --- | --- |
| **`red_team_a_phone_answers_a_look_while_a_round_holds_the_node`** | A section that only reads answers while a round holds the node; what changes something waits. Sabotaged (`audit-cli.json`): red. |
| **`red_team_two_calls_at_once_each_have_the_node`** | On a computer with no daemon, two requests at once each get the node. Sabotaged (no turn): red. |
| `the_stop_handle_ends_a_server_that_would_otherwise_wait_for_the_idle_exit` | The phone's Back ends the page server at once, where only the idle exit would: a stopped server stops answering, so the account is not left reachable by a page nobody looks at; Sabotaged (`Stop::stop` does nothing): red. |
| `checking_words_names_the_misspelt_one_and_accepts_only_a_whole_phrase` | The phone's native screen checks the 24 words as they are typed: a word in no recovery phrase is named by its number, a phrase still being typed is not accepted and names no word; Sabotaged (every phrase ok): red. |
| **`red_team_no_response_ever_carries_a_recovery_word_or_the_passphrase`** | Two whole setups driven through the page's HTTP API with a scripted person in place of the window; then Show my 24 words and Change my passphrase on each account; every byte that came back (static files, plan, every state poll, run reply, those two jobs) holds neither passphrase nor the 24-word phrase, nor any word of it the other run did not also say; Sabotaged (engine emits the phrase in an event, so in the state JSON): red. |
| **`red_team_a_mistyped_passphrase_shows_no_words_asks_no_new_one_and_stores_nothing`** | Settings' Show my 24 words and Change my passphrase on a mistyped passphrase: no window shows the words, no new passphrase is asked, the copy the service reads is not replaced and the keystore is not re-sealed. Sabotaged (no proof of the current passphrase before the new one is asked): red. |
| `the_page_finds_files_by_words_and_a_change_keeps_to_them` | `POST /api/files` with `find` answers the files that have every word, and a rename asked meanwhile answers the same search. Sabotaged (`scripts/sabotage/photos.json`): red. |
| **`red_team_the_page_withdraws_a_listed_full_id_and_never_this_machine_nor_a_stray_one`** | Settings' device list against a real coordinator, an account of two machines and another account's: an abbreviated id, this machine and another account's device are each refused and stay live; the listed full id of the other machine is withdrawn. Sabotaged (the `known` check dropped): red. |
| `the_page_lists_the_duplicates_with_the_space_they_take` | `/api/duplicates` answers on the Settings page with the account's exact duplicates and the space removing the copies frees; the button's `POST` puts the copies in the account's trash and answers the list as it then stands, and without the stamp of the list shown it is refused. Sabotaged (the route dropped): red. |
| **`red_team_settings_shows_pledge_used_and_own_used_while_the_daemon_holds_the_store`** | `/api/state` gives `settings.usage` while the node holds the store: what this machine holds for other accounts, for how many, its pledge and what the account may keep; the page has the "Space used" card and the script draws it. Sabotage: the `usage` field dropped (`scripts/sabotage/usage.json`). |
| **`red_team_the_page_shows_who_holds_what_with_short_ids`** | `/api/holdings` answers on the Settings page with what this machine holds per account, its pledge and the machines holding the account, by short id only; the page has the section. Sabotaged (the route dropped): red. |
| **`red_team_removing_the_account_through_the_page_needs_its_name_where_pieces_are_only_here`** | A phone's page over a held node and a real coordinator, with a file only this node has: the check reports the pieces as only here; no name, a truncated name and another name are each refused with the home, the slot and the shell untouched; the right name erases the home, frees the device's place and tells the shell. Sabotaged (the name is not required): red. |
| **`red_team_deleting_the_account_through_the_page_takes_its_own_name_typed`** | `/api/delete` with no name, a truncated one or another account's: refused, the home stays and the shell is told nothing; the account's own name deletes it, erases the home and tells the shell. Sabotaged (the typed name not compared): red. |
| **`red_team_a_phone_refuses_to_replace_the_keys_under_an_open_node`** | `/api/forgot` answers 403 on a phone, whose open node would hold the store for good, and says to lock and choose I forgot. Sabotaged. |
| **`red_team_a_computer_that_removes_the_account_leaves_no_service_behind`** | A computer removes the account from Settings as a phone does, and its scheduled task, unit or agent and the tray's start at logon go with it (`ServiceControl::uninstall`). Sabotaged (no `uninstall`): red. |
| `the_copies_level_is_cheapest_until_chosen_and_only_a_level_offered_is_taken` | `GET /api/copies` shows `cheapest` and the levels offered; `POST hosts=99` and `where=2`, each sent alone, are saved for the whole account, and `declared=95` and `off` in this machine's config; `hosts=99.99`, `where=4`, `declared=best` and a form with one good and one bad field are refused with 400. A phone changes the level and the place, and is refused a declaration with 403, which changes nothing. |
| **`machines_typed_on_the_page_are_kept_listed_and_forgotten`** | `/api/peers` adds an address to the node's file and lists it, refuses a parked `relay:` machine, forgets it, and is refused to a shell without Advanced. |
| **`a_setup_that_stopped_at_the_device_limit_says_so_to_the_page`** | A failed run whose refusal names the device limit carries `atCap`, which opens the devices under the failure; any other refusal does not. |
| **`red_team_another_account_never_takes_the_home_of_one_already_here`** | "Set up another account" (POST /api/another) refuses the name of an account already on this computer (409) and a name that is no instance name (400), and accepts a free one; Sabotaged (existing-home check dropped): red. |
| **`red_team_what_a_request_came_to_stays_on_the_page`** | Going back to a date, files read back, the activity and the duplicates: what each came to, and why it was refused, is still on its line once the request is over. The page's own functions run under Node over a stub of the browser; without Node, only the script's text is held. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_a_delete_refused_in_its_window_is_said_after_the_trash_is_read_again`** | A delete for good refused in its window is said under the trash, which is read again just after. The page's own functions run under Node over a stub of the browser; without Node, only the script's text is held. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_a_rebinding_host_with_the_right_token_is_refused`** | GET /api/state and POST /api/quit under Host evil.example:PORT with the valid token are 403, and the server keeps serving; Sabotaged (Host check dropped): red. |
| `a_foreign_host_is_refused_before_anything_is_served` | A rebinding name, another port, no port, a localhost-prefixed name, no Host and two Host headers all get 403 for the page itself; 127.0.0.1:PORT and localhost:PORT get 200; Sabotaged (Host check dropped): red. |
| `the_api_refuses_a_missing_or_wrong_token` | /api/state, /api/plan and /api/run with no token, a token one digit off, or the right token beside a wrong one are 403; the right token is 200; Sabotaged (token check forced true): red. |
| `a_cross_origin_request_is_refused_and_no_cors_header_is_sent` | A POST with a valid token from Origin evil.example, null, another local port, or Sec-Fetch-Site cross-site is 403; the page's own origin is answered with no Access-Control-* header; Sabotaged (Origin check skipped): red. |
| `oversized_requests_are_refused_without_being_read_whole` | A head one byte over 16 KiB that never ends gets 431, and a body announced at 64 KiB+1 or 10 MB that is never sent gets 413, both before the read timeout, so neither is waited for or read whole; Sabotaged (head limit raised; body limit removed): red. |
| **`red_team_connections_taken_again_and_again_leave_the_page_answering`** | A program that holds every connection in silence, and takes another as soon as one ends, does not keep the page from its answers: the oldest one that said nothing makes room. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_connections_dripping_bytes_cannot_starve_the_page`** | Sixteen connections each sending one byte every 2 s (under the per-read timeout) are dropped at the 10 s connection deadline, and the person's next API call is answered; Sabotaged (per-read timeout only): red. |
| `every_response_says_no_store_and_forbids_framing` | The 200 page/js/css, 404, 403 (Host), 403 (token), 200 API and 431 answers all carry no-store, a CSP with script-src 'self' and frame-ancestors 'none', X-Frame-Options DENY, nosniff, no-referrer and Connection: close; Sabotaged (Cache-Control max-age=60): red. |
| `while_a_window_is_open_the_page_is_told_so_and_a_closed_window_says_what_to_do` | While a stand-in window blocks, /api/state says running and waiting on the 24 words, and a second /api/run is 409; once the window closes, the state says failed with a remedy, waiting is cleared and no keystore was written; Sabotaged (waiting never set): red. |
| `settings_steer_through_the_control_file_and_change_the_pledge_through_the_engine` | On a node set up through the page: the setup page refuses Settings actions (404); Settings pause writes the control file, a pause 'for 1h' writes a pause with an end (`until`), resume clears it, a pledge change through /api/run reaches the node's config, and sign out deletes the passphrase file; Sabotaged (sign out a no-op): red. |
| `the_page_asks_no_secret_loads_nothing_from_elsewhere_and_sends_its_key_in_a_header` | Index.html has no password field or textarea and keeps the never-type and window-opened sentences; no embedded file names an http(s) address or a CDN; app.js sends the X-Itsanas-Token header, clears the address with history.replaceState, and uses neither innerHTML nor eval. |
| `a_desktop_is_needed_for_the_page_and_ssh_never_counts_as_one` | Has_desktop: Windows and macOS yes, Linux only with a display, any SSH session no (X forwarding included), so setup falls back to the terminal where a browser would open unseen. |
| `the_browser_is_opened_by_the_systems_own_program_with_the_url_as_one_argument` | Browser_command builds rundll32 url.dll,FileProtocolHandler / open / xdg-open with a URL containing # and & as one whole argument, never through cmd. |
| `the_page_learns_a_taken_username_before_anything_is_made` | POST /api/name says "yes" for a name the coordinator holds and "no" for a free one, and writes no key. |
| `no_two_functions_of_the_script_have_one_name` | Of two functions of one name in the page's script the browser keeps the last, silently. Sabotaged by hand (one renamed as another is): red. |
| **`red_team_the_page_says_when_no_coordinator_would_take_a_username`** | POST /api/name answers `invalid` with the reason for a name `validate_username` refuses, which a lookup reads as free: `marie_1` was told so, made her keys, and was refused at registration with a remedy about something else. Next stops on it for a new account. Sabotaged twice (the check in `check_name`; the branch in `validate`): red. |
| `every_reason_a_username_is_refused_has_a_french_translation` | The three sentences of `validate_username` are in `i18n.js`: the page shows what the server says. |
| **`red_team_the_page_answers_nothing_for_the_person_and_offers_the_existing_account_first`** | "No, I already have an account" comes first, neither answer is checked, no answer reads as no answer, and Next refuses until one is chosen: the preselected "new" made a second account for a person who meant to join their own (Nicolas, 2026-10-14). Reads the page and the script, no browser. Sabotaged five ways (`checked` on either; "new" first; `accountKind` falling back on `'new'`; the branch in `validate`): red. |
| `the_page_proposes_the_built_in_coordinator_and_the_code_s_split` | /api/state proposes `DEFAULT_COORDINATOR` and the split of `Split::DEFAULT`, so the space page's "you get" is the code's bargain. |
| **`red_team_a_chosen_path_never_lands_inside_a_script`** | On the three systems the folder chooser gets its start folder through an environment variable, never inside its script, so a folder name cannot run as code. Sabotaged (path in an argument): red. |
| `a_gtk_bookmark_escapes_what_a_url_cannot_hold` | A space or an accent in the folder is percent-encoded in the GTK bookmark line. |
| `every_pace_step_is_said_in_every_language` | The slider's words come from the server's table through `t(step.words)`, which the scan of the script cannot see: each step's words is a key of the French and the Chinese tables. |
| `the_pace_slider_posts_seconds_and_hides_thirty_seconds_and_live_without_app_mode` | `/api/state` sends the slider's thirteen steps, auto to 1 min, without application mode, and fifteen with it (30 s and live last); posting `every=600` writes `interval 600` in the control file and reads back as the step in force; 30 s and live are refused (409, "application mode") without the mode and `live` is taken with it. Sabotaged (every step sent whatever the mode): red. |
| `a_phone_is_told_the_pace_and_an_iphone_has_none` | An Android phone has the slider (`Features::pace`), and the app is told `pace` with the step, so that its open app keeps the new pace at once; an iPhone is refused the route (403). Sabotaged (the gate always open; the app not told): red. |
| `every_text_of_the_page_has_a_french_translation` | Every text between tags, placeholder and label of the page, and every `t('...')`, `N('...')` (a table's text, translated where shown) and `say('...')` string of app.js, is a key of the French table as i18n.js is parsed entry by entry (no longer a substring search, which a French value could satisfy). Sabotaged (one entry removed): red. |
| `every_language_of_the_page_says_all_the_french_one_says` | Every language of `LANGUAGES` other than English and French (Chinese, `zh`, since 2026-11-23) has exactly the French table's keys, none empty, each value with the `{slots}` of its key, and an `<option>` in the page's list; a browser asking `zh-CN` first gets Chinese. French is what every other test holds against the page, so a language equal to it is complete. Sabotaged (one Chinese entry removed; `{size}` dropped from one; the option removed): red each. |
| `the_french_table_has_one_entry_per_english_text_and_none_empty` | i18n.js parses whole (an unreadable line fails, it is not skipped), holds over a hundred entries, no English key twice (the browser would silently keep the last) and no empty French value. Sabotaged (a key repeated): red. |
| `no_text_set_by_the_script_skips_the_translation` | app.js sets no visible text from an English literal (`textContent = '...'`, `confirm('...')`) nor shows the server's `said` raw: the Settings sentences that stayed English in the hand test of 2026-10-22. Sabotaged (`reply.said` shown raw): red. |
| `the_page_speaks_the_browser_s_language_until_one_is_chosen` | `language_of` picks, from `Accept-Language`, the most preferred language the page speaks by primary tag and `q` (French for `fr-FR`, `FR-ca`, `de,fr;q=0.8`; English for `en-GB,…,fr;q=0.8`; none for `de, *` or a bogus `q`), and GET / then starts `<html lang="fr" data-lang="fr">`; with no header the page is left to `navigator.language`. Sabotaged (no language accepted): red. |
| `a_language_chosen_in_the_page_is_kept_in_the_node_s_home_and_wins_over_the_browser` | POST /api/language needs the key (403), refuses a language the page does not speak (400), and writes `fr` to `<home>/language`; the next server, for a browser asking English, serves French. During a setup, before the home exists, nothing is created for it (kept at the run's end). Sabotaged (choice not written): red. |
| `what_settings_hears_from_the_server_has_a_french_translation` | On a node no daemon runs, every line Settings is told by pause (twice), resume (twice), sync now (paused and not) and interval auto, and the Disks refusal, is a key of the French table, so `said()` shows it in French. Sabotaged (one sentence's entry removed): red. |
| **`red_team_the_windows_folder_chooser_opens_in_front_and_on_the_screen`** | On Windows, Browse opens the system's own folder window (`IFileOpenDialog`), owned by a topmost window shown at the centre of the screen. The old tree dialog opened behind Settings, larger than a 1382x864 screen with its OK button off it, so Browse seemed to do nothing (2026-12-02). Sabotaged (the owner never shown): red. |
| `a_disk_action_says_it_is_working_and_the_portable_copy_says_what_it_writes` | A disk action shows "Working" with the elapsed time from the click until its answer: the portable copy downloads every system's program inside its request, and after the confirmation the page showed nothing for a minute. The portable row says it writes every system's program and no account. Sabotaged (no progress; "this kind of system only"): red. |
| `the_iphone_tests_open_groups_this_page_has` | Every Settings group the iPhone's UI tests open by its title, and the one that tells them Settings opened, is a group of `index.html`: renaming "Security" turned three of them red thirty minutes into a Mac job (2026-12-02). Sabotaged (a group renamed in the page only): red. |
| `the_usb_copy_and_the_portable_copy_are_in_one_group_the_account_first` | "Copy this account to a USB key" and the Disks card, with the portable copy, are in one group, "USB keys and drives", the account first. The USB copy was in Security, and the owner wrote a portable copy with no account while looking for it (2026-12-02). Sabotaged (a group boundary between them): red. |
| **`red_team_what_a_settings_control_did_is_said_where_the_person_looks`** | Five places where a control was silent now answer: the jump to the USB copy opens its closed group first; the USB copy's step shows its elapsed time; an old job's result no longer replaces this page's "asked"; Check for updates answers beside its button, not in the red line; replacing the keys asks in the page's language. This machine's location choice is shown from its configuration before the list arrives. The lists that ask the node or the coordinator (trash, positions, files, machines, devices, withdrawing one) and signing out say "One moment…" on their own line before the request and hold their card's buttons until it answers; a window that may be behind the browser is said to be in the taskbar or the Dock. Sabotaged (each one undone): red. |
| `settings_is_one_column_of_cards_with_the_usb_copy_shown` | With the steps' list hidden, `main` spans the whole grid (Settings fell into the list's 260 px column on a 1440 px screen); every Settings heading is in a card of its own; the `#st-usb` section "Copy this account to a USB key" is shown (not `hidden`) and says that whoever opens the key with its passphrase IS the account. Sabotaged (the grid rule removed): red. |
| **`red_team_the_usb_copy_answers_only_the_page_s_key_and_only_in_settings`** | GET and POST `/api/keys`, GET and POST `/api/copy-to-key` with no token or a wrong one are 403 and name no drive, and no copy is started; on the setup page all four are 404. Sabotaged with `scripts/sabotage.py` (the token check forced off; the Settings guard dropped from `/api/copy-to-key`, then from `/api/keys`): red each time. |
| `a_key_without_room_or_already_holding_an_account_does_not_fit_and_says_why` | `/api/keys` with five stand-in drives on a real account: a roomy exFAT key fits; a FAT32 key with 512 bytes free does not (`why: room`, a reason with the free room, the FAT32 warning), before the programs are measured (the guess) and after (the stand-in's 1 KiB) -- a 1 MiB key passed or failed on which came first, red on ARM on 2026-10-29; a key holding an account does not (`why: account`); an NTFS key fits with the Mac warning; the account's own home does not (`why: inside`); the sizes and `copying` are in the reply. POST `/api/keys` (Another folder…) gives the same row for a chosen path, and `why: path` for a relative one. Sabotaged (the account check off; the room check off; the 1 MiB key back, red at the measured read every run): red. |
| **`red_team_the_copy_refuses_a_path_the_jobs_would_refuse_and_starts_nothing`** | POST `/api/copy-to-key` with no path, a relative path, a line break, a NUL, a key that holds an account or this account's home is 400, and the injected spawn is never called (no passphrase window for a copy that cannot happen); a good key is 202 and spawns once, for that path. Sabotaged (`check_path`'s refusal skipped; the account check off): red. |
| `a_second_copy_while_one_runs_is_refused_and_the_page_follows_the_first` | Two POSTs at once: one 202, one 409, one spawn; the old run's "done" was removed so the poll says running with no progress; once the first process exits and the background run writes a step, a third POST is still 409 and `/api/keys` says `copying`; once the status says done, the poll shows its message and a new copy may start. Sabotaged (the running check off): red. |
| **`red_team_a_copy_is_refused_while_the_last_one_started_has_not_spoken`** | The child the page started exits without a status written since (its background run starting, or a crash before its first step): a second POST is 409 and nothing is spawned, for two minutes; once a status written since says it ended, a new copy may start. Sabotaged (the two minutes at zero): red. |
| `the_usb_section_has_a_handler_for_each_of_its_controls` | Every button and input of `#st-usb` (Another folder…, Copy here, the path, Refresh) has an `addEventListener` in app.js; app.js calls `/api/keys`, `/api/copy-to-key` and `/api/pick`, and goes to the section when the address says `section=key` or `#key`. |
| `the_disks_section_hands_work_to_the_daemon_and_writes_a_portable_copy_itself` | Settings' Disks section: POST /api/disk for a vault move, a backup or a restore writes `<home>/job` for the running daemon and is refused with 409 when no daemon runs; a portable copy is written by the page itself; the job's result shows in /api/state `settings.job` and `settings.vault`; the button that updates the drives plugged in sends its action with no path. Sabotaged (409 check dropped): red. |
| **`red_team_every_feature_of_a_shell_is_named_in_the_page`** | Every field of `Features` has an element of `index.html` carrying `data-feature` of its name, and the page names no feature the shell lacks: a feature no element names cannot be hidden from a shell without it. Sabotaged (one name changed): red. |
| **`red_team_an_iphone_is_refused_hosting_whatever_the_page_hides`** | `/api/hosting` answers 403 on an iPhone, which ends an app it does not show: a member would lend space nobody can reach. |
| **`red_team_a_route_behind_a_missing_feature_refuses_whatever_the_page_hides`** | On a phone's features the routes of the folder, the disks, the USB key, another account and pause or the interval answer 403 with a sentence, syncing now stays, and a computer is refused a fingerprint it does not have: hiding is not the control. Sabotaged (each gate opened in turn, except the folder picker, which would open a real dialog): red. |
| **`red_team_the_library_of_an_iphone_is_sent_and_freed_as_the_page_says`** | *Photos of this iPhone*: the application hears what was pressed and nothing else, the ages offered are the only ones taken, and Android or a computer answers 403. Sabotaged (`scripts/sabotage/shell-features.json`): red. |
| `a_phone_opens_only_the_settings_its_background_needs` | The rows of what a phone must allow for its background (`Upkeep.kt`, `app/upkeep.js`) reach the app by their own name, opened or said done; any other row is refused (400), and an iPhone has none (403). Sabotaged (`scripts/sabotage/phone-background.json`: whatever row the page sends is passed on): red. |
| **`red_team_a_phones_folders_are_listed_and_stopped_by_name_and_only_on_a_phone`** | The list the app gives reaches the page as the app wrote it, quotes in a name included; Add, Stop with its folder and the line on the Files screen reach the app; Stop with no folder and a value that is neither on nor off are refused and the app hears nothing; a computer refuses the three. |
| **`red_team_a_phone_is_told_whether_its_background_keeps_the_passphrase`** | Nicolas, 2026-12-18: a phone unlocked by fingerprint did nothing in the background, which had no passphrase to open the store. The page offers "Keep working in the background while locked" (on by default); the phone hears the choice (`background-key`), the state carries it back, a value other than on or off and a shell with no background (an iPhone) are refused. On Android the copy is sealed by the keystore (`Vault.keep`, `BackgroundKeyTest`). Sabotaged (`batch-2.json`): red. |
| `a_refused_permission_is_shown_and_the_app_told_which_to_change` | What the phone's system allows reaches the page as the app said it; Change the permission tells the app which of the three it knows, any other word is refused, and a computer has none to change. Sabotaged (any word passed on): red. |
| **`red_team_a_fixed_coordinator_is_the_one_the_name_check_asks_whatever_the_form_says`** | With a coordinator the shell fixed, `/api/name` asks it and not the address in the form, and `/api/state` offers it: a phone cannot be pointed at a network of somebody else's naming. Sabotaged (form first; fixed one not offered): red. |
| `the_name_check_tells_a_person_joining_what_the_account_s_machines_offer` | `/api/name` answers `taken`, `invalid` with the reason and other_pledge_bytes: the largest pledge of the account's machines only to a person joining, null for a new account, for a name nobody holds and for a name no coordinator would take. |
| **`red_team_a_new_account_goes_on_only_after_the_network_says_the_name_is_free`** | The page asks again when Next is pressed, blocks a new account on anything but a free name, asks a person joining under a name no account has to tick "Continue with this name", and forgets the tick when the name changes. Sabotaged (each condition changed): red. |
| `the_space_question_is_answered_by_the_one_rule_every_platform_shares` | `/api/suggest` and the first suggestion in `/api/state` are what `pledges::suggest` says for this disk, for no other machines, for a small pledge and for one too large to fit. |
| **`red_team_a_computer_checks_for_updates_and_an_iphone_does_not`** | Settings' Check for updates is on a computer too: the page tells the computer's shell, which runs `itsanas update` apart; an iPhone, installed by whoever signs it, is refused. Sabotaged (gate back on `metered`; no event): red. |
| **`red_team_the_page_follows_an_update_from_the_button_to_its_end`** | `/api/state` says the version ready, the step at work, how it failed in the three languages with "Try again", and its end; the button and the one that opens the new version's page each tell the computer. Sabotaged (the note left out; the second button telling nobody): red. |
| `what_is_new_is_shown_by_itself_once` | `/api/news` is fresh until it is read, and still answers after. |
| **`red_team_settings_turn_this_accounts_start_at_login_on_and_off`** | Settings' Start at login switches this account's own service (its task, unit or agent) and shows what the system then says; a malformed answer changes nothing, no service means nothing to switch (409), and a phone has no switch (403). Sabotaged (the switch always turns it on): red. |
| **`red_team_the_page_brings_a_version_back_and_renames`** | Settings' file list shows a file's versions (`action=versions`), brings an earlier one back on every machine (`restore`, fetched first when this machine never held it) and renames (`rename`), refusing an empty name: the desktop page had neither (§8 15). Sabotaged (`restore` brings nothing back): red. |
| **`red_team_the_page_trash_acts_only_on_what_is_in_it`** | Settings' Trash lists the account's trash, refuses to delete for good a file that is not in it, restores out of it, and deletes for good what is. Sabotaged (no refusal of a path outside the trash in `deleting::purge`): red. |
| **`red_team_traces_kept_for_less_time_wait_for_who_you_are`** | `/api/traces`: a year until anybody chooses, the durations offered sent with it, zero refused; `never` set at once; ten days only after the engine's own window proved who is there, and not written before. Sabotaged (`traces_need_identity` always false): red. |
| **`red_team_a_rule_that_keeps_less_waits_for_who_you_are`** | A rule that keeps more (a longer wait) is set at once; one that keeps less (a delete at once, nothing kept) starts a job that proves who is there in the engine's own window first, and is set only then. Sabotaged (`needs_identity` always false): red. |
| **`red_team_a_chosen_theme_is_in_the_first_byte_and_survives_the_next_page`** | The theme is in `<html data-theme>` from the first byte, kept in the node's home for the next page, told to the shell, and the dark colours follow the system unless light is chosen. Sabotaged (insertion, saving, telling, each CSS rule): red. |
| **`red_team_the_page_links_only_the_licence_the_source_and_the_security_policy`** | The only links out of the page are the three of the legal block, each to the project, each opened in a tab of its own with `noopener noreferrer`, and no placeholder stands where a text should be. Sabotaged (a `rel` dropped): red. |
| `forgetting_on_a_page_with_no_node_changes_nothing_and_says_so` | `POST /api/forgot` on Settings starts a job that fails with a sentence when there is no node, and the setup page has no such route. |
| **`red_team_a_position_is_given_through_the_page_only_once_chosen_here`** | Settings' Where the machines are: off by default, and a point posted while it is off is refused and the app hears nothing; chosen, the point written (a decimal comma included) is listed as written by hand; the way to it and the route hold that point, and with no position there is no route; given back to the system, it is gone; a word that is no choice, half a point and a point that is no number are refused. |
| `my_machines_ask_a_nas_to_offer_more_and_say_it_waits` | `/api/tend`: how the NAS stands, the ask that waits beside it, a stranger and a wrong number refused, and a phone that would let the others. |
| `the_ask_button_asks_another_machine_and_the_list_says_it_waits` | Settings' "Ask where it is now" (`POST /api/places/ask`) asks another machine of the account by the start of its id and the list says the ask waits beside it; this machine, a stranger and no machine are refused; the answer switch (`answer=on`) is refused while this machine gives no position, kept once it does, and a word other than on or off is refused. Sabotaged (no ask route on Settings): red. |
| `the_status_words_say_what_they_detect_and_what_to_do` | Settings' status words (stale, exposed, short, unknown) each say what was detected and what to do, and the older wordings ("it has not synced for a while", "Cannot tell right now") are gone from the page's script; a `short` status on a machine with several homes says so. |
| **`red_team_a_broken_pledge_is_said_at_the_top_with_the_pledge_that_fits`** | A pledge the disk can no longer hold is said at the top of Settings (`renderAlert`), with a button that lowers it to `pledge_fits_gb`, which the state gives for such a node and `null` for one that keeps its pledge. The status word alone went unseen (field report 2026-12-06). Sabotaged (`pledge_fits_gb` always null; `renderAlert` not called): red. |
| **`red_team_every_field_of_settings_is_read_and_has_its_button`** | Every field of the Settings page is read by its script, and each one that waits for a click has a Save that does something: "Files kept on this machine" was shown and read by nothing, and the space offered had no button. Sabotaged (a button removed): red. |
| `a_machine_is_named_from_the_page` | `POST /api/names` names a machine of the account, the list comes back with the name, and an empty name gives the id back. |
| **`red_team_a_broken_promise_is_said_when_it_starts_and_every_12_hours`** | `phone::alerts::due`: the phone notifies a vault that refuses writes, a pledge its disk no longer holds or a full disk when it starts, not every round, again after 12 hours while it lasts, at once for another kind, and at once again once it was fixed and comes back. Sabotaged (no reminder; a fixed trouble never forgotten): red. |
| `the_places_say_one_moment_and_why_a_machine_gives_no_position` | The Where the machines are list says "One moment" while it loads and its choice stays disabled until the state is known, and a machine without a position says which of waiting, off, silent or never heard applies, not one "gives no position" for all four. |
| **`red_team_an_email_address_is_bound_only_by_who_proves_who_they_are`** | `/api/email` binds or removes nothing until the window that asks who is there was answered. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_a_phone_recovers_an_account_with_the_code_mailed_to_it_on_its_own_network`** | A real coordinator that mails: from a phone's page the passphrase alone opens nothing, the code comes at its button, and with it the account is there. The form names another network, which is followed neither for the code nor for the account. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| **`red_team_a_recovery_copy_is_kept_and_taken_back_only_by_who_has_the_passphrase`** | Against a real coordinator, from Settings while the store is held: the account opens by name and passphrase only once the copy is kept, no longer once it is removed, and a mistyped passphrase changes neither. Sabotaged (`scripts/sabotage/recovery-copy-40.json`): red. |
| **`red_team_the_page_says_the_same_of_a_code_whoever_it_is_asked_for`** | A code asked for an account with no address and for no account at all get one answer, and no mail goes; no name or no coordinator is refused, and one that cannot be reached is not said to have mailed. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| **`red_team_a_mailed_code_goes_with_the_network_s_copy_and_is_forgotten_once_used`** | The page's own script, run: the button names the account typed and asks nothing without one; the code goes with a recovery from the network's copy and never with one from the words, and a setup that stopped forgets it. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| **`red_team_the_page_opens_at_the_folder_it_was_asked_for`** | An address with the key and a folder opens that folder, and a move says where each file was ticked. Sabotaged (`scripts/sabotage/private-5-page.json`): red. |
| **`red_team_a_photo_deleted_in_the_gallery_leaves_its_shared_album_and_says_so`** | The page's own script, run: deleting a photo sends the album's copy too and the question says others lose it; an album to look at offers no change; an offer is answered in one click. Sabotaged (`scripts/sabotage/albums-36.json`): red. |

## `features` — what a shell has, as data (1)

`crates/itsanas-cli/src/setup/web/features.rs`. `Features` is the table the page and
the routes are driven by; `docs/PARITY.md` is read against it by
`scripts/check-parity.py`.

| Test | What it proves |
| --- | --- |
| `a_phone_has_what_only_a_phone_has_and_a_computer_the_rest` | A phone has the keep question, the fingerprint, the mobile-data choice and the folders it sends and lacks the folder, the disks, the key, the second account, pause and the advanced fields; a computer is the reverse. |

## `jobs` — disk work handed to the running daemon (5)

`crates/itsanas-cli/src/jobs.rs`. The daemon holds the store's lock, so a move,
an export or a restore is asked through `<home>/job` and answered in
`<home>/job-result`.

| Test | What it proves |
| --- | --- |
| `a_job_asked_is_taken_once_and_its_result_read_back` | A job written is taken by the daemon once (the file is gone after), and its result is read back by the asker; every kind, the file commands included, reads back as itself. |
| **`red_team_a_long_list_of_files_is_never_cut`** | 2,000 names arrive whole; a request past the cap is refused, asked or read. Sabotaged (no length check): red. |
| **`red_team_an_interrupted_command_leaves_no_clear_file_in_the_home`** | What an interrupted `get` or `put NAME -` left readable goes at the next start, never while a job waits for it. Sabotaged (left there): red. |
| **`red_team_a_path_cannot_smuggle_lines_into_the_job`** | A path must be absolute and one line: a newline in it would add a second line to the job file and a second instruction; it is refused. Sabotaged (check dropped): red. |
| `a_job_left_running_by_a_dead_daemon_does_not_block_the_next` | A job marked running by a daemon that died is marked failed when the next daemon starts, so it does not block the following job. |

## `drives` — what a target drive is formatted as, and which drives are keys (6)

`crates/itsanas-cli/src/drives.rs`. Asked of the system (Get-Volume on Windows, diskutil on macOS, `stat -f` elsewhere); unknown means no warning. `candidates()` lists the USB keys and external disks for Settings' "Copy this account to a USB key"; each system's answer is parsed by a pure function, tested here on samples of its real output, so CI on Linux tests the Windows and macOS rules.

| Test | What it proves |
| --- | --- |
| `the_formats_are_read_from_what_each_system_prints` | The three systems' outputs (PowerShell, diskutil, stat) are parsed to NTFS, FAT32, exFAT or other, and text that names none is unknown. |
| `only_formats_that_limit_the_person_are_warned_about` | NTFS (a Mac cannot write) and FAT32 (no file over 4 GiB) warn; exFAT, other and unknown say nothing. |
| `windows_lists_its_removable_keys_and_usb_disks_never_the_system_drive` | From the `Get-Volume` lines (with each disk's bus): Removable volumes and Fixed ones on USB (marked external) are listed with label, size, free and format; the system drive (whatever its letter), a second internal disk, a DVD drive and a garbled line are not; a `\|` in a label stays in it; an unnamed key is named by its letter. |
| `linux_lists_what_the_desktop_mounted_for_the_person_and_under_mnt` | From a real-looking `/proc/mounts`: what is mounted under `/media/<user>/`, `/run/media/<user>/` and `/mnt/` is listed once, with `\040` read as a space; another person's key, a read-only DVD, snaps, tmpfs and `/mnt` itself are not (only local disk file systems are listed); with no user known only `/mnt`, and a user name holding a `/` is none. |
| `macos_lists_its_volumes_never_the_system_a_disk_image_or_a_snapshot` | From a real-looking `mount`: the writable volumes under `/Volumes/` (a space in the name kept) are listed with their format; the system volume (`/`), the Data and VM volumes, a read-only disk image and the `nobrowse` Time Machine snapshots are not. |
| **`red_team_a_network_share_under_mnt_is_never_listed_as_a_key`** | `nas:/x /mnt/nas nfs4` lists nothing, nor do `nfs`, `cifs`, `smb3`, `fuse.sshfs`, `fuse.rclone`, `9p`, `davfs` or `ceph` under `/mnt`: the account's master would land on somebody else's machine. `ext4`, `vfat`, `exfat`, `ntfs3`, `fuseblk`, `btrfs` and `xfs` are listed. Sabotaged (the allow-list off): red. |

## `carried` — what a portable copy's window says (4)

`crates/itsanas-cli/src/carried.rs`. Through a running daemon:
`red_team_a_portable_copy_says_when_it_is_done_and_when_it_was_unplugged`
(steering).

| Test | What it proves |
| --- | --- |
| **`red_team_up_to_date_is_said_only_when_everything_is_here_and_sent`** | `UP TO DATE` is what somebody unplugs the drive on. It is said only after a round in which a machine of the account exchanged everything, none fell short, no folder pass failed and nothing changed here meanwhile; once, and again after news, without reading the account again in between. A log that was left out holds it back one round, not for ever: it may be a new machine's, or one removed long ago. Sabotaged (each condition dropped): red, each. |
| **`red_team_the_last_words_say_when_a_change_did_not_go_out`** | Before `stopped.`, the window says whether the drive has everything and whether what was done on it went out: a change stays "on this drive only" until a round saw it on another machine. Sabotaged (cleared by any round): red. |
| **`red_team_a_machine_that_refused_a_change_did_not_take_everything`** | A session counts as whole only when every file told of came, and every change made here was accepted: a refused deletion has no content whose copies would tell. Sabotaged (received files only): red. |
| **`red_team_a_backlog_goes_on_soon_and_only_while_the_machine_takes_some`** | The daemon runs a round soon after one that left files to send, and not after one whose machine took none or that sent everything. Sabotaged both ways (`backlog.json`): red. |
| `the_drive_is_told_to_go_only_when_its_files_are_elsewhere_too` | The line counts the files found on the drive against the account's, and says the drive may be ejected only when everything is on another machine too; otherwise to leave the window open. |

## `web::tests::private` — the page of the private folders (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_private_folder_of_the_page_closes_with_what_it_showed`** | Made, filled, looked at and closed: the address a file was read at gives nothing any more, and what the page sent is sealed on the disk. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_the_page_never_says_that_there_is_a_hidden_folder`** | A hidden folder that is closed is in no answer, and asking for it by its number is refused as for one that does not exist. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_folder_moved_inside_a_private_folder_keeps_its_own`** | A folder ticked and moved keeps the folders in it, two files of one name in two of them included; a file ticked goes alone. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_nobody_but_the_page_asks_about_private_folders`** | Every address of the private folders asks for the page's key. |

## `portable` — a copy of the program for every system, keeping its home on the drive (8)

`crates/itsanas-cli/src/portable.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_portable_copy_starts_on_every_system_and_hosts_nobody`** | `itsanas portable DIR` writes `DIR/ITSaNAS/` with the five signed release programs in `bin/` (each checked against the signed manifest), the three launchers (`ITSaNAS.cmd`, `itsanas.command`, `itsanas.sh`) that pick the program by OS and architecture and pass `--home` next to themselves, `README.txt` and a client-only `home/portable`. A program that does not match the manifest is not written. |
| `without_the_release_the_copy_says_it_serves_this_system_only` | Offline or from a source build, the copy holds only this system's program and its README and the command output say it serves this system only. |
| `a_portable_copy_needs_a_full_path` | A relative destination is refused, so the copy does not land wherever the launcher happens to run. |
| `the_launcher_runs_the_account_on_the_key_or_opens_setup` | `itsanas.sh`, run for real through `sh` with a stand-in program that prints its arguments: with no arguments it runs `--home <key>/home setup` on an empty key and `daemon` once `home/keystore.bin` is there, so a double-click shows the account's sync in its window; `ITSaNAS.cmd` has the same branch. A program ending with 75 (an update was installed) is started again; any other failure is said and its code kept. Sabotaged (always setup): red. |
| `the_launchers_restart_on_the_programs_own_code` | `ITSaNAS.cmd` and `itsanas.sh` both start the program again on `lifecycle::RESTART_EXIT`, the code it ends with after the drive was updated; a constant moved alone turns it red. |
| `the_windows_launcher_keeps_its_window_on_an_error` (windows) | `ITSaNAS.cmd`, run for real with `where.exe` as the stand-in program: double-clicked, a failure is said and waits for a key before the window closes, with the program's exit code kept; given a command it never waits. |
| **`red_team_the_folder_shows_its_account_and_nothing_a_drive_adds`** | `ITSaNAS/` gets `itsanas.ico` and a `desktop.ini` naming it and the account (hidden and system, the folder marked read-only, or Explorer ignores it). An account name with a line break, read from a hostile drive, adds no line: an icon on a server would have Windows log in to it. The name is read from the drive's `config` only when that is a plain file of at most 1 MiB. Sabotaged (any name accepted; any size read): red. |
| **`red_team_a_portable_copy_never_writes_through_a_link_on_the_key`** | A link planted at each name the copy writes -- `ITSaNAS`, `README.txt`, `itsanas.sh`, `ITSaNAS.cmd`, `itsanas.ico`, `desktop.ini`, `home`, `home/portable`, `bin`, a `bin/*.part` -- pointing at a victim's file or folder: `make_with` is refused each time, the victim's file is unchanged and not made executable, and nothing lands in the victim's folder. Sabotaged (`no_link` off): red. |

## `portable::refresh` — bringing the drives' copies to this version (10)

`crates/itsanas-cli/src/portable/refresh.rs`: the button in Settings, `itsanas
portable --update`, and `itsanas update` on the drive itself. The programs come
from `release_binaries`, whose checks against the signed manifest are in
`update::tests`; here they are stand-ins. Asking the question in a real window,
and a drive on a real port, are the owner's hand test.

| Test | What it proves |
| --- | --- |
| `every_copy_on_the_drives_is_brought_to_this_version_and_keeps_its_home` | Three copies on one drive (at its root, in a folder per account and from before versions were written, in a folder the person renamed) are all found, the programs are fetched once, and programs, launchers and version are the new ones with nothing left over; keys and files are byte for byte what they were. A second call fetches nothing; a drive with no copy says so. |
| **`red_team_an_update_that_fails_leaves_the_drive_as_it_was`** | With no network, or when one program cannot be written, the drive keeps every old program, its version and a clean `bin/`: none is swapped alone. Sabotaged (each swapped as it is written): red. |
| **`red_team_a_drive_newer_than_the_computer_is_never_taken_back`** | A copy from a later release is left as it is and nothing is fetched: an older program may not read the home the newer one wrote. Sabotaged (any other version is behind): red. |
| `a_copy_in_use_is_said_and_left` | A copy whose store is held is left alone and said to be in use; the other one on the drive is updated. On Windows and Linux, one whose program runs but holds no store yet (a window at the passphrase) is in use too. Sabotaged (the lock not looked at): red. |
| **`red_team_an_update_never_writes_through_a_link_on_the_drive`** (unix) | A link at `bin/VERSION`, at a program, at a launcher or at the README is refused and what it points at is unchanged; a copy that is itself behind a link is not one of the drive's. |
| **`red_team_a_drive_file_of_any_size_is_not_read`** | A launcher on the drive larger than it can be, or that is no plain file, is not opened: the copy is behind. Sabotaged (the size not looked at): red. |
| `an_update_that_stopped_half_way_is_offered_again` | The drive's window offers its own version when the other programs are older, and a newer release when its window found one; nothing otherwise. |
| **`red_team_a_drive_with_an_empty_or_missing_program_is_repaired`** | A copy whose VERSION is right and one of whose programs is empty or missing is behind, and the update writes it again. Sabotaged (`scripts/sabotage/audit-3-ship.json`: VERSION believed alone): red. |
| **`red_team_a_drives_program_run_from_the_temporary_folder_updates_the_drive`** | The Linux launcher of a drive that lets no program run starts a copy from the temporary folder: with the drive's home, that copy is the drive's, so `update` updates the drive. A computer's own program given the drive's home is refused and names `itsanas portable --update`. Sabotaged (`scripts/sabotage/audit-3-ship.json`: the drive known by where the program is alone): red. |
| `the_windows_launcher_is_replaced_under_itself_only_when_it_can_be` | The drive's own program replaces `ITSaNAS.cmd` only when the one on the drive was written for it; a computer always may, and the drive is the same one whatever path names it. Every line of the launcher that starts the program also leaves the file by a label. |
| `the_windows_launcher_survives_being_replaced_while_it_runs` (windows) | Run for real with a stand-in that replaces the launcher and ends with 75, for texts 0 to 40 lines longer: the new one starts the program again and ends with its code. |
| `a_program_on_a_drive_knows_its_copy_and_an_installed_one_has_none` | A program in `bin/` beside a portable home belongs to that copy, any other to none; Enter, `y`, `o` and their words accept the update, anything else does not. |

## `copy_to_key::tests` — this account on a USB key: its own passphrase, its own device, nothing written before the checks (26)

`crates/itsanas-cli/src/copy_to_key.rs` and `copy_to_key/` (tests in `copy_to_key/tests.rs`).
`itsanas copy-to-key DIR` against a real account whose store is held (as by a
running daemon), a temporary drive, a stand-in release that writes one program
and a stand-in coordinator. Each red-team test was sabotaged with
`scripts/sabotage.py`: every defence below turned its test red.

| Test | What it proves |
| --- | --- |
| `a_keys_passphrase_is_long_new_and_not_a_pattern` | The key's passphrase rule, a pure function: under 12 characters, the same few characters repeated (`aaaa...`, `abcabc...`), a run of keys or digits with digits wrapping round (`123456789012`, `987654321098`), or the username with fewer than 12 characters besides it are refused; a long new phrase passes, and a one-letter username eats nothing. |
| `the_key_must_hold_the_programs_and_the_files` | The room check, a pure function: the release's size plus the account's content against the drive's free bytes, refused with both figures when short; about 45 MiB counted for the programs when the release cannot say; a note, not a refusal, when the files' size is unknown; a drive whose free room cannot be read is refused, saying how much it needs (free space is readable on every system this ships for, so a silent drive is one failing under the copy). Sabotaged with `scripts/sabotage.py` (an unreadable drive let through): red. |
| `the_accounts_size_is_read_from_the_daemons_status` | The account's content is read from the "your content" line of `status.snapshot`, which the daemon writes while it holds the store, rounded up by a tenth of its unit because `format_size` floors. |
| `the_background_copy_reads_two_passphrases_and_nothing_else` | `--detach` hands the two passphrases to the background copy on its standard input, one a line; one line is refused, and the pair never prints. |
| `the_tray_opens_settings_at_the_keys_section` | `settings --section key` opens the page's address with `&section=key` inside its one fragment, after the page key; a section that is not a known name is refused by the parser, so nothing is added to the address that the page did not expect. |
| `a_copy_made_offline_is_complete_and_enrols_later` | The whole run with the coordinator down: the key holds the programs, a client-only home with this account, the coordinator and its pinned device, and `ITSaNAS/Fichiers` written `../Fichiers` so it follows the drive; it is not marked enrolled, its message says it enrols itself at its first start and how to start it on each system, and `copy-to-key.status` says done. |
| **`red_team_a_wrong_machine_passphrase_writes_nothing_on_the_key`** | A wrong passphrase for this machine is refused as one (`Unlock`), and the drive is left empty: no programs, no home. Sabotaged (a directory made on the key before the keystore is read): red. |
| **`red_team_an_account_on_the_key_is_never_overwritten`** | A key whose `ITSaNAS/home/keystore.bin` exists is refused, "already holds an account", its keystore byte for byte as it was and no programs written. Sabotaged (the check off): red. |
| **`red_team_the_key_opens_with_its_own_passphrase_only`** | The key's keystore opens with the key's passphrase and is `Unlock` with this machine's: one guessed passphrase does not open both. Sabotaged (sealed under the machine's): red. |
| **`red_team_the_key_is_this_account_on_a_device_of_its_own`** | Opened, the key is the same user id and username as this machine and another device id: forgetting a lost key withdraws its enrolment, not this machine's. Sabotaged (the machine's keystore copied and re-sealed instead of a restore): red. |
| **`red_team_no_file_on_the_key_holds_the_24_words`** | Every file on the drive, and the status file the page reads, is scanned for the 24 words, any three of them in a row with four separators, the master secret's bytes in clear, and both passphrases: none is there. Sabotaged (the words written beside the home): red. |
| **`red_team_a_weak_key_passphrase_is_refused_before_anything_is_written`** | A short passphrase, a run of digits and the username with digits are each refused with "Nothing was written", and the drive stays empty; this machine's own passphrase is accepted, and the key opens with it (Nicolas, 2026-12-02: one long passphrase for every machine beats several simpler ones). Sabotaged (the rule skipped): red. |
| **`red_team_a_key_inside_the_accounts_home_or_folder_is_refused`** | A target inside this account's home, its synced folder, its vault, or the synced folder itself is refused as "inside", and no `ITSaNAS/` is made there; a relative path is refused; the drive is accepted. Sabotaged (the containment check off): red. |
| `the_page_reads_back_each_step_the_copy_wrote` | `copy-to-key.status` as each step writes it reads back whole for the Settings page (quotes, line breaks, a backslash, a control character), a failed end with its error; a file that is not the copy's own reads as nothing, and a new run forgets the last one's. |
| `each_refusal_of_a_target_says_its_kind` | Each refusal keeps its kind for the page to say in the person's language: `path` (relative, a line break), `inside` (this account's home), `account` (a key that holds one, also through `assess`), and none for a free drive. |
| **`red_team_an_unregistered_key_enrols_itself_at_its_first_start`** | `enrol_at_start`, which the daemon runs beside its first round: a key with a coordinator and no `registered` marker enrols once; refused, it is not marked and says it tries again at the next start; enrolled, it is marked; marked, it never asks again. Sabotaged twice (the marker not read; not written): red both. |
| `a_key_enrols_at_once_when_the_coordinator_answers` | When the coordinator answers, the copy enrols the key there and then and says so. |
| **`red_team_a_readme_on_the_key_that_links_out_is_refused`** | A hostile key whose `ITSaNAS/README.txt` is a link to the person's `~/.bashrc`: the copy is refused, naming the link, and the file is byte for byte as it was, not made executable, and nothing is written beside it. %s (`no_link` off): red. |
| **`red_team_an_itsanas_folder_on_the_key_that_links_out_is_refused`** | `ITSaNAS` itself a link to the person's home folder: refused, and nothing is written in that folder. Sabotaged (`no_link` off): red. |
| **`red_team_a_dangling_keystore_link_on_the_key_is_refused`** | `home/keystore.bin` a link to nowhere: the key "already holds an account" (`Node::exists` reads the link, not its target) and nothing is created where it points. Sabotaged (`exists` following the link again): red. |
| **`red_team_a_target_that_leads_back_into_the_account_is_refused`** | `<tmp>/other/../laptop/k` is refused as going up a folder, and so is a `..` that would land on the key itself; a link to a folder inside the synced folder is refused as "inside" because the check compares canonical paths. Sabotaged twice (the `..` rule off; the target compared unresolved): red both. |
| **`red_team_two_copies_to_one_key_at_once_leave_one_account`** | Two `copy()` on threads released by a barrier, each with its own key passphrase: exactly one succeeds, the other says another copy is under way (or, if it came after, that the key holds an account), the key opens with the winner's passphrase, and the lock is gone. Sabotaged (the lock not taken): red. |
| **`red_team_a_full_account_refuses_the_key_before_a_byte_is_written`** | The key is a device of its own: on an account already holding `MAX_DEVICES_PER_ACCOUNT` live devices it was written whole (programs, sealed account) and then refused at enrolment. It is refused before a byte is written, saying to withdraw a device first, and the drive stays empty; with room, the copy says how many places are left after it (HANDOVER §8 0e step 7). Sabotaged (`>` for `>=`): red. |
| **`red_team_a_copy_under_way_on_the_key_stops_a_second`** | A `.copy-lock` on the key stops a copy before it writes anything (no home, no programs), with "another copy to this key is under way", and the other copy's lock is left. Sabotaged (the lock not taken): red. |
| **`red_team_a_copy_that_fails_after_sealing_leaves_no_keystore_and_a_retry_works`** | The synced folder cannot be made (a file in its place), after the keystore is written: the copy fails saying what it removed, the key's home holds no keystore and no config (nor the store and vault of a device that will never run), the lock is gone, and once the file is moved a retry succeeds and opens with the key's passphrase. Sabotaged (nothing removed): red. |
| `a_keys_passphrase_may_be_the_machines_but_not_a_common_base` | This machine's passphrase, in any case or inside a longer one, is accepted for the key: whoever cracks the key is the account whatever its passphrase, and one long passphrase kept for every machine beats several simpler ones (Nicolas, 2026-12-02). `password`, `motdepasse`, `azerty`, `qwerty`, `itsanas` or `123456` with only digits or symbols around them are still refused, and a phrase that merely contains `password` is not. Sabotaged (the bases off): red. |

## `lifecycle` — asking a running daemon to stop or restart (2)

`crates/itsanas-cli/src/lifecycle.rs`: the `<home>/lifecycle` file (`stop` or `restart`) the daemon reads between rounds; `update` and `signout` write it.

| Test | What it proves |
| --- | --- |
| `a_request_is_taken_once_and_nonsense_is_dropped` | Reading a request removes the file, so it acts once; anything but `stop` or `restart` is dropped and asks for nothing. |
| `a_node_that_is_not_running_is_said_so_rather_than_restarted` | With no live lock, the answer is "not running", never "restarted". |

## `upnp` — the router's port, opened by itself, its address followed (5)

`crates/itsanas-cli/src/upnp.rs`: SSDP search, the router's description, the
SOAP mapping and its public address. No router in CI: the parsing and the
requests are tested on the bytes a router sends.

| Test | What it proves |
| --- | --- |
| `the_router_s_answers_are_read_as_routers_write_them` | A search answer's `LOCATION` and a description's `WANIPConnection` control URL are found. |
| **`red_team_a_router_naming_itself_by_name_is_not_followed`** | A `LOCATION` with a host name, or https, is refused: only a literal LAN address is dialled. Sabotaged (https accepted): red. |
| **`red_team_a_private_public_address_is_never_announced`** | Private, carrier-grade NAT and unspecified addresses are not taken for a public one, so a box behind a box never makes a node announce an address nobody outside can dial. Sabotaged (CGNAT removed): red. |
| `a_new_public_address_after_a_renewal_is_announced_and_nothing_else_is` | A UPnP renewal that finds the router at a new public address announces it, as NAT-PMP already did: a box that restarts comes back elsewhere, and peers dialled the old address until the daemon restarted. An unchanged address, a port no longer mapped or no public address keep the one announced. |
| `the_mapping_request_says_what_a_router_expects` | The SOAP request has the control path, the `SOAPAction` and a Content-Length that matches its body. |


## `measuring` — what a large account costs (1)

| Test | What it proves |
|---|---|
| `measure_a_large_account_of_two_devices` | Nothing: a measurement, `#[ignore]`d. It prints the seconds a replay, a listing and a page of photos take on an account of two devices (ROADMAP, M11). |

## `natpmp` — the router's port, for routers without UPnP (3)

`src/natpmp.rs`, tried after UPnP fails (HANDOVER §8 0u).

| Test | What it proves |
| --- | --- |
| **`red_team_only_a_granting_answer_opens_a_port_or_names_an_address`** | Only a NAT-PMP answer of the right opcode, result 0, for this port and with a lifetime counts; a refusal, a truncated answer, a UDP mapping's answer, another port's or a deletion never makes the node announce an address nobody can dial; the router's external port is the one announced. Sabotaged (result code ignored): red. |
| **`red_team_an_answer_from_another_machine_on_the_lan_is_ignored`** | An answer from any address but the gateway's port 5351 is not read, so another machine on the LAN cannot choose the address this node announces. Sabotaged (source not checked): red. |
| `the_gateway_is_read_from_the_routing_table_or_guessed_on_the_lan` | The default route of `/proc/net/route` (little-endian hex), else the `.1` and `.254` of the local `/24`; a mapping is renewed at half the lease the router granted, never sooner than a minute. |
## `safety` — whether the account's files are elsewhere yet, as the icon reads it (9)

MVP.md test L: the snapshot's first line carries `copies HAVE of WANT [since T]`, and `status --brief` says `exposed` from it.

| Test | What it proves |
| --- | --- |
| `the_count_reads_back_as_written_and_a_header_without_one_has_none` | `copies 0 of 2`, `copies 1 of 2 since T` and `copies 3 of 2` read back as written after the version; a header from 0.1.12 (no count) and a malformed count read as none. |
| `the_alert_words_read_back_and_a_quiet_node_writes_none` | `failing N` and `lowdisk FREE` read back from a header; a node with nothing to say writes neither, and `failing 0` is no alert. |
| `a_silence_is_said_in_hours_then_days` | 7 h and 47 h in hours, five days in days. |
| **`red_team_a_phone_that_hosts_is_not_said_silent`** | A phone that hosts runs the daemon's loop, which stamps its contacts on the snapshot: `phone_silence` takes the later of that and the phone's own file, so a phone on its charger is not said silent for days while every round reaches the account, and one that stops hosting ages from its last hosted contact. Sabotaged (the phone's file alone): red. |
| **`red_team_a_phone_remembers_its_last_contact_and_says_a_day_of_silence`** | `note_phone_contact` and `phone_silence`: nothing tried says nothing, an hour says nothing, a day of failed rounds says a day, a contact clears it, and a later failed round keeps that contact. |
| **`red_team_a_node_never_safe_is_exposed_from_its_first_round`** | A node whose files are on its disk only is exposed from its **first** round, and still on its second: no grace for a node that was never safe, which is the person who installs it, drops files in and leaves. Nothing stored is no question. Sabotaged (a grace from a missing previous header; a new `since` every round): red. |
| **`red_team_a_save_on_a_safe_account_is_unsaid_for_the_grace_and_said_after`** | Safe, then a save: `since` is set and the shortfall is unsaid for `GRACE_INTERVALS` (2) rounds, keeps its age across rounds, is said after, and clears when the copies are back. Sabotaged (a new `since` each round): red. |
| **`red_team_a_node_that_never_reached_anybody_turns_isolated`** | The review of #345: a node with nothing stored (no `copies`, never `exposed`) that no round ever reached anybody from -- a Mac with an empty folder behind a firewall, or a header from before `reached` -- read green for good. `reached_words` writes `reached never since T` on the first snapshot with no contact, keeps T at the next, and `isolated_for` ages it: `isolated` at six hours; a contact then replaces it with `reached T`. Sabotaged (the wait restarted at every snapshot; `isolated_for` reading only `reached T`): red, both. |
| **`red_team_a_contact_dated_in_the_future_is_not_kept`** | The review of #345: the larger value wins at every write, so a `reached` stamped with a clock a day ahead (a resumed VM, a dead RTC) stayed for good and the machine read healthy cut off that whole day. A contact later than now, carried or this process's own, and a wait dated later, are dropped; a real past contact is kept. Sabotaged (no filter): red. The same for the date a shortfall of copies began at: a file on this machine alone was drawn green until that day. |

## `file_tree` — an account's flat paths, read one folder at a time (9)

| Test | What it proves |
|---|---|
| **`red_team_the_root_shows_folders_and_not_every_file_of_the_account`** | The top of the account lists each folder once and only the files directly in it. |
| **`red_team_a_folder_counts_everything_below_it`** | The line under a folder counts its files at any depth, their size, and those this device does not hold. |
| **`red_team_a_folder_with_a_longer_sibling_does_not_take_its_files`** | `Phone2/d.jpg` is not in `Phone`, and a deeper file is not listed one level too high. |
| **`red_team_a_folder_that_lost_its_last_file_leaves_the_nearest_one_still_there`** | A folder whose last file went answers as the nearest one still there, so the screen is never stranded. |
| `a_folder_that_never_existed_reads_as_the_root` | A path no file goes through reads as the top of the account. |
| `an_empty_account_has_an_empty_root` | No file, no folder, whatever was asked. |
| `a_deep_folder_names_its_whole_path` | A folder two levels down carries the path that opens it. |
| `a_size_no_real_account_has_does_not_panic` | Sizes that overflow a sum saturate. |
| `a_folder_made_here_is_there_before_any_file_is_in_it` | A folder made on this machine is listed and opens, empty; one that has files counts them once. Sabotaged (`scripts/sabotage/outside.json`): red. |

## `phone_folder` — which files of a phone's chosen folder enter the account (10)

| Test | What it proves |
|---|---|
| **`red_team_a_folder_file_is_copied_once_and_again_when_it_changes`** | A new file is asked for, a recorded one is not, a changed size or date is, and the newest line of the record wins. |
| **`red_team_a_folder_name_cannot_climb_or_slip_in_hidden`** | A name with `..`, an empty part, a backslash, a tab or a newline stays out, and so do dotted names such as a photo still being taken. |
| **`red_team_a_file_the_account_renamed_goes_back_under_its_own_name`** | A file the account holds under another name is put back on the phone under the one it had there. Sabotaged (the account's name put back): red. |
| **`red_team_two_phones_never_write_under_one_folder_name`** | A second phone's `Camera` is named `Camera (2)` in the account, whatever the case and past the names this phone uses, and so is one the account holds under another name. Sabotaged (the name taken whatever is there): red. |
| **`red_team_the_same_folder_sent_again_keeps_its_name`** | The application set up again on one phone: its folder's files are told by name and size, and it goes on under its name, with photos edited, deleted and added since. Sabotaged (every name in use refused): red. |
| **`red_team_only_what_the_account_has_as_it_is_now_is_let_go_of`** | Of the files listed, only the one recorded with the size and date it has now is noted as freed here; one changed since and one never sent are not. Sabotaged: red. |
| **`red_team_a_photo_is_here_only_while_the_library_has_it_as_sent`** | The screen's count of files here: a photo let go of by the store counts while the last walk saw it at the size the account has; one changed elsewhere, one gone from the phone and one never on it do not. Sabotaged (every file sent counted): red. |
| **`red_team_a_file_the_phone_s_folders_hold_is_not_said_absent`** | A file the store let go of and the phone's folders hold, and one edited elsewhere since: the folder's count, the list of the account and the search agree with the count at the top of the screen, one absent and not two, and each row says where the phone has the file. Sabotaged (`phone-lists.json`): red. |
| `a_torn_line_in_the_record_is_not_a_file_seen` | A record cut mid-line reads as not seen, so the file is copied again and nothing is lost. |
| **`red_team_the_last_photos_are_asked_for_first_and_the_films_last`** | A first run takes days: the phone copies the newest photos first, then the older ones, then the films. Sabotaged (the folder's own order): red. |

## `phone_media` — which folders of a phone's library are offered (3)

`crates/itsanas-cli/src/phone_media.rs`. Plan: `scripts/sabotage/first-backup.json`.

| Test | What it proves |
|---|---|
| `the_camera_is_offered_first_and_what_was_received_last` | Folders counted with what is inside them, the largest first, a messaging application's and the screenshots after the owner's own whatever their size, the top of a volume not at all. Sabotaged (a folder counted apart from those in it): red. |
| `more_photos_than_the_account_can_take_is_said_before_they_are_added` | Settings compares the owner's own folders, not what was received, with the room the account had when its writes were last bounded, and says nothing when they fit or nobody knows. Sabotaged both ways (`backlog.json`): red. |
| `an_answer_that_is_not_one_offers_nothing` | What the application says and is not a list of folders is nothing to offer, not a page that does not open. |

## `left_to_send` — what no other machine holds yet (3)

`crates/itsanas-cli/src/left_to_send.rs`. Plan: `scripts/sabotage/backlog.json`.

| Test | What it proves |
|---|---|
| `what_is_left_is_said_with_a_time_only_from_a_recent_pace` | The bytes no other machine holds, and the time they take at the pace of the last sending; no time from a pace two hours old, from the future or of zero. Sabotaged (`backlog.json`): red. |
| **`red_team_not_safe_is_said_when_it_lasts_and_never_hidden_on_a_new_account`** | A file added to an account that had its copies reads as on its way for ten minutes, then as not safe; on an account that never had them, or whose clock went back, not safe is said at once. Sabotaged (`phone-lists.json`, three ways): red. |
| **`red_team_a_computer_reads_its_pace_from_what_the_last_snapshot_had_left`** | The snapshot's first line carries what is on no other machine and the wait; the next one takes its pace from how much less is left. More left than before is no pace, a machine's name that holds the word `left` is not read, and nothing left writes nothing. Sabotaged (`menu-37.json`): red. |

## `photos` — the Photos screen's list, and a file read or found from a phone (`phone/`) (3)

| Test | What it proves |
| --- | --- |
| `the_photos_are_the_accounts_the_trash_and_the_documents_left_out` | One row a photo or film, in the fields Kotlin reads by place, the trash and the documents left out, with the months. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `a_photo_is_read_from_here_alone_and_as_it_is_now` | A part of a photo comes from this phone, of the version it has now, and a file that is not here is refused rather than fetched. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `a_search_says_how_many_it_found_past_what_it_lists` | At most 200 files are listed and all of them are counted; a file written since is found once the account is listed again, or a search begins anew. Sabotaged (`scripts/sabotage/photos.json`): red. |

## `thumbs` — the small pictures kept of the photos (`phone/`) (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_thumbnail_is_sealed_and_its_name_says_nothing`** | Nothing of the picture is on the disk in clear, and its name is another in another account: nobody can tell from the directory which photos are held. Sabotaged (`scripts/sabotage/photos.json`): red. |
| **`red_team_a_thumbnail_cut_or_put_under_another_name_is_not_shown`** | A thumbnail cut short, or put under another photo's name, is not shown, and is removed so that it is made again. Sabotaged (`scripts/sabotage/photos.json`): red. |
| **`red_team_a_name_that_is_a_path_is_refused`** | A name that is a path, too long a picture or none is refused, and nothing is written. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `the_thumbnails_stay_within_their_room_the_first_made_going` | Past their room the ones made first go, and the last made stays. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `a_thumbnail_does_not_bring_an_erased_home_back` | A thumbnail finished after the account was removed does not make its directory again. |

## `albums` — albums as a phone makes and shows them (`phone/`) (3)

| Test | What it proves |
|---|---|
| `an_album_follows_its_photos_when_they_move_or_come_back_from_the_trash` | A photo moved to another folder stays in its album, one in the trash leaves it and is in it again once restored, a text never goes in, and an album deleted takes no photo with it. Sabotaged (a photo known by its path): red. |
| **`red_team_albums_made_apart_are_one_and_a_deleted_one_stays_deleted`** | Two devices of one account make the same album apart: one album, with the photos of both. Deleted on one while the other adds to it, it stays deleted on both, and made again it has only what it is then given. Sabotaged (`scripts/sabotage/albums.json`, each): red. |
| `an_album_renamed_keeps_its_photos_and_its_old_name_is_free` | Renamed, an album keeps its photos; its old name makes another album, and a name taken is refused whatever its capitals. Sabotaged: red. |

## `alike` — the photos that look alike (`phone/`) (7)

| Test | What it proves |
| --- | --- |
| **`red_team_only_what_is_like_the_photo_kept_is_offered_with_it`** | A photo is offered with the largest of its group only when it is like that one: a second shot of the same two minutes, or the same picture saved again; not the like of its like, nor the same place months later. Sabotaged (`scripts/sabotage/alike.json`): red. |
| **`red_team_the_film_of_a_live_photo_is_said_with_it`** | The film of a Live Photo is said with the photo among those that look alike: deleted from there on Android, the photo left its film in the account. Sabotaged (`scripts/sabotage/alike.json`): red. |
| **`red_team_black_pictures_and_those_nobody_could_draw_are_like_nothing`** | A black picture, one the phone could not draw and a film are in no group. Sabotaged (`scripts/sabotage/alike.json`): red. |
| **`red_team_pictures_of_a_screen_or_a_browser_are_never_said_to_be_alike`** | Two screenshots, or two downloads, that differ by a few bits of their look (two tickets, two pages of a bank) are in no group. Sabotaged: red. |
| `a_group_the_person_keeps_comes_back_only_with_one_more_photo` | A group kept whole is not shown again, until a photo joins it. Sabotaged (`scripts/sabotage/alike.json`): red. |
| **`red_team_the_looks_are_sealed_and_go_with_their_photos`** | Neither a look nor its photo's name is on the disk in clear, and the look of a photo deleted goes with it. Sabotaged (`scripts/sabotage/alike.json`): red. |
| `a_photo_is_looked_at_once_and_only_where_it_can_be_drawn` | The application is asked once for each photo, never for one with no picture here, and what it sends is checked. Sabotaged (`scripts/sabotage/alike.json`): red. |

## `offload` — photos leave the phone once two other machines prove them (`phone/`) (10)

| Test | What it proves |
| --- | --- |
| **`red_team_a_photo_leaves_the_phone_only_when_two_machines_prove_all_of_it_now`** | One machine, or a second that lost one chunk of the photo since it said it held it, is not enough: the photo stays. Sabotaged (`scripts/sabotage/offload.json`): red. |
| `a_photo_always_here_never_leaves_the_phone` | A photo of what a person asked to have here always is not offered to be freed, not proved for it, and not noted as freed. Sabotaged (`scripts/sabotage/always.json`): red. |
| **`red_team_one_machine_at_two_addresses_proves_a_photo_once`** | A machine reached twice counts as one. Sabotaged (`scripts/sabotage/offload.json`): red. |
| **`red_team_a_photo_edited_since_a_run_that_was_cut_stays_on_the_phone`** | A photo read by a run that was cut, then edited, is proved by nobody at the next run, and no machine is said to have been silent. Sabotaged (`scripts/sabotage/offload.json`: both readings kept; nobody asked said as nobody answering): red. |
| **`red_team_two_originals_that_differ_never_leave_on_the_proof_of_one`** | Two photos of the phone said to be one file of the account, and that differ: neither leaves the phone, whichever is the one the account has. Sabotaged (`scripts/sabotage/offload.json`): red. |
| **`red_team_a_photo_no_sealed_log_names_stays_on_the_phone`** | Two machines prove a photo whose log entry still waits: it stays on the phone, and may leave once the entry is sealed. Sabotaged (ask for proofs alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_file_no_sealed_log_names_is_only_here_when_logging_out`** | Another machine has every piece of a file whose log entry still waits: logging out counts it as only here until the entry is sealed. Sabotaged (count the pieces alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_an_original_edited_or_deleted_from_the_account_stays_on_the_phone`** | An original that is not the account's file as it is now, that the account has in its trash or never had is not proved, whatever its bytes. Sabotaged (`scripts/sabotage/offload.json`): red. |
| **`red_team_a_photo_freed_is_neither_on_this_phone_nor_among_what_left_it`** | A photo freed is not listed as lost from the phone nor as still there, and its small picture outlives the others; put back and gone again, it is listed as lost. Sabotaged (`scripts/sabotage/offload.json`): red. |
| `the_photos_offered_are_old_enough_and_already_let_go_of_by_the_store` | What is offered is old enough, no messaging application's, and already held elsewhere; the others are counted as waiting. Sabotaged (`scripts/sabotage/offload.json`): red. |

## `phone` — a sibling learnt through a third, a withdrawal learnt the same way, a chain served short, a delete for good reaching the computer, even one that pledges nothing (7)

| Test | What it proves |
|---|---|
| **`red_team_a_host_of_another_account_learns_a_withdrawal_from_a_sibling`** | The laptop introduces itself to a host of another account after withdrawing the old phone; the old phone then presents its live claim there and is refused. The host learnt it from the coordinator alone before. Sabotaged (nothing passed on; the host taking no withdrawal but the caller's own): red both. |
| **`red_team_a_withdrawal_reaches_a_machine_that_reads_no_coordinator`** | HANDOVER §9: the laptop withdraws the old phone, the old phone still presents its live claim to the laptop, and the VM, with no coordinator, learns the withdrawal from the laptop at its next round: revoked in its roster, its chain no longer applied. Sabotaged (the withdrawal not kept on the laptop; the live claim replacing it there): red both. |
| **`red_team_what_a_machine_wrote_before_it_was_withdrawn_reaches_every_other`** | A machine sends two files and a delete, and is withdrawn: the delete is applied by the machine that withdrew it, a computer set up afterwards has the file left and not the deleted one, and one that had only listed the file opens it. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_what_a_machine_writes_after_it_was_withdrawn_reaches_no_other`** | Withdrawn, a machine that writes on is refused by its siblings; its longer log, put in a vault all the same, is applied and listed up to where it was withdrawn, and a delete signed after hides nothing. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_forged_end_takes_the_place_of_no_true_one`** | A withdrawn machine that kept the account's key signs 32 false ends of its own log: those the log held here refutes are dropped, the true one stays, and a machine set up later has every file it wrote before. Sabotaged (`scripts/sabotage/withdrawals.json`): red. |
| **`red_team_the_farthest_end_any_machine_had_read_is_where_a_log_stops`** | The machine that withdraws had read one file and another machine two: both have the two once they meet, and so does one set up later. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_machine_withdrawn_by_an_earlier_version_has_its_files_back`** | A withdrawal that says nothing of where the log ends, with entries pushed after it: at its next opening the machine that had applied the log says how far, a computer set up later has the files, and nothing written after comes. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_what_a_lost_machine_had_said_it_wrote_is_still_waited_for`** | A lost machine had said its log was two segments long and sent the second to a machine that was off: once that one is met, the second is read, and the third, written after, is not. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_phone_logged_out_with_no_network_keeps_where_its_log_ended`** | The note a logout leaves for the next login says where the log ended, so what was sent to a host and read by nobody still comes. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_log_that_stops_short_of_its_end_is_still_applied`** | A phone logged out with no network after a last write nobody received: the note names an end no host has. What the host does have is applied, on the next machine and on one set up later. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_what_a_stolen_machine_sends_to_one_that_has_not_heard_stays_there`** | After the withdrawal, the stolen machine sends a delete to a machine that has not heard. That one adds what it had read by the date of the withdrawal and nothing it was sent since, so the machine that withdrew and one set up later keep the file. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_withdrawal_made_without_the_vaults_disk_outlives_it`** | A machine withdrawn while the vault's disk was unplugged: once the disk is back its withdrawal is handed out in place of its old live claim, and what it had written before is applied by a machine set up later. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_replacing_the_passphrase_keeps_where_withdrawn_logs_ended`** | A machine withdrawn by an earlier version, then the passphrase replaced from the 24 words: the store set aside says how far that log had been applied before it is deleted, and the files open on a machine set up later. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| `a_vault_says_how_much_of_a_log_had_come_by_a_date` | The vault tells how much of one device's log had come by a date, apart from the other devices' logs, and keeps no date of an owner it forgot. |
| **`red_team_a_host_of_another_account_hands_a_withdrawal_to_the_next_machine`** | A host of another account that kept the live claim of a machine keeps its withdrawal in its place, with where the log ends, and a machine set up later learns both from it. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_a_host_serving_the_start_of_a_chain_is_caught`** | HANDOVER §9, tail truncation: the laptop writes twice, the Pi met it after the first only, the VM syncs through the Pi alone; the laptop's signed presence says two segments, so the VM's listing is incomplete and names the laptop. Sabotaged (the listing ignoring the heads; heads not kept from the coordinator's read; a presence saying 0): red each. |
| **`red_team_a_machine_learns_a_sibling_it_never_met_through_a_third`** | HANDOVER §8 3f end to end over sockets: three machines of one account, the laptop meeting only the Pi and the VM only the Pi. The VM's armed roster waits on the laptop's chain until the Pi hands it the laptop's claim (`Request::Claims`), then applies the file. Asserted on the VM's index, not its listing, which reads chains from the vault whatever the roster says. Sabotaged (the Pi answers no claims): red. |
| `a_file_deleted_for_good_on_a_phone_leaves_the_computer` | IOS.md step 3 over sockets: a file of the computer, deleted on the phone, put back, deleted again and deleted for good from the phone's trash, is gone from the computer's listing once the computer applies what was pushed to it (`drain_vault`, as its daemon does at every beat). Written when the iPhone run found the file still there, to tell the core from the harness. Sabotaged (the phone's delete for good does nothing): red. |
| **`red_team_a_computer_that_pledges_nothing_still_takes_its_phones_delete`** | The same over sockets with the computer at pledge 0, as a new one is: the phone's delete for good reaches it, and a device of another account offering the phone's segment is refused (by the claim book). Sabotaged (the pledge asked of the account's own segments): red. |

## `round` — what a phone's round says it changed (1)

`crates/itsanas-cli/src/phone/round.rs`.

| Test | What it proves |
|---|---|
| **`red_team_a_round_names_the_files_it_brought_changed_and_removed`** | A phone's round names up to five files that arrived, changed or left and counts the rest, so a file arriving or edited on a computer is seen on the phone. Sabotaged (paths compared, not versions): red. |

## `rounds` — one round per machine, a parked machine through its relay, the machines on this network, where the machines are (8)

| Test | What it proves |
|---|---|
| **`red_team_a_phone_hears_its_accounts_machine_on_the_local_network`** | ROADMAP M12: a phone asks on its network (a beacon from its own port) and a daemon of its account answers it at once, so it hears the machine in a second rather than through a 30 s beacon interval; a phone of another account hears nothing. Sabotaged (the daemon answering nobody): red. |
| **`red_team_a_machine_listed_at_two_addresses_gets_one_round`** | A machine listed at two addresses that both answer gets one round from a phone, not one at each: the phone pushed and pulled twice for one machine. Sabotaged (every address dialled): red. A round given no time (`run_round_within`, what a phone’s background job has) dials nobody and says `cut` (`scripts/sabotage/phone-background.json`). |
| **`red_team_a_phone_beside_one_computer_gets_its_second_copy_from_a_host`** | A phone whose account has one computer goes on to the hosts the coordinator names, and stops at the copies the account is for: the first host takes the photo and proves it at once, the second is not asked, none is begun once the round's time is spent, and a host is not counted as a machine of the account. Sabotaged (`scripts/sabotage/phone-hosts.json`): red. |
| **`red_team_a_host_that_is_off_waits_and_leaves_its_turn`** | A named host that does not answer waits before its next dial, so the first few, off, no longer take the time of every round. Sabotaged (`scripts/sabotage/phone-hosts.json`): red. |
| **`red_team_a_backlog_reaches_both_machines_in_one_round`** | Two machines owed a film both hold all of it after one `send_the_rest`, and with no time left neither is dialled. Sabotaged (`backlog.json`): red. |
| `a_rate_is_what_one_machine_was_sent_and_only_from_a_real_sending` | The pace divides what was sent by the machines that took it, and a round that sent next to nothing gives none. Sabotaged (`backlog.json`): red. |
| **`red_team_a_phone_dials_a_parked_machine_through_its_relay`** | A machine of the account the coordinator lists at `relay:<relay>@<address>` is among a phone's targets, pinned, in the form the relayed dial takes; the phone's own list dropped it, so away from home a phone reached no parked machine. Sabotaged (`relay:` dropped): red. |
| **`red_team_a_round_tells_the_accounts_machine_where_the_phone_is`** | One round of a phone with a computer of its account, on the connection opened for it: the computer knows where the phone is. A peer that speaks protocol 13 is not asked, and its round goes on. Sabotaged (the exchange dropped; the version not looked at): red. |

## `duplicates` — `itsanas duplicates`: the account's exact duplicates and its bursts (8)

`src/duplicates.rs`. Read from the account's log; the copies removed go to the account's trash.
Plan: `scripts/sabotage/sort-and-send-once.json`.

| Test | What it proves |
|---|---|
| `a_file_put_twice_under_two_names_is_listed_once_with_what_it_frees` | Two files of one content written under two paths are one group in the JSON (`freed` is one copy) and in the text; a file held once is not listed. |
| **`red_team_one_click_removes_the_copies_of_photos_and_keeps_one_of_each`** | Of a photo under three names two go to the trash, the one kept does not, a licence two projects hold stays in both, and what went is listed no more. Sabotaged (every file taken for a photo): red. |
| **`red_team_a_burst_removed_keeps_its_largest_shot_and_nothing_else`** | Three shots of one folder a second apart are listed as a burst, the largest to keep; listing removes nothing, a stale list removes nothing, and the burst's button puts the two others in the account's trash. Sabotaged (`batch-2.json`): red. |
| **`red_team_everything_at_once_leaves_one_file_of_every_content_worth_keeping`** | One request takes the copies then the shots of the bursts, read again without the copies: one file of each content stays, the largest shot of the burst, and a stale list removes nothing. Sabotaged (the bursts read before the copies left): red. |
| **`red_team_a_row_clicked_later_takes_the_copies_it_showed_and_no_other`** | Rows clicked one after another are each taken as they were seen, though the first changed the list; a copy that joined a group meanwhile makes that row refused. Sabotaged (whatever the group is now): red. |
| **`red_team_a_machine_that_deletes_for_itself_lets_its_copies_go_here_only`** | On a machine whose rule is "this machine only", the copies leave it alone, nothing goes to the account's trash, and they are not listed again. Sabotaged (the account's trash whatever the rule): red. |
| **`red_team_a_file_in_the_trash_is_never_the_one_kept`** | The oldest file of a pair is in the trash already: its copy is no copy any more and stays. Sabotaged (the trash's files listed too): red. |
| **`red_team_nothing_leaves_that_the_list_did_not_show`** | A file added after the list was shown: the removal is refused and nothing goes; with the list as it is now, it goes. Sabotaged (any stamp taken): red. |
| **`red_team_the_file_kept_holds_its_content_before_its_copy_goes`** | A phone that holds a photo under the copy's name alone keeps it under the name that stays before the copy goes to the trash. Sabotaged (the check skipped): red. |
| **`red_team_gc_keeps_what_a_file_of_the_account_not_held_here_needs`** | A machine holds a photo under its copy's name alone and the copy is deleted: `gc` keeps the content the listed file still needs, and collects what nothing needs. Sabotaged (everything collected): red. |
| **`red_team_duplicates_take_nothing_out_of_a_shared_folder`** | A photo in one's own folders and in one shared with another account is no duplicate: removing the duplicates leaves both. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `holdings` — `itsanas holdings`: who holds what, for whom, against what it promised (4)

`src/holdings.rs`. Read from what this node keeps, never from the network.

| Test | What it proves |
|---|---|
| **`red_team_another_account_is_named_by_its_short_id_only`** | An account this machine hosts is named by its short id in the text and the JSON, never its full id: the output is pasted into messages. Sabotaged (the full id): red. |
| **`red_team_each_holder_is_listed_with_its_share_and_its_pledge`** | This machine comes first; each other machine holding the account's chunks is listed with its count, whether it counts, whether it is of this account, and the pledge the coordinator last listed for it. Sabotaged (the listed pledge dropped; every holder called the account's own): red. |
| `hosting_off_is_said` | A machine that hosts nobody says "hosting is off" and what it still holds, rather than a figure held of 0 pledged. |
| **`red_team_the_pledge_used_counts_other_accounts_only`** | The figure "held of pledged" is what the vault holds for other accounts: 1000 bytes of this account's own relayed chunks are not pledge used, and the text and the JSON say for how many other accounts (`accountsHosted`). Sabotage: `held` back to the whole vault (`scripts/sabotage/usage.json`). |
| **`red_team_a_holder_shows_how_much_of_the_time_it_was_on`** | A machine that keeps copies and missed one hour in ten over 20 days is shown on some 90 % of them, one watched for an hour shows no figure, and a machine of the account goes by its name; Settings then counts how many meet the level asked. Sabotaged (`scripts/sabotage/holdings.json`: always on): red. |

## `rooms` — `itsanas room`: a phone alone, kept in the room it is given (6)

`src/rooms.rs`, over a real coordinator and a host that serves as the daemon does. Plan `scripts/sabotage/rooms.json`.

| Test | What it proves |
|---|---|
| `both_sides_count_the_same_month_and_can_read_it_afterwards` | Room at a price, three hours: the account owes no more than the host counted and nearly two hours of it (the first is not owed), and once the month has ended both read it with the other's name. |
| **`red_team_a_phone_alone_keeps_its_files_in_the_room_it_is_given`** | A phone that is its account's only machine and offers nothing: the host refuses it until its account gives room, then holds the photo, the room counts in what the account may keep, and a new phone made from the words gets the photo back from there. Sabotaged (givers left out of a phone's round; the room never asked): red. |
| **`red_team_leaving_a_giver_does_not_strand_the_files_it_alone_keeps`** | A giver left is not dialled by a round any more, and is still among the machines asked for a file no machine of the account has; it is not among those whose proof lets a photo leave the phone. Sabotaged (forgotten when left): red. |
| **`red_team_a_giver_just_added_is_looked_for_at_once`** | Added on a machine whose daemon has its hourly list already, the giver is dialled in the next round. Sabotaged (the list kept): red. |
| **`red_team_a_giver_cannot_send_a_machine_to_a_private_network`** | Of the addresses another account publishes, straight or behind a relay, only public ones and those of a network this machine is on are dialled, never its own. Sabotaged (every address): red. |
| **`red_team_room_given_no_more_takes_nothing_new_and_deletes_nothing`** | Once ended, the next file is refused, what was held stays, and nothing more is counted for the account. |

## `inviting` — `itsanas invite --room` and an invitation taken (5)

`src/inviting.rs`, over a real coordinator. Plan `scripts/sabotage/invite-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_an_invitation_accepted_ends_with_copies_at_the_inviters`** | From the link to the copies: accepted (pressed twice, and on a second machine of the account), the next round shows it to a machine of the inviter, the one after keeps the files there, the list says who, and ending it ends the room. Sabotaged (`scripts/sabotage/invite-36.json`: nothing shown at the rounds): red. |
| `an_older_machine_of_the_inviter_leaves_the_invitation_waiting` | A machine of the inviter at the protocol before is not asked: the invitation waits, and the list says that machine is older. |
| **`red_team_an_invitation_that_does_not_fit_changes_nothing_and_calls_nobody`** | One's own, one that is over, one whose name is another account's or nobody's, one cut, and one of another network, whose machine is not even called: said, and nothing is changed. Before any network is chosen, one nobody here knows is called only after a yes. Sabotaged (`scripts/sabotage/invite-36.json`: another network called before it is compared): red. |
| **`red_team_an_invitation_nobody_could_honour_is_not_made`** | No invitation of no room, for no time or over a year, or by an account whose machines offer nothing; at most 32 wait. Sabotaged (`scripts/sabotage/invite-36.json`: nine times as many): red. |
| **`red_team_an_invitation_is_taken_back_by_its_code_and_never_by_its_place`** | The code a list shows ends that invitation, another made since or not; a place in the list ends none. Sabotaged (`scripts/sabotage/invite-36.json`): red. |

## `qr` — a link as a QR code (2)

`src/qr.rs`. Drawn with the crate `qrcodegen`, read back by a decoder of the test's own, written from the standard.

| Test | What it proves |
|---|---|
| `a_drawn_code_reads_back_as_its_link` | The image's squares, the marks left out, the mask taken off and the error correction checked, spell the link, for every length an invitation takes; a text too long gives no code. |
| `the_terminal_draws_the_same_squares` | The code printed in a terminal has the squares of the image. |

## `market/tests` — work not released, over a real coordinator that keeps a ledger (8)

Its other tests are listed here when it is.

| Test | What it proves |
| --- | --- |
| **`red_team_a_phone_sends_nothing_outside_the_countries_of_the_account`** | A phone's own round, with no daemon, sends not a byte to a host in a country the account does not allow, and sends once it does. Sabotaged (`scripts/sabotage/market.json`: a phone's round not held to the countries): red. |
| **`red_team_reading_files_back_sends_nothing_outside_the_countries`** | A copy a host lost is put back when files are read back, and not when the account has since left that host's country. Sabotaged (`scripts/sabotage/market.json`: a lost copy sent back whatever the account chose): red. |
| **`red_team_what_is_asked_again_for_want_of_an_answer_is_done_once`** | The same wish on the same account is the same entry of the ledger, done once; after another entry it is another. Sabotaged (`scripts/sabotage/market.json`: entries numbered by the clock): red. |

## `countries` — `itsanas country` and the page (1)

| Test | What it proves |
| --- | --- |
| `the_countries_of_the_copies_are_chosen_in_every_way_offered` | My country alone, anywhere, a list, never two in one, how sure: each is kept and read back, and a word that is none of them changes nothing. |

## `sharing` — `itsanas share`: a phone and a NAS of two accounts (5)

`src/sharing.rs`, over a real coordinator and a host that serves as the daemon does. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_phone_and_a_nas_of_two_accounts_keep_one_folder`** | Given, accepted, and what each writes the other has, the phone's included, on the connection it opened; stopped, nothing moves and both keep their files. Sabotaged (the listener gets no turn): red. |
| **`red_team_a_lost_phone_withdrawn_reads_no_shared_folder`** | A phone withdrawn by its own account reads nothing more of what the other shares. |
| **`red_team_a_share_with_an_older_machine_waits_and_says_so`** | A machine that does not know the requests is not asked them, and the share says what it waits for. Sabotaged (asked whatever the version): red. |
| `a_share_is_made_changed_and_refused_by_what_a_person_types` | The commands of `itsanas share`, and what each refuses. |
| **`red_team_a_name_answered_with_another_account_is_given_nothing`** | With the code of the account after the name, a coordinator that answers with another account gives it nothing; a name that was another account's here asks for the code. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| **`red_team_up_to_date_is_said_only_by_the_side_that_received`** | Who gives a folder is told it was accepted, not that all of it was received; files on none of the machines met are counted. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |

## `sharing::albums` — an album, or files, shared with another account (`sharing/albums/tests.rs`)

Two accounts on real nodes, met by hand. Plan: `scripts/sabotage/albums-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_shared_album_is_one_album_on_both_sides_and_takes_no_photo_of_anyones_own`** | Alice's album is an album of the same name at Bob's; what he adds is in hers, what he takes out leaves the album and not her own folder; each photo is in the timeline once and its content stored once. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_an_album_shared_no_more_or_deleted_leaves_everybody_their_photos`** | A share stopped by either side, and an album deleted while shared, leave every photo with both accounts. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_an_album_to_look_at_is_changed_by_its_owner_and_never_cleared_out`** | An album given to look at takes no photo from, and loses none to, who received it; nothing of a shared folder is among the duplicates. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_two_machines_that_share_an_album_at_once_share_it_once`** | Two machines of one account share one album at once: one share, one folder; a photo a machine without shared albums put in it is in the folder after a round. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_a_photo_deleted_or_edited_beside_its_album_is_lost_to_nobody`** | The first place of a photo deleted, or edited, leaves the album its photo; one edited in the album by the other account is edited for both. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_files_sent_keep_their_content_whatever_they_are_called`** | Files of one name from two folders, and names a system cannot hold, all arrive with their own content. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_a_photo_deleted_in_the_gallery_takes_nothing_from_anybody`** | What goes with a photo deleted in the gallery is its place in an album made here: not the copy sent to somebody, nor the same photo in a folder shared as it is. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_a_photo_that_is_only_in_a_shared_album_is_kept_when_taken_out`** | A photo the other account added, taken out of the album, is kept in `Photos`; one the account has elsewhere is not named twice. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_an_offer_heard_by_one_machine_shows_on_the_phone_once_and_costs_little`** | An offer one machine heard is in the phone's answer once and answered from there; an account that offers and withdraws without end writes sixteen a day at most. Sabotaged (`scripts/sabotage/albums-36.json`): red. |
| **`red_team_an_offer_told_by_a_machine_that_is_lost_does_not_stay_for_ever`** | An offer told by a machine silent for twenty days is shown, by one silent for forty is not, and is again when it comes back; one told by a withdrawn machine is not shown, its word leaves the account after a month, and an offer this machine heard too is said again and stays. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| `an_album_of_any_name_and_any_photos_has_a_folder` | A name no system can hold, two photos of one name and a Live Photo each have a place in the folder. |
| `an_album_is_shared_from_a_machine_that_holds_none_of_its_photos` | A machine with a limit, holding none of the photos, shares the album; the terminal, the page and the phone's call do one thing. |

## `rewind` — `itsanas rewind`, and *Go back to a date* on the page (2)

| Test | What it proves |
| --- | --- |
| **`red_team_a_machine_that_rewrites_the_account_is_said_and_undone`** | Thirty files rewritten by another machine are said once, with its name and since when; going back on them is the answer, a later rush is said again, and files it brought in are not one. Sabotaged (`scripts/sabotage/by-machine-39.json`): red. |
| **`red_team_an_edit_that_sets_the_first_version_aside_is_no_move`** | A file written over as if never heard of leaves its first version under another name: it counts as edited, and a folder renamed does not. Sabotaged (`scripts/sabotage/by-machine-39.json`): red. |
| **`red_team_one_rush_hides_no_other_and_a_shared_folder_makes_none`** | Two machines that rewrite thirty files are each said, one answered leaves the other, and thirty files changed in a folder shared with another account are nobody's rush. Sabotaged (`scripts/sabotage/by-machine-39.json`): red. |
| **`red_team_going_back_leaves_what_is_shared_and_what_is_new`** | The whole account goes back but for the folders shared with another, which go back named, and the files added since, which go when asked; a time before everything is refused. Sabotaged (`scripts/sabotage/rewind.json`): red. |
| `a_moment_is_how_long_ago_or_a_date` | `2h`, `2026-05-01` and `2026-05-01 14:30` are read; a date that is none, one to come and a word are refused. |

## `activity` — `itsanas activity`, and *What changed* on the page (1)

| Test | What it proves |
| --- | --- |
| `what_a_machine_did_in_a_folder_in_a_day_is_one_line` | Seven files added to a folder are one line with their number and five names; a move says from where; a folder named leaves out the others, those whose name only starts the same among them. |

## `photos` — what the photo gallery of the page asks (`desk/`) (5)

| Test | What it proves |
| --- | --- |
| `a_film_is_read_part_by_part_and_comes_out_whole` | A film longer than a part is read in parts that make it again, byte for byte. |
| **`red_team_only_a_jpeg_is_kept_as_a_small_picture_and_only_under_its_name`** | The page may store what it drew under a thumbnail's name; a page of HTML and a name that leads elsewhere are refused. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_no_file_but_a_photo_or_a_film_is_read_by_the_gallery`** | A text of the account is neither opened nor read by the gallery's questions. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `a_photo_already_being_fetched_is_not_fetched_twice` | Asked again while it comes, a photo is said to be coming, and comes once. |
| `looking_at_photos_changes_nothing_a_round_looks_at` | Only an album or a delete has the daemon look at everything again. |

## `phone::roll` — the photo library of an iPhone, into the account and out of the phone (`phone/`) (10)

| Test | What it proves |
| --- | --- |
| `the_last_photos_are_asked_for_first_the_films_last_and_nothing_twice` | What the application is asked to copy next: the newest photos, then the films, and nothing that was sent and has not changed. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| `a_photo_and_its_moving_part_go_to_their_month_with_the_day_they_were_taken` | Both files of a Live Photo go to `Phone/<phone>/<year>/<month>/`, dated the day it was taken. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_two_photos_of_one_name_are_both_kept_and_an_edit_is_a_version`** | Two photos called `IMG_0001` are both kept; an edit is a new version of its own photo. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_an_edit_on_the_phone_leaves_a_file_of_another_folder_alone`** | A photo the account had already is not written twice, and its edit on the phone does not write over that file. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_duplicate_and_the_photo_edited_since_are_two_files`** | An edited photo is duplicated, then edited again, and both are sent in one batch: whichever comes first, each is recorded at a file that holds it, so neither is erased on the proof of the other. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_photo_deleted_from_the_account_does_not_come_back_for_a_heart`** | A photo whose date alone changed does not come back from the trash, nor after it was emptied. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_photo_whose_copy_cannot_be_read_is_asked_for_again_and_no_other_is`** | A photo is recorded once every file of it is in the store, and one refused does not keep the next out. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_record_cut_short_costs_one_photo_sent_again_and_no_copy`** | iOS ends the application in the middle of a line: that photo is asked for again and found to be there. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_name_of_the_library_never_leaves_the_phone_s_own_folder`** | A name with slashes, tabs or line ends stays one name of the month's folder. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_only_a_photo_sent_as_it_is_and_held_elsewhere_is_offered_to_leave_the_phone`** | Over sockets, with two other machines: a photo edited since, recent, or held here alone is not offered. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |
| **`red_team_a_second_iphone_has_a_folder_of_its_own`** | Two iPhones of one account that each have an `IMG_0009` do not share a folder. Sabotaged (`scripts/sabotage/iphone-library.json`): red. |

## `import` — a folder, or a Google Photos archive, into the account (16)

| Test | What it proves |
| --- | --- |
| `an_archive_of_google_photos_keeps_its_dates_albums_and_favourites` | A photo of a year folder and of an album comes once, on the day it was taken, in its album and favourite; what Google had in its trash does not come; asked again, nothing is written. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `a_folder_keeps_its_shape_and_a_photo_comes_once` | Two files alike that are no photos stay where they were, a photo there twice comes once, hidden and system files do not come. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_an_import_reads_no_key_and_follows_no_link`** | The home of a node of this machine, what holds it and the synced folder are refused; a home found inside a folder is left out; a link is not followed; nothing is written under the account's own names. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_photo_in_the_trash_comes_back_when_it_is_imported`** | A photo whose only copy in the account is in the trash is put back by the import, not said to be there already. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_one_bad_file_does_not_stop_the_others`** | A file that cannot be read, a name no machine holds and an album refused are said one by one, and the files after them come in. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `an_import_goes_on_past_a_lost_answer` | What an import did is said again to who asks again, a wait too long is asked again, and a file already in the account asks for no room. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `the_archives_of_google_are_read_where_they_are` | The parts of one export are read together without being unpacked; what lies beside them, and another export when one part was chosen, stay out; a `.zip` that is not Google's is a file like another. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_name_in_an_archive_leads_nowhere`** | A name in an archive that leads out of it, a link and a hidden file are left out. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_damaged_part_of_an_export_is_said`** | A part of a Google export that does not open refuses the import and is named; another broken archive of the folder does not. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_only_the_small_files_of_google_stay_out`** | A `.json` that is not Google's comes in, and a project beside the albums keeps its shape. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_an_import_does_not_replace_what_came_meanwhile`** | A file another machine sent to the same name during the import stays, and the one imported takes another name. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_look_that_lasts_is_not_lost`** | A look longer than its asker waits is given when it is asked again, not begun again. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_an_export_in_parts_gives_the_same_dates_in_any_order`** | Three parts of an export, each deleted before the next, in five orders: every photo ends once, on its day, with its content and among the favourites. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_a_missing_part_is_said_and_a_whole_import_after_it_mends_the_dates`** | The look names the parts whose number is passed over and counts the photos without a date; an import of the whole after it gives them theirs, and writes nothing the time after. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_a_better_date_moves_no_photo_of_somebody_s_own`** | A photo a phone sent keeps its place and its date, and one already dated takes no later one. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_two_exports_beside_each_other_do_not_exchange_their_dates`** | Two exports in one folder with a photo of the same name each: each keeps the date its own export says. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_a_photo_in_an_album_asks_for_its_room_once`** | A photo in its year and in an album is counted once, in the look and in the room asked for; two photos are two. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_a_folder_that_cannot_be_read_is_named`** | A folder of an old card that does not open is named at the look and at the end (Linux and macOS). Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_an_import_counts_the_copy_of_the_synchronised_folder`** | Where the synchronised folder keeps a copy too, the room asked for is twice the files. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `a_photo_finds_the_file_that_speaks_of_it` | The names Google gives, of 2019 to today: with a number, cut short, edited, and the film of a photo that moves. |
| `a_year_is_no_album` | `Photos from 2019` in three languages is a year; an album of another name is one. |

## `media` and the gallery — a photo given to the page (`setup/web/`) (9)

| Test | What it proves |
| --- | --- |
| `a_player_gets_the_part_it_asks_for_and_never_more_than_one` | Each way of asking for a part of a file, past its end included; never more than a part at once. |
| **`red_team_no_file_of_the_account_is_sent_as_a_page_or_a_script`** | A file is sent as a picture, a film or bytes whatever its name; an SVG and a page are bytes. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_file_s_name_cannot_write_a_header_of_its_own`** | A name with a line end or a quote is written in a header as `%0D` and `%22`. |
| `the_first_address_given_goes_when_there_are_too_many` | Two thousand addresses are kept, and the first given goes. |
| **`red_team_a_photo_s_address_is_given_to_the_page_alone`** | No address without the page's key; another host, another site and another origin are refused the address itself; a path is no address. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| **`red_team_a_photo_is_never_cached_nor_taken_for_a_page`** | Whole, in part, past the end and saved, a photo carries the page's security headers and its own type. Sabotaged (`scripts/sabotage/photos-page.json`): red. |
| `the_gallery_lists_loves_sorts_and_deletes_with_the_daemon_beside` | Listed, drawn, a small picture kept and read back, a favourite, an album, the trash. |
| `a_gallery_with_no_daemon_says_so_and_asks_for_no_passphrase` | With nothing running, the gallery says so; it does not open the account by itself. |
| `a_shell_with_a_gallery_of_its_own_is_offered_no_other` | An Android phone is not served this gallery at all. |
| **`red_team_a_group_whose_kept_photo_was_deleted_does_not_send_the_last_one`** | Of two photos alike, the kept one deleted from the viewer takes the group off the page, and the other stays; of three, another is kept; a group with nothing kept cannot be sent away. The page's own functions run under Node over a stub of the browser; without Node, only the script's text is held. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_an_answer_setup_stopped_on_can_be_corrected`** | *Try again* opens the page of the question setup stopped on, and Back works from *Ready*. Run under Node as the ones above. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_the_files_kept_follow_the_offer_that_earns_them`** | The files kept on a phone go down with the offer that earns them and back up with it, the other machines' offers counted; what the person typed is never raised, and no limit stays none. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| **`red_team_an_invitation_counts_in_setup_only_after_a_yes`** | "I was invited": before the yes and after a no, nothing of the message is used; after it, the name is asked of the network it names, the account is a new one, and no address or code of the page is sent. One whose inviter is not known cannot be said yes to. Sabotaged (`scripts/sabotage/invite-36.json`: it counts as soon as it is read): red. |
| **`red_team_a_link_opened_over_settings_takes_nothing_before_a_yes`** | A link opened while Settings is behind another app is read once and shown; the room is taken only by the button, and it is then offered no more. Sabotaged (`scripts/sabotage/invite-36.json`: accepted as it comes): red. |
| `an_invitation_made_is_a_message_ready_to_send` | The message says who, how much and where to install it, the link last; the list draws who joined, who else tried, and the button that ends it. |
| **`red_team_a_link_opened_on_a_phone_joins_its_own_network_and_is_offered_once`** | The link a phone's app was opened with is given to the setup page, writes nothing while it is looked at, is refused when of another network, and is offered no more once the home holds it. Sabotaged (`scripts/sabotage/invite-36.json`: any network followed; offered again): red. |
| `a_message_to_send_reaches_the_sheet_of_a_phone_alone` | The message reaches the system's own sheet on a phone, and is refused on a computer. |

## `proof::tests` — `itsanas prove`: files read back from the other machines, once a week (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_proof_reads_the_others_and_never_this_machine`** | With its own pieces deleted, a machine finds every file drawn whole from another one, opened and equal to what was stored; the next proof is due a week later. Sabotaged (`scripts/sabotage/proof.json`): red. |
| **`red_team_a_copy_that_is_not_given_back_is_said_and_no_longer_counted`** | A machine recorded as holding a file it does not give is found out: the file is said, its copy there no longer counts, so it is made again, and the file it does give is left alone. No name of a file is written on the disk. Sabotaged (`scripts/sabotage/proof.json`): red. |
| **`red_team_a_file_no_sealed_log_names_is_not_proved_to_come_back`** | A host gives every piece of a file whose log entry still waits: the proof counts the file as on no other machine yet. Sabotaged (count the pieces alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_machine_that_is_off_loses_nothing_in_a_proof`** | A machine that does not answer proves nothing: no file is said lost, no copy stops counting, and the last proof stays the one shown. Sabotaged (`scripts/sabotage/proof.json`): red. |
| **`red_team_a_spoiled_copy_never_counts_again_on_the_word_of_its_machine`** | A piece the other machine holds spoiled is no copy, and does not become one again because that machine goes on saying it holds it; one it lost is sent again at once. Sabotaged (nothing noted as given up) |

## `agreement::tests` — `itsanas compare`: each machine of the account asked once a day whether it shows the same files (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_file_two_machines_show_otherwise_is_named_once_confirmed`** | Two machines that show the same are not asked again within the day; a file one shows otherwise is looked at again an hour later and only then said, by name, with which machine is wrong. Sabotaged (`scripts/sabotage/compared.json`): red. |
| **`red_team_files_that_wait_for_an_answer_are_what_status_says`** | While files of the folder wait for a person, `status` opens with that and the commands that answer, and does not call the machine wrong for the copies it settles afterwards. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_only_a_machine_of_the_account_is_told_what_it_holds`** | A machine revoked, or whose logs end elsewhere, learns nothing of what the account holds, and one revoked is not asked. Sabotaged (`scripts/sabotage/compared.json`): red. |
| **`red_team_a_machine_that_is_ahead_is_not_taken_for_one_that_lost_files`** | Something written on one machine alone, sealed or not, is no difference: nothing is noted, and it is looked at again at the next session. |
| **`red_team_a_count_that_stopped_early_says_at_least`** | When more groups differ than are read, the count is said to be "at least", in the terminal and to the page; with one file it is one. Sabotaged (`scripts/sabotage/core-36.json`): red. |

## `shared_folders` — two daemons of two accounts, a line that is cut (`daemon/`) (2)

`src/daemon/shared_folders.rs`, over real sockets. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_two_daemons_keep_one_folder_through_cuts`** | A film and a note cross a line cut every half megabyte, and an edit comes back. |
| **`red_team_a_laptop_lost_and_made_again_has_the_shared_folder_as_it_is`** | Bob's files are kept at Alice's, in the room she gives; a laptop made from his words ends with the folder as it is, no copy beside and nothing deleted at hers. |

## `usage` — `itsanas space --brief`: the two space lines of the trays, and the Settings field (2)

`src/usage.rs`. Read from the home's `usage.state`: no store, no passphrase.

| Test | What it proves |
|---|---|
| **`red_team_the_brief_lines_read_back_and_say_nothing_without_a_file`** | Nothing before a round; after one, exactly two lines, "Hosting ... for 0 other accounts, of ... offered" and "Your files: ...", read while the node holds the store. Sabotage: `brief_text` says nothing (`scripts/sabotage/usage.json`). |
| `a_machine_offering_nothing_says_so_not_zero_percent` | A machine that offers nothing says "Offering no space to others"; one account is "1 other account"; the account's share is a percentage; the JSON is `null` before a round. |

## `locating` — the `itsanas locate` command (3)

| Test | What it proves |
|---|---|
| `a_position_is_written_only_once_the_choice_is_made_and_is_shown_with_its_age` | Writing a point while the choice is off is refused; once chosen, the list shows it with its age. Sabotaged (the choice not looked at): red. |
| `a_position_dated_in_the_future_is_called_wrong` | A position dated more than the clock slack ahead is said to have a wrong date rather than shown as fresh. Sabotaged: red. |
| `a_machine_without_a_position_says_whether_it_waits_is_off_or_was_never_heard` | Each machine of the account is in one of four states: given (has a position), waiting, off (its row withholds a position, from `places_withheld`), or unheard. The CLI prints one phrase for each. Sabotaged (a withheld row not counted as off): red. |

## `machines` — the account's machines in one look (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_machine_not_met_since_the_update_is_not_called_old`** | A machine is marked when it said an older version, or was met more than an hour after this one began to say its own and said none; never before. Sabotaged (every silent machine marked): red. |
| `the_overview_names_each_machine_with_its_version_and_when_it_was_heard` | `itsanas status` and `/api/machines` name each machine, when it was heard from, its version, and mark all of them when a newer release is known; what each gives, keeps and has free, and the sum; an account with one machine gets no list. |
| `a_machine_silent_for_a_week_is_said_so` | A machine last heard from a week ago is said worth switching on; this one, and one never heard from, are not. |

## `news` — what a version brought, once (5)

| Test | What it proves |
| --- | --- |
| **`red_team_the_news_is_told_once_with_every_version_missed_and_none_to_come`** | A home from before the news, an update over several versions, restarts, the page read, the next update, a step back: every version missed is told, the one read never again, one not installed yet never. Sabotaged (never noted; versions to come told): red. |
| `many_versions_missed_stay_one_page` | Thirty-nine versions missed are told as the newest that fit twelve lines. |
| **`red_team_a_machine_just_set_up_is_told_no_news`** | A node made now has its version noted as seen. Sabotaged (made without the note): red. |
| `a_damaged_note_tells_the_news_again_and_nothing_worse` | A note that does not read shows the news once more. |
| `the_bundled_text_reads_in_the_three_languages` | The text shipped has three to six lines per version, as many in each language. |

## `locating/ask` — asking another machine where it is, now (1)

| Test | What it proves |
|---|---|
| **`red_team_a_machine_is_asked_by_its_id_and_only_one_of_the_account`** | `itsanas locate ask` takes the start of a machine's id; this machine and a stranger's id are refused and nothing is asked; the machine asked holds the ask, naming the asker, after one exchange. Sabotaged (what `place_ask` answers ignored): red. |

## `tending` — looking after another machine (0)

| Test | What it proves |
|---|---|
| `a_nas_offers_and_pauses_as_another_machine_asks_and_says_what_became_of_it` | Asked from a laptop's page, a NAS keeps the new offer in its configuration, refuses one past its disk or under what it keeps and says how much it can, pauses and resumes; the page shows each answer. |
| **`red_team_nothing_is_said_done_before_it_is_kept`** | A configuration that cannot be written gives no answer, and the wish is done once it can. |
| `a_nas_short_of_room_offers_less_when_asked` | Lowering the offer on a disk that filled up since is done. |
| `a_daemon_does_what_another_machine_wishes` | The daemon finds the wish beside its rounds and starts its run again on it. |
| **`red_team_a_pause_from_elsewhere_ends_and_does_not_shorten_the_persons`** | A pause asked from elsewhere ends within a day whatever it says, and leaves a longer one chosen on the machine. |
| **`red_team_only_a_machine_that_allows_it_is_asked`** | The switch of the page and `itsanas tend allow` write the choice; a machine that lets nobody is not asked. |

## `locating/route` — the way to the account's machines (4)

| Test | What it proves |
|---|---|
| `the_map_goes_through_the_last_days_positions_oldest_first` | The address is a Google Maps route through the positions of the last 24 hours, oldest first, encoded; one a second older, and one dated tomorrow, are not on it; with none there is no map. Sabotaged (any age): red. |
| `machines_at_one_place_are_one_point_and_one_point_is_no_route` | Three machines within 200 m are one point, and one point is a pin and no route; two a few metres apart on each side of the 180° line are one too. Sabotaged (every machine kept): red. |
| `more_places_than_a_map_takes_leave_the_oldest_out_and_say_so` | Fifteen places give the eleven newest, nine of them stops, and say that four are left out; a phone's route takes five. Sabotaged (no limit): red. |
| `the_way_there_is_any_application_on_android_and_one_address_elsewhere` | "Go there" is a `geo:` point with the machine's name on Android, Apple's maps on an iPhone and Google's directions on a computer, whatever the age of the position. Sabotaged (one address for all): red. |

## `always` — what is always here, and freeing it refused (2)

| Test | What it proves |
|---|---|
| `what_is_always_here_is_listed_and_not_let_go_of_by_hand` | A folder kept always is listed with its files and its size, and freeing a file of it is refused with the folder's name. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_folder_always_here_is_so_under_its_new_name` | A rename from this machine carries it. Sabotaged (`scripts/sabotage/always.json`): red. |

## `sizes` — what takes the space (2)

| Test | What it proves |
|---|---|
| `what_takes_the_space_is_counted_by_folder_and_by_kind` | The bytes and files of each folder of a level, of each kind and of the largest files, and how much of it is here. |
| `a_large_file_sent_away_from_the_list_waits_in_the_trash` | Delete on a large file of the list takes it to the account's trash, where it can be restored, and it leaves the list. |

## `recent` — the files that came last, on a phone (1)

`src/phone/recent.rs`.

| Test | What it proves |
|---|---|
| `the_recent_files_are_each_there_once_under_their_present_name` | The last files added, edited or renamed, newest first, each once under its name of now, with the machine that did it, and none that is in the trash. Sabotaged (`scripts/sabotage/always.json`): red. |

## `account_files` — several files moved, a folder deleted (6)

`src/phone/account_files.rs`.

| Test | What it proves |
|---|---|
| `files_move_together_into_a_folder_or_not_at_all` | Files of several folders go into one, new or not; a name taken there, the same name twice or a file the account does not have moves none of them. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_folder_deleted_takes_what_is_below_it_and_nothing_else` | Every file below the folder waits in the trash; `Trip-old/` and `Trip.txt` stay. Sabotaged (`scripts/sabotage/always.json`): red. |
| **`red_team_a_copy_takes_the_place_of_nothing`** | Files and folders copied, into the top, beside themselves, into themselves and two of one name at once: each lands on a free name with all that is below it, folders with no file too, the first ones unchanged; one asked that is not there, and nothing is copied. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| `what_is_new_in_a_folder_takes_a_name_nothing_there_has` | A new file or folder is `name (2)` beside a file, a folder, one made here or one in the trash, whatever the case, in that folder alone; a name that climbs is its last part. Sabotaged (`scripts/sabotage/outside.json`): red. |
| `a_folder_made_here_lives_and_goes_as_any_other` | A folder made on a phone is listed, renamed and deleted while empty; a folder deleted says which files went, for them to come back; a file's name is refused. Sabotaged (`scripts/sabotage/outside.json`): red. |
| `red_team_another_application_deletes_nothing_for_good` | Where a delete goes to no trash, by the mode or by zero days, another application's is refused, of a file or a folder; one file asked about alone is what its folder says of it, and none once in the trash. Sabotaged (`scripts/sabotage/outside.json`): red. |

## `reading` — a file another application reads on a phone (`phone/`) (1)

`src/phone/reading.rs`.

| Test | What it proves |
|---|---|
| `a_file_read_by_another_application_is_one_version_to_its_end` | Two files read at once, a part at a time, one of them written again meanwhile: each gives what it was when opened, and nothing once closed. Sabotaged (`scripts/sabotage/outside.json`): red. |

## `freeing` — files that need not stay on this machine (3)

| Test | What it proves |
|---|---|
| `a_file_freed_with_no_proved_copy_elsewhere_keeps_its_sealed_copy` | `itsanas free` and Settings' Free up take the file off the folder, and its sealed copy stays on this machine while no other machine has proved it holds one; the page lists it freed, and Keep here brings it back into the folder. |
| **`red_team_many_files_freed_leave_the_kept_ones_and_stop_at_none`** | A folder let go of at once: one always kept here stays and stops no other, two of one content both go, one nobody proved stays. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| `a_file_absent_here_goes_to_the_accounts_trash_from_here` | Settings' Delete everywhere, on a file this machine does not hold: it goes to the account's trash, where any machine can restore it, and leaves this machine's freed list; a path the account never had is refused. |

## `trash` — the trash from a machine's home: a computer's delete, and what left a phone's folder (4)

| Test | What it proves |
|---|---|
| **`red_team_a_delete_follows_this_machines_rules_and_the_default_keeps_it`** | Every delete on a machine goes through `itsanas_store::trash::delete`, which follows this machine's rules: by default into the account's trash with no tombstone; a file the account never had is not trashed; Direct with identity asked waits here, Local writes nothing, Direct with nothing asked writes the tombstone at once. Sabotaged (the default writes the tombstone): red. |
| **`red_team_an_empty_listing_does_not_make_every_file_look_gone`** | A folder that reads as empty, a lost permission or a card taken out, names no folder, so it never offers every file for deletion. Sabotage: drop the check on `folders` in `left_the_folder`. |
| `a_file_gone_from_the_folder_is_listed_and_another_folders_is_not` | A file gone from the chosen folder is listed; choosing another folder does not offer the previous one's files for deletion. |
| `a_file_kept_after_it_left_the_folder_is_not_asked_about_again` | A file the person kept after it left the folder is no longer listed, the others still are; a path with a line break is refused rather than keeping another file. |

## `deleting` — a delete for good, and emptying the trash (6)

| Test | What it proves |
| --- | --- |
| **`red_team_an_unreadable_protected_record_deletes_nothing`** | A protected-files record that cannot be read stops a delete for good before anything is removed: an error, and no tombstone for the file kept here. Sabotage: `trash_delete_many` reading the record with `deletion::protected`. |
| **`red_team_a_sealed_account_purges_no_line_another_program_wrote`** | With the passphrase sealed, a line written by hand in the trash record, bare or carrying another line's proof, deletes nothing and is shown as waiting for the person; what this program put there goes when due, and so does an older version's line where nothing is sealed. Sabotaged (`audit-cli.json`: the proof not asked; every line proved; none proved; shown as any other): red each. |
| **`red_team_a_long_list_is_handed_in_parts_an_older_daemon_reads`** | `trash delete` of 2,000 files goes to the daemon in jobs short enough for the version before, which cut a longer one and said it was done; every file is named once. Sabotaged (one job): red. |
| `purging_many_from_the_trash_writes_one_segment` | Emptying 40 files out of the trash seals one segment, empties the trash and leaves a tombstone for each file. |
| **`red_team_a_late_clock_does_not_empty_the_trash_of_the_others`** | A file put in the trash by a machine whose clock is two months late stays there for the days of the machine that reads it; what this machine put there leaves on its day. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| **`red_team_a_phone_behind_neither_puts_back_nor_deletes_the_older_file`** | A phone that has a file as it was and only the log of its newer version: put back from the trash there, it is the newer one that comes back; a delete asked of the older one takes nothing. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `daemon` — the interval, the guard's floor, a portable copy's pace and banner, a phone's files sent while it hosts (6)

| Test | What it proves |
| --- | --- |
| `the_default_interval_is_neither_a_busy_loop_nor_an_hour` | Too short and three machines polling each other is a constant load on a Pi; too long and the thing feels broken. |
| `a_portable_copy_syncs_every_minute_unless_told_otherwise` | A portable copy's base interval is 60 s, not 300 s; `--interval` and the policy's own schedule still win. Sabotaged (portable ignored): red. |
| **`red_team_a_metered_daemon_holds_a_choice_to_once_a_day`** | `itsanas daemon --metered` holds the slider's minute to once a day (`itsanas_policy::guard`); a free link holds it to nothing. Before, a chosen pace replaced the base and a metered daemon dialled every minute. Sabotaged (no floor on a metered link): red. |
| **`red_team_a_file_written_while_hosting_goes_out_in_a_round_soon`** | A file a phone's folders write into the store while its loop hosts (`phone_folder::sent_in`) makes a round due a settle later, under a two-hour hosting pace; with nothing written, nothing is due. Before, the worker's nine-minute window ended with the files on the phone alone. Sabotaged (the flag dropped in `steer`): red. |
| `a_portable_copy_says_so_in_its_banner` | The banner, on stdout, has a `portable  yes … hosts nobody` line for a portable copy and none otherwise. It used to be one stderr line before the banner, skipped when the vault's disk was away, and a hand test never saw it. Sabotaged: red. |

## `idle_reads` — what a round with nothing to do reads (2)

`crates/itsanas-cli/src/daemon/idle_reads.rs`. Plan: `scripts/sabotage/idle-reads.json`.

| Test | What it proves |
|---|---|
| **`red_team_an_idle_round_does_not_read_the_index_again_for_each_machine`** | A daemon's round, over real sockets, against eight hosts: two that hold everything, two that keep what was deleted since, two that are full, two that lend no more on promises. With them, what the listener is asked and five snapshots. With a cache far smaller than the index, the third round reads under 3 MB (under half of it measured 2026-12-23), counted in bytes and never in time; then a new file reaches the hosts with room in the round that follows it. Before, each host had the index walked again: 1.5 TB in twelve hours on a real machine. Sabotaged (each walk made again; the new file not counted): red each. |
| `measure_a_large_account` | `#[ignore]`d, for a person: the same round against 20 hosts with the shipped cache, in both placements, at `ITSANAS_READS_CHUNKS=40000`; `ITSANAS_READS_NAMED=1` names who reads. It asserts nothing; the release job runs it at 1 000. The table in DESIGN "What an idle daemon costs" is its output. |

## `pace` — how long the loop leaves alone what it found unchanged (3)

`crates/itsanas-cli/src/daemon/pace.rs`. Plan: `scripts/sabotage/idle-cost.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_large_account_with_nothing_to_do_leaves_the_machine_alone`** | Three idle daemons read their index of 175 MB every two seconds and held a machine of two cores at twenty times its load (2026-12-17). A day of two-second turns: what costs 0.3 s or 2 s to look at is looked at for one twentieth of the time at most, one hundredth when the folder has a watcher. Sabotaged (a look every turn; the watched folder at the pace of the other): red each. |
| `a_small_account_is_looked_at_every_turn_and_any_once_a_round_or_after_a_change` | A look of 20 ms is made at every turn, one of a minute once a round, and one that found something is followed at once. Sabotaged (no cap; a wait after work): red both. |
| **`red_team_a_change_from_outside_is_looked_at_next_turn_and_an_open_page_is_not`** | What the Settings page changes calls for a look at the next turn, once; what an open page reads every two seconds calls for none; the folder's watcher, and what another machine pushed into the vault, call for one. Sabotaged (no call; a call for every question; the watcher or the push not heard): red each. |

## `strain` — a machine that cannot keep up (10)

| Test | What it proves |
| --- | --- |
| **`red_team_a_machine_under_io_pressure_backs_off_then_returns`** | Under io pressure the wait between scheduled rounds doubles up to an hour and a scheduled round is deferred. A round brought forward by this machine's own change is not. Calm again, the base interval comes back. |
| **`red_team_a_machine_busy_computing_for_another_program_is_not_backed_off`** | The VM of 2026-12-17: load 8.6 on 2 cores from another program, io pressure 2%. Where the kernel gives the disk's pressure, it alone decides, so that machine never backs off nor restarts. Sabotaged (`fleet-logs.json`): red. |
| `a_load_twice_the_cores_or_a_slow_round_on_a_busy_machine_strains_too` | On a kernel without pressure files, a load above twice the cores counts as strain. So does a round longer than the interval while io pressure shows the machine busy, and the line names the reason. |
| **`red_team_a_slow_round_on_an_idle_machine_is_no_overload`** | Rounds that outlast the interval on an idle machine, or on one without kernel pressure files, never back off or stop the daemon. |
| **`red_team_a_machine_neither_strained_nor_calm_comes_down_step_by_step`** | Three rounds between the strained and calm marks bring the wait down one step, down to the base interval. A strained round in between restarts the count. |
| **`red_team_a_deep_re_hash_left_out_while_overloaded_does_not_run_in_step`** | A deep re-hash that falls due while overloaded does not run. It moves to the machine's own point after now, which differs between two device ids. After easing, each machine re-hashes only when its point comes. Paused, nothing moves. |
| `a_machine_that_stays_overloaded_stops_cleanly_and_restarts_backed_off` | After six rounds at the cap the machine gives up. The level kept in the home makes the restart begin at the longest wait with a fresh count, and a missing or unreadable file starts at full pace. |
| `the_kernel_s_files_are_read_as_they_are_written` | `/proc/pressure/io` some avg10, the first `/proc/loadavg` field and the `cpuN` lines of `/proc/stat` are parsed. Garbage gives none. |
| `four_machines_started_together_re_hash_at_different_times` | Four device ids give four different first deep re-hash points within the hour, and one id always gives the same point. |
| **`red_team_the_folder_is_read_whole_once_a_day_whatever_the_restarts`** | The deep re-hash waits what is left of a day since the last one, kept in the home; never done, a week late or dated in the future, it comes at the machine's own point of the next hour. Sabotaged (`phone-lists.json`): red. |

## `daemon/ageing` — an account that aged, compared on every machine (2)

Three machines of one account and a host of another, with real stores, vaults,
folders and the daemon's own passes and sessions over loopback, live simulated
days drawn from a seed; a model beside them says what the account must hold.
Files are created, edited, renamed, copied, deleted, restored, freed; edits are
made apart; sessions are cut; a limit and the room of the other account come and
go; stores are closed and opened. At each comparison every machine lists the
model's files and trash and nothing else, every content held reads back by its
hash, folders show it, chains validate. A failure prints its seed and a journal.
**Not aged:** the product reads the real clock, so a file whose days in the trash
are over is one deleted with an old date, the sweep of the traces is told that a
year went by, and what expires by silence (a host's proof, a claim) never does.

| Test | What it proves |
| --- | --- |
| **`red_team_an_account_that_aged_lists_and_holds_the_same_files_on_every_machine`** | Nine days on a log already past 256 segments, on every push, then the traces swept. In the middle and at the end a machine is restored from nothing and compared: from the logs alone after one session, then with its contents. Files are renamed where they are only listed, edited elsewhere before or since. Sabotaged (`scripts/sabotage/ageing.json`: a log read only up to its 256th segment): red. |
| **`red_team_a_year_of_use_leaves_every_machine_with_the_same_files`** | The year, `#[ignore]`d: 365 days, over 1,000 segments a machine, three seeds at once, some forty minutes in release on a laptop: `cargo test --release -p itsanas-cli --lib ageing -- --ignored`. `ITSANAS_AGEING_DAYS` sizes it, `ITSANAS_AGEING_SEED` plays one seed. Over the three minutes a test may take in CI, so run by hand (left out of the `ci` profile). |

## `retrying` — a cut session taken up before the next round (8)

Through the daemon's own loop at an interval of an hour, over `itsanas_testkit::badlink`, but the first four. Plan `bad-network-daemon.json`, every one red.

| Test | What it proves |
| --- | --- |
| **`red_team_a_cut_is_retried_in_seconds_then_less_and_less_and_not_for_ever`** | 5, 15, 35, 75 s after the cut and so on, eight tries, then the rounds; a session that moved something starts the count again, so a large file is never given up while it moves. |
| **`red_team_the_back_off_starts_again_once_the_line_is_back`** | When every machine was out of reach and one answers, it was this machine's network: the others are due at once. One machine back while another worked says nothing of a third. |
| **`red_team_a_machine_that_is_off_and_a_stranger_are_left_to_the_rounds`** | A machine that never answered this process and a stranger that hangs up are not dialled again before the round, and the list is bounded. |
| **`red_team_a_silent_machine_is_dialled_after_those_that_answer`** | Of the machines typed in, a round takes those whose last session went well first, in their order; one that is back has its place again. |
| **`red_team_a_transfer_cut_again_and_again_goes_on_before_the_next_round`** | 1.5 MB over a line cut every 400 to 700 kB arrives in seconds. It waited a whole interval at each cut. |
| **`red_team_a_silent_machine_holds_up_neither_the_others_nor_a_stop`** | With one machine that takes the connection and says nothing, the other has the file within half a minute, and a stop during the silence takes seconds. |
| **`red_team_a_silent_coordinator_holds_up_no_known_machine_for_long`** | A coordinator that takes the connection and says nothing is given up at `HANDSHAKE_DEADLINE` (15 s), and the machines already known then sync; a stop meanwhile takes seconds, where each request held it for its whole wait. |
| **`red_team_a_coordinator_back_from_a_cut_is_asked_before_the_next_round`** | Back after a round without it, the coordinator hears of this machine within the minute; and a list of hosts that never came is not kept for an hour as an answer. |

## `disk_work` — disk work and file commands handed to the running daemon (6)

| Test | What it proves |
| --- | --- |
| **`red_team_a_sealed_account_carries_out_no_delete_a_job_file_asks`** | With the passphrase sealed, a `job` file deletes nothing for good and changes no rule; reading the rules still answers. Sabotaged (`audit-cli.json`): red. |
| **`red_team_a_seal_removed_under_the_daemon_still_counts`** | `passphrase.sealed` removed while the daemon runs: a `job` file still deletes nothing for good, and the trash record still needs its proofs, until the next start. Sabotaged (the file alone looked at): red. |
| **`red_team_a_command_that_opens_the_store_stops_the_daemon_first`** | A command that opens the store (`keep`, `peer`, `device`...) asks the daemon holding it to stop and goes on once the store is let go, instead of refusing; the service is started again after. Sabotaged (opened without stopping it): red. |
| **`red_team_an_old_store_converts_itself_but_never_fills_its_disk`** | At the daemon's start, a store still in one file per chunk goes into packs on its own (`conversion_due`, ROADMAP M10), unless packs are off, and never when its disk lacks room for the copy the conversion makes before it deletes (the store's bytes, a quarter more and a gigabyte). Sabotaged (the free-space check dropped): red. |
| **`red_team_convert_packs_while_the_service_runs_stops_the_run_and_waits_for_the_store`** | `itsanas convert-packs` handed to the daemon stops its run with the job left for `start_daemon`, as a vault move, since packs cannot be written beside an open store; converted once the store is closed, the store is in packs. Sabotaged (the daemon reports it done and converts nothing): red. |
| **`red_team_the_file_commands_work_while_the_daemon_holds_the_store`** | `itsanas put`, `ls`, `get`, `rm`, `trash` (list, rules, days, restore) and `rm --now` run while a node holds the store, as the service always does: each is handed to the daemon's job loop, `get` gives back what `put` stored and `rm` leaves the account without the file. They refused to start before. Sabotaged (the daemon refuses file jobs): red. |

## `dialling` — whom a round dials, in which order, through which relay, and when it stops (12)

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_with_nothing_new_to_take_is_still_a_contact`** | A round with nothing to send, whose host proved what it keeps, counts as a contact: a computer whose copies were all well read "NOT SYNCED" after six quiet hours. Sabotaged (only what moved counted): red. |
| **`red_team_the_dialling_adapter_is_pinned_on_the_device_and_halts_on_a_pause`** | The adapter `dial_book` is tested through, run against a real serving machine: a round with the device expected at the address runs, one expecting another device there does not; a pause written on disk and a shutdown halt it. Sabotaged (no device pinned; the pause not read): red. |
| **`red_team_a_stranger_that_only_answered_is_no_contact`** | The review of #345: every machine a round completed with stamped the contact, rationed LAN strangers included, whose identity costs nothing -- a laptop on a café LAN read green all week with nothing of its account synced. `counts_as_contact`: the account's own machine (beacon tag), a host confirmed before, or one that earned trust this round; not a stranger that only authenticated. Configured peers and the coordinator's listed machines count as they are. Sabotaged (every machine counts): red. Its use in `one_round`'s LAN loop is the two `tests/route.rs` rows on the contact. |
| **`red_team_a_relay_address_with_no_known_relay_is_never_dialled`** | `dial_book` (the decisions of `dial_listed`) over a scripted `DialSite`: a book address `relay:<id>` whose relay the book does not hold is skipped, not dialled as a string that is no address (a timeout every round); the machine beside it is dialled. Sabotage: the `continue` removed (red). |
| **`red_team_a_machine_a_sibling_relays_is_dialled_next_round_and_a_forged_one_never`** | Three machines of one account, all answering; the laptop relays a newer signed address for the Pi and a row for the Mac whose address its device never signed. The next round, the Pi and the Mac are silent at the addresses that worked: the Pi is dialled at the relayed address, the forged one is dialled in no round. Sabotaged (no `contact.relayed`: red, the Pi never redialled; `verify_for` skipped in `Contact::relayed`: red, the forged address dialled; `ask_presences` false in `dial_book`'s dial, which the scripted site answers with no rows: red, the Pi never redialled). |
| **`red_team_a_machine_that_did_not_answer_waits_before_it_is_dialled_again`** | A machine that missed is not dialled again by the next round at once (`QUIET_AFTER_MISS`): most of an account is off. Sabotage: no `contact.failed` (red). |
| **`red_team_answering_is_not_trust`** | Of two machines that answered, only the one whose answer earned trust is confirmed in the neighbourhood: a device key is a free keypair. Sabotage: confirmed unconditionally (red). |
| **`a_device_reached_by_its_first_address_is_not_dialled_at_its_second`** | A machine with two addresses that answered at the first is not dialled at the second the same round. Sabotage: no `reached.contains` (red). |
| **`a_machine_parked_on_a_relay_is_dialled_through_that_relay`** | A book address `relay:<id>` whose relay the book holds is dialled through that relay at the book's address for it; `relay:<id>@<addr>` whose relay is in no book (a host of another account) is dialled through `<addr>`. The scripted `DialSite` records the relay each dial went through. Sabotaged (every `relay:` address skipped; no relay passed to the dial): red both. |
| **`an_address_that_answered_is_dialled_first_the_next_round`** | A machine listed at a stale address then a working one: after the working one answers, the next round dials it first and only it (`Contact::worked` ranks it, `reached` skips the stale one). Sabotaged (no `contact.worked`): red. |
| **`a_private_address_that_answered_is_dialled_between_probe_rounds`** | A 10.x address of a machine discovery here does not hear (past `WARM_UP`) is dialled on the first, probe, round and, having answered, again on the next, non-probe round: a machine over a VPN syncs every round, not one in `PRIVATE_PROBE_EVERY`. Sabotaged (no `contact.worked`): red. |
| **`a_pause_stops_the_book_dials_after_the_machine_under_way`** | A pause or a shutdown raised during a round over three machines stops the book dials after the machine under way. Sabotaged (no `site.halted()` in `dial_book`): red. |

## `round` — one round, and a refused chain said once (2)

| Test | What it proves |
| --- | --- |
| `the_drain_says_a_new_refused_chain_at_once_and_the_same_one_once_a_window` | `drain_refusal_due`: the first refusal at the drain is said, the same refused set five minutes later is not (the forged segment stays in the vault and every loop drains it again), the same set after `OUTAGE_QUIET` is, and a different device, or one more chain past the names, is said at once. Keyed on one fixed label, a second forged chain pushed five minutes after the first went unsaid for the rest of the half hour; the drain's slot is now its own, apart from the peer labels of `REFUSALS_REPORTED`. Sabotaged (the devices not compared; the count not compared): red both times. |
| **`red_team_a_refusal_that_passes_is_tried_again_before_an_hour_and_a_full_host_is_not`** | A host that could not ask its coordinator, or whose disk was away, is offered again after a minute; a full one is not. In application mode the next full round is an hour away. Sabotaged (`bad-network-daemon.json`): red. Refused again it waits twice as long and asks for no round: rounds followed each other two seconds apart. |

## `snapshot` — the snapshot the icon and status read: contact, failures, the vault, its version and pace (14)

| Test | What it proves |
| --- | --- |
| **`red_team_the_snapshot_a_lone_node_writes_turns_its_icon_from_green`** | Through the daemon's own `write_snapshot`: a real node with one file and no peer writes `version <v> copies 0 of 2`, `brief_status` then reads `exposed … 0 2`, a second round grants no grace, and the version is still where the fleet agent reads it. Sabotaged (the header without the copies): red. |
| **`red_team_the_last_contact_outlives_a_round_and_a_restart_that_reached_nobody`** | Through `write_snapshot`: a header left by an earlier run with `reached T` a day old keeps T while this process has reached nobody yet, so a restart neither forgets a day of silence nor starts it again; a round that reached a machine stamps now, and the next one that reached nobody keeps it. Sabotaged (now stamped every round; only this process's own contact): red, both. It builds `Seen` by hand: that `sync_loop` stamps it is `red_team_a_round_that_reaches_the_account_stamps_the_contact` (steering). |
| **`red_team_a_vault_the_probe_could_not_write_reaches_the_icon_and_status`** | A failed write probe, through `write_snapshot`: the header carries ` unwritable`, `brief_status` reads `unwritable ...`, and the text `status` prints says `cannot be written (why)`. Sabotaged (the header without ` unwritable`; the `unwritable` arm dropped): red, both. It sets `Seen.unwritable` by hand: the probe is the row below, its call from `sync_loop` `red_team_a_running_daemon_says_when_its_vault_takes_no_write` (steering). |
| **`red_team_the_round_probe_says_unwritable_while_the_vault_refuses_and_stops_after`** | `probe_vault`, which `sync_loop` calls once a round: a writable vault leaves `unwritable` unset, a vault path that is a plain file sets it, a node pledging nothing or away from its vault's disk is not probed, and a vault that takes writes again clears it -- else the icon stays orange for good. Runs on Windows. Sabotaged (never set; never cleared; a pledge of 0 probed; an away node probed): red, all four. |
| **`red_team_a_failed_challenge_reaches_the_icon_and_status_and_clears`** | A failed storage challenge, through `write_snapshot`: `status --brief` reads `failing AGE 1`, the snapshot `status` prints names the machine (the list used to go to stdout, so a running node could not say), and an answered round reads `healthy` again. |
| **`red_team_a_machine_that_failed_and_left_does_not_keep_the_icon_orange`** | `machines_failing` counts a failure for `LIVE_FOR`: a machine that failed and left stops counting, so the icon does not stay orange for ever. |
| **`red_team_a_failing_machine_and_a_full_disk_are_never_drawn_green`** | ` failing N` reads `failing AGE N`, ` lowdisk FREE` reads `lowdisk AGE FREE`; `failing` wins over `lowdisk`, and `isolated` over `failing`, because a node cut off cannot audit and the record would hide the silence. |
| **`red_team_status_says_in_words_that_no_round_reached_anybody`** | Seven hours without a contact puts `NOT SYNCED ... for 7 h` in what `status` prints; a contact just now does not. |
| **`red_team_a_write_made_while_a_machine_is_off_reads_exposed`** | The online-node floor of ARCHITECTURE §7: a file on one of two machines drops the complete copies elsewhere from 2 to 1, and that shortfall reads `exposed` past its grace. |
| **`red_team_an_idle_daemon_writes_its_snapshot_a_few_times_a_round_not_every_pass`** | The idle bench read with inotify, 2026-10-27: `status.snapshot` was rewritten at every pass of the loop, every two seconds whatever the interval -- 43200 a day, 150 a five-minute round at some 4 KB of journal each, and the whole status counted again each time (164 KB a round at a one-minute round). A day of two-second passes through `snapshot_due`: written after every round (off the half-minute grid), at once when the interval changes, at most every `SNAPSHOT_EVERY` (30 s) otherwise, and never longer than that or a round. 164 to 50 KB a round at a one-minute round on the bench. Sabotaged (a round is no news; the interval change ignored; no shorter wait at a short round; written at every pass): red each. The wiring in `sync_loop` is `red_team_an_idle_daemon_leaves_its_snapshot_alone_between_rounds`'s. |
| `the_snapshot_says_which_version_wrote_it_and_still_reads_as_before` | The snapshot's first line ends `version <the running daemon's version>`, after the words every reader parses (`brief_status` reads `snapshot <t> every <s>` in that order, `snapshot_counts` the stamp and the file count): an `update` that restarted nothing left three laptop daemons on 0.1.8 (hand test, 2026-10-22), and the fleet run's V row compares this across machines. Sabotaged (no version; the version before `every`): red both. |
| **`red_team_a_coordinator_out_of_reach_is_said_once_and_so_is_its_return`** | One line for an outage, in plain words before the detail, one each half hour after, one when it is back, and a new outage is said again. Sabotaged (`bad-network-daemon.json`): red. |
| **`red_team_a_coordinator_out_of_reach_is_asked_again_before_the_next_round`** | 30, 90, 210 s after and so on, and from 30 s again once it answered. Sabotaged (`bad-network-daemon.json`): red. |
| **`red_team_a_coordinator_that_did_not_answer_is_not_asked_at_every_round`** | A host that must confirm the machines of other accounts, its coordinator taking the connection and hanging up: asked once and not at each of twelve rounds, and said once. Sabotaged (asked whatever came of the last time; `audit-3.json`): red. |

## `parking` — parking on a relay, a router port that reaches another machine, and never parking on itself (9)

| Test | What it proves |
| --- | --- |
| **`red_team_a_relay_that_closes_the_park_is_passed_over_for_the_next`** | `park_loop` over a scripted `ParkSite`: a relay that closed the park is skipped for the next one rather than redialled at every look. Sabotage: no `failed.insert` (red). |
| **`red_team_a_router_port_that_reaches_another_machine_is_withdrawn`** | Hand test, 2026-10-22: the home address's port 9799 answered as the VM, which a hand-made forward sends it to, while a daemon there published it as its own. A port the router said it opened (`UPnP`, NAT-PMP) that the coordinator's probe disproves (another device answered, or nothing did) is no longer published (`hear_reachability`, `withdraw_found`): every member was dialling the wrong machine at every round, and the machine, believing itself reachable, never parked on a relay. Also in the list form with this machine's IPv6 address. A written `announce` is reported and kept; a probe that reached this device, an `Unknown` answer and an old coordinator withdraw nothing. Sabotaged (never withdraw; withdraw an `announce` too): red both. |
| **`red_team_once_every_relay_has_failed_the_first_is_tried_again`** | The skip list rotates: a machine with one relay that refused once parks on it again. Sabotage: no `failed.clear()` (red). |
| **`red_team_two_relays_that_keep_failing_are_each_said_once`** | Two relays refusing in turn: each failure was compared with the other relay's, so the log gained a line a minute. Ten refusals, two lines; one that worked in between is said again. Sabotaged both ways (`idle-writes.json`): red. |
| **`red_team_a_relay_address_where_another_device_answers_is_not_dialled_again`** | The fleet of 2026-12-17: a relay listed at a public address whose router forward reached another machine was dialled every minute. An address where TLS names another device is dialled once; the other relay is tried meanwhile, and the same relay at another address still is. Sabotaged (`app-placement.json`): red. |
| **`red_team_a_machine_never_parks_on_itself`** | The book lists this machine too; it never parks on its own listener. Sabotage: the `me` filter removed (red). |
| **`red_team_a_global_ipv6_address_alone_does_not_stop_a_machine_parking`** | `needs_relay`, what the parking thread asks: a direct address that is a global IPv6 one proves nothing, so with no router port and no caller from outside the machine parks. Since #346 the Windows laptop at home has such an address, and taken as proof it stopped parking while Windows Defender Firewall (no rule) or the router's IPv6 firewall dropped every other house. One caller from outside over IPv4, a public IPv4 address, or a router port still mean no relay. Sabotaged (the IPv6 clause of `proves_nothing` dropped): red. |
| **`red_team_a_node_reached_only_over_ipv6_keeps_its_park`** | Fleet run 48122608388, 2026-12-08: the VM's test node, reached over IPv6 from another house and with no IPv4 way in (the house's forward of its port went to the Pi), stopped parking, and the fleet's IPv4-only runner could not reach it (B runner → vm red). Only an IPv4 proof ends a park, so a dual-stack server whose route to the coordinator published IPv6 stays parked too: nothing names its IPv4. (A first version let a public IPv4 on an adapter end the park; the red team showed such a server then published IPv6 only and lost its IPv4 callers.) |
| **`red_team_a_parked_machine_parks_again_after_each_caller_and_withdraws_when_reached`** | One caller per park, so it parks again after each; once reachable it stops and withdraws its `relay:` address. Sabotage: no re-park (red); no final withdrawal (red). |

## `reachability` — the enrolment at start, and the daemon taking itself at its own addresses (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_daemon_enrols_at_its_bound_address_with_the_coordinator_it_uses`** | Red team, 2026-10-23: a key enrolling at its first daemon start ran `register_and_announce`, which announced the configured `listen` beside the rounds' publication of the bound one. `enrol_at_daemon_start` hands the enrolment the bound address (`enrol_once` registers with `register_only`, then announces it); the `registered` marker names the coordinator, and a marker naming another one than the configured coordinator is dropped, so the node enrols there once; the same one never enrols again. Sabotaged (the configured `listen` passed; the stale marker kept): red both. |
| `a_portable_copy_whose_port_is_taken_serves_on_a_free_one` | Two accounts on one drive were both given 9800, each made when the other was not running, and the second daemon stopped on "cannot serve" (2026-12-02). With its port held, a portable copy binds a free one of 9797-9896 and says so; an installed node, and an address given with `--listen`, are still refused. Sabotaged (the portable case off; `--listen` moved too): red. |
| `the_daemon_takes_itself_at_its_bound_port_and_its_published_addresses` | The daemon's side of the self-dial guard (`this_listener`): an address is this node at the port the daemon is **bound** to, not the configured `listen` (a node configured for 9797 and started on 9811 is at 9811, and 9797 is the next account), and at both published addresses (`announce`, the router's). Asked for by the CI reviewer on #307: the contact.rs test builds its own port. Sabotaged (the configured port; the router's address dropped): red both. |
| **`red_team_a_machine_started_during_a_cut_enrols_once_the_network_is_back`** | An enrolment that failed is tried again, a minute later and then less and less, and never once done. It waited for the next start. Sabotaged (`bad-network-daemon.json`): red. |

## `pledge` — what a vault whose disk drops takes in, and a machine under strain (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_deleted_account_has_a_week_to_take_its_files_back`** | A host that hears an account is deleted keeps its chunks seven days more, by its own clock, however often it hears it again. Sabotaged (`attack-cli.json`): red. |
| **`red_team_a_vault_that_drops_while_running_takes_no_chunk`** | When the vault's marker disappears under a running daemon (a NAS unmounted, an empty local mount point left), the room offered for chunks is 0, so nothing lands on the system disk to vanish under the mount; the round then stops the daemon. Sabotaged (marker check off): red. |
| **`red_team_an_overloaded_machine_hosts_nothing_new_and_takes_its_own_files`** | While the daemon's strain flag is set, a machine takes no chunk of another account, until it is calm again or the flag clears; what a machine of its own account sends is its own files, and is taken. |

## `shutdown` — a shutdown noticed at once, and kept (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_setting_saved_after_stop_asked_does_not_undo_it`** | A setting saved has the run start again; saved once a stop was asked, it does not: `signout` then waited for a daemon that went on with its keys. Sabotaged (`scripts/sabotage/desk.json`): red. |
| **`red_team_a_disk_full_for_a_minute_does_not_leave_a_daemon_that_refuses_all`** | A disk full for a minute left the daemon refusing everything until somebody restarted it. The run ends by itself, and the node opened again writes and has what it had. Sabotaged (go on with a database the disk failed) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_disk_that_stays_full_is_waited_for_not_started_on_for_ever`** | The program is started again when the disk has room and no sooner than a while after its last start; meanwhile the snapshot says `unwritable` and why. Sabotaged (ask for the start as soon as either holds) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_phone_goes_on_by_itself_after_its_disk_was_full`** | A phone whose disk was full opens its node again at the next call, on the keys it has, once no round holds it; the refusal is said in plain words. Sabotaged (hand out the node as it is) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_status_says_that_this_disk_was_put_back_to_an_older_state`** | `status` says when this machine has less of its own log than it once announced, and nothing when it has all of it. Sabotaged (compare the other way) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_the_first_pass_of_a_machine_put_back_locks_nothing_out`** | A home put back to an image, its trash overdue and a new file in its folder: the first pass deletes and seals nothing and `status` says what waits; after a round a file taken out of the trash since is there as edited, and the new one reaches the other machine. Sabotaged (empty the trash first; open the node as any other) (`scripts/sabotage/audit-4-core.json`): red. |
| `shutdown_is_noticed_quickly_enough_to_feel_immediate` | A Ctrl-C that took a whole interval to be noticed would be indistinguishable from a hang. |

## `reconciling` — what the folder changed (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_lasting_problem_is_said_once_and_again_when_it_returns`** | The daemon writes a pass's problems (a failed file, a refused name) when they start, not every pass while they last, and again when one comes back after a pass without it: a case-only pair wrote the same line into the laptop's log every round (2026-12-01). Sabotaged (every problem said every pass): red. |
| `only_a_change_made_here_calls_for_an_early_round` | Only files taken in from the folder or deleted from it call for an early round; files written out from the store came from a peer, and two daemons answering each other's writes with rounds would never be quiet. Sabotaged (any change counts): red. |
| **`red_team_a_scrambled_folder_is_put_back_on_one_answer`** | A folder scrambled by a program, half of it already sent, is as it was once a person says so: on disk, in the account, and without what the program added. An edit made on another machine meanwhile stays, and the scrambled bytes stay a version. Sabotaged (`scripts/sabotage/rush.json`): red. |
| **`red_team_files_not_put_back_yet_are_not_forgotten`** | Files whose former content no machine that answers holds stay to be put back, and are once one does; a file written since is left as it is. Sabotaged (what is left is not written down) |

The daemon's real behaviour — that two nodes converge with nobody running
`sync` — is verified by running it, not by a unit test. The loop itself is
twenty lines around `session::round`, which the two-node suite covers
thoroughly; a test with a fake clock around it would assert that the loop calls
the function, which is not a property worth having a test for.

## `lib` — leaving quietly when the pipe closes, a node under the other home variable, and a portable copy that needs no home (5)

`itsanas status | head -20` printed twenty lines and then a Rust panic and a
note about `RUST_BACKTRACE`. Rust disables SIGPIPE at startup, so `println!`
panics where every other command-line program simply ends. It was found in the
output of `install/provision.sh`, which pipes `status` into `head` itself.

| Test | What it proves |
| --- | --- |
| `writing_a_portable_copy_asks_for_no_home` | `itsanas portable DIR` writes programs and launchers and no account, so it runs before any home is chosen: on the laptop, whose nodes are named instances only, it refused until `--instance` was given (a USB key, 2026-12-02). Sabotaged (`Portable` left out of `machine_wide`): red. |
| `what_an_installer_opens_after_an_update_is_a_command_there_is` | After an update, the installers and the page open Settings at what is new: that command parses, and on a machine with named instances only it opens the first instead of asking which. Sabotaged (`scripts/sabotage/settings-drives.json`): red. |
| **`a_panic_that_is_not_a_closed_pipe_is_never_swallowed`** | The dangerous half of the fix. A hook that exits 0 on the wrong panic turns a crash into a silent success, which is worse than the noise it removed. Five real panic messages must still reach the reader. |
| `the_message_std_prints_when_a_pipe_closes_is_recognised` | The message copied from the Pi, and its Windows spelling, are both matched — only on the prefix, because the tail belongs to the platform. |
| **`red_team_a_node_under_the_other_home_variable_is_not_shadowed`** | On Windows the CLI prefers `USERPROFILE`; a node made when `HOME` won is invisible there, and `init`/`login` would mint a second identity. A derived home with no node, when the other variable's home holds one at the same place, is refused with the path and `--home` named; an explicit `--home` is never second-guessed. Sabotaged (`stranded_node` never finding): red. |

## `device_command` — `device`: the account's machines listed, the quiet one first, and one withdrawn (4)

| Test | What it proves |
|---|---|
| **`red_team_status_says_unplugging_loses_nothing_only_once_a_copy_is_elsewhere`** | `status` answers "may I unplug it?" from the complete copies elsewhere: `NOT yet` with none, "loses nothing" with the count once there is one. Sabotaged (yes from zero): red. |
| **`red_team_the_device_list_puts_the_quiet_machine_first_and_calls_it_resting`** | `itsanas device list` lists never-announced, then the longest silence first, and says `resting` past a week, in a word and no colour, never for this machine nor one heard a minute ago. The page and the phone get the same order and a `dormant` flag (`devices::list`). Sabotaged (no sort): red. |
| **`a_prefix_that_names_no_device_is_refused_rather_than_invented`** | `itsanas device forget` accepts the short device id the logs print. A revocation is a signed record the coordinator files and honours, so one written against an identifier nobody holds would be silent, permanent and impossible to notice. Five strings that name no device must all be refused. |
| `the_short_form_the_logs_print_is_enough_to_name_a_device` | The other half: a unique prefix resolves, and one shared by two devices refuses rather than picking one. |

## `drive_commands` — `backup`, `portable`, `copy-to-key` and `vault`: writing to another drive, a vault moved (12)

| Test | What it proves |
|---|---|
| **`red_team_a_backup_from_a_machine_that_freed_a_file_keeps_the_drives_copy`** | A machine that let go of a file refreshes the drive that has it: the drive keeps it, `--prune` included, and what neither has is counted. Sabotaged (`attack-cli.json`): red. |
| **`red_team_a_backup_is_refreshed_in_place_and_deletes_only_when_pruned`** | `backup export` into a directory holding this account's earlier copy refreshes it: only the chunks it lacks are written, a chunk no file uses any more stays unless `--prune`, the copy is dated (`written`) and keeps its marker, and the summary says what it kept, left out and deleted. A directory of other files is still refused. Sabotaged (deleting without `--prune`; rewriting every chunk): red each. |
| **`red_team_a_backup_cut_short_is_finished_by_the_next_and_restored_meanwhile`** | A refresh that stops half way leaves the copy before it whole: a restore reads it as finished. A copy with no marker, as an older version left one cut short, or marked as begun, as a first export leaves it, is restored as far as it goes and said to be unfinished, refused to another account, and finished by the next export. Sabotaged (`scripts/sabotage/audit-3-ship.json`: the marker taken down before a refresh; a copy known by its marker alone): red each. |
| **`red_team_a_backup_keeps_what_the_machine_that_refreshes_it_never_heard`** | A laptop writes its backup and dies; another machine of the account, that never got its last changes, refreshes the same disk, asking to prune: the changes stay in it, nothing is pruned, and it is said. Stopped at once, the copy is as it was. Restored twice on one machine, the second goes on from the first. Sabotaged (its own list written; pruned all the same; the second begun at the beginning): red. |
| **`red_team_a_backup_holds_what_no_sealed_log_has_yet`** | The one computer left of an account adds, edits and deletes while its log waits, backs up to a drive, fresh or refreshed, and dies: another machine restores all of it, says it in its own log, and says nothing twice when it restores again. Sabotaged (the sealed log alone; what came back not announced) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_pruning_a_backup_leaves_what_a_sealed_log_and_a_waiting_change_need`** | While a change waits, `--prune` deletes nothing, and a reader that does not know the list of what waits restores the last sealed state whole. Once it is sealed the list is gone and what no file uses is pruned. Sabotaged (prune all the same; keep the list) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_backup_keeps_what_waited_on_the_machine_that_wrote_it_first`** | A laptop writes the drive while its log waits, and dies; another machine edits the same files and refreshes the drive: a restore has both versions of the file edited twice, the file deleted by one and edited by the other, and the new one, the same at a second restore. Sabotaged (list what waits here alone; replace a version made apart; a delete that takes an edit) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_damaged_list_of_what_waited_costs_what_was_in_it_alone`** | The content of a waiting edit, then the list itself, is damaged on the drive: the rest is restored, the version before opens, and it is said. Sabotaged (refuse the copy; put a file that does not open in the place of one that does) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_waited_on_a_disk_put_back_comes_back_beside_the_log_it_lacked`** | A computer put back to an older image edits files the missing part of its log has too, under the same numbers, backs up and dies; the drive has that log and what waited. Each edit is restored beside the version it never saw, one of a file deleted there comes back, one made alike is one file; the same after a machine with the whole log refreshed the drive with `--prune`, and at a second restore. Sabotaged (known by its numbers alone; put in the place of what it never saw) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_waited_on_one_image_twice_comes_back_twice`** | A computer put back twice to one image writes a drive each time, one drive or two, with the same numbers: both edits are restored, once each. Sabotaged (known by a version that has the numbers of the other time) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_what_waited_and_was_numbered_again_is_not_listed_twice`** | What waited on a disk put back is on the drive, then takes other numbers after the log the disk lacked, and is edited again: the drive lists it once, and a restore has the last edit and the version of the log, nothing older. Sabotaged (looked for by its numbers alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_list_of_what_waited_that_cannot_be_read_stays_on_the_drive`** | The list of what waited on a dead machine does not read while another one refreshes the drive, twice, with `--prune`: it is set aside byte for byte, nothing is pruned, the export says so. Once it reads again a restore has what it names, and the next refresh takes it into the list. Sabotaged (overwritten; pruned all the same) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_a_backup_whose_list_was_cut_is_known_by_its_chunks`** | As the version before left it when pulled out: no marker and an empty list, every chunk there. An export takes it up again and writes no chunk; another account's is refused. Sabotaged (known by the marker and the list alone): red. |
| **`red_team_a_damaged_chunk_of_a_backup_is_said_at_restore_and_repaired_at_refresh`** | A chunk file emptied, then filled with zeros, as a key pulled out before the system had written it leaves one: a restore counts it and says it, the next export writes it again byte for byte, and the restore after that brings the file back. Sabotaged (`scripts/sabotage/audit-3-ship.json`: kept because its file is there; a refusal not counted): red each. |
| **`red_team_moving_a_vault_copies_checks_switches_and_keeps_the_original`** | `itsanas vault NEW --move`: the copy holds what the original held, the node uses it from then on, the original stays until deleted by hand, no staging copy is left (the vault is closed before copying: Windows will not read a locked database, found by CI); a target that holds anything is refused and nothing switches (the early check only spares a copy: the final rename refuses an occupied target and the staging copy is removed). |
| **`red_team_a_cold_copy_rebuilds_the_account_on_a_new_device_and_nowhere_else`** | `itsanas backup export` then `restore` on a machine recovered from the 24 words, with no peer: the file comes back, the old device admitted to the roster from the copy's claims; another account's node refuses the copy and gets nothing; a chunk swapped on the backup disk is refused, not kept; an export never overwrites a backup. |
| **`red_team_setting_the_vault_never_adopts_a_foreign_directory`** | `itsanas vault PATH` refuses a directory holding other files and another device's vault, saves nothing then, and marks an empty new one that the next open uses. Sabotaged (emptiness check off): red. |
| **`red_team_a_vault_moves_onto_an_existing_empty_mount_point_and_never_into_itself`** | A move stages inside the target (`.itsanas-incoming`) and renames the entries up with the marker last, so it works on a mount point or drive root and writes nothing beside it; a target inside the vault, or one holding it, is refused. Sabotaged. |
| **`red_team_a_vault_moved_away_can_come_back_to_its_default_place`** | A vault moved to another disk can be moved back to `home/vault`, the default place, which was refused as if it were inside the home; moving into the vault itself is still refused. |
| **`red_team_a_vault_is_not_moved_onto_a_key_too_small_for_it`** | A move is refused before copying when the target's free space is under the vault's size plus 10%; a drive with room for the bare size but not the margin is refused, one with the margin goes through. Sabotaged (checking against the bare size): red. |
| **`red_team_a_backup_is_not_written_into_the_home_vault_or_synced_folder`** | `backup export` refuses a destination inside the home, the vault or the synced folder. Sabotaged. |

## `files` — the account's files: `ls`, `put`, `get`, `mv`, `versions`, `rm`, the synced folder (6)

| Test | What it proves |
|---|---|
| **`red_team_a_file_put_again_is_not_deleted_with_the_trash`** | A file waiting for its definitive delete, or in the account's trash, then put again, survives `trash empty`. Sabotaged (`audit-cli.json`): red. |
| `a_search_lists_the_files_whose_names_have_every_word_the_daemon_asked_or_not` | `itsanas ls --find` lists the files with every word, done here or by the daemon, and says it when none has them. Sabotaged (`scripts/sabotage/photos.json`): red. |
| `a_rename_handed_to_the_daemon_moves_the_file_with_spaces_in_its_names` | `itsanas mv` while the daemon holds the store: the job carries both names, a tab between them, and the daemon's node moves the file, spaces and all. Sabotaged (split on a space): red. |
| `versions_are_numbered_as_listed_and_the_second_comes_back` | `itsanas versions` through the daemon numbers versions from 1, newest first and marked current, and `--restore 2` brings back the one listed second. Sabotaged (counted from 0): red. |
| **`red_team_an_old_copy_of_the_folder_deletes_and_undoes_nothing`** | The synced folder replaced by a copy of it made earlier: what was added or edited since stays in the account, and is written in the copy. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `instances` — the nodes of this machine: `instances` and `migrate` (6)

| Test | What it proves |
|---|---|
| **`red_team_instances_lists_only_homes_that_hold_a_node`** | `itsanas instances` scans `~/.itsanas` and `~/.itsanas-*`. `~/.itsanas-passphrase` is the default node's passphrase *file* and an emptied home is no node; listing either sends somebody to `--instance passphrase` or to a node that is gone. Only directories holding `keystore.bin` are listed. |
| **`red_team_migration_names_the_node_after_its_account_and_keeps_its_data`** | `itsanas migrate` renames `~/.itsanas` to `~/.itsanas-<account>`. The migrated home must open with the same passphrase and read back a file stored before, and nothing may be left at `~/.itsanas`: a migration that made the new directory and copied only the keystore and config opens fine and has lost every file (sabotaged that way, red). |
| **`red_team_migration_never_lands_on_an_existing_home`** | A `~/.itsanas-<account>` that already exists is somebody's node: the migration refuses and both homes stay as they were. |
| **`red_team_after_migration_a_command_without_a_name_refuses`** | With neither `--instance` nor `--home`, a machine holding only named instances refuses and names them, instead of falling back to `~/.itsanas` where `init` would make a second identity and a stale `itsanas.service` would start it. A machine with no node at all still gets `~/.itsanas`, or the first `init` could never run. Sabotaged (always fall back): red. |
| `migration_advice_says_the_old_unit_restart_loops` | After `migrate` the old unit still points at `~/.itsanas`, fails at each start and is restarted by `Restart=` or the logon task until disabled; the advice says so. Sabotaged (sentence softened): red. |
| **`red_team_an_empty_mount_point_is_not_a_reachable_folder`** | An unmounted disk leaves an empty mount point; `instances` must say UNREACHABLE unless 0l's `.itsanas-folder` marker is there, never trust `is_dir` alone. |

## `fetching` — a file got back, whole or not at all (2)

| Test | What it proves |
|---|---|
| **`red_team_a_file_got_back_replaces_the_old_one_whole`** | `get` over an existing file renames the whole new one into its place: a hard link keeps the old bytes, and Unix keeps the mode. Sabotaged (written straight over it): red. |
| **`red_team_a_half_written_get_is_not_synced`** | The temporary file of a `get` has a name the synced folder passes over, so one killed half way is not sent to the other machines. Sabotaged (the default name): red. |

## `home_files` — writing the home's small files (1)

| Test | What it proves |
|---|---|
| `a_file_of_an_erased_home_does_not_bring_it_back` | Writing a file of a home that is gone fails and makes no directory. Sabotaged (`audit-cli.json`): red. |

## `failure` — what is refused, in the words a phone shows (2)

| Test | What it proves |
|---|---|
| **`red_team_a_full_disk_and_a_full_account_are_said_in_the_phone_s_words`** | `Failure::message` for the store's `DiskFull` and `OverBudget`: the Settings section and sizes a person reads, never `itsanas space` or a count of bytes. Sabotaged twice (each falling through to the store's words): red. |
| **`red_team_a_cut_is_said_in_plain_words_before_its_code`** | `plainly`: a cut, a refused connection in this system's own words and an update cut short start with one plain sentence, once, which the page translates; a full disk, a wrong peer and a refusal do not. Sabotaged (`bad-network-daemon.json`): red. |

## `joining` — making and joining an account, the passphrase and the words (4)

| Test | What it proves |
|---|---|
| `a_mistyped_passphrase_is_typed_again_at_the_same_container` | A wrong passphrase is typed again, twice at most, at the container already fetched: the mailed code is spent once. Sabotaged (one try): red. |
| `the_phrase_as_init_prints_it_reads_back_as_the_words` | `init` prints the words as a numbered grid; a person pastes that into `--phrase-file`. The numbers are dropped, words are never guessed at, and one word a line works too. |
| `itsanas_words_prints_the_grid_and_then_the_words_on_one_line` | `itsanas words` prints the numbered grid for paper and then the 24 words on one line, in order, to paste into `login` or a phrase file. Sabotaged (the grid alone): red. |
| `a_recovery_from_a_coordinator_says_where_the_words_are_and_the_words_path_keeps_its_note` | After `login --from` the message says this is the same account, that its 24 words are the same as before, and that `itsanas words` shows them on any machine of the account -- not "your 24-word phrase is unchanged", which read as if the words had to be at hand. The words path keeps the "ultimate backup" sentence. Sabotaged (the words version for both): red. |

## `leaving` — leaving, deleting the account, staying departed, rejoining (4)

| Test | What it proves |
|---|---|
| **`red_team_delete_account_does_nothing_without_the_typed_name`** | `itsanas delete-account --confirm NAME` refuses a mistyped, differently cased or empty name at the name check itself, and an account with no coordinator; neither makes the machine leave. Sabotaged (name check off): red. |
| **`red_team_a_departed_node_stays_departed_until_it_rejoins`** | After `itsanas leave` the home holds a `departed` file; the daemon exits 0 at once (so `Restart=on-failure` and the logon task do not loop), `serve` and `sync` refuse, each naming `itsanas rejoin`, and `rejoin` undoes it. Otherwise systemd would bring back a machine its peers were told had gone. Sabotaged (the check reads another file): red. |
| **`red_team_a_departed_node_cannot_register_again`** | `register` publishes this device's address as well as its claim; after `itsanas leave` it ran unguarded, so a departed node could hand the peers that were told it had gone a fresh address. It now refuses first, naming `itsanas rejoin`. Sabotaged (guard removed): red. |
| **`red_team_a_drain_never_counts_an_owner_it_could_not_ask_as_done`** | `itsanas leave --drain-for` prints counts only (owners left one replica fewer, owners not askable). An owner that was unreachable or too old for protocol 8 is never folded into "drained": that would be the one number in the last sentence a person reads before switching off that lies. Sabotaged (unaskable counted as done): red. |

## `opening` — opening the node: the passphrase prompts and a running daemon (3)

| Test | What it proves |
|---|---|
| **`red_team_a_passphrase_prompt_names_the_account_it_unlocks`** | The passphrase prompt reads `Passphrase for 'NAME' (HOME): `, not `Passphrase:`, so three accounts on one machine are told apart; with no label it stays `Passphrase: `. Sabotage: drop the label and it goes red. |
| `a_passphrase_prompt_says_whether_to_choose_or_type_and_what_it_is_not` | Before the prompt, a line says whether to choose a new passphrase or type the one chosen when the account was set up on this machine, for which account and which `itsanas` command, and that it is not the 24 recovery words (Nicolas, 2026-10-22: "Passphrase for 'nicolas'" alone left him guessing). Also: the subcommand is found past `--home PATH`. |
| **`red_team_the_passphrase_explanation_is_on_the_terminal_and_flushed_before_the_prompt`** | The explanation and the prompt are one text written and flushed on the terminal `rpassword` reads from, before the answer is read, and the explanation is not repeated at the confirmation. It went to stderr while the prompt went to the terminal, so a Mac log through `tee` showed the prompt first and the explanation after it on the same line (hand test, 2026-10-22). Driven through `rpassword`'s own writer and reader, standing in for the terminal. Sabotaged (explanation back on stderr): red. |

## `ports` — the port this node listens on (6)

| Test | What it proves |
|---|---|
| **`a_port_another_node_on_this_machine_is_configured_for_is_not_chosen`** | Two accounts on one machine are two daemons. Every node used to be created on 9797, so the second daemon could not bind. The case the kernel cannot see is the one tested: the first account's daemon is stopped, 9797 binds, and handing it out puts two daemons on one port at the next boot. |
| `a_port_something_already_holds_is_skipped_and_exhaustion_says_so` | A port nothing can bind is never offered, and running out of the hundred-port range returns nothing rather than a port that fails later. |
| **`red_team_a_port_whose_ipv6_half_is_held_is_not_offered_as_free`** | `port_is_free`, which `init` and the daemon's taken-port message ask, makes the node's own bind (`itsanas_net::listen_on`): a port another program holds over IPv6 is not offered, since on Windows the node takes `[::]` too and would refuse to start there. `#[cfg(windows)]`: elsewhere std's `[::]` is dual-stack and blocks `0.0.0.0` anyway, so the old probe passed there and the test proved nothing. Red on Windows before the fix; sabotaged (probe of `0.0.0.0` alone): red. |
| **`the_ports_of_the_other_nodes_beside_this_one_are_found_and_its_own_is_not`** | A sibling node is a directory holding a keystore. A directory without one does not count, and a node's own configuration must not count against it. |
| `the_ports_a_node_had_to_skip_are_all_named_not_just_the_first` | The second account on a machine skipped 9797 *and* 9798 and was told only that "9797 is used by another node" — singular, naming one of two. Ports here are handed out without asking, so this line is the only place somebody learns what happened, and counting instances from it counted wrong. |
| **`a_taken_listen_port_is_answered_with_a_free_one_and_the_commands_to_move`** | Nodes created before `init` chose ports all sit on 9797, and the second one's daemon exited with "address in use" — under systemd, every thirty seconds. The error now names a free port and `itsanas listen` / `register`, and offers no port when none is free. |

## `refusals` — what a sync or a listing refused or left out, in words (5)

| Test | What it proves |
|---|---|
| **`a_refusal_is_reported_once_and_then_only_after_a_quiet_period`** | A host with pledge 0 refuses every round. The line that ended the silent `sent 0 B` must not become one line every five minutes per peer, for ever: reported at once, then at most once per `OUTAGE_QUIET`, and again at once after a round with no refusal. The acceptance bench checks that `sync` against a pledge-0 host prints the reason. |
| `a_refused_chain_is_said_on_the_sync_line` | `itsanas sync`'s summary names a device chain the peer served and this node refused (§8 2c), with the short id of each device named in the report and `and N more` for the rest, and adds nothing when there is none; without it the round reads as a finished sync with one device's changes left out, and without the ids the owner cannot tell a forgery from a stale sibling of their own. Worded "from this peer": a refusal at the drain says "pushed into this vault" and a restore "on the backup" (`ChainSource`). Sabotaged (the line dropped from `deferred_note`; the ids left off; the sync line worded as the backup): red. |
| `a_restore_says_the_chains_it_refused_on_the_backup` | `backup::restore_summary`, the one line both the foreground `backup restore` and the daemon's restore job print: the counts alone when nothing was refused, and the refused line, naming the device and worded "on the backup", when a chain was. With a daemon running, a restore is a disk job, and the job's line said only the counts, so a restore from a disk carrying a forged chain read as done; and "from this peer" sent the owner hunting for a misbehaving machine when the segment was on their own backup disk. Sabotaged (the refused line dropped; worded as a peer): red both times. |
| `a_listing_that_left_a_chain_out_says_so` | `itsanas ls` prints `describe_left_out` before the list and before `(no files)`: the count of device chains the catalogue left out and their short ids, nothing when none was. Without it a sibling's damaged segment made its files and deletes vanish from a list that said nothing. Sabotaged (the line inverted; the ids left off): red both times. The print in `list` itself is not under test. |
| `every_refusal_kind_has_its_own_line_and_several_are_counted` | Every `Refusal` in `Refusal::ALL` has its own line, and `Other`'s line does not say "rejected". A push that met two kinds prints each with its count, most frequent first (`refused 3 offer(s): 2 because that machine's storage is failing...; 1 because it stores only for devices...`); before, it printed only the first kind met. |

## `registration` — the coordinator: registering, announcing, invitations (1)

| Test | What it proves |
|---|---|
| `register_beside_a_running_daemon_names_the_port_it_really_listens_on` | Hand test, 2026-10-22: `register` announces the configured `listen`, and a daemon run with `--listen` elsewhere is on another port. With the daemon holding the store, `register` refuses before any passphrase, naming the port the daemon really listens on and `itsanas listen <it>`, read from the daemon's snapshot -- whose `listen` line now carries the bound port, not the configured one; `status`'s own rendering still says the configured port. Sabotaged (no check before the open; snapshot printing the configured port; register not reading it): red. |

## `space` — `space`, `keep` and `pledge` (2)

| Test | What it proves |
|---|---|
| **`red_team_pledge_under_what_keep_needs_is_refused_and_saves_nothing`** | `itsanas pledge 1M` on a node keeping 20 GiB is refused with the `space --pledge .. --keep .. --apply` command, and neither the node file nor the node in memory changes; with no keep the same pledge goes through, so the setter is not one that refuses everything (HANDOVER §8 3a). Sabotaged (the `check_split` call in `set_pledge` dropped, or moved below the assignment; `check_split` always `Ok`): red. |
| **`red_team_space_apply_cannot_promise_what_another_node_on_the_disk_promised`** | `space --pledge 1M --apply` beside a second instance that promised more than any disk holds is refused, and neither the node file nor the node in memory changes; `pledge` refuses the same pledge, saying the other nodes promised space too; with that promise gone the same numbers go through and this node's own `pledge.state` says 1 MiB at once, for the next setup to see. The other node is a sibling home here; the Docker case, a neighbour container through `ITSANAS_PLEDGES_DIR`, is the same `shared_dir()` call, proven at `pledges.rs` level only (`red_team_a_shared_entry_from_another_container_is_counted_and_a_stale_one_named`). `space --apply` is how `provision.sh` pledges, and until 2026-10-29 it compared the pledge with the free space alone (ROADMAP, "Pledges are not reserved"). Sabotaged (the disk refusal dropped from `space_on`; its `publish_pledge` dropped): red. |

## `coming` — how far a restored machine is (1)

| Test | What it proves |
| --- | --- |
| `a_machine_being_restored_says_how_far_it_is` | `status` and the files of the Settings page say how many of the account's files are here and how much of its history is still to come, and `status` nothing more once all is here. Sabotaged (`scripts/sabotage/whole-restore.json`): red. |
| **`red_team_no_pass_of_the_old_folder_follows_a_change_of_folder`** | A pass of the folder synced before, still open in the running daemon, does nothing once another folder is chosen. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `status` — `status`: the full report, the snapshot and the brief line (11)

| Test | What it proves |
|---|---|
| `the_room_set_aside_for_the_pledge_is_no_index` | The file that keeps the pledge's room is said as room set aside, not as indexes, and is in the total: a phone's indexes were said to take 8.8 GiB. Sabotaged (`scripts/sabotage/copies-38.json`): red. |
| **`red_team_a_key_back_after_a_month_reads_catching_up_not_only_on_this_machine`** | A key back after a month reached a machine again, its holder records aged out, and read `exposed`, red, "only on this machine", while the rounds proved the copies again. The contact that ends a silence of `ISOLATED_AFTER` or more writes `back T` on the snapshot; the brief reads `catching-up` (blue on every tray and the page) for at most that long, never after an evening closed, and past the bound a missing copy is said as it is. A first contact is no return. Sabotaged (no `catching-up` arm; `back` kept for ever): red each. |
| **`red_team_a_twin_is_drawn_red_over_a_healthy_snapshot`** | A store that recorded a twin reads `twin`, red on every tray and the page, over a fresh healthy snapshot: what it writes reaches nobody. Sabotaged (no `twin` arm): red. |
| **`red_team_files_on_this_machine_alone_are_never_drawn_green`** | MVP.md test L in `brief_status`: `copies 0 of 2` is `exposed 60 0 2` and `1 of 2` is `exposed 60 1 2`; a shortfall that began a round ago (`since`) is still `healthy`, past two intervals it is `exposed`; `2 of 2` and no count are `healthy`; and `exposed` wins over `short` (the pledge the disk cannot hold), since it is about the person's own files. Sabotaged (the `exposed` arm dropped; `short` put before it): red. |
| **`red_team_a_daemon_that_reaches_nobody_is_never_drawn_green`** | ARCHITECTURE §7, "no successful sync round in N minutes": a fresh snapshot with 2 of 2 copies whose last `reached` is seven hours old, at a five-minute round, is `isolated 60 25200`; five minutes or five hours old is `healthy`; at an hourly round seven hours is `healthy` and twelve `isolated` (the larger of 6 h and 12 rounds); `exposed` wins over it; a node that never reached anybody gets no `isolated`. Neither `stale` (the snapshot is fresh) nor `exposed` (copies count holders for a week) says it. Sabotaged (the arm dropped; the snapshot's age read for the contact's; six hours whatever the interval): red, all three. |
| **`red_team_a_vault_that_cannot_be_written_is_never_drawn_green`** | ` unwritable` on the header is `unwritable 60`, never `healthy`; `status` given the probe's reason says `CANNOT KEEP    the vault at P cannot be written (why)`, and without one says no CANNOT KEEP. Sabotaged (the arm dropped; the CANNOT KEEP line dropped): red, both. |
| **`an_age_never_reads_as_fresher_than_it_is`** | With the daemon running, `itsanas status` prints a snapshot rather than refusing, and the header says how old it is. That number decides whether the reader trusts what follows, so every boundary rounds *down* -- towards admitting the snapshot is older. The case that matters is the last one: a daemon that died three days ago must not leave something that reads as current. |
| **`red_team_a_stopped_node_is_never_reported_as_a_running_one`** | `status` prints the snapshot in two different situations — the daemon is holding the store, or nothing is running and this is what a stopped node last said, possibly last week. One sentence for both would make "this node is running" a claim the command cannot support, and that sentence is what a reader uses to decide whether to trust the numbers under it. |
| **`red_team_a_running_node_is_reported_with_its_age_and_no_passphrase`** | The other half of `an_age_never_reads_as_fresher_than_it_is`: that one checks the arithmetic, this one checks the arm is reachable at all. `snapshot_status` takes a path and nothing else, so it *cannot* prompt -- the guarantee is structural rather than a promise. A regression here is a node whose health is unreadable without the passphrase. |
| **`red_team_a_silent_daemon_is_stale_never_healthy`** | `itsanas status --brief` is what the Windows tray draws: `healthy` only while a daemon holds the store and its snapshot (now stamped with its interval) is within two intervals; three intervals old is `stale`, no daemon `stopped`, after `leave` `departed`, a pledge the disk can no longer hold `short` (orange). A green icon over a hung daemon is the failure a tray exists to prevent (HANDOVER §8 f). Sabotaged (age check off; pledge check off): red. Two whole sessions late at least, whatever the interval: a large file being sent is no daemon that hangs. |
| `a_snapshot_without_a_stamp_is_printed_but_not_dated` | A snapshot written by an older version has no time on its first line. Printing it is right; inventing an age for it is not, because the age is the only thing telling a reader whether to trust the numbers under it. |
| `a_node_that_has_never_synced_says_so_rather_than_printing_nothing` | A node whose daemon has not finished a round yet has no snapshot. Succeeding with empty output would read as a healthy node with nothing to report, which is the opposite of the truth. |

## `unseen` — a machine of the account unheard for over 30 hours (6)

`crates/itsanas-cli/src/unseen.rs`.

| Test | What it proves |
|---|---|
| **`red_team_a_phone_that_only_goes_to_the_others_is_not_said_silent`** | A phone that calls the others and is never called was said silent for a day while its files came in: what it says of itself counts as heard. |
| `a_machine_long_unheard_is_found_and_this_one_never_is` | From the list the last round kept: a machine silent for more than `SILENT_AFTER` (30 h; a phone on mobile data rounds once a day), counting the list's own age, is said, longest first, with `status`'s line ("not seen for 25 h: its files since then are not backed up here") and the header's ` unseen SECONDS MACHINE`; this machine, one heard within the day and one never heard are not. Sabotaged (the list's age dropped): red. |
| **`red_team_a_machine_resting_past_a_week_no_longer_turns_the_icon_orange`** | Past `RESTING_AFTER` (`LIVE_FOR`, a week) a machine is resting: it leaves the icon's ` unseen` word, and `status` names it in one calm line, "resting for over a week: ... One gone for good: itsanas device forget ID"; one silent for under a week is still said and still turns the icon orange. Before, six old installs of one account kept every icon orange for 26 days (field report 2026-12-18). Sabotaged (no partition on `RESTING_AFTER`; the line never written): red. |
| **`red_team_a_machine_met_every_round_is_not_missed_for_the_coordinators_silence`** | The list of machines is two days old, for want of a coordinator: one of them this node met a minute ago is neither named by `status` nor by the icon. Sabotaged (the list alone; `audit-3.json`): red. |
| **`red_team_a_machine_long_unseen_is_never_drawn_green`** | A fresh snapshot with `unseen 110000 MACHINE` is `unseen 60 110000 MACHINE`, orange on every tray with the machine named, never `healthy`. Before, a phone the system had not let run for days left the laptop green. Sabotaged (the `unseen` arm dropped): red. |
| **`red_team_a_phone_says_a_silence_once_when_it_starts_and_the_next_one_too`** | A machine that stops answering is named once on the phone, not again however long it lasts, not when it turns to resting, not when a clock that ran days ahead is put right, and once more for its next silence; one resting from before is not named. Sabotaged (`scripts/sabotage/albums-36.json`): red. |

## `steering` — steering the daemon: `pause`, `resume`, `sync-now`, `interval`, `app` (3)

| Test | What it proves |
|---|---|
| **`red_team_a_setting_never_erases_a_pause_it_cannot_read`** | Over a control file that cannot be read, `interval` and `sync-now` refuse and leave it as it is: starting from the default would write "not paused" over the pause it holds (a tray's "Sync every" resuming a node paused on a metered link). `status --brief` says `unknown`, not `healthy`. `resume` rewrites it. Sabotaged (any command rewrites; `healthy`): red. |
| `a_paused_node_says_paused_and_a_hung_one_still_says_stale` | `itsanas pause` turns the tray's word to `paused`; a paused daemon silent for three intervals is still `stale`, or a pause would hide a dead daemon behind a calm icon. `resume` asks for a round at once, and `sync-now` with no daemon running refuses rather than saying it was asked. |
| `a_timed_pause_shows_paused_only_while_it_holds` | Status --brief, which every tray reads, says paused only while the pause holds, so an expired timed pause never shows a blue icon over a node that is syncing again. |

## `syncing` — `serve`, `daemon`, `sync` and `peer` (4)

| Test | What it proves |
|---|---|
| **`red_team_what_a_sync_pulled_lands_in_the_folder`** | `itsanas sync` by hand fetched into the store and left the synced folder empty until an `itsanas scan` no guide names (found by a persona run of FIRST-STEPS, HANDOVER §8 q). A file put in the store as a pull would must be written out by `sync_folder`, which `sync` runs after its rounds. Sabotaged (it returns at once): red. |
| **`red_team_a_file_this_machine_lacks_is_fetched_from_the_account_with_no_peer_configured`** | `itsanas get` of a file this machine knows and has not downloaded dials what `sync` dials (`peer_targets`): `peer add` entries unpinned, the coordinator's list pinned, and, when the coordinator did not list them, the address book's machines pinned. It read only `config.peers` and said "there is no peer to fetch it from" on a laptop away from home whose machines were listed and in its book (§8 0v). Sabotaged (configured peers alone): red. |
| **`red_team_a_parked_machine_is_dialled_through_its_relay_and_pinned_or_not_at_all`** | A `relay:` address from the book is yielded only as `relay:<relay>@<where>` with the parked machine's key pinned, and dropped when the book cannot place the relay -- never dialled as a socket, never unpinned. Sabotaged (the address yielded as it is): red. |
| **`red_team_an_unpinned_relay_address_is_refused_not_dialled_as_a_socket`** | `connect_peer` given a relayed address and no device to pin refuses it before any socket (`UNPINNED_RELAY`), as the daemon does; it dialled `relay:...` as a host name (the open point of 0.1.8). Sabotaged (the arm deleted): red. `peer add` refuses a `relay:` address with the same words; **not tested** (it needs a node on disk, an Argon2id derivation). |

## `placing` — the measurement shown, and the daemon's share of placement (11)

| Test | What it proves |
| --- | --- |
| `a_device_with_weeks_of_history_reads_its_share_its_gap_and_its_window` | `status` prints "up N % (D days observed), longest absence H h, presumed lost after ..." from the ring. |
| **`red_team_a_device_seen_for_three_hours_gets_no_percentage`** | Short history prints "not enough history yet". |
| `a_long_gap_widens_the_window_up_to_thirteen_days` | The printed window follows `lost_after`. |
| `everyone_shows_the_measurement_and_no_queue` | In `everyone` the measurement lines print and the short-queue line does not. |
| `measured_shows_the_short_queue_and_the_census_slice` | In `measured`, "N chunks short of their target" and census progress print, and no warning when nothing is stuck. |
| **`red_team_a_network_that_cannot_reach_99_percent_says_so`** | §8 7d. Chunks the census found short on availability with nothing left to try print as a `warning` line saying those files may be unreadable while the other machines are off; `everyone` prints none. |
| **`red_team_an_own_device_known_only_by_its_claim_is_still_own`** | A device known only by a claim of the same account is own, so it is never placed. |
| `measured_fills_the_slot_and_runs_the_census_and_everyone_empties_it` | The shared `Placement` slot is filled per round and the census runs in `measured`; in `everyone` the slot is empty, unless a level for the hosts is chosen: `everyone` with a level places by measure and fills the slot, and asks the coordinator's measure of the hosts once, which `cheapest` never does. |
| `a_choice_made_on_a_phone_is_the_one_a_computer_places_by` | The account's choice, set on a phone and sent by one round, is what the computer reads, over its own configuration. Sabotaged (the configuration read alone): red. |
| **`red_team_a_failed_dial_counts_against_a_known_device_and_writes_nothing_for_a_stranger`** | Dial failures become `note_unreached` for known devices only. |
| `a_name_no_coordinator_would_take_is_not_sent` | `checkName` answers `valid:false` with the reason, without the protocol's prefix, for names a lookup would call free. |
| **`red_team_a_name_is_free_or_taken_as_the_coordinator_says_and_unknown_otherwise`** | `checkName` against a real coordinator: yes, no, and `unknown` for one that cannot be asked, which never reads as free. Sabotaged (`unknown` as `no`): red. |
| **`red_team_the_words_come_back_only_for_the_passphrase`** | `words` throws for a wrong passphrase; `changePassphrase` needs the current one and obeys the rule, and the old one stops opening. Sabotaged (an answer instead of a throw): red. |
| **`red_team_a_phone_that_logs_out_frees_its_slot_and_leaves_nothing_behind`** | `logout_into` against a real coordinator: withdrawn, departed, the home gone with no leftovers and no marker, the node released; a login at the same path gets another device id and enrols. Sabotaged twice (no `withdraw_self`: the slot is held for ever; the node not dropped: on Windows the open store refuses the rename): red. |
| **`red_team_an_unreachable_coordinator_still_logs_out_and_the_next_login_finishes_it`** | With the coordinator gone the node is still erased and the old id is written beside the home; a login that cannot reach it keeps the id, and one that can withdraws it and removes the file. Sabotaged twice (stopping when not withdrawn; dropping the id on any outcome): red. |
| **`red_team_a_withdrawal_waits_for_a_machine_of_its_own_account`** | Where a computer has two accounts, the one that opens first leaves the other's removed device on the list, and a machine of its own account withdraws it. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |
| `a_withdrawal_for_another_account_is_dropped_once_answered` | An id the coordinator refuses, because this login is another account's, is not asked again, and that device is not withdrawn. Sabotaged (a refusal read as no answer): red. |
| **`red_team_deleting_the_account_takes_its_own_name_typed`** | `deleteAccount`: an empty, a differently cased and another name send nothing and erase nothing; the account's own deletes it at a real coordinator and erases the phone. Sabotaged (no comparison): red. |
| `a_refused_deletion_erases_nothing` | A coordinator that cannot be reached is not a deletion: keys kept, node open. |
| `a_logout_of_a_home_not_open_erases_nothing` | A stale path erases no other home, and a closed node is not erased with no check. |
| `the_words_alone_decide_the_account` | `user_of`, what the owner checks compare, is the id the words derive. |
| **`red_team_the_phone_withdraws_only_a_listed_full_id_and_never_itself`** | `devices::withdraw` against a coordinator: an abbreviated id, an id that is no device of the account (the coordinator would file it as withdrawn for ever), another account's device and this phone itself are all refused with nothing withdrawn; the listed full id withdraws exactly that device. Sabotaged three ways (resolve a prefix against the listing; drop the self check in `coordinator::withdraw_device`, shared with the CLI; drop the listing check): red. |
| **`red_team_an_all_phone_account_at_the_limit_can_free_a_slot_from_the_phone`** | A full account of phones (`MAX_DEVICES_PER_ACCOUNT`) enrolled and never heard from again; one more, not enrolled, sees none of them. Joining answers `atCap` with all their full ids and words naming the screen, not a command; withdrawing one from the unenrolled phone works (what the refusal named counts as shown); joining again takes the slot. Sabotaged two ways (the refusal returned as an error; what it named not remembered): red. |
| **`red_team_a_list_the_coordinator_cut_short_is_not_called_complete`** | A full page of the coordinator's list may have more behind it, so it is not called complete. |
| **`red_team_a_device_withdrawn_elsewhere_is_not_offered_from_an_old_refusal`** | Found by `itsanas-redteam`: remembered ids were merged into a complete listing too, so a device withdrawn from another machine kept a Withdraw button. Refused at the limit, then one device withdrawn elsewhere and the phone enrolled by another path: the list is the coordinator's, the withdrawn device absent. Sabotaged by merging regardless: red. |
| **`red_team_ids_a_refusal_names_are_checked_against_the_signed_roster`** | The ids a device-limit refusal names are the coordinator's text, and a hostile coordinator can name any. Each is checked against this machine's roster, which the account signed: an id it knows withdrawn, before the refusal or after, gets no Withdraw button; one it holds no claim for is shown as named by the coordinator alone. Sabotaged (keeping revoked ids at the refusal; keeping them in the list; marking every id confirmed): red each. |
| **`red_team_a_refusal_naming_only_some_devices_says_so`** | Found by `itsanas-redteam`: an account above the limit (ten devices, enrolled with the bound off) is named only eight by the coordinator, "and 2 more"; the phone said "already has 8". It now answers `partial` and says the rest are named next time, guessing no count. Sabotaged by `partial = false`: red. |
| **`red_team_a_phone_that_joined_says_so_for_good`** | `register` writes the `registered` marker the command line writes, so `status` says enrolled and `ensure_enrolled` stays off the network. Sabotaged (no marker): red. |
| **`red_team_a_coordinator_wanting_an_invitation_asks_for_the_code`** | Against a coordinator admitting by invitation: `needsInvite` with nothing enrolled, `codeRefused` for a code it will not take, and an unreachable coordinator still throws. Sabotaged twice (the refusal thrown; everything read as an invitation): red. |
| `the_list_marks_this_phone_among_the_account_s_devices` | The devices screen's list: both devices of the account, this phone marked once, `complete` true when enrolled. |

# `itsanas-policy` — when to sync, and how much (34)

`src/lib.rs`. A decision table with an argument attached to every row, and no
dependency on anything — so the phone, the Mac shell and `itsanas daemon` reach
the same schedule instead of each keeping its own number. The daemon is what
uses it today: `itsanas daemon` prints the interval, the scope and the reason.

## `plan` — when to sync (19)

| Test | What it proves |
| --- | --- |
| **`every_combination_produces_a_plan_with_a_reason`** | Totality, for auto, a minute and a day chosen (`Settings::every`) too. A sync tool that silently does nothing in some unconsidered corner is the failure this crate exists to prevent, and "silently" is the operative word: every state has to be explainable to the person looking at it. It walks `Network::ALL`, `Power::ALL` and `Attention::ALL` rather than lists written out here, because the list written out here is the one somebody forgets — it went on checking two `Attention` variants after a third was added, and passed. |
| **`a_service_on_ethernet_does_not_inherit_a_phone_s_interval`** | The Pi in the cupboard is not a backgrounded app. Two hours is not a considered choice about ethernet; it is the smallest number that survives Android Doze, and applying it to a permanently-powered machine would make an edit take up to two hours to cross a household through a node that was awake the whole time. |
| **`a_service_on_a_metered_link_is_no_less_careful_than_a_phone`** | Being a service buys freedom from the *platform*, not from the data plan. A laptop tethered to a phone must not start uploading forty gigabytes because it is technically a daemon. |
| **`a_service_moves_no_content_when_the_battery_is_nearly_gone`** | Below the floor a service lists changes only, as a backgrounded app does: nothing about being a service makes the battery bigger. |
| **`switching_background_syncing_off_does_not_stop_a_daemon_somebody_started`** | That switch means "do not work unless I am looking at the app". Starting a daemon *is* the deliberate act it exists to require. A daemon silently doing nothing because of a phone setting is a support case nobody could diagnose. |
| **`nothing_is_moved_over_a_metered_connection_unless_it_was_asked_for`** | The row that decides whether somebody trusts this on their phone. A tool that silently spent a data allowance would be uninstalled once and remembered for years. |
| **`the_file_list_still_arrives_on_a_metered_connection`** | The other half: knowing *what* changed is kilobytes and always happens. Metadata and content are separate purchases. |
| `allowing_metered_downloads_actually_allows_them` | Somebody with an unlimited plan who says so is believed. |
| **`red_team_a_low_battery_slows_background_work_to_changes_and_never_stops_a_person`** | Below its floor, unwatched, a phone checks for changes every two hours (`LOW_BATTERY`) and moves no content, rather than stopping (Nicolas, 2026-11-11); somebody watching is never refused. Sabotaged (the row back to nothing, or to everything): red. |
| **`the_button_works_even_when_the_schedule_would_not`** | A button that does nothing teaches people the application is broken. Neither a low battery nor a metered connection overrides a deliberate act; only having no network does. |
| `an_open_application_on_free_wifi_syncs_almost_live` | The case everybody judges the product on. |
| `a_chosen_interval_sets_the_free_background_pace` | The pace chosen on the slider (`Settings::every`: 1 min, 10 min, 6 h) is the pace of a backgrounded phone and of a service on a free link, and the sentence says "at the pace you chose"; auto keeps the policy's own (`BACKGROUND_FREE`, a quarter of an hour) and says nothing of a choice; charging, hosting takes the choice too. Sabotaged (the choice ignored): red. |
| **`red_team_a_chosen_interval_never_beats_the_metered_once_a_day`** | On a metered link, backgrounded or a service, with or without downloads allowed, a choice of a minute, an hour or a day is still once a day (`BACKGROUND_METERED`), and the sentence does not claim the choice. Sabotaged (the metered rows take the choice): red. |
| **`red_team_a_low_battery_on_a_metered_link_checks_once_a_day`** | Below the floor on a metered link, unwatched, the pace is once a day (`BACKGROUND_METERED`), by default and with a minute chosen; `guard` says the same, and nothing when watched. Before, the low-battery row came first and checked every two hours. Sabotaged (a low battery held to its own guard whatever the link): red. |
| **`red_team_a_chosen_interval_never_beats_a_low_battery`** | Below its floor, unwatched, a choice of a minute or a quarter of an hour is still every two hours (`LOW_BATTERY`); a choice of a day is kept. Sabotaged (the low-battery row takes the choice): red. |
| `a_person_watching_is_not_slowed_by_a_long_choice` | A choice of a day leaves the open application at `WATCHING`, on a free link and a metered one: the slider is for when nobody watches. |
| `no_network_means_no_plan_and_no_button` | The one state where there is nothing to honour. |
| `switching_background_syncing_off_leaves_the_foreground_alone` | The setting is about the background, and only the background. |
| **`background_intervals_sit_above_every_platform_floor`** | Every mobile platform imposes a fifteen-minute floor on periodic background work. An interval below it is not a schedule, it is a number the operating system ignores. |
| **`a_day_of_metered_checking_is_not_measurable_on_a_data_plan`** | The arithmetic behind the once-a-day metadata round, so the claim in the module documentation is checked rather than asserted. |

## `private` — private folders, from the command and the page (7)

| Test | What it proves |
| --- | --- |
| **`red_team_a_file_goes_into_a_private_folder_and_comes_out_as_it_was`** | In, seen, renamed, trashed, restored, out: the content is the same, and the account shows no name of it meanwhile. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_name_too_long_to_seal_is_refused_before_anything_is_removed`** | One name that does not fit stops the whole move before a file is sealed or deleted. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_program_that_asks_cannot_change_a_folder_it_did_not_open`** | With the account open and not the folder, nothing of it is changed, and none of its doors reads or writes another file of the account. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_password_changed_is_the_only_one`** | After a change the old password opens the folder no more, and what is in it is as it was. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_folder_open_elsewhere_does_not_bring_the_old_password_back`** | A folder open here while its password is changed elsewhere refuses a new title or another state, and the new password stays the only one. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_what_stays_in_clear_is_said_before_a_file_goes_in`** | A file going into a private folder is refused, until told anyway, while the same content is under another name or in a folder another account reads; both are named. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_what_a_file_was_is_given_to_nobody_and_can_be_destroyed`** | Once a file is private, no machine of the account and no host gives its old chunks to anybody, and `itsanas private destroy` leaves none of their bytes. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_a_photo_that_goes_private_leaves_the_albums_too`** | A photo that goes into a private folder is in no shared album any more. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_typing_every_code_in_a_search_takes_a_year`** | Typed one after the other in a search set to Private, 84 passwords are tried in three days, and five are free again the next day. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_opening_one_folder_gives_back_no_try_of_another`** | A password that opens a folder gives back its own try and none before it, nor one another window made meanwhile. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_a_file_renamed_as_another_gets_a_name_of_its_own`** | A file given the name of another gets a number, whatever the case; its own name written otherwise is free. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_file_renamed_apart_leaves_the_folder_whole`** | A file two machines renamed apart, moved out once, is in the folder under neither name. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_two_folders_of_one_title_are_told_apart_by_their_number`** | A command that names one of two folders of one title does nothing and says their numbers. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| `a_file_put_in_a_folder_is_waited_for` | What seals a whole file is waited for longer than an ordinary question. |
| **`red_team_a_hidden_folder_opens_by_its_password_typed_in_a_search`** | Typed in a search, the password of a hidden folder opens it; anything else gets the same empty answer, a password of a folder that is shown too. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| **`red_team_a_search_is_no_way_to_guess_a_password`** | On Private, the sixth password that opens nothing waits, the right one included, and as long with no hidden folder; the same one again costs no try. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |
| `a_password_typed_slowly_is_one_try` | A password tried at each pause of the typing is one try, not one for each beginning. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_two_hidden_folders_with_one_password_open_together`** | A second hidden folder with the password of another is made without a word, and both open. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_closing_the_account_closes_its_private_folders_and_search`** | Closed on a phone, an account leaves no private folder open and no search on Private for whoever signs in next, unless Private was asked to stay. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_a_folder_s_card_is_no_way_to_guess_its_password`** | After five wrong passwords of a shown folder, the right one waits too. |
| **`red_team_no_question_about_a_private_folder_is_written_with_its_secrets`** | Whatever was asked, no question written in the home holds a key, a name or a password, nor the words of a search. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |

## `private::tries` — how often a password is tried (2)

| Test | What it proves |
| --- | --- |
| **`red_team_a_search_for_files_never_tries_a_password`** | On Search, fifty searches try no password, ask the account nothing and count nothing. Sabotaged (`private-3-cli.json`): red. |
| `a_search_is_for_files_until_said_otherwise_and_again_after_the_session` | Private ends with the session, 15 minutes without use, or stays when that was asked; back on Search there is nothing to stay on. Sabotaged (`private-3-cli.json`): red. |
| **`red_team_wrong_passwords_of_a_folder_wait_longer_and_longer`** | Five wrong passwords cost nothing, each after them doubles the wait up to an hour, kept when the program is started again. Sabotaged (`scripts/sabotage/private-3-cli.json`): red. |

## `keeping` — what a device holds when it cannot hold everything (9)

`src/keeping.rs`. A budget bounds the *quantity*; this decides the *choice*.
Pure, so the reasoning can be argued with in a test instead of observed on a
phone, and deterministic, so two rounds never disagree and spend a data plan
swapping the same two files back and forth.

| Test | What it proves |
| --- | --- |
| **`the_budget_keeps_what_was_asked_for_not_what_arrived_first`** | The defect the module exists for. The listing is deliberately given oldest-first, which is the order a log replays in: an implementation that kept whatever arrived first would keep the file from six years ago. That is what shipped before this, and "keep two gigabytes" meant "keep the first two gigabytes the log mentions". |
| **`a_file_too_large_for_the_room_left_does_not_starve_the_rest`** | The boundary that decides whether the setting is usable. A phone whose account starts with a film must still get the documents behind it, and "stop at the first thing that does not fit" is the obvious implementation that would not. |
| **`the_answer_does_not_depend_on_the_order_the_files_were_listed_in`** | Stability is the anti-thrashing property. Every file in the fixture shares a date, because ties on the sort key are where an unstable implementation shows itself — and two devices that disagree about what matters most is the churn this prevents. |
| **`what_is_here_and_not_wanted_is_offered_up_and_what_is_wanted_is_fetched`** | Both directions come from one decision. Computing them separately is how a device comes to release a file it is about to fetch again. |
| `a_filter_matches_a_directory_and_not_a_name_that_merely_starts_the_same` | `Photos` must not match `Photos-old/x`. A filter that silently matches more than it names is how a phone fills with the wrong gigabytes. |
| `no_budget_and_no_filter_keeps_everything` | The laptop case, and the one that must not change. |
| `smallest_first_keeps_the_most_files_and_oldest_first_keeps_the_archive` | Same account, same budget, three orders, three different answers — which is the point. A device that ignored the setting would give the same answer to all three. |
| `an_empty_choice_asks_for_nothing` | No work invented from an empty listing. |
| `what_is_always_here_is_kept_before_anything_the_limit_chooses` | What a person asked to have here always comes first, over the budget and outside `--only`, and the rest fills what is left. Sabotaged (`scripts/sabotage/always.json`): red. |

# `itsanas-node` — a node on disk (403)

`src/`. Keystore, configuration, and the one sync round that honours what a
device was told to keep. It lived inside the command-line binary until the
Android shell needed exactly the same things: two implementations of the
passphrase handling is one too many.

## `keeping::tests::private` — private files on a device short of room (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_private_file_does_not_keep_a_limited_phone_asking`** | A private file is neither fetched by itself nor kept once others have it, and the round that saw it does not read the whole log again. Sabotaged (`scripts/sabotage/private-4-elsewhere.json`): red. |

## `sharing::notes` — what a machine noted of its shares (4)

`src/sharing/notes.rs`: offers to answer, the state of each share, the yes to many deletes. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| `what_was_heard_is_read_back_and_a_damaged_line_is_left_out` | Offers and states come back from the file as they were, whatever else is in it. |
| **`red_team_offers_without_end_are_not_kept_and_replace_nobody_elses`** | One account keeps a few offers waiting at most, all of them together too, and an offer under the id of another's changes nothing of it. Sabotaged (none counted): red. |
| **`red_team_a_yes_to_many_deletes_is_used_once_and_ages`** | A yes is for one share, one time, within a day. |
| `an_account_is_asked_for_a_week_and_once` | `itsanas share from NAME` asks for a week, and naming it twice asks once. |

## `sharing::moving` — what moves between two accounts, and what waits (`sharing/tests/`) (13)

`src/sharing/tests/moving.rs`, two nodes that answer each other in memory as the service does. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| `what_one_account_does_in_the_folder_the_other_has` | Edits, deletes, renames and what comes out of the trash, both ways; a session with nothing new writes nothing. |
| `a_file_both_edited_is_two_files_the_same_for_both` | Both are kept, under the same two names in both accounts. |
| **`red_team_a_folder_given_to_read_takes_nothing_back_and_yields_the_name`** | Nothing the reader wrote reaches the giver, whose file keeps its name while the reader's is kept beside. Sabotaged (the giver takes too): red. |
| **`red_team_nothing_moves_before_a_yes_nor_after_a_stop`** | Not a file and not a path before the other accepted; a stop on either side is heard by the other, and both keep their files. |
| **`red_team_an_offer_under_a_name_that_is_not_its_account_is_not_shown`** | An account that offers a folder under another's name is not shown: the name is looked up. Sabotaged (believed): red. |
| **`red_team_many_deletes_at_once_wait_for_a_yes`** | A folder emptied there at once empties nothing here before a yes; new files still come. Sabotaged (none counted): red. |
| **`red_team_a_small_folder_moved_away_there_is_not_emptied_here`** | Two files that are the whole folder, gone together, wait too. Sabotaged (only the count looked at): red. |
| **`red_team_a_machine_still_reading_its_log_takes_and_gives_nothing`** | A restored machine whose log is still coming neither lists nor takes. Sabotaged (not asked): red. |
| **`red_team_a_file_cut_on_its_way_goes_on_from_there`** | Cut twice, a file asks again for the piece under way only, and nothing of it is left on the disk once written. Sabotaged (begun again): red. |
| **`red_team_pieces_received_outlast_a_machine_that_lacks_the_file`** | Between two sessions with the machine that has a film, one that let its content go and one that has not heard of it answer: no piece is asked for twice. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_a_folder_is_up_to_date_only_once_every_file_came`** | A file on no machine met keeps the folder from being up to date, also after a machine that has not heard of it; it is once the file came, or was deleted there. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_no_round_is_hurried_while_nothing_can_come`** | A machine that lacks the file, reads its own log, or sends a file wrong is met again at the ordinary round; a session cut while bytes came goes on soon. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_one_bad_file_of_the_other_side_costs_no_other`** | A file the other side cannot read lets the ones after it come, and one it sends wrong leaves the pieces of another where they are. Sabotaged (`scripts/sabotage/audit-4-photos.json`): red. |
| **`red_team_one_session_does_not_take_a_whole_library`** | The bytes of a session are bounded, it says there are more, and the next ones bring them. |
| **`red_team_a_file_with_no_room_for_it_is_not_fetched`** | Not a byte of it comes, the machine says which file, and it comes once there is room. Sabotaged (found out at the write): red. |
| **`red_team_a_delete_the_trash_cannot_name_stops_no_other`** | A delete of a file whose name leaves no place for the entry of the trash is left out, and the deletes after it and the next folders are done. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |
| **`red_team_a_folder_shared_again_does_not_replay_the_deletes_made_apart`** | A file one side deleted while the folder was not shared comes back to them when it is shared again, and a delete made from then on is one for both. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |

## `sharing::bounds` — what the other account cannot widen, and what a session does at most (`sharing/tests/`) (5)

`src/sharing/tests/bounds.rs`. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_giver_cannot_widen_what_was_accepted`** | A folder accepted to read only stays so whatever the giver says next, and what was put in it here is not read; a taker whose machine says that it may write writes nothing at the giver's; less is followed. Sabotaged (the giver followed; a folder given to read taken back from): red. |
| **`red_team_an_offer_keeps_its_name_and_a_session_looks_up_one`** | A known offer keeps the name and the rights a person was shown; of two hundred names one is looked up, none after a no for a while, none past the time of the session. Sabotaged (each of the four): red. |
| **`red_team_an_offer_withdrawn_goes_for_every_machine_and_only_by_who_made_it`** | An offer told by another machine of the account goes from it when its maker says it ended, to whichever machine hears so; another account that says so changes nothing. Sabotaged (`scripts/sabotage/recover-37.json`): red. |
| **`red_team_deletes_are_judged_by_how_many_they_all_are`** | Three times more deletes than a session takes files are counted whole before one goes, and a yes to thirty does not cover thirty-one. Sabotaged (those of one session counted; any yes enough): red. |
| **`red_team_no_delete_before_the_whole_list_was_read`** | A list whose end did not come in time deletes nothing. Sabotaged (what was read done): red. |

## `sharing::disk` — what comes meets a synced folder (`sharing/tests/`) (2)

`src/sharing/tests/disk.rs`, with the folder engine on a real disk.

| Test | What it proves |
|---|---|
| **`red_team_two_names_that_differ_by_case_both_stay`** | `IMG.JPG` and `img.jpg` of the other account, on a disk that may keep one of them: both stay in both accounts through three exchanges. |
| **`red_team_an_edit_on_the_disk_not_read_yet_survives_what_comes`** | A file edited on the disk, not read yet when a newer one comes: both contents are in both accounts after. |

## `sharing::attacks` — what another account tries (`sharing/tests/`) (5)

`src/sharing/tests/attacks.rs`. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_only_the_other_side_of_a_share_that_stands_reads_and_only_the_folder`** | A third account with the share's id, a path outside the folder, the hash of a file outside it, a share stopped a moment ago, a folder only given to read: each gets the same refusal. Sabotaged (the account not looked at; a stopped share served): red. |
| **`red_team_a_device_unconfirmed_or_withdrawn_is_told_nothing`** | A device with a claim nobody confirmed, and one its account withdrew, read nothing. Sabotaged (any account that calls): red. |
| **`red_team_a_yes_about_a_device_is_asked_again_before_it_reads_on`** | Withdrawn while the host holds an answer about it, a device reads nothing once that answer is five minutes old; with the coordinator out of reach it is asked once, and the answer lasts its two hours. Sabotaged (the answer held to): red. |
| **`red_team_a_peer_that_lies_about_a_file_gets_none_of_it_written`** | Other bytes, too many, pieces without end, a list that goes round: nothing is written, no more is kept on the way than the size said, the session ends, and an honest one after it finishes. Sabotaged (more bytes than said taken; the order of a list not looked at): red. |
| **`red_team_a_row_whose_path_is_not_in_the_folder_writes_nothing`** | Rows that name a way out of the folder or the account's own files, or whose letters turn the writing around to hide an extension, write nothing. |
| `what_is_told_of_an_often_edited_file_is_bounded` | The longest past told is one a peer reads. |

## `sharing::invited` — the secret of an invitation, shown (`sharing/tests/`) (6)

`src/sharing/tests/invited.rs`. Plan `scripts/sabotage/invite-36.json`.

| Test | What it proves |
|---|---|
| **`red_team_an_invitation_gives_its_room_once_and_says_no_the_same_way_to_all`** | A message forwarded to a group: the first account has the room, as often as it asks; the next, one past its end, one that shows what was taken back and one that guesses are told the same no. Sabotaged (`scripts/sabotage/invite-36.json`: one use not looked at; its end not looked at): red. |
| **`red_team_room_ended_is_not_given_again_by_the_invitation_that_gave_it`** | Room ended by the name of the account is not given back by the message it came from, and the most ever given is remembered. Sabotaged (`scripts/sabotage/invite-36.json`: the invitation left open): red. |
| **`red_team_two_accounts_that_use_one_invitation_apart_end_with_one_of_them_everywhere`** | Used at two machines of the inviter that did not see each other: once they met, one account has the room, the same on both. Sabotaged (`scripts/sabotage/invite-36.json`: both keep it): red. |
| **`red_team_guessing_at_an_invitation_stops_being_looked_at`** | After ten wrong secrets an account is not looked at, even with the right one, and no other account is kept waiting by it. Sabotaged (`scripts/sabotage/invite-36.json`: a bound a hundred times higher): red. |
| **`red_team_a_device_nobody_confirmed_uses_no_invitation`** | A device whose claim nobody confirmed shows the right secret: it is told what a stranger is, and the room waits; once confirmed, it has it. Sabotaged (`scripts/sabotage/invite-36.json`: the claim presented is enough): red. |
| `somebody_whose_name_is_not_confirmed_is_shown_by_their_code` | Who joined is said by the code of the account when the coordinator cannot say the name is theirs, and once. Sabotaged (`scripts/sabotage/invite-36.json`: the name shown taken at its word): red. |

## `invited::text` — an invitation as a link (`invited/`) (3)

`src/invited/text.rs`. Plan `scripts/sabotage/invite-36.json`.

| Test | What it proves |
|---|---|
| `an_invitation_is_read_back_from_its_link` | The link of an invitation is under 420 letters and reads back whole, with and without a code and room. |
| **`red_team_an_invitation_survives_what_messaging_programs_do_to_it`** | Broken in lines, quoted, with characters of no width, in small letters or capitals, words before and after: the same invitation. Sabotaged (`scripts/sabotage/invite-36.json`: read up to the first character that is no letter): red. |
| **`red_team_a_damaged_or_hostile_link_is_refused_and_never_read_as_another`** | Cut at any letter, any one letter changed, an endless one, a newer version, a name or an address no coordinator would take: refused, and the text says whether to copy again or to update. Sabotaged (`scripts/sabotage/invite-36.json`: the sum not checked): red. |

## `sharing::drawn` — two accounts, five machines, at random (`sharing/tests/`) (1)

`src/sharing/tests/drawn.rs`. `ITSANAS_SHARED_SEEDS="0..100 60"` runs more of them than CI does. Plan `scripts/sabotage/shared-folders.json`.

| Test | What it proves |
|---|---|
| **`red_team_whatever_two_accounts_do_they_end_with_the_same_folder_and_no_edit_lost`** | Edits, deletes, renames, files put back, machines away and one lost and replaced, met in any order, two accounts or three on the one folder: every machine ends with the same folder, no edit nobody replaced is missing, and further meetings write nothing. Sabotaged (own versions stamped; conflicts of one account not settled): red. |

## `listed` — the account's machines as the coordinator last listed them (1)

`src/node/listed.rs`. Kept on each round that reaches the coordinator, so the
holdings view shows what each machine pledges without dialling anyone.

| Test | What it proves |
|---|---|
| **`red_team_the_listed_machines_read_back_without_their_addresses`** | Each machine's id, pledge and silence read back as written, and the file never holds the address the coordinator gave: the view needs no address, and a file in the node's home is copied into reports. Sabotaged (the address written): red. |

## `coordinator` — publishing an address, and whose deletion a host believes (2)

Found on a real coordinator, on the Freebox VM, the first time a member
registered with one: `itsanas register` printed `announced 0.0.0.0:9797`. That
is the default listen address and the right default — accept from every
interface — but it is not somewhere a peer can dial, and nothing checked. The
comment above the call says a device nobody can reach has not really joined
anything.

## `measure` — what this machine declares, and what the coordinator's probes found of its hosts (1)

`src/coordinator/measure.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_the_coordinators_answer_measures_only_what_was_probed_and_asked`** | A row with a declaration and no probe is not kept; a bound above what the counts support is cut to the bound recomputed from them (50 of 50 gives 928, though the coordinator said 1000); a device nobody asked about is dropped. Sabotage (a row with no probe kept at its declared level): red. |

## `account` — joining, leaving, and whose deletion a host believes (1)

`src/coordinator/account.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_coordinator_cannot_make_a_host_drop_an_account_that_never_asked`** | A host frees an account's data only on a deletion the account itself signed, and only for an account it asked about: a forged tombstone (another key's signature over the victim's id) and an unasked one are ignored. Sabotaged (signature not checked): red. |

## `claims` — withdrawals, and asking about other accounts' devices (2)

`src/coordinator/claims.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_refusal_is_no_answer_rather_than_not_enrolled`** | §8 1c (ii), found by the redteam agent: a `Refused` reply to `Standing` (a rate limit, a caller not served) was read as "not enrolled" and ended every fresh confirmation at once. Only a `Standing` reply is about the device; a refusal is no answer. Sabotaged by mapping `Refused` to `Unenrolled`. |
| **`red_team_an_unpinned_coordinator_is_not_asked_about_other_accounts`** | `pinned` is false without the coordinator's device id configured: unpinned, whoever is on the path answers "live" by echoing the presented claim. That `standing` and the asker consult it is proved in `tests/withdrawals.rs`. |

## `escrow` — the recovery container (2)

`src/coordinator/escrow.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_older_coordinators_missing_costs_the_client_what_a_wrong_passphrase_does`** | A coordinator older than the decoys answers `Missing` at once for a name with nothing. The client opens a decoy of its own, so that answer reads like a wrong passphrase and takes at least half its time. Sabotaged (the client stops at `Missing`): red. |

## `ipv6` — which global IPv6 address is announced (5)

`src/coordinator/ipv6.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_node_with_an_opened_port_and_ipv6_offers_both_and_every_one_is_dialable`** | A port opened by UPnP or NAT-PMP and a global IPv6 address make one list, both resolvable by a dialler, within the signed presence's 255 bytes, on Windows too since 2026-10-30; announced from the release after `ANNOUNCE_LISTS` is turned on. Sabotaged (IPv6 not appended): red. |
| **`red_team_a_home_node_announces_its_global_ipv6_not_its_private_ipv4`** | With no `announce` and no port opened by UPnP, a node behind a home NAT announces its global IPv6 address rather than the private IPv4 only its LAN can dial, on Windows too since 2026-10-30; a public IPv4 address stays; link-local, unique-local, documentation and loopback addresses are never taken for global. Sabotaged (preference off): red. |
| **`red_team_a_temporary_ipv6_address_is_replaced_by_the_stable_one_beside_it`** | A deprecated (temporary) IPv6 address is not published when a stable one sits beside it. Sabotaged by ignoring the deprecated flag. |
| **`red_team_a_rotated_temporary_ipv6_does_not_move_the_announced_address`** | macOS and Windows have no `/proc/net/if_inet6`: `sticky_ipv6` keeps the address announced last while it is still this machine's (a socket binds to it) and on the /64 of the kernel's choice, so the kernel's new temporary address does not republish the machine every day; one the machine dropped, or one on a renumbered prefix (still assigned, deprecated), gives way. Then the wiring `global_ipv6` goes through (`announced_ipv6`), two rounds in a row on one `Mutex`: the second keeps what the first announced, and where Linux's table is there its answer stands as before. Sabotaged (`chosen` returned): red; (still-assigned ignored): red; (/64 comparison dropped): red; (`*last = Some(address)` dropped): red; (not sticky without the table): red; (sticky with the table too): red. Not measured: that Windows still accepts a connection on a deprecated temporary address. |
| `an_address_this_machine_holds_binds_and_one_it_does_not_never_does` | `holds_ipv6`, what `sticky_ipv6` asks: a documentation address (`2001:db8::1`) is never this machine's, `::1` is where the kernel has IPv6. Sabotaged (always true): red; (always false): red. |

## `lookup` — where an account's devices are, checked (4)

`src/coordinator/lookup.rs`.

| Test | What it proves |
| --- | --- |
| **`an_address_that_only_its_own_lan_can_dial_is_tried_last`** | The scenario the whole step is for: the laptop is at a friend's house and the coordinator hands it the account's machines, three of them on `192.168.1.x` at home. Dialling those first spends the round's budget and its connection timeouts on addresses that cannot answer — and from a network using the same private range they reach a *stranger's* machine, refused only because the device id is pinned. Addresses reachable from anywhere sort first, by the receiver's own judgement and never by a claim in the presence. |
| **`red_team_a_presence_its_device_did_not_sign_is_dropped`** | §8 0o phase 2b.1. A coordinator relays presences and does not make them: an address changed after the Pi signed it, and a presence signed by another key with the Pi's id on top, are both dropped and counted, and the genuine one -- dated 1970, as a Pi with no real-time clock dates it -- is kept. The check is who signed, never when. Sabotaged by keeping everything. |
| **`red_team_a_coordinator_cannot_pass_off_another_accounts_machine_as_yours`** | §8 0o phase 2b.3. The client's check on `ClaimedPeers` (`verified_claimed`): another account's genuine machine, listed under this one, is dropped and counted, and this account's own is kept. Sabotaged by checking only the presence's signature. |
| `the_private_ranges_a_home_actually_uses_are_all_recognised` | RFC1918, loopback, link-local, carrier-grade NAT (which is what a mobile network and an overlay VPN hand out) and IPv6 unique-local and link-local. Publishing any of them tells members elsewhere to dial a machine inside somebody else's network. |

## `publishing` — the address published (11)

`src/coordinator/publishing.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_address_on_a_virtual_adapter_is_not_published`** | Hand test, 2026-10-22: a laptop with VMware's two host networks, WSL's switch and Tailscale publishes its Wi-Fi address whichever of them the route to the coordinator leaves by (`on_a_real_adapter`, applied to `address_now` and to the published address alike, so the two keep agreeing); a real adapter's address stands, and a machine with only virtual adapters keeps its own. Sabotaged (virtual address kept): red. |
| **`red_team_an_external_switch_or_a_cgnat_card_keeps_its_routed_address`** | Red team, 2026-10-23: `[("vEthernet (External)", 192.168.1.5), ("Wi-Fi", 10.9.8.7)]` routed by 192.168.1.5 publishes 192.168.1.5 -- a Hyper-V external switch carries the LAN address -- and a 100.64/10 address on a card named "Wi-Fi" is carrier-grade NAT and stays. The routed adapter is judged by its name (`LocalNets::is_virtual`). Sabotaged (judged by address too): red. |
| **`an_unspecified_listen_address_is_not_what_gets_published`** | The address published is the local end of the connection that just reached the coordinator, not `0.0.0.0`. Of this machine's addresses it is the one demonstrably able to talk to the coordinator. Still wrong behind NAT, where only the coordinator can see the address a peer needs; that is a protocol change and is written down in `coordinator/publishing.rs`. |
| **`the_published_port_is_the_listening_one_not_the_one_dialled_from`** | The local end carries an *ephemeral* source port. Taking the port along with the address would publish somewhere nothing listens — a failure that arrives later, elsewhere, and looks like a network fault. |
| `an_address_somebody_chose_is_left_alone` | Substitution happens only where the configuration said "anywhere". A specific address or a hostname is a decision, and overruling it would break the setups that were configured deliberately. |
| **`the_announced_port_is_not_replaced_by_the_listening_one`** | A port forward exists to map an outside port to a different inside one; `nas.example.org:9801 -> 192.168.1.11:9797` is the normal shape. Substituting the listening port would publish an address the router forwards nothing to, and the failure would read as the peer being offline. |
| **`a_configured_announce_is_published_instead_of_the_local_address`** | Without it a node behind a router publishes its address on the LAN it is on, which is precisely what no machine in another house can use. |
| `a_machine_that_moves_still_publishes_where_it_is` | No `announce` is the right configuration for a laptop, and it must still publish something: announcing is also the heartbeat availability is counted from, so a node that stopped would be counted as gone. Through `publishable` with no IPv6, since the test machine's own global address would be taken over a private one. |
| **`red_team_what_is_published_with_no_router_port_is_what_the_probe_names`** | With no router port and no relay, the publication takes the global IPv6 address over a private IPv4 one, as the probe (`direct_address`) does; a machine at home with IPv6 had differed from itself every round and republished every round (found when Windows began preferring IPv6). Red before the fix; sabotaged (local address published as it was): red. |
| **`red_team_what_is_published_is_the_relay_or_the_list_not_only_the_port`** | 0.1.6 published only the router port; what is published is the relay or the list of addresses. Sabotaged by ignoring the relay. |
| **`red_team_a_machine_rebooted_into_1970_still_dates_its_presence_after_the_last`** | A machine whose clock restarts in 1970 still dates a presence after the last one it signed (`presence.last`). Sabotaged by trusting the clock alone. |

---

## `contact` — when the coordinator is dialled at all, and never this node for another device (9)

§8 0o phase 2a. A round used to dial the coordinator every time, 288
connections a day per node whatever happened. Now it publishes at start, when
its address changes, and hourly, and reads the account's devices on the
connection a publication opens -- and on one of its own only after a machine of
the account answered nowhere, two minutes after the last read and then with the
wait doubled up to the hour while it stays missing. Every instant is this machine's own; nothing
here reads a peer's clock or trusts the coordinator's order.

| Test | What it proves |
| --- | --- |
| **`a_machine_that_never_moves_dials_the_coordinator_once_an_hour`** | The number the step is justified by: 288 rounds of a Pi that never moves make 24 connections, 24 publications and 24 reads -- every read on a publication's connection, none on its own. |
| **`red_team_a_machine_that_found_everybody_by_broadcast_still_publishes`** | The Rodin finding of 2026-09-21 against the first rule ("dial when the round reached nobody"): a Pi that found the VM by broadcast never published, and a laptop elsewhere could not find it. The rule is not given who was reached; publishing at start and hourly are each sabotaged and each turns this red. |
| **`a_machine_that_changes_network_publishes_at_once`** | A laptop whose address changed publishes on the next round, not in an hour; an unchanged address inside the hour costs no connection; losing the route counts as a change. |
| **`a_machine_enrolled_after_this_one_started_is_dialled_within_the_hour`** | Why reads ride on every publication instead of waiting for a listed device to go missing: a machine enrolled after this one started is on no list, so it can never go missing. Eleven rounds make no connection, the hourly one reads, and the new machine is in the book. |
| **`red_team_a_machine_that_restarted_on_another_port_is_dialled_there_within_two_rounds`** | Hand test, 2026-10-22: a portable key registered at 9798, its daemon ran with `--listen` on 9811 and published that, and the laptop, which had read 9798, dialled it there until its hourly read. A machine of the account that answers at none of its addresses (`Contact::round_reached`) now makes the next round read again: at rounds of 60 s and of 300 s the key is reached on its new port by round 2, and once it answers no further read is asked before the hour. Sabotaged (no re-read after a miss; misses not recorded): red. |
| **`red_team_a_machine_that_stays_off_for_a_day_costs_about_thirty_reads_not_288`** | The bound on the rule above: a laptop shut for a day, at rounds of 30 s and of 300 s. The wait after a miss doubles at each read asked for while it is missing (2, 4, 8, 16, 32 minutes, capped at `PUBLISH_EVERY`), so the day costs 27 reads -- four extra, then the hourly one -- never two within `REREAD_AFTER_MISS`, and exactly 12 in the second half. A fixed two-minute wait made 288 and 720. Sabotaged (no doubling; doubling only on answered reads; no re-read): red. The cap at the hour is not separately verified: the publication's hourly read already bounds it. |
| **`red_team_a_coordinator_that_is_down_is_asked_with_the_same_back_off`** | The attempt counts, not the answer (`Contact::asked`): with the coordinator down, rounds every 30 s for 59.5 minutes ask at minutes 2, 6, 14 and 30, not 29 times. Sabotaged (no doubling; doubling only on answered reads; no re-read): red. |
| **`red_team_news_or_an_answer_puts_the_wait_after_a_miss_back_to_two_minutes`** | The resets: a read at minute 30 that lists a new address for the missing laptop brings the next read at 32, not 62; a laptop off for three hours that answers one round and goes missing again is read for within two minutes of that, not at the hour. Sabotaged (no reset on news; no reset on an answer): red. |

## `addresses` — the coordinator's list taken into the book (5)

`src/contact/addresses.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_coordinator_listing_a_new_port_every_read_buys_a_dial_a_read_at_most`** | Rodin's question on #322, made a test: a coordinator listing a new port for a machine that is off at every read. The first version reset the wait on any new address, and a day of 30 s rounds cost 948 dials for 324 reads (the ramp's 1, 2, 4 minutes after each). Now news allows one dial at the next round and the wait goes on doubling: at most one dial a read plus the wait's own, and under 500 a day. Sabotaged (news resets the wait): red. |
| **`red_team_a_coordinator_cannot_grow_the_address_book_without_bound`** | The coordinator still decides which presences it lists -- an older one unsigned, any of them stale. 65 536 devices in one answer leave `MAX_DEVICES` in the table; a thousand addresses for one device leave `MAX_ADDRESSES`. |
| **`red_team_addresses_that_never_worked_do_not_displace_one_that_did`** | Twenty stale addresses for the Pi, from a coordinator that lies or is only out of date, arrive after its LAN address answered: that address is still dialled first and the rest is capped. Order is this machine's record of success, never the list's. |
| **`red_team_a_coordinator_that_has_signed_cannot_talk_this_node_down_to_an_unsigned_list`** | §8 0o 2b.1, found by Rodin: a coordinator that hangs up on `SignedPeers`, as an older one does, would have the client fall back to `Peers`, whose addresses it can forge -- the signature check made advisory against the one party it checks. Once a coordinator has signed, `Due::accept_unsigned` stays false for every later hour. Sabotaged by leaving it true. |
| **`a_device_no_longer_listed_is_forgotten`** | A withdrawn or long-silent device leaves the book at the next read, so a round stops spending connect timeouts on it. |

## `book` — the address book on disk (10)

`src/contact/book.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_restart_does_not_reopen_the_downgrade`** | §8 0o 2b.2: 2b.1 remembered that the coordinator signs only in the process, so every daemon start re-opened the fallback to an unsigned list until the first read. A book saved after a signed read, loaded back, gives `accept_unsigned == false` on the first round. Sabotaged by not loading `signs`. |
| **`red_team_an_address_book_edited_to_hold_a_forged_presence_loses_it_on_load`** | `<home>/address-book` is editable by anything running as this user, and its addresses are dialled before the coordinator is asked anything. A file holding one genuine presence and one whose address was changed after signing, marked as having worked, loads the genuine one only and says `1 of 2` were dropped. Sabotaged by skipping `verify_origin` on load. |
| **`the_address_that_worked_is_still_first_after_a_restart`** | What the book is for: the address that answered, recorded in this machine's own unix seconds, is still dialled first after a save and a load; an unchanged book is not rewritten; and an address an older coordinator handed out unsigned is dialled but never written, so no load has to take it on trust. |
| **`red_team_a_clock_back_in_1970_does_not_rank_a_stale_address_first`** | Found by Rodin on 2026-09-29: success times are this machine's unix seconds, and a Pi with no real-time clock reads 1970 until NTP answers. An address that worked at 40 must outrank one that worked at 1.7·10⁹, or every round spends a connect timeout on yesterday's address. `Contact::worked` records a success as later than any already in the book. Sabotaged by recording the clock as read. |
| **`claimed_addresses_are_relayable_across_a_restart_and_nothing_else_is`** | §8 0o 2b.3: `Contact::relayable` returns the presences that came with this account's claim, and still does after a save and a load; an address read without a claim, or unsigned, is dialled and never relayed. Sabotaged by not writing the claim, and by not taking it from the read. |
| **`the_same_address_signed_again_later_keeps_the_later_signature`** | Found by Rodin on 2026-09-29 before 2b.3's relay: the book kept the first signature of an address and never the later ones, so the presence it would relay aged while the machine kept re-publishing, and a receiver could not tell it from a replay. Signatures at 100, 200, 150: 200 is kept. Sabotaged by keeping the first. |
| **`red_team_an_address_book_edited_to_hold_another_accounts_claim_does_not_relay_it`** | `<home>/address-book` is editable by anything running as this user. Another account's genuine claim on a listed machine, planted in the file, is dropped on load (`ClaimedPresence::verify_for` against this node's account) and said in the warning; the address stays dialled, never relayed. Sabotaged by skipping the check on load. |
| **`red_team_the_upgrade_does_not_reopen_the_downgrade`** | The book went from version 1 to 2 (claims). A version-1 file read as empty would forget that the coordinator signs, and the first round after the upgrade would accept an unsigned list. It is read as version 2 with no claims. Sabotaged by not recognising version 1. |
| **`a_damaged_address_book_is_an_empty_one_not_a_failed_start`** | Three bytes of garbage load as an empty book with a warning, and a missing file (a first start) as an empty book with none. The book is a cache the coordinator refills; it never stops a daemon. |

## `dialling` — which address of which device a round dials, in what order (10)

`src/contact/dialling.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_address_that_is_this_node_is_never_dialled_for_another_device`** | Hand test 2026-10-22, the laptop's `daemon.log`: `192.168.1.142:9797: unreachable (tls: expected to reach device 14dd30325b23 but 36f669090138 answered)` 376 times, one per round over four runs -- the USB key copied from the laptop had enrolled at the laptop's own address. `Contact::dialable` never returns an address `is_this_listener` calls this node: one of this machine's addresses (`LocalNets::holds`, loopback included) at this node's own port, every entry of a list, or the address it publishes (`announce`, the router's). The same machine at another port (a second account on the laptop) and a list with another machine in it are dialled. Sabotaged three times (the filter removed, the port ignored, the published address ignored): red each time. |
| **`red_team_a_private_address_of_another_house_is_not_dialled`** | Hand test, 2026-10-22: the laptop's house and a Mac's house were both 192.168.1.x, and each dialled the other's 192.168.1.x address from the coordinator at every round, to a connect timeout. `Contact::dialable`, which `dial_listed` dials from, drops an address whose every entry is RFC 1918 when local discovery is running and has not heard that machine; a public address, a list holding one, a name and a relay are kept, and so is everything when discovery is off, warming up, or heard the machine. Since the red-team pass of 2026-10-23 the gate opens one round in `PRIVATE_PROBE_EVERY` (6): over 24 rounds with nobody answering, the other house's addresses are dialled at rounds 0, 6, 12 and 18 only. Same public address as evidence of one LAN is not built: the coordinator does not record where a publication came from. Sabotaged (no gate; any private entry instead of every one; a probe at every round): red. |
| **`red_team_a_machine_on_another_vlan_is_still_dialled`** | Red team, 2026-10-23: the gate above also dropped a NAS at 10.0.2.5 on another VLAN, behind a VPN or a Wi-Fi that filters multicast, which discovery never hears and this machine reaches. It is dialled while discovery warms up (`heard_here` answers `None`), at rounds 6 and 12 after that, at every round once a probe reached it (`Contact::worked` marks it proven, in memory only), and back to the probes once it fails (`Contact::failed`, from `dial_listed`). Sabotaged (no probe; no proven door; `failed` not clearing it): red each time. |
| **`red_team_a_machine_that_stays_off_is_dialled_about_fifty_times_a_day_not_288`** | Fleet run 40478381966: the runner dialled the laptop's `test` node, shut at home, at every 30 s round -- 31 connect timeouts of 5 s and 31 refusals from the relay it had once parked on, in twenty minutes; 288 a day at the default round for every machine of the account that is off. A device that answered nowhere waits `QUIET_AFTER_MISS` (1 min), doubled at each miss, up to `QUIET_AT_MOST` (30 min) before `Contact::dialable` offers it again: at most 60 dials in a day at 30 s or 5 min rounds, and never more than 30 min plus a round between two, so every hour of its ring is still tried. Sabotaged (no wait; no cap): red. |
| **`red_team_a_machine_back_on_is_dialled_at_once`** | The way out of that wait: after an hour off, the laptop is offered at the next round when discovery hears it here, when the round reached it elsewhere (`round_reached`), when it answered at its address (`worked`), or when the coordinator lists an address the book did not hold; a read repeating the same address is no news and keeps the wait. Sabotaged (each of the four doors removed in turn): red each time. |
| **`red_team_a_machine_listed_at_more_addresses_than_the_book_keeps_still_waits`** | The Pi of 2026-12-17: a laptop off for days, listed at five addresses when the book keeps four, was dialled at all of them every round. An address pushed out as soon as it is added is no news now, and the wait doubles as for one address. Sabotaged (`fleet-logs.json`): red. |
| **`red_team_a_phone_that_listens_only_in_its_rounds_is_seldom_dialled_out_of_them`** | The fleet of 2026-12-18: a phone listens only in its rounds; each answer forgot its misses and each beacon stayed fresh three minutes, so the Pi dialled it, refused, three or four times after every round (40 in ten of them). An answer takes one step off the wait, and only a beacon heard after a miss ends it: 23. Sabotaged (`batch-2.json`, both halves): red. |
| **`red_team_a_miss_after_an_answer_waits_and_steady_answers_earn_the_wait_back`** | Red team of 2026-12-18: the first miss after an answer was counted in the round it was in, so it waited not at all; and the steps an answer kept were kept through weeks of answers, so one bad day later meant half an hour undialled. The first miss waits as the steps say, and each hour of answers earns one step back. Sabotaged (`batch-2.json`, both halves): red. |
| `a_machine_that_fails_at_three_addresses_in_one_round_missed_once` | A round's failures at a LAN address, a public one and a relay are one miss, not three: counted per address, the first wait was four minutes instead of one. Sabotaged (counted per address): red. |
| **`red_team_a_machine_toggling_every_round_cannot_hold_the_wait_at_two_minutes`** | Red team, 2026-10-23: both fall-backs are somebody else's word, and a machine answering one round in two while the coordinator lists a new port beside it at every read held the wait at two minutes: 719 reads in a day at a round every 30 s. `RESET_FLOOR` allows one fall-back per ten minutes, so at most three reads per ten minutes (the fall-back's, two and six minutes after it): N = 432 a day at 30 s rounds, and the 288 rounds of a day at five minutes. Measured: 312 and 143. Sabotaged (floor at zero): red. |

## `relay` — relays and introduced hosts (14)

`src/contact/relay.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_introduced_host_that_is_off_is_not_dialled_every_round`** | A host of another account the coordinator still names, off for a day of 30 s rounds: dialled between 48 and 60 times (a minute doubling to the half hour), not 2880. Sabotaged (`introduced_due` ignores the wait): red. |
| `an_introduced_host_that_answers_is_due_again_at_the_next_round` | A host with twenty misses in a row that answers in a round is due at the next one, not after the half hour. Sabotaged (`round_reached` keeps its wait): red. |
| **`red_team_a_relayed_presence_says_how_long_its_devices_log_is`** | With no coordinator, a sibling's relayed presence hands on how long the device signed its log; a row whose signature fails counts for nothing, and the heads are handed over once. Sabotaged (no relayed head kept): red. |
| **`red_team_a_relay_with_an_ipv4_address_comes_before_one_known_by_ipv6_only`** | `relay_choices` puts a relay known by IPv6 only after the others, within the account's own machines and within other accounts' hosts: parked on it, a node is still out of reach of every caller without IPv6. Own machines still come first, and a name, which may resolve to IPv4, is not sent last. Sabotaged (no sort of the own machines; the whole list sorted at once; a name ranked as IPv6 only): red each. |
| **`red_team_a_host_of_another_account_relays_only_after_the_accounts_own_machines`** | §8 0v. Hosts of other accounts the round reached and that proved themselves come after every machine of the account as relays, a host on a private address is never offered, and a quiet round does not drop a host (a day without proof does). Sabotaged (hosts first; hosts cleared every round): red. |
| **`red_team_a_relay_the_account_knows_is_dialled_at_the_books_address`** | §8 0v. A `relay:<id>@<at>` presence is dialled through the relay at the book's address when the relay is a machine of the account, whatever address the presence carries; a host of another account, in no book, is dialled at the carried address with its key pinned; an unknown relay with no address is not dialled; the relay chosen to park on is the first public, non-relay address. Sabotaged (private addresses allowed as relay): red. |
| **`a_newer_address_relayed_by_a_machine_of_the_account_joins_the_book`** | §8 0o 2b.3 (c), the point of the step: the Pi moved while the coordinator was down, a machine of the account that reached it says where, and `Contact::relayed` keeps the newer address -- behind the one that worked, and relayable onward. |
| **`red_team_a_peer_cannot_hand_out_a_presence_it_forged`** | A relayed row whose address was changed after its device signed it is refused and never reaches the book. Sabotaged by skipping `verify_for` in `relayed`. |
| **`red_team_a_relay_cannot_pass_off_another_accounts_machine_as_ours`** | Rodin's finding of 2026-09-29, closed on the relay: a listed device's presence, newer on every date, claimed by *another* account, is refused -- only the owner's signature can tell. Sabotaged by skipping `verify_for`. |
| **`red_team_a_relay_cannot_bring_back_a_machine_the_owner_withdrew`** | `verify_for` has no date, so a relay could replay a withdrawn machine's old, unrevoked claim. The coordinator's next read drops the device, and a relay never introduces a device the book does not hold. Sabotaged by letting `relayed` take an unknown device. |
| **`red_team_a_peer_cannot_strand_a_machine_at_an_address_it_left`** | A genuine but older presence (the device's own clock, compared only with itself) at an address the machine has left is refused, so the book does not dial it every round nor relay it onward. Sabotaged by dropping the presence-date check. |
| **`red_team_a_presence_from_a_clock_far_ahead_does_not_blind_the_relay`** | A device whose clock once read 2099 signed a genuine presence with that date; as "the latest" it made every later relayed address for it look older, for good. Dates past `MAX_CLOCK_SKEW` from now count for nothing: such a held presence is not the latest, and such a row is refused. Two sabotages (the filter on held presences; the refusal of rows), red both. |
| **`red_team_a_claim_older_than_the_one_held_is_refused`** | A claim the owner has since re-issued is not taken back from a relay. Sabotaged by dropping the claim-date check. |
| **`red_team_a_stranger_asking_for_the_accounts_presences_is_refused`** | `SharedBoard`, what the listener answers from, gives the account's rows only to a device the book holds with this account's claim, and never a machine its own row. Sabotaged by dropping the membership check. |

## `node` — identity on disk, and where its vault lives (4)

| Test | What it proves |
| --- | --- |
| **`red_team_the_sealed_secrets_keep_their_bytes`** | The plaintext a node seals its master secret and device seed in is pinned: a change is a node that can no longer open its own account after an upgrade (§8 17). Sabotaged (the two fields swapped): red. |
| `the_coordinators_decoy_has_the_shape_of_a_real_recovery_container` | The coordinator shapes its decoys from `RECOVERY_PAYLOAD_LEN` and the recommended Argon2id cost, which it cannot read off a real container; a real one, sealed by `recovery_container`, the one function `set_escrow` seals with, has the same length and header. Without this, a node that sealed more, or at another cost, would make every real container stand out. Sabotaged (65 bytes; another Argon2id cost in `recovery_container`): red each. |
| **`red_team_the_address_book_keeps_its_bytes`** | Both versions of `<home>/address-book` are pinned, the current one and `BookFileV1`, which every upgrade from before claims still reads: #435 cost every laptop its book, found by chance in a log (§8 17). Sabotaged (`BookEntry`'s `worked` and `claim` reordered): red. |
| **`the_phrase_does_not_leak_through_debug`** | The single most likely way for a phrase to escape is a stray `dbg!` or a derived `Debug`. |
| **`red_team_printing_a_node_does_not_print_the_master_secret`** | `Node` derived `Debug`, and `secrets` holds the plaintext encoding of the master secret and the device seed. `Zeroizing` protects the memory's lifetime, not its formatting: its own `Debug` forwards to `Vec<u8>`, which prints every byte. Nothing formatted a `Node`, so this was a loaded gun rather than a shot fired — one `tracing::debug!(?node)` from the whole account in a journal. Every other secret-bearing type here has a hand-written redacting `Debug` for exactly this reason; this was the one that derived, **directly above the comment naming "a struct derive that includes it" as the way this material escapes**. Asserts on any eight-byte run of the secret, not on a field name. |

## `identity` — the keys read while the daemon holds the store (3)

`src/node/identity.rs`.

| Test | What it proves |
| --- | --- |
| **`the_keys_can_be_read_while_the_store_is_held_by_another_process`** | Only one process may hold a node's store, and the daemon holds it on every machine that is working — so anything that opened a `Node` refused to run on exactly the machines somebody asks about, including `doctor`, which is what a person runs *because* something is wrong. Stopping the daemon to ask then changes the answer: a node that is not running is not listening, so "can anybody reach me" comes back no, for a reason that is the asking. `Identity::open` reads the keystore and the config, neither of which is locked. |
| **`red_team_the_24_words_come_back_from_the_keystore_and_its_passphrase_only`** | Hand test, 2026-10-22: the sheet with the test account's 24 words was lost while the laptop still had the account and its passphrase. The keystore holds the master secret, and the words are that secret in another encoding, so `itsanas words` gives them back: the same words, while the daemon holds the store, and nothing for a wrong passphrase. Fails when the words are derived from the device seed instead of the master secret. |
| `the_encoded_secrets_restore_the_account_and_never_print` | `Identity::secrets`, what `copy-to-key` reads while the daemon runs: refused for a wrong passphrase, `EncodedSecrets(redacted)` when printed, and restored elsewhere under another passphrase it is the same account on a new device. |

## `lifecycle` — creating, restoring, opening, a new passphrase (17)

`src/node/lifecycle.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_new_passphrase_obeys_the_rule_on_every_path_and_writes_nothing_when_refused`** | `check_new_passphrase` (6 to 128 characters) from `Node::create`, `Node::restore` and `Node::change_passphrase`: 5 and 129 are refused, the refusal says both numbers, nothing is written and a keystore being changed stays byte for byte; 6, 128 and six accented letters are accepted. Sabotaged four ways (dropped from each; bytes for characters): red. |
| **`red_team_only_a_machine_long_silent_waits_to_compare_its_log`** | What is written goes at once, after a restart too, when another machine was met within the week or none ever was; one silent for longer, which may be a disk put back to an older image, compares its log first. Sabotaged (at every start; at none): red. |
| **`red_team_a_passphrase_from_before_the_rule_still_opens_its_node`** | An existing member is never locked out: a node sealed under "abc" or 200 characters through `restore_from_secrets`, which takes whatever a recovery container was sealed under, still opens and still gives its words. Sabotaged twice (the rule in `write_new`; in `open_as`): red. |
| `a_refused_phrase_writes_no_keystore` | Words that do not parse leave no keystore: the app chooses between Unlock and its first screen on that file alone. |
| **`an_empty_node_home_reads_as_unmounted_storage_rather_than_a_fresh_start`** | A node home on a disk that is not mounted is an *empty directory*, and "no node found, run `itsanas init`" is then advice to create a **second account** on the root filesystem — while the real one sits on a disk nobody is looking at, and the next backup captures the empty one. A directory that does not exist at all still reads as a fresh start. |
| **`a_changed_passphrase_opens_the_same_node_and_the_old_one_no_longer_does`** | `itsanas passphrase` re-seals the keystore without regenerating anything — same account, same device id — the old passphrase stops working, and the pending file is renamed over the keystore rather than left beside it. |
| `a_wrong_current_passphrase_changes_nothing` | Somebody at an unlocked terminal cannot choose a new passphrase for a machine without the current one; the keystore bytes are untouched. |
| **`the_phrase_is_not_written_anywhere_under_the_node_directory`** | Scans every file under the node's home for the phrase. A recovery phrase stored on the machine it protects is not a backup, it is an extra copy for an attacker to find. |
| **`a_published_test_phrase_is_refused_as_a_real_account`** | Restoring Alice's published phrase as a real account is refused, with an explanation. |
| **`the_device_identity_also_survives_a_restart`** | If the device key changed on every start, every restart would look like a new device to the version vectors and history would fragment. |
| **`creating_over_an_existing_node_is_refused`** | Overwriting would destroy the master secret and make every chunk stored under it permanently unreadable. |
| **`red_team_a_keystore_is_never_written_through_a_link_or_over_a_file`** | A dangling `keystore.bin` link is a node that exists, so `create` refuses; `write_new` itself, past that check as a racing second writer would be, writes nothing through the link and does not replace a keystore that appeared, because the file is opened `create_new`. Sabotaged twice (`exists` following the link; `create` + `truncate`): red both. |
| **`a_phrase_round_trips_through_restore`** | Same account, *different* device id — two machines sharing a device identity would share a sequence counter and fork the log. |
| **`opening_a_missing_node_says_what_to_do_about_it`** | The error names both `init` and `login`. |
| `a_created_node_reopens_with_the_same_identity` | Reopening does not orphan the data. |
| `the_wrong_passphrase_does_not_open_the_node` | Indistinguishable from a tampered keystore, on purpose. |
| **`red_team_a_new_home_and_its_keystore_are_the_owners_alone`** | On Unix, a home `Node::create` makes or reuses at 0755, the `keystore.bin` it writes, the one a passphrase change renames over a stale 0644 `keystore.bin.new`, and a 0755 home reopened by `Node::open` all end with no group or other permission bits. |

## `roster` — which devices are this account's (2)

`src/node/roster.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_open_node_admits_to_its_roster_only_what_its_account_signed`** | `Node::create`/`open` arm the roster with this device; `admit_roster` admits a sibling on this account's signature, never a claim signed by another key or naming another account, and a revocation sticks. |
| **`red_team_a_sibling_only_ever_dialled_is_named_to_a_restored_machine`** | A sibling whose claim was only read by dialling it is kept in the vault and named to the machines that ask here, so a machine restored from this one alone gets the sibling's files and not only their names; a withdrawal replaces the claim, and no live claim replaces a withdrawal. Sabotaged twice: red. |
| **`red_team_where_a_log_ends_goes_behind_the_claim_and_is_signed`** | In `withdrawal.rs`. A withdrawal with sixteen ends stays under `MAX_CLAIM_BYTES`, the farthest kept, and a reader of the claim alone reads a plain withdrawal; ends signed by another account, or for another device, count for nothing. Sabotaged (`scripts/sabotage/audit-4-hour.json`): red. |

## `space` — what a node may write and must keep free (8)

`src/node/space.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_opened_node_bounds_its_writes_by_what_its_pledge_earns`** | Every write goes through `node.store`, and the store refuses nothing it has not been told about. Opening a node pledging 700 GB must hold writes to the 300 GB that earns at 30/70, and a node pledging nothing to the joining allowance, as `keep` does. Sabotaged on the wiring in `Node::assemble` and on the allowance floor: without either, the CLI, the folder and the phone would write unbounded while every store test stayed green. |
| **`red_team_the_disk_room_sets_aside_what_the_pledge_still_owes`** | `Node::disk_room`: free space less what the pledge still owes beyond what is already hosted; owed past free leaves 0, over-hosting owes nothing, an unreadable free space bounds nothing rather than refusing every write, and a disk that really reads 0 free bounds everything (the `itsanas-redteam` agent found 0 read as unknown). Sabotaged (the owed pledge ignored): red. |
| **`red_team_a_folder_beside_the_home_is_charged_on_its_volume`** | `bound_writes` tells the store where a pull's folder copy lands: none without a folder, `SameVolume` for a folder on the home's disk (so `pull_room` charges both copies), `OtherVolume` with that volume's free space otherwise; unsure counts as the same volume. Sabotaged (folder never reported): red. |
| **`red_team_our_own_chunks_in_the_vault_do_not_count_as_hosted`** | Our other devices push to this vault too. `held`, what the pledge has already been paid, must count only other accounts' bytes: 40 000 bytes of our own chunks count 0, 10 000 of a stranger's count 10 000. Counted as hosted, our own backlog shrank the reserve by its own size. And asking must not create a vault directory for us, which made a fresh node list itself among the accounts it hosts (found by the `itsanas-redteam` agent). Sabotaged twice (`held_for_others` returning the whole vault; the owners guard removed): red. |
| **`red_team_files_this_machine_has_not_downloaded_count_against_its_writes`** | A phone knows most of its account only from the laptop's log in its vault. A 300 000-byte file written on the laptop and never downloaded must reach the phone's write bound as `elsewhere`, or the phone writes as though the account were the sliver it keeps. Sabotaged on the `Absent` filter in `bound_writes`. |
| **`red_team_a_machine_that_lends_nothing_writes_by_what_the_account_lends`** | The rule this step first shipped, caught by Rodin before it merged: the bound read *this machine's* pledge. A laptop pledging nothing -- the default -- in an account whose Pi lends 700 GB must be held to the 300 GB the account earns, on opening and again after the refresh every writer calls; it was being held to the joining allowance for the whole account. Sabotaged on both. |
| **`red_team_a_pledge_under_what_keep_needs_is_refused`** | `Node::check_split`, the one rule `keep`, `pledge`, `space --apply` and the phone's setters ask: a 1 MiB pledge for a 20 GiB keep is refused, naming the pledge that earns it (which is then accepted) and the command `itsanas space --pledge 47G --keep 20G --apply`; a keep inside the joining allowance, or no keep, needs no pledge; a stricter 20/80 split in the node's config refuses what 30/70 allows. Sabotaged (`check_split` always `Ok`; `allowed_for` reading `Split::DEFAULT`): red. |


## `usage` — what this machine holds for others and what its account keeps, read without the store (4)

`src/node/usage.rs`. Written to the home's `usage.state` by `bound_writes`, never to the shared pledges directory.

| Test | What it proves |
| --- | --- |
| **`red_team_usage_counts_other_accounts_only_and_how_many`** | A vault holding 1000 bytes of this account's own chunks and data of two other accounts: the pledge used is `held_for_others` and the accounts hosted are 2, this account never among them, the larger first. Sabotage: count the own owner (`scripts/sabotage/usage.json`). |
| **`red_team_usage_is_read_without_the_store`** | Nothing before a round; after `bound_writes`, `Node::usage(home)` reads the figures while the node holds the store, as a tray does while the daemon runs: what the account keeps and the allowance its pledges earn. Sabotage: `bound_writes` without `note_usage` (`scripts/sabotage/usage.json`). |
| `usage_file_is_not_rewritten_when_unchanged` | A second round with the same figures leaves the file as it was: an idle node writes nothing. |
| `a_partial_usage_file_reads_as_unknown` | A file missing one of the six figures reads as unknown, not as zeros; a full one reads back as written. |
## `vault` — where its vault lives, and only this node's (2)

`src/node/vault.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_vault_on_a_dropped_disk_is_refused_never_recreated_empty`** | A configured vault (`vault = PATH`, HANDOVER §8 0s) whose directory is missing or empty, as when a NAS mount drops, refuses to open and creates nothing there, so hosted chunks are never mistaken for lost; another device's marker is refused too. Sabotaged twice (configured check off; marker contents ignored): red. |
| `an_existing_node_keeps_its_vault_where_it_is_and_gains_the_marker` | A node built before the marker opens `<home>/vault` as before and gains `.itsanas-vault`. |

## `owners` — what a host stores for each account (0)

§8 1c (2026-10-04). A host used to bound only itself, so a client that pledged
nothing was served until every host was full. Now a device presents its
account's signed claim; the host holds at most three sevenths of the account's
claimed pledge for it, or of what it has proved it hosts once its offer is
contradicted; and what goes beyond what proof earns comes out of one share,
3/10 of the host's pledge, for every account together.

## `files` — writing the node's own small files (1)

| Test | What it proves |
|---|---|
| `a_home_that_is_gone_is_not_made_again` | Writing a file of an erased home fails and does not make it again; a write leaves nothing beside the file. Sabotaged (no check of the home): red. |

## `rooms` — what other accounts said they give this one, and what this machine says it gives (2)

| Test | What it proves |
|---|---|
| **`red_team_room_that_ended_or_whose_machine_went_silent_earns_nothing`** | Room counts for half (two copies elsewhere), stops at its end, after thirty days without hearing the machine, and when the account takes no more from that giver. Sabotaged (`rooms.json`, each): red. |
| **`red_team_a_machine_that_offers_little_does_not_promise_much`** | A machine that offers no space says it gives none, and one that offers a gigabyte says a gigabyte, whatever its account typed. Sabotaged (the figure typed): red. |

## `meter` — what room at a price would cost, in test credits (`rooms/`) (7)

| Test | What it proves |
|---|---|
| **`red_team_a_machine_that_was_off_is_not_paid_for_the_gap`** | A host's count grows hour by hour, counts two hours at most of a gap, and starts from nothing at each period of thirty days. Sabotaged (the gap counted whole): red. |
| **`red_team_a_host_is_owed_no_more_than_it_proves_and_answers_for`** | The account owes on its own count: what its ledger proves the machine held at both ends of each hour, for the part of the time it answered, and never more than the host asks for. Sabotaged (the host believed; the hours ignored; what just came counted as there all along): red. |
| **`red_team_a_price_raised_later_is_not_paid_for_the_hours_before`** | Each hour counts at the price of that hour. Sabotaged (the whole month at the last price): red. |
| **`red_team_a_host_that_forgets_its_count_leaves_the_month_as_it_was`** | A host that takes its room back or loses its count, and then says 0 for the month, does not turn into a free month what it kept until then. Sabotaged (`scripts/sabotage/rooms.json`: the last figure alone): red. |
| **`red_team_last_months_figure_is_not_what_the_new_month_may_cost`** | As a month begins a host still says the last one's whole figure: it does not become what the new month may cost at most. Sabotaged (`scripts/sabotage/rooms.json`: believed from the first minute): red. |
| `a_month_that_ended_stays_as_a_statement_for_a_year` | The counts of the last twelve periods are kept, older ones go, and a file of another release reads as nothing. |
| `the_ledger_is_asked_and_the_count_written_once_an_hour` | Rounds within an hour neither read the ledger nor write the file. |

## `admission` — whether an account may store more here (19)

`src/owners/admission.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_figure_of_a_period_that_is_over_is_not_said`** | A machine paused since last month, or making one round a day, does not give the account last month's whole figure as this month's. Sabotaged (`scripts/sabotage/rooms.json`: said as it is): red. |
| **`red_team_an_account_given_room_stores_that_much_and_no_more`** | Room given adds to what a pledge earns, for that account alone, up to its size and until its end, takes nothing of the share lent on promises, and only a confirmed machine of that account is told of it. Once ended, what it left on the host takes nothing of the share lent to the others. Sabotaged (`rooms.json`): red. |
| **`red_team_a_device_that_presents_no_claim_stores_nothing`** | A rebuilt client leaves the claim out and says it is old; it is told to update. Sabotaged by admitting a caller the book does not know. |
| **`red_team_an_account_that_rewrites_in_a_loop_spends_its_day_not_the_hosts_bandwidth`** | One account's sends in a UTC day stop at `DAILY_SENDS` (2) times its room here, never under `DAILY_FLOOR` (1 GiB); another account's day and the next day are their own. Write, delete and rewrite inside one's room no longer makes a host receive without end. Sabotaged by no daily bound. |
| **`red_team_a_crowd_of_accounts_cannot_grow_the_days_count_past_its_bound`** | A host counts the sends of at most `MAX_SENT_ACCOUNTS` (4096) accounts a day: past it, an account not yet counted is refused until the next day, one already counted goes on. Sabotaged by dropping the bound. |
| `a_host_in_application_mode_takes_a_far_larger_day` | On a host in application mode an account's guaranteed day is `APP_DAILY_SENDS` (8 times its room, 16 times the pledge for the host) instead of 2 and 4: what stops it on an ordinary host passes, and the larger day still ends. |
| `an_account_past_its_share_uses_what_the_host_has_spare_and_never_anothers_share` | Past its guaranteed share an account keeps sending while the host's day stays under `HOST_DAILY_SENDS` (4) times its pledge, then is refused with `DAILY_SHARE`; another account's whole guaranteed share is still admitted on that busy day. |
| **`red_team_the_hosts_own_admission_asks_the_days_share`** | `admits` refuses, with `DAILY_SHARE`, an account whose day's share is spent, before anything is stored. Sabotaged by dropping `day_allows` from `admits`. |
| **`red_team_an_account_stores_at_most_three_sevenths_of_its_pledge`** | The 30/70 bargain held by the host: pledge 700, 299 stored, one more byte taken, two refused with the numbers. Sabotaged by no allowance. |
| **`red_team_a_giant_self_signed_claim_takes_at_most_the_share_lent_on_promises`** | Found by Rodin on the plan: every node holds its account key, so a petabyte pledge costs nothing to sign. It takes at most the share. Sabotaged by skipping the share. |
| **`red_team_one_passed_audit_does_not_open_the_host_to_a_giant_claim`** | Found by the redteam agent on the first version, which exempted an account from the share once one device had passed one audit. Proof is counted in bytes the account's devices hold for this host. Sabotaged by counting a passed audit as a petabyte of proof. |
| **`red_team_throwaway_accounts_share_one_quota_lent_on_promises`** | Immediate credit renews with every new account; two of them share one quota. Sabotaged by skipping the share. |
| `a_newcomer_stores_at_once_and_earns_more_by_hosting` | Nicolas's rule: the space offered gives credit at once, inside the share, and hosting this host's chunks earns room past it at the same ratio. |
| **`red_team_a_contradicted_account_keeps_only_what_it_proved`** | Nicolas's rule for a contradicted offer: a paused device makes the allowance `room_earned(proved)`, so cheating never earns more than playing straight. Sabotaged by ignoring the pause. |
| **`red_team_a_device_paused_for_its_audits_proves_nothing`** | A device that hosted, threw the data away and was paused for its audits keeps the records written before the pause (a failed challenge withdraws only the chunk asked about); they earn the account nothing. Sabotaged by counting a paused device's records as proof. Found by sabotage on 2026-10-05: no test failed without the `paused` filter.
| **`red_team_a_terabyte_claim_from_a_device_that_refused_this_host_loses_its_credit`** | §8 1c (i). The claim is self-signed; the one test a host can put it to is offering the device its own chunks, which the push path does every round it dials it. A device that claims a terabyte and refused for a full pledge (`note_peer_full`) keeps only what it proved. Sabotaged by ignoring the refusal, and by ignoring its date. |
| `a_device_that_refused_this_host_keeps_what_it_proved_and_its_siblings_pledges` | Not a sanction: a full device earns `room_earned(proved)` at the same ratio, and the account's other devices keep their pledges. Keeps the red-team test above from passing on a book that refuses everything. Red when the full device's pledge counts as nothing, or as its whole claim. |
| `a_refusal_older_than_the_retry_no_longer_counts` | A refusal older than `FULL_RETRY` -- the window after which the push path probes again -- no longer cuts the claim. Red when any refusal counts, whatever its age. |
| **`red_team_a_device_cannot_store_under_another_accounts_name`** | A device stores only for the account its claim names -- the host's own included, whose devices are exempt. Sabotaged by dropping the check. |

## `book` — the claims a host has taken, and the coordinator's word on them (19)

`src/owners/book.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_claim_for_another_device_is_refused`** | A claim presented by a device other than the one it names lends nothing. Sabotaged by dropping the device check. |
| **`red_team_a_device_the_coordinator_says_was_withdrawn_stores_nothing`** | §8 1c (ii). Every node holds the account key, so a withdrawn device signs itself a fresh live claim. Once the coordinator says it was withdrawn it stores nothing, a later live claim does not bring it back, and a later answer does not undo it: a withdrawal is final, as on the coordinator. Sabotaged three ways: `admits` ignoring it, `take` ignoring it, a `Live` verdict replacing it. |
| **`red_team_no_word_from_the_coordinator_means_no_storing`** | Nicolas, 2026-10-05: a device of another account this host has not confirmed with the coordinator stores nothing, and neither does one whose confirmation is older than `STANDING_FOR` while the coordinator stays silent. Sabotaged by admitting an unconfirmed device, and by never letting a confirmation lapse. |
| `a_silent_coordinator_keeps_a_fresh_confirmation_and_an_empty_answer_ends_it` | No answer leaves a fresh confirmation standing, so one missed round is not an outage; an answer with nothing for the device ends it at once. |
| `this_hosts_own_devices_need_no_word_from_the_coordinator` | A household replicates to itself with the coordinator down or unconfigured, and its own devices are never asked about: the bargain is between accounts. |
| `due_names_the_unconfirmed_and_the_ageing_and_never_the_withdrawn` | What a round asks the coordinator about: the never-confirmed and those past half of `STANDING_FOR`, never a withdrawn device, at most the number asked for. |
| **`red_team_junk_devices_do_not_take_every_question_from_a_real_one`** | Found by the redteam agent: the round asked about the book in id order, eight a round, so junk devices (free keys) took every question for ever. Twenty disowned junk devices presented first, then a real one: the round asks about the real one alone. Sabotaged by removing the `ASK_AGAIN_AFTER` back-off. |
| **`red_team_a_flood_of_newcomers_does_not_let_a_real_confirmation_lapse`** | A confirmation past half of `STANDING_FOR` is asked about before every newcomer, however many presented before it. Sabotaged by id order, and by ordering on presentation alone. |
| **`red_team_presenting_again_does_not_buy_another_question`** | A device answered once is not asked again inline however often it presents, so one junk device cannot spend the minute's budget. Sabotaged by asking whenever a device is unconfirmed. |
| **`red_team_a_coordinator_cannot_vouch_with_a_claim_for_another_device_or_account`** | The coordinator's answer is checked like any claim: one for another device, another account, or not signed by the account confirms nothing (`Unenrolled`). A coordinator can refuse a member, never vouch for one. Sabotaged by dropping each of the three checks in `verdict`. |
| `a_device_is_asked_about_when_it_presents_so_it_stores_on_its_first_round` | With an asker, a device of another account is asked about when it presents, so it stores on its first round rather than the host's next; a confirmed device and this host's own are not asked. Red when presentation does not ask, or asks about this account. |
| **`red_team_a_flood_of_presentations_does_not_become_a_flood_of_questions`** | Device keys are free: asking on every presentation would make a host an amplifier against its coordinator. Fifty presentations ask `ASKS_PER_MINUTE` (30) questions. Sabotaged by removing the budget. |
| **`red_team_a_withdrawn_device_is_forgotten_and_one_too_many_is_refused`** | A withdrawal presented to the host forgets the device; one device more than `MAX_DEVICES_PER_ACCOUNT` adds nothing. Sabotaged twice: keep the withdrawn device, drop the device limit (re-checked red at 10 on 2026-10-22). |
| **`red_team_empty_claims_cannot_lock_newcomers_out`** | Found by the redteam agent: free keys fill the book with claims that store nothing. A full book forgets one whose account holds nothing here. Sabotaged by refusing when full. |
| `a_claim_is_checked_for_its_signer_not_its_date` | Found by the redteam agent: a host on a Pi with no clock reads 1970 and would refuse every claim. `verify_origin`, as for presences. Sabotaged by checking the date (ten tests go red). |
| **`red_team_placement_reads_only_confirmed_claims_as_accounts`** | Which account a device belongs to, for placement, comes only from a confirmed claim; an unconfirmed one is `Account::Unknown`. |
| **`red_team_an_account_cannot_withdraw_the_device_of_another`** | A withdrawal signed by an account that does not hold the device changes nothing. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |
| **`red_team_a_withdrawal_outlives_the_account_the_device_joined_next`** | A device withdrawn from an account, then claimed by another, stays withdrawn from the first. Sabotaged (`left` not kept) |
| **`red_team_withdrawals_of_made_up_accounts_do_not_grow_the_book`** | Withdrawals signed by accounts made up for it stop being written once the book is full; that of a machine met here still is. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

## `service` — the book as the peer service asks it (8)

`src/owners/service.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_nobody_but_the_account_reads_what_a_host_holds_for_it`** | Through the real `ClaimBook`: every read of an account is refused to a device that presented nothing and to a device of another account (a fellow host), and answered to the account's own device once it presented its claim. |
| **`red_team_a_host_hands_an_account_its_roster_and_nobody_else`** | `Request::Claims` returns the claims a host kept for an account only to a device that presented a claim for that account; one that presented nothing, or another account's, gets an empty answer. |
| **`red_team_a_claim_presented_again_unchanged_is_not_written_again`** | The idle bench of 2026-10-27, 84 KB a round: every connection re-signs the device's claim, and the host rewrote the copy it keeps for the account's siblings, a commit per peer per round. Through the real `PeerService` and `ClaimBook`: the same claim re-dated by five minutes is not written again; a new pledge is; one a whole `KEEP_CLAIM_STEP` (15 min) later is; an older one never replaces a newer one, whatever it says. 84 to 60 KB a round on the bench, the level of a daemon with no peer. Sabotaged (the service ignoring `Owners::adds_nothing`; the pledge ignored; no step; older claims let through): red each, with its own message. |
| **`red_team_a_sibling_presenting_here_is_a_contact_and_a_stranger_is_not`** | A machine of the account presenting its claim to the listener is noted as a contact, so a public machine the others dial in to does not read `isolated`; another account's device presenting is not. Sabotaged (nothing noted): red. |
| **`red_team_a_guest_is_a_contact_of_a_machine_that_is_alone_and_of_no_other`** | A computer alone in its account that only keeps what others store in the room given them read cut off for ever: the visit of one of them is a contact there. Not on a machine that has siblings, which would read well once they no longer come. Sabotaged (no guest counted; one counted anywhere): red. |
| **`red_team_a_sibling_presenting_here_joins_the_roster_and_a_stranger_does_not`** | A machine only ever pushed to learns its siblings from the claims they present; another account's device presenting here joins nothing. |
| **`red_team_only_a_confirmed_device_of_the_account_speaks_for_it`** | The `MayEvict` gate: only a confirmed device of the account speaks for it. |

## `keeping::tests` — a round on a device short of room, or with files freed (21)

`src/keeping.rs` (tests in `keeping/tests.rs`). Where the choice, the catalogue and a real socket meet. Both
tests were confirmed by sabotage: removing the release, and removing the notice
to the peer, each turns the matching test red.

| Test | What it proves |
| --- | --- |
| **`red_team_no_leftover_copy_goes_while_the_deletes_of_its_file_wait_for_a_yes`** | Files deleted by hand all at once, their conflict copies kept: while the deletes wait for a yes, no copy that no log names is let go of. Sabotaged (`scripts/sabotage/core-36.json`): red. |
| **`red_team_a_copy_no_log_names_is_not_let_go_of`** | A conflict copy an older version left in no log stays on this machine until it is settled, freed or not: others may hold its content and list none of it. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_a_round_of_a_limited_machine_with_nothing_new_replays_nothing`** | A machine with a limit, nothing to fetch and every log applied: the round replays nothing, still says what the limit left out, and the next edit elsewhere arrives. Sabotaged (replayed all the same; nothing said left out): red. |
| **`red_team_a_limit_lifted_brings_back_what_this_machine_wrote_and_let_go_of`** | A machine told to have everything again fetches the files it had written itself and let go of under its limit; one freed by hand stays away. A pull applies the others' logs alone, so they never came back. Sabotaged: red. |
| **`red_team_a_file_edited_here_and_let_go_of_comes_back_as_edited`** | A file another machine wrote, edited here and let go of, came back as it was before the edit, and what was saved over that replaced the edit everywhere. Sabotaged: red. |
| **`red_team_the_copy_a_conflict_left_is_listed_and_comes_back_on_its_own`** | A machine that holds neither version of a conflict lists both, and has the copy back though the file itself is freed by hand, whichever side wrote it. Sabotaged twice: red. |
| **`red_team_a_copy_named_here_alone_comes_back_once_the_limit_is_lifted`** | The copy of a conflict that an edit made here named, in this device's log alone, comes back once the limit is lifted, whichever side wrote it. Sabotaged: red. |
| **`a_full_device_makes_room_for_a_better_ranked_file`** | The property that separates a budget from a ratchet. The first version filled up once and from then on nothing new could arrive, because nothing old could leave — measured on the trial device, told to keep 200 KiB and holding 907 KiB with no path back down. |
| **`red_team_a_limited_machine_applies_the_log_it_took_back`** | A machine with a limit, its disk put back to an older image, applies what it had deleted since although it has nothing to fetch. Sabotaged (call it applied when the others' logs are) (`scripts/sabotage/audit-4-core.json`): red. |
| **`releasing_content_withdraws_this_device_from_the_peers_ledger`** | A device that lets go of content and does not say so becomes a liar, and the lie inflates the one number somebody consults before believing their data is safe. The audit would find it eventually: sixteen chunks per peer per round, which on a million-chunk account is most of a year. |
| **`red_team_a_forged_chain_does_not_stop_a_budgeted_round`** | §8 2c, the phone's door. A budgeted round lists the account from its vault and fetches what it chose; a stranger's segment the host kept lands in that vault, and both the listing and the fetch failed on it, so every budgeted round errored for good and the phone fetched nothing again. Now the chosen file arrives and the round names the refused device. Sabotaged (the catalogue walk strict again; `fetch_only` back on one `apply_replaying`): red both times. Not proven here: the switch to `refresh_tolerant`, which no honest test server can reach (see `red_team_a_host_serving_a_forged_segment_loses_that_chain_not_the_call`). |
| **`red_team_a_file_let_go_does_not_come_back_from_this_machines_own_vault`** | The loop of 2026-12-03: a machine told to keep 3 GiB let go of 399 files at each round, and its own vault, where peers had pushed them, gave them back before the next. Two further drains and rounds now move nothing, an empty file included; the files stay in the listing, and come back when the limit is lifted. Sabotage plan `scripts/sabotage/keeping.json`. |
| **`red_team_a_phone_set_up_again_does_not_keep_a_limited_machine_busy`** | The laptop of 2026-12-13: a phone set up again sent the same files as a new device, and each became a conflict with a copy beside it, over the limit of a machine told to keep little, which fetched and let go of them at each round for ever. The same content is now one file, real conflict copies count in the limit, and two further rounds move nothing. Sabotaged (`scripts/sabotage/same-files-twice.json`, three ways): red. |
| **`red_team_a_file_freed_here_stays_freed_across_rounds`** | A file freed by hand came back from the vault or from the next peer and was freed again. With a limit or without one, neither brings it back, and a round under a limit lets go of one whose copies were not proved when it was freed. |
| **`red_team_a_freed_file_leaves_a_device_with_no_limit_once_proved_elsewhere`** | A phone with no limit and a photo it sent: one machine holding it, the photo stays and no round tries it; a second proved, the round lets go of it, it stays in the account and the next round does not bring it back. Sabotaged (the round with no limit whatever was freed): red. |
| `every_freed_file_has_its_turn_to_be_let_go` | 2 500 freed files are tried a thousand a round, another part every five minutes, and none is left out. |
| **`red_team_what_a_round_lets_go_of_leaves_the_disk`** | A 2 MB file a round lets go of leaves the disk in the same round: its pack bytes are given back, not only its index rows (field report: 106 GB of dead packs). Sabotaged (no compaction after a release): red. |
| `a_kept_file_follows_its_edits_under_a_limit` | A round with a limit asked only for the files that were absent, so an edit of one it holds waited for a push. It now arrives from a peer and from the vault. |
| `a_machine_with_room_takes_the_ordinary_path` | A laptop chooses nothing and takes the whole account, exactly as before the selective path existed. |
| **`red_team_a_copy_goes_only_on_the_word_of_a_machine_that_has_one_now`** | A freed file leaves this machine only once another has said within minutes that it holds it, and none says so of what it is letting go of itself. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| **`red_team_a_new_file_comes_to_a_name_freed_here_before_it`** | A file freed here, deleted everywhere since: another one written at that name comes to this machine. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| `a_file_held_by_the_hosts_of_others_goes_on_what_they_proved` | What two hosts of other accounts proved they hold leaves on that proof, with no word asked. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| `a_folder_always_here_is_still_here_when_another_machine_renames_it` | A folder kept always and renamed twice elsewhere is kept under its new name whatever the limit; one taken apart is kept nowhere else. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_folder_always_here_never_brings_what_it_was_sorted_into` | Sorted into a folder that had files, a folder kept always keeps none of those; a file renamed in it before, or in the trash, does not stop it being followed. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_folder_always_here_comes_whatever_the_limit_and_leaves_with_it` | Under a limit too small for it, a folder kept always comes whole over a socket, and follows the limit again once taken out. Sabotaged (`scripts/sabotage/always.json`): red. |
| `a_file_freed_before_its_folder_was_always_here_comes_back` | On a machine with no limit, a file that came, was freed and had left comes back at the next round once its folder is kept always. Sabotaged (`scripts/sabotage/always.json`): red. |

## `pledge_tests` — what the other nodes on this disk promised, and whether its vault still takes a write (17)

`src/pledges.rs`. Two accounts on the Freebox VM each pledged 30 GB on a disk
that could not hold 60 (ROADMAP, "Pledges are not reserved"). Each red-team
test was sabotaged red: the others' debt not subtracted, the shared entries
not read, the pledge kept whatever the free space.

| Test | What it proves |
| --- | --- |
| **`red_team_the_reserve_holds_the_pledge_and_never_the_owners_last_space`** | `reserve = on`: a file the size of what is promised and not held, less a round's intake, allocated on disk; it shrinks as chunks arrive, never grows into the space kept free for the machine's owner, and goes when nothing is left to hold (ROADMAP "Pledges are not reserved", step 2). The pledge checks, the room for incoming chunks and `status` count it as free to the pledge. Sabotaged (the cap by what is free dropped): red. |
| **`red_team_the_reserve_is_free_to_the_pledge_it_holds`** | A pledge that fits only with the space its reserve file holds is not short: the tray, `status` and the phone did not say the promise was broken for a machine whose reserve, now on by default, took that space. Sabotaged (the reserve not counted): red. |
| `the_same_promise_is_written_once_a_step_and_a_new_one_at_once` | The daemon published its promise several times a round, each a file rewritten for nothing: the same promise inside `PUBLISH_STEP` (an hour, against a seven-day staleness) is not written, a changed one is at once, an unchanged one again after the step, and a lost shared entry is written back. Sabotaged (always write): red. |
| **`red_team_a_sibling_promise_on_the_same_disk_is_counted`** | A second home on the same disk sees the first one's pledge, so `itsanas pledge` refuses to promise the same free space twice. |
| **`red_team_a_shared_entry_from_another_container_is_counted_and_a_stale_one_named`** | A Docker client sees a neighbour container's promise through `ITSANAS_PLEDGES_DIR`; an entry not updated for seven days is not counted and is named, so a removed container neither holds the disk for ever nor vanishes unsaid. |
| **`red_team_a_disk_that_filled_up_stops_taking_chunks_before_the_last_byte`** | When the disk can no longer hold the pledge, the host takes no more chunks than free space minus a 256 MiB reserve, and `status` says CANNOT KEEP. |
| **`red_team_a_vault_that_takes_no_write_fails_the_probe`** | (Unix) `pledges::probe_write` writes, flushes and removes a file: a writable vault passes and keeps nothing; one at mode 0o555 fails, as a disk remounted read-only does while its free space says nothing is wrong. Skipped as root, which writes through 0o555. Sabotaged (Ok without writing): red, under WSL. Refused at the `open`, like the row below: past the `open` is the `/dev/full` row. |
| **`red_team_a_disk_below_the_reserve_says_how_little_is_left`** | `below_reserve`: one byte under `RESERVE` is said with what is left, exactly `RESERVE` is not, and a disk nobody could measure is not called full. |
| `a_vault_path_that_is_no_directory_fails_the_probe` | The probe on every platform: a vault path that is a plain file fails it. Red on Windows against the first stub, which wrote nothing. |
| **`red_team_a_vault_that_opens_the_file_and_refuses_what_follows_fails_the_probe`** | (Linux) The full quota the probe's doc names: `.write-probe` is `/dev/full`, which takes the `open` and fails the write with ENOSPC, and the flush too, so the probe fails -- the two tests above would pass a probe that only opened. Sabotaged under WSL (`write_all` and `sync_all` dropped): red. Either dropped alone stays green, `/dev/full` refusing both: which step catches a real full disk is not tested apart. |
| **`red_team_a_probe_whose_file_could_not_be_removed_still_passes`** | The review of #345: the write went through and only the removal was refused -- on Windows an indexer or OneDrive holding the file open as it closes -- and the vault read CANNOT KEEP while it kept every chunk. A refused removal now passes; the next probe truncates the file. Sabotaged (the removal's error returned): red. |
| `its_own_entries_are_not_counted_against_itself` | A node's own published promise is never counted against it. |
| `the_suggested_pledge_is_a_fifth_in_whole_gib_and_capped` | `suggest_pledge`, moved here from the setup page so the phone asks it too, offers a fifth of the free disk, rounded down to whole GiB, 0 on a nearly full disk, at most 500 GiB, in integers. |
| **`red_team_a_phone_is_suggested_its_machines_pledge_only_when_it_has_the_room`** | `suggest`, the table of the phone's Space step: the largest pledge of the account's other machines when it fits in half of what the phone can use ("si le device a l'espace libre pour", Nicolas), otherwise a fifth of what is free under the same half; the keep is what is left, up to what the account earns, in whole GiB; pledge plus keep never eats the headroom (a tenth of the disk, at least 2 GiB). Sabotaged three ways (no half bound; the formula alone; the pledge not taken out of the keep): red. |
| `what_a_phone_already_holds_counts_towards_what_it_can_use` | `phone_usable`: files already here count, since a budget can release them; a small disk keeps the fixed headroom; less free than the headroom is 0, not a wrapped number. |
| `a_promise_the_disk_cannot_keep_is_refused_with_its_figures` | `disk_refusal` and `overcommitted` as values each shell words itself: fits, does not fit, not known. No limit on keep still owes the pledge. |
| `a_phones_slider_leaves_ten_gb_and_takes_the_others_value_only_if_it_fits` | The slider stops 10 GB short of the free space, and the other machines' value is taken only if it fits: otherwise the system runs out of room. |

## `config` — settings (2)

| Test | What it proves |
| --- | --- |
| **`defaults_are_safe`** | Pledge defaults to zero and listen defaults to loopback. A node that has not said what it offers has not offered any. |

## `places/tests` — where the account's machines are, asking one where it is, which version each runs, and what each gives and keeps (34)

`crates/itsanas-node/src/places.rs` (tests in `places/tests.rs`): two machines
of one account and one of another, exchanging through `itsanas_net::Service`.
The defences are in `scripts/sabotage/places.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_row_sealed_by_an_earlier_release_still_opens_as_its_own_kind`** | A place, an ask and a name sealed before the three seals became one open with their exact values, and as no other kind. Sabotaged (one letter of a purpose changed): red. |
| `a_machine_says_where_it_is_only_once_asked_to_and_the_others_read_it` | Off, the default, a reading is not kept and no row leaves; chosen, the account's other machine reads the same point. |
| **`red_team_an_approximate_position_is_rounded_before_it_leaves_the_machine`** | Under `approximate` what is kept and sent is rounded to a tenth of a degree, with at least 10 km said; the exact point is nowhere in the row. Sabotaged (not rounded): red. |
| **`red_team_a_stranger_learns_no_position_and_teaches_none`** | A machine of another account that asks gets no row, and the rows it sends are not kept. Sabotaged (whoever asks is answered): red. |
| **`red_team_a_machine_of_the_account_cannot_move_another`** | A stolen machine holds the account's key and not the other machine's: a row about another, signed by itself, is dropped. Sabotaged (signature not checked): red. |
| **`red_team_an_older_position_never_replaces_a_newer_one`** | Rows out of order keep the newest. Sabotaged (any different row taken): red. |
| **`red_team_turning_it_off_erases_the_position_everywhere`** | Off reaches a machine through another that only passes rows on, and an old copy of the row does not bring the position back. |
| **`red_team_the_choice_in_the_file_is_the_one_kept_to`** | The choice turned off in the file by hand: the next exchange sends no position. Sabotaged (rows sent as they were): red. |
| **`red_team_a_withdrawn_machine_is_told_nothing_and_shown_no_more`** | A withdrawn machine's row leaves the list, and it is answered nothing. Sabotaged: red. |
| `a_position_is_a_place_and_not_a_track` | One row a machine, replaced: no history, and a reading within 15 minutes of the last is not kept. |
| `a_position_somebody_wrote_is_replaced_by_nobody_else` | A point a person wrote is not replaced by the system's reading until they take it back. |
| `a_machine_whose_home_was_put_back_is_still_heard` | A home restored from a copy numbers its next row after the one the others hold, so it is heard at once. |
| `a_file_that_does_not_read_and_a_point_off_the_earth_are_no_position` | A damaged file is an empty one; a latitude over 90, a longitude over 180 and a value that is no number are refused. |
| **`red_team_the_file_holds_no_position_in_the_clear`** | The bytes of `<home>/places` hold neither the point nor the machine's identifier in the clear. |
| **`red_team_one_wrong_date_does_not_freeze_the_position`** | A reading dated in the far future is kept with today's date, and one kept by a clock since set back holds up no later reading. Sabotaged (the date kept as given): red. |

Names of machines (`places/names.rs`, tests in `places/tests/naming.rs`).

| Test | What it proves |
|---|---|
| `a_machine_named_on_one_is_called_so_on_all` | A name given on one machine reaches the others in the same exchange as the positions, and an empty one gives the id back. |
| `two_names_given_apart_end_the_same_everywhere` | Two machines name a third before they meet: both end with the same name. |
| **`red_team_a_name_from_a_stranger_or_unfit_to_show_is_refused`** | A name another account signed is dropped; one with control characters or too long is refused or cleaned before it is kept. |
| **`red_team_a_withdrawn_machine_names_nothing_and_its_names_stay`** | A withdrawn machine's new names are not taken, and the names it gave before stay. |

The version each machine runs (`places/versions.rs`, tests in
`places/tests/running.rs`; defences in `scripts/sabotage/one-press.json`).

| Test | What it proves |
|---|---|
| `a_machine_that_was_updated_is_seen_so_on_the_others` | A machine's version reaches the others in the exchange of the positions, the new one after its update, and is written once per version. |
| **`red_team_only_a_machine_says_what_it_runs_and_only_as_a_version`** | A row about the phone signed by a stranger or by the laptop, and one that is not three numbers, change nothing. Sabotaged (shown as it came): red. |
| **`red_team_a_machine_put_back_from_a_copy_says_the_version_it_runs_now`** | A home restored from a copy says its version over what the others kept. Sabotaged (numbered from one again): red. |

What each machine gives and keeps (`places/totals.rs`, tests in
`places/tests/counting.rs`; defences in `scripts/sabotage/totals.json`).

| Test | What it proves |
|---|---|
| `each_machine_says_what_it_gives_and_keeps_and_not_at_every_round` | A machine's figures reach the others with its location off; they are written again after an hour if they moved, after a day if not, and at once when the space given changed. |
| **`red_team_only_a_machine_says_its_own_figures_and_only_ones_a_disk_holds`** | Figures signed by a stranger or by another machine, larger than any disk, older than those known, or of another kind change nothing, and the file holds none in the clear. |
| **`red_team_a_withdrawn_machine_counts_no_more`** | A machine withdrawn from the account leaves the sum. |
| **`red_team_a_machine_put_back_from_a_copy_says_its_figures_again`** | A home restored from a copy, or whose clock was ahead, says its figures over what the others kept. |

Looking after a machine from another one (`places/tending.rs`, tests in
`places/tests/tending.rs`; defences in `scripts/sabotage/tending-40.json`).

| Test | What it proves |
|---|---|
| `a_wish_reaches_the_machine_and_its_answer_comes_back` | Two wishes before the first is heard make one; the machine finds it once, and its answer ends it on the machine that asked. |
| **`red_team_a_machine_obeys_only_where_a_person_let_the_others`** | A machine whose switch is off is not asked and finds no wish; switched off, what waits is dropped everywhere, and switched on again it finds none of it. |
| **`red_team_a_strangers_wish_is_neither_obeyed_nor_passed_on`** | Wishes from another account, from a copy of the keys never admitted, in the name of another machine, and from a machine withdrawn since are not held. |
| **`red_team_a_wish_is_obeyed_once_and_none_from_the_future`** | A wish already answered, brought back by a machine that was away, is not found again; one dated in a year does not shut out the honest one; none holds past a day. |
| `a_wish_nobody_would_hold_is_refused_at_once` | After an answer dated an hour ahead, the next wish is refused and its reason said, rather than shown waiting. |
| **`red_team_nobody_says_how_another_machine_stands`** | A row about a machine signed by another one changes nothing. |
| **`red_team_a_wish_sealed_by_an_earlier_release_still_opens_as_its_own_kind`** | The two rows as 0.1.40 seals them open as what they are and as nothing else. |

Asking a machine where it is, now (`places/asks.rs`, tests in
`places/tests/asking.rs`); the defences are in `scripts/sabotage/place-asks.json`.

| Test | What it proves |
|---|---|
| **`red_team_a_strangers_ask_is_refused_and_never_relayed`** | An ask from another account's machine (it does not open) and one signed by a machine of this account that is not on its roster are neither held nor passed on by the laptop or the phone, and the phone reads nothing for them; a stranger is not asked. Sabotaged (the asker not checked): red. |
| **`red_team_the_switch_off_reads_nothing_for_an_ask`** | With `answer_locate` off the phone holds the ask and passes it on, but is not asked, not due, and a reading within `SPACING` is not kept; the switch on and its position off answers nothing either. Sabotaged (the switch not looked at): red. |
| `an_asked_reading_lands_within_spacing` | Asked, a reading a minute after the last is kept and reaches the asker, which then holds no ask; `SPACING` is back once answered; asked again, the same point at the same date is still a newer row that closes the ask. Sabotaged (`SPACING` kept when asked; the same point not written): red. |
| `a_typed_position_is_kept_when_asked_and_the_ask_closes` | A position a person wrote answers as it is: the phone says it again in a newer row as the ask arrives, no reading replaces it, and the asker's ask closes. Sabotaged (no answer for a written position): red. |
| `an_ask_expires_and_goes_when_a_newer_position_arrives` | An ask holds 24 hours (`ASK_LIFE`) from its own date, five minutes ahead (`SKEW`) but not an hour, and goes on each machine as soon as the asked machine's row there is newer than the one the asker knew. Sabotaged (no expiry; any row closing it or none): red. |
| **`red_team_a_future_dated_ask_is_refused_and_does_not_block_a_newer_one`** | Asks dated `u64::MAX` and ten days ahead are not held, and an honest ask made after them is the one held. Before, a date ahead was read as now: the ask never expired and, as the newest, shut out every honest ask for that machine. Sabotaged (a date ahead read as now): red. |
| `an_older_peer_ignores_an_ask_among_positions` | An ask does not open as a position, and a peer of the version before, whose `take_places` was `take_rows`, takes the positions of a list holding one and skips the ask. Sabotaged (a row that does not open refuses the list): red. |

## `config/country` — the country this machine says it is in (3)

| Test | What it proves |
| --- | --- |
| `a_region_is_believed_where_its_clock_is` | The region of the system counts where the clock's time zone is one of that country. |
| **`red_team_a_clock_and_an_address_that_disagree_say_no_country`** | With no country chosen, a clock of one country and an address seen in another say none; a country chosen by hand stays. Sabotaged (`scripts/sabotage/countries.json`): red. |
| `where_a_machine_was_seen_is_kept_until_it_changes` | The country the coordinator saw is written when it changes and read back. |

## `config/copies` — how copies are placed, and what this machine says (6)

| Test | What it proves |
| --- | --- |
| `the_hosts_availability_is_cheapest_unless_chosen_and_survives_a_save` | The hosts-availability key is `cheapest` when absent and then not written (an older binary would refuse the key); `99` reads as 99 %, round-trips through a save, and a level not offered (`99.99`) is refused naming the six. |
| `a_machine_declares_nothing_unless_it_says_so_and_a_save_keeps_it` | The declared-availability key is off when absent and then not written; `99.9` reads as 999 per mille and survives a save; `off` is nothing; `best`, `cheapest`, `99.99` and any other word are refused. |
| `where_copies_go_and_the_zone_are_written_only_when_chosen` | `copies_where` is `anywhere` and `zone` is `auto` when absent, and then neither is written; `3` and `5` survive a save; `zone = off` says no band; `copies_where = 4`, `zone = 6` and a city's name are refused. |
| `where_this_machine_is_stays_unsaid_until_chosen` | `locate` is `off` when absent and then not written, so an older program still reads the file; `approximate` and `exact` survive a save; any other word is refused. |
| `answering_where_this_machine_is_is_off_until_chosen_and_kept` | `answer_locate` is off by default and when absent, and then not written; `on` survives a save, `off` is off, and any other word is refused. Sabotaged (not written): red. |
| `a_summer_clock_moves_no_machine_to_another_band` | Paris is in band 2 and Sydney in band 5 in January and in July: the band comes from the standard offset. By the day's own offset every machine of western Europe would change band twice a year. |
| `a_country_is_written_only_when_chosen_and_a_save_keeps_it` | `country` is the clock's when absent and then not written; one chosen and `off` survive a save; a word that is no country is refused. |

## `file` — the `key = value` form, and where a portable home keeps its folder (21)

`src/config/file.rs`.

| Test | What it proves |
| --- | --- |
| **`a_split_in_the_config_file_overrides_the_default`** | The point of the field, and the reason the ratio stopped being a constant. Without it the network cannot be tuned to the machines actually in it — a pool of phones needs a different split from a pool of servers, because a phone under `keep` has released its data and costs the network three copies rather than two — and the argument for each number lives in a commit message instead of a file. Also checks the absent case: no line means the network's default, not nothing. |
| **`red_team_an_impossible_split_in_the_config_file_is_refused_where_it_enters`** | `split = 30/0` divides by zero the first time somebody runs `itsanas keep`, and the daemon is usually what holds the store open when they do. Refused when the file is *read*, in the same breath as the listen address, because a value that cannot work must never reach the arithmetic that assumes it can. What it catches is a parser that takes the two numbers itself and leaves the check to `Split::new`'s callers, which is how a validated type ends up with an unvalidated door. The refusal has to show what a split looks like, or the person fixing it is guessing. |
| **`red_team_a_node_cannot_grant_itself_a_more_generous_split`** | Nothing on the network enforces the bargain yet, so `itsanas keep` refusing an unearned limit is the only live check, and it reads this field. Accepting `split = 1000/1` would switch it off with a text editor where it used to take a rebuilt client. Found by an audit of the change that introduced the field. Checks `31/69` and `301/700`, one part in a hundred and one in a thousand over, so a comparison that divides and rounds is caught too; stricter (`25/75`) and equal (`3/7`) still load. |
| `a_portable_homes_folder_moves_with_the_drive` | In a home holding the `portable` marker, a folder beside it is saved as `../Fichiers` and loaded back under wherever the drive is mounted next (`E:` on one computer, `/Volumes/KEY` on a Mac); without the marker the folder is saved as it is. Sabotaged (written absolute): red. |
| **`an_unknown_setting_is_an_error_rather_than_being_ignored`** | A silently discarded typo is how a node ends up pledging nothing while its operator believes it pledged a terabyte. |
| **`red_team_an_announce_nobody_can_dial_is_refused_where_it_enters`** | `announce` is published to every machine of the account, so a wrong value is a wrong address on all of them. `0.0.0.0:9797` is the obvious slip — it is what `listen` says on every node — and tells peers to dial nothing; loopback and `localhost` are worse, because they resolve on every machine, so each member dials *itself*, authenticates against its own device id, and reports the wrong machine as unreachable. Refused when the file is read, alongside the listen address. |
| `an_announced_address_survives_the_round_trip_through_the_file` | Written by `itsanas announce`, read back by the daemon at the next start. A setting that rendered and did not parse would leave a node publishing its LAN address again after a restart, with nothing saying so. |
| `a_malformed_line_names_its_line_number` | Errors are actionable. |
| `a_config_round_trips` / `comments_and_blank_lines_are_ignored` / `several_peers_accumulate` / `a_missing_file_reads_as_defaults` | The format works. |
| **`a_listen_address_nobody_can_bind_is_refused_when_the_file_is_read`** | A `listen` line was stored without being parsed, so `listen = localhost:9797` was accepted and failed later at `serve`. Under systemd with `Restart=on-failure` that is a unit dying every thirty seconds with the reason in a journal nobody opens. The test carries its own control: the same file with a bindable address must still load. |
| `an_address_that_loads_is_stored_exactly_as_written` | Validation does not rewrite the value. IPv6 has several spellings of one address, and a node that publishes one form while its owner reads another has two answers to one question. |
| `reserve_is_on_unless_the_file_says_off` | `reserve` is on by default, also for an old config without the line, and not written; `reserve = off` reads and writes back; any other value is refused. |
| `placement_is_everyone_unless_the_file_says_measured` | `placement = everyone | measured`; absent means `everyone`, and the setting round-trips through the file. |
| **`red_team_an_unknown_placement_is_refused_naming_the_two_choices`** | Any other value is refused where the file is read, naming both choices. |
| **`red_team_a_save_never_rewrites_the_old_config_in_place`** | Saving a config replaces the file by name and never writes into the old one: a hard link to the old config still reads the old username, the new config loads, and nothing is left beside it. |

## `homes` — where a node's home is (4)

`src/config/homes.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_an_instance_name_cannot_leave_the_home_directory`** | `itsanas --instance NAME` joins the name onto the home directory, and `install/clean.sh --instance NAME` deletes what it names. A `/`, `\` or `..` let through would open — or erase — a directory that is no instance's. Refused, not cleaned: `../etc`, `a/b`, `..`, uppercase, an edge dash, a space, 33 characters, the empty name, and `passphrase`, because `~/.itsanas-passphrase` is the default node's passphrase file. |
| `an_instance_lives_where_provision_sh_puts_it` | `provision.sh --instance x` installs into `~/.itsanas-x`; a CLI that mapped the name anywhere else would open an empty home beside the installed node and report a node that is not there. |
| **`red_team_a_node_under_the_other_home_variable_is_found`** | `stranded_node` finds a node at the same place under the other of `HOME` / `USERPROFILE` only when the chosen home holds none, and not without another home. The check behind the CLI's refusal to mint a second identity. Sabotaged (never found): red. |
| **`red_team_on_windows_the_profile_wins_over_home`** | `provision.ps1` builds every node home from `$env:USERPROFILE`; `HOME` is not a Windows variable, but Git Bash sets one and some installs make it permanent. Preferring `HOME` there made the CLI and the script name two different `~/.itsanas-NAME`. On Windows the profile wins, elsewhere `HOME`, and an empty value is no home. Sabotaged (HOME first everywhere): red. |

## `values` — addresses and sizes as a person types them (6)

`src/config/values.rs`.

| Test | What it proves |
| --- | --- |
| **`a_nonsense_size_is_refused_rather_than_read_as_zero`** | Reading "ten gigabytes" as 0 would silently disable hosting. |
| `an_overflowing_size_is_refused` | `999999999999T` does not wrap. |
| `sizes_parse_the_way_people_write_them` | `500`, `1K`, `2MB`, `10G`, `1TiB`. |
| `sizes_format_readably` / `formatting_never_panics_at_the_extremes` | Output is legible at every magnitude. |
| **`a_quoted_price_parses_back_to_no_less_than_the_price`** | A refusal names the pledge that would make a request legal and the command that sets it. `format_size` floors to a tenth, so at 30/70 the price of 31 GiB (72.33 GiB) read "72.3 GiB" and pledging exactly that was refused again; and the suggested `--pledge 93.0 GiB` never parsed at all. The quote is now a whole unit rounded up, and this checks it reads back as no less at every remainder — and pins `73G`, the figure the documents use. |

# `itsanas-android` — the JNI boundary (38)

`src/lib.rs` (the entry points), `src/pace.rs` (the plan), `src/whereabouts.rs` (where the phone is, and whether it was asked), `src/folder.rs`, `src/update.rs`, `src/tests.rs` and
`src/tests/`. The only crate that relaxes the unsafe lint, and the only one whose
contract is with another language. What every shell shares (the account, the
devices, the limits, the machines to dial) moved to the `itsanas-cli` unit tests
below, which run against a real coordinator in-process (`itsanas-cli`'s `testing`
module; `itsanas-coord`, `hostile` for `bound_devices`). **The Kotlin is tested only by the end-to-end protocol** (`scripts/android-e2e.sh`, the `e2e` job of `.github/workflows/android.yml`, `android/app/src/androidTest`): the page and the native screens driven on an emulator against a local coordinator. `UpdaterTest` (an answer with no end), `RowPressTest` (a file whose row changes under the finger is chosen and opened all the same), `ShareTest` (a share goes in once; words shared into the locked application are in clear once however often its screen is made again, and not at all once taken) and `ForgotTest` (the words open the account with nothing kept for the background) are among them. On the last run of that job, `WelcomeTest` and `NameTest` (Welcome, the account question, the username check: refused, free, unreachable) were green; the Compose-driven classes (`PassphraseTest`, `WordsTest`, `JoinedTest`, `FilesTest`, `SessionTest`, `SettingsTest`, `LogoutTest`, `ForgotTest`) had not yet been seen green (the words screen was reached; the tap on "I have them" landed off screen, fixed since). `WordsTest.the_words_survive_a_rotation_and_a_night_mode_change` is `@Ignore`d: the words on screen differed from the engine's after a rotation, unexplained. `WorkerTest` is the app closed: left with Home, a pass runs under a job and neither a notification nor a service in front is there; a photo added to the phone’s library sends the chosen folder by itself, the job started by the system; an account the system closed is opened again, one the person closed is not; a passphrase that opens nothing is tried once; the pass asked on leaving is expedited (Android 12+, `WorkerTest.the_app_left_asks_an_expedited_pass`), and a delayed photo pass never is, which WorkManager would refuse (`WorkerTest.red_team_a_delayed_photo_pass_is_never_expedited`). `SendNowJobTest` (Android 14+) is "Send now": `SendNowJobTest.red_team_send_now_runs_a_user_initiated_job_whose_notification_ends_with_it`, `SendNowJobTest.red_team_a_backup_job_the_person_stops_leaves_the_rest_owed_and_is_not_rescheduled` (stop reason 13, the user's) and `SendNowJobTest.red_team_a_backup_job_and_a_pass_never_run_a_round_at_once` (the pass is `busy`). `PhotosTest` is the Photos screen and the search: `PhotosTest.the_photos_are_shown_by_month_opened_and_their_thumbnails_go_with_the_account` (pictures, a film, a photo cut short and a file that is no picture; one opened, swiped, seen closer, deleted to the trash; nothing in clear on the disk; signing out leaves no thumbnail), `PhotosTest.a_live_photo_is_one_photo_with_its_film` (the engine's own answer, whose keys come in no useful order), `PhotosTest.a_photo_that_is_elsewhere_says_so_and_asks_again` (a list where some are made to be elsewhere, and no machine answers), `PhotosTest.a_photo_the_account_let_go_of_is_drawn_from_the_phones_own_library`, `PhotosTest.a_photo_is_drawn_the_way_the_phone_was_held`, `PhotosTest.a_library_of_twenty_thousand_photos_is_read_and_scrolled_to_its_end`, `PhotosTest.the_application_opens_on_the_photos_until_told_otherwise` and `PhotosTest.a_file_is_found_by_its_words_whatever_its_accents`. `UpkeepTest` reads the rows Android says itself: `UpkeepTest.a_phone_that_restricts_the_app_s_battery_says_so_in_upkeep` (AppOps `RUN_ANY_IN_BACKGROUND`) and `UpkeepTest.a_rare_standby_bucket_is_said_in_upkeep` (from the rule: Android puts the app the tests run in back to "active" whatever `am set-standby-bucket` says). `BackgroundKeyTest.red_team_the_background_keeps_the_passphrase_only_while_the_person_lets_it`: a new account keeps its passphrase for the background, sealed by the keystore; turned off, the copy goes and an unlock keeps nothing; on again, the next unlock keeps it. `BackgroundKeyTest.red_team_nothing_kept_still_enrols_and_a_new_passphrase_ends_the_fingerprint` (red team of 2026-12-18): with nothing kept the passphrase typed is still there for a fingerprint to enrol, and a new passphrase turns the fingerprint off, whose old copy would otherwise be taken for the good one; the fingerprint is asked again over a node the background reopened (`closed`). `SendNowJobTest` grants notifications for the rest of the run, so it sorts after `PermissionsTest`, which needs every permission refused, and `E2e.wipe` clears the app's notifications. Their sabotages are `scripts/sabotage/send-now.json`; `android-e2e.sh` prints each failed scenario as cargo does, for `sabotage.py`. `DocumentsTest` is ITSaNAS in the file picker of the other applications, called as the system calls it: a file read whole and anywhere in it, what is saved in the account once closed and never before, a save closed after the account was locked kept and put in at the next opening, an id that climbs refused, nothing shown once Settings says no, a delete that goes to the trash, a file renamed or deleted while it is saved, two saves put off of which the last is the file, another machine's edit never written over, and what a process that ended left put beside; and on the Files screen a new folder, several files added at once with two of one name, all chosen, deleted and brought back, and a file saved out whole or not at all. `FolderGesturesTest` is what a person does to folders there: one copied, moved and saved whole with the folders in it, none offered to go inside itself, one freed leaves what is always here; a photo taken goes into the folder shown, one the account refuses waits, one no screen came back for goes in at the next start and never into another account; a photo opened with the next one beside it; the search from the application's icon, asked once; and a part short of a copy said as a part. `BackgroundKeyTest` also holds the fingerprint: a question the system takes away is asked again, a refusal is not; a Keystore that does not answer is not a key that is gone; the passphrase's screen leads back to it; one lost with nobody asking opens nothing until the passphrase is typed and shows the account to no other application. `PaceTest` holds the decisions as functions: how long a pass hosts, whether another follows, what counts as silence, and a folder read again once the person has left it (`PaceTest.a_folder_read_again_never_takes_the_person_back_to_the_one_they_left`). An emulator has neither a maker’s battery screens nor a night: those are read on a phone (HANDOVER §8 29). What is tested here is deliberately
thin: the behaviour underneath belongs to the crates that own it, and repeating
it through a JNI call would test the same thing twice. What cannot be tested
anywhere else is the *shape* — field names Kotlin parses by string, and a
failure that has to arrive as a sentence rather than a crash.

The real test of this crate is the one in `docs/PORTING.md` §4: an account
restored from twenty-four words on an Android 15 emulator, five files pulled
from a host over a real socket, and one of them opened.

| Test | What it proves |
| --- | --- |
| **`red_team_unlocking_while_the_sync_service_holds_the_node_opens_nothing_twice`** | The owner's phone stuck on Unlock (2026-10-31): the sync service kept the node open in the process and a second open was refused as "already open", the automatic unlock and the typed one alike. `open_into` answers the node already held for that home, and lets go of another before opening. Sabotaged (opening before letting go, no reuse, as before): red with the phone's own error. |
| **`red_team_the_phone_installs_only_the_apk_the_signed_release_names`** | The application's own update (`checkUpdate`, `checkApk`): a newer signed release's APK is offered with its size, the downloaded file is accepted only when it is that APK, a file changed after the check is refused, the running version is not offered, and another key's release is an error. Sabotaged (`check_file` dropped): red. |
| **`a_plan_is_reported_with_the_names_kotlin_reads`** | The field names are a contract with another language, and a rename here fails silently over there — the application would show an empty reason and no interval, and nothing would say why. |
| `the_phone_plan_reads_the_machine_s_interval` | The phone's plan reads the pace chosen for it from the control file of its node's home: none is the policy's quarter of an hour, `interval 600` is 600 s, `interval 30` and `live` are a minute outside application mode and `live` 30 s in it; on a metered link it stays once a day. Sabotaged (the choice left out of the phone's settings): red. |
| `the_phone_listens_for_an_ask_only_when_it_answers` | The phone's background job hears the account at every pass (`placeListens`) only when `answer_locate` is on and its position is not off. Sabotaged (the switch alone): red. |
| **`asking_a_closed_node_says_so_rather_than_crashing`** | Every entry point can be called before an account is open, because Android restarts a process whenever it likes. It has to answer with a sentence a person can act on, not with a panic crossing into the JVM. |
| **`red_team_a_new_or_restored_phone_node_is_on_the_official_coordinator`** | `restore_account` and `open_into`, the bodies of `login` and `open` (a new account comes through `login` too), with the network the shims pass: the node carries exactly the official coordinator (`itsanas.ngas.fr:9898`) and its pinned device, in memory and in the saved config. The app has no field for another coordinator any more (`setCoordinator` is gone), so an address typed on a user's say-so cannot send the account to someone else's network. Sabotaged three ways (no `pin` on open; none on restore; `network()` answering another by default): red. |
| **`red_team_a_release_build_cannot_be_pointed_at_another_coordinator`** | `useCoordinatorForTests` exists on both sides so Kotlin and Rust agree on the native calls, and it refuses unless compiled for debugging, since it is what the row above forbids. A source check holds the shim to `cfg!(debug_assertions)`. Sabotaged twice (the `debug_build` test; the shim passing `true`): red. |
| `the_passphrase_rule_is_the_core_s` | `passphraseRule` answers the core's two numbers. |
| **`red_team_the_unlock_screen_checks_the_passphrase_when_the_node_is_already_open`** | `open_into` with the node already held judges what was typed against the keystore, keeps the node open on a wrong answer, and answers as before on the right one. Sabotaged (the check dropped): red. |
| **`red_team_an_engine_whose_page_was_left_asks_nothing`** | Leaving a page does not stop its engine, which may still be checking the connection: once the page is left, its engine is told the screen was closed instead of asking, so its 24 words cannot replace the ones on screen. The Unlock screen, which has no page, still asks. Sabotaged. |
| **`red_team_opening_a_phone_finishes_what_a_logout_or_a_removal_left`** | `open_into` withdraws the device a logout with no network could not, and removes an erase cut short, whichever way the node got onto the phone. |
| **`red_team_a_phone_says_its_files_are_not_safe_yet`** | `status_of` says `safe:false` and `copiesWanted:2` for a file on the phone alone, from the rule the CLI uses, and `safe:true` for an empty account. |
| **`red_team_a_phone_says_a_machine_failed_its_storage_check`** | `status_of` says `failing:0`, then `failing:1` once a machine fails a storage challenge, from the same `machines_failing` the desktop's snapshot uses. |
| **`red_team_a_phone_says_its_vault_takes_no_write`** | `status_of` says `vaultRefuses` once a pledged vault refuses the write probe. |
| **`red_team_a_phone_says_its_disk_no_longer_holds_its_pledge`** | `status_of` says `pledgeShort` once the disk cannot hold the pledge, for the line on the Files screen. Sabotaged (always false): red. |
| **`red_team_a_phone_says_it_has_reached_nobody`** | `silentFor` is null on a first look, which starts the wait, so a phone whose sync never runs still ages; a round with no machine starts it too, and two days later `status_of` says so. A round that reached a machine is recorded (asserted in the budget-of-nothing test). |
| **`red_team_a_folder_file_reaches_the_account_and_only_then_counts_as_seen`** | A copy that failed is asked for again; a copy that worked is read back from the account at its `Phone/` path and not asked for again. |
| **`red_team_a_photo_keeps_its_own_date_and_a_false_one_is_not_believed`** | A photo is dated in the account when it was taken, not when it was sent; a date of zero or yet to come is replaced by now. An older file put back in its place is its last version all the same. Sabotaged (no date passed; any date believed; versions ordered by the file's date): red each. |
| **`red_team_a_document_named_with_a_last_dot_reaches_the_account`** | A batch of `invoice.`, a copy that is gone and an ordinary file: two go in and the third is named in the answer; `invoice.` reads back, is not asked for again, and once gone from the phone is offered under the name it had there. |
| **`red_team_a_batch_of_photos_is_one_segment_not_one_each`** | Five photos imported in one batch add one segment to the chain, not five (issue 93), and the last of them reads back from the account. Sabotaged (`write_file` seals its own segment): red. |
| **`red_team_a_file_put_back_under_a_trashed_path_leaves_the_trash`** | A file trashed, then written again under the same path, leaves the trash, so the old delay never deletes the new file. Sabotaged (no `take_out` in `write_file`): red. |
| **`red_team_a_folder_listing_that_makes_no_sense_is_refused`** | Bad JSON, a non-list and a negative size are errors, never a folder with nothing new. |
| **`red_team_a_long_call_leaves_the_node_to_the_other_calls`** | A call holds the node lock only to take a handle: inside one, the lock is free. A sync round held it for minutes and the app froze behind it (field report 2026-12-06). Sabotaged (`body` run under the guard): red. |
| **`red_team_a_keep_of_zero_is_the_listing_alone`** | A budget of 0 survives the config file, and a real round against a sibling lists the file and fetches none of it. Sabotaged (0 taken for no limit): red. |
| **`red_team_two_rounds_asked_at_once_take_turns`** | Four rounds asked at once through `one_round` never run two at a time, now that the node lock no longer orders them. Sabotaged (no `ROUND`): red. |
| **`red_team_a_change_waits_for_the_round_that_holds_the_node`** | A Settings change asked while a round holds the phone's node waits for it and then runs, instead of answering "no account is open". Sabotaged (one try): red. |
| **`red_team_a_change_refused_for_a_running_round_says_so`** | A round that keeps the node past the wait is named in the refusal, not taken for a closed account. Sabotaged (`Failure::Closed`): red. |
| **`red_team_a_logout_waits_for_the_round_that_holds_the_node`** | A logout asked while a round holds the node waits for it (`lock_alone`) before erasing the home: the round watches its home for five seconds and it is never gone under it. Sabotaged (`lock`): red. |
| **`red_team_a_file_is_fetched_from_a_machine_known_only_from_the_coordinator`** | `get` dials who `sync` dials, through one `targets`: a real sibling that announced itself, nothing typed in, a metadata round that lists the file and a fetch that brings it. It said "no machine configured" beside a running machine, as the round had. Sabotaged (`config.peers` alone): red. |
| **`red_team_a_round_enrols_the_phone_and_reads_what_its_machines_pledge`** | A round enrols the phone with no step for a person (marker written, device live) and reads what the account's machines pledge, even with nobody to dial, and says so without mentioning an invitation. Sabotaged twice (no `ensure_enrolled`; no `refresh_others_pledged`): red. |
| **`red_team_a_write_asks_what_the_machines_lend_at_most_once_an_hour`** | A phone on an account above 10 GiB refused every `put` however much the owner's machines lend. A write now asks when the figure is missing or an hour old, and not otherwise; a coordinator that cannot be asked is remembered as asked, so a file added offline waits on a timeout once an hour. Sabotaged three ways (no call; no age check; nothing remembered): red. |
| **`red_team_files_written_by_a_phone_that_logged_out_reach_the_next_login`** | Why withdrawing a phone is safe: it writes a file, pushes it to a real sibling and logs out; a new login dialling that sibling lists the file and reads it. The check before the logout says `onlyHere` 0, after its own round, so nobody is warned for nothing. Sabotaged twice (the new login asks the host for no claims: its roster refuses the old phone's chain, and the file is listed and cannot be read; coverage read before the round): red. |
| `a_phone_with_no_machine_is_told_its_files_are_only_here` | `logoutCheck` with nobody to reach says every piece is only here, and closes nothing. |
| **`every_kotlin_native_call_has_its_rust_entry_point_and_back`** | Reads `Native.kt` and `lib.rs`: every `external fun` has its `Java_fr_ngas_itsanas_Native_*` and back. A name on one side only compiles on both and fails on the phone at the first tap with `UnsatisfiedLinkError`, and no CI job runs the app. Sabotaged by renaming `withdrawDevice`'s export: red. |
| **`red_team_leaving_a_screen_is_no_failure`** | Reads the Kotlin: whatever catches `Throwable` lets the end of a screen that was left through, or a delete that worked is said, over the next screen, to have failed. `PaceTest.red_team_a_screen_left_during_a_delete_says_no_failure` runs it on the emulator with the work held. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_a_file_is_chosen_without_a_gesture`** | Reads the Kotlin: the row with a long press says so to TalkBack, and whether it is selected; `RenameTest` chooses its file that way. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_why_a_round_moved_nothing_is_said_in_the_phones_language`** | Every reason the policy gives for a round with the application open has its words in the phone's languages: a French screen was told in English that its connection is metered. Sabotaged (said as it comes): red. |
| **`red_team_words_are_not_left_in_sight_nor_a_release_signed_with_another_key`** | Read in the sources: the last screen of secrets lifts the protection from captures and not the first, the words are cleared from a clipboard the application is told nothing of, and `build-apk.sh` refuses to publish without the key of the published ones. Sabotaged (each undone): red. |
| **`red_team_what_has_no_room_is_not_asked_for_and_is_said`** | A file larger than the room the account has is not copied out of the phone, the smaller one after it is, and the answer names what was left out. Sabotaged (`scripts/sabotage/audit-0-1-34-cli.json`): red. |

# `itsanas-ios` — the C boundary (30)

`src/lib.rs`, `src/host.rs`, `src/c.rs`. The iPhone's twin of `itsanas-android`:
what both phones ask the core is `itsanas_cli::phone`, and the `itsanas-android`
tests above exercise it; what is tested here is the boundary itself. **The Swift
is tested by `ios/ITSaNASTests`** on a simulator, in the `ios-app` job
(`scripts/build-ios.sh ci`), against the core linked into the app ([IOS.md](IOS.md)),
**and by the hand test's UI tests, `ios/ITSaNASUITests`** (`scripts/iphone-e2e.sh`,
run by the same job after the unit tests): the debug app on a simulator, pinned
to a coordinator the script starts, logs in to an account a computer made (a
node on the Mac, `register --recovery`, holding four files), and does steps 1 to
4, 8 and 9 of the hand test as a person would (step 5 is a person's: the
simulator's enrolment change seals nothing away). Each scenario starts from a phone
with nothing on it; a failure stops with its consequence, the screen's texts
and a screenshot in `result.xcresult`.

| UI test (`HandTest`, `FreeTest`, `FileEditsTest`, `RollTest`, `SelectTest`, `SearchTest`, `AlwaysTest`, `OrderTest`) | What it establishes |
| --- | --- |
| `test1_anExistingAccountOpensOnThePhone` | Step 1: Welcome, "I already have an account", the name, the passphrase in the native question, and the file list opens. |
| `test2_aFileFromAComputerIsListedAndOpens` | Step 2: a file the computer holds is listed after Sync, and tapping it fetches it and opens the share sheet. |
| `test3_theTrashRestoresAndDeletesForGoodOnceTheOwnerConfirms` | Step 3: a deleted file leaves the list for the trash with its days, Restore brings it back, and a delete from every machine asks who is there (the passphrase, or a finger) before it leaves the trash and the list after a round; the script then finds it gone from the computer, and the other file still there. |
| **`test4_touchIDOpensForTheRightFingerOnly`** | Step 4: with the fingerprint on, coming back from the home screen asks a finger; one that is not enrolled leaves the passphrase field, which opens; the enrolled one opens. Fingers are the simulator's (`notify_post` of BiometricKit's notifications); the fingerprint switch is tapped by coordinate only after two snapshots agree and its whole frame is visible, avoiding WebKit's unreliable switch hittability. |
| `test8_settingsHidesWhatAnIPhoneDoesNotDo` | Step 8: Settings, its sections opened, shows no Disks, no USB key, no Advanced, no lending of space, and no empty section where that would be. |
| **`test9_signingOutLocksTheAppUntilThePassphrase`** | Step 9: Sign out asks, then locks the app; opened again, it asks for the passphrase. The passphrase field is there only once the Keychain has answered: under a finger on its way to it, the account opened and the passphrase went into the files' search. It found that the page's `window.confirm` answered "no" unseen on an iPhone (the web view had no `WKUIDelegate`), so Sign out did nothing. |
| **`FreeTest.testFreeUpKeepsAFileNoOtherMachineHasProvedItHolds`** | Free up, as Android's `FreeTest`: the file from the computer, fetched and freed on the phone, stays, and the line above the list says it was kept, since the account has one computer and a file goes only once two machines have proved they hold it. |
| `FileEditsTest.testAnEarlierVersionComesBackFromTheVersionsScreen` | Versions, as Android's `VersionsTest`: a file the computer put twice lists its earlier version on the iPhone's Versions screen, and a tap on it brings it back as a third version, the file now. |
| `FileEditsTest.testARenamedFileLeavesItsOldName` | Rename, as Android's `RenameTest`: a file renamed from its swipe takes the new name and leaves the old one off the list; the script then finds the new name, and not the old, on the computer. |
| `RollTest.testTheLibraryGoesToTheAccountOnceTurnedOn` | *Photos of this iPhone* turned on in Settings, iOS asked and answered: the simulator's photos are sent, and the script finds them on the computer under `Phone`. |
| `SelectTest.testTwoFilesAreSharedTogether` | Select, two files chosen, Share: nothing can be shared before one is chosen, and the system's sheet is given both. |
| `SearchTest.testAFileIsFoundByAWordOfItsName` | The Files screen's search: the words of a name in any order and case leave that file alone in the list, Rename on it asks over the search, and the folder comes back when the words go. |
| `AlwaysTest.testAFileIsKeptAlwaysAndIsAmongTheRecentOnes` | A long press keeps a file always on the iPhone, which its row then says; the clock of the search field lists the files that came last, that one among them. |
| `OrderTest.testAFolderIsPutInTheOrderAskedAndAFileSaysItsDetails` | A folder is listed by name, the other way round when Name is chosen again, and a long press on a file opens its details: its whole name and its size. |
| **`red_team_a_file_shared_on_an_iphone_replaces_none_of_the_account`** | A file shared into the iPhone's app goes in beside the one of the same name, whatever its case, and two of one name shared together are two files. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |
| **`red_team_no_alert_of_the_iphone_is_lost_with_its_screen`** | Reads the Swift: one function presents every alert, on the screen in front, once nothing else is on it. iOS drops one presented by a screen that was left, without a word. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |
| **`red_team_a_file_picked_on_an_iphone_is_kept_until_it_is_in_the_account`** | Reads the Swift: a file picked with + is kept with the path it was picked for before it is written; `CoreTests.testRedTeamAPickedFileWaitsWithItsPathUntilItIsInTheAccount` runs the keeping on the simulator. Sabotaged (`scripts/sabotage/audit-3-apps.json`): red. |

The UI tests run on the Mac job only, so their sabotages cannot be plans in
`scripts/sabotage/` (that job runs on Linux): the core's side of them is the
red-team test `red_team_a_release_iphone_build_cannot_be_pointed_at_another_coordinator`
below, and the app's side is read in the Mac job's log.

| Test | What it establishes |
| --- | --- |
| `an_answer_is_an_envelope_the_app_can_read` | An answer is `{"ok": …}`, and a call with no account open is `{"error": "<sentence>"}` and nothing else: the app reads one string, never a return code beside it. |
| **`red_team_a_missing_string_is_refused_not_read`** | A null passphrase is refused as not given, never read as the empty passphrase; a null home is no home; freeing null does nothing. Sabotaged (null read as ""): red. |
| `a_remembered_passphrase_comes_back_until_it_is_forgotten` | The Keychain side of the service keeps the passphrase and forgets it at Sign out; refusing to keep it failed a step of setup, and the new account with it. |
| **`red_team_a_passphrase_that_does_not_open_is_not_remembered`** | A mistyped passphrase is not kept, one that opened is, the kept one opens the account again, and a forgotten one opens nothing. Sabotaged (kept before the check): red. |
| `a_background_pass_runs_with_touch_id_on` | The finger locks the screen, so a round iOS grants still opens the account. Sabotaged (reads as the engine does): red. |
| **`red_team_touch_id_on_seals_an_item_to_the_fingers_enrolled_then`** | Turning Touch ID on seals an item to the fingers enrolled then, which iOS deletes when one is added (the unlock screen reads it after the finger); turning it off or signing out removes it. Sabotaged (nothing sealed, or the item left behind): red. |
| **`red_team_a_finger_enrolled_after_touch_id_was_turned_on_opens_nothing`** | The first finger after Touch ID is turned on records which are enrolled; the same set opens again, another set or none does not. Sabotaged (any set opens): red. |
| **`red_team_touch_id_on_makes_the_unlock_screen_ask_for_a_finger`** | With Touch ID on the screen is told to ask for a finger, and with it off it is not; otherwise the app opens for whoever holds the phone. Sabotaged (never asks): red. |
| `a_background_pass_opens_with_what_is_remembered_and_goes_for_a_round` | Nothing kept: no round. A kept passphrase opens the account, the round is tried, and the node is left to the app to close. |
| `a_background_pass_deletes_what_the_trash_has_held_long_enough` | A file past its days is deleted in the pass, with the app closed. Sabotaged (no trash): red. |
| **`red_team_a_left_pages_news_does_not_close_the_next_page`** | A `closed` left in the mailbox by the last page is not read by the next one, which would close as it opens. Sabotaged (old news kept): red. |
| **`red_team_free_up_on_an_iphone_keeps_a_file_no_other_machine_holds`** | `itsanas_release` on a file only this phone has answers `freed: false` and "Kept here", and the store still reads the file: Free up on an iPhone never loses the only copy. Sabotaged (`freed` answered without asking the store): red. |
| `a_trashed_file_leaves_the_list_comes_back_and_can_be_deleted` | Through the C entry points against a real node: a file in the trash is not listed, the trash shows it, restoring brings it back, and a delete from the trash does not come back. |
| **`red_team_touch_id_keeps_the_passphrase_from_the_engine`** | With Touch ID on, the engine is told no passphrase is remembered and a passphrase the page changes is kept; turning it off keeps the passphrase; Sign out turns it off. Sabotaged (the engine reads it; Sign out leaves it on): red. |
| **`red_team_a_link_that_opens_the_app_is_shown_and_does_nothing`** | Another scheme, another host or a link too long is not kept; an invitation is offered to the page until it is answered, and the app is told to do nothing. Sabotaged (`scripts/sabotage/invite-36.json`: whatever comes is kept): red. |
| **`red_team_touch_id_with_nothing_remembered_stays_off_and_says_so`** | With no passphrase to guard, Touch ID reads as off and the app is told. Sabotaged (an empty passphrase guarded): red. |
| `a_page_with_no_such_name_is_refused` | Only `setup` and `settings` start a page. |
| `a_reply_to_nobody_is_not_taken` | The app is told a reply to no question was not taken. |
| `the_header_declares_exactly_what_the_crate_exports` | `include/itsanas.h`, all Swift sees, names exactly the `extern "C"` functions of `src/lib.rs`. |
| **`red_team_a_release_iphone_build_cannot_be_pointed_at_another_coordinator`** | `itsanas_use_coordinator_for_tests`, which the UI tests need, is what the official network forbids a phone: the shim passes `cfg!(debug_assertions)`, no node of the crate is made or opened on anything but `network()`, a phone nobody pinned is on the official coordinator, and a refused pin moves nothing. Sabotaged twice (the shim says debug; `open` on the official network directly): red. |
| `a_question_reaches_the_app_and_its_answer_reaches_the_engine` | A passphrase asked by the page's engine reaches the app through the mailbox, and what the app answers is what the engine gets. |
| **`red_team_a_stray_reply_cannot_answer_the_next_question`** | A reply to a question nobody asked, or a second reply to one already answered, is dropped and left nowhere: the next passphrase asked cannot be a secret its owner never typed. Sabotaged (a second reply taken; a reply to nobody kept): red. |
| **`red_team_an_iphone_engine_whose_page_was_left_asks_nothing`** | Once its page is left, an engine is told the screen was closed instead of waiting, and its question is taken off the app's screen. Sabotaged (the question left in the mailbox): red. |
| `a_close_asked_before_the_account_was_opened_again_leaves_it_open` | A close asked before the account was opened again leaves the node open, and a close asked after the last opening closes it. |
| **`red_team_a_round_on_an_iphone_leaves_the_files_list_answering`** | The file list answers while a round runs. Sabotaged (`ios.json`): red. |
| **`red_team_a_close_waits_for_the_round_that_holds_the_store`** | A close asked during a round answers once the store is let go, so the next opening finds it free. Sabotaged (`ios.json`): red. |
| **`red_team_a_close_outlasts_a_round_longer_than_its_wait`** | A round longer than one wait: the close waits again and the account ends closed, where it gave up and nobody heard it. Sabotaged (`ios.json`, one wait): red. |

# `itsanas-drive` — the account as a folder (41)

Two files, and they are tested for two different reasons.

`src/lib.rs` is the **projection**: given everything the account knows and a
directory somebody is looking at, what should appear. That is where the bugs
live — a prefix is not a directory, a path separator is not the same on both
sides, an absent file must still have a size — and none of it needs a
filesystem driver.

`src/projfs.rs` is the **binding**, written here rather than taken from
crates.io because `projfs 0.1.2` reaches `owning_ref 0.3.3` through `chashmap`
and that is RUSTSEC-2022-0040. Driving real ProjFS in a test needs the Windows
feature enabled, an administrator to enable it and a reboot, none of which
belong in a suite that has to pass in under a minute on a Raspberry Pi. So what
is tested is the three conversions that sit either side of the boundary and
would fail silently: the tests below are the ones whose failure Windows would
report as something other than itself. The binding as a whole is covered by
having been used — the account was browsed in Explorer on 2026-09-08.

Writing back into the folder is not built. The notification callback exists and
is deliberately unbound: honouring it means deciding what a local edit does to
an account several machines hold.

| Test | What it proves |
| --- | --- |
| **`red_team_a_refusal_reaches_windows_as_a_failure`** | Windows only. A refusal reaches ProjFS as a negative HRESULT: a bare Win32 code reads as success, and no new file could be created in the folder. |
| **`red_team_recycling_a_file_is_a_deletion_and_restoring_it_a_write`** | A rename to outside the folder deletes, one from outside writes, one inside renames. |
| `a_directory_alone_is_nothing_to_keep` | A directory created or closed is no change; a file inside one is. |
| **`red_team_an_editors_scratch_files_never_reach_the_account`** | Office locks, `.tmp`, half a download, `Thumbs.db` and `desktop.ini` stay out; real names that look close do not. |
| **`red_team_a_file_still_being_written_is_not_read`** | A change waits until its path is quiet, and a file written again waits again. |
| **`red_team_a_change_never_overtakes_the_one_before_it`** | Changes leave in order, even when the clock steps back. |
| `a_deleted_file_needs_no_read` | A deletion drops the write waiting before it. |
| **`red_team_a_wave_of_deletions_is_refused_however_slowly_it_comes`** | Most of the account, at once or a file at a time within an hour, is refused; saves still pass, and an hour later deleting works again. |
| **`red_team_a_deletion_that_cannot_happen_is_said_once_and_not_retried`** | What the store cannot do is reported once; a file an editor holds open is tried again. |
| **`red_team_a_save_by_renaming_a_scratch_file_keeps_the_new_bytes`** | Office's save, a scratch file renamed to the real name, reads the bytes from the disk. |
| `a_folder_renamed_or_deleted_takes_its_files_and_no_neighbours` | `a/` moves its files and leaves `ab/` alone. |
| **`red_team_a_rename_that_is_refused_deletes_nothing`** | A rename the account refuses leaves the file under its old name. Sabotaged (`drive.json`): red. |
| **`a_directory_is_a_prefix_several_files_share`** | An account stores paths, not a tree: nothing anywhere records that `Documents` exists, only that `Documents/report.pdf` does. A projection that does not invent the directory shows an account with sub-folders as an empty one. |
| **`a_file_that_is_not_here_is_still_a_file_with_a_size`** | The whole point of a virtual drive. A placeholder with no size shows as zero bytes, and somebody concludes their file is damaged rather than absent. |
| `a_name_that_merely_starts_the_same_is_not_inside_it` | `Photos-old` is not inside `Photos`. |
| **`the_separators_the_operating_system_uses_are_not_the_accounts`** | Windows hands back backslashes and the account speaks in slashes. Getting it wrong does not fail: the listing comes back empty, which reads as "the account is empty" rather than as "the path did not match". |
| **`a_guid_survives_the_round_trip_that_keys_the_cursor_map`** | Enumeration cursors are keyed by the sixteen bytes of the id Windows hands back, because keying them on a `uuid` would mean a crate for it. If that conversion were not injective, two open enumerations would share a cursor and Explorer would show one directory's entries inside another — with nothing in any log, because both lookups succeed. |
| **`a_directory_is_flagged_as_one_and_a_file_is_not`** | Windows decides whether to offer a folder or a file from one bit. Wrong, and a directory is unopenable rather than wrong-looking. |
| **`every_string_handed_to_windows_ends_in_a_nul`** | Every call in the binding takes a `PCWSTR` and walks it until it finds a zero. A `Vec<u16>` without one is a read past the end of an allocation, and it would work by accident most of the time. |
| **`red_team_a_file_shorter_than_windows_believes_is_refused_not_padded`** | The one a red-team sweep found, and the one the manual test could not. The placeholder's size is written once from the catalogue and nothing calls `PrjUpdateFileIfNeeded`, while the sync loop in the same process keeps adopting newer versions from peers — so a file that shrinks on another machine leaves Windows asking for the old length. `Source::read` returned `()`, so a short fill was invisible, and the whole buffer went to `PrjWriteFileData` regardless. The tail was **uninitialised heap**: most likely the plaintext of a file hydrated a moment earlier through the same allocator, arriving inside a different file. The buffer is zeroed now, `read` returns a count, and a short answer stops. **The `SAFETY:` comment above it said the tail was padding Windows discards** — the gate checks that a reason is written, not that it is true. |
| **`red_team_a_read_past_the_end_serves_nothing_rather_than_zeros`** | The same fault at its extreme: an offset past the content fills nothing at all. Padding would hand back a block of zeros that reads as a legitimate hole in a sparse file. |
| **`red_team_a_rename_to_a_scratch_name_deletes_nothing`** | Renaming `report.docx` to `~WRL0002.tmp` removes and copies nothing in the account, and the following rename of `~WRL0001.tmp` to `report.docx` only keeps `report.docx`. |
| **`red_team_a_link_moved_into_the_drive_is_not_followed`** | `files_to_keep` returns no file for a directory junction (Windows, `mklink /J`) or symlink (Unix) pointing at a folder holding `secret.txt`, while a real folder under the root still yields its file. |
| **`red_team_what_windows_calls_otherwise_is_still_the_accounts_file`** | A file or folder Windows reports in another case than the account's is the account's: a save, rename or deletion of `Photos` covers `photos`, and of two files that differ by case only the one shown is touched. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_folders_windows_takes_for_one_show_what_is_in_both`** | `Photos/a.jpg` and `photos/b.jpg` are in the one folder Windows shows, and of two names it takes for one, one is listed. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_windows_is_given_the_names_it_asks_for_in_its_own_order`** | A directory is given to ProjFS filtered by the pattern asked for, in its case-insensitive order, without the names Windows cannot hold: `dir *.pdf` lists the PDFs, a missing file does not exist, a file on the disk is listed once. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| `names_go_in_the_order_windows_lists_them` | Files and folders together, case left out, `ß` and `ı` not taken for `SS` and `I`. |
| `a_name_is_found_whatever_its_case_and_a_new_one_goes_in_the_same_folder` | The very spelling first, then another; a new file goes in the folder as the account spells it. |

## `folder` and `served` — a drive that follows the account, and the edits saved in it (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_stale_file_saved_leaves_the_other_machines_edit_beside_it`** | A file saved in the drive over an edit another machine made meanwhile leaves that edit beside it, as a conflict copy. Sabotaged (`scripts/sabotage/drive.json`): red. |
| **`red_team_what_changed_elsewhere_shows_and_an_edit_not_kept_yet_stays`** | What another machine changed shows in the drive, and a file edited here and not kept yet is not dropped for it. Sabotaged (`scripts/sabotage/drive.json`): red. |
| **`red_team_a_save_over_what_nobody_here_saw_sets_it_aside`** | A save over a version this machine never showed sets that version aside. Sabotaged (`scripts/sabotage/drive.json`): red. |
| **`red_team_what_windows_was_given_is_known_after_a_restart`** | The version of each file Windows was given is known after the drive restarts. Sabotaged (`scripts/sabotage/drive.json`): red. |
| **`red_team_a_file_renamed_before_its_save_was_read_keeps_the_save`** | A file saved then renamed, or a folder made then renamed, before the drive read the save: the account has the save, under the new name. Sabotaged (`scripts/sabotage/audit-2.json`): red. |
| **`red_team_a_save_made_while_the_drive_was_stopped_reaches_the_account`** | Files saved, made or renamed while the drive is not running reach the account when it starts; one changed on another machine too is kept beside; a file deleted meanwhile stays in the account. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_one_file_that_cannot_be_kept_does_not_cost_the_others`** | A folder moved in with one file another program holds: the others are kept, and the refused one is named. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_file_as_it_was_saved_is_not_read_again_and_an_edited_one_is`** | At each start the drive read whole every file ever saved in it: one of the size and date it had is not, one written since is, of the same size too. Sabotaged (all read; the size alone): red. |
| **`red_team_files_saved_together_are_one_segment_of_the_log`** | Nine files saved together are one segment, not nine that every machine fetches. Sabotaged (sealed at each): red. |
| **`red_team_a_folder_is_known_however_it_is_typed_and_another_is_asked_about`** | The drive's folder typed with a separator at its end or through another is the one shown before, or old files came back over newer ones; a folder that holds files and was never shown is refused without `--bring-in`. Sabotaged (what was typed compared; any folder begun on): red. |
| **`red_team_a_save_is_not_dropped_when_the_account_cannot_be_read`** | Changes due while the account cannot be read wait and are applied in order. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_rename_tried_again_does_not_come_after_the_save_that_followed`** | A rename refused for a moment is tried again before the save that came after it, which it would undo. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| `a_file_that_always_refuses_is_said_after_a_few_tries` | Five tries, then one line that names it. |

# `itsanas-placement` — unit tests (87)

## `nodeset` — where a chunk belongs (17)

| Test | What it proves |
| --- | --- |
| **`a_small_network_never_spreads`** | The direction that can do damage. Spreading three copies over two peers means one copy per chunk — a privacy preference turned into data loss, on exactly the networks least able to afford it. Walks every count below the threshold and asserts the answer is off. |
| **`the_threshold_is_where_a_holder_stops_getting_most_of_the_account`** | Nine candidates for three copies, because each then receives a third. The arithmetic is the reason for the number, so the number is pinned to it rather than chosen. |
| **`enough_machines_with_no_room_is_not_enough`** | The objection a count of machines cannot see. Nine peers offering a gigabyte each are nine peers; they cannot hold four terabytes three times over, and a threshold counting only machines says "on" while the data has nowhere to go. This is the condition that decides whether the largest contributor can be served at all. |
| **`not_knowing_the_capacity_blocks_rather_than_passes`** | Today's real state: a node learns its peers' pledges from the coordinator and nothing asks. An unknown treated as a pass is how a check comes to bless the one case it was written for. |
| `nothing_stored_is_not_a_reason_to_spread` | Zero copies or zero bytes means nothing to place, and spreading nothing is not a state worth entering. |
| **`removing_a_node_moves_only_that_nodes_share`** | The M5 exit criterion, and stronger than the usual phrasing: **zero** chunks move between two *surviving* nodes. With modulo hashing almost everything moves, which at real scale means re-uploading the whole network. |
| **`adding_a_node_only_pulls_in_its_own_share`** | The same property in the other direction. |
| **`distribution_matches_pledged_capacity`** | A node pledging 4× holds roughly 4× as many chunks, measured over 20 000 chunks across a 1:8 spread. Without this the "mutual" in mutual storage is a fiction and the small nodes carry the network. |
| **`no_floating_point_is_involved`** | Greps the module's own source for `f64`, `.ln(`, `.powf`. `f64::ln` is libm-dependent and two platforms can differ in the last ulp, which would make two machines disagree about where a chunk lives — silently, with no error. |
| **`placement_is_deterministic`** / **`the_answer_does_not_depend_on_the_order_the_set_was_built_in`** | Two peers given the same membership by different routes reach the same answer. |
| **`a_users_own_devices_always_hold_their_own_data`** | A user whose peers have all left must still be able to read their own files. |
| **`owner_affinity_does_not_starve_a_user_with_many_devices`** | Documents the deliberate current behaviour when a user has more devices than the replication factor — right for availability, wrong for durability, and the fix belongs with the repair loop. |
| **`one_enormous_node_cannot_take_over_the_swarm`** | The slot cap bounds how much of the network's data can be concentrated on the single machine most worth attacking. |
| **`different_owners_get_different_placements_for_the_same_chunk_id`** | Placement must not reintroduce the cross-user correlation that blinded chunk ids remove. |
| **`a_replica_set_never_contains_the_same_node_twice`** | Three replicas on one machine is one replica with extra steps, and would make the durability accounting a lie. |
| `identical_capacities_distribute_evenly` | No node is starved; none is favoured. |
| `a_swarm_smaller_than_the_replication_factor_returns_everyone` / `an_empty_swarm_places_nothing_rather_than_panicking` / `asking_for_zero_replicas_returns_none` | Edges. |
| `duplicate_and_zero_capacity_nodes_are_refused` | Malformed membership is rejected at construction. |
| `the_float_guard_lists_every_module_of_the_crate` | `no_floating_point_is_involved` scans the sources it `include_str!`s, and it listed `nodeset.rs` alone; the new modules do availability arithmetic, where one `f64` would make two machines disagree about a chunk. This test reads every `pub mod` in `lib.rs` and fails when the guard does not `include_str!` it, so a module added later cannot be left unscanned without a red test. |

## `repair` — noticing a chunk is running out of copies (13)

| Test | What it proves |
| --- | --- |
| **`a_chunk_nobody_holds_is_planned_for_rather_than_overlooked`** | The case that loses data. A chunk absent from the census would be invisible to repair. |
| **`a_swarm_too_small_to_meet_the_floor_raises_an_alert`** | Silence would mean a user believing they have three replicas when the network can only ever give them two. |
| **`a_chunk_with_a_single_copy_left_is_flagged_as_critical`** | The difference between "a node is having an evening off" and "one more failure and this is gone". |
| **`an_offline_node_is_not_a_reason_to_move_data`** | A sleeping node will come back. Re-placing its chunks would mean the network churns every time somebody shuts a laptop — but the shortfall is still reported. |
| **`repair_never_plans_a_deletion`** | An over-replicated chunk is wasted space; a wrongly deleted one is gone. The plan type has no deletion variant, and this test makes adding one a deliberate act. |
| **`repair_never_sends_a_chunk_to_a_node_that_should_not_hold_it`** | Otherwise repair slowly spreads every chunk to every node and capacity accounting stops meaning anything. |
| **`a_holder_that_has_left_the_swarm_does_not_count_towards_the_floor`** | Counting a decommissioned machine means believing in a replica that no longer exists. |
| **`the_census_counts_distinct_holders_not_repeated_claims`** | A peer answering twice must not inflate the replica count into a false sense of safety. |
| `one_missing_replica_produces_exactly_one_push_to_the_right_node` | The ordinary case, exactly. |
| `a_fully_replicated_chunk_needs_nothing` | No make-work. |
| `a_plan_is_deterministic_and_ordered` | Two nodes produce comparable plans, so an operator can diff two logs. |
| `an_empty_census_produces_an_empty_plan` / `nothing_is_planned_when_no_node_is_reachable` | Edges. |

## `uptime` — what this device saw of another, hour by hour (11)

Availability is measured here, on this clock, from this node's own sessions; the coordinator's `AvailabilityRecord` is never read. A ring of 672 hours (28 days) per device.

| Test | What it proves |
| --- | --- |
| **`hours_this_node_did_not_try_are_not_counted_against_a_device`** | A laptop this node never dialled for a day is not a laptop that was down for a day: an hour counts only when this node tried (or the device reached it), so a node that was itself asleep does not report its peers as absent. |
| `noting_the_same_observation_twice_changes_nothing` | `note` says whether anything changed, and callers write only then: a session that sees the same device many times in an hour costs one write. |
| **`a_clock_stepping_back_never_erases_the_history`** | A clock set back is ignored entirely, never a reset. Otherwise one bad NTP step would turn four weeks of evidence into "no history" and the device would drop out of every placement. |
| `a_forward_jump_past_the_window_starts_over` | The other direction: a jump forward past the window starts a fresh ring, because nothing in the old one describes the present. |
| `hours_older_than_the_window_fall_out_of_the_ring` | Slots are reused as the window slides; hour 673 does not still count hour 1. |
| `a_figure_needs_a_week_and_a_day_of_attempts` | No percentage until 7 days are known and 24 hours attempted. A device seen for three hours is "not enough history yet", not 100 %. |
| **`a_current_absence_past_the_window_reads_as_zero`** | A device seen 99 % of the time that has not been seen for longer than its lost-after window reads as 0, so a machine that died last week stops counting as a copy at once. |
| `the_longest_gap_is_between_two_sightings` | The gap that sets a device's window is measured between two seen hours inside the window; the open absence at the end is the other test's business. |
| **`unknown_availability_counts_as_unreachable`** | A unit with no figure counts as 0 (miss = 1 000 000 ppm). An unknown must never read as a pass; a fresh device is not a reliable one. |
| **`correlated_hosts_need_more_copies_than_independent_ones_with_the_same_averages`** | Two hosts that are each up half the time, but always the same half, miss the chunk half the time; two independent ones, a quarter. `miss_ppm` takes the worse of the independent product and the empirical share of hours when none was seen. |
| `a_union_sees_what_any_member_saw` | An account's own machines are one unit: attempted OR, seen OR, first hour the earliest, last hour the latest. |

## `liveness` — how long silence is believed (2)

| Test | What it proves |
| --- | --- |
| **`the_window_grows_with_a_hosts_own_history_and_never_past_thirteen_days`** | The window is twice the longest gap the device has shown, clamped between 7 days (`LIVE_FOR`) and 13 days (under `CONFIRMED_FOR`). A laptop that sleeps for a weekend is not lost on Monday; nothing is waited for longer than the confirmation lasts. |
| **`red_team_a_host_with_no_history_gets_the_floor_not_the_ceiling`** | Unknown history reads as the shortest window: believing a stranger for thirteen days would be the generous direction. |

## `roster` — who is a candidate, and in what order (4)

| Test | What it proves |
| --- | --- |
| **`red_team_ranking_weight_goes_only_to_proven_hosts_with_a_week_of_history`** | Slots 2 to 4 (availability quartiles) go only to a host that passed an audit and has a known figure. Otherwise an always-on Sybil would earn extra weight by existing. |
| `availability_quartiles_set_the_slots` | A proven host with a known figure gets 1 to 4 slots by quartile; one without gets 1. |
| `ineligible_hosts_are_ordered_but_not_ranked` | `order` lists every host (release needs the lowest-ranked holder even if it is now full); `ranked` lists only eligible ones. |
| `the_order_does_not_depend_on_how_the_roster_was_built` | The same hosts built in any order and with duplicates give the same ranking, so every own device computes the same answer. |

## `target` — how many copies are enough (11)

The goal: two other accounts, a miss probability of at most 1 % (10 000 ppm), at most 12 remote copies.

| Test | What it proves |
| --- | --- |
| `two_proven_reliable_accounts_satisfy_the_goal` | The ordinary good case reads satisfied and wants nobody. |
| `own_devices_count_as_one_unit_and_never_for_durability` | The account's other machines help availability as one unit and never count towards "two other accounts": a household is one disk failure away from nothing. |
| **`red_team_two_throwaway_devices_of_unknown_accounts_are_one_account`** | Every device whose account is unknown is one account, so two free keys do not make two accounts. |
| **`red_team_an_unproven_holder_satisfies_nothing`** | A record from a host that never passed an audit counts for neither durability nor availability. |
| `durability_needs_one_holder_seen_recently` | Two proven accounts, none seen within `LIVE_FOR`: not durable. |
| `the_cap_stops_the_search` | `want` stops at 12 remote copies and reports unsatisfied-but-capped, rather than recruiting every host for a chunk no host can make safe. |
| `distinct_accounts_come_first` | The first pass takes only hosts of accounts not yet represented, so the second copy lands with someone else. |
| **`red_team_two_holders_behind_one_router_count_as_one_for_availability`** | Two accounts each up 95 % at different hours: 0.25 % miss on two networks, 5 % (the better member) on one /24, and one household for durability; no known network groups nothing. |
| **`red_team_a_second_copy_goes_to_another_network_before_the_same_one`** | Between two new accounts, `want` passes over the better-ranked host on the held copy's network. |
| **`red_team_a_new_account_behind_the_same_router_is_not_a_new_household`** | A new account on the held copy's network is not a new household; `want` prefers the new network, and one household stays unsatisfied. |
| `a_satisfied_chunk_wants_nobody` | No make-work: placement only adds copies, and adds none when the goal is met. |

## `network` — "same network" as a proxy for hosts that go dark together (4)

§8 7c. What a host was seen from, as a prefix this node keeps to itself.

| Test | What it proves |
| --- | --- |
| `one_ipv4_slash_24_or_ipv6_slash_48_is_one_network` | /24 in IPv4, /48 in IPv6, a mapped IPv4 read as IPv4. |
| `a_private_range_is_never_the_public_one_with_the_same_digits` | Private ranges are their own /24, unique-local IPv6 its /64, and the tag keeps them apart from public prefixes. |
| **`red_team_an_overlay_or_a_loopback_address_names_no_network`** | 100.64.0.0/10 (Tailscale, CGNAT), loopback, link local, unspecified and broadcast group nothing: one key for a tailnet would make a world-wide fleet one unit and ask every chunk for the cap. |
| `the_store_encoding_round_trips_and_an_unknown_tag_groups_nothing` | The 17 store bytes round-trip; an unknown tag or a short row reads as no network. |

## `release` — which copy may be given back (4)

| Test | What it proves |
| --- | --- |
| `release_picks_the_lowest_ranked_holder_and_only_with_margin` | A holder is named only if the others still leave one account more than the goal and a quarter of the goal's miss probability. |
| **`red_team_a_holder_whose_loss_breaks_the_margin_is_skipped_for_the_next`** | The lowest-ranked holder is not released if that breaks the margin; the next one is considered. |
| **`red_team_concurrent_own_devices_never_release_below_the_goal`** | Every own device computes the same single holder, so two machines of one account releasing at once cannot take two copies away. |
| **`red_team_own_devices_and_unlisted_holders_are_never_released`** | Only strict-evidence off-account holders can be named; own devices and holders the caller did not vouch for never are. |

---

## `tier` — how available the hosts of an account's copies must be (6)

The level a member chooses is an order, never an exclusion: hosts that meet it come first and the others follow.

| Test | What it proves |
| --- | --- |
| **`red_team_a_demanding_level_puts_the_hosts_that_meet_it_first_and_keeps_the_others`** | Asked for 95 % over hosts measured at 50 %, 99.9 %, none and 96 %, the two that meet it come first in their own order and the other two stay in the list, so a chunk can still reach its goal through them. |
| **`red_team_a_stranger_with_no_history_meets_no_measured_level`** | A host with no history meets every level but `cheapest`. |
| **`red_team_a_declared_level_meets_nothing_and_the_coordinators_bound_stands_in`** | A host this node never measured meets 99 % on the coordinator's lower bound of 99.2 % and not 99.9 %; one with only a declaration (nothing in `Observed`) meets no level; one this node measured at 50 % and the coordinator at 96 % meets 95 %, the better of the two. A declaration takes `off` and the measured levels, never `best`. Sabotage (a host with no measure meets any level): red. |
| `the_best_level_orders_every_host_by_its_measure` | `best` ranks every host by its measure, the host with no history last. |
| `the_cheapest_level_leaves_placements_order_alone` | `cheapest` does not reorder what placement ranked. |
| `every_level_is_written_and_read_back_as_its_word` | Each level's name parses back to itself (`99.9%` too), and `99.99`, which nothing here can measure, is not a level. |

## `wilson` — what a count of probes says at the least (1)

The lower end of the Wilson score interval at 95 %, in integers, so every machine reading one count reaches one figure.

| Test | What it proves |
| --- | --- |
| `a_short_perfect_record_is_not_a_hundred_percent` | No probe is no measure; 50 of 50 is at least 92.8 %, 400 of 400 at least 99.0 %, 49 of 50 at least 89.5 %; for every count up to 300 the bound never exceeds the share and one more answer never lowers it; a `seen` above `probes` is read as `probes`. |

## `market` — work not released (4)

Work not released; its tests are listed here when it is.

## `coordinator/many` — the other coordinators a machine may ask (2)

| Test | What it proves |
| --- | --- |
| `machines_share_the_coordinators_and_leave_a_silent_one_for_last` | Each machine begins at a place of its own in the list, the configured one is always in it, and one that did not answer comes last for five minutes. Sabotaged (`scripts/sabotage/countries.json`: a silent one tried first): red. |
| **`red_team_a_list_is_used_only_with_the_coordinator_it_was_learned_from`** | A list learned from one coordinator is not used once another is configured. Sabotaged (`scripts/sabotage/countries.json`: the list learned from another): red. |

## `country` — a country, as two letters (3)

| Test | What it proves |
| --- | --- |
| `a_country_is_two_letters_and_a_list_reads_as_written_by_hand` | `pt, FR;pt` reads as France and Portugal; three letters, one, a digit, an accent or a name is refused. |
| **`red_team_a_country_that_does_not_exist_is_none`** | Two letters no country has are refused, whoever says them. Sabotaged (`scripts/sabotage/countries.json`): red. |
| `a_time_zone_names_its_country_and_a_neutral_one_none` | `Europe/Lisbon` is Portugal; `UTC` and `Etc/GMT+1` are no country. |

## `zone` — which part of the world a copy is in (6)

Six bands of time zones, said by each machine of itself: a preference, never a fence.

| Test | What it proves |
| --- | --- |
| `the_six_bands_cover_every_offset_a_place_has` | Every standard offset from UTC-12 to UTC+14, half and quarter hours included, is in one band; one past either end is in none. |
| `every_place_is_written_and_read_back_as_its_word` | `anywhere`, `near`, `2` and `3` parse back to themselves; `4` is not a choice. |
| `near_tries_this_machines_band_first_and_moves_nobody_without_one` | Hosts of this machine's band come first, the others keep their order; with no band of its own nothing moves; no copy more is asked for. |
| **`red_team_one_operators_machines_are_one_place_whatever_bands_they_say`** | Three machines of one account say three bands, and two accounts behind one router two more: asked for three bands, only two hosts count as bringing one. Sabotaged (bands compared alone): red. |
| `a_silent_unproven_or_absent_host_is_no_different_band` | A host that says no band, or that never passed an audit, covers none; one of another band not seen lately is not waited for. |
| `a_copy_the_choice_is_kept_by_is_not_one_to_let_go` | The only copy of a band is needed while its loss would leave fewer bands than asked; a doubled one is not. |

# `itsanas-folder` — unit tests (51)

## `steady` — a file taken while it is still being written (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_save_made_during_an_export_is_not_replaced`** | A file saved between the decision and the write is neither replaced nor deleted, and the next pass keeps both. Sabotaged (no second look, in the export or the delete): red. |
| **`red_team_a_version_replaced_during_its_export_is_not_written`** | Bytes of a version the account no longer has are not written to the folder. Sabotaged (the hash not compared): red. |
| **`red_team_an_edit_made_before_the_ledger_is_written_is_still_seen`** | An edit made after the content was read and before the ledger was written is taken in by the next pass. Sabotaged (another size recorded): red. |
| `a_partial_copy_a_crash_left_is_removed_and_one_in_use_is_not` | Opening the folder removes another process's staging file and keeps this one's. |
| **`red_team_a_file_still_being_written_is_not_taken_half_read`** | A pass that reads a file a writer is still filling (a database dumped, a large copy) took half of it: a version that never existed, sent to every machine until the next pass. The read is checked at its end against the file as it was opened (length, modification time); when it moved, the read fails before the store writes its entry, nothing is in the account, the pass says the file is still being written, and the next read takes it whole. Sabotaged (the check at the end dropped): red. |

## `decision` — what should happen to one path (15)

A pure function of three content hashes: what is on disk, what the store says,
and what this device last put there. Every branch is a unit test because
several of them are hard to stage on a real filesystem and all of them are
destructive if wrong.

| Test | What it proves |
| --- | --- |
| **`a_file_that_was_never_downloaded_is_exported_not_deleted`** | The most dangerous confusion in the design. A device that has never had a file must not read its absence as a deletion — that would announce the removal of everything its owner has. |
| **`deleting_from_the_store_only_ever_follows_a_recorded_local_file`** | Exhaustive over all 27 combinations: the destructive action is unreachable unless the ledger says this device genuinely had the file. |
| **`a_stale_ledger_alone_never_moves_data`** | Whatever the ledger says, if disk and store agree the answer is bookkeeping — never an upload, download or delete. |
| **`the_same_edit_made_twice_is_not_a_conflict`** | Both sides changed to identical content. A sibling here would litter the folder for nothing. |
| **`a_delete_racing_an_edit_brings_the_file_back`** / **`an_edit_racing_a_delete_keeps_the_edit`** | Matches the sync engine: an unexpected file costs a second, a lost edit is unrecoverable. |
| **`no_input_combination_panics_or_is_undecided`** | All 27 shapes of the problem are decided. |
| `a_new_local_file_is_imported` / `an_edited_local_file_is_imported` / `a_file_the_user_deleted_is_removed_from_the_store` / `a_remote_edit_is_written_out` / `a_remotely_deleted_file_is_removed_from_disk` / `two_different_edits_keep_both` / `both_sides_deleting_agrees` / `nothing_to_do_when_all_three_agree` | The ordinary cases. |

## `scan` — reading the folder safely (16)

| Test | What it proves |
| --- | --- |
| **`red_team_a_folder_named_like_a_scratch_file_is_synced`** | `photos.partial/a.jpg` and `Old.TMP/b/c.txt` are imported; `film.part` in the first is not, nor anything under a `Thumbs.db`. Sabotaged (a folder held to the rules of a file): red. |
| **`red_team_what_a_system_keeps_at_the_root_of_a_disk_is_not_synced`** | `lost+found`, `$Recycle.Bin`, `.Trash-1000` and the like at the top of the folder are neither synced nor opened; the same names deeper are ordinary. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_name_windows_cannot_hold_is_never_written_into_a_hidden_stream`** | A file another system names with one of `: * ? " < > |` is not written on Windows (`NotOnThisSystem`, the file stays in the account and the rest of the folder goes on): `12:30 notes.txt` from Linux or a Mac would have gone, unseen, into an NTFS stream of a file `12` (red team, 2026-11-23). Sabotaged (`fits` always true): red. |
| **`a_logical_path_can_never_escape_the_folder`** | Traversal, absolute paths, drive letters and Windows device names all refused. These strings arrive in a peer's log, so a path that escaped would let a peer write anywhere on the disk. |
| **`red_team_a_name_the_account_cannot_hold_is_said_not_dropped`** | A file on disk whose name the account refuses (`notes.`, `CON.txt`, a control character) is named with why by `scan_with_refused`; an ignored name (`Thumbs.db`, `~$` files) is not. On the fleet's Pi on 2026-12-01 (test N) both names were left out of the account and nothing said so. Sabotaged (`refused_name` answers `None`): red. |
| **`symlinks_are_skipped_rather_than_followed`** (unix) | A link inside the folder pointing at `~/.ssh` would otherwise quietly upload a private key, and the user would see only a harmless-looking file. |
| **`operating_system_debris_is_ignored`** | Every machine writes its own `.DS_Store`; syncing them means they fight forever. |
| **`the_staging_directory_is_never_synced`** | Otherwise the folder syncs its own scratch space back and forth. |
| **`nested_directories_become_slash_separated_logical_paths`** | Backslashes must not leak into logical paths, or one file has two names on two machines. |
| `round_tripping_a_path_through_the_filesystem_and_back_is_stable` | The mapping is a genuine round trip. |
| Others | Flat scans, empty folders, missing folders, sizes and mtimes, paths outside the root. |

## `spelling` — names that differ by case alone (3)

| Test | What it proves |
| --- | --- |
| `an_accent_is_one_letter_however_it_is_written` | An accent written as one letter or as two is one name, as a Mac takes it. |
| **`red_team_a_renaming_by_case_cut_half_way_ends_in_one_file`** | Windows or macOS. A renaming by case stopped at each of its steps ends, one pass later, in one file under the new name, on the disk and in the account. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_renaming_heard_of_and_cut_deletes_nothing`** | Windows or macOS. The same for one that came from another machine. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |

## `report` — what a pass says (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_refused_name_cannot_forge_a_log_line`** | A refused name is the likeliest to hold a newline, and `ReconcileReport::problems` escapes it: a name cannot start a forged line in the daemon's log. Sabotaged (the path printed raw): red. |

## `watch` — noticing changes (5)

| Test | What it proves |
| --- | --- |
| **`the_debounce_is_long_enough_to_outlast_an_editor_save`** | Acting on the first event would import a half-written file, and because the store hashes what it reads, that truncation would become a real version and replicate. |
| **`watching_a_missing_directory_is_an_error_rather_than_silence`** | Silently watching nothing would mean the daemon believes it is reacting when it is not. |
| `a_real_change_is_noticed` / `a_quiet_folder_times_out_rather_than_blocking_forever` | It works, and it does not hang. |

---

# `itsanas-folder` — integration tests (34)

| Test | What it proves |
| --- | --- |
| **`a_brand_new_device_downloads_everything_and_deletes_nothing`** | The catastrophe. An empty folder on a device that has never synced must produce downloads, not a mass deletion. |
| **`red_team_a_file_of_another_account_is_marked_as_come_from_elsewhere`** | On Windows, a file written from a folder another account shares bears the mark of what was downloaded, one of this account does not, and a deep pass sees no edit. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_what_this_disk_spoilt_is_taken_again_from_the_folder`** | The only copy of a chunk goes bad on this disk while the file is whole in the folder: the next pass takes it again from there. Sabotaged (ask the other machines alone) (`scripts/sabotage/audit-4-core.json`): red. |
| **`red_team_one_file_that_cannot_be_read_stops_no_other`** | A file with a lost chunk that opens and cannot be read is named by the pass; another is taken again from the folder, and a new file enters the account. Sabotaged (end the pass there) (`scripts/sabotage/audit-4-core.json`): red. |
| **`a_file_over_the_budget_is_refused_left_on_disk_and_blocks_nothing_else`** | A file the account has no room for lands in the report's failures with the numbers, twice in a row, while a small file beside it is imported; the refused file is untouched on disk and no deletion is held. Refused must never read as deleted, or a quota would cost somebody the original. |
| **`a_file_the_user_deletes_is_deleted_everywhere`** | The counterpart — with the trash off, a genuine delete propagates at once, with a tombstone so an offline device does not resurrect it. |
| **`red_team_a_file_deleted_from_the_folder_waits_in_the_trash_and_comes_back`** | A file deleted from the synced folder goes to the trash with no tombstone, is not written back by the next pass, and is written back once restored. Sabotaged (written at once): red. |
| **`red_team_a_file_put_back_by_hand_leaves_the_trash`** | A trashed file put back on disk by hand leaves the trash and its new bytes reach the account as an edit, not a conflict. Sabotaged (no `take_out`): red. |
| **`red_team_a_file_named_as_the_accounts_own_says_nothing_for_it`** | `.itsanas/` in the synced folder says nothing for the account: a file somebody writes there is not taken in, nor one deleted there read as a delete, and what older versions wrote there goes. Any program that could write in the folder used to set the account's rules, trash and shares. Sabotaged (`trash-folder.json`): red. |
| **`red_team_a_freed_file_is_never_trashed_nor_deleted_and_comes_back`** | `itsanas free` takes a file's copy off this folder and nothing else: later passes neither trash nor delete it, an edit made elsewhere leaves it freed, and `--keep` brings back the account's latest version. Sabotaged (the ledger entry kept, so the next pass reads a delete): red. |
| **`red_team_a_file_let_go_for_the_limit_is_not_reported_as_deleted`** | A file that left for the limit was logged as "deleted elsewhere", as if the account had lost it. It is now said to be let go, with the account keeping it, and counts as no delete. Sabotage: report every file gone from the store as a delete. |
| **`red_team_an_edit_not_yet_synced_is_not_freed`** | A file whose copy here differs from the account's is not freed, and stays on disk as edited. Sabotaged (no comparison): red. |
| **`red_team_a_moved_file_does_not_leave_its_old_name_in_the_trash`** | A rename on disk is reported as one, and its old name is removed from the store at once rather than filling the trash. Sabotaged (no removal loop): red. |
| **`an_imported_file_is_announced_to_peers_not_just_stored_locally`** | A real bug found by running two daemons: the reconciler wrote to the store but never sealed a log segment, so files looked synced on the machine that had them and existed nowhere else. |
| **`a_deletion_is_announced_to_peers_too`** | The same, for deletes. |
| **`a_pass_that_changes_nothing_does_not_produce_an_empty_segment`** | Flushing unconditionally would mint a segment on every idle scan and grow the log without bound. |
| **`reconciling_twice_does_nothing_the_second_time`** | A non-idempotent reconciler means a daemon uploads the folder forever and never settles. |
| **`a_local_edit_colliding_with_a_remote_one_keeps_both`** | Both survive, and the sibling keeps its extension so it still opens in the right application. |
| **`a_deep_pass_catches_an_edit_the_fast_path_misses`** | Documents the size-and-mtime gap and proves the deep scan closes it. |
| **`deleting_the_last_file_in_a_tree_prunes_the_empty_directories`** | Without it, every machine slowly fills with empty directories nothing removes. |
| **`no_staging_file_survives_a_reconcile`** | Every export would otherwise leak a temp file. |
| **`red_team_a_delete_here_only_from_the_page_leaves_the_folder`** | "This machine only", asked from the page: the plain copy leaves at the next pass and nothing is deleted elsewhere; an edited copy is kept, and so is a file put back. Sabotaged (the ledger cleared at the delete; its hash ignored): red. |
| `names_a_scan_leaves_out_do_not_read_as_files_gone` | Six `.partial` files in the ledger do not make an ordinary delete look like a folder emptied. |
| `a_second_device_reproduces_the_folder_exactly` | Two machines, one folder content, byte for byte. |
| `a_full_corpus_round_trips_through_a_folder_byte_for_byte` | A real data set, unchanged. |
| Others | New files, edits, remote changes, remote deletes, nested directories, delete/edit races, identical concurrent edits, empty folders. |
| **`red_team_a_case_only_pair_from_another_machine_is_not_rewritten_by_one_that_joins`** | On Windows or macOS (the test is compiled on no other system), two reconcile passes of an account holding `Camera/IMG.JPG` and `Camera/img.jpg` leave both contents unchanged in the store, add no `.local-` copy, and report `Camera/img.jpg` in `report.failed`. |
| **`red_team_a_file_taken_in_keeps_its_own_date`** | A file copied into the folder has its own date in the account, on every machine and in the gallery, not that of its import. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |

---

---

# `itsanas-discover` — serverless local discovery (52)

The only parser in the project fed unsolicited packets by anybody, with no
handshake in front of it. Everything else sits behind TLS and behind a peer that
has already proved which device it is, so this crate is tested the way a network
edge has to be: every corruption, every truncation, and the failure modes of the
hardware it will actually run on.

## `beacon` — the announcement (17)

| Test | What it proves |
| --- | --- |
| **`a_device_cannot_advertise_a_device_it_does_not_own`** | The reason the packet is signed at all. Without it, anyone on the network claims to be the Raspberry Pi and every node dials them instead. |
| **`corrupting_any_single_byte_is_refused_and_never_panics`** | Every single-bit flip of every one of 147 bytes. The decoder may reject; it may not take the daemon down, and it may not accept a mutated field. |
| **`every_truncation_and_extension_is_refused_before_anything_is_read`** | The length is fixed, so every other length is rejected before a field is touched. There is no size on the wire for an attacker to lie about. |
| **`arbitrary_garbage_never_panics`** | Anything at all arrives on a UDP port, including another protocol's traffic on a machine that reuses the number. |
| **`a_signature_from_another_domain_does_not_verify_here`** | Domain separation checked rather than assumed: a signature the device made for the peer protocol must not be replayable as a presence announcement. |
| **`an_ancient_clock_still_produces_a_valid_announcement`** | A Raspberry Pi 4 has no real-time clock and announces itself believing it is 1970. It must still be findable, or a machine that just came back is invisible until NTP runs. |
| **`red_team_the_user_id_never_appears_on_the_wire`** | See **Red-team tests** above. |
| **`red_team_two_beacons_of_one_account_carry_unlinkable_tags`** | See **Red-team tests** above. |
| **`red_team_a_stranger_holding_the_user_id_cannot_recognise_the_tag`** | See **Red-team tests** above. |
| **`red_team_a_tag_lifted_onto_another_device_is_not_recognised`** | See **Red-team tests** above. |
| **`red_team_a_version_1_beacon_is_still_heard_and_never_counted_as_mine`** | See **Red-team tests** above. |
| `the_household_recognises_itself_whatever_its_clock_says` | No clock is in the tag: a Pi 4 has no RTC and boots in 1970, and a tag rotated on time would make its own household treat it as a stranger exactly when it came back from a power cut. Checked at clocks 0, 2023 and `u64::MAX`. |
| `the_layout_is_exactly_as_documented` | The wire format is a compatibility commitment. If it drifts, an older build on another machine stops finding this one and the symptom is "discovery silently does nothing". Version 2 changed byte 8 and the meaning of bytes 9..41 on purpose and kept the 147 bytes and every other offset; a version 1 packet is checked to be the same size. |
| `an_unknown_version_is_refused_not_guessed_at` | No optimistic reinterpretation of a future format, whose fields may mean something else entirely at these offsets. Versions 0, 3 and 255 are refused; 1 and 2 are read. |
| `foreign_traffic_is_discarded_on_the_magic_rather_than_the_signature` | Sharing a port with something else costs one comparison, not a signature check per packet. |
| `a_zero_port_is_refused` | An announcement nothing can serve is either a bug or bait for a connection that cannot succeed. |
| `an_announcement_round_trips` | The basic path. |

## `neighbours` — the bounded table (17)

| Test | What it proves |
| --- | --- |
| **`red_team_copies_of_a_beacon_over_virtual_networks_do_not_move_a_device`** | Hand test, 2026-10-22: Windows sends a broadcast out of every adapter, so the laptop heard the portable key beside it at 192.168.1.142, 192.168.19.1 and 192.168.117.1 each interval and logged a move at each. A copy heard over a virtual network (`record_via`) of a device heard on a real one within `EXPIRY` moves nothing and, since 2026-10-23, refreshes nothing; a device heard only over a virtual network (a VM on a host-only network) is recorded, and a real network takes over from it at once and again after `EXPIRY` of silence. Sabotaged (copies move the device): red. |
| **`red_team_copies_over_two_virtual_networks_do_not_swap_a_device`** | Three accounts on one laptop hear one another only over its virtual adapters (Hyper-V, VMware's two), one copy per adapter, and each copy moved the entry: 15 945 "moved from" lines in 59 404 of one daemon's log, 2026-11-23. The first virtual address holds while fresh and while it answers; once the daemon dialled it in vain (`note_unanswered`), the next virtual copy moves it; a real network still takes over. Sabotaged (only a real entry holds; the unanswered mark ignored): red each. |
| **`red_team_replays_over_a_virtual_network_do_not_keep_a_real_entry_alive`** | Red team, 2026-10-23: a captured beacon replayed every 30 s over a VM's host-only network kept the laptop's Wi-Fi entry fresh for ever, so it counted as heard here (and its private addresses as dialable) long after it left. The Wi-Fi entry keeps the time of its last real beacon and is gone from its Wi-Fi address past `EXPIRY`. Sabotaged (the copy refreshes `heard_unix`): red. |
| **`a_rebooted_pi_with_a_reset_clock_is_still_followed_to_its_new_address`** | Why the *receiver's* clock decides and the sender's is ignored. Superseding by sender clock would leave a rebooted Pi pinned to a stale address until NTP ran — exactly when someone is waiting for it to come back. |
| **`the_table_never_grows_past_its_capacity`** | A device id is a free keypair, so anyone on the network can mint valid announcements without limit. Unbounded means an out-of-memory kill on the Pi, triggered by a stranger. |
| **`a_flood_of_strangers_cannot_evict_a_known_peer`** | The eviction attack. Without protection, a flood pushes the Pi out of every table and the household stops syncing while every node believes discovery is working. |
| **`red_team_a_copied_tag_does_not_sort_a_stranger_among_my_machines`** | See **Red-team tests** above. |
| **`red_team_a_replayed_version_1_beacon_does_not_demote_an_upgraded_machine`** | See **Red-team tests** above. |
| **`own_devices_are_dialled_before_strangers`** | Reaching your own machines is what makes a folder appear; a stranger is a hosting candidate and can wait. |
| `a_table_full_of_protected_devices_refuses_a_stranger_rather_than_forgetting_one` | The bound is never satisfied by discarding something known real. |
| `the_oldest_unprotected_entry_is_the_one_evicted` | Eviction is least-recently-heard, not arbitrary. |
| `expiry_forgets_the_quiet_but_keeps_your_own_switched_off_machines` | A laptop that is off has not stopped being your laptop; forgetting its address costs a slower reconnection every time it wakes. |
| `the_dial_order_is_stable_across_two_nodes_with_the_same_view` | Two machines that heard the same announcements produce the same list, so they do not retry each other in lockstep. |
| `a_device_that_changed_network_is_followed_and_reported` | A laptop moving between networks is followed, and the move is news. |
| `repeating_the_same_announcement_is_not_reported_as_news` | A beacon arrives every thirty seconds forever. Logging each one makes an unreadable journal, which is the same as no journal on the day something breaks. |
| `a_new_device_is_recorded_with_the_address_it_was_heard_from` | The address comes from the datagram, never from the packet. |
| `a_capacity_of_zero_is_treated_as_one_rather_than_never_recording` | A misconfiguration degrades rather than silently disabling discovery. |

## `interfaces` — real networks and virtual ones, and which addresses are this machine (6)

Which of this machine's adapters a hypervisor or an overlay made up. By name,
because VMware, Hyper-V, VirtualBox and WSL number their networks from the
same private ranges a home router uses; by address too for Tailscale-like
overlays (100.64.0.0/10, `fd7a:115c:a1e0::/48`). Read through `if-addrs`.
A Hyper-V external switch (`vEthernet (External ...)`) is real, and the
address a route leaves by is judged by its adapter's name only, so a CGNAT
address on a network card stays the card's (red team, 2026-10-23).

| Test | What it proves |
| --- | --- |
| `this_machine_holds_its_adapters_addresses_and_loopback_only` | `LocalNets::holds`: the hand-test laptop's Wi-Fi and VMware addresses, loopback and the unspecified address are this machine; a neighbour on the same /24 and a public address are not, or a neighbour would never be dialled. |
| **`red_team_virtual_adapters_are_told_from_real_ones_by_name`** | Windows's friendly names (`vEthernet (WSL)`, `VMware Network Adapter VMnet1`, `VirtualBox Host-Only Network`, `Tailscale`, ZeroTier) and the Unix ones (`vmnet8`, `vboxnet0`, `docker0`, `br-…`, `virbr0`, `veth…`, `tailscale0`, `utun3`, `wg0`, `zt…`) are virtual; `Wi-Fi`, `Ethernet 2`, `eth0`, `wlan0`, `en0`, `enp3s0`, `wlp2s0` are not, nor is a Hyper-V external switch (`vEthernet (External)`, red team 2026-10-23); a Tailscale address is an overlay under any name. Sabotaged (names ignored; the overlay range ignored; the external switch called virtual): red. |
| **`red_team_a_beacon_over_a_virtual_network_is_known_for_one`** | On the hand test's laptop, a source on the Wi-Fi's network is real and one on VMware's or WSL's is virtual; a source on no network of this machine, or any source when no adapter could be listed, is not called virtual; a real LAN inside Docker's /16 stays real. Sabotaged (overlap with a real network ignored): red. |
| **`red_team_an_external_switch_and_a_cgnat_card_are_real_adapters`** | Red team, 2026-10-23: `is_virtual`, which decides whether a routed address is swapped (`on_a_real_adapter`), is false for the address of `vEthernet (External)` and for a 100.64/10 address on a card named `Wi-Fi` (carrier-grade NAT), which `is_virtual_adapter` still calls an overlay by its range. Sabotaged (by address too; the external switch virtual): red. |
| `the_address_to_announce_is_on_a_real_adapter` | `is_virtual` knows the host adapters' own addresses and `physical_v4` picks the Wi-Fi. |
| `this_machines_adapters_can_be_read` | Reading this machine's adapters does not fail and never lists the loopback. |

## `lan` — the socket (12)

| Test | What it proves |
| --- | --- |
| **`announcing_to_port_zero_is_refused_rather_than_sent_into_the_void`** | **Found by running it, not by a test.** `bind(0)` used one number for both the local port and the broadcast target, so an ephemeral bind sent every announcement to `255.255.255.255:0` — accepted by the operating system, delivered to nobody, reported as five successful sends. |
| **`an_ephemeral_bind_still_announces_to_the_discovery_port`** | The other half of the same bug: listening and announcing are separate numbers. |
| **`an_oversized_datagram_is_rejected_rather_than_truncated_into_a_valid_one`** | The receive buffer is larger than a valid announcement on purpose. With an exact-sized buffer the kernel trims the excess and hands up something that parses, which is how a padded packet smuggles data past a parser. |
| **`a_tampered_announcement_is_refused_at_the_socket`** | Verification happens on the real path, not only on hand-built byte arrays. |
| `an_announcement_crosses_a_real_socket_and_verifies` | End to end over a real UDP socket. |
| `a_quiet_network_times_out_rather_than_blocking_forever` | A daemon polls this in a loop; a silent network must leave it idle, not hung. |
| `foreign_traffic_on_the_port_is_reported_as_foreign_not_as_a_failure` | A busy network must not flood the log and hide the failure that matters. |
| `a_broadcasting_socket_asks_the_kernel_for_broadcast` | Without `SO_BROADCAST` nothing reaches 255.255.255.255 and every send still reports success. |
| **`two_nodes_on_one_machine_both_hear_the_discovery_port`** | Replaces a test that asserted the opposite. Two accounts on one machine bind UDP 21037 together (`SO_REUSEADDR`) and both hear one real broadcast. The refusal it replaces did not stop the second node: it ran with discovery silently off. Sound only because discovery never sends unicast, which reaches one socket of several. **On a machine that cannot send a broadcast at all** — the macOS CI runner answers "No route to host" — only the shared bind is checked, and the test says so on stderr; hearing is checked on Linux and Windows. |
| **`red_team_an_upgraded_listener_still_learns_a_not_yet_upgraded_sender`** | See **Red-team tests** above. |
| `two_accounts_on_one_machine_hear_each_other_and_keep_apart` | Named instances of two accounts on one machine learn each other's device and port over real sockets, and neither reads the other as its own: only the account's key decides that now. |
| `the_announce_interval_is_not_expensive_to_leave_running` | An acceptance criterion, not a preference: the first version that keeps a laptop awake gets uninstalled. Under half a megabyte a day, and one lost packet never forgets a peer. |

---

---

---

# `itsanas-node` away from home (`tests/away_from_home.rs`) — the lookup a member elsewhere makes (6)

A real coordinator on a real socket and three real nodes of one account. The
only thing simulated is which machine each node runs on, which is the thing the
test is about.

| Test | What it proves |
| --- | --- |
| **`red_team_a_coordinator_cannot_pass_off_an_address_its_machine_never_signed`** | The unit test proves `verified` drops a forgery; this proves `contact` calls it, and that the fallback to unsigned `Peers` is not what answers. A real coordinator whose directory holds an address for the VM that the VM never signed (`Directory::plant_presence`, behind the dev-only `hostile` feature): the laptop's read drops it, keeps the Pi's genuine presence, and counts one lie for the daemon to report. Sabotaged by reading `SignedPeers` without checking. Since 2b.3 it also checks that the Pi's row comes back with the account's claim (`Contacted::claimed`); sabotaged by dropping the claims the read kept. Planted at the server's own time: planted at the test's fixed date, the presence had expired, was left out for that reason, and the first version of this test passed without checking a signature -- the count caught it. |
| **`red_team_a_coordinator_that_pretends_to_be_old_cannot_talk_a_node_down_to_an_unsigned_list`** | The downgrade, on a real coordinator told to hang up on `ClaimedPeers` and `SignedPeers` as an older one does (`Directory::play_old`, `hostile` feature); the unsigned read carries no claims, so nothing from it could be relayed. A node with no history still reads it -- the VM is upgraded after the machines -- and the result says `signed: false`, so the daemon logs it; a node that has seen it sign gets a failed read instead. Sabotaged twice: the client falling back regardless, and an unsigned list reported as signed. The daemon's own call to `Contact::signed` is not under test: it lives in `one_round`, which only `acceptance-local.sh` runs. |
| **`a_contact_publishes_and_reads_on_one_connection_and_the_probe_agrees`** | `Contact` compares the address the UDP probe finds with the one it found last time; if the probe and the TCP connection named different addresses on an ordinary network, a machine that never moved would look moved every round and publish every round. On a real coordinator: the probe of `0.0.0.0:9797` is `127.0.0.1:9797`, or this machine's global IPv6 address on 9797 where it has one (not any IPv6: `[::]`, link-local and unique-local are refused; sabotaged, the probe naming `[::]:9797`: red), the publication sends exactly that, the read on the same connection lists the Pi, and an `announce` is what the probe returns. |
| **`red_team_room_given_or_taken_back_after_enrolling_reaches_the_coordinator`** | A machine that enrolled offering nothing and is given room later is named to a stranger's phone at its next publication, and one whose room is taken back is named no more. The coordinator learnt a pledge at enrolment only, so the live network's own hosts were listed at zero. Sabotaged twice (`scripts/sabotage/pledge-restated.json`): not sent at a publication; not sent at a reading. |
| **`red_team_the_account_s_pledge_is_the_other_machines_as_the_coordinator_lists_them`** | The laptop learns what the account lends from the coordinator, through `Request::Devices`. The Pi claims 700 GB, the laptop 50 GB: the laptop must remember 700 GB for the others and reach 750 GB for the account. Counting its own entry as well would let it write past what the account earns; leaving the Pi out would hold it to the joining allowance. Sabotaged on the filter that leaves this machine out. |
| **`a_member_elsewhere_is_given_the_address_that_can_answer_first`** | The unit tests prove the ordering function orders; this proves the lookup *applies* it, and that what a member is handed is the announced address with its announced port. Deleting the call in `coordinator::peers` leaves every unit test green — the shape of a defence that is tested and not wired — and this fails, naming the order it got. |

---

# `itsanas-node` telling a member what is wrong (`tests/says_what_is_wrong.rs`) — end to end (3)

A real coordinator and a real node on real sockets. The unit tests prove the
decision refuses what it must and that a probe can tell one machine from
another; these prove the two halves are joined, and that what comes back is a
sentence somebody can act on.

| Test | What it proves |
| --- | --- |
| **`changing_the_announced_address_is_worth_asking_about_again`** | Found by using it, during the fleet migration of 2026-09-18: a node repointed at a new coordinator and given a new announced address could not confirm the new one, because the budget was keyed by device alone and the second question read as a repeat of the first. The budget exists to stop a daemon asking every round, not to stop somebody who just changed the thing being asked about. |
| **`red_team_asking_twice_in_a_row_does_not_cost_the_coordinator_twice`** | The budget, through the whole stack rather than in the limiter alone: the second ask inside the hour is answered from what is known, without another outbound connection. This is what makes the design affordable at three thousand machines. |
| **`a_member_whose_address_reaches_the_wrong_machine_is_told_which_way_it_is_wrong`** | The answer distinguishes "nothing resolves" from "nothing answers" from "something answered and it was not you", because those are three different evenings of work. |
| **`a_member_who_publishes_an_address_only_their_lan_can_dial_is_told_why`** | A private announced address comes back as **not checked** rather than as a verdict. The three states are not decoration: `Reachable`, `Unreachable` and `Unknown` were two states for half a day, and `doctor` on a perfectly reachable machine printed "NOTHING can reach this machine" followed by the reason — which was that it had been asked twice within the hour. Somebody reading the first line rewires a router that works. |

# `itsanas-coord` — admission (19 of the coordinator's unit tests)

`src/invitation.rs` and the invitation half of `src/directory.rs`. The front
door: until this existed, every other defence in the project — audits, the
reliability pause, the probation ladder, the keyed audit order — was aimed at a
hostile *host*, and a hostile host is somebody who joined.

| Test | What it proves |
| --- | --- |
| **`red_team_a_registration_that_fails_does_not_burn_the_invitation`** | Redeeming and creating the account were two transactions: spend the use, commit, then write the account. Anything failing after the first — and `NameTaken` is trivial to provoke on purpose and easy to hit by mistyping — destroyed the invitation and created nothing. Free denial of service against the inviter, and an invitee locked out by their own typing error. |
| **`red_team_the_coordinator_cannot_write_itself_an_invitation`** | The coordinator holds every invitation and every account. If it could mint one it would be the admission authority rather than a notice board, and ECONOMICS.md §7 is a promise that it is not. It may refuse — denial of service, already in the threat model — and must not be able to admit. |
| **`red_team_an_invitation_cannot_be_edited_after_signing`** | Every field is in the signed payload. If the expiry, the use count, the inviter or the code were outside it, an invitation for one machine on one afternoon would become an open door. |
| **`red_team_a_member_invites_at_most_ten_places_a_month`** | Nothing counted how many invitations one member signed, so a member could fill the network with accounts of its own. A member offers at most `INVITED_PLACES` (10) places per `INVITE_WINDOW` (30 days), every use of a code counted: past that a new code is refused and one already given still admits; re-lodging a code costs nothing; another member is not held by the first's count; a month later there is room again. Sabotaged (counting nothing; counting codes, not uses; never reopening the window): red each. |
| **`red_team_one_invitation_admits_one_stranger_however_many_try_it`** | A code posted in a group chat, or forwarded by the person it was sent to. Without spending uses, one endorsement admits everybody who ever saw it and "membership costs a member's endorsement" is false for every account after the first. |
| **`red_team_re_lodging_a_spent_invitation_does_not_refill_it`** | The way round the previous test. A client whose connection dropped re-sends what it signed; if lodging reset the counter an inviter could refill their own code for ever. |
| **`red_team_a_stranger_cannot_vouch_for_a_stranger`** | Otherwise invitation buys nothing: mint one keypair, sign invitations with it, admit as many accounts as you like. The endorsement has to come from somebody already inside. |
| **`red_team_the_founding_window_is_asked_for_and_shuts_by_itself`** | An attack the *fix* introduced. An invitation to admit the first member has no author, so something must open the door once — but if an empty directory always admitted its first caller, then on a public address the founder is whoever finds the port first, and the operator learns this by being refused from their own coordinator with a stranger inside holding the only account that can invite. The window is a flag the operator passes, and it still admits exactly one account. |
| **`every_refusal_reads_the_same_so_codes_cannot_be_enumerated`** | A coordinator that said "no such code" for one and "already spent" for another would let anybody probe which codes exist, and the codes are the thing keeping strangers out. |
| **`who_let_them_in_has_an_answer_afterwards`** | Attribution is what an endorsement is *for*. A member who admits forty accounts that all fail their audits has to be findable, or inviting is free in the only sense that matters. |
| **`a_member_re_registering_needs_no_new_invitation`** | Re-registering is how a member refreshes their agreement key and how a client retries a dropped connection. Demanding a fresh invitation for either would lock people out of their own accounts, on a coordinator whose whole job is letting them back in. |
| **`the_first_member_of_an_invite_only_coordinator_can_join`** | The chicken and the egg, handled rather than named. The first version required an invitation unconditionally and produced a coordinator that was running, reachable, correct in every detail and impossible to join. |
| `an_invited_stranger_joins_and_an_uninvited_one_does_not` | The ordinary path, both ways. |
| `the_first_invitation_of_a_new_coordinator_is_taken_and_admits` | An invitation is looked for before it is kept, and on a new coordinator nothing had ever been written in that table: every one was refused. |
| `an_expired_invitation_admits_nobody` | A code from last year is not still a way in. |
| `an_invitation_signed_by_a_member_verifies` / `the_secret_opens_its_own_invitation_and_no_other` | The primitives. |
| **`the_code_id_reveals_nothing_about_the_secret`** | The coordinator stores the hash, not the secret, so a stolen directory is a list of endorsements nobody can redeem. Two secrets differing in one bit must not produce related ids. |
| `an_invitation_good_for_nothing_is_refused_rather_than_stored` | Zero uses, or an expiry before the issue date. Neither can admit anybody, so storing them fills the directory with rows that exist only to be rejected. |

---

# `itsanas-folder` — names that differ by case alone (`tests/case.rs`) (6)

| Test | What it proves |
|---|---|
| **`red_team_a_name_changed_by_case_alone_doubles_nothing`** | Windows or macOS. A file, a folder and one of three hundred files renamed by case alone are renamed in the account: one path each, the date kept, a save made at the same time taken in, no deletion held. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_folder_spelled_two_ways_elsewhere_doubles_nothing`** | Windows or macOS. `Photos/a.jpg` and `photos/b.jpg` from another machine stay two paths of the account, and what is edited or deleted here is so under its own name, after a restart too. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_name_changed_by_case_elsewhere_is_not_changed_back`** | Windows or macOS. A folder renamed by case on another machine is so here at the next pass, its files never leaving the disk, with an unsynced file in it too. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_two_files_that_differ_by_case_alone_are_not_made_one`** | Windows or macOS. Two files under `IMG.jpg` and `img.jpg` both stay, when the one here takes the other's name and when a new one is made here. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_folder_brought_in_another_case_is_the_accounts`** | Windows or macOS. A machine that joins with a folder it already has, in another case, puts nothing in the account twice. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_file_deleted_elsewhere_does_not_come_back_by_its_case`** | Windows or macOS. A file deleted on another machine and renamed by case here meanwhile is deleted. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |

# `itsanas-folder` — what this machine cannot look into (`tests/unreadable.rs`) (4)

| Test | What it proves |
|---|---|
| **`red_team_a_directory_that_cannot_be_read_stops_nothing_and_deletes_nothing`** | A directory this machine may not list is named in the report; the rest of the folder syncs, and nothing under it is deleted, held or written. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_link_in_place_of_a_folder_deletes_nothing_and_leads_nowhere`** | A link or junction left in place of a synced folder: its files stay in the account when what it leads to is away, and none is written through it. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_folder_replaced_by_a_file_and_back_is_followed`** | A folder replaced by a file of its name, then the reverse: what went goes and what came comes. Sabotaged (`scripts/sabotage/audit-3-disk.json`): red. |
| **`red_team_a_spelling_is_not_forgotten_while_its_folder_cannot_be_read`** | On a disk that takes `Photos` and `photos` for one, the folder closed for one pass: its files keep the names the account has. Sabotaged (what was not looked at forgotten): red. |

# `itsanas-folder` — the copies an older version left (`tests/leftovers.rs`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_hundreds_of_leftover_copies_leave_the_folder_without_a_delete`** | 788 conflict copies no log names leave the synced folder in one pass: nothing is held, in a trash or deleted in the log, every file stays; one edited by hand meanwhile is taken in, one deleted by hand goes without a question. Sabotaged (`scripts/sabotage/core-36.json`): red. |

# `itsanas-folder` — private folders and the synced folder (`tests/private.rs`) (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_private_file_is_not_written_into_the_synced_folder`** | No sealed file is written into the synced folder; one an older version wrote there goes, and the account keeps it. Sabotaged (`scripts/sabotage/private-4-elsewhere.json`): red. |

# `itsanas-folder` — many files rewritten or gone at once (`tests/rush.rs`) (11)

A program that encrypts a folder writes ordinary files, and an account that follows it makes every
copy a scrambled one. Past a number nobody changes by hand the pass holds them, and a person says.

| Test | What it proves |
| --- | --- |
| **`red_team_a_folder_rewritten_little_by_little_is_held`** | More than twenty files, and a quarter of the folder, rewritten within an hour are held even when each pass meets a few of them: the account keeps them as they were, every pass after holds them too, and a yes lets them through. Sabotaged (`scripts/sabotage/rush.json`): red. |
| **`red_team_files_replaced_under_a_longer_name_are_held`** | Files replaced by others named after them (`a.jpg` by `a.jpg.locked`) are the same thing: the old names stay in the account and the new ones do not come. Sabotaged (`scripts/sabotage/rush.json`): red. |
| **`red_team_files_taken_off_this_machine_alone_stay_in_the_account`** | A folder emptied to make room here: once the person says so no file leaves the account, none comes back into the folder, later passes ask nothing, what is always kept here is written back, and a file deleted afterwards is an ordinary delete. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_a_rush_that_follows_that_answer_is_held`** | Files rewritten between that answer and the next pass are held like any others. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_rewritten_files_are_not_answered_as_taken_off_this_machine`** | That answer is refused while a rewritten file waits, and the hold stands. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_a_folder_emptied_whole_can_be_said_to_be_so_here_alone`** | A folder emptied with its marker is refused as a disk that is not mounted, and the refusal names `--only-here`, which gets past it, as the answer already given does, with no delete. Sabotaged (`scripts/sabotage/only-here-41.json`): red. |
| **`red_team_ordinary_work_on_many_files_is_not_held`** | Dates that changed alone, twenty files edited, and many files moved are not held. Sabotaged (`scripts/sabotage/rush.json`): red. |
| **`red_team_a_delete_waiting_for_a_yes_is_not_undone_by_the_next_pass`** | A delete made from the page or a command, on a machine that asks first, still waits for its yes after the next pass has met the plain copy. Sabotaged (`scripts/sabotage/audit-0-1-34.json`): red. |
| `names_a_scan_leaves_out_do_not_read_as_files_gone` | A file whose name a scan leaves out (a `.DS_Store` of an old version) is not counted as gone: counted, it held every delete of the folder until somebody confirmed it. |
| **`red_team_files_replaced_a_few_at_a_time_are_held`** | Files replaced a few at a time under another name, whatever it is, are counted from one pass to the next, a restart between two included. Sabotaged (what was counted is not read back from the disk) |
| **`red_team_files_added_do_not_let_go_of_what_is_held`** | What is held stays held when the folder grows and makes the share of it smaller. Sabotaged (the share is looked at again) |
| **`red_team_a_deep_pass_holds_a_rewrite_that_kept_its_dates`** | A rewrite that keeps size and date, which a deep pass alone finds, is held as any other. Sabotaged (`differing` finds nothing) |
| **`red_team_an_undo_takes_nothing_in_before_its_time_is_written_down`** | Asked to put files back, a pass that wrote down no time to go back to takes nothing in and the answer stays; one that did does, and what went is on the disk again even where a delete frees the machine alone. Sabotaged (`covers` always says yes) |
| `a_program_s_folder_rewritten_whole_is_not_held` | A machine that backs up a program's data has all of it rewritten every night, and nobody to ask |
| **`red_team_a_new_file_is_not_hidden_by_the_delete_of_the_one_before`** | A delete waiting for a yes no longer holds once another file has the name: the new one is written in the folder, and leaves the list. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

---

# `itsanas-folder` — what a pass tells the person reading it (`tests/reports.rs`) (7)

The store's view of a rename is a deletion and an addition, and that is what
replicates; nothing here changes it. What changes is the report `itsanas scan`,
`itsanas sync` and the daemon print: they name the files, and a move reads as
one move instead of "a file was lost and an unknown one appeared" -- the line
that sends somebody to restore a file they only moved. Functional tests: no
data or key is touched, each was sabotaged anyway (2026-10-01, seven sabotages,
each turned its test red). The last two tests come from the `itsanas-redteam`
pass on the diff: both were ways for the report to hide a deletion.

| Test | Why it exists |
|---|---|
| `a_member_the_book_forgot_is_still_own` | A key the coordinator forgot after a week and whose claim aged out is still one of the account's (`own_devices` takes the roster), not a host of another household counted for durability. Sabotaged (roster dropped): red. |
| `a_file_renamed_in_the_folder_is_reported_as_one_rename` | A file moved into a subdirectory comes out as one `mv` line and "1 renamed" in the summary, not "1 in, 1 deleted locally"; the store still deleted the old path and holds the new one, byte for byte. Sabotage: no pairing, or the summary counting the pair twice. |
| `a_rename_made_on_another_device_is_reported_as_one_rename` | The same for a move another device made: the old file leaves this disk, the new one arrives, the report says it was renamed elsewhere. Sabotage: no pairing. |
| `only_an_unambiguous_move_of_the_same_bytes_is_called_a_rename` | Two identical copies deleted and one created, a file renamed *and* edited, and an empty file swapped for another empty one: none is called a rename, because the bytes do not say which file became which. Sabotage: pair the first candidate, or pair empty files. |
| `a_log_names_the_first_files_and_counts_the_rest` | The daemon's log names at most `LINES_IN_A_LOG` files and counts the rest in a last line, so a first pass over a full library does not flood it and nothing vanishes without a number; `scan` lists every one. Sabotage: drop the "and N more" line. |
| `deleting_one_of_two_copies_is_a_deletion_not_a_rename` | `a` and `c` hold the same bytes; `a` deleted and `c` copied to `b` is one gone and one come with those bytes, but `a` was a distinct file: the report names its deletion, not `mv a -> b`. A pair counts only when the new path is the only live one with its bytes. Sabotage: ignore the other live copy. |
| `red_team_a_file_name_cannot_forge_or_disguise_a_line_in_the_log` | A file named with a newline and a fake `del` line, and one named `invoice<U+202E>fdp.exe`: the first never reaches the report (the store refuses control characters), the second prints its override escaped, so the line cannot be forged or read as `invoiceexe.pdf`. Sabotage: the bidirectional range left out of `shown` (red), the store's control-character refusal removed (red). |
| `a_bounded_log_still_names_every_deletion_and_conflict` | Thirty imports, a peer's deletion and a conflict in one pass: the bounded log names the deletion and the conflict and bounds only the imports. Before, the bound cut from the tail and both fell into "N more". Sabotage: one list cut as a whole. |

---

# `itsanas-folder` — storage that vanished (`tests/storage_vanished.rs`) (8)

The failure this file is about is not exotic and it destroys data on every
machine of an account at once. An unmounted disk, or a network share that
dropped, leaves its mount point behind as an **empty directory**: the scan finds
nothing, every file the ledger says this machine holds looks deleted, and those
deletions replicate. The disk comes back an hour later with the files still on
it, and the account has already agreed they were gone.

Nothing in the filesystem distinguishes that from a folder somebody emptied on
purpose, so there are two defences aimed at two shapes — a **marker** carrying
the device id, which goes away with the storage it sits on, and a **guard on the
count**, for when the directory really is there and most of it is not.

| Test | What it proves |
| --- | --- |
| **`red_team_an_unmounted_folder_writes_no_deletion_at_all`** | The accident itself: an empty mount point beside a ledger of three files. The pass refuses, names the cause, and the ledger still holds all three. Without the marker this writes three deletions into the log, where they replicate as deletions to every machine of the account. |
| **`red_team_a_folder_that_emptied_itself_has_its_deletions_held`** | The other shape: the directory is there, the marker with it, and six of seven files are not — a restore that wrote into the wrong place, a `rm -rf` in the wrong terminal. The deletions are held, nothing leaves the account, and `itsanas folder --confirm` is what applies them when somebody has looked. |
| **`red_team_a_folder_that_belongs_to_another_node_is_refused`** | Two nodes pointed at one directory is the other way a folder empties itself: each deletes what the other wrote. The marker names a device, so the second one can tell, and the refusal says whose folder it is. |
| `deleting_a_few_files_is_an_ordinary_thing_to_do` | Three files of seven go through untouched. A guard that held every deletion would teach its owner to pass `--confirm` out of habit, which is how a guard becomes a formality. |
| `a_folder_from_before_markers_is_adopted_rather_than_refused` | Upgrading must not stop anybody: a folder whose files are present gets a marker and carries on. |
| `the_marker_is_never_synced` | Syncing the marker would send one machine's device id to every other machine, where it would name the wrong device and make every folder look foreign. |
| **`red_team_a_confirmed_pass_takes_a_folder_that_holds_none_of_the_known_files`** | A machine moved to a new, empty folder is refused as a storage that vanished, and the refusal names `itsanas folder --confirm`. The confirmed pass must then take the folder, write its marker and apply the deletions; it used to stop at the same check, so the command the message named refused too (a VM node, 2026-11-26, 40 minutes without a backup). Sabotaged (the confirmed pass checks like any other): red. |

# `itsanas-coord` — claims kept in two orders (4)

Every "where are this account's machines" walked the whole claims table and
filtered, so one member's lookup cost O(devices in the entire network) and the
coordinator's work grew with the square of the fleet: 2.58 ms per lookup at 3000
devices, against about 10 lookups a second for a fleet that size. A second table
keyed by **account then device** makes it one range scan, ~8 µs, flat. The
numbers are in ROADMAP "Known ceilings".

Denormalised data is only defensible when every way it can disagree with itself
is pinned down, which is what these three do.

| Test | What it proves |
| --- | --- |
| **`red_team_one_accounts_range_cannot_reach_into_the_next_accounts_devices`** | One account's devices are now a *range* rather than a filtered scan, so the filter **is** the key layout. Get the boundary wrong and a member's lookup returns the neighbouring account's machines — a privacy failure and an address book that tells people to dial strangers. Tested on the property that makes the range safe, with adjacent account ids built on purpose: every key of account *n* sorts below every key of account *n+1*, whatever devices either holds. |
| **`the_index_and_the_claims_never_disagree_whatever_is_done_to_them`** | Two tables answering one question must never drift: a first enrolment, a superseding claim, a withdrawal, and a second account's machine that must not appear. Compares the indexed lookup against the whole-table walk it replaced. Catches a write path that updates one table and not the other, which reads to a member as their machines vanishing from the address book. |
| **`a_device_enrolled_by_an_older_binary_is_found_again_at_the_next_start`** | The operation that breaks a repair conditioned on "the index is empty", and it is one that has been performed on the Pi: **downgrading the coordinator binary**. An older build enrols devices by writing the claims table and knowing nothing of the index, so coming back up the index is *stale* rather than empty and the repair would skip. Those machines would be permanently invisible — `claim_for` knows them, they announce, and `peers_of` never returns them. The condition is row counts disagreeing, which covers empty and stale alike. Found by the Rodin audit of 2026-09-18. |
| **`a_directory_written_before_the_index_existed_is_repaired_on_open`** | The upgrade. A coordinator running since before this table has claims and no index; reading that as "this account has no devices" would be silent and total — every member told their machines are gone, and the only clue being that it started at an upgrade. The file is repaired on open instead, the same rule as the holder ledger's second ordering. |

# `itsanas-coord` — asking whether a member can be reached (15)

The one question a machine cannot answer about itself: a node knows it reached
the coordinator, because it just did, and nothing tells it whether anything can
come back. A member whose port forward is wrong looks, to every other member,
exactly like a member who is switched off — so until this existed the failure
was invisible on both sides.

It is also the only request that makes a coordinator *act* on the internet
rather than answer about it, which is why half of these tests are about what it
refuses to do.

| Test | What it proves |
| --- | --- |
| **`red_team_a_probe_cannot_be_aimed_at_the_coordinators_own_network`** | A coordinator that dials what a caller names is a port scanner with somebody else's address on it. It dials only what the caller **announced**, which carries that device's own signature, and never a private, loopback, link-local or CGNAT address — which would be a scan of the coordinator's own LAN, the one network a member has no business reaching. Checks six ranges a home actually uses, and the three public shapes the feature exists for. |
| **`red_team_a_device_with_no_account_cannot_make_the_coordinator_dial_anything`** | Device keys are free keypairs, so completing a handshake identifies a caller and vouches for nothing. The refusal has to name *enrolment*: an unenrolled device also has no presence, so "there is nothing to probe" refuses it by accident today and would stop doing so the day anything else writes a presence. |
| **`a_withdrawn_device_stops_being_probed_for`** | Withdrawal is the account saying a machine no longer speaks for it. A stolen laptop keeps its key, and must stop buying the coordinator's outbound connections with it. |
| **`red_team_hosts_lists_only_another_accounts_live_offering_machines`** | `Request::Hosts` lists a machine of another account that offers space and was heard within `PRESENCE_TTL`, and no other: not the asker's own, not one withdrawn, offering nothing, silent, of a suspended account, parked on a relay (which joins machines of one account) or at a home address: named, those took the places of hosts that answer. The client filters some of these again, so this reads the coordinator's own list. Sabotaged by dropping each condition of `hosts_for` (`scripts/sabotage/coord.json`, `hosts-named.json`). |
| **`a_device_that_never_announced_is_told_so_rather_than_probed`** | There is nothing to probe, and the alternative — letting the caller supply an address — is the scanner above. |
| **`red_team_asking_to_be_probed_again_and_again_buys_one_probe_an_hour`** | Without a budget, a member's daemon turns every round into an outbound connection the coordinator pays for, which is the load this design exists to keep off it. Also checks that the window *reopens*: a machine that really did move must be able to find out it is reachable again. |
| **`red_team_a_probe_that_reaches_a_different_machine_is_not_a_success`** | The reason the probe is a device-authenticated handshake and not a connection. A forward pointing at the wrong host — the other Pi, a printer, a neighbour on the same public address — is an open port, and reporting it as success tells a member their setup works while every peer that dials them is refused by the device pinning. |
| **`a_probe_slot_is_given_back_however_the_probe_ends`** | A slot not returned is a limit that shrinks to zero, and every probe of an unreachable member is a failure path. **It found a real one**: the guard was built with `then_some`, which evaluates its argument eagerly, so a refused slot was constructed and immediately dropped — the counter underflowed to `usize::MAX` and the next probe panicked on the increment. |
| **`red_team_a_host_that_takes_the_connection_and_says_nothing_ends_the_probe`** | A host that accepts the connection and never speaks is reported unreachable within seconds. The handshake had no limit: one such host held the only thread of the unasked probes, and the coordinator could not stop. Sabotage (a minute allowed): red. |
| `a_probe_that_reaches_the_device_says_so` | The happy path, against a real TLS listener: reachable means *this device answered here*. |
| `a_probe_of_an_address_where_nothing_listens_says_nothing_answered` | The answer names what a person should go and look at — a forward, a firewall — rather than reporting a number. |
| `a_probe_of_a_name_that_does_not_resolve_says_that_rather_than_timing_out` | DNS and a closed port are different problems, fixed in different places, and must read differently. |
| **`red_team_a_name_that_resolves_into_a_private_network_is_not_dialled`** | The bypass, and it was live for an afternoon: the guard on the announced string treats a *name* as public — correctly, since what it resolves to is the resolver's business — and the dial then resolves it. `nas.example.org` pointing at `192.168.1.10` walked through a guard written to stop exactly that. The check that counts is on the resolved address, before any socket. The sabotage run that proved the hole reached the real daemon on the machine the test ran on. |
| `measure_what_one_lookup_costs_across_a_fleet` | `#[ignore]`d, and a measurement rather than an assertion: what one address lookup costs with 0, 500, 1500 and 3000 devices in the directory. The numbers are in ROADMAP "Known ceilings"; they exist so the decision to index claims by account is made against a number rather than an intuition. |
| **`red_team_a_host_already_holding_is_named_and_neighbours_do_not_hide_the_rest`** | A host a machine names as holding its copies is told of wherever it is among thirty, and the few others begin at a point no stranger can work out. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

# `itsanas-coord` — the coordinator server (45)

Twenty-six integration tests in `tests/coordinator/` and sixteen unit tests beside
the code. A real coordinator on a real socket: real directory, real TLS with
device authentication, real signatures, real framing.

One number in the heading, and the split in prose, so that
`scripts/check-counts.py` can add the headings up: the sum of every heading
naming a crate has to equal that crate's real test count, and a heading carrying
two numbers made `itsanas-coord` look eight short.

| Test | What it proves |
| --- | --- |
| **`red_team_a_restarted_coordinator_still_refuses_a_spent_escrow_budget`** | Two real coordinator runs over one directory file: the escrow budget spent in the first is refused in the second, so a restart does not hand a passphrase guesser a fresh budget. Sabotaged (server skips the disk count): red. |
| **`red_team_a_serving_coordinator_probes_a_host_nobody_asked_about`** | A real serving coordinator, its unasked probes at a 20 ms mean, a host offering space announced at a listener on this machine (the `hostile` switch `dial_private` lets probes reach loopback, which no coordinator built to run can): within seconds the directory counts probes of it, every one answered by the device-proving handshake. Sabotage (no probe loop in `serve_admitting`): no probe is ever counted. |
| **`red_team_a_trickled_handshake_is_cut_off_by_the_coordinator`** | Every member dials this one address, so a slot held by a caller trickling its handshake is a slot no member gets. The deadline is unit-tested in `itsanas-tls`; this proves the coordinator applies it. Fails when the coordinator ignores its deadline. |
| **`a_member_s_device_list_includes_a_machine_that_has_gone_quiet`** | `device list` was built on `Peers`, which drops a device silent for a week — the lost laptop the list is opened to find. Every live enrolment is listed, heard-from first; one that never announced reads as never heard from rather than fresh; a withdrawn one is absent. |
| **`red_team_a_stranger_cannot_list_another_member_s_devices`** | Another member and an unenrolled keypair are both refused the list of pledges and silences. |
| **`red_team_no_damaged_message_crashes_or_stalls_the_decoder`** | Every coordinator request and response, fifteen hundred damaged copies each, both directions: a coordinator decodes before it knows the sender, a client decodes whatever answered. Each is decoded or refused, none panics, all in bounded time. Sabotaged (an id decoder that slices 32 bytes without checking): red. |
| **`red_team_a_message_that_changes_its_bytes_changes_the_version`** | The full bytes of one of every coordinator message, folded (FNV-1a), one row per published `COORD_VERSION` that is never edited, the last row the current version. #435 added a field to a presence and left the version at 1; the number test passed, every client of the release before read "Hit the end of buffer", and the fleet was red a week. Sabotaged (a presence without its `head`, as before #435; the version raised with no row): red each. |
| **`red_team_coordinator_messages_keep_their_wire_numbers`** | Every request and response is written under the number deployed coordinators and clients already read it by; an exhaustive match stops a new variant compiling until it is numbered. |
| **`escrow_is_stored_by_an_enrolled_device_and_recovered_by_name_alone`** | MVP acceptance test D at the protocol layer. A machine with no device, no account and no key fetches the sealed container using only the username, and the passphrase is what opens it. |
| **`red_team_reconnecting_does_not_reset_the_escrow_attempt_budget`** | The escrow blob is the one thing reachable without proving anything, so the rate limit is the whole defence. A per-connection counter would be no counter: an attacker reconnects, pays one handshake, and works through a word list. |
| **`red_team_one_address_cannot_draw_up_a_list_of_names`** | One question about each of many names, from one address: the per-name budget never sees it. `NAME_QUESTIONS` per address and per hour, each `Lookup` and `GetEscrow`, and each `Register` and `RegisterInvited` that is refused; past it the same refusal for each, on a fresh connection with a fresh key too, and requests about no name still answered. Sabotaged (the budget always allows; `Register` not counted): red each. |
| **`red_team_machines_registering_their_own_names_never_run_out`** | A household's machines sit behind one address and register their own entry again and again. Counted like questions, an account's machines ran the address out of its budget and setup failed for the next one (found by CI: `red_team_a_refusal_naming_only_some_devices_says_so` enrols forty). Only a refused registration is counted. Sabotaged (every registration counted; a refused one not counted, against the budget test): red each. |
| **`red_team_no_answer_about_a_name_leaves_before_the_floor`** | A container, a decoy, a name found and one not found, a registration and an invited one each take at least `NAME_ANSWER_FLOOR` (200 ms) to answer, far above the work that differs between them, so timing the answers over many samples says nothing about a name. Sabotaged (no wait; `RegisterInvited` not floored): red each. |
| **`red_team_a_coordinator_behind_a_slow_throttled_path_still_answers`** | A member in China reaching a coordinator in France, simulated: 250 ms per piece each way and 4 KiB/s (`itsanas_testkit::path`). Handshake, registration and a recovery fetch all go through, so no deadline of this project, the client's whole-session `COORD_SESSION_BUDGET` included, is tighter than such a path needs; nothing the client sent across names the project. Sabotaged (a one-second budget; the server name back in the hello): red each. |
| **`red_team_a_coordinator_trickled_by_the_path_is_given_up_at_the_deadline`** | A path that lets a byte through every 100 ms never trips a per-read timeout; a client with no deadline on the whole session (a daemon's round, a recovery) waited as long as the path dripped. Now it gives up at its budget. Sabotaged (each read given the full per-read timeout): red, the client still waiting at 30 s. |
| `a_connection_cut_by_the_path_fails_at_once_and_the_next_dial_answers` | A censor resets a connection it dislikes (a zero-linger close, an RST): the client says so in under five seconds, not after a timeout, and the next dial works. |
| **`red_team_an_unenrolled_device_cannot_overwrite_someone_elses_escrow`** | Replacing a member's container with one whose passphrase you chose would either take their account or — quieter — destroy their ability to recover, discovered on the day they needed it. |
| **`red_team_a_machine_is_enrolled_by_itself_only`** | A claim on a machine never seen, sent from another one's connection, is refused, and its owner enrols it after. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_a_device_cannot_publish_an_address_for_a_device_it_does_not_own`** | Announcing somebody else's device at an address you control black-holes their machines. TLS pinning stops data being exposed; nothing else stops the denial of service. |
| **`red_team_a_name_cannot_be_taken_over_by_a_different_key`** | A username pointing at the wrong key sends everyone looking that member up to an impostor. |
| **`red_team_an_oversized_username_is_refused_before_the_directory_sees_it`** | Nothing downstream has to be robust against a caller-chosen length. |
| `escrow_is_off_until_a_blob_is_stored_and_can_be_withdrawn_again` | Passphrase recovery is a trade, so it is opt-in *and* reversible. Without the second half the only safe choice would be never to use it. |
| `a_member_registers_enrols_a_device_and_is_then_findable_by_name` | The ordinary path end to end: after this, somebody who knows only a username can reach the machines. |
| `a_connection_that_asks_too_much_is_told_why_rather_than_cut_off` | A silent close surfaces as "connection aborted by your host software", which reads like a firewall and sends whoever is debugging it an hour in the wrong direction. |
| `the_peer_list_is_bounded_however_many_devices_a_user_enrols` | A member with a thousand devices is not a way to make the coordinator send a thousand records to anybody who asks. |
| `a_version_below_the_window_is_refused_rather_than_guessed_at` / `asking_about_an_unknown_name_says_so_rather_than_inventing_one` | No optimistic guessing, no invented answers. |
| **`red_team_a_newer_client_is_answered_at_the_coordinators_version`** | A client ahead of the coordinator is welcomed at the coordinator's version, and a client accepts a Welcome at an older version in the window: both sides speak `min(theirs, ours)` (`MIN_COORD_VERSION`, `agreed`), where any difference used to cut a member off until both sides updated (§8 18). Sabotaged (welcome only an equal version): red. |
| **`red_team_a_coordinator_from_before_the_window_still_answers_an_updated_client`** | `agree` (`server/client.rs`) asks a refused hello again at `MIN_COORD_VERSION`: against a coordinator that speaks its own version only, as every build before the window did, an updated client still agrees on version 1. The live coordinator was such a build when 0.1.23 raised `COORD_VERSION` to 2, and the fleet's runner could not register for two days. Sabotaged (the second hello dropped): red. |
| `a_coordinator_that_speaks_nothing_this_build_does_is_refused_with_its_own_words` | A coordinator refusing both hellos leaves the client with the coordinator's own first refusal, not a guess. |
| **`red_team_one_device_cannot_probe_a_new_address_every_time`** | One device asking for ten different public addresses at one instant has exactly `PROBES_PER_DEVICE` probed, another device is still allowed, a repeated address is refused without spending the device's budget, and the window reopens after `PROBE_WINDOW`. |
| **`red_team_one_ipv6_site_cannot_fill_the_address_table`** | With a 64-entry table, one question from each of 64 /64s of one /48 leaves room, and an unseen IPv4 address is still allowed its question. |
| `a_full_escrow_table_is_a_documented_ceiling` | `docs/ROADMAP.md` states `ESCROW_TRACKED`'s value and the IPv4 address and IPv6 /48 counts computed from `ESCROW_TRACKED`, `ESCROW_WINDOW`, `NAME_WINDOW`, `NAME_QUESTIONS` and `NAME_BLOCK_SHARES`. |
| **`red_team_a_request_sent_a_byte_at_a_time_gives_its_place_back`** | A caller that sends its request a byte at a time loses its place at the end of the time a request has; one that asks slowly, each request whole, is answered. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |
| **`red_team_a_strangers_fetches_do_not_lock_the_owner_out`** | The recovery questions of a stranger spend the stranger's count, not the owner's elsewhere; all together have a bound, in memory. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

Unit tests in `service.rs` and `protocol.rs` cover the limiter's arithmetic and
the open-request list:

| Test | What it proves |
| --- | --- |
| **`red_team_grinding_one_account_is_cut_off_after_a_few_attempts`** | The limiter does what the whole centralisation argument rests on. |
| **`red_team_flooding_invented_names_cannot_reset_a_real_account_counter`** | The limiter is itself a table a stranger writes into. A full table that evicted the oldest entry would let an attacker clear their own counter by inventing names. |
| **`only_hello_and_escrow_retrieval_are_reachable_without_proving_anything`** | The hostile-internet argument rests on this list being two items long, so it is asserted rather than described. |
| `a_log_line_never_contains_anything_a_caller_wrote` | Otherwise a stranger picks their username and writes into the operator's journal. |
| `the_budget_comes_back_after_the_window` | Somebody who mistypes five times is not locked out of their own account for good. |
| `expired_windows_are_forgotten_so_the_table_does_not_fill_with_history` / `a_name_that_was_never_asked_about_is_allowed_once_the_table_has_room` | The bound holds without leaking history. |
| `a_request_round_trips_through_postcard` | The encoding. |
| **`red_team_a_withdrawn_device_is_introduced_to_nobody`** | A device whose claim was withdrawn gets an empty host list while its account's other machine still gets the host, and once the account is suspended that machine gets an empty list too. |
| `a_held_or_poisoned_escrow_limiter_holds_up_no_other_request` | A `Peers` request is answered while another thread holds the escrow limiter, and after a thread panics holding it a `GetEscrow` still gets an `Escrow` answer. |

---

# `itsanas-wire` — framing (20)

Every byte parsed here comes from a stranger's computer.

| Test | What it proves |
| --- | --- |
| **`an_oversized_length_is_rejected_before_anything_is_allocated`** | Five bytes on the wire asking the peer to reserve four gigabytes. On a Raspberry Pi a handful of these is fatal. |
| **`every_truncation_of_a_valid_frame_is_an_error_and_never_a_panic`** | Every prefix of a valid frame, rejected rather than half-parsed. |
| **`corrupting_any_byte_never_panics`** | Every single-bit corruption of every byte. The decoder may reject; it may not abort the process. |
| **`arbitrary_garbage_never_panics`** | Random bytes fed to both the one-shot decoder and the streaming reader. |
| **`the_reader_does_not_grow_without_bound_on_a_stalled_frame`** | A peer that sends a header then trickles bytes forever cannot make the buffer exceed one maximum frame. |
| **`a_frame_split_across_reads_is_reassembled`** | The normal case on a real stream, byte by byte. |
| **`an_unknown_wire_version_is_refused_not_guessed_at`** | No silent reinterpretation of a future format. |
| `a_frame_exactly_at_the_limit_is_accepted_and_one_byte_over_is_not` | The boundary is where it is documented to be. |
| `several_frames_in_one_read_are_all_returned` | Batched arrivals are all delivered, leaving nothing buffered. |
| `the_header_is_exactly_as_documented` | The layout matches the doc comment. |
| `a_frame_round_trips` / `an_empty_payload_is_a_valid_frame` | The basic paths. |
| **`red_team_an_answer_late_after_a_timeout_is_never_taken_for_the_next_one`** | A scripted stream whose first read times out, then yields answers A and B: the first `exchange` fails with an i/o error, and the second fails with `StreamError::Desynced` instead of returning A as its answer. The field logs showed a timed-out claim, then places, challenge and heads each answered with the reply to the request before. A plain `receive` after it still reads A, because polling with read timeouts is how listeners wait. Sabotaged (`desynced` never set): red. |
| **`red_team_a_question_is_never_answered_by_what_an_earlier_one_is_owed`** | With two questions asked ahead and one answer read, a third question that expects its own answer is refused until the second has been read; an answer nobody owes is not waited for. Sabotaged (the count of what is owed ignored): red. Plan `scripts/sabotage/first-backup.json`. |
| **`red_team_answers_that_came_are_read_after_a_request_that_could_not_go`** | Two requests go, the third finds the line broken: the answers to the two are read, no request goes any more, and nothing past what was asked is taken. Every chunk already here used to be thrown away with the line and fetched again. Plan `scripts/sabotage/cut-answers.json`. |

The five remaining tests cover `Connection`, the generic `Read + Write` wrapper:

| Test | What it proves |
| --- | --- |
| **`a_close_part_way_through_a_message_is_an_error`** | A peer that hangs up mid-frame must not have its partial response treated as complete. This is the difference between a truncated answer and a short one. |
| `a_clean_close_between_messages_is_not_an_error` | The legitimate case is not turned into a failure. |
| `an_oversized_frame_is_refused_rather_than_buffered_towards` | The limit is enforced on the streaming path too, not only the one-shot decoder. |
| `a_message_round_trips` / `several_messages_come_back_in_order` | The basic paths, and that nothing is left buffered between messages. |

---

# `itsanas-tls` — device authentication and listener limits (36)

Six unit tests in `auth.rs`, four in `session.rs`, six in `limits.rs`, eleven in
`reach.rs`, five integration tests in `tests/handshake.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_relayed_address_is_never_counted_as_dialable`** | §8 0v: a `relay:<device>@<at>` presence counts as private -- it ranks after a direct address that works and `doctor` never counts it as dialable. Sabotaged (check off): red. |
| **`red_team_an_address_list_is_capped_and_skips_what_does_not_parse`** | An announced address may list several, comma-separated (HANDOVER §8 0u); a dialler tries at most `MAX_LISTED` (4) of them, a bad entry does not hide a good one, an empty list is an error. Sabotaged (cap off): red. |
| **`a_proof_from_one_session_is_worthless_in_another`** | The property the whole transport rests on. A man in the middle who terminates TLS has two sessions with two different exporters, so a captured proof cannot be relayed into the other one. If this test is ever weakened, authentication becomes replayable and nothing else in the crate catches it. |
| **`the_payload_never_reaches_the_socket_in_plaintext`** | Records every byte actually written to the socket and scans it for a canary. Proves the encryption is on the wire, not merely configured. |
| **`dialling_a_device_and_reaching_a_different_one_is_refused`** / `dialling_a_known_peer_refuses_a_different_answer` | An address that resolves to the wrong machine is refused rather than trusted — the coordinator hands out addresses and is not trusted to say who lives at one. Tested at both the proof layer and the socket layer. |
| `claiming_to_be_another_device_fails` / `a_tampered_signature_is_refused` | The two direct forgeries. |
| `an_honest_proof_identifies_the_device` / `the_proof_round_trips_through_the_wire` | The mechanism works, and works through framing. |
| `a_server_learns_who_called_without_being_told_in_advance` | A node can serve a device it has never met, which is what lets anyone offer storage. |
| `every_process_presents_a_different_certificate` | Certificates are anonymous and disposable, so an observer cannot correlate two connections by them. |
| `two_devices_authenticate_each_other_and_exchange_a_message` | End to end over a real socket. |
| **`red_team_a_handshake_trickled_a_byte_at_a_time_is_cut_off_at_the_deadline`** | A read timeout bounds one read, not a handshake: a caller sending a byte a little inside it holds a server slot for ever. `accept_within` gives every read and write only what is left of a total deadline. Fails when the deadline is ignored. |
| **`red_team_a_side_that_is_gone_is_said_once_and_what_it_sent_is_read`** | A write that finds the other side gone fails once, and later ones are dropped, so rustls, which writes before it reads, reads what had come; a write that only waited too long fails each time. Plan `scripts/sabotage/cut-answers.json`. |
| **`red_team_a_hello_names_no_server_a_filter_could_match`** | Parses the client hello as a censor's filter does: a TLS 1.3 hello with no `server_name` extension at all, and no "itsanas" anywhere. Every hello used to carry `itsanas.invalid`, one rule for a national filter to block every member on any port. Sabotaged (the fixed name back; an ordinary name, `example.com`): red each. |
| **`the_deadline_is_lifted_once_the_caller_has_authenticated`** | The deadline is for proving who you are. The first version restored the idle timeout through a clone of the socket, and on Windows a duplicated socket handle does not share its timeouts, so an authenticated peer was cut off a few hundred milliseconds in. This test found it. |
| **`red_team_one_address_cannot_take_every_slot`** | One machine opening connections until the global cap is reached leaves the listener up and serving nobody else. At most `per_address` from one IP address. |
| **`red_team_one_device_key_cannot_hold_more_than_its_share`** | The same, for a proven device key dialling from several addresses. |
| **`red_team_one_ipv6_subnet_cannot_take_every_slot_by_changing_address`** | A household on IPv6 owns a /64 and can give every connection its own source address, so counting single addresses stops nobody. IPv6 is counted by its /64. |
| **`red_team_one_ipv6_line_cannot_take_every_slot_with_its_many_subnets`** | A line handed a whole /48 holds twice what one address may, whatever the /64 of each connection. Sabotaged (`attack-tls.json`): red. |
| **`red_team_strangers_leave_a_quarter_of_the_slots_to_known_machines`** | Callers nobody here knows hold three quarters of the slots at most; a slot given back is free again. Sabotaged (`attack-tls.json`): red. |
| `an_ipv4_caller_is_one_caller_however_it_arrives` | A dual-stack listener sees IPv4 callers as `::ffff:a.b.c.d`; they are counted as the IPv4 address, not as a second caller. |
| `the_overall_cap_holds_across_addresses` | The global cap is a cap. |
| **`a_closed_connection_gives_its_slot_back_even_after_a_panic`** | A slot that is never returned is a limit that shrinks, one crash at a time, until the listener serves nobody. |
| `a_test_on_a_developers_windows_listens_to_this_machine_alone` | Windows' firewall asks a person about each program that listens to the network, by path, and every build of a test is a new one: 408 programs had rules on one laptop. `.cargo/config.toml` sets `ITSANAS_LOOPBACK_ONLY=1`, under which `every_interface` is `127.0.0.1` and `[::1]`; CI sets 0 and listens everywhere. |
| **`a_second_listener_cannot_take_a_port_this_one_holds`** | `SO_REUSEADDR` on Windows does not mean what it means on Unix: set on the node's own socket, it lets a *second* process bind the port and take its traffic. `TcpListener::bind` does not set it there, and the dual-stack socket built by hand does. **This test failed the moment it was written**, on the first version of `bind_dual_stack`, which is why Windows takes two plain std sockets instead (`listen_on`). |
| **`red_team_a_second_listener_cannot_take_the_ipv6_port_this_one_holds`** | The same for the IPv6 half Windows binds as a socket of its own: while a node holds `0.0.0.0:p`, neither a plain bind of `[::]:p`, nor one asking for `SO_REUSEADDR`, nor a second node can take it. The wildcard only: on Windows a bind to one specific address of the machine (the announced global IPv6 one, `[::1]`, `127.0.0.1`, the LAN address) still gets in beside the node with no option and takes that address's callers, measured 2026-10-30; only `SO_EXCLUSIVEADDRUSE` stops it, which needs `unsafe`. Red before the fix (Windows had no IPv6 half, so `[::]:p` was anybody's). Sabotaged on Windows: no IPv6 half, red; the IPv6 half built with `socket2` and `SO_REUSEADDR`, red (the `SO_REUSEADDR` bind gets in). |
| **`a_node_asked_for_every_interface_is_reachable_over_ipv6_too`** | `listen = 0.0.0.0:9797` is the default and it is IPv4 only, so every IPv6 caller was refused by a node that believed it was accepting from everywhere. IPv6 is the one route between two houses that needs no port forward and costs nothing per machine, so an IPv4-only listener cannot use the cheapest path there is. A wildcard bind takes a dual-stack socket, or on Windows since 2026-10-30 `0.0.0.0` and `[::]` on one port, and both `[::1]` and `127.0.0.1` connect; on a machine with no IPv6 the test asserts the fallback instead, because refusing to start there would be a regression in exchange for a reachability that machine cannot have. Red on Windows before the fix (its `cfg!(windows)` exemption removed); sabotaged by keeping the IPv4-only listener there: red. |
| **`an_address_that_does_not_answer_does_not_hide_the_one_that_does`** | A dual-stack name resolves to an AAAA record *and* an A record, and plenty of networks drop IPv6. Connecting to only the first resolved address turned "one of two routes is shut" into "the peer is down". Fails when the dialler stops at the first address. |
| `an_address_that_names_one_interface_is_not_widened_to_all_of_them` | The dual-stack substitution happens only where the configuration said "anywhere". Widening `127.0.0.1` would put a node meant to be private on every interface of the machine. |
| `nothing_answering_anywhere_is_still_an_error` | Trying several addresses must still fail when none answers, rather than returning the last error as success or hanging on an empty list. |
| **`a_failure_on_every_address_says_what_each_one_answered`** | Fleet run 40478381966: 31 dials from a runner with no IPv6 to a `v4,[v6]` pair printed only "Network is unreachable", the IPv6 attempt's excuse, and never what the IPv4 attempt answered. The error now names every address and its answer, and takes the kind of the first failure that is about the peer, not about this machine's routes. Sabotaged (the kind of a route failure kept): red. |
| `a_failure_on_one_address_is_that_address_s_own_error` | One address: its own error, kind and text, so a log that names the address does not name it twice. Sabotaged (every failure rewrapped): red. |
| `a_dial_to_two_closed_ports_names_both` | The same through the real dialler: two closed ports on this machine, both named in the error. Red before the fix, with the platform's "refused" for the second port alone. |
| **`red_team_a_listener_that_echoes_the_callers_proof_is_refused`** | `connect` with no expected device returns `TlsError::ReflectedProof` when the listener answers with the dialler's own `AuthHello`. |

---

# `itsanas-coord` — at most `MAX_DEVICES_PER_ACCOUNT` live devices per account (7)

Decided by Nicolas on 2026-09-30 at 5, raised to 10 on 2026-10-22 and to 20
on 2026-11-20; every count below is derived from the constant, so "full" means
`MAX_DEVICES_PER_ACCOUNT`. Six unit tests in `directory/tests/claims.rs` and one
integration test in `tests/coordinator/transport.rs`. `MAX_DEVICES_PER_ACCOUNT` in
`claim.rs`; `Directory::bound_devices(false)` plays a coordinator older than
the bound, behind `cfg(test)` and the `hostile` feature.

| Test | What it proves |
| --- | --- |
| **`red_team_one_device_too_many_is_refused_and_nothing_is_written`** | One live claim more than the bound is refused as `TooManyDevices`, naming the account's devices and `itsanas device forget <id>`, and neither table changes: a written claim would be listed to every machine of the account. Sabotaged on the count (`if false`) and on the command in the message; the count sabotage re-checked red at 10 before the later increase to 20. |
| **`red_team_a_withdrawn_slot_lets_one_more_in_and_the_withdrawn_device_stays_out`** | One withdrawal frees one slot, not two; the withdrawn device's live claim re-signed after it is refused, stays withdrawn and is not counted. Sabotaged by counting withdrawn claims as live. |
| **`red_team_re_signing_a_live_device_on_a_full_account_takes_no_slot`** | A new claim for a device already live (a pledge change, `register` again) is kept on a full account. Counting it would lock a full account out of every pledge change. Sabotaged by counting every live claim. |
| `an_account_already_above_the_bound_keeps_its_devices_and_cannot_add_one` | Two more devices than the bound, enrolled by an older coordinator, stay live and can re-sign; one more is refused with the real count. The bound is not applied backwards. |
| `a_full_account_does_not_stop_another_account_enrolling` | The count is per account, read through the owner index range. |
| **`red_team_a_client_older_than_the_bound_is_refused_in_words_on_the_wire`** | Mixed versions: one claim too many sent as any client sends it gets `Response::Refused` at once, with the device ids and `itsanas device forget` in the text an old client prints, and nothing written. Not a hang-up an old client would retry, not a `Done`. |
| **`red_team_withdrawals_of_devices_never_claimed_are_bounded`** | One account's withdrawals of device ids it made up are refused past 256; that of a machine claimed here never is. Sabotaged (`scripts/sabotage/audit-2.json`): red. |

# `itsanas-coord` — a host's declared level, and the coordinator's own probes (11)

A host may declare the availability it keeps (`Request::Declare`); the coordinator dials hosts offering space at times drawn from the operating system's random source, more often those that declared more, with the device-proving handshake of `CheckMe`, and counts what answered per day over `PROBE_DAYS`. `Request::Measured` gives the counts and their Wilson lower bound. Five unit tests in `service/tests/measure.rs`, three in `server/rounds/tests.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_host_answering_some_probes_is_measured_below_what_it_declared`** | A host declaring 99 % that answers 30 of 40 probes made by `probe_once`, the serving loop's step, is reported as declared 990, 40 probes, 30 seen, a lower bound between 50 % and 75 %. Sabotage (every probe counted as answered): red. |
| **`red_team_a_coordinator_cut_from_everybody_blames_no_host`** | A probe that finds nobody counts against the host only if somebody reached the coordinator within the last hour; heard by nobody, its own line is what is cut. An answer always counts. Sabotaged (every failure counted): red. |
| `a_declaration_alone_is_answered_with_no_probe_and_no_bound` | A declaration with no probe comes back with zero probes and a zero bound; taken back (level 0) and never probed, the device is not in the answer. |
| `a_band_is_answered_as_said_and_taken_back` | A band said with no level is in the answer to `Measured`; said nothing more, the device is no longer in it. |
| `a_host_no_longer_heard_is_answered_with_no_measure` | 500 probes answered, then silence: past the presence's time to live, from when it is no longer probed, the host is answered with no probes rather than with the figure it left with. Sabotage (the counts answered whatever its silence): red. |
| `only_a_live_device_declares_or_asks_and_only_a_level_a_member_can_ask_for` | A device with no claim is refused both messages; 1, 500, 1000 and 9999 per mille are refused as declarations; more than `MAX_MEASURED_ASKED` devices in one question is refused. |
| **`red_team_unasked_probes_dial_only_live_hosts_offering_space_at_public_addresses`** | Of two hosts offering space, the one at a private address is not a candidate; none is once silent past `PRESENCE_TTL`, nor once withdrawn. |
| **`red_team_the_probes_of_a_host_are_kept_for_a_window_and_go_with_it`** | Probed every day for 400 days, a host keeps `KEPT_DAYS` days on disk, its level counts the last `PROBE_DAYS`, and its record of the year says on how many days it missed a call; its declaration and probes go with its withdrawal, and another's with its account. Sabotage (every day kept): red. |
| **`red_team_the_unasked_probes_keep_no_period_a_host_could_learn`** | A thousand gaps of the probe clock are all but all distinct, average about the mean, spread as much as an exponential does, stay within a thousandth and ten times the mean, and two clocks draw different schedules. Sabotage (a fixed gap): red. |
| `a_host_declaring_more_is_probed_more_and_one_declaring_nothing_still_is` | Over every roll, a host declaring 99.9 % is picked `weight(999)` times for each pick of one declaring nothing, which is still picked; the weights rise with the level. |
| **`red_team_a_thousand_devices_at_one_address_get_it_dialled_as_one_would`** | A thousand devices announcing one machine, two ports each, get it dialled `UNASKED_PER_DAY` times in a day, and again the next day; another machine in the same list is still dialled; a budget full of devices refuses a new one rather than forgetting one. Sabotage (the port counted with the address): red. |

# `itsanas-coord` — forgetting an account (2)

Added 2026-10-05, after a test account named `partner` held its name for
good and nothing could free it. `Directory::forget_account`, run by
`itsanas-coordinator --forget-account NAME` with the coordinator stopped.

| Test | What it proves |
|---|---|
| **`a_forgotten_account_frees_its_name_and_its_live_devices`** | The name can be registered again under another key, and the old account's live claim, escrow and id lookup are gone, so the coordinator hands out nothing of it. Forgetting a name nobody holds answers "none" rather than failing. |
| **`red_team_forgetting_an_account_keeps_its_withdrawals_final`** | A withdrawal is final for its device id (HANDOVER §6). If forgetting erased it, the same keys registering again would bring a stolen, withdrawn machine back with a fresh live claim. Sabotaged by dropping withdrawals with the rest: red. |

# `itsanas-coord` — what stops being kept (12)

A device's address and the date it was last heard from are erased once it has
been silent for `PRESENCE_KEPT_FOR` (thirty days; nobody is handed the address
after `PRESENCE_TTL`, seven), a deleted account's name once it is free again, and
a count of escrow fetches once its window is over or its account has gone.
`CoordService::expire` does all three, as the serving process starts and every
`EXPIRE_EVERY` (a day) after that. A `Lookup` answers a name and its key and
nothing else about the account.

| Test | What it proves |
|---|---|
| **`red_team_an_address_silent_past_the_keep_is_erased_with_its_availability`** | One second past the keep, the address and the date go together; at exactly the keep, and for a machine just heard, neither does. The enrolment stays, a withdrawn device's address goes too, and a second pass finds nothing. Sabotaged (no erase of either row; `>=`): red. |
| **`red_team_a_clock_set_back_erases_no_address`** | Clocks of 0, 1, and earlier than the row: nothing is erased, because a date this clock cannot make sense of is no evidence of silence. Sabotaged (`abs_diff`): red. |
| **`red_team_a_machine_with_no_real_time_clock_keeps_its_address`** | A Pi that says 1970 and was heard just now keeps its address. Judging by the date inside the presence would erase the one machine that is always on. Sabotaged (`at_unix` alone): red. |
| `a_presence_with_no_availability_record_is_judged_by_its_own_date` | Rows from a damaged file: old with no record is erased, dated after this clock is kept, unreadable is erased rather than stopping the pass. Sabotaged (each of the three): red. |
| **`red_team_a_retired_name_is_purged_when_its_year_is_over_and_not_before`** | Before `until` the row stays and the name is refused; at `until` it goes, a name retired ten seconds later does not, the deleted key stays refused, and the name can be registered. Sabotaged (purge all, purge none, one second early): red. |
| **`red_team_purging_escrow_counts_gives_a_guesser_no_fresh_budget`** | A pass leaves a spent budget spent inside its window and when the clock was set back; it drops what is past its window, and what cannot be read. Sabotaged (purge all, purge none, `abs_diff`, keep the unreadable): red. |
| `an_account_that_goes_leaves_no_escrow_count_behind` | `forget_account` and `delete_account` take the name out of `escrow_tries`; an invented name stays until its window is over. Sabotaged (no removal): red. |
| **`red_team_a_stranger_learns_nothing_from_a_lookup_but_the_key`** | An account with a date and an escrow blob, and one without, answer alike but for name and key: a date of 0 and an escrow flag of false. The directory keeps the real values and `GetEscrow` still hands out the blob. Sabotaged (either field as held): red. |
| `a_device_silent_past_the_keep_stays_enrolled_and_comes_back_by_announcing` | Peers until `PRESENCE_TTL` and not a second after; `Devices` shows address and silence up to the keep, nothing past it, and still lists the device; one announcement brings it all back. Sabotaged (no erase of the availability row; `>=`): red. |
| **`red_team_a_presence_in_an_old_format_hides_only_its_own_device`** | The fleet, 2026-11-16 to 22: after the coordinator moved to presences carrying the chain's length (#435), one row in the old format, from a device silent since, failed every listing of its account ("Hit the end of buffer"), so no machine of `test` or `partner` found the others. Such a row now reads as a device not seen, a sample skips it, and the expiry pass erases it whatever its record says. Sabotaged (`presence_of` strict; `presences_after` strict; the pass keeping it): red each. |
| `one_pass_erases_the_silent_addresses_the_free_names_and_the_spent_counts` | The pass the server calls covers all three tables. Sabotaged (each of the three skipped): red. |
| **`red_team_a_serving_coordinator_erases_silent_addresses_at_start_and_again_later`** | Two runs over a real socket. Default period: the old row is gone by the first answer, a row planted afterwards stays, and the one log line holds no address. Short period: a row planted while it runs goes without a restart, and a machine just heard stays. Sabotaged (no pass at start; none after; a pass every time round the loop; an address in the log): red. |

# `itsanas-coord` — deleting an account at its own request (2)

HANDOVER §8 0w (8), option A (Nicolas, 2026-10-12), with his red-team brief:
no use of the old name, no create/delete loop on one name. `Directory::
delete_account` takes a `SignedDeletion` signed with the account's key, fresh
within ten minutes; it writes the tombstone and retires the name for a year
before forgetting the account.

| Test | What it proves |
|---|---|
| **`red_team_a_deleted_name_stays_retired_a_year_and_its_old_key_never_returns`** | After a deletion the name is refused to a stranger for `NAME_RETIRED_FOR` (a year), so a loop of create/delete cannot cycle it and a friend's list does not show a stranger under it; the deleted key never registers again, under any name; the name is free after the year. Sabotaged twice (retirement ignored; deleted key let back): red. |
| **`red_team_only_the_account_itself_freshly_deletes_it`** | A deletion signed by another key over the victim's id, a stale request kept for later, and a request naming somebody else's account are all refused and the account stays; a real one is then reported by `deleted_among` with its signed request. Sabotaged twice (no freshness; any name accepted for the key): red. |

# `itsanas-node` device bound (`tests/five_devices.rs`, named when it was five) — the client's half of the bound (4)

| Test | What it proves |
| --- | --- |
| **`red_team_one_machine_too_many_refuses_to_enrol_itself_even_where_the_coordinator_would_not`** | Against a coordinator that would admit it, one machine more than the bound refuses before it signs, names the devices it read from `ClaimedPeers`, and the coordinator holds no claim for it. Sabotaged by ignoring the client's check (re-checked red at 10 on 2026-10-22), and by not reading `ClaimedPeers` on a machine not yet enrolled. Also: `coordinator::cap_named` reads every full id back out of the refusal, which is how the Android app puts a Withdraw button beside each (sabotaged by matching 12-character words: red). |
| **`red_team_a_machine_of_a_full_account_can_register_again`** | `itsanas register` on a live device of a full account succeeds: `Devices` answers only a live device, so an answer means a re-signing and the client does not count (not "am I in the list": the list is truncated, silent devices last, which `itsanas-redteam` showed could refuse a long-silent device of an account above the bound). A regression guard; the "already live" rule of `room_for` is sabotaged red in the next test but one. |
| **`red_team_a_new_machine_of_a_full_account_whose_machines_are_all_lost_can_free_a_slot`** | Found by `itsanas-redteam`: a full account's machines, lost or reinstalled, hold every slot, and the new machine is the only one left and is not enrolled. It is refused, the coordinator's refusal carries full device ids (a short one cannot be resolved by a machine refused `Devices`), a withdrawal by full id is accepted from it, and the freed slot takes it. Sabotaged by short ids in the refusal. The CLI half -- `itsanas device forget <full id>` no longer lists first -- was checked by hand against a real coordinator both ways (refused "only an enrolled device" without the change), not by a test. |
| `room_is_counted_in_live_devices_and_a_device_already_live_needs_none` | `coordinator::room_for` alone: one under the bound leaves room, the bound does not, and a device among them always has room. |

# `itsanas-node` account pledges (`tests/account_pledges.rs`) — what a person joining is told the account's machines offer (3)

| Test | What it proves |
| --- | --- |
| `a_person_joining_is_told_the_largest_pledge_of_the_accounts_machines_and_nothing_else` | Against a real coordinator, `account_pledge` answers the largest pledge the account's announced machines signed, nothing for a name nobody holds and nothing for another name. |
| `a_machine_that_has_not_announced_itself_offers_no_figure` | A registered machine that never published an address gives no figure: a pledge nobody could check against a published machine is not offered. |
| `an_unreachable_coordinator_is_an_error_and_not_a_figure` | A coordinator that cannot be asked is an error, so the page shows no figure instead of inventing one. |

# `itsanas-coord` — departures (3)

A device leaving on purpose tells the coordinator, which records it apart from a
silence for a regulation that does not exist yet. Nothing reads the record today.

| Test | What it proves |
| --- | --- |
| **`red_team_a_departure_notice_from_another_device_is_refused`** | A history anybody can write about somebody else is worthless to the regulation it is kept for. Two ways in, both refused with nothing recorded: a genuine notice delivered over another device's connection (a replay), and a notice naming a device and signed by another key (a forgery). Then the device itself is heard, so the refusals are not an accident of a broken path. |
| **`red_team_a_departed_device_keeps_its_slot`** | `itsanas leave` is not a withdrawal: on a full account, the departed device keeps its live claim and one device more is still refused with `TooManyDevices`. Freeing the slot is `itsanas device forget <id>` from another device, which `leave` now prints. Sabotaged (departure deleting the claim): red. |
| `a_departure_is_recorded_apart_from_a_silence` | The only reason to record departures is to keep them apart from silences: a device that stopped announcing without a word has none on record. Recording one changes nothing else yet — the device's last presence stands. |

# `itsanas-coord` — is this device still enrolled? (3)

§8 1c (ii). `Request::Standing` carries a claim the owner signed and is
answered with the coordinator's own claim for that device, so a host learns of
a withdrawal it could not otherwise know of. In `service.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_standing_answers_the_withdrawal_not_the_claim_presented`** | A withdrawn device re-signs a live claim and presents it; the coordinator answers with the withdrawal it holds. Sabotaged by echoing the presented claim. |
| **`red_team_standing_tells_nothing_about_a_device_the_caller_was_not_shown`** | A claim that does not verify is refused, and one signed under another account than the device's own is answered `None`: the question cannot be asked about a device the caller was never shown. Sabotaged by dropping either check. |
| `standing_answers_a_live_device_with_its_claim_and_an_unknown_one_with_nothing` | The ordinary answers: a live device's claim, and nothing for a device never enrolled. |

# `itsanas-coord` — what it writes to disk (1)

| Test | What it proves |
| --- | --- |
| **`red_team_what_the_coordinator_writes_to_disk_keeps_its_bytes`** | Every value the directory keeps (`Account`, signed claims and presences, `ClaimedPresence`, `LodgedInvitation`, `DepartureRecord`, `AvailabilityRecord`, `UsageRecord`) is folded and pinned one row per type and format (`directory/disk_bytes.rs`, §8 17): #435 made the coordinator read its own presence rows as garbage after an upgrade in place. Sabotaged (two fields of `UsageRecord` reordered): red. |

# `itsanas-coordinator` — crash (`tests/crash.rs`), the real binary killed (2)

| Test | What it proves |
| --- | --- |
| **`red_team_the_real_coordinator_erases_a_silent_address_as_it_starts`** | A directory left by an earlier run holds an address past `PRESENCE_KEPT_FOR`. The real `itsanas-coordinator` starts on it, answers once, and is killed; the file then holds no such address and still holds the enrolment. So the pass is wired into what is deployed, and is written down rather than left to the next flush. Sabotaged (no pass at start; the pass skips addresses): red. |
| **`red_team_a_coordinator_killed_mid_round_keeps_every_account_it_confirmed`** | Spawns the real `itsanas-coordinator`, registers an account, claims a device, announces (the one `Durability::None` write), kills the process outright (SIGKILL, `TerminateProcess` on Windows) and reopens `directory.redb` from the test: the account is present and `enrolled_counts` is (1, 1). Sabotaged by making every directory write non-durable: red. An in-process reopen could not tell them apart, because redb flushes on drop. |

# `itsanas-coordinator` — local, read-only inventory (1)

The local `--inventory` option opens an existing Directory without initializing
or changing it. It lists accounts in a stable order, includes claims of
suspended accounts, and prints addresses and last-seen values only when
available. Missing or unreadable state is an error, not an empty inventory.

| Test | What it proves |
| --- | --- |
| **`inventory_is_stable_read_only_and_includes_suspended_claims`** | Several accounts, including an empty and a suspended account; active IDs, a present and absent address, last-seen data, stable ordering, unchanged Directory bytes, and a missing Directory refusal. |

# `itsanas-coordinator` — founding the ledger and its seats (`chain.rs`) (2)

| Test | What it proves |
| --- | --- |
| `a_chain_is_founded_once_as_a_rehearsal_and_only_then_shared` | `--found-chain` begins the ledger once, as a rehearsal, with the directory's invite-only choice; a seat is added only after, and this coordinator's own is not removed. |
| **`red_team_a_seat_is_a_device_and_an_address_everybody_can_dial`** | A seat with no device, no host, no port, a port nobody can dial or a space in it is refused; an IPv6 address is taken. Sabotaged (`scripts/sabotage/many-coordinators.json`: a port nobody can dial): red. |

# `itsanas-coordinator` — the operator's orders (`till.rs`) (1)

Work not released; its tests are listed here when it is.

# `itsanas-coordinator` — mail through Mailjet (`mailjet.rs`) (3)

| Test | What it proves |
| --- | --- |
| **`red_team_a_mail_cannot_add_a_line_to_curls_request`** | An address with a quote and a newline, and a text with a `url = ` line, stay inside their quoted values: the config handed to `curl` is nine lines, none starts an `output` option or a `url` other than Mailjet's, and a quote in the secret is escaped. |
| `the_request_is_mailjets_v3_1_send_over_https_only` | The config begins with the `https://api.mailjet.com/v3.1/send` URL, restricts the protocol to `=https`, carries the recipient in `To`, and has `fail`. |
| `the_keys_are_never_in_the_debug_form` | `{:?}` of the sender shows neither the API key nor the secret. |

# `itsanas-node` several coordinators (`tests/many_coordinators.rs`) — a machine and two of them (2)

| Test | What it proves |
| --- | --- |
| **`red_team_a_machine_goes_on_with_another_coordinator_when_its_own_stops`** | A machine that knew one coordinator learns the others from it, and goes on looking up and announcing when that one stops. Sabotaged (`scripts/sabotage/countries.json`: the first that is silent ends it): red. |
| **`red_team_copies_are_held_to_the_countries_that_hosts_signed_for`** | Of three hosts, one in Portugal, one in France and one that says nothing, only the first is let in for Portugal; when no coordinator answers about a new choice, none is. |

# `itsanas-node` withdrawals (`tests/withdrawals.rs`) — the host's half, against a real coordinator (4)

| Test | What it proves |
| --- | --- |
| **`red_team_a_withdrawn_device_that_re_signs_stores_nothing_on_a_host`** | End to end: a device confirmed live stores; withdrawn from a sibling, it signs a fresh live claim, and a host that meets it asks the coordinator (`coordinator::standing`) and refuses it with `WITHDRAWN`. Sabotaged by `standing` never asking, and by the coordinator echoing the presented claim. |
| **`red_team_a_host_whose_coordinator_does_not_answer_stores_for_no_other_account`** | Nicolas's rule over a real socket: the coordinator is gone, `standing` fails, and the member's device is refused with `UNCONFIRMED`. Sabotaged by `standing` never asking. |
| `a_host_that_asks_when_a_device_presents_lets_it_store_on_its_first_round` | The inline asker against a real coordinator: a member presenting for the first time stores in the same connection. Red when the asker never asks. |
| **`red_team_a_host_whose_coordinator_is_not_pinned_stores_for_no_other_account`** | Found by the redteam agent: unpinned, the withdrawn device on the path answers "live" by echoing its own claim. Neither the round (`report.unpinned`, nothing asked) nor the inline ask asks an unpinned coordinator, and the member is refused `UNCONFIRMED`. Sabotaged by dropping `pinned` from each. |

# `itsanas-node` suspension (`tests/suspension.rs`) — the operator suspends an account, against a real coordinator (3)

The operator runs `itsanas-coordinator --suspend <username>` (`--unsuspend` lifts it) on a stopped coordinator. The account's machines are answered as unenrolled to a host asking, so it stores nothing new for them; what hosts already keep stays (a suspension can be lifted, a deletion cannot). It cannot register, enrol or announce, and is handed out to nobody. The operator reads nothing.

| Test | What it proves |
| --- | --- |
| **`red_team_a_suspended_accounts_machine_is_not_confirmed_so_a_host_stores_nothing_for_it`** | A confirmed machine stores; once its account is suspended, a host asking the coordinator refuses it with `UNCONFIRMED`, and the machine cannot re-enrol. Sabotaged by `standing` in the service ignoring the suspension: red. |
| **`red_team_lifting_a_suspension_lets_hosts_store_for_the_account_again`** | Suspended then lifted, the machine is confirmed and stores again. Sabotaged by `unsuspend` leaving the row: red. |
| **`red_team_suspending_one_account_leaves_every_other_account_storing`** | Bob suspended, Carol still stores and is still in the address book, and Bob is in nobody's. Sabotaged by `is_suspended` answering true for everybody once one account is suspended: red. |

# `itsanas-node` recovery by name (`tests/recovery_by_name.rs`) — what typing names at a coordinator tells, against a real one (1)

| Test | What it proves |
| --- | --- |
| **`red_team_a_wrong_name_and_a_wrong_passphrase_read_the_same`** | The right pair opens; a wrong passphrase for a real account and any passphrase for a name that does not exist fail with one message (`NOTHING_OPENS`), and the wrong name takes about as long, since it too runs Argon2id on the coordinator's decoy. "No recovery container for this name" came at once and confirmed every name typed. The floor hides a skipped Argon2id run from a cruder bound, so the quickest of four of each, taken in turns, is held within three quarters of a measured run (a skipped run shows as a whole one; shared runners put 0.58 of one between equal answers). Against an older coordinator that answers `Missing`, the client opens a decoy of its own and pays the same run. Sabotaged (the coordinator answering `Missing` and the client skipping its run): red; the coordinator alone answering `Missing` stays green, which is that second defence. |

# `itsanas-node` recovery with a mailed code (`tests/email_recovery.rs`) — an address bound and verified, against a real coordinator (1)

| Test | What it proves |
| --- | --- |
| **`red_team_the_passphrase_alone_no_longer_recovers_an_account_with_a_verified_address`** | A coordinator mailing into a channel: the passphrase alone opens the container before an address; after `bind_email` and `confirm_email` with the mailed code it is an error; `ask_recovery_code` then the container fetched with the mailed code (`fetch_container`) opens with the passphrase, after a wrong one too, and the same code a second time does not. Sabotaged (the gate in `escrow_given` dropped): red. |

# `itsanas-coord` — what a list of names costs (5)

What a coordinator says, and how fast, must not depend on whether a name exists: the per-address budget and the answer floor are in the server section above, the client's single message in `tests/recovery_by_name.rs`.

| Test | What it proves |
| --- | --- |
| **`red_team_a_recovery_fetch_reads_the_same_whether_the_name_exists_or_not`** | `GetEscrow` for a name with no container answered `Missing`, one question per name, which no per-name budget counts: the accounts worth a guessing attack, listed. Now an unknown name and an account without a container get a decoy of a real container's length and header, that opens under no passphrase, the same on every ask and across a restart (its key is kept in the directory), different per name. Sabotaged (`Missing` again): red. |
| **`red_team_without_a_valid_code_a_taken_a_retired_and_a_free_name_read_the_same`** | On an invite-only coordinator a stranger with no code, or a made-up one, was told "taken" or "retired until..." before the code was looked at: which accounts exist or once did. The code is now spent first, in the transaction that creates the account, so a refusal after it gives it back. Sabotaged (the retired check before the code, as it was): red. |
| **`red_team_every_address_of_one_ipv6_block_shares_one_name_budget`** | The name budget counts an IPv6 address by its /64, the block one subscriber holds, and an IPv4-mapped address as the IPv4 one. Sabotaged (the whole address as the key): red. |
| **`red_team_many_ipv6_blocks_of_one_site_share_its_budget`** | A provider hands out /64s by the thousand, so a /64 budget alone cost a script one more /64 per thirty names. A /48 asks at most `NAME_BLOCK_SHARES` (4) times the /64 budget, all its /64s together; another site and an IPv4 address are counted apart. Sabotaged (the /48 always allows): red. |
| **`red_team_the_messages_a_stranger_mails_with_are_charged_and_slowed`** | `AskRecovery`, `RecoverEscrow` and `RemindUsername` are each a question that spends the asker's own per-address budget (`is_a_question`) and each waits out the answer floor (`is_about_a_name`), so a stranger cannot spend the day's mail on a list of names or learn from the time which names have an address; a member's own `BindEmail` and `Email` are not charged. Sabotaged (`AskRecovery` dropped from either list): red. |

# `itsanas-coord` — what the coordinator mails, and how much (`mail.rs`) (7)

Three messages only: the code that verifies an address, the code a recovery needs once an address is verified, and a reminder of the account's name. They are queued and sent by another thread, and the provider's daily allowance is shared by every member, so it is bounded here.

| Test | What it proves |
| --- | --- |
| **`red_team_one_network_does_not_spend_the_days_mail`** | Accounts that ask from one address, one IPv6 /64 or one /48 are mailed 10, 10 and 20 messages a day; forty networks have one each. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_recovery_codes_asked_in_a_loop_leave_the_verifications_their_share`** | Recovery codes for as many accounts as the `Recover` share of the day holds are all queued; the next is held (`Held::Budget`), and a verification for a new account still goes out, because each purpose has its own share (`DAILY`). |
| **`red_team_one_account_is_not_mailed_twice_in_a_minute_nor_past_its_day`** | One account: a second message 30 seconds after the first is held; one every `ACCOUNT_SPACING_SECS` goes out until `PER_ACCOUNT_DAILY`, after which any purpose is held; a day later it is given back. |
| **`red_team_a_third_partys_address_takes_three_codes_a_day_at_most`** | Three verification codes to one address from three accounts go out; a fourth from another account, the same address spelt in other letter case, is held (`PER_ADDRESS_DAILY`), so nobody buries a stranger's inbox. |
| `a_full_queue_is_said_and_counts_nothing` | With `QUEUE` messages waiting, the next send answers `Held::Queue`. |
| **`red_team_a_flood_of_new_accounts_and_addresses_holds_no_more_than_the_days_mail`** | 5,000 sends for 5,000 distinct accounts and addresses leave the day's counts holding no more accounts and no more addresses than the day's allowance (200): an entry is kept only for a mail that was queued. |
| `only_a_mailable_shape_is_taken` | `plausible_address` takes `a@b.example` and a plus-tagged dotted one, and refuses an empty string, a missing domain or local part, two `@`, a space, an empty label, a trailing dot, a newline, and one longer than `MAX_WIRE_EMAIL`. |
| `a_code_is_eight_digits` | Fifty fresh codes are each eight ASCII digits. |

# `itsanas-coord` — binding an address, and recovering with a mailed code (`service/tests/email.rs`) (10)

| Test | What it proves |
| --- | --- |
| **`red_team_an_address_let_go_is_told`** | A verified address let go is mailed that it was; one that was never given is not. Sabotaged (`scripts/sabotage/doors-39.json`): red. |
| **`red_team_a_verified_address_keeps_the_container_from_a_passphrase_alone`** | Before an address, `GetEscrow` returns the real container. Once the address is verified, a request with no code and one with a code nobody mailed get something else (a decoy); a stranger's `AskRecovery` for the name mails the code to the bound address; that code with the name opens the real container once, and a second use does not. |
| **`red_team_a_stranger_who_spends_the_days_mails_keeps_nobody_out`** | Somebody who knows a name spends its recovery mails of the day: when its owner asks, nothing is mailed and the last code sent works for another quarter-hour. Sabotaged (left to its own quarter-hour): red. |
| **`red_team_wrong_guesses_leave_a_recovery_code_to_its_owner_until_its_quarter_hour`** | A code takes no harm from wrong guesses: anybody could spend its tries and keep the owner out. What bounds the guesses is each caller's own budget. After `CODE_LIFETIME_SECS` and a second it opens nothing. |
| **`red_team_one_mailbox_is_one_address_whatever_follows_its_plus`** | `bob+1@…` and `Bob+2@…` share the messages one address gets in a day. Sabotaged (`attack-coord.json`): red. |
| **`red_team_one_line_with_many_addresses_does_not_spend_the_tries_of_a_name`** | A line with thousands of /64 has twice the tries of one for a name, and the owner still has theirs. Sabotaged (`attack-coord.json`): red. |
| **`red_team_asking_a_code_says_nothing_of_the_name_and_mails_nothing_without_an_address`** | `AskRecovery` answers `Done` for a real name, an unknown name and an over-long one alike, and mails nothing for an account with no address; with no address, `RecoverEscrow` with an empty code still gives the container, as before. |
| **`red_team_an_address_is_verified_by_its_code_only`** | After `BindEmail` the status is unverified; a wrong code, and the right code given by a device of another account, are `Refused`; the code from the owner's device verifies it; a stranger with no claim can neither bind nor read the status. |
| **`red_team_an_address_only_typed_takes_the_place_of_no_verified_one`** | A machine of the account types another address: the verified one stays, and is what a recovery asks a code of, until the new one's code is given back; the address replaced is then told. Sabotaged (`scripts/sabotage/email-39.json`): red. |
| **`red_team_a_verified_address_names_one_account`** | A second account binding the same address, in other letter case, once the first has verified it, is `Refused`. |
| **`red_team_unbinding_and_deleting_let_the_address_go`** | Unbinding frees the address (`owner_of_email` is `None`) and puts the passphrase-alone recovery back; `forget_account` frees a verified address too. |
| **`red_team_an_address_only_typed_takes_nothing_from_the_account_that_verified_it`** | Three accounts typed an address before its owner verified it; one then tries its code, unbinds, rebinds or is deleted: the index still names the owner. Sabotaged (no look at whose row it is): red. |
| **`red_team_a_reminder_goes_only_to_a_verified_address_and_says_nothing_back`** | `RemindUsername` answers `Done` whatever the address; it mails nothing before the address is verified or for an unknown address, and after verification mails the account's name. |
| `a_coordinator_that_sends_no_mail_binds_no_address` | A service with no outbox refuses `BindEmail` with `NO_MAIL`, and the status stays `None`. |
| **`red_team_a_code_held_back_does_not_replace_the_one_already_mailed`** | A second `BindEmail` within the minute is `Refused` and mails nothing, and the code already in the inbox still verifies the address. |

# `itsanas-ledger` — what several coordinators agree on (78)

Blocks, seats, and the rounds by which they are agreed. No network and no disk: the agreement
test is a simulated one, with messages lost, late and lying.

## `block` and `seats` — a block, its seal, and how many must sign (5)

| Test | What it proves |
| --- | --- |
| **`red_team_a_seal_is_the_votes_of_enough_seats_and_no_other`** | A seal holds with the votes of a quorum of the seats, each for that block; too few, a stranger's, one counted twice or one for another block, and it does not. Sabotaged (`scripts/sabotage/ledger.json`: votes counted without looking at who made them): red. |
| **`red_team_a_fact_is_shown_in_a_block_only_where_it_is`** | The path from a fact to the header proves it at its place and at no other, nor past the end. Sabotaged (`scripts/sabotage/ledger.json`: the place not checked): red. |
| `a_block_holds_each_fact_once_and_its_header_is_its_own` | A block with no fact, too many, one twice, or one changed under its header is refused. |
| **`red_team_two_decisions_always_share_a_seat_that_does_not_lie`** | For every number of seats: with one operator any two quorums share a seat; with several, they share one even when a third of the seats, less one, lie. Sabotaged (`scripts/sabotage/ledger.json`: a majority for several operators): red. |
| `a_coordinator_has_one_seat_and_a_network_few` | A device sits once, and the number of seats is bounded. |

## `tests/agreement.rs` — the rounds, under loss, restarts and a seat that lies (10)

| Test | What it proves |
| --- | --- |
| `one_seat_alone_decides_at_once_and_three_in_one_round` | One seat decides by itself; three decide the same block in the first round. |
| `nothing_is_said_while_there_is_nothing_to_agree_on` | With no fact waiting nothing is sent; one seat hearing of a fact is enough for all to decide it. |
| `a_seat_that_is_down_costs_a_round_and_not_the_agreement` | Whichever of three seats is down, the two others decide within ten seconds. Sabotaged (`scripts/sabotage/ledger.json`: a silent proposer holds its round): red. |
| **`red_team_loss_delay_and_restarts_never_make_two_decisions`** | A third of the messages lost, the others late by up to three seconds, seats that stop and come back with only what they wrote: no two ever decide differently at one height. |
| **`red_team_a_seat_that_took_a_block_takes_no_other_even_restarted`** | A seat that committed to a block says no to another in the next round, also when it was restarted in between: the first may be final elsewhere. Sabotaged (`scripts/sabotage/ledger.json`: back without the vow; another block prepared while locked): red. |
| **`red_team_a_seat_that_says_two_things_never_makes_two_decisions`** | One of four seats of several operators proposes a block to some and another to the rest, and votes for both: the three others agree on one. Sabotaged (`scripts/sabotage/ledger.json`: a majority for several operators): red. |
| **`red_team_words_nobody_seated_said_change_nothing`** | Votes of a stranger, signed by another than their seat, of another height or of another chain are dropped; a genuine one is kept. Sabotaged (`scripts/sabotage/ledger.json`: a vote nobody checked): red. |
| `a_block_the_others_refuse_is_passed_over` | A proposal the others will not take is not decided, and the next proposer's is. |
| **`red_team_a_block_grown_old_while_the_line_was_cut_is_still_agreed_on`** | One seat of three locked on a block, the second down, the third never having seen it: proposed again once it is too old for a clock, it is agreed on all the same. Sabotaged (`scripts/sabotage/ledger.json`: a block grown old judged again): red. |
| **`red_team_far_from_the_first_round_a_vow_holds_and_stays_small`** | Up to round 100, a seat hears one far ahead of it, says after a restart all it had said, and keeps the last eight rounds alone. Sabotaged (`scripts/sabotage/ledger.json`: a vow read before its round; every round kept; a first word from far ahead not heard): red. |

## `tests/book/` — the book the blocks carry (63)

Work not released; its tests are listed here when it is.

# `itsanas-coord` — several coordinators, one directory (59)

## `directory/chain` — the directory as the blocks say it (`directory/chain/tests.rs`) (12)

| Test | What it proves |
| --- | --- |
| `a_block_interrupted_is_finished_where_it_stopped` | A block written, and two of its four facts applied when the machine stopped: opened again, the others are applied once, and the name taken twice stays with the first. |
| **`red_team_a_block_without_enough_seals_is_not_taken`** | With three seats, a block one of them sealed changes nothing; with two, it is applied. Sabotaged (`scripts/sabotage/many-coordinators.json`: a block without enough seals): red. |
| `a_members_facts_leave_the_chain_and_it_still_checks` | Once an account is deleted and `FACTS_KEPT_FOR` has passed, its name is no longer in the blocks kept, and their headers and seals still hold. |
| **`red_team_between_operators_one_alone_orders_nothing`** | With four operators an account is suspended when three asked for it, not one or two. Sabotaged (`scripts/sabotage/many-coordinators.json`: one operator alone decides): red. |
| **`red_team_a_coordinator_that_only_follows_can_be_sent_away`** | One let in and not voting yet is told nothing more once dismissed; nothing took it out before. Sabotaged (left awaited): red. |
| `an_order_is_not_obeyed_twice` | An order already obeyed, sent again after another one lifted it, does nothing. Sabotaged (`scripts/sabotage/many-coordinators.json`: the same one obeyed twice): red. |
| `the_latest_word_of_two_coordinators_stays_at_both` | Of two addresses said to two coordinators the later stays at both, a sealed blob and its withdrawal follow, and nothing is told twice. |
| **`red_team_another_operator_makes_nothing_up_about_a_member`** | From another operator only what the member signed is taken: not a room it declared, not a sealed blob. Sabotaged (`scripts/sabotage/many-coordinators.json`: another operator says what no member signed): red. |
| `a_directory_with_members_of_its_own_joins_nobody` | A coordinator that already has accounts refuses the copy of another's, and keeps its own. |
| **`red_team_a_state_that_is_no_newer_replaces_nothing`** | A copy of the chain's state as high as this coordinator's, or older, is refused and changes nothing: it would vote again where it voted. Sabotaged (`scripts/sabotage/many-coordinators.json`: any state of the chain taken): red. |
| **`red_team_a_state_taken_leaves_nothing_of_a_deleted_account`** | An account deleted while a coordinator was away leaves there no sealed blob, no bound address and no place of its machines. Sabotaged (`scripts/sabotage/many-coordinators.json`: what the feeds brought of it kept): red. |
| **`red_team_a_name_is_free_at_every_coordinator_or_at_none`** | The name of a deleted account is free again by the time of the last block, never by one coordinator's clock. Sabotaged (`scripts/sabotage/many-coordinators.json`: a name freed by the clock): red. |

## `directory/feed` — what another operator hands over beside the chain (2)

| Test | What it proves |
| --- | --- |
| **`red_team_another_operator_neither_hides_nor_moves_a_machine`** | That a machine is nowhere, or an address it signed before its latest, is not taken from another operator; a later one it signed is. Sabotaged (`scripts/sabotage/many-coordinators.json`: a machine hidden by who signed nothing; an old address brought back): red. |
| **`red_team_a_row_from_the_future_does_not_stay_for_ever`** | A row stamped with the end of time is written over by what comes minutes later. Sabotaged (`scripts/sabotage/many-coordinators.json`: the stamp kept as it came): red. |

## `lands` and `directory/places` — the country an address is in (2)

| Test | What it proves |
| --- | --- |
| **`red_team_an_address_of_an_invented_country_is_in_none`** | A range registered in a country that does not exist, or that a line of nonsense gives, is in none; the ranges beside it are where they are. Sabotaged (`scripts/sabotage/countries.json`): red. |
| **`red_team_an_address_that_jumps_from_country_to_country_is_in_none`** | An address counts once it stayed a day in one country, the first one seen included; one that moves each hour, or that the tables do not know, is in none. Sabotaged (`scripts/sabotage/countries.json`): red. |

## `many/link` — one coordinator before what the others hand it (6)

| Test | What it proves |
| --- | --- |
| **`red_team_another_coordinator_never_takes_all_the_room_for_facts`** | Garbage and forged facts are not kept; thousands of genuine ones fill half the room, and a member's own still finds a place. Sabotaged (`scripts/sabotage/many-coordinators.json`: what was not looked at kept; the whole room given): red. |
| **`red_team_an_account_does_not_fill_the_ledger_with_machines`** | The 61st enrolment of one account within an hour is refused. Sabotaged (`scripts/sabotage/many-coordinators.json`: enrolments not counted): red. |
| **`red_team_between_operators_nobodys_state_is_taken_unasked`** | Under several operators a coordinator told that it is too far behind takes nobody's state: a person chooses whose. Sabotaged (`scripts/sabotage/many-coordinators.json`: a state taken unasked): red. |
| `two_that_join_at_once_each_read_a_whole_state` | Each reader has the copy it began, whatever another began since. Sabotaged (`scripts/sabotage/many-coordinators.json`: one copy for all who read): red. |
| `a_block_that_could_not_be_written_is_written_the_next_time` | After a decided block that failed to be written, the next tick decides and writes it. Sabotaged (`scripts/sabotage/many-coordinators.json`: an engine that decided kept): red. |
| `an_order_whose_number_was_taken_takes_the_next` | Two orders filed with one number are both obeyed. Sabotaged (`scripts/sabotage/many-coordinators.json`: an order out of its turn left): red. |

## `tests/coordinator/many.rs` — three coordinators over sockets (13)

| Test | What it proves |
| --- | --- |
| `what_one_coordinator_is_told_every_one_answers` | An account registered at one, a machine enrolled at another and an address said to a third are answered by all; members and sealed blobs from before the others came are there too. |
| `one_coordinator_down_stops_nobody_and_it_catches_up` | With one stopped, members register at the two others; started again, it knows them and refuses their names. |
| **`red_team_a_machine_says_one_country_and_its_address_is_seen_beside_it`** | What a machine signs and where its address is seen are answered side by side, neither written over the other. |
| **`red_team_a_coordinator_alone_admits_nobody_and_still_answers`** | One of three left alone registers nobody, says why, and goes on answering for the members it knows. Sabotaged (`scripts/sabotage/many-coordinators.json`: one decides among three): red. |
| **`red_team_one_name_asked_of_two_coordinators_at_once_has_one_owner`** | Three people ask three coordinators for one name at the same moment, four times over: one has it, and all three name the same owner. |
| **`red_team_two_machines_of_one_home_are_known_for_it`** | Of several addresses a machine says, one shared with another machine tells they are in one home; those of an overlay or a carrier tell nothing. Sabotaged (`scripts/sabotage/many-coordinators.json`): red. |
| `an_account_deleted_at_one_is_deleted_at_all` | Registered at one and deleted at another, the account is gone from all three, and each says it was deleted. |
| **`red_team_a_stranger_is_no_coordinator`** | A device with no seat is refused the state and cannot join; who the coordinators are is told to anybody. Sabotaged (`scripts/sabotage/many-coordinators.json`: a stranger answered as a coordinator): red. |

# `itsanas-coord` — claims, directory, accounting (79)

Catalogued by property rather than test by test: the crate is a library with no
server yet, and what matters is which rule each group of tests pins down.

**Claims and revocation.** Device claims cannot be forged, retimed or stripped of
their revocation; a claim dated far in the future is refused, because
supersession is by timestamp and such a claim could never be replaced; replaying
an old enrolment cannot un-revoke a stolen laptop; presence is signed by the
device and a claim by the owner, so a laptop changing networks never needs the
key that can revoke everything; a username cannot be taken over by another key
and re-registering cannot reset the joining date; a device cannot be claimed
without an account or by two accounts; **a node cannot inflate its own
availability by saying so** — a single heartbeat buys only the floor; a
coordinator that was itself offline for a year does not annihilate everyone's
standing; escrow is off until asked for; the accounting floors entitlement
against the member, clamps availability at both ends, and permits reclaiming
only in the harshest state.

Three of them are catalogued one by one, because they correct what the
paragraph above used to promise — that a stolen laptop cannot un-revoke itself.
It could, and "replaying an old enrolment" was the only case tested.

| Test | What it proves |
| --- | --- |
| **`red_team_an_unreadable_address_row_goes_with_its_account`** | An address row that no longer decodes is removed with its account, and another account's stays. |
| **`red_team_a_machine_holding_the_master_key_cannot_bring_a_withdrawn_device_back`** | A claim dated after a withdrawal, signed with the master secret every keystore holds, is refused out loud and the device stays out of the live set. |
| **`red_team_a_withdrawal_signed_on_a_slow_clock_still_withdraws`** | A withdrawal wins over a live claim whatever the two signing clocks say. |
| **`a_later_enrolment_does_not_supersede_a_withdrawal`** | The same rule at `supersedes`, so the directory's refusal is not the only thing keeping a withdrawn device out. |

One more, alone because it is the check a *reader* makes rather than the coordinator:

| Test | What it proves |
| --- | --- |
| `a_relayed_presence_is_checked_for_its_signer_and_not_its_date` | `SignedPresence::verify_origin`, for a presence read second-hand: an address changed after signing fails, and a genuine presence passes for a reader whose clock says 1970, where `verify` -- the coordinator's check on arrival, against its own clock -- refuses it as from the future. |
| `a_claimed_presence_of_this_account_is_kept_whatever_the_readers_clock` | `ClaimedPresence::verify_for`, the check made on each row of `ClaimedPeers` (§8 0o phase 2b.3): a genuine presence with its owner's live claim passes for a reader whose clock says 1970, where the dated `SignedClaim::verify` refuses the same claim. |
| **`red_team_a_relay_cannot_pass_off_another_accounts_machine_as_yours`** | A signed presence says where a machine is, not whose. Another account's machine with both signatures genuine is refused because its claim names another owner. Kept, it fills the address book with machines this one cannot sync with and gossip would hand it on. Sabotaged by skipping the owner comparison. |
| **`red_team_a_claim_cannot_vouch_for_a_different_device`** | This account's genuine claim on one machine, paired with a stranger's genuine presence, is refused: the claim must name the presence's device. Sabotaged by skipping that comparison. |
| **`red_team_a_withdrawn_device_is_not_relayed_as_live`** | A withdrawn laptop keeps its keys and can still sign presences; its owner's withdrawal must keep it out. Sabotaged by ignoring `revoked`. |
| **`red_team_a_claim_with_a_forged_owner_signature_is_refused`** | Another account's claim with its owner field rewritten to this account fails the owner's signature. Sabotaged by not checking the claim's signature. |

**The two halves of the space bargain agree.** `itsanas space` and both
provisioners refuse a `--keep` larger than the pledge earns, and the refusal
quotes what would be needed instead — so `Split::room_earned` decides and
`Split::pledge_needed_for` writes the sentence. Since 2026-09-14 the rule is a
`Split` rather than a single `CONTRIBUTION_RATIO`, which means both ends of that
sentence round and the default is a number somebody can change; these are
catalogued by name because they hold a rule two other programs depend on:

| Test | What it pins down |
| --- | --- |
| **`the_limit_and_the_price_quoted_for_exceeding_it_never_contradict`** | The worst kind of instruction: somebody is told "keeping 31 GiB needs 93 GiB pledged", pledges exactly 93, and meets the same sentence again. Two functions write that message between them and integer division truncates, so the property has to hold at every remainder. It was nearly free while the ratio was 3, because the quote was a multiplication by it and could not round the wrong way; at 30/70 the quote divides too, and quoting the floor rather than the ceiling breaks it at almost every input. Checked in both directions and across seven splits, because a rule that holds only at the shipped number is not a rule. |
| **`the_quote_saturates_rather_than_wrapping_on_an_absurd_request`** | Where that stops being true. Past what the split can price, the quote saturates and understates what would be needed. The refusal is still correct there and the free-space check refuses such a number anyway, so this is a boundary written down rather than a bug left open — but arithmetic that wrapped instead would turn an absurd request into a small one and let it through. Both ends are checked now: a split may earn *more* than it is given, so the earning side can leave a `u64` as well. |
| **`the_default_split_is_thirty_seventy`** | The one number the rest of the file applies, pinned — and it has already moved once, from the 25/75 that `CONTRIBUTION_RATIO = 3` encoded. Stated twice, as the constant and as the bytes it produces, so that a change to the arithmetic and not to the constant fails here too. What it catches is a tidy-up back to 25/75, which takes a sixth of everybody's entitlement away without touching a line of arithmetic. |
| **`red_team_a_split_with_a_zero_part_is_refused_rather_than_dividing_by_zero`** | `network = 0` divides by zero inside `pledge_needed_for`. That is a panic in whatever holds the store's exclusive lock, which on the Pi is the daemon, and the daemon restarts into the same configuration file. `own = 0` is quieter and worse: every pledge earns nothing, every `itsanas keep` is refused, and the machine reads as broken rather than as misconfigured. Both doors are checked — `Split::new` and the written `own/network` form — because a validated type with an unvalidated parser is not validated. |
| **`a_split_survives_the_form_it_is_written_in`** | `Display` writes the configuration file and `parse` reads it back. If the two disagree, a node saves its own settings and then refuses to start on them, and the setting it breaks on is the one the whole bargain rests on. Includes the spaces a person editing the file by hand leaves behind. |
| **`red_team_entitlement_follows_the_coordinator_s_split_not_a_device_s`** | Two splits exist and they are not the same thing: the one in a node's configuration file decides what that machine refuses to its own owner, and the one `assess` is given decides what the network grants. What this catches is a `split` field added to `DeviceContribution` — the struct a device fills in about itself — and read by `assess`. If a member's number ever reaches that arithmetic, widening an entitlement costs one line of a text file and the bargain is decoration. |
| **`red_team_a_second_username_cannot_renew_the_joining_allowance`** | `register_admitted` answered two questions from two tables: "has this key been here before?" from BY_ID, and "does this account exist?" from ACCOUNTS keyed by *name*. They agree until one key asks for a second name — then the key counts as returning, so no invitation is demanded, and the name is unknown, so the branch that preserves the account's registration date is skipped and a fresh account is minted with today's date. One signed message every thirty days turned a bounded 10 GiB joining allowance into a permanent free tier. **The two sibling tests covered (same key, same name) and (different key, same name); nobody wrote (same key, different name)**, and this page recorded the property as established. Same shape as the freshness guard that lived in one branch of three. |
| **`red_team_one_admitted_key_cannot_mint_accounts_on_an_invite_only_coordinator`** | The same defect on its other axis. The invitation gate is skipped for a key that already has an account — right for somebody re-registering the name they hold, wrong for anything else. An admitted member could open unlimited accounts with no invitation, and usernames here are bound to a key for ever with no release path, so one member could squat every short name on the coordinator. |

**Escrow attempt counts survive a restart.** `escrow_tries` in the directory
file holds the per-name counts the escrow budget spends.

| Test | What it pins down |
| --- | --- |
| **`red_team_a_coordinator_restart_does_not_hand_out_a_fresh_escrow_budget`** | The counters were in memory, so anybody who could provoke or wait for a restart ground a passphrase with a fresh budget each time. Three attempts are spent, the directory is reopened, and the fourth is refused; a window later the name is allowed again, so a person who mistyped is not locked out for good. Sabotaged (never insert into `escrow_tries`): red. |
| **`red_team_invented_names_cannot_evict_a_live_escrow_count`** | The table is bounded, and the bound must not be a lever: a flood of invented names must not clear the count of the name being ground, and a table full of expired counts must not refuse everyone for good. Full table refuses new names, expired counts are pruned. Sabotaged (prune everything): red. |
| **`red_team_a_suspended_member_admits_nobody`** | A suspended member cannot lodge a new invitation, a code it lodged before the suspension admits nobody, a deleted account's code admits nobody, and the code works again once the suspension is lifted. |
| **`red_team_a_deleted_accounts_device_cannot_be_claimed_by_another`** | After an account deletes itself, another member's claim of its device id is refused while that member's own new device still enrols. |

---

# `itsanas-cli` — setup run twice (1, `#[ignore]`d)

`tests/setup.rs`. Runs the real binary twice with `--answers` (service off) in
a temporary home. Ignored because each run pays a full Argon2id derivation;
the `slow-tests` CI job runs it in release.

| Test | What it proves |
| --- | --- |
| `setup_run_twice_from_answers_changes_nothing` | (ignored, release) The binary run twice with --answers (service = false) in a temp home: the second run shows no new words and leaves the device id, keystore and config byte for byte; Sabotaged (Account check skipped): red. |

---

# `itsanas-release` — signed release manifests (21)

`crates/itsanas-release` (`tests/release.rs`): the manifest (`itsanas-release 1`,
one `file` line per target with size, BLAKE3 and SHA-256), its Ed25519
signature, the sealed signing key and the `itsanas-release` binary used by
`scripts/sign-release.*` and `.github/workflows/release.yml`. The node's
self-update (`crates/itsanas-cli/src/update.rs`, catalogued under
`update::tests`) calls `verify_release` and `verify_signed`; `RELEASE_KEY`
holds Nicolas's public key since 2026-10-07.

| Test | What it proves |
| --- | --- |
| **`red_team_a_phone_installs_only_a_newer_signed_apk`** | The phone's update check (`android_update`): a newer signed release with an APK is offered with the entry its download is checked against; the same version, an older one or a release without an APK is nothing to do; a release signed by another key is an error, never "up to date". Sabotaged (a bad signature read as no update; the version comparison dropped): red. |
| **`red_team_the_apk_entry_does_not_break_an_older_node_reading_the_manifest`** | A manifest carrying the APK (`android-apk`, `ITSaNAS-<version>-Android.apk`) still verifies for a desktop node, which finds both its binary and the APK. Sabotaged (the target renamed `android.apk`): red. |
| **`red_team_every_older_release_still_reads_the_manifests_written_today`** | A manifest with every kind of line, written out as the first keyed release wrote it, still parses and is written back byte for byte, and a manifest written today holds no other kind of line: the parser is strict, so a new line kind is an update every older release refuses for ever (§8 18). A new platform is another `file` line. Sabotaged (a `signed-at` line added): red. |
| **`red_team_a_newer_version_always_has_a_larger_android_code`** | `Version::android_code` rises with every version (Android installs an update only over a smaller `versionCode`, which was 1 for every build), and a version that does not fit has none. Sabotaged (`MAJOR * 1000 + MINOR`): red. |
| `a_release_signed_by_the_trusted_key_is_accepted_end_to_end` | The honest path holds: manifest from a dir, sealed key signs it, verify_release + check_file accept the real binary (a refusal here would block every tester's update). |
| **`red_team_a_manifest_signed_by_another_key_is_refused`** | A release signed by anyone but the trusted key is refused (else anyone could push binaries to every node); Sabotaged (signature check accepts any key): red. |
| **`red_team_one_changed_byte_in_a_signed_manifest_is_refused`** | One byte altered in a signed manifest (e.g. a hash swapped for a trojan's) is refused; Sabotaged (signature check accepts any key): red. |
| **`red_team_an_older_or_equal_version_is_refused_as_a_downgrade`** | A genuinely signed but older or equal release is refused, so an attacker cannot replay an old vulnerable binary; Sabotaged (<= turned into <; version fields reordered): red. |
| **`red_team_a_file_whose_size_or_hashes_do_not_match_is_refused`** | A downloaded binary whose size, BLAKE3 or SHA-256 differs from the signed manifest is refused, not installed; Sabotaged (BLAKE3 check off; SHA-256 check off): red. |
| **`red_team_a_truncated_download_is_refused`** | A download cut short is refused before install, so a flaky network never leaves a half binary in place; Sabotaged (size check accepts smaller files): red. |
| **`red_team_an_unattended_release_opens_the_key_but_never_makes_one`** | The release tool run with no terminal (no console on Windows, its own session on Linux): with the right passphrase in `ITSANAS_RELEASE_PASSPHRASE`, `check-key` opens the key file (and stops only because the test key is not the pinned one); a wrong one opens nothing; `keygen` with the variable set makes no key. Sabotaged (`keygen` reading the variable; `sign` ignoring it): red. |
| **`red_team_the_key_file_with_a_wrong_passphrase_is_refused`** | A stolen key file without the passphrase (or a tampered one) signs nothing and fails in one plain line; Sabotaged (unlock failure falls back to a zero key): red. |
| **`red_team_with_no_release_key_pinned_every_manifest_is_refused`** | A build with no release key pinned refuses every manifest with "no release key pinned yet" instead of a misleading forgery error; Sabotaged (None yields an empty trust): red. |
| `the_release_key_is_pinned_until_nicolas_changes_it_on_purpose` | RELEASE_KEY's value is pinned against the hex keygen printed, and is a valid Ed25519 key, so changing the key every node trusts is a visible decision in a diff and a typo cannot make every node refuse every release; Sabotaged (one byte changed): red. |
| `a_next_key_named_by_a_signed_manifest_is_trusted_by_learn` | `Trust::learn` adds a key named by a manifest the old key signed, for that `Trust` value. Rotation itself is not built: nothing calls `learn` outside tests, nothing persists a learned key, and the old key is never dropped; Sabotaged (next key not stored): red. |
| **`red_team_a_draft_with_one_binary_byte_flipped_is_not_signable`** | `itsanas-release check` (run by `sign-release.sh`/`.ps1` before the key is touched) refuses a draft whose binary differs from its manifest by one byte, or is missing, so a draft edited by anyone with repository write access is never signed; Sabotaged (file check skipped): red. |
| **`red_team_a_draft_whose_manifest_version_is_not_the_tag_is_not_signable`** | A draft of tag v0.3.0 carrying a manifest for 0.2.0 is refused before signing, so a replayed or hand-made manifest is not signed; Sabotaged (version comparison off): red. |
| `a_manifest_names_only_files_derived_from_their_target` | A manifest line whose file name is not `ITSaNAS-<version>-<platform>` is refused, so a signed manifest cannot point an installer at another file; Sabotaged (name check off): red. |
| `a_release_file_says_the_program_the_platform_and_the_version` | Every file of a release is named `ITSaNAS-<version>-<platform>` (Linux-x64, Linux-ARM64, Windows-x64.exe, macOS-AppleSilicon, macOS-Intel, Android.apk), the build's `itsanas-<target>` renamed and not copied, and a manifest naming the old name or another version's is damage; a release up to 0.1.26, named the old way, still reads. Sabotaged (copy instead of rename; version dropped from the name; the old names refused): red. |
| `versions_compare_as_numbers_not_as_text` | 0.10.0 is newer than 0.9.0 and non-digit parts are refused, so the downgrade rule cannot be fooled by text ordering; Sabotaged (field order swapped; digits-only check off): red. |
| **`red_team_a_draft_rewritten_with_its_manifest_is_not_what_was_built`** | A draft whose binary and manifest were rewritten together, or whose installer alone was, or that lacks one, is not what the workflow's run kept: it is not signed. Sabotaged (`scripts/sabotage/audit-2b.json`): red. |

---

# Planned tests

Listed here so the gap between what is claimed and what is verified stays
visible. These land with the milestones in [ROADMAP.md](ROADMAP.md).

## M2 — remaining

Deferred to the milestone that makes them meaningful — they need a second node,
which does not exist until M4:

- **Storage accounting**: pledged bytes, bytes on disk and bytes in the index
  agree within the documented overhead, so a node cannot silently under-provide.
- **Data-presence audit**: after replication, Bob's store holds the expected
  chunk count for Alice, each byte-identical to what Alice would re-derive, and
  Bob can decrypt none of them.

## M3 — remaining

The convergence suite above covers the simulation, the offline-device scenario,
concurrent edits and the delete/edit race. Still outstanding:

- **Rename detection** does not re-upload chunk data. Deduplication already makes
  a rename cheap in bytes — the chunks are identical, so nothing is re-stored —
  but the operation log currently records it as a delete plus a create rather
  than as a rename, which costs a log entry. ✅ The user's intent is no longer
  lost in what they read: since 2026-10-01 a folder pass recognises a move of
  the same bytes, here or on another device, and reports it as one rename
  (`tests/reports.rs`). ⬜ The log itself still carries two operations.
- **File watching**, once M7 gives it a daemon to live in: dropped `notify`
  events under load are covered by the periodic rescan, and that rescan needs a
  test that removes events deliberately.

Deliberately *not* planned: a clock-skew test. Ordering never consults a clock —
the version vectors carry no timestamps and `recorded_unix` is advisory and read
by nothing that decides anything. A test asserting that a wrong clock changes
nothing would be asserting the absence of code that does not exist, which is the
kind of test this project treats as worse than none.

## M4 — remaining

The decoder is already exercised against every truncation and every single-bit
corruption of a valid frame, and against arbitrary garbage. Still outstanding:

- **A real fuzzing campaign** (`cargo-fuzz`). The hand-written adversarial suite
  covers the inputs someone thought of, which is exactly the set a fuzzer is
  needed to go beyond.
- **Refetch elsewhere**: a peer returning a chunk that fails to open is detected
  today (the AEAD tag catches it), but nothing yet retries the fetch against a
  different host — there is no placement layer to supply one.
- **Reputation**: a peer that fails a storage challenge should be marked
  unreliable. The challenge works; nothing records the result yet.
- **QUIC**: the transport is TLS 1.3 over TCP and fully tested; QUIC is now only
  wanted for NAT hole punching. Everything above the transport is
  transport-agnostic, so these tests should port unchanged — which is the point
  of the split, and worth checking rather than assuming.

## M5 — remaining

Minimal disruption, weighted distribution and owner affinity are all measured
above. What is not yet tested, because it is not yet built:

- **A chunk dropping below the floor is repaired without intervention.** The
  plan is computed and tested; nothing executes it. The end-to-end test needs
  the daemon.
- **A peer that fails a storage challenge is recorded as unreliable**, and
  repair stops counting it towards the floor.

## M6 — coordinator

- New-device login via username and passphrase recovers the full account.
- **Coordinator-compromise test**: dump the coordinator's entire stored state
  and assert it contains no plaintext, no canary, and no usable key material.
- A malicious coordinator serving a wrong node set cannot cause data loss.

## M7 — daemon

- The low-node-count alert actually fires when peers drop below the replication
  floor, and clears when they return.
- The sync-stalled alert fires when no round completes within the threshold.
- End-to-end: a file dropped in the folder appears on a second device with no
  user action.
