# Handover

Everything needed to pick this project up cold. Read this, then
[ROADMAP.md](ROADMAP.md) for status and [ECONOMICS.md](ECONOMICS.md) for the
contract.

---

## 0. Resume here after `/clear`

<!-- ITSANAS-STATE
NEXT: 8.32
TITLE: The gate before opening: aged accounts on the fleet, the ageing test, the second audit (§8 32)
WRITTEN-AT: 2026-12-30
BASE: 3b7140d0
-->

Read this section, then §8. Nothing else is needed to continue. The block
above names the next step and `scripts/check-handover.py` keeps it honest;
whether CI is green and whether a PR is open are facts for `git` and `gh`,
never for this file.

**State now (2026-12-30).** Older: [HANDOVER-ARCHIVE.md](HANDOVER-ARCHIVE.md). `news.txt`'s `[version]` must be the one released.

- **0.1.37 is published (2026-12-30, #542)**; the fleet takes it by itself.
- **In flight, 0.1.38 (#544):** what is always here (`itsanas_store::always`, ranked first by
  `itsanas_policy::keeping`), what takes the space (`sizes.rs`, `kinds.rs`), the files that came last on a
  phone (`phone/recent.rs`), files moved together and folders renamed or deleted from a phone
  (`catalogue/moving.rs`, `Moving.kt`), a folder sorted and a file's details on a phone (`Listing.kt`,
  `Listing.swift`); the account in Android's file picker (`Documents.kt`, `Saving.kt`, `phone/reading.rs`, plan
  `outside.json`), folders made before they hold a file (`itsanas_store::made`), several files added, saved out and a
  delete undone (`FileGestures.kt`), and one way to ask for a fingerprint (`Biometric.ask`). Merged as #543, not published; added to it since (plan `copies-38.json`): a copy the other machine got by itself recorded at the next round (`sweep.rs::restamp_new`), files and folders copied on a phone (`copy_into`), the rest of a folder's menu, a photo taken (`Camera.kt`), shown (`FilesViewer.kt`), the icon's shortcuts, invitations opened by a click (`service/links.rs`). `sabotage.yml` runs the plans a pull request changes, and all of them weekly. Plan `scripts/sabotage/always.json`.
  Private folders ([PRIVATE-FOLDERS.md](PRIVATE-FOLDERS.md), plans `private-*.json`): `itsanas_crypto::folder` seals,
  `itsanas_store::private` keeps, `private.rs` and `setup/web/private.rs` open, the daemon never holds a folder's key.
- **Last passes:** the second full audit (three readings of the whole code, 24 defects, 0.1.34) and two red teams on the
  0.1.34 diff, 2026-12-24; two on the several-coordinators and countries diff, 2026-12-25 (twelve defects, then eleven, all fixed), one on what probes prove (seven, six fixed, one accepted),
  one on reserved room (eleven) and one on the gallery and the import (nine), 2026-12-26, all fixed; the third audit, of what came since 0.1.34 (ledger, coordinators, what hosts sign, import), 2026-12-26, all fixed; one on the photo library of an iPhone (nine, all fixed), 2026-12-26; one on copies with two members (ten), four readers on the rules of a host's word before they were written and three on their code (fifteen), 2026-12-26, all fixed; a full audit in two halves, four readers each (25 defects: 23 closed, one said in ARCHITECTURE §5, one in §9; `audit-2.json`, `audit-2b.json`) and a red team on its fixes (five, all fixed), 2026-12-26; a third one of what was read least, four readers (33, all fixed), 2026-12-27; Rodin on the roadmap, 2026-12-22 (#526). Two red teams on the 0.1.36 diff, 2026-12-28 (fifteen defects: thirteen fixed, two in §9), one on the 0.1.37 diff (four, all fixed). Three on the 0.1.38 diff, 2026-12-30 (thirteen, then eleven, then six in the fixes, all fixed), one on what was added to it (six, all fixed), and one on the private folders (eleven, all fixed). Rodin on the state of things, 2026-12-30. Next: Rodin after ten merged pull requests.
- **Waits for people:** Nicolas's hand test with a partner's Mac (8.0c). `scripts/kit-day.sh`,
  started on every machine of the day at once (`--away` on the one away from home), runs B, O and
  F between all of them through the account itself and ends in `PASS kit-day`; the partner's page
  (TEST-PARTENAIRE.md) leads with it. The whole run, every command in order with its expected
  result, is in the owner's private notes (`RECETTE-0.1.20.md`).
- **Next:** what §8 still holds needs a person or hardware: the Mac day (8.0c), the phone on adb
  (`android-e2e.sh` on it waits for it to be plugged in), Windows Hello's own prompt (§8 10d),
  Android's scheduler over hours (§8 10c), two real networks (§8 10a). §8 00 (ii) waits for an
  application account on `measured`. One open question is Nicolas's: people behind one address
  (carrier NAT, common in China) share the name-question budget; a proof of work past it would let
  them through but would let a GPU list names cheaply (ROADMAP "Names a stranger can list").
- **Traps that still bite:**
  - The fleet runner, behind NAT, reaches the VM only through the Pi's relay: the Pi down (its disk
    moved, 2026-12-08) turns B, O and C red. A port forwarded to a node on the VM would end that.
  - **Read the fleet before anything** (`gh run list --workflow fleet.yml --limit 3`, and issue
    "fleet: red"): it was red seven days with an issue nobody read.
  - The fleet agents rebuild on a release tag only: a fix reaches the VM's coordinator and the
    containers with a release, or by a rebuild by hand from `main`.
  - A light round obeys the `MIN_INTERVAL` floor (30 s after the last round), so a file goes out 2
    to 32 s after it is written, never sooner.
  - `FileEditsTest` sorts before `FreeTest`, so it is the scenario that logs in from an empty phone.
  - `acceptance-local.sh` cannot run on Windows (a debug `itsanas init` overflows the main
    thread's 1 MB stack); run it in WSL, where the three LAN-discovery checks fail on WSL's
    network and nothing else does. Git Bash rewrites `/mnt/c/...` given to `wsl`; use
    `MSYS_NO_PATHCONV=1 wsl -e bash -l script`, `-l` for cargo on the PATH.
  - Git Bash heredocs ate `\n` in Python edit scripts twice: write them with the Write tool.
  - `scripts/check-counts.py` sums only the top `#` headings of TESTING.md, not the `##` under
    them; a new red-team file needs its surface in `scripts/redteam_surfaces.py`.
  - #435 changed the presence bytes without raising `COORD_VERSION`; message bytes are pinned now
    (`red_team_a_message_that_changes_its_bytes_changes_the_version`), disk bytes too (§8 17).
  - Merging one of a batch of PRs puts the next in conflict on the counts: keep main's side, run
    `check-counts.py` and `check-wiki.py --write`.
  - Flaky: `the_space_question_is_answered_by_the_one_rule_every_platform_shares` (real free space); `red_team_a_slow_line_that_moves_is_not_given_up`, once in 25 under a whole build: the host ended the session at 8 s, cause not found.
  - Worktrees building at once into the one target dir overwrite each other's crate artefacts
    (same hash, different source): a false "no method" or a stale test binary. `touch` the edited
    crate's `lib.rs` before trusting a result.
  - A worktree made by the agent tooling starts from `main`, not from the current branch:
    `git checkout -B <branch> <base>` first, or the work is cut from the wrong commit.

**Rule (Nicolas, 2026-10-27 and again 2026-10-30, "can't you change this
permanently?"): every step that touches a machine, the fleet, a release or
a secret is written with its exact commands, one fenced block each, hosts,
ports and paths filled in -- in every reply, every plan and every status
line, also when the session runs them itself.** "Rebuild the VM" without
its block is the bug he keeps having to point out. A session may and should
run them itself (SSH, the fleet, merges, Dependabot): only the release
signature needs him.

**Where the truth is:** `docs/ROADMAP.md` "Known ceilings" and "What an
adversarial sweep found" (open findings, with arithmetic); `docs/ECONOMICS.md`
§1 (the 30/70 bargain: each host enforces it since §8 1c, limits named there); `docs/DESIGN.md` §6.5–6.7
(verification cost against the 100 MB/day budget).

**Waiting on Nicolas, in this order, as commands to paste** (2026-10-29; a
session cannot do any of them, and gives him these commands first, every
time -- he does not want to remember them). The Pi and the VM run their
accounts in **Docker** (`scripts/fleet-docker.sh`): their version is the
image's, rebuilt from `~/itsanas`, and `itsanas update` does not apply there
(`install/docker/README.md`). That is why V says 0.1.12; an earlier version
of this list said "release, then `itsanas update`", which was wrong. Access (key,
user, host and the two SSH ports): the owner's private notes, outside this repository (an agent session finds them through its memory).

0a. **The hand test with a partner's Mac, on the latest release** (§8 0c). The whole run, every
   command in order with its expected result and the report to send back, is the latest
   `RECETTE-*.md` of the owner's private notes. A new release first if `main` is ahead of it,
   then the laptop, then the fleet run, which brings the VM (and the Pi) to the release:

       cd D:\GitHub\itsanas; git switch main; git pull; .\scripts\release.cmd

       itsanas update

       gh workflow run fleet.yml --repo SigSegGit/itsanas; gh run watch --repo SigSegGit/itsanas $(gh run list --repo SigSegGit/itsanas --workflow fleet.yml --limit 1 --json databaseId -q '.[0].databaseId')

   The iPhone's steps are `docs/IOS.md`, "The hand test", 0 to 10; its build:

       gh run download --repo SigSegGit/itsanas --name ITSaNAS-unsigned-ipa --dir ios-ipa $(gh run list --repo SigSegGit/itsanas --branch main --workflow CI --status success --limit 1 --json databaseId -q '.[0].databaseId')

3. Publish the wiki (once after the wiki-and-board PR merges, then after any
   change to ROADMAP.md or MVP.md). If it says it cannot clone, open the
   Wiki tab, press "Create the first page", save anything, run it again:

       git switch main; git pull; python scripts/wiki-publish.py

4. Create / refresh the public Projects board (needs the `project` scope once):

       gh auth refresh -s project
       python scripts/project-sync.py

   Then, in the browser, add a Board view grouped by Status and a Roadmap
   view: `gh` cannot create views.

---

## 1. Where things are

```
D:\GitHub\itsanas
remote: https://github.com/SigSegGit/itsanas   (public, AGPL-3.0-or-later)
branch: main
CI:     .github/workflows/ci.yml — Linux, Windows, macOS, ARM, Android core,
        cargo deny, installers run on each OS
```

The fleet: this Windows laptop (a scheduled task named `ITSaNAS` runs the
daemon; its passphrase file is under `%LOCALAPPDATA%\itsanas`), a Raspberry Pi
4B, and an aarch64 VM on a Freebox Delta. **The coordinator belongs on the VM**
(Nicolas, 2026-09-17; `docs/MVP.md` §2 row 4). The Pi and the VM run their
accounts in Docker (`scripts/fleet-docker.sh`).

**Reaching the fleet from an agent session:** by SSH to the house's public name,
one forwarded port for the Pi and one for the VM; the key, the user and the ports
are in the owner's private notes, outside this repository (an agent session finds them through its memory), never here (the LAN addresses refuse SSH from the laptop; the public
name works from inside, so the router does hairpin NAT for SSH). Since 2026-09-17 both machines carry
`install/sudoers-itsanas` in `/etc/sudoers.d/itsanas`: the coordinator can be
stopped, upgraded, started and read **without a password**, in exactly the
forms that file lists (`install/README.md`, "Operating the coordinator without a
password"). Nothing else runs as root from an agent: re-running
`coordinator.sh`, dropping `--admit-first` and touching
`/var/lib/itsanas-coordinator` are Nicolas's. An agent never types a password,
even one given in chat.
Accounts and addresses are in `install/README.md` and `docs/MVP.md`. **No secret belongs in
this repository**, including test machines' passphrases.

## 2. The invariant that keeps this honest

`docs/ROADMAP.md`, `docs/TESTING.md` and `docs/ECONOMICS.md` are updated **in
the same commit as the code they describe**. If a document disagrees with the
code, the code is right and the document is a bug. Keep doing this.

**Tense discipline, which is the rule that stops the drift.** Present indicative
means *it runs today and a named test proves it*. Anything else carries a
visible marker — ECONOMICS.md has a legend at the top and every section is
tagged ✅ / 🟨 / ⬜. This exists because the failure mode is not lying, it is
elegance: a mechanism reads better in the present tense, so a document written
to decide what to build slides into describing it as built. That happened here —
`itsanas evict`, the anchor placement rule and challenge-based reputation were
all described as working before any of them existed, and one of them then
propagated into three other documents.

The practical test before committing a document: **for every present-tense
sentence, can you name the test or the function?** If not, mark it or cut it.

Documents organised by *state* (ROADMAP) do not drift, because the form has an
obvious place to write "not done". Documents organised by *mechanism*
(ARCHITECTURE, DESIGN, ECONOMICS) drift, because they do not. That is a property
of the plan, not of anybody's attentiveness — which is why the markers are
mandatory rather than encouraged.

`scripts/check-catalogue.sh` fails if TESTING.md names a test that does not
exist, which has happened. It does not check the reverse — some crates are
catalogued by property rather than test by test — so a new test still has to be
written up by hand.

Test counts in TESTING.md are mechanical, and the tool is the gate itself:

```bash
python scripts/check-counts.py
```

It counts `#[test]` and `#[tokio::test]` functions under `crates/` and checks
every figure README, ROADMAP and TESTING state against them; today's figures
are in the header of `docs/TESTING.md`. It counts the source rather than
`cargo test -- --list`
because that command's answer depends on the machine running it: one test is
`#[cfg(unix)]` and the ProjFS ones are `#[cfg(windows)]`, so the same tree lists
a different number on Linux and on Windows, and a count that moves with the
reader is not a count.

## 3. Verify a clean tree in one go

Every gate CI runs, runnable locally:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo nextest run --profile ci --workspace --all-features   # 1 min per test, enforced
# CI runs only the affected crates on a pull request: see what it chose with
#   EVENT=pull_request python scripts/ci_scope.py plan
cargo test --doc --workspace --all-features                 # nextest skips doctests
cargo nextest run --release --workspace --all-features --run-ignored ignored-only
cargo +1.88.0 check --workspace --all-features          # MSRV
cargo deny --all-features check
bash scripts/check-rust.sh                              # fmt, clippy and rustdoc
python scripts/check-test-budget.py                     # the timeout is still enforced
bash scripts/check-catalogue.sh                         # docs/TESTING.md names real tests
```

All of these pass as of the last commit. **MSRV is 1.88** (let-chains), not the
1.85 that edition 2024 alone would need.

## 4. Crate layout and what each is for

```
crypto     identity, key schedule, sealing, blinded addressing, keystore
testkit    Alice/Bob/Carol — published test users, generated corpus, canaries
wire       length-prefixed framing + a generic Connection<S: Read + Write>
discover   signed UDP announcements on the local network; no server involved
policy     when and how much to sync — decided, tested, and used by the daemon
           yet: its consumer is the Android shell. `--metadata-only` reaches
           the mode by hand.
tls        anonymous TLS + device authentication bound to the channel
store      chunking, blob store, index, operation log, vault, version vectors
sync       version-vector merge, conflict resolution, convergence simulation
net        peer protocol, TLS transport, push/pull sessions
placement  rendezvous hashing (integer, no floats), repair planning
ledger     the blocks several coordinators agree on
coord      device certificates, accounting, directory, protocol, server, client
coordinator  the `itsanas-coordinator` binary: address book and escrow locker
folder     a real directory mirrored into the store and back, with a watcher
cli        `itsanas`: the commands, the daemon and the setup page as a library (`src/lib.rs`), with a thin binary (`src/main.rs`)
```

Dependency direction is strict: `crypto → store → sync → net → cli`, with
`wire`/`tls` beside them and `coord` deliberately unable to reach `store` or
`sync`.

## 4b. Four rules against the way this goes wrong

Added 2026-09-21, after Nicolas said the sessions contain too many detours and
false discoveries. He is right, and the four below each come from a specific
failure in one day's work rather than from a principle. Each names its own
counter-example, because a rule without one is advice.

**A claim about code you have not read is a hypothesis, and it does not get
written as a fact.** Before writing that a mechanism exists, is called, or
imposes a constraint: look, and cite what establishes it. *The failure*: a whole
step was held up for three exchanges on the claim that the per-round announce
feeds entitlement, so a decision was needed from Nicolas. Nothing feeds
entitlement -- `tick`, `contributions` and `assess` are called only by their own
tests, and ECONOMICS.md had already said so in writing. One `grep` at the start
would have cost a minute. The same failure, smaller, twice more the same day: a
comment asserting that `socket2` sets `SO_EXCLUSIVEADDRUSE` by default (it does
not, and the listener was hijackable until a test said so), and `tick`'s own
doc comment claiming it is "called on a timer" when no timer has ever called it.

**Measure before you qualify.** A number nobody took is not an argument, in
either direction. *The failure*: the full-table scan in `peers_of` was announced
as "the wall at three thousand machines" before anything was timed. Timed, it
was 2.6 % of one core -- real, worth fixing, not a wall. Dramatising an unmeasured
cost is the same error as dismissing one, and it wastes the same attention.

**What can be done now does not go into the next pass.** *The failure*:
`itsanas doctor` opened the store, the daemon held the store, so the command a
person runs *because nothing is syncing* refused to run on a machine that is
syncing. It was written down as something to fix later. It took under an hour
when Nicolas pushed back. "Noted for the next session" is the right answer only
when the work is genuinely blocked on somebody else or genuinely belongs to
another step -- and saying which of the two it is, out loud, is part of the
answer.

**A restoration is a copy, never an edit.** Undoing a sabotage by replacing text
is a second edit, and a second edit can fail on its own. *The failure*: three
sabotages applied to `directory.rs` by text replacement; breaking the first made
another anchor ambiguous, the restore matched nothing, and the half-restored
file looked like a working one while three unrelated tests failed for a reason
that was not in the code. The afternoon had to be reapplied on a file taken back
from `main`. `scripts/sabotage.py` now does it from a byte-for-byte copy and
restores on any exit, including a crash.

Two of these are now mechanical rather than remembered, which is the only kind
that survives:

| | |
| --- | --- |
| `scripts/sabotage.py` | breaks one defence at a time, runs the tests, restores from a copy, and **reports a defence whose sabotage turned nothing red** as the finding it is |
| `scripts/merge-when-green.sh` | merges only when passing checks equal total checks and there are enough of them to be the real suite. **Since 2026-10-06 one exception, and only one: a skipped check is green when `No warnings anywhere in this run` passed**, because that job runs `ci_scope.py verify`, which fails on any skip the `changes` job did not decide and explain. A skip without that is not green, as before. (The `itsanas` skill's own text, outside this repository, still says "skipped is not green"; this rule supersedes it.) It exists because `gh pr checks \| grep -civ pass && gh pr merge` merged a pull request with two checks still running: `grep -c` exits 0 when it *finds* something, so finding three failures ran the merge. A gate must say "all of them passed", never "I saw no failure" |

---

## 5. Reading the code: a route, not a tour

Nobody reads 22 000 lines. This is the shortest path to the point where the rest
of the code stops surprising you — roughly two hours, in this order. Every file
listed has a module doc comment stating what it is for and what it refuses to
do; read those first and the bodies second.

| # | File | Lines | Why this one |
| --- | --- | --- | --- |
| 1 | `crypto/src/kdf.rs` | 158 | The key schedule. Everything else derives from here, so it is the shortest file that changes how you read all the others. |
| 2 | `crypto/src/seal.rs` | 561 | Deterministic vs randomised sealing, and what goes into the associated data. The single most consequential design decision in the project — dedup, remote audit and blinded addressing all fall out of it. |
| 3 | `store/src/version.rs` | 310 | Version vectors and the dominance test. Every convergence property in the system is this file being right. |
| 4 | `folder/src/decision.rs` | 238 | `decide(on_disk, in_store, ledger)`, a pure function over three hashes with an exhaustive 27-case test. This is where "the folder syncs" actually happens, and it is small enough to hold in your head entirely. |
| 5 | `tls/src/auth.rs` | 182 | Why the device identity is not in the certificate. Short, and it is the whole transport security argument. |
| 6 | `store/src/oplog.rs` | 714 | Segments, chaining, and the tail-truncation gap documented at the top. Read the module comment even if you skip the body. |

After those six, the shape of everything else is predictable. `chunker.rs`,
`nodeset.rs` and `vault.rs` are each large but locally understandable, and
`accounting.rs` is pure integer arithmetic with [ECONOMICS.md](ECONOMICS.md) as
its commentary.

**What to read when you have to change something:** the tests. They are named as
sentences and [TESTING.md](TESTING.md) says what each one proves, so the fastest
way to learn what a module guarantees is its test module, not its body.

## 6. Decisions that must not be quietly reversed

Each of these has a test that fails if it is:

| Decision | Why | Guarded by |
| --- | --- | --- |
| A feature lives in the library, and a shell draws only what it alone can | A feature written twice is two features: the novice test of 2026-11-01 found the phone short of what the PC page does, and Nicolas chose one interface over three. What a shell lacks is `Features`, hidden in the page and refused by the routes | `scripts/check-parity.py` reads `docs/PARITY.md` against the commands, the page's headings and routes and `Features`; `red_team_every_feature_of_a_shell_is_named_in_the_page` and `red_team_a_route_behind_a_missing_feature_refuses_whatever_the_page_hides` |
| No floating point in placement or accounting | `f64::ln` is libm-dependent; two machines disagreeing in the last ulp about where a chunk lives is a silent, permanent split | `no_floating_point_is_involved` greps the module's own source |
| The FastCDC gear table is derived and pinned | If two devices disagree about boundaries, dedup silently stops network-wide | `the_gear_table_is_pinned_forever` |
| A delete is only acted on for a path the ledger says this device had | Otherwise a fresh device announces the deletion of everything its owner has | `a_brand_new_device_downloads_everything_and_deletes_nothing`, and an exhaustive 27-case matrix in `decision.rs` |
| Concurrent edits keep both, winner chosen by a deterministic total order | A rule two devices could disagree about makes them overwrite each other forever | `the_winner_is_the_same_whichever_side_asks` |
| A concurrent delete loses to an edit | An unexpected file costs a second; a lost edit is unrecoverable | `a_delete_racing_an_edit_never_destroys_the_edit` |
| The network never deletes data as a punishment | Total economic failure returns a member to a local backup, nothing worse | `only_default_permits_reclaiming_...` |
| Availability anyone else reports never reaches placement; what this device measured does. Decided by Nicolas, 2026-10-14 (it replaced "availability affects entitlement, never placement") | The decision that risks data must not depend on a number an untrusted party produced; what this node saw of a host over its own sessions, on its own clock, is not that. The coordinator's `AvailabilityRecord` is never read. Since §8 22 (e) the Wilson bound of the coordinator's own probes and the band a host says order the candidates for a member who chose, and may ask for a copy more; they never change `assess`, `want` or which copies count | ECONOMICS.md §3; `hours_this_node_did_not_try_are_not_counted_against_a_device`; `unknown_availability_counts_as_unreachable`; `no_floating_point_is_involved` with `the_float_guard_lists_every_module_of_the_crate`; and `red_team_no_coordinator_crate_can_reach_the_roster_builder` (2026-10-19), which fails if a coordinator crate becomes a dependency of the roster builder |
| Placement only adds copies | The one way placement could lose data is by taking a copy away, so there is exactly one removal path (next two rows) and a satisfied chunk asks for nothing | `a_satisfied_chunk_wants_nobody`; `repair_never_plans_a_deletion` |
| A `MayEvict` mark never deletes; it is honoured only for the same account, and an owner marks at most 4096 chunks a day | A mark is permission, used only when that account's own next store hits `ACCOUNT_FULL`; a stranger or another account must not be able to empty a host, and a clock set back must not buy a fresh day | `red_team_eviction_deletes_nothing_when_the_marks_cannot_cover_the_need`; `red_team_permission_to_evict_is_refused_from_another_account_a_stranger_and_with_no_bound`; `red_team_eviction_never_takes_another_owners_chunks`; `red_team_an_owner_marks_at_most_a_days_cap_even_with_its_clock_set_back`; `red_team_a_peer_speaking_protocol_9_is_never_asked_to_evict` |
| A release (the owner letting a host go) needs an audit passed within `LIVE_FOR`, a margin of one account and a quarter of the miss goal beyond the target, and a margin that already counts the account's own devices | Releasing on a stale record, or letting two own devices each release "the" spare copy, ends below the target. The owner stops counting the copy at once, conservatively, and releases a (chunk, host) once per `CONFIRMED_FOR` | `red_team_release_needs_an_audit_passed_within_live_for`; `release_picks_the_lowest_ranked_holder_and_only_with_margin`; `red_team_concurrent_own_devices_never_release_below_the_goal`; `red_team_release_needs_a_local_copy_and_margin_and_happens_once_per_confirmed_window` |
| `placement = everyone` is exactly today's behaviour, and the default | Turning placement on trusts inputs nobody had seen; measurement and `status` run in both so a member reads the figures first | `placement_is_everyone_unless_the_file_says_measured`; `red_team_everyone_mode_never_grows_the_short_queue`; `red_team_an_inbound_session_does_not_change_everyones_count`; the existing `two_nodes.rs` suite unchanged |
| The vault takes no keys in any constructor | "A host cannot read what it stores" is structural, not a matter of nobody having written the call | `vault.rs` and `vault/` have no key parameter anywhere |
| Symlinks are skipped, never followed | A link to `~/.ssh` inside the folder would upload a private key | `symlinks_are_skipped_rather_than_followed` |
| Completing a handshake earns a peer nothing | Device keys are free keypairs, so authenticating identifies a peer and vouches for nothing. Treating it as trust turns the anti-flood measure into the flood's best tool | `red_team_a_flood_of_authenticating_strangers_cannot_take_over_the_table`, `red_team_a_peer_that_only_answered_the_phone_has_earned_nothing` |
| The user id is never broadcast; the beacon's tag is a fresh nonce and a hash keyed on the account's secret, over nonce and device, with no clock in it | A user id is a public key; announcing it every 30 seconds on a café network tells the room whose machine this is. A tag derived from it alone (version 1) let anyone group an account's machines and anyone holding the id recognise them; a tag rotated on a clock strands a Pi booted in 1970 | `red_team_the_user_id_never_appears_on_the_wire`; `red_team_two_beacons_of_one_account_carry_unlinkable_tags`; `red_team_a_stranger_holding_the_user_id_cannot_recognise_the_tag` |
| A version 1 beacon is still read, and never counted as ours | Refusing it makes an upgrade split the household on the LAN; trusting its unkeyed tag makes the old format a downgrade path to a forgeable one | `red_team_an_upgraded_listener_still_learns_a_not_yet_upgraded_sender`; `red_team_a_version_1_beacon_is_still_heard_and_never_counted_as_mine` |
| A replay of the vault happens only when a marker says work is outstanding | Unconditional replay turned the daemon's per-round cost from "the new segments" into "the whole chain, times the peers"; never replaying means deferred work is silently never retried | `a_round_that_deferred_nothing_does_not_replay_the_chain_next_time` |
| Claims are kept in both key orders, written in one transaction, and an older file is repaired on open | A lookup by account used to walk every claim in the directory, so one member's question cost O(devices in the whole network) and the coordinator's work grew with the square of the fleet -- 2.58 ms per lookup at 3000 devices, against ~8 µs now. Denormalised, and only defensible because a device can never change owner, so an index row is written once and never moves. Reading a pre-index file as "this account has no devices" would tell every member their machines were gone | `the_index_and_the_claims_never_disagree_whatever_is_done_to_them`; `a_directory_written_before_the_index_existed_is_repaired_on_open`; `red_team_one_accounts_range_cannot_reach_into_the_next_accounts_devices` |
| The holder ledger is kept in both key orders, written in one transaction | The two questions asked of it are range scans under opposite prefixes; one ordering makes the other a full table walk. Denormalised, and only defensible because every write and every removal touches both | `the_two_orderings_never_disagree_whatever_is_done_to_the_ledger` |
| A listing holds one segment of a log in memory at a time, and reads it whole | A bound on the count (256 segments) made the newest edits of a long log unseen, for good; `segments_for` returns a `Vec` | `Vault::each_segment`; `red_team_the_newest_files_of_a_long_log_are_listed` |
| An audit's questions are drawn at random, never ordered | Ordered selection is guessable, and one particular ordering — least recently confirmed first — degenerated into a *constant*, because a push round re-stamps a whole batch from one clock reading and the sort fell through to its tie-break. A host could keep the sixteen lowest chunk ids out of fourteen million and hold a spotless record | `red_team_the_same_question_is_not_asked_twice_every_round`; `red_team_a_host_that_keeps_only_what_it_expects_to_be_asked_is_caught` |
| A paused peer receives one chunk per round **and is audited on that chunk alone** | Its other records are the ones it is paused for, so drawing questions from them guarantees failure and makes the suspension a ban. The probe is written down when accepted, not inferred from a timestamp — "the newest record" is precisely the one an ordered audit never reaches | `a_paused_host_that_starts_answering_again_is_sent_data_again`; `a_probe_is_remembered_until_the_peer_answers_for_it` |
| Multi-chunk fixtures in every audit test | With one record on the ledger every selection rule picks the same thing, so a broken one looks correct. The way-back test used a 37-byte file and passed for two commits while the mechanism it named did not work | `a_file_of_many_chunks` in `tests/two_nodes.rs`, with a length assertion in each caller |
| A store written before a table existed is repaired on open, not read as empty | `chunks_to_challenge` reads the device-first ordering; on an older file it would return nothing, no audit would ever ask anything, and a node that has stopped checking its hosts looks exactly like one whose hosts are honest | `a_ledger_written_before_the_second_ordering_is_rebuilt_on_open` |
| A peer paused for failing audits still receives log segments | Segments are kilobytes and keep it able to relay for devices that have done nothing wrong; cutting it out of the log would punish them too | `a_paused_host_that_starts_answering_again_is_sent_data_again` |
| A failed storage challenge withdraws evidence and never destroys data | The rule in ECONOMICS.md §5 is that the network never deletes as a sanction; a host that fails an audit simply stops counting as a holder, and the chunk is re-sent | `red_team_a_host_that_threw_the_data_away_stops_counting_as_a_holder` |
| An audit never challenges on a chunk this device cannot verify | Verifying means re-deriving the sealed bytes locally; challenging without a local copy would withdraw an honest peer's record for a reason that is nothing to do with them | `an_audit_never_asks_about_a_chunk_it_could_not_check` |
| A listing shows files not downloaded, and never writes an index entry for one | An index entry means a readable file, which the conflict and delete logic both assume. Faking one is a bug nobody can locate later | `a_metadata_round_makes_the_file_listable_before_it_is_downloaded`; `catalogue.rs` derives, never records |
| A peer's own clock never decides ordering or expiry, anywhere | It is an attacker-controlled integer, and a Pi 4 with no RTC reports 1970. Made twice — in discovery, then again in the coordinator's peer list — and removed twice | `a_rebooted_pi_with_a_reset_clock_is_still_followed_to_its_new_address`; `CoordService::peers_of` uses `Directory::last_seen` |
| The escrow rate limit lives on the server, not the connection | Reconnecting costs a handshake and would buy a fresh budget, which is no budget | `red_team_reconnecting_does_not_reset_the_escrow_attempt_budget` |
| The sync schedule comes from `itsanas-policy`, never from a constant in a shell | Three shells with three numbers drift, and the argument for each number then lives nowhere. The daemon asks the policy and prints its reason; `--interval` overrides, `--metered` says what the connection costs | `a_service_on_ethernet_does_not_inherit_a_phone_s_interval`; `itsanas daemon` prints `because` |
| An enum with a decision table behind it exposes `ALL`, and the totality test walks it | A list of variants written out at the call site is one somebody forgets. `Attention::Unattended` was added and `every_combination_produces_a_plan_with_a_reason` went on checking the two it already knew, passing | `every_combination_produces_a_plan_with_a_reason` walks `Network::ALL`, `Power::ALL`, `Attention::ALL` |
| A peer is asked for a lost chunk only if the ledger already records it as holding that chunk | A repair request is a **disclosure**: it says this node no longer has that chunk. Blinded ids leak nothing about content, but "which chunks exist only on hosts now" is exactly the list to delete to destroy somebody's data. The first version asked every peer it connected to, including strangers discovery had just dialled | `red_team_a_stranger_is_not_told_which_chunks_this_node_has_lost` |
| Every detector of local loss writes to the same queue, and repair drains it before it samples | `doctor` knows the whole answer in one pass; the sampling scan needs fifty-five days to reach a given chunk on a terabyte. A human running `doctor` because a file will not open is the fastest detector here, and its answer used to go to a terminal and nowhere else | `what_doctor_finds_is_what_repair_fixes_first` |
| Anything that walks a large table from a cursor starts at a random point and wraps | Starting at the top means the first N entries are the only ones ever reached, and everything behind a run of unactionable ones starves for ever. Three places do this now — the audit draw, the repair scan, the loss queue — and the loss queue was written without it | `the_loss_queue_is_read_from_a_moving_start_and_wraps`; `every_holding_is_reachable_by_some_cursor` |
| A scoped thread that outlives a body which can panic raises its stop flag on unwind | Otherwise `thread::scope` joins a thread waiting on a flag the panic skipped. In a test that is a sixty-second hang instead of an assertion; in the daemon it is a process that stays alive, serving, never syncing, and looking healthy to systemd | `a_failing_assertion_inside_a_server_scope_fails_rather_than_hangs`; `a_panic_anywhere_in_the_scope_raises_the_shutdown_flag`; `UnblockOnDrop` in `handshake.rs` |
| A reply too large to be a chunk is refused on its length, before decryption | The wire allows 8 MiB and the chunker emits at most 256 KiB, so a peer answering every repair request at the frame limit would have this node decrypt a quarter of a gigabyte per round for a result known from the length | `a_reply_too_large_to_be_a_chunk_is_refused_without_decrypting_it` |
| The coordinator can refuse a member but never admit one | It is a notice board, not an authority. An invitation is signed by an existing member and verified against an account the coordinator already holds, so the one thing it can do unilaterally is deny service — which is already in the threat model and is inherent to being the notice board | `red_team_the_coordinator_cannot_write_itself_an_invitation` |
| A list of names is slow to draw up and recovery says nothing of a name | A list of accounts is a list of targets: `GetEscrow` answers a decoy, an invite-only coordinator checks the code first, each address asks `NAME_QUESTIONS` an hour (/64, four times that per /48), none answered before `NAME_ANSWER_FLOOR`. `Lookup` stays open: setup needs it before a machine has an identity | `red_team_a_recovery_fetch_reads_the_same_whether_the_name_exists_or_not`; `red_team_many_ipv6_blocks_of_one_site_share_its_budget`; `red_team_without_a_valid_code_a_taken_a_retired_and_a_free_name_read_the_same`; `red_team_one_address_cannot_draw_up_a_list_of_names`; `red_team_no_answer_about_a_name_leaves_before_the_floor`; `red_team_a_wrong_name_and_a_wrong_passphrase_read_the_same` |
| Every refusal at the door reads identically | Distinguishing "no such code" from "expired" from "spent" lets anybody enumerate which codes exist, and the codes are what keeps strangers out | `every_refusal_reads_the_same_so_codes_cannot_be_enumerated` |
| **Nothing makes `has_chunk` true without proof** | The rule, in one line, because it existed as two methods with two different answers and the unverified one was on the ordinary path. A blob on disk under an address is how every other part of this system decides it need not go looking: write noise there and the repair scan stops searching, no other peer is asked, and the loss queue clears the entry `doctor` put in it. A recoverable loss made permanent, which is strictly worse than the peer refusing to answer | `red_team_a_relay_cannot_poison_a_chunk_on_the_ordinary_pull_path`; `red_team_a_host_cannot_answer_a_repair_request_with_rubbish`; one method, `Store::accept_chunk` |
| A chunk fetched to repair a local loss is verified before it is written | Unverified bytes make `has_chunk` true, the scan stops looking, no other peer is ever asked, and a **recoverable** loss becomes permanent. A host cannot read what it stores, so answering a repair request with noise is its one route to destroying data | `red_team_a_host_cannot_answer_a_repair_request_with_rubbish` |
| A test harness that runs a server stops it when the body panics | Otherwise `thread::scope` joins an accept loop nothing shut down and the suite reports a hang. Every red-team test in `two_nodes.rs` runs inside that harness, so a test catching an attack reported a timeout — which everybody retries and nobody reads | `a_failing_assertion_inside_a_server_scope_fails_rather_than_hangs`; `StopOnDrop` in `two_nodes.rs` and `coordinator.rs` |
| A replication target counts this device | Off by one means the repair loop keeps two copies while reporting three, invisibly, until two machines die instead of three | `a_target_counts_this_device_so_three_asks_for_two_elsewhere` |
| A peer is recorded as a holder only when it accepted or already had the chunk | Recording a refusal as storage is indistinguishable from safety until the local disk dies | `a_host_that_refuses_to_store_is_not_recorded_as_holding_anything` |
| A discovery beacon's address comes from the UDP source, never from the packet | A self-declared address lets any node redirect traffic to a machine that is not it | `a_new_device_is_recorded_with_the_address_it_was_heard_from` |
| The discovery table is bounded and confirmed peers are protected | Device ids are free keypairs, so a flood is cheap; without this it evicts the machines that matter | `a_flood_of_strangers_cannot_evict_a_known_peer`, `the_table_never_grows_past_its_capacity` |
| The sender's clock decides nothing in discovery | A Pi 4 has no RTC and boots in 1970; superseding by sender clock strands it at a stale address | `a_rebooted_pi_with_a_reset_clock_is_still_followed_to_its_new_address` |
| The split is a value, and the one that grants entitlement is the coordinator's | It was `CONTRIBUTION_RATIO = 3`, and a constant cannot express 30/70 without becoming a fraction, which is where an `f64` wants to go. Two splits now exist and they are not the same thing: a node's configuration field decides only what that machine refuses its own owner, and the one `assess` is handed decides what the network grants. A `split` field on `DeviceContribution` would let a member widen their own entitlement by editing a text file. The node's field may only be stricter than `Split::DEFAULT`: `itsanas keep` on the owner side and the per-account check on every host (`owners/admission.rs`, refusal `ACCOUNT_FULL`) both read `Split::DEFAULT` | `red_team_entitlement_follows_the_coordinator_s_split_not_a_device_s`; `red_team_a_node_cannot_grant_itself_a_more_generous_split`; `red_team_a_split_with_a_zero_part_is_refused_rather_than_dividing_by_zero` |
| A withdrawal is final for its device id and wins whatever the signing clocks say | Every keystore holds the master secret, so a claim signed after a withdrawal proves nothing about who signed it; and a signer's clock is an opinion. Timestamp ordering let a stolen machine re-enrol and let a slow clock cancel a withdrawal. A reused machine logs in afresh and gets a new device id | `red_team_a_machine_holding_the_master_key_cannot_bring_a_withdrawn_device_back`; `red_team_a_withdrawal_signed_on_a_slow_clock_still_withdraws`; `a_later_enrolment_does_not_supersede_a_withdrawal` |
| A host stores for another account's device only once its coordinator has confirmed the device live, within `STANDING_FOR`; no answer means no storing. Decided by Nicolas on 2026-10-05 ("Refuse") | Every node holds its account key, so a withdrawn device signs itself a fresh live claim; the coordinator's withdrawal is the only word against it. Letting devices through while the coordinator is silent would make every outage, and every coordinator that hangs up on the question, a window for withdrawn devices. The cost, accepted: newcomers wait for an answer, other accounts stop storing on a host whose coordinator is down past `STANDING_FOR`, a host with no coordinator stores for its own account only. Consistent with the coordinator's place: it can refuse a member, never admit one | `red_team_no_word_from_the_coordinator_means_no_storing`; `red_team_a_host_whose_coordinator_does_not_answer_stores_for_no_other_account`; `red_team_a_withdrawn_device_that_re_signs_stores_nothing_on_a_host` |
| An account has at most `MAX_DEVICES_PER_ACCOUNT` live devices -- 20 since 2026-11-20, 10 from 2026-10-22 until then, and 5 from 2026-09-30 until 2026-10-22 | Enforced on the coordinator, the bound a rebuilt client cannot remove, and on the enrolling client so the refusal names the devices. A withdrawal frees its slot; re-signing a live device takes none; an account above the bound is never cut down, it only cannot add one. A running coordinator applies 20 only once it runs a build with 20; an older build can still refuse a new claim at its own lower bound. It does not update from a signed release (releases carry the member binary only): with `install/coordinator.sh --auto-update` its nightly timer fast-forwards its checkout to `origin/main` and rebuilds; without the timer, update it by hand (RELEASING "The coordinator: open, and updating itself"). The tests derive their counts from the constant | `red_team_one_device_too_many_is_refused_and_nothing_is_written`; `red_team_a_withdrawn_slot_lets_one_more_in_and_the_withdrawn_device_stays_out`; `red_team_re_signing_a_live_device_on_a_full_account_takes_no_slot`; `red_team_one_machine_too_many_refuses_to_enrol_itself_even_where_the_coordinator_would_not` |
| Coordinator messages are appended, never inserted | postcard numbers variants by position; the peer protocol already lost a week to it | `red_team_coordinator_messages_keep_their_wire_numbers` |
| Streaming boundaries match slice boundaries exactly | Otherwise one file stored via two paths dedups against nothing | `streaming_and_slicing_agree_on_every_boundary` |
| Published test identities are refused by `Store::open` | Their phrases are in the docs | `the_published_test_identities_are_refused_...` |

## 7. What is built and working

Detail and measurements are in ROADMAP.md; this is the map.

- **Core**: content-defined chunking, sealed blinded chunks, transactional index,
  signed chained log, version vectors and conflict siblings, GC with grace.
- **Network**: TLS 1.3 with device-key channel binding; peer protocol with a
  version window; storage challenges on a random sample; a per-(chunk, device)
  holder ledger with freshness; **releasing local data requires two holders that
  have answered a challenge**; 256-bucket set reconciliation so an idle round
  sends one hash; repair from peers with every byte verified.
- **Coordinator**: server and CLI, invite-only admission, one key one account,
  escrow of a sealed recovery container. Every host bounds what each other
  account stores to `Split::DEFAULT.room_earned` of its claimed pledge, or of
  what is proved once its audit contradicts the claim (`itsanas-node`
  `owners/admission.rs`, refusal `ACCOUNT_FULL`; §8 1c).
- **Machines that hold less than the account**: `itsanas keep` budgets with an
  ordering, selective fetch, `itsanas space` bounded by disk and pledge.
- **Front ends**: folder daemon with watcher; Android app (Compose over JNI);
  an iPhone app (`crates/itsanas-ios` and `ios/`); Windows virtual drive over
  ProjFS, read and write since 2026-11-03: a file saved, renamed or deleted there
  reaches every machine (`crates/itsanas-drive/src/writes.rs`; run by hand
  against real ProjFS, not in CI).
- **Installers** for Linux, Windows, macOS, Termux and the coordinator, each with
  `--clean` delegating to one uninstaller. Run for real on the Pi, the VM and
  Windows; macOS in CI.

## 8. What is next, in order

Open work only. A done item or step keeps its number and one line, so the references to it still
resolve; its full text, as it stood, is in [HANDOVER-ARCHIVE.md](HANDOVER-ARCHIVE.md), "Moved
from HANDOVER.md on 2026-11-27", and so is the full text of every open item condensed here.

00. **Application mode: Nicolas's top priority (2026-11-25).** For a machine that backs up a
    program's data (small encrypted files written about every five minutes, append-only), such as
    itsaresume's premium base, which goes through an account of its own (`itsaresume`). Goal: each
    new file on at least two other machines within minutes, and the program able to read that it
    is.
    (i) ✅ **The switch, the reciprocity, the light round and the readout** (#464; archived 2026-12-18).
    (ii) ✅ **Measured placement prefers compatible hosts** (2026-12-18; archived 2026-12-18).
    (iii) ✅ **Check on the live client**, 2026-11-25 (#466; archived 2026-12-18).
    (iv) For itsaresume (its own repository): read `newest` and `copies` from the snapshot and
      raise its alert when the newest changeset is not on two machines after a few minutes.

0. **Pass the MVP on the fleet, before any more enforcement.** Decided 2026-09-14, when Nicolas
   asked for a valid MVP. `docs/MVP.md` defines it as tests A–M and O passing unassisted on the
   fleet. What an agent cannot do: cut power, reboot the Pi, leave a laptop asleep for a day. What
   it can do is make each of those a command that checks and prints a verdict, so a test costs
   Nicolas minutes and no judgement.

   c. **Nicolas runs A–M and O with the kit.** Gated on (i) and (j) since
      2026-09-16. The next session pastes the receipts
      into MVP.md §6 and applies the verdict rule of §4 as written.
   d. **Whatever fails becomes the next item**, ahead of everything below.
   x. 🟨 **The fleet tested by CI, so the hand test shrinks to what needs hands** (asked
      2026-10-23; [FLEET-CI.md](FLEET-CI.md)). Built: `scripts/fleet/agent.sh` behind a
      `restrict,command=` key on the Pi and the VM, `scripts/fleet/run.sh`, the runner as a member
      of `test` (`scripts/fleet/member.sh`), `.github/workflows/fleet.yml` (nightly, an issue
      `fleet: red` when red), `scripts/check-fleet.sh` on every push. A SKIP nobody planned turns
      red after seven nights; one that waits on a named action (`scripts/fleet/planned-skips`,
      the number of its item in "Waiting on Nicolas") does not (#339). C closed 2026-10-29 (run
      40941797343). **Left:** (3) the laptop (Windows): our side built (`acceptance.ps1`,
      `agent.ps1`, `setup.ps1`); Nicolas decides, then follows FLEET-CI.md "The laptop, once"
      (first, decide admin or a non-admin account for the agent); if it SKIPs, suspect
      Win32-OpenSSH not handing over `SSH_ORIGINAL_COMMAND` (never run there). (4) E/G, which need
      a node stopped (docker, so root: decide first).
   y. 🟨 **Test L: told, unasked, that the files are not safe yet.** Built 2026-10-23
      (`safety.rs`, `brief_status`'s `exposed`, the three trays and Settings), a nightly fleet row
      L (2026-10-27), the phone (2026-11-02), `failing` and `lowdisk` (2026-11-03). **Left:** the
      desktop notifications (Windows balloon, `notify-send`, macOS notification) seen by Nicolas
      at the next hand test.
   i. 🟨 **Install and configure two accounts per machine, in one command each.** First pass done
      2026-09-16; the hermetic red-team test in `scripts/check-installers.sh` done 2026-09-30.
      **Left:** `provision.ps1 -Instance` / `provision.sh --instance` have not been run cold by a
      person -- they touch scheduled tasks, systemd units and running processes, and the laptop's
      daemon holds real data. Run it, keep a verbatim log of every place a person has to think,
      then fix those places. Wants a scratch machine or Nicolas at the keyboard.
      (`install/macos.sh` ran on a partner's Mac on 2026-10-05, §10 5.)
   k. **v0.2.0, the marker release.** Asked for by Nicolas on 2026-09-16: a version that says
      "concrete enough to test, and nowhere near v1.0.0". **With Nicolas, not an agent step
      (2026-09-30):** re-pinning FIRST-STEPS before the tag exists breaks the documented install,
      so the whole of (k) happens at the moment he cuts the tag: the workspace version bumped,
      `FIRST-STEPS.md` re-pinned, a changelog saying plainly what is testable and what is not. Do
      not tag from an agent session without saying so: a tag is the one thing here that other
      people's machines will pin to.
   n. ✅ Refuse a file that will not fit (archived 2026-12-23). Left: native quotas per platform, research only.
   o. ✅ Reach the network from outside the LAN (archived 2026-12-23). Phase 3 only if the fleet shows 1 and 2 fall short.
   p. 🟨 **Named instances only, each showing its account and storage.** Built 2026-09-30
      (#189-#192). **Left:** the service advice `migrate` prints is unexercised on systemd and the
      Task Scheduler (`ROADMAP.md`, "Named instances (0p)"), a job for 0i's human runs.
   r. 🟨 **A test bed in one command per machine, and a visible answer.** Built 2026-10-06
      (`install/testbed.sh`, `install/testbed.ps1`; three hermetic tests in
      `check-installers.sh`). **Left:** the run on real machines. **Done when** Nicolas has run it
      on Windows and the Mac, and the `bonjour` files have crossed both ways.
   w. 🟨 **A setup wizard and a tray, friendly enough for testers who are not us** (asked
      2026-10-06). Decided: the wizard is a local web page served by the `itsanas` binary itself.
      What each part still lacks:
      2. 🟨 The setup engine (`crates/itsanas-cli/src/setup/`). Not verified: the macOS/Linux
         windows and services never ran; verify against a real coordinator; the terminal fallback
         never driven by hand.
      3. 🟨 0t's parts 1-3, a release a tester downloads (`crates/itsanas-release`, `release.yml`,
         `sign-release.*`, `get.ps1` / `get.sh`); v0.1.0 published 2026-10-07.
      4. 🟨 The same engine behind a local web page (`setup/web/`). Not verified: macOS and Linux
         desktops; joining an existing account through the page; layout, contrast and
         keyboard-only use.
      5. 🟨 The tray, finished (`itsanas pause --for`, three trays held equal by
         `check-installers.sh`). Not verified: the macOS and Linux trays on a desktop; a clock
         jump during a timed pause.
      6. 🟨 0t's part 4, the self-update (`crates/itsanas-cli/src/update.rs`, `itsanas update`).
         Left: the macOS/Linux trays keep their plain dots.
      6b. 🟨 The setup after its first real install, its leftovers: none of the three words
         windows (Copy / Save) has been clicked by a person; UPnP (`upnp.rs`) and NAT-PMP never
         seen against a real router, still no PCP; `install/windows/itsanas.iss`'s uninstaller
         only signs out.
      7. 🟨 Clean removal: the drain (`leave --drain-for`) and the trays' "Remove this
         machine..." built 2026-10-12; never run from a real tray, and the window does not offer
         `clean -PurgeAccount` afterwards.
   t. **A release that updates itself**: 0w (3) and 0w (6); archived 2026-12-23.
   u. 🟨 **Reachable without port forwards: UPnP/NAT-PMP/PCP and IPv6.** Built 2026-10-13 to
      2026-10-30: the global IPv6 announced over a private IPv4 (`coordinator::prefer_global_ipv6`),
      NAT-PMP (`natpmp.rs`) after UPnP, several addresses per device
      (`itsanas_tls::reach::AddressList`, on since 0.1.7), Windows over IPv6
      (`reach::Listeners`), `sticky_ipv6`, and a global IPv6 address is not proof of a way in
      (`Witness`, `on_link`). **Left:** not yet seen on the laptop from another house (needs a
      release); on Windows any program of the same user can bind one specific address of the
      machine on the node's port and take that address's callers (a denial of service; only
      `SO_EXCLUSIVEADDRUSE` stops it, which needs `unsafe`, forbidden here); not measured: that a
      deprecated temporary address still accepts connections on Windows. PCP or hole punching only
      if the fleet shows the rest falls short.
   v. 🟨 **A relay for two machines that cannot reach each other** (0o's phase 3), data still
      sealed end to end. Built 2026-10-13 (`itsanas-net/src/relay.rs`, protocol 9;
      `park_while_unreachable`; a host of another account as a relay of last resort) and
      2026-10-31 (`itsanas get` reaches the account's machines, `account_targets`/`peer_targets`).
      **Not tested:** `peer add`'s refusal, and a `get` over real sockets through a relay. Open: a
      vanished parker is seen at the next keepalive (20 s). Coordinator relay: not built, only if
      measured.
   s. ✅ The vault on another disk (archived 2026-12-23). Left: moving the VM's vault (Nicolas); `clean` removing an external vault.
   f. 🟨 **A tray icon for the Windows daemon.** Built 2026-09-30 (`status --brief`,
      `scripts/itsanas-tray.ps1`, started at logon per node); Pause / resume, Sync now and Sync
      every since 2026-10-06 (0w (1)); disconnect and decommission built as 0w (5) and (7).
      **Left:** Nicolas sees the icon once and says what it gets wrong; "Remove this machine..."
      never seen on a real desktop.

1.–4. ✅ The space split, the red team by surface, the open findings, a terabyte; archived.

5. **A real phone**, and a release signing key for the APK that Nicolas holds
   (v0.1.0 ships with the development key).

6. **CI that costs what the change costs.** Asked for by Nicolas on 2026-10-06.
   c. **Not decided -- needs Nicolas.** The push to `main` re-runs the full
      suite on a tree a PR run usually already tested, which roughly doubles
      the cost of a merge. Skipping it when the merged tree equals the tested
      PR merge commit's tree would halve that, but Nicolas asked on
      2026-10-06 for `main` to run in full unconditionally, and the full run
      on `main` is half of what catches environment breaks (ROADMAP,
      "Selective CI"). Asked in §10 item 11; do not build before the answer.

7. 🟨 **Availability-aware placement** (built 2026-10-19; text archived 2026-12-09). Left: (a) a week
   of `measured` on the fleet (row P) before it becomes the default in `config.rs`.

30. 🟨 **Pledge used beside own space used, on every platform** (Nicolas, 2026-12-18). Built per
    machine (`usage.state`, `itsanas space --brief`, the three trays, Settings "Space used").
    Account-wide since 2026-12-24 (`places/totals.rs`, "My machines"). **Left:** real phones and the
    iPhone have not seen the card.

29. 🟨 **The phone runs in the background, with no notification** (Nicolas, 2026-12-10). Built
    2026-12-14 on `feat/phone-background`: DESIGN, "A phone with its app closed"; `WorkerTest` and
    `PaceTest` on the emulator. Every release APK is checked against the published key
    (`scripts/build-apk.sh`). **Left, on the real phones, and it is not done before:** several nights
    in a row with the app closed on the Samsung AND the Xiaomi, each photo of the evening on the Pi
    in the morning, the count of passes read in Settings. On the Xiaomi: AppOps 10008 reads, each
    row opens the right screen, a WhatsApp `.crypt14` wakes it. A first bulk upload with no
    notification is to be timed. A fingerprint-locked account now works in the background
    (Nicolas, 2026-12-18): Settings "Keep working in the background while locked", on by default,
    keeps the passphrase sealed by the keystore (`Vault.keep`, `BackgroundKeyTest`); the
    fingerprint still guards the screen over a node the background opened. Also on
    `feat/batch-2`: "Send now" (a user-initiated transfer job, Android 14+, `SendNowJobTest`),
    expedited `now` and undelayed `photo` passes, Upkeep rows "restricted" and "bucket"; all green
    on the Android 15 emulator. Hosting needs no service in front (Nicolas, 2026-12-18): on the
    charger and Wi-Fi a hosting pass already follows the one before (`Passes.follows`), with no
    quota in the exempted bucket. **Left, on the Samsung at the next release, by adb:** the passes
    chained on the charger, how the job's notification shows, a first backup with the screen off.

28. ⬜ **Hosts that say where they are, or that do not** (Nicolas, 2026-12-09, for later). An
    account sends only to hosts that give a coarse place (country or region, declared beside the
    band of §8 22 (b), never their `places` row), or only to hosts that refuse: a fence, not an
    order, so say what a chunk short of them does. The account's choice and the host's declaration
    change at most once in 36 h, checked by the coordinator. Needs Rodin on the plan, a coordinator
    protocol step and a red team.

27. 🟨 **Ask a machine where it is, now: where is my data** (Nicolas, 2026-12-09; plan in
    [LOCATE-ON-DEMAND.md](LOCATE-ON-DEMAND.md), Rodin consulted on it the same day). Built on
    `feat/round-pace`: the ask as a row of its own in the `Places` list (`places/asks.rs`, no new
    protocol: a peer at 14 skips it), `answer_locate` and its switch (`itsanas locate answer`,
    Settings), `itsanas locate ask` and "Ask where it is now" (`/api/places/ask`), the reading past
    `SPACING` once, the daemon's round at once on Windows, and on Android a fresh fix once and a
    round of metadata at every pass while the phone answers. Plan `scripts/sabotage/place-asks.json`.
    **Left:** measure the delay on the phone in deep Doze (`dumpsys deviceidle force-idle`) before any
    direct ask to a parked machine; the notice naming the asker (optional, off by default); the
    chunk map later.

25. 🟨 **Which machine holds what, for whom, against what it promised** (asked by Nicolas,
   2026-12-06). Built: `itsanas holdings [PATH] [--json]` and the Settings section "Who holds what"
   (`/api/holdings`), read from what the node keeps, dialling nobody (`src/holdings.rs`): what this
   machine holds per account (short ids), held against pledged or "hosting is off", the other nodes
   promising on its disk (`pledges::others`), and each machine holding this account's chunks with
   its count, counted by the `status` rule (`Index::held_by_each`) and its pledge as the last round
   listed it (`node/listed.rs`, no address kept). With PATH, per machine, how many of the file's
   distinct chunks it holds (`holders_of_chunks`). Plan `scripts/sabotage/holdings.json`.
   **Left:** what another machine holds for each account is known there only (no machine publishes
   a per-account split; `pledge.state` has totals); Android shows it through the web Settings page.
26. 🟨 **The phone as the account's library** (Nicolas, 2026-12-07; spec and order in
    [PHONE-LIBRARY.md](PHONE-LIBRARY.md), Rodin consulted): measure, back up in place, sorting in one
    click, suggested folders, a phone that hosts on battery to 20%, a streamed restore, offload last.
    Built 2026-12-08: the streamed restore (`phone::get_file`, part E) and exact duplicates listed with
    their gain (`itsanas duplicates`, `/api/duplicates`, part B). 2026-12-09: what is not the owner's
    own (forwarded, screenshots, downloads) with its size (`itsanas_store::origins`, part B), and a
    phone hosting on battery down to a 20% reserve (`Power::Reserve`, part D). 2026-12-16: the copies
    removed in one click, into the account's trash (part B), and a photo sent no longer kept sealed on
    the phone once two machines proved they hold it (part A, first half). 2026-12-17:
    sixteen chunks on the way at once, whole files and the last photos first (part D), the phone's folders
    offered with their size (part C). 2026-12-18: bursts listed with their gain, removed one at a time (part B), and a computer placing by measure sending whole files first (part D). 2026-12-23: the Photos screen (Android) and one search by name (`itsanas_store::search`: `ls --find`, Settings, Android). 2026-12-24 (Android): originals leave the phone on proof (`phone/offload.rs`), near-duplicates (`phone/alike.rs`), albums (`itsanas_store::albums`). 2026-12-26: the iPhone's library sent and freed (`phone/roll.rs`, IOS.md), seen on a simulator alone. **Left:** a real iPhone (IOS.md, step 11), a try with a real library of thousands, the measure on a real phone (part 0), the rest of A
    (nothing sealed ahead of the upload), of C (first run) and of D (regulation on mobile data), and F.
24. 🟨 **Field fixes of 2026-12-06: open checks.** Real Windows: stop file plus the 5-minute
    repetition, and a disabled task kept disabled by `update`. Android: the node lock is held only to
    take a handle, rounds take turns (`one_round`), a Settings change waits up to a minute for a round
    (`nodes::alone`); a chosen folder copies off the screen with a count (`PhoneFolder.importing`).
    A promise broken (`short`, `unwritable`) is notified by every tray and the phone, again every 12 h,
    and topped in Settings with "Lower the pledge to N GB". **Left:** all of it on real machines;
    the VM's load once its daemons pace idle looks (`daemon/pace.rs`). Pi: its USB disk fails (hardware).

23. 🟨 **Where the account's machines are** (asked by Nicolas, 2026-12-03, in
    0.1.24). DESIGN.md, "Where the account's machines are", says how it works; plan
    `scripts/sabotage/places.json`. With it, asked the same day: a refused Android permission stops
    only its part and says so (`Permissions.kt`); the `play` build without the permissions Play
    restricts (ANDROID-RELEASE.md §2); "Go there" beside each machine
    and one route through all of them, in Settings on every system (no icon item: Nicolas, the same day).
    **Left:** (a) a real phone, app closed, over a day: the position with its age on a computer;
    (b) Windows' own answer on a real computer (`itsanas locate exact`): no test asks the system;
    (c) the system's position on a Mac, on Linux and on an iPhone (today written by hand);
    (d) "Go there" on a real phone with several map applications, and the route from a real computer;
    (e) the final APK installed on one phone first, its install screens noted, then announced.

22. 🟨 **Copies: how available their hosts must be, and where** (asked by Nicolas, 2026-11-28).
    (a) ✅ The level for the hosts: `host_availability = cheapest|90|95|99|99.9|best` in the
    config, Settings → Copies of your files (`/api/copies`, computers: a phone's rounds do not
    place by measure), `itsanas_placement::HostTier`. An **order, not a fence**: hosts measured
    at the level (by this machine, hourly over four weeks) are tried first, the rest still take
    copies, so a strict level never leaves a chunk short; any level but `cheapest` places by
    measure. `red_team_a_level_for_the_hosts_sends_the_next_copy_to_one_that_meets_it`, plan
    `scripts/sabotage/host-tier.json`. Hourly bits over four weeks cannot tell 99.9 % from
    99.99 %: one missed hour is 99.85 %, so 99.9 is "never missed" and nothing finer is offered.
    (e, first part) ✅ A declared level and probes a host cannot predict (coordinator protocol 3;
    archived 2026-12-22): `server/rounds.rs`, plans `avail-probes*.json`.
    The coordinator's bound orders candidates and never decides what is safe.
    (b) ✅ Where the copies go: `copies_where = anywhere|near|2|3` and Settings → Copies of your
    files (`itsanas_placement::CopiesWhere`). Six bands of time zones; a machine that offers space
    says the one of its system's standard offset (`zone = auto|off|0..5`, read with `jiff`) in the
    same `Declare`, and `Measured` answers it. A preference, never a fence: hosts that bring a new
    band come first, and a chunk already safe asks for one copy more per band missing while a host
    can bring it (`Evaluation::band_missing`, `settled`); the copy that keeps the choice is not
    released. Bands count apart only with another account and another network. The band is the
    machine's own word: somebody who travels or uses a VPN is not penalised (Nicolas, 2026-11-28).
    `red_team_one_operators_machines_are_one_place_whatever_bands_they_say`, plan
    `scripts/sabotage/zones.json`.
    (c) ✅ The balance (`usage.rs`, `roomGiven`): what the choice takes on other machines against what
    the account's machines offer and others give it, and how much more to offer when it is less.
    (d) ✅ How much of the account has a copy at the level chosen (`desk/answers.rs levels_reached`,
    a sample of 200 files).
    (e, second part) ✅ the coordinators keep a year of days of calls per host (`directory::KEPT_DAYS`,
    `Year`), said beside what it offers. **Left:** (e) a level read from that record once hosts are
    old enough to have one, and a three-month one for a newcomer; (g) checking a
    band against latency and the hours a host is on, as evidence only, never a penalty.
    (f) ✅ each host's measured share of the time, beside what it holds (`holdings`). ✅ The level and the place are the account's
    (`itsanas_store::copies`, an empty file `.itsanas/copies/99+2`), chosen on any machine: a phone
    sends only to the account's own machines, which place the copies, so a choice of its own would
    have changed nothing. `a_choice_made_on_a_phone_is_the_one_a_computer_places_by`.

21. 🟨 **An email address for the account** (asked by Nicolas, 2026-11-28: sign-up and recovery
    by mail, Mailjet). Built on coordinator protocol 2 (`EMAIL_VERSION`): `itsanas email set`,
    `confirm`, `remove`, `remind`; a verified address makes a recovery from the passphrase need a
    mailed code too (`RecoverEscrow`; `GetEscrow` then gets the decoy), the 24 words never do;
    budgets by purpose, account, address (`itsanas_coord::mail`) and caller address
    (`server::names`); Mailjet by `curl --config -` (`itsanas-coordinator/src/mailjet.rs`).
    `red_team_the_passphrase_alone_no_longer_recovers_an_account_with_a_verified_address`, plan
    `scripts/sabotage/email.json`. Rodin, on the plan: the shared mail allowance was a weapon
    (hence the shares), sending must not show in the answer's time (hence the queue), a code held
    by the budget must not replace one already mailed (found by its test). **Left:** (a) the keys
    on the VM's coordinator service: `MAILJET_API_KEY`, `MAILJET_SECRET_KEY`, `ITSANAS_MAIL_FROM`
    (a sender Mailjet validated), then a release; (b) ✅ the setup page, phones included,
    has the code mailed and asks for it (2026-12-28, `setup/web/email.rs`, `recover-37.json`); (c) **Nicolas's decision**: does a verified address
    *replace* the invitation (open sign-up, the door to throwaway accounts), and is a recovery
    with no passphrase and no words wanted at all (only possible if the operator or Mailjet could
    open the account, against the design)?

33. 🟨 **Several coordinators, their ledger, and the countries of the copies** (Nicolas, 2026-12-25; design and
    limits in LEDGER.md). Built: `itsanas-ledger`, `itsanas-coord/src/many`, `directory/{chain,feed}.rs`,
    `itsanas_store::countries`, `itsanas country`, coordinator protocol 4; plans
    `scripts/sabotage/{ledger,many-coordinators,countries}.json`. In no release and on no machine yet.
    **Left:** LEDGER.md, "Left".

20. ⬜ **Paying for a better ratio, a market and not a bank** (Nicolas, 2026-11-24: an idea for a
    business, not to build yet). A member may pay others to provide their share of storage, and
    the project takes a small commission. Conditions, each to hold before anything is built: (a)
    no unwanted centralisation, proved; (b) a bidding system whose price follows offer and
    demand; (c) the network keeps far more capacity than data, the margin stated as a number with
    its arithmetic; (d) the Apple developer membership waits for this. First step when it is
    opened: a design with Rodin, the attacks first, and nothing public says it exists before it
    does (AGENTS.md). 2026-12-07: a door in for phone owners, once sorting (§8 26 B) is offered.

19. 🟨 **A phone in China** (asked by Nicolas, 2026-11-23; a tester in China, on a Huawei). Done in
    0.1.22: the page and the native screens speak Simplified Chinese
    (`every_language_of_the_page_says_all_the_french_one_says`, `values-zh-rCN`); the app needs no
    Google service. Left, each to be decided on the tester's report: (a) ✅ the update check falls
    back to a mirror (`red_team_a_machine_that_cannot_reach_github_updates_from_the_mirror`); ⬜ the
    web server there and `ITSANAS_MIRROR` on the signing PC are Nicolas's; (b) HarmonyOS 5 runs no
    APK (§10 0); (c) Huawei's launch manager: the tester sets ITSaNAS to manual; (d) what the
    engine itself says stays English; (e) the 24 words stay the English BIP-39 list; (f) the
    latency from China is what the test is for; (g) ✅ the censored path simulated
    (`itsanas_testkit::path`, 2026-11-24). ⬜ An obfuscated transport, if the tester's report shows
    the fixed ports or the handshake blocked.

18. 🟨 **An occasional user is never cut off by an update** (Nicolas, 2026-11-23). Done
    2026-11-23: the coordinator protocol has the peer protocol's window (`MIN_COORD_VERSION`,
    `red_team_a_newer_client_is_answered_at_the_coordinators_version`), effective once the
    coordinator runs a build with it (redeploy it before a release raises `COORD_VERSION`); a
    machine at the oldest peer version kept syncs both ways; stored formats (§8 17) and the
    release manifest's form are pinned. **Left:** a fleet scenario where one machine stays on the
    oldest supported release while the others move, and an update path that works from it. Until
    the public announcement a version may break compatibility; gate for the announcement, not for
    the next release.

17. ✅ **Pin the bytes written to disk** (2026-11-23, `red_team_what_the_store_writes_to_disk_keeps_its_bytes`).

16. ⬜ **A small database's backup in a dedicated account, and companies as hosts** (asked by
    Nicolas, 2026-11-23). First the owner's own case: itsaresume's data kept by a dedicated
    account, `itsaresume`, whose node runs beside the app on the VM. (a) The app never hands
    ITSaNAS a file mid-write: ITSaNAS's half done 2026-11-24
    (`red_team_a_file_still_being_written_is_not_taken_half_read`); the app's half stays: it
    writes its snapshot aside and renames it into the folder (`VACUUM INTO` a temporary name, then
    a rename). (b) A point in time comes back on a machine that never held it (§8 15). (c) What it
    costs: estimated, not measured on the app's data; measure on itsaresume's real database before
    choosing the interval. **Decided by Nicolas, 2026-11-24:** such an account is promised nothing
    more than any member; retention is the account's own trash rules and trace-keeping (§8 13).

15. 🟨 **Rename, and earlier versions** (asked by Nicolas, 2026-11-19). `itsanas mv`, `itsanas
    versions`, the daemon's jobs, the phone's `rename`, `versions_of`, `bring_back`, the desktop
    page (`red_team_the_page_brings_a_version_back_and_renames`), a version fetched from another
    machine or a host (`red_team_a_version_never_held_here_comes_back_from_another_machine`), and
    since 2026-11-26 the iPhone (`FileEditsTest`). **Left:** a rename that crosses an edit it did
    not see leaves both names (the edit is kept, on purpose).

14. 🟨 **Sharing, both ways, as a storage app does** (asked by Nicolas, 2026-11-16: never a public
    link to thousands). Android shares out and takes in (`ShareTest`, by hand on the S25); the
    iPhone is an "Open in" and share-sheet target (`CFBundleDocumentTypes`). **Left:** the
    iPhone's share target is compiled by CI only, run by no test (several files out at once since
    2026-12-26, `SelectTest`).

13. 🟨 **What a delete does, machine by machine** (asked by Nicolas, 2026-11-12). Each machine has
    its rules, and the account a default that a new machine follows (`itsanas_store::deletion`):
    the account's trash, at once everywhere, or from this machine only; a file another machine
    deletes at once is protected here for the days. Settings' Trash section and `itsanas trash
    mode|receive|ask|confirm|follow`; the traces of deletes kept ten days to five years or for
    ever, a year by default (`itsanas trash traces`). Proved by `tests/deletion.rs`
    (itsanas-sync), `red_team_a_delete_follows_this_machines_rules_and_the_default_keeps_it` and
    the bench's phase T. **Left:** the iPhone's trash screen changes (identity, Empty) have only
    been compiled by CI.

12. ✅ **Start at login, per account, from Settings** — archived 2026-12-23.

11. 🟨 **Files that need not stay here** (asked by Nicolas, 2026-11-10). `itsanas free PATH`,
    Settings' *Files on this machine*, the phones' Files screens (`FreeTest`), the bench's phase H
    (`red_team_a_freed_file_is_never_trashed_nor_deleted_and_comes_back`). **Left:** the release
    with real proved holders has run on no fleet.

10. **The next version, before the hand test (decided by Nicolas, 2026-11-03).** Rule: nothing tells
    a phone from another machine on the network; it runs the same loop, and only `itsanas-policy`
    decides when. In order:

    a. 🟨 **A phone hosts.** `host_until`, `host_run`, `hosting`, built; hosts between accounts
       (`Request::Hosts`) built. **Left:** not run across two real networks.
    d. 🟨 **Windows Hello and Touch ID**, optional, off by default (`setup/unlock.rs`;
       `red_team_three_accounts_at_sign_in_ask_the_system_once`). The logic is tested with
       stand-in gates; neither system's own prompt has run.
    h. 🟨 **The fleet's F row with the trash.** Built 2026-11-10, green on the fleet with 0.1.19;
       row T (2026-11-18) runs the purge. It was red every night since 2026-12-10 for want of a
       writer (the containers' agent offers no T, the laptop is off at night): the runner is one
       since 2026-12-16. **Left:** its first night.
    g. Then 8.0c, the hand test, measuring a phone plugged in and on battery (both host on Wi-Fi).

9. **Three features Nicolas chose on 2026-11-03.**

   a. 🟨 **Phone folders that sync by themselves** (issue 95; `PhoneFolder.kt`, `phone_folder.rs`).
      Several since 2026-12-02: Settings → Your files lists them, adds and stops one, and says which
      was not read whole; the line at the top of the Files screen is an option, off by default
      (Nicolas). Each has a name of its own in `Phone/`, kept when it is stopped; one that fails
      stops no other; removing the account forgets them. Android only: the iPhone's app has none.
      Since 0.1.25 a name Windows cannot hold enters under another (`path::holdable`).
      **Left:** a real phone and its gallery; `invoice.` put back there keeps its dot (untested).
      Since 2026-12-16 a second phone's `Camera` is `Camera (2)`; names chosen before stay shared.
   b. 🟨 **Writing into the virtual drive** (`crates/itsanas-drive/src/writes.rs`). **Left:** no
      real Explorer or Office session has driven it, only a script against real ProjFS on the
      laptop; it does not run in CI; Windows refuses to rename a projected folder (error 50), so
      that stays an error.
   c. 🟨 **Small residues.** **Left, on purpose:** the desktop `show_words` debt needs a native
      window per platform, which nothing here can test before a release.

8. ✅ **Removable disks** (archived 2026-12-09). Open: a real disk pulled mid-write (8.0c, by hand).

32. 🟨 **The gate before opening the network** (Nicolas, 2026-12-22: the audit found silent losses in a
    published version under 2,100 green tests, so nobody new is looked for until it holds). (a) two full
    audits in a row with no data loss and no serious security flaw (those of 2026-12-22 and 2026-12-26 found
    some, fixed: `audit-2.json`, `audit-2b.json`; the count starts at the next); (b) ✅ an ageing test (`daemon/ageing`, the year by hand before a release):
    eleven defects fixed, and a machine restored in the middle of it since 2026-12-23
    (`whole-restore.json`: one session reads whole logs, nothing applied before); (c) thirty days of
    the real fleet with that comparison (built 2026-12-26: `agreement.rs`, daily, in `status` and on the page), on accounts kept for their age and never reset, made with old releases, on the permanent machines and one that comes
    and goes; (d) a whole restore from nothing by somebody else than the owner. New features wait behind.

31. 🟨 **Room between accounts** (ECONOMICS §6b; `itsanas room`, Settings, `/api/rooms`). Built
    2026-12-22: `itsanas_store::rooms`, `itsanas_node::rooms`, `ClaimBook::give`, `Request::RoomGiven`
    (protocol 15), plan `scripts/sabotage/rooms.json`. A price in test credits is counted and shown
    (`rooms/meter.rs`), nothing more: each side counts for itself since 2026-12-24, the account no more
    than the host proves, and twelve months stay readable. It is the first brick of §8 20, after Rodin: no order book, no
    payout per month (a payout costs more than a host earns), one seller first. **Left:** two real
    accounts; a reserve for the room given; a choice in the setup page of a phone with no other machine.

## 9. Known gaps, deliberately open

- **Left open by the ageing work of 2026-12-22:** in a fleet that mixes 0.1.31 and later, a delete of a
  conflict's winner can leave the other version's copy on the 0.1.31 machines alone (nothing lost; it
  goes with the upgrade of the last one), and two edits alike beside a third give other copies there; a
  file only listed here, deleted for good elsewhere and collected, is renamed to a name with no content.
- **Left open by the whole restore of 2026-12-23:** a peer that says a log is longer than it is, then
  hangs up, holds what came of it for an hour at most each time it brings a new segment of it; a rename
  whose device never comes back keeps the version it knew.
- **Left open on a poor network (2026-12-23):** rounds dial one machine after another, those that
  answer first since 2026-12-26; one that takes the connection and says nothing still holds the folder 15 s.
- **Left open by the work on idle reads of 2026-12-23** (DESIGN "What an idle daemon costs"): a start walks
  the index for each machine that differs; a machine that released chunks reads each peer's records at each
  session; a change to who holds what has all copies counted again (50 MB at 40 000 chunks): a long upload.
- **Left open by the second audit (2026-12-26):** machines letting go of one file one after the
  other can leave one copy, not two; a name freed here, deleted and written anew while off, stays freed.
  With the passphrase sealed, a program that writes in the home can still have a folder shared, or an invitation made or ended, through the desk: it reads and deletes
  no file of the account, and asking who is there each time would stop the daemon (red team of 0.1.36).
- **Left open by the red teams of 0.1.34:** in a folder shared by two accounts, a delete made by a machine
  whose clock is late can come back, the file being newer than it: nothing is lost, and it is deleted again.
- **Left open by the update work of 2026-12-23:** a machine on 0.1.26 or older cannot read a release's
  file names (0.1.27) and reinstalls once by hand; a phone hears of a version only when its app is
  opened; a Windows or Linux icon older than 0.1.32 shows the new menu from the next login.
- **Left open by the red teams of 2026-12-22:** a replay holds every
  entry of the logs opened (144 MB for 20,000 segments, ROADMAP M11); an account whose listing is over 64 MB is
  walked again at each question; the number of days of a computer's own trash is plain text in the home.

The gaps fixed since are in [HANDOVER-ARCHIVE.md](HANDOVER-ARCHIVE.md), "Moved from HANDOVER.md
on 2026-11-27".

- **Left open by the 2026-12-09 red team of the battery reserve:** a loop started above it hosts
  until the next tick (60 s with the service, the 9-minute window from the worker). The edge holds
  `POWER_HYSTERESIS` points since 2026-12-18.
- **Left open by the 2026-12-08 red team of the IPv4-proof park:** a dual-stack server whose route to
  the coordinator publishes IPv6 stays parked (publishing its public IPv4 too would end that, a
  presence change); the outside-caller count never resets, so a forward that moves away later leaves
  a node unparked until it restarts.
- **Left open by the 2026-11-27 red team**, each with its reason: the device proof is not bound
  to a role in its signed domain (a listener echoing the caller's own proof is refused by
  checking the device id instead; binding the role changes the wire and needs a version step);
  the virtual drive checks that a file is not a link, then copies it, so a file swapped for a
  link between the two is still followed; a machine restored from a backup holding a log segment
  over a frame keeps that old end of the chain (2026-12-17); the Unix-only tests of owner-only
  modes (node home and keystore, recovery words) run in CI only.
- **A name Windows cannot hold** is refused on a Windows folder since 2026-11-23, with the file
  kept in the account; the virtual drive leaves it out of its listing and says how many.
- **Tail truncation** is caught since 2026-11-18 (`Presence::head`). Not covered: a machine that
  never read a presence of the device (no coordinator and no sibling met); the length a presence
  carries is at most an hour old.
- **Usage is self-reported.** A member who under-reports gains entitlement they
  have not earned. Verifiable usage needs hosts to report what they hold.
- **Storage challenges prove possession at a moment**, not continuously, and a
  host that fetches from another replica just in time passes.
- **No bandwidth accounting.** 10 TB on a 1 Mbit uplink is worth far less than
  the number says. Deferred because measuring it badly punishes people for their
  ISP.
- **The self-update's scratch directory is beside the program**
  (`update.rs`, `SCRATCH`), so the final rename stays on one disk. With a
  `--prefix` the daemon's account cannot write (`/usr/local`), the install
  fails there; the daily check no longer does (2026-11-16: its manifests
  fall back to a private directory with a random name,
  `red_team_a_program_beside_which_nothing_can_be_written_still_hears_of_a_release`),
  and since 2026-11-17 `updates = auto` there tells the release as `notify`
  does instead of failing every day, and `itsanas update` says to run it as
  the account that installed it
  (`red_team_an_auto_update_where_the_program_cannot_be_replaced_is_told_not_failed`).
- **A store now knows which /24 each known host was last seen from** (§8
  7c, `device_network`). A prefix, never an address, for known devices only,
  removed when a device is forgotten; never on the wire or at the
  coordinator. Still, a copied store says which networks a member's hosts
  live on.
- 🟨 **A withdrawn device keeps its old claim.** Revocation reaches a node only
  when it sees the revoked claim (a session, a host, the coordinator). Since
  2026-11-17 the machine that withdraws keeps the revoked claim and hands it to
  its siblings with the others (`Node::withdrawn_here`, `Request::Claims`), and a
  host keeps it over the old live claim the withdrawn machine still presents
  (`red_team_a_withdrawal_reaches_a_machine_that_reads_no_coordinator`). Left: a
  machine of the account that meets none of its siblings after the withdrawal,
  and no coordinator, still admits it. A host of another account learns it from
  any machine of the account that introduces itself there (`Node::withdrawals`,
  `ClaimBook::withdrawn`,
  `red_team_a_host_of_another_account_learns_a_withdrawal_from_a_sibling`).
- **Sharing between accounts is by folder** (0.1.32, `docs/SHARED-FOLDERS.md`): a single file, or
  somebody without an account, is not covered.
- **No post-quantum key exchange on the wire.** The TLS sessions use rustls's *ring* provider,
  deprecated in rustls 0.23.48 because *ring* has no hybrid ML-KEM exchange; the provider that
  has it, aws-lc-rs, needs cmake and a C toolchain on every cross target (Pi, Android, iOS).
  Kept with `#[allow(deprecated)]` in `itsanas-tls/src/session.rs` until that trade is weighed.

## 10. Open, waiting on Nicolas

Resolved items keep their number and one line; their full text is in
[HANDOVER-ARCHIVE.md](HANDOVER-ARCHIVE.md), "Moved from HANDOVER.md on 2026-11-27".

0. **Which HarmonyOS the tester in China runs** (Rodin, 2026-11-24). 4.x runs the APK; 5
   ("NEXT") runs none, and then nothing of §8 19 reaches them. Ask before more work for them.
1. **Who joins next.** The network has one person. Every economic and
   adversarial property above is untested against someone else's machine.
2. **An Android release key.** It must be generated and kept by Nicolas, never
   committed; the APK cannot be upgraded in place across a key change.
3. **How the bargain is enforced**: bilateral ledgers between hosts, or the
   coordinator computing standings. ECONOMICS.md argues for the first.
   **Decided 2026-10-05 (Nicolas):** bilateral, essentially, with occasional
   checks against the coordinator so the ledgers cannot drift unseen.
   Nothing built; what an "occasional check" compares, and how often, is the
   first design question of the session that builds ECONOMICS §3.
5. 🟨 **`install/macos.sh`** ran on a partner's Mac (2026-10-05); the fresh-Mac path is archived 2026-12-10.
6.–9. ✅ `main` protected; device roster, re-stamping, keyed chunking built; archived.
11. **Skip the push-to-`main` run when the merged tree was already tested**
   (§8 6c). Halves the cost of a merge; loses the second full run that catches
   environment breaks the same day rather than at the nightly. **Skip** or
   **keep**.

13. **Run the expensive tests on Windows and macOS too** (2026-10-06, from
   #243's review). `slow-tests` is `runs-on: ubuntu-latest`, so the
   `#[ignore]`d tests -- now including the three that run the daemon loop,
   whose main client is the Windows tray -- never run on Windows or macOS
   in CI. `ci.yml` is Nicolas's to change. The block, replacing the job's
   first two lines; the check is then named per OS, so a required
   "Expensive tests" in branch protection must be renamed with it:

   ```yaml
     slow-tests:
       name: Expensive tests (${{ matrix.os }})
       runs-on: ${{ matrix.os }}
       strategy:
         fail-fast: false
         matrix:
           os: [ubuntu-latest, windows-latest, macos-latest]
   ```

   Cost: the three release builds, about twice the job's minutes on macOS.
   **Add** or **keep Linux only**.

## 11. Working style Nicolas expects

- Blunt assessments. Say "you are wrong here" and then show why.
- Tests must state what they would catch. A test whose failure message does not
  name a consequence is a bad test.
- Comments explain *why*, never *what*.
- Keep docs synchronised in the same commit.
- Decide alone and proceed; flag the decision rather than asking permission for
  routine calls.
- Code for a Raspberry Pi and an unreliable network: bounded memory, no
  assumption that any machine is up.

An adversarial audit persona (`anthropic-skills:rodin`, French, blunt) has been
used on this project repeatedly and found real gaps every time. It is still
worth running after a substantial milestone -- **and it has a stopping rule,
because it did not and that cost months.**

### The stopping rule

**"The last pass found nothing" is not a condition for starting the fleet
tests, and must never be used as one.** An adversarial pass over a corpus this
size always finds something; the rate is a function of how hard somebody looks,
not of how good the software is. A share of each pass's findings is prose the
previous pass wrote, so the loop partly feeds itself.

Therefore:

1. **The exit criterion is `docs/MVP.md` A-M and O, and the verdict rule of
   §4.** Nothing else. Not "stable", not "no open findings". O joined it on
   2026-09-18 at Nicolas's instruction: four machines in one house cannot
   produce a decent testing run, and every other test can pass while the thing
   is a LAN product.
2. **While §8 item 0 is open, do not open a new audit pass on code that the
   fleet tests have never exercised.** Audit what a step changed, as §5 of the
   working loop requires, and stop there.
3. **A finding that is not a product defect is not a finding.** A stale
   sentence, a drifted unit, a message that could be clearer: fix it silently
   in the step that touches it and do not report it as a gap.
4. **Findings about code the tests have not reached go to `ROADMAP.md` "Known
   ceilings", not into the current step.** They are real; they are not now.

The cost of getting this wrong is not wasted effort, it is the appearance of
regression: every pass ends with a list, so the project looks like it is going
backwards while it is going forwards.
