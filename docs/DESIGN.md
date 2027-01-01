# Design Notes

Why each mechanism is the way it is, and what was rejected. Structural overview
lives in [ARCHITECTURE.md](ARCHITECTURE.md); this document is the reasoning. The
one set of decisions kept out of here is the economic contract — what a member
gives, gets, and loses — which has its own document, [ECONOMICS.md](ECONOMICS.md),
because it is the part a member has to understand before joining.

---

## 1. Identity

### One master secret, everything derived

A user is 32 random bytes. Every other key descends from them through BLAKE3
`derive_key` under a hardcoded, versioned context string:

```
master secret (32 bytes)
  ├── "itsanas v1 user master signing key"     → Ed25519 → user id
  ├── "itsanas v1 user master agreement key"   → X25519
  ├── "itsanas v1 user chunk data key"         → chunk sealing root
  ├── "itsanas v1 user chunk id blinding key"  → address blinding
  ├── "itsanas v1 user oplog object key"       → log segment sealing root
  ├── "itsanas v1 user trash record key"       → proof of a line of a machine's trash record
  └── "itsanas v1 user filler key"             → random bytes in room not used yet
```

**Why derive rather than generate independently:** recovery. A user who loses
every device must reconstruct their complete key material from one portable
artefact. Independent random keys would need a key *backup*; derived keys need
only the seed.

**Why versioned contexts:** a future v2 schedule must derive entirely different
keys rather than silently reinterpreting v1 material. Enforced by
`kdf::tests::context_strings_carry_a_version`.

### Device keys sit outside the tree

Device keys are generated locally and certified by the master key, deliberately
*not* derived from it.

**Why:** revocation granularity. If a device key were derived from the master
secret, a lost laptop would carry a key the user cannot change without rotating
their whole identity — new user id, re-encrypt everything, re-register. With
independent device keys, withdrawing a laptop is one signed claim, final for
that device id (`red_team_a_machine_holding_the_master_key_cannot_bring_a_withdrawn_device_back`).

**What it does not buy, which this paragraph used to imply.** Every node's
keystore holds the master secret as well as its device seed, because a node
signs claims and derives every chunk key. A *stolen* laptop whose passphrase is
also known — a daemon reads it from a file — is therefore the whole account:
the thief reads everything and can enrol a new device. Withdrawal stops the
coordinator handing the old machine out, and since 2026-10-05 hosts storing
for it: a host asks the coordinator before storing for another account's
device (`Request::Standing`), so the machine's own freshly signed claim is not
believed. It does not undo the rest. The answer is a
new account, and identity rotation is not built.

**And finality has a price.** The same thief can withdraw the owner's
legitimate devices, and a withdrawal cannot be answered: each machine it hit
removes its node directory, logs in again and re-downloads its share. Chosen
because a device that stays out is a loud, recoverable failure and a stolen
device that re-enrols is a silent one — a trade, not a pure gain.

### Recovery phrase: 24 words, not 12

24 words carries 256 bits of entropy, matching the master secret exactly. No
stretching, no truncation. A 12-word phrase is explicitly rejected — see
`identity::tests::short_phrases_are_rejected` — because silently accepting one
would halve key strength without the user noticing.

### Recovery must be verified, not assumed

A property test surfaced a limitation worth writing down.

BIP-39 gives a 24-word phrase only an **8-bit checksum**. Roughly one word
transposition in 256 therefore passes the checksum and decodes cleanly to a
*completely different* valid master secret. This is inherent to BIP-39 and
cannot be fixed in the crypto layer.

The failure mode is nasty precisely because it is quiet: a user restores with a
typo, lands on a valid empty account, and concludes their data is gone.

**Required mitigation at the CLI layer**, tracked as an M7 exit criterion:

1. After accepting a recovery phrase, display the derived user id.
2. Look up the username in the account directory and compare.
3. On mismatch, refuse to proceed and say the phrase is wrong — never silently
   create or open a different account.

Documented by
`a_mistyped_recovery_phrase_never_reconstructs_the_original_identity`.

---

## 2. Sealing

### Two modes, and why both are needed

**Deterministic** (chunks): key and nonce both derived from the chunk id, which
is itself a hash of the plaintext. Re-sealing identical content yields identical
bytes.

Safe despite the fixed nonce because the key is unique per plaintext: one key is
never used for two different messages, which is the actual requirement. Two
things fall out of it:

- **Deduplication.** Identical content stored twice occupies one chunk.
- **Remote audit without a second copy.** An owner can re-derive exactly the
  bytes a host should be holding, and challenge it, without keeping the
  ciphertext locally. Non-deterministic sealing would force the owner to store
  every chunk twice — once as plaintext, once as ciphertext — to audit anything.

**Randomised** (log segments, manifests): fresh 24-byte nonce each time, since
these are new objects rather than content-addressed ones.

### Everything is bound into the associated data

```
aad = version ‖ len(purpose) ‖ purpose ‖ owner_id ‖ len(address) ‖ address
```

Each field closes a substitution attack:

| Field | Attack it prevents |
| --- | --- |
| `version` | Rolling a v2 object back to v1 parsing |
| `purpose` | Serving a chunk where a log segment is expected |
| `owner_id` | Attributing an object to the wrong user |
| `address` | Serving chunk A's bytes when asked for chunk B — stale or swapped content |

Every variable-length field is length-prefixed. Without it, `("ab", "c")` and
`("a", "bc")` encode identically and the binding can be bypassed by shifting a
field boundary. Checked by `seal::tests::associated_data_encoding_is_unambiguous`.

### XChaCha20-Poly1305, not AES-GCM

- The Raspberry Pi 4B+ has no AES hardware acceleration; ChaCha20 is fast in
  software on ARM, AES is not.
- The 192-bit extended nonce removes any nonce-collision anxiety in the
  randomised mode.
- AES-GCM fails catastrophically on nonce reuse and has awkward length limits.

---

## 3. Blinded addressing

```
chunk_id = BLAKE3_keyed(user.blinding_key, BLAKE3(plaintext))
```

The naive choice — addressing chunks by their plaintext hash — enables global
deduplication and is used by several backup tools. It is wrong here.

**What it would leak:** a host holding a candidate file could hash it and check
whether that address exists in its store, confirming a specific user holds a
specific file. It would also reveal that two users hold identical content.

Blinding with a per-user secret keeps deduplication *within* a user, which is
where most of the benefit is anyway, while making the address meaningless to
anyone else.

**The cost, stated honestly:** no cross-user deduplication. Three users storing
the same 1 GiB film consume 3 GiB. That is the price of the confidentiality
property, and it is the right trade for this system.

Verified on real corpus data by
`the_shared_document_gets_a_different_address_for_every_user`, using a file all
three fixture users hold byte-identically.

**What blinded addressing hides, and what it does not.** It hides the content
hash: a host cannot confirm a candidate file from an address, nor see that two
accounts hold the same bytes. It does not hide where the cuts fall, and
content-defined cuts are a function of the bytes, so the sequence of chunk
sizes identifies a known file to a host holding a copy.

**Keyed chunking hides that.** The cut is the provably secure Chk-PHTE of
Truong, Merz, Scarlata, Gunther and Paterson ("Breaking and Fixing
Content-Defined Chunking", CCS 2025, ePrint 2025/558): a rolling polynomial
hash over a 64-byte window at a secret point of GF(2^61-1) (a universal hash,
collisions at most 63/2^61), then SipHash-2-4 (a PRF) under a second secret key, cut where
the masked bits are zero; FastCDC's two masks and minimum, average and maximum
sizes are kept. Both keys derive from the account's master secret. A secret
gear table was rejected: the paper recovers those from known plaintext. What
it still shows a host: equal chunks stay equal (deduplication needs it), the
total length of a file, and the old public cut of any file not yet rewritten.
The PRF is SipHash and not AES because AES without hardware instructions (a Pi 4 has none) ran 16 MB/s against 180 with AES-NI, and every device of an account must use one PRF; the paper's proof holds for any PRF. Cost, measured: about 75 MB/s keyed (65 MB/s with sealing) instead of 1.9 GB/s, with or without AES instructions; test
`red_team_a_host_cannot_recognise_a_file_by_its_chunk_sizes`.

---

## 4. Live sync across offline devices

### The problem

Syncthing-style live sync assumes peers can read the data they relay. Here they
cannot. And the devices that *can* read it — the user's own machines — are
exactly the ones that are frequently offline.

### Rejected: direct device-to-device sync only

Simplest design, and it fails the core requirement. If Alice's laptop and her Pi
are never online simultaneously, they never converge. For a laptop that sleeps
and a Pi that reboots, "never simultaneously" is the normal case.

### Rejected: a trusted always-on relay

Would work, but reintroduces a machine that must be trusted with ordering and
availability, and becomes a single point of failure. The whole point is to not
need one.

### Chosen: encrypted operation log replicated to blind hosts

Each device appends to its own log; entries batch into sealed, signed segments;
segments replicate to blind hosts exactly like chunks. Hosts order them by
signed `(device_id, sequence)` without reading a field.

```
t0   Pi writes report.pdf  ─────► seals chunks + log segment
t1   Pi pushes both to Alice's laptop and Carol's VM
t2   Pi powers off
t3   Laptop wakes, sees Pi's head advanced, pulls the segment from Carol's VM,
     replays it, fetches chunks, materialises the file
```

The blind hosts acted as a store-and-forward relay for data they cannot read.
The Pi never had to be online at the same time as the laptop.

A disk put back to an older image holds a log shorter than the one it signed, and
one segment sealed there would fork it. So a program started on a machine that
met nobody for a week, as such a disk says of itself, seals nothing before
another machine compared its copy of the log. What is written
meanwhile is in the index, and is numbered after the part that comes back; a
newer version of the same file stays beside, as below. It waits a day where
nobody is met, counted over restarts, an hour past the first machine that has
none of the log, and at most three days on a disk seen to have been put back. Two
disks that both go on sealing under one key fork, and the second is stopped.

Such a file counts as only here, whoever holds its pieces. A cold copy
(`backup export`) carries what waits in a list of its own, sealed for the
account and in no device's log; the machine it is restored on says it again in
its own. A version that does not know the list restores the last sealed state,
whose pieces are kept until nothing waits.

### Conflicts: materialise, never resolve

Version vectors (`device_id → counter`) detect concurrency. Concurrent edits
produce siblings:

```
report.pdf
report.conflict-a3f21c8d0e91-7.pdf
```

The sibling is named after the **device id and sequence number** of the losing
version, not after a timestamp. This changed during implementation, for the same
reason the ordering does not use clocks: every device has to derive the sibling
path identically and independently, and the devices disagree about the time.
Device id plus sequence is already unique, and every device sees the same value.

Which version keeps the original path is decided by a total order on
`(device_id, sequence)` — highest wins. The rule is arbitrary but it must be
*deterministic*: if two devices disagreed about who won, each would write its own
winner to `report.pdf` and they would overwrite each other forever instead of
converging.

No log names a sibling at first: each device works it out. The next edit or
delete of the file, made by a device that saw both versions, comes after both,
and names the sibling in its log: from then on it is a file like any other, and
the losing version never contests the name again.

**Why not last-writer-wins:** it requires trusting clocks across machines, and
it silently destroys work. A user who loses an afternoon's edits to a clock skew
will not trust the system again. Siblings are ugly and obvious, which is the
correct trade for a storage system.

Deletes are tombstones with version vectors, garbage-collected only after a
retention window, so a delete racing an edit cannot destroy the edit.

---

## 5. Placement

### Rendezvous hashing, not consistent hashing

```
slots(node)        = clamp(pledge / smallest pledge in the swarm, 1, 64)
score(node, chunk) = max over its slots of BLAKE3(node ‖ slot ‖ owner ‖ chunk)
replicas           = top R nodes by score
```

Rendezvous hashing wins here on three counts:

- **No ring state.** Consistent hashing needs an agreed ring with virtual nodes;
  rendezvous needs only the node set, which the coordinator already publishes
  signed. Fewer things to agree on, fewer things to attack.
- **Correct weighting.** Capacity weights are exact, not approximated by virtual
  node counts. A member pledging 4 TB should receive proportionally more than
  one pledging 500 GB.
- **Minimal disruption, provably.** Removing a node moves only that node's
  chunks. Nothing else reshuffles.

### Rejected: the textbook weighted formula

This document originally specified `weight / -ln(uniform_hash(…))`. That is
correct mathematics and a latent data-loss bug. `f64::ln` is the platform's
libm: two machines can differ in the last unit in the last place, and when two
candidates land that close the Pi and the laptop disagree about where a chunk
lives — silently, permanently, with no error raised and no way to notice except
by losing data.

Integer slots give the same proportionality with no floating point anywhere: a
node holds slots in proportion to its pledge, its score is the highest hash
across them, and the chance of holding the swarm's highest hash is exactly its
share of the slots. Slots are capped at 64 so one enormous member cannot become
a single point of concentration.

### Critical mass: when spreading helps, and when it destroys copies

Two goals pull against each other, and which one wins depends on how big the
network is.

**Durability** wants copies: every chunk on several machines, so losing one
costs nothing. **Confidentiality and scale** want spread: no single machine
holding a whole account. A complete holder is one broken cipher away from
reading it — and if the unit of hosting is "a whole account", then somebody
offering four terabytes needs peers who can each take four terabytes, which
makes the largest contributor the hardest to serve and breaks the economics of
offering storage to earn storage precisely at the top.

On a small network you cannot have both. With two peers and a target of two
copies, every chunk must go to both, so both hold everything. That is not a
failure to be fixed. It is the only correct answer available, and spreading
anyway would give each chunk one holder instead of two — a privacy preference
turned into data loss, on the networks least able to afford it.

So spreading is **off below a threshold and on above it**, and the threshold is
derived rather than chosen. Let `copies` be the holders each chunk needs and
`share` the largest fraction of one account any single holder should end up
with. Each chunk goes to `copies` of the `candidates` holders, so a holder
receives `copies / candidates` on average, and keeping that within `share`
needs:

```text
candidates >= copies / share
```

With three copies and a third as the most one holder should have, that is
**nine candidate holders**. `itsanas_placement::spreading` computes it, and
`itsanas status` reports which side of it a node is on.

**A count of machines is not the whole condition.** Nine peers offering a
gigabyte each are nine peers; they cannot hold four terabytes three times over,
and a threshold expressed in machines says "on" while the data has nowhere to
go. So the capacity is checked too:

```text
offered >= stored * copies
```

This half matters most for the economics. Whoever offers the network the most
storage has the most of their own to place, and is therefore the hardest to
serve — which is exactly where "offer storage to earn storage" has to keep
working, or the scheme rewards only the small. A node does not yet know its
peers' pledges: the coordinator holds them and nothing asks, so the capacity
answer today is *unknown*, and unknown blocks rather than passes. An unknown
treated as a pass is how a check comes to bless the one case it was written for.

**`share` is a choice, not a derivation.** A third rather than a half, because
two holders with half each are two people who between them have everything
twice. There is no discontinuity in the security at a third: the number is
picked and the count follows from it. Presenting nine as *derived* without
saying that would dress an arbitrary figure in a division.

The bare minimum for "nobody holds everything" is `copies + 1` — with exactly
`copies` candidates every chunk must go to all of them. That bound is not used,
because at four candidates and three copies each holder still has three
quarters of the account, which is a complete copy in every sense except the
arithmetic.

**This is a switch that must not be thrown early.** The dangerous direction is
switching spreading on below the threshold, and a rule that lives in somebody's
head gets switched on by somebody else — which is why it is a module with a
test that walks every count below the threshold and asserts the answer is off.

### Copies are not reachable copies

A count of holders says nothing about how many can be reached now. Two holders
online a tenth of the time give 0.2 reachable copies on average; having two
reachable with any confidence at that availability needs on the order of thirty
holders. The target has to be solved from measured availability — the tail of
`Binomial(n, a)` — not written down as a constant, and
`REPLICATION_TARGET = 3` is a placeholder that suits a household of always-on
machines and is wrongly reassuring anywhere else.

Independence is the harder half. Thirty holders in one timezone, on one ISP or
on one power grid are not thirty independent chances: they go dark together,
and a binomial computed as though they were independent overstates availability
exactly when it matters. `docs/ROADMAP.md` carries the three steps this needs.

Determinism across architectures is not a nicety here. It is the property that
lets placement work with no agreement protocol at all.

### Where a replica actually is: recorded, not derived

Rendezvous hashing answers "where *should* this chunk go". It does not answer
"where *is* it", and the original design closed that gap with a
coordinator-published node set that every peer agreed on — which is a consensus
protocol wearing a different hat. See §8.

The answer is that the owner writes it down. A `HOLDERS` table in the store maps
each chunk to the devices known to hold it, keyed `chunk_id || device_id` so that
every holder of one chunk is one contiguous range.

Two decisions inside it are worth stating because both are easy to get wrong:

**It is filled from what a peer says it does *not* need.** A push round already
asks the peer which chunks are missing, in order to decide what to send.
Everything the peer did not ask for, it already has — so that same answer is
recorded. The ledger therefore converges on every round rather than only growing
when this node uploads something, and a device restored from its recovery phrase
learns where its data lives by asking instead of re-uploading its whole store to
find out.

**A replication target counts this device.** A target of three asks for two
remote holders, because the copy on this disk is the third. The alternative — an
implicit `+1` at each call site — is the unwritten rule that produces a repair
loop quietly keeping two copies while reporting three, wrong in a direction
nothing reports until two machines die instead of three. It is pinned by
`a_target_counts_this_device_so_three_asks_for_two_elsewhere`.

**What a record means:** this device sent the chunk, and that device said it
accepted it. Evidence, not proof. A host that accepted and then deleted still
has a record until a storage challenge fails. That is the honest position, and
it is why challenges exist — without a ledger there is nothing to challenge,
because nothing knows who to ask.

**And a challenge is only worth the host's inability to guess it.** The ledger
is therefore sampled at random: each round draws fresh cursors and asks about
whatever record sits at or after each one, so what was asked this round says
nothing about what will be asked next. The first version worked through the
least recently confirmed records instead, which sounds better and was much
worse: a push round re-stamps a whole batch of records from one clock reading,
so the timestamps within a batch were equal and the sort fell through to its
tie-break, the chunk id. The same sixteen lowest ids, every round, for ever —
a host could keep sixteen chunks out of fourteen million and never be caught by
anything in this system. Under random sampling a host keeping a fraction `f`
survives a round of `n` questions with probability `f` to the `n`, which is the
property the ordered version did not have at any fraction. The ledger's second
key ordering is what makes the draw a seek rather than a scan; see
`holders.rs`.

### Anchors: replaced by a measured miss probability

Replication buys durability. It does not buy availability, and conflating the
two produces absurd numbers: with a replica online a quarter of the time,
reaching 99 % availability needs `ln(0.01) / ln(0.75)` ≈ **16 replicas**.

The decision is to buy them separately: copies for durability — a switched-off
laptop still holds the bytes — and enough reachable copies for availability.
The first version of that decision was a single *anchor*, a node above 90 %
availability, fed by a number the coordinator publishes. It is not what was
built, for the reason in the constraint below.

**Built, behind `placement = measured`; the default, `everyone`, is unchanged.**
Each device measures the others itself, from its own sessions, on its own
clock: a ring of the last 672 hours (28 days) per device, counting an hour only
if this node tried to reach it or it reached this node, and giving a figure only
after 7 days known and 24 hours attempted
(`hours_this_node_did_not_try_are_not_counted_against_a_device`,
`a_figure_needs_a_week_and_a_day_of_attempts`). A chunk is satisfied when it is

- *durable*: proven copies in at least two other households (accounts, merged
  when this node saw them from one network), one seen within
  `LIVE_FOR`; every device of unknown account is one account
  (`red_team_two_throwaway_devices_of_unknown_accounts_are_one_account`), and a
  holder that never passed this node's audit counts for nothing
  (`red_team_an_unproven_holder_satisfies_nothing`);
- *available*: the probability that none of its holders is reachable is at most
  1 % (10 000 ppm), the owner's other devices counting as one unit and never for
  durability (`own_devices_count_as_one_unit_and_never_for_durability`),
  holders that go dark together counting for less than independent ones
  (`correlated_hosts_need_more_copies_than_independent_ones_with_the_same_averages`),
  holders this node saw lately from one network (an IPv4 /24, an IPv6 /48;
  never an overlay, a loopback or a relayed session) counting as one unit
  worth their best member
  (`red_team_two_holders_behind_one_router_count_as_one_for_availability`),
  and an unknown availability counting as unreachable
  (`unknown_availability_counts_as_unreachable`);

and the search stops at 12 remote copies (`the_cap_stops_the_search`). There is
no threshold that makes a node an anchor: an always-on host lowers the miss
probability more than a laptop does, and a network without one is asked for more
copies, to the cap. All of it is integer arithmetic; the float guard scans every
module (`the_float_guard_lists_every_module_of_the_crate`).

The constraint, in its sharper form: **availability anyone else reports never
reaches placement; what this device measured does.** Placement does not read the
coordinator's `AvailabilityRecord`, and the roster is built from this device's
rings, its audits and the accounts its host table confirms
(`red_team_placement_reads_only_confirmed_claims_as_accounts`). Neither
`itsanas-net`, where the roster is built, nor `itsanas-placement` can name a
coordinator type: `red_team_no_coordinator_crate_can_reach_the_roster_builder`
fails if either pulls in `itsanas-coord` or `itsanas-coordinator`. [ECONOMICS.md](ECONOMICS.md) §3 carries the
argument.

### Owner affinity

A user's own devices always rank as preferred replicas. This is what makes
reading your own data independent of anyone else being online, and it means the
system degrades to "a slightly odd local folder" rather than to "unavailable"
when the swarm is quiet.

### Application mode: privileged hosts

Application mode (`itsanas app on`, peer protocol 13) is for a machine that
backs up a program's data. Each session it asks its peer whether it runs in the
mode too (`Request::AppMode`); the ones that do, and that are machines of the
account or hold some of its data, are its privileged hosts: dialled right after
the account's own machines in every round, and alone in a light round every
minute (or the chosen interval, if shorter) and two seconds after a change. The
others are dialled at the interval as before, so the cost of a minute stays
between the machines that asked for it.

### The round pace, chosen per machine

Settings has one slider for how often this machine syncs, on every platform:
auto, 1 day, 12 h, 6 h, 2 h, 1 h, 30 min, 15 min, 10 min, 5 min, 3 min, 2 min,
1 min, and, in application mode only, 30 s and live. The steps are one table in
Rust (`control::STEPS`), served to the page by `/api/state`; the choice goes
into the machine's control file (`interval`, and `live 1`, which an older daemon
skips), as `itsanas interval` writes it, which refuses 30 s and live outside
application mode and says why. A minute is the floor without the mode, 30 s with
it while the mode is in force -- set in the file is not enough
(`PLAIN_MIN`, `MIN_INTERVAL`,
`red_team_half_a_minute_only_while_application_mode_is_in_force`). Live is a light round every 10 s (`APP_LIVE`)
and a full round every 30 s while application mode is in force -- on, syncing in
full, not paused -- and a minute otherwise
(`live_lights_app_peers_every_ten_seconds`).

The policy takes the choice as `Settings::every`: it sets the pace of a
backgrounded phone and of a service on a free link, and never beats a guard: on
a metered link the background stays once a day, a low battery too, else every
two hours at least (`LOW_BATTERY`), and somebody watching is never slowed
(`red_team_a_chosen_interval_never_beats_the_metered_once_a_day`,
`red_team_a_chosen_interval_never_beats_a_low_battery`,
`red_team_a_low_battery_on_a_metered_link_checks_once_a_day`). The same guard
holds a loop that reads the choice itself (`itsanas_policy::guard`,
`Steering::hold_at`): `itsanas daemon --metered` rounds once a day whatever the
slider says, and a phone hosting on battery or within a metered allowance at
its hosting pace, which only charging on Wi-Fi gives up to the choice
(`red_team_a_chosen_pace_never_beats_the_guards_floor`,
`red_team_a_metered_daemon_holds_a_choice_to_once_a_day`,
`red_team_a_chosen_pace_never_beats_hosting_on_battery`). A file a phone's
folders bring in while it hosts goes out in a round seconds later, not at that
pace (`red_team_a_file_written_while_hosting_goes_out_in_a_round_soon`). Auto is a quarter of an
hour in the background (`BACKGROUND_FREE`). A phone reads its control file into
its plan (`the_phone_plan_reads_the_machine_s_interval`); its background job runs
a round only when the pace says one is due, stamps it only when it ran, and
takes a last round dated ahead (the clock set back) as due
(`a_round_stamped_in_the_future_is_due_now`); a pace under fifteen minutes,
below what `WorkManager` wakes, holds while the app is open.

### A phone with its app closed

No foreground service, and no notification but while a sending the person asked
for runs (since 0.1.29): Android freezes an app
soon after it is left, and only a job of the system lets it work. On the screen
`Front.kt` runs the loop; off it, `Passes.kt` runs one pass at a time, and
`Background.kt` says when:

| Pass | Asked by | What it may do |
| --- | --- | --- |
| now | the app is left, the phone starts, the app is updated, the alarm finds no pass for 45 min | what the person began goes on under this job; folders, a round if due, hosting |
| periodic | `WorkManager`, every 15 min or so | nothing beside another pass; folders and a round if due, hosting |
| photo | the phone's library changed | the folders, and a round at once when something came in, whatever the pace on a free link; at most every 5 min on the charger, 15 min on battery |
| next | a pass cut short, or hosting on the charger | goes on from there; six in a row at most on battery |
| send now | the person taps "Send now" beside what is left (Files) | Android 14 and later: a transfer job the person started (`SendNow.kt`, `BackupJob`), past the ten minutes, folders then a round while files leave; no hosting; a quiet notification while it runs, gone with it. Before 14, a `now` pass |

The `now` pass, and a `photo` pass with no wait left, are expedited on Android 12
and later (`OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST`): the system runs
them first while the app's quota lasts. Never a `next` pass, which would spend it,
nor a delayed one, which WorkManager refuses. The passes, the screen's rounds and
"Send now" take one turn (`Passes.exclusive`): a pass that finds "Send now"
holding it is `busy`. A transfer the person stops from the phone's task manager
stays stopped, and what it left is owed to the next pass; one the system stops
comes back. WorkManager takes the job numbers below a million (`ItsanasApp`),
so none of its jobs replaces the transfer.

A job has ten minutes, so a pass begins no file after four, gives its round what
is left (`Native.sync`'s limit, `cut` in the answer), and what it leaves is owed
(`PhoneFolder.owe`). Hosting lasts the whole pass on the charger, and three
minutes every `HOSTING_ON_BATTERY` on battery. A file that changes while it is
copied is left for the next pass. The alarm runs every two hours, in Doze too;
nothing runs an app the person or the phone has stopped by force.

An account the person closed is opened by none of it. One locked by a
fingerprint alone has no passphrase the background can read: once the process
is gone, nothing is sent until the app is opened, and Settings says so.

Settings, "Work with the app closed", shows what the phone must allow, one row
at a time (`Upkeep.kt`): a folder to send, the battery limits, the maker's
Autostart and battery screens, the pause of unused apps, the lock in the recent
apps, and two that Android itself holds back and says: the battery setting
"Restricted" (`isBackgroundRestricted`) and a standby bucket of `rare` or below,
where jobs run about once a day (`getAppStandbyBucket`), from Android 9. Beside it stand the passes of the last 24 hours and when another machine
was last reached. A phone that let nothing run for `SILENT_AFTER` of the time it
was on says so once, by a notification; the account's other machines say it
themselves (`unseen`), for a week: past it the machine is resting, named calmly
with the way to withdraw it, and no icon stays orange over it.

### A machine with no screen, looked after from another one

Off until a person turns it on, on the machine itself (`itsanas tend allow on`,
Settings → My machines, or the choice each installer offers; how to use it is in
[REMOTE-SETTINGS.md](REMOTE-SETTINGS.md)). The
account's other machines then change what it offers and pause it
(`itsanas_node::places::tending`), and nothing else: no wish deletes, reads,
disconnects or moves anything.

- **The way.** Two more rows in the list below, sealed and signed the same way, so
  no port is opened and no page served on the house's network, and it works from
  elsewhere. The machine does what is asked when the two next meet, or through a
  third one of the account, and answers in its own row.
- **Once.** A wish holds a day, and its answer carries its date: none up to that
  date is done again. The switch turned off ends those that wait.
- **A pause ends.** Within a day: a paused machine dials nobody, and one nobody can
  dial would never hear that it should resume.

### Where the account's machines are

Off until a person turns it on, on the machine itself (`itsanas locate`, Settings
→ Where my machines are; peer protocol 14, `itsanas_node::places`). Each machine
then says one point of itself, rounded to a tenth of a degree before it leaves
under `approximate`.

- **Who reads it.** A row is sealed with a key derived from the account's, and
  travels only between two live machines of the account's roster, on a
  connection a round already opened (`Request::Places`). The coordinator, a
  host and a relay see nothing of it, and nothing about it is in their messages.
- **Who writes it.** A row is signed by the key of the machine it speaks of, so
  another machine of the account passes it on and cannot change it.
- **No trail.** One row per machine, a higher number replacing a lower one
  wherever it arrives, at most one reading a quarter of an hour. It is not a
  file of the account, whose versions would be a trail. Turning it off writes
  an empty row, which replaces the position everywhere it had reached.
- **When it arrives.** With the rounds, so seldom for a phone on mobile data
  with a low battery and often for one that charges on Wi-Fi. Two machines of
  the account must meet: a lost phone is found by a computer that is on, and
  one that went silent keeps the last point it gave, shown with its date.
- **The way there.** Each machine of the list has its own: on Android in any
  application that takes a `geo:` point, on an iPhone in Apple's maps, on a
  computer in Google Maps. A position a kilometre off or more says how far in
  the words that are tapped.
- **All of them.** After the list, one Google Maps route through the positions
  of the last 24 hours, oldest first, machines within 200 m being one point;
  eleven points at most, five on a phone, the newest. No address shared by the
  map applications holds more than one point. Google then learns them all:
  that is written beside it, and nothing opens it but a tap.
- **What it decides.** Nothing. Placement reads the declared bands of time
  zones, never a position.
- **Asked where it is, now** (`itsanas_node::places::asks`). A machine of the
  account asks another where it is: the ask is a row of its own, signed by the
  asker and sealed with the same key under another purpose, exchanged in the
  same `Places` list after the positions. A machine of the version before
  cannot open it and skips it, as it skips any row it cannot open, so the
  protocol stays at 14. It is held and passed on only between two live
  machines of the account, about a third: one ask per asked machine, the
  newest kept, for 24 hours from its own date, and gone wherever a row of the
  asked machine newer than the asker knew arrives. An ask dated more than five
  minutes ahead of the reader's clock is refused: it would never expire, and
  would shut out every honest ask for that machine
  (`red_team_a_future_dated_ask_is_refused_and_does_not_block_a_newer_one`). The asked machine answers only if a
  person turned on `answer_locate` on it and its position is not off; nothing
  received turns it on. Its answer is a new row read past the quarter of an
  hour once (a position written by hand is said again as it is), and a round
  carries it at once: the daemon's next round on Windows, one more round of
  metadata on Android, whose background job hears the account at every pass
  while it answers. An ask no fix answers asks the system for a new position
  once per half hour, not at every pass
  (`an_unanswered_ask_asks_the_system_once_per_half_hour`). An asker that did not know the asked machine's last row
  sees its ask closed by that row: the newest position, not a new reading.

### Replication now, erasure coding later

Replication factor 3 is 3× overhead; RS(4,2) gives the same two-failure
tolerance at 1.5×. But RS needs at least 6 independent nodes to mean anything,
and the initial swarm is three devices belonging to one person.

So: replication first, with the shard interface shaped for erasure coding from
day one. Trading 1.5× overhead away in exchange for a design that works at n=3
is the right call at n=3.

---

## 6. Verification: what is checked, by whom, and what it costs

Three different questions get asked, by three different mechanisms, and
conflating them is how a system ends up believing it has verified something it
never looked at.

### 6.1 Is this metadata genuine? — signatures and a chain

Every operation travels inside a **segment**: a batch of log entries, sealed,
carrying the owner, the writing device, a sequence range, the id of the previous
segment on that device's chain, and an Ed25519 signature over all of it. The
signing payload length-prefixes every variable field, so no two distinct
envelopes can share a signature.

A receiver checks the signature before storing, and `put_segment` refuses a
segment whose `previous` does not match the chain it already holds — a hole in
the middle is detectable and rejected rather than papered over. So a host cannot
edit a file's name, size or date, cannot reorder history, and cannot quietly
drop a segment from the middle of a chain and pass the rest on.

A segment travels in one frame of 8 MiB, so a flush seals as many as it takes, each
filled to `SEGMENT_FILL` (4 MiB of entries), and one made larger by an earlier version
is sealed again when it is met: no host can have taken it. A file's list of chunks is
one entry, which bounds a file to 32 GiB (`MAX_FILE_SIZE`): past its first 4 GiB
(`COARSE_FROM`) it is cut in chunks of 128 to 256 KiB, still on content. A larger file
is refused by name, and the rest of its folder goes on.

This costs nothing per round beyond the signature check, and it is why the
listing a phone shows can be trusted without holding a byte of content.

### 6.2 Is this content intact? — content addressing

A chunk's id is derived from its plaintext, and sealing is deterministic, so a
chunk that comes back altered does not match the address it was asked for. That
check happens on every fetch, in the merge engine, against every source
including a relay. There is no separate integrity pass because there is nothing
a separate pass would add.

### 6.3 Does that machine still have it? — a keyed challenge

```
verifier → host:  chunk_id, fresh 32-byte nonce
host     → verifier: BLAKE3_keyed(nonce, ciphertext)
```

The verifier re-derives the expected ciphertext from its own copy — possible
only because sealing is deterministic — and compares. A host that discarded or
corrupted the data cannot answer, and a proof for one nonce answers no other, so
a host cannot compute one answer, delete the chunk, and reply from cache.

**Nothing is re-downloaded.** That is the property worth naming, because the
obvious way to check storage is to fetch it back, and at any real size that
turns verification into a monthly re-download of everything. The cost per
challenge is:

| | |
| --- | --- |
| on the wire | ~100 bytes out, 32 bytes back |
| on the host | one read of the chunk (64 KiB average) and a hash |
| on the verifier | the same, on its own copy |

Sixteen chunks per peer per round: about 2 KB of traffic and a megabyte of disk
read on each side. That is the whole cost, and it does not grow with the size of
the account.

**The questions are drawn, not scheduled.** The first version worked through the
least recently confirmed records, which sounds diligent and was in fact a fixed
list of the sixteen lowest chunk ids, asked every round for ever — a host could
keep sixteen chunks out of fourteen million and never be caught. Cursors are now
drawn from randomness each round, so what is asked this round says nothing about
what will be asked next.

### 6.4 What a challenge does not prove

It proves the host had the bytes when asked. It does not prove it will have them
tomorrow, and a host that fetched the chunk from another replica just in time
passes. That is acceptable — such a host is still serving the data — and it is
the honest limit: challenges raise the cost of lying without eliminating it, and
the real protection is replication across parties with no reason to collude.

It also requires **the verifier to hold the bytes**, and that is not a future
problem. A device that has let go of its own content — an ordinary thing for a
phone to do, see §11 — reports those challenges as `unverifiable` rather than
failing the peer. It was filed under the sharded future of §5 with a note saying
it would not bite below tens of gigabytes; `keep` made it ordinary at 300 KiB on
a Raspberry Pi, and a documented ceiling that has quietly become an active
defect is worse than an undocumented one, because it looks watched.

Half of what it broke is now repaired elsewhere: a round asks its peer about
chunks the ledger says that peer holds and this device does not (§6.5), so a
holder that throws released content away is still heard saying "missing". That
restores the *no*. The *yes* stays unproven for released chunks, and the honest
summary is that a released chunk's holders can be contradicted but not
challenged.
Options exist — precomputed challenge tables, or comparing two independent
holders' answers to one nonce, which needs no local copy but detects loss rather
than collusion — and none is built. Recorded in `docs/ROADMAP.md` rather than
implied by silence.

### 6.5 Why the audit is not the main way a lost copy is noticed

Do the arithmetic. Sixteen challenges per peer per round, at the five-minute
service interval, is 4,608 chunks a day. At a 64 KiB average chunk:

| Account | Chunks | Time for one full pass |
| --- | --- | --- |
| 1 GB | ~16 thousand | 3.5 days |
| 10 GB | ~164 thousand | 36 days |
| 1 TB | ~16.8 million | 10 years |

So on anything past a few gigabytes the audit is a *sampling* deterrent, not a
detector. It is why the freshness rule that decides whether a holder still
counts asks whether the **machine** has been heard from, not whether that
particular chunk was re-challenged: a per-chunk rule collapses to "no copies" on
any healthy account above about 4 GB, purely because the audit could not have
got round to it.

Two cheaper mechanisms do the actual work:

* **The have/missing exchange.** Every push asks the peer which of this device's
  chunks it lacks. What the peer asks for, it does not have — so every round
  withdraws, exactly and immediately, every holder record that peer has
  outgrown. Free: it is the same round trip that decides what to send.
  What it lacks goes several chunks at a time, up to `CHUNKS_ON_THE_WAY`
  unanswered: a host answers in the order it is asked, at every protocol, so a
  long round trip is spent once and not once per 64 KiB. One goes first, since a
  full host refuses them all. A restore asks ahead the same way. When the peer
  lacks much (more than one chunk in a hundred of those sampled), whole files go
  before the walk by chunk id, photos before films and the newest first
  (`itsanas_store::sending`): half a library sent by chunk id is no photo whole.
  A host ends a session at five minutes (`PEER_SESSION_BUDGET`), so the sending stops at
  four (`SENDING_BUDGET`) and the report says there is `more`: the pull and the audit
  still run, the walk stays due, and the daemon goes on in a round soon.
* **The same question about content this device no longer holds.** The sweep
  above starts from the local blob store, so a released chunk was never asked
  about, never came back "missing", and was never withdrawn — and the audit
  could not reach it either. Once a device had released a chunk, *nothing* could
  tell it the holders had lost that chunk, leaving only the peer's voluntary
  drop notice: the honesty of the party the mechanism exists not to have to
  trust. A round now pages through the chunks each peer is recorded as holding,
  asks about the ones this device lacks, and corrects itself from the answer. It
  costs nothing on a machine that holds its whole account, because every recorded
  chunk is one it also has. It also fixes the three-machine case with no new
  message: A releases and tells B, C never hears it, and C's own next round asks
  A directly.
* **Drop notices.** A device that deliberately lets go of content says so
  (`Request::Dropped`), and the owner withdraws those records at once. A device
  can only ever withdraw records about *itself*, so this makes honesty cheap
  without making dishonesty possible; a device that stays silent is caught by
  the audit exactly as before.

**What a round costs on the wire, against the budget it was given.** The
number to hit was stated as an acceptance criterion and not as a wish: *under
100 MB a day to verify under a terabyte*. Here is the arithmetic, and it does
not pass everywhere.

The sweep used to list every chunk this device holds, to every peer, every
round: 32 bytes per 64 KiB of account, or one two-thousandth of the account per
round per peer. At 10 GB that was 5 MB a round — 1.4 GB a day against a single
peer — and at 1 TB half a gigabyte a round, which is not a cost, it is a
refusal. **That is gone.** §6.7 replaced it with a 256-bucket set summary: two
sides that agree exchange 8 KB of bucket digests, whatever the account weighs,
and an idle round now lists nothing at all.

What is left is what a *change* costs. The summary names the buckets that
differ; what is asked *within* them decides the bill, and that went through
two versions.

**Until 2026-10-04 a named bucket was listed whole.** A bucket is a
two-hundred-and-fifty-sixth of the id space, so at 16.8 million chunks it holds
about 65,500 of them and cost 2.1 MB to list. Chunk ids are hashes and therefore
uniform, so *D* differing chunks name `256·(1−(255/256)^D)` buckets:

| Chunks that differ | Buckets named | Listed whole, at 1 TB |
| --- | --- | --- |
| 1 | 1 | 2.1 MB |
| ~50 (3 MB of files) | 48 | 100 MB |
| 100 (6 MB) | 83 | 174 MB |
| 1 000 (64 MB) | 251 | 527 MB |

At 1 TB that budget bought roughly three megabytes of change a day against one
peer. The figure that had been sitting in `MVP.md` -- **129 MB/day** -- is a
*disk-write* measurement on a Raspberry Pi, a different quantity in the same
unit, and for a week it read as though the budget were met.

**Now, within a named bucket, only the chunks with no fresh record for that
peer are asked about** (`sweep` in `itsanas-net/src/session/sweep.rs`): the new ones,
and the ones the peer last confirmed more than `REFRESH_AFTER` ago. A change of
*D* chunks lists those *D*, 32 bytes each, plus whatever in the same buckets the
peer confirmed between two full walks and has not been asked about since --
bounded by what changed in the last three and a half days, not by the size of
the account. One saved photograph at a terabyte lists its own chunks rather
than 2.1 MB; the 100 MB/day budget now covers about three million listed chunks
a day, which is far more change than the link could carry anyway. Tested by
`red_team_a_change_asks_only_about_what_the_peer_has_not_confirmed`. **Not
measured** at a terabyte: the arithmetic is the claim. **And only against a peer
that takes what it is offered.** A peer with a storage budget smaller than the
account holds no record for what it refused, so every such chunk is stale,
asked about, and offered again with its bytes, every round; `ask` does not stop
at a refusal. **Fixed 2026-10-04:** a round stops offering at the first
refusal for a full pledge, and for `FULL_RETRY` (an hour) after it asks that
peer only about chunks it is recorded as holding and offers nothing; then one
ordinary round probes, about 32 KB and one chunk. Tested by
`red_team_a_full_peer_is_not_sent_what_it_refused_round_after_round`.

**What that gives up, and the bound on it.** A narrowed round takes a fresh
record at its word, so a peer that silently drops a chunk it confirmed recently
is not caught by it. That is a step back, stated as one: before, the drop made
its bucket differ and the very next round asked about it; now it waits for the
walk. The full walk of the ledger asks about everything,
whatever the records say, and is due at most `REFRESH_AFTER` after the last one
-- inside `LIVE_FOR`, the window in which repair counts that record anyway.
Tested by
`red_team_a_chunk_the_peer_silently_dropped_is_found_by_the_next_full_walk`.
The audit and the peer's own drop notice still apply as before. Against a full
peer the walk skips what that peer has no record for.

**The walk itself, since §8 4c (2026-10-04).** It used to list the whole
account once every `REFRESH_AFTER` per peer: at a terabyte, 537 MB every three
and a half days, about 150 MB a day averaged -- over the budget on its own. A
due walk against a peer that summarises now lists only the buckets the summary
says differ, in full (no freshness filter: it is the only listing left), and
re-stamps the records of every chunk in the agreeing buckets locally. Each
agreeing bucket's digest is recomputed from the very rows being re-stamped and
compared with the peer's first, so a chunk written after the summary is listed
rather than recorded as held. An idle due walk therefore costs the 8 KB
summary; a peer that differs everywhere (a smaller budget) costs what it did.

What makes that safe is the host's half: a summary is read from an index, and
`HaveChunks` from the files, so a disk that lost a blob behind its index kept
agreeing. Every daemon round now checks a slice of its vault's index against
the disk (`Vault::check_disk`) and removes rows whose blob is gone, and a slice
of its own chunks (`Store::check_disk`), recording losses that the summary it
gives its own account then leaves out (`Store::held_summary`). Each slice is
`rows × interval / REFRESH_AFTER`, rounded up (`holders::rows_per_round`), so a
pass fits in `REFRESH_AFTER` at any interval: at a terabyte and five minutes,
15 874 file lookups a round. What it gives up: a host that keeps the ids and
replays an old summary is believed past `REFRESH_AFTER`, and the storage audit
is the only witness against it (`docs/HANDOVER.md` §10 8, decided). A host too
old to run the check, or one running `itsanas serve` rather than the daemon, is
believed the same way about a disk that lost files.

**And the local cost is not the wire cost.** A narrowed round reads only the
named buckets' ranges of the index -- the bucket is the first byte of the id,
so each one is contiguous -- plus one ledger lookup per row read. It used to
page the whole live-chunk index and filter. Two O(account) scans remain on
every round that differs, described in `docs/ROADMAP.md`: the summary itself
and `refresh_released`. None of this has been measured on an SD card.


### 6.6 Why not sample random blocks inside a chunk

Because the chunks are already small. Hashing a whole 64 KiB chunk costs one
read of 64 KiB; sampling four 4 KiB blocks chosen by the nonce would cost 16 KiB
and would be *weaker* — a host that kept one per cent of a chunk would pass with
probability 10⁻⁸ rather than zero. Four times the read for a strictly stronger
answer is the right trade at this size.

It stops being the right trade if chunks grow — the argument turns at a few
megabytes per chunk, where the read starts to matter and the sampling error is
still negligible — or if a single host is audited by hundreds of owners at once.
Fifty owners each challenging sixteen chunks every five minutes is 2.7 MB/s of
sustained reading on the host, which a Raspberry Pi with an SD card would feel.
That is the number to watch, and it is written here rather than discovered.

**Why challenge–response rather than trusting reports:** the fair-share model
gives storage in proportion to storage provided. Self-reported capacity is an
invitation to claim 10 TB, store nothing, and collect. The challenge makes the
claim cost something to fake, which is exactly enough.

**Failure withdraws evidence rather than punishing.** A failed challenge removes
that one (chunk, device) record, so the chunk shows as under-replicated and
repair can act. Nothing is deleted and nobody is blocked, consistent with the
rule in `docs/ECONOMICS.md` §5 that the network never destroys data as a
sanction.

---

### 6.7 Asking "do we hold the same chunks?" in one hash

A round used to ask its peer about every chunk it held, every time, and §6.5
does the arithmetic on what that cost. It bought an exact answer to a question
whose answer is almost always "nothing has changed", and it paid the full price
for that answer every five minutes.

The chunk id space is split into **256 buckets** — the first byte of the id, so
the arithmetic is a lookup rather than a division — and each side hashes the ids
in its own bucket, in ascending order. The ordering is free: both the owner's
index and the host's vault are keyed by chunk id, so a range scan is already
sorted. It is also the contract: hashing in any other order would make two
honest machines disagree for ever, and the failure would look exactly like data
loss.

A round then compares one hash. If the two agree there is nothing more to say
and **nothing is listed at all**. On the wire that is the root alone, 32
bytes (`Request::SummaryRoot`, peer protocol 12, 2026-11-23); until then it was
the 256 bucket digests, 8 KB a round whatever changed, most of an idle phone
round on Wi-Fi (13.9 KB, then 5.7 KB). A peer at 11 is still asked the
digests. If the roots disagree, the 256 digests follow, the disagreement is
*located*, and the ordinary have/missing exchange runs over the named buckets
only.

**A differing hash is a question, not a verdict.** It says "somewhere in this
two-hundred-and-fifty-sixth of the id space we do not agree" and nothing else.
Nothing is withdrawn, sanctioned or repaired on the strength of a summary; what
follows is the same exchange as before, over a slice, producing the same exact
answer. An earlier design that condemned holders on an aggregate hash would have
destroyed sixty healthy records for every real one, on nothing worse than a disk
going soft.

**What it does not fix.** The saving is on agreement, not on difference, and
§6.5 has the table: past about a thousand differing chunks every bucket is
named and the round is the full listing again, plus the summary. A flat table of
256 buckets cannot do better — following the *logarithm* of the difference needs
a tree, and that is not built. What is asked within a named bucket is §6.5's
business: only the chunks with no fresh record for that peer, read from that
bucket's range of the index alone.

**A malformed summary is an error, not a shortcut.** A wrong-length answer was
briefly treated as "compare what overlaps", which would have reported agreement
about a part nobody looked at — eight bytes buying a clean bill of health over a
whole account. It is `UnexpectedResponse` now, and every bucket is reported
rather than a prefix silently compared.

## 7. Transport authentication

### The problem with putting the identity in the certificate

The obvious design is a self-signed certificate whose public key *is* the device
key, and pinning. It works, and it drags X.509 parsing into the trusted path for
no gain: certificates carry names, extensions, validity windows and encodings
that all have to be parsed before the peer is authenticated. Historically that
is where TLS implementations get broken.

It also makes every connection linkable. A static certificate is a stable
identifier visible to anyone on the path, so an observer can tell that the same
device connected twice, from two networks, without breaking anything.

### Chosen: anonymous certificates, authentication bound to the channel

Certificates are self-signed, throwaway, and regenerated on every start-up. They
authenticate nobody. Once the handshake completes, each side signs the session's
**TLS exporter value** (RFC 5705) with its device key and sends the signature
over the established channel:

```
proof = Ed25519_sign(device_key,
                     "itsanas v1 device channel authentication" ‖ exporter)
```

A man in the middle who terminates TLS has two sessions with two different
exporters. A proof from one session is worthless in the other, and it cannot
produce a valid one for its own session without the device key. So the identity
is bound to *this* channel rather than to a credential that can be replayed.

The regression test is `a_proof_from_one_session_is_worthless_in_another`. It is
the single test that would catch this being quietly weakened.

**Consequences:**

- No X.509 validation in the trusted path. The certificate is a key transport
  for the handshake and nothing else.
- An observer cannot correlate two connections by certificate. This holds for
  the TLS layer only: the discovery beacon in §9 broadcasts a device id in the
  clear, because it is the verifying key, so a machine remains linkable across
  networks by anyone listening on both. The account behind it is not — that
  travels as a fresh nonce and a hash keyed on the account's secret, so only
  the account's own machines recognise it and two of its beacons are unrelated
  to anyone else.
- Device revocation is a coordinator concern (`NodeClaim.revoked`), not a
  certificate-expiry concern. Nothing has to be reissued when a device leaves.
  A withdrawal is final for that device id and wins whatever the signing
  clocks say. The account's machines hand it to each other with where the
  withdrawn device's log ended, signed: what it wrote up to there is applied,
  listed and fetched by every machine, one set up later included, and what it
  writes after is applied by no machine that has heard. A machine that hears
  later adds the end of what it had received by the date of the withdrawal, not
  what the device sent it since. A log that stops short of its end is applied
  as far as it goes.

### Dialling pins the expected device

`PeerClient::connect` takes an optional expected device id and refuses the
connection if a different device answers. The coordinator hands out addresses;
it is not trusted to say who lives at one. Where the caller does not yet know
which device to expect — a first contact — it passes `None` and gets an
authenticated but unpinned peer, which is exactly as much as is actually known.

### Rejected for now: QUIC

QUIC would bring 0-RTT resumption, no head-of-line blocking, and the machinery
NAT hole punching wants. It was not the right first move: TLS-over-TCP gets the
same confidentiality and the same authentication with a much smaller dependency
surface, and everything above the transport is transport-agnostic and tested, so
porting later is a contained change rather than a rewrite.

---

## 8. Decentralisation, and the coordinator

> **Built**, as `itsanas-coordinator`, and smaller than this section originally
> described: the signed node-set epoch and the global accounting are gone. What
> runs is an address book and an escrow locker.

### The question, asked properly

"Can this be done with no central component at all?" is the right question and it
has a wrong first answer. The wrong answer is to argue about whether a server
exists. The useful question is **what would break if the server vanished** — and
the honest audit of that found that the design as written had made the
coordinator load-bearing for reasons that do not survive scrutiny.

The coordinator was doing five jobs. Taken one at a time, four of them either do
not need it or should never have been given to it.

#### 1. Finding machines — decentralisable, and partly done without a server

Kademlia-style DHTs have solved address lookup at the scale of millions of nodes
since 2005. The technique is not in question.

What is in question is **the size at which it becomes safer than a server**. A
DHT gets its Sybil resistance from dilution: hostile nodes have to be
outnumbered. At ten nodes there is nothing to dilute them with, and an eclipse
attack — feeding one member a false view of the network — costs an attacker
almost nothing. Sybil resistance in an open DHT with no external cost function is
an open problem, not an implementation detail. A DHT also needs bootstrap nodes,
so it does not remove the server, it renames it.

Two consequences, and the second is counter-intuitive:

- **Local discovery needs no server** — a signed UDP beacon on the local network.
  Machines in one house find each other with nothing configured. See §9.
- **A DHT leaks more metadata than a private coordinator**, because lookups are
  visible to strangers. Self-hosting the notice board is better for privacy than
  publishing queries to the world.

#### 2. Placement — the coordinator should never have had this job

The original design had the coordinator publish a **signed node-set epoch** so
that every peer computed identical rendezvous placement "without an agreement
protocol". That phrasing hid the problem: requiring every peer to hold the same
membership list *is* an agreement protocol. It was consensus by decree.

It is also unnecessary, and noticing why is the useful part. A global content
store — IPFS, a DHT — must answer "who holds this block?" for an arbitrary asker,
and that needs global agreement about the keyspace. **ITSaNAS never asks that
question.** Every chunk belongs to exactly one user, and that user holds an
operation log listing their own chunks. The owner knows what they stored, so the
owner can record *where they put it*, in their own log, which already replicates
to blind hosts.

Placement therefore becomes: the owner records which peers hold each chunk, and
repairs when the count drops. Rendezvous hashing survives as the rule for
*choosing* targets — it still spreads load proportionally over the peers an
owner knows — but it no longer requires the world to agree.

> **Recorded, and now chosen, if asked.** The ledger is built and filled on
> every sync round. With the default, `placement = everyone`, nothing selects
> replicas from it: `session::push` offers everything to every peer, so at a
> household size the placement policy is "everyone", which happens to be right,
> and `under_replicated` feeds `itsanas status` and drives nothing. At thirty
> peers, pushing to all of them means thirty copies of everything and
> contradicts the contribution split in [ECONOMICS.md](ECONOMICS.md) §1. With
> `placement = measured` (peer protocol 10) a host is offered a chunk only when
> the target wants it (`want_hosted_offers_the_caller_its_share_only_in_measured_mode`,
> `chunks_spread_over_five_hosts_about_evenly`), a chunk with no proven remote
> copy still goes to the first host reached
> (`a_chunk_with_no_proven_copy_goes_to_the_first_host_reached`), and a host that
> holds more than the target wants may be told it may evict this account's
> copy, under space pressure only (`MayEvict`: marks, never a deletion; see
> HANDOVER §6). ⬜ `measured` has not been run on the fleet and is not the
> default.

This is not a concession. Third-party repair was never possible anyway: a host
holds opaque bytes and cannot read an owner's log to learn what is missing.
Repair was always going to be the owner's job. The node-set epoch was solving a
problem the system does not have.

#### 3. Accounting — bilateral beats a global ledger

A global entitlement figure needs a trusted accountant, which is exactly the role
the rest of the design refuses to grant anyone.

The alternative is **bilateral**: two members each track what they hold for the
other. "I store 100 GB for Bob; Bob stores 300 GB for me" is checkable by both
parties, forgeable by neither, and needs no bookkeeper. It is BitTorrent's
tit-for-tat, which has held up on an openly hostile network for twenty years.

Two things fall out of it that the global model had to be told:

- **The contribution split appears on its own.** Wanting three copies of 100 GB
  — one of them the copy already on your own disk — means finding **two**
  counterparties and giving each 100 GB back. A ratio of two, which is the 33/67
  break-even [ECONOMICS.md](ECONOMICS.md) §1 derives, and the 30/70 default is
  that plus slack. The bilateral model reaches it unprompted; the global model
  was told three, and was wrong for months.
- **Availability needs no third-party measurement.** If a peer is never
  reachable, a member gets no value from it and reduces or ends that contract.
  Each side measures the other directly, and nobody can lie to them about it.

What survives from the global model is the part that was never global: a member
computing **their own** standing from their own pledge, availability and usage.
That needs no coordinator, and it is what `accounting.rs` actually does.

#### 4. Human-readable names — a real wall, and it is theoretical

This is **Zooko's triangle** (Zooko Wilcox-O'Hearn, around 2001): a name can be
human-meaningful, decentralised, or secure — pick two.

| Way out | Cost |
| --- | --- |
| Blockchain naming (Namecoin, ENS) | Genuinely squares the triangle, by requiring a global consensus system. Either depend on someone else's — fees, a public ledger, a different centralisation — or run your own, which needs a validator network that does not exist here. Disproportionate. |
| No global names | Identity *is* the public key. Syncthing's choice: device IDs are base32 keys exchanged out of band. Fully decentralised and fully secure; the user handles sixty characters. |
| Petnames | Everyone keeps their own mapping. Decentralised and readable locally, not globally unique. SSH's `known_hosts`. |

**ITSaNAS takes the second, and the username is demoted to a convenience.** The
public key is the identity and the root of trust. This costs less than it sounds,
because recovering your own account never needed a name: the 24 words derive the
master secret directly, with nothing to look up and nobody to ask.

#### 5. Escrow — the one place centralisation is genuinely better

The escrow blob is sealed under a passphrase, so that a new machine can be
recovered with a username and a passphrase instead of 24 words. On a coordinator,
a thief who steals the database can attack it offline; that is already admitted
in [ECONOMICS.md](ECONOMICS.md) §7.

In a DHT it is worse. The blob would be **public by construction**: anyone can
fetch it and grind it at leisure, with no rate limit and no trace.

Centralisation offers exactly one thing here that decentralisation cannot, and it
is the thing that matters: **somewhere to enforce a rate limit.**

#### 6. Saying whether a member can be reached — central, and it has to be

Added 2026-09-18, after the question "does this work from a friend's house" took
an evening to answer by hand. It is a sixth job, and unlike four of the five
above it cannot be given to the member.

**A machine cannot answer it about itself.** A node knows it reached the
coordinator, because it just did. Nothing tells it whether anything can come the
other way — and a member whose port forward is wrong is, to every other member,
indistinguishable from a member who is switched off. Both look like silence.

Three sources of an answer, and the design uses all three in order of what they
cost:

1. **Free: what already arrived.** A connection accepted from a public address
   *is* proof that this machine is reachable from outside its own network, in
   the caller's address family: only an IPv4 one ends a park on a relay, since
   a caller without IPv6 cannot use a way in that works over IPv6 alone. The
   listener counts those (`itsanas_net::transport::Witness`); a node with an
   announced address and none of them has something wrong between it and the
   internet, and it knows this without asking anybody.
2. **Cheap: the coordinator tries.** `Request::CheckMe` makes it dial the
   address this device **announced** — never one the caller names, which would
   be a port scanner with somebody else's address on it — and complete a
   *device-authenticated handshake*, because an open port proves something is
   there while a handshake proves it is **you**. A forward pointing at the other
   Pi is an open port.
3. **Not built: a peer tries.** Cheaper still, and decentralised, and it is a
   reflection primitive that needs its own thinking. Noted rather than built.

**Why this does not become the load.** A probe is asked for when the answer can
have *changed* — the published address is new, or a person ran `itsanas
doctor` — never on a timer; one per address and three addresses per device per
hour are enforced on the coordinator; at most four run at once; each is given
three seconds. A fleet of
three thousand machines all changing address at once costs under one probe a
second, and a fleet that is sitting still costs none.

**What it can be abused for, stated rather than argued away.** An enrolled
member can make the coordinator open three connections an hour per device, each
to a public address that device published. That is a slow, attributable port
scanner. It is bounded by
enrolment — the thing that can be withdrawn — and by the refusal to dial any
private, loopback, link-local or carrier-grade-NAT address, which is what keeps
it from being pointed at the coordinator's own network.

### The decision

Not "with or without a server". **A server that carries nothing vital.**

| Job | Where it lives | Why |
| --- | --- | --- |
| Local discovery | **No server.** Signed UDP beacon on the LAN | Free, and covers a household fleet entirely |
| Remote discovery | Coordinator, with addresses **cached and pinned** by peers | It can be down without stopping anything already known |
| Placement | **The owner records it.** No global node set | Removes the agreement problem entirely |
| Accounting | **Bilateral**, per counterparty | No trusted bookkeeper, and self-enforcing |
| Identity | **The public key.** The name is a label | No naming authority to trust or to attack |
| Escrow | Coordinator | Only for the rate limit, with the trade written down |
| Saying whether *you* are reachable | **Free evidence first** (what already arrived), then the coordinator, on change only | Nobody can answer it about themselves, and the free half needs no server at all |

What this buys: the coordinator degrades to an address book and a meeting point
for first contact — precisely the role a DHT would take over later, which is what
makes the swap contained instead of a rewrite. The claim below that the
coordinator "stays replaceable" was aspirational when it was written; the table
above is what makes it true.

What it still costs, stated plainly: the coordinator sees who is online and who
asks after whom. Nothing at this scale fixes that, a DHT least of all. It can
refuse to list a member — mitigated by the address being configuration, and by
the member being free to run their own, or none.

### Why not decentralise the rest now

Because **decentralisation has a minimum viable size and this network is far
below it.** A ten-node DHT is not decentralised, it is fragile: several thousand
independent participants are needed before dilution works at all. Building one
now means thousands of lines of new attack surface bought in exchange for a
*weaker* security property than a machine the owner physically controls.

The precedent is worth stating because it is the closest comparable system:
**Syncthing, after more than a decade, still runs central discovery and relay
servers.** Open source, self-hostable, several instances, avoidable with static
addresses — but they exist, because nobody has found better.

### Several of one kind, before a DHT

Since 2026-12-25 several coordinators can answer for one network ([LEDGER.md](LEDGER.md)). They agree, block by block,
on what two of them must not say differently: a name, an enrolment, a withdrawal. The
arguments above still hold: placement stays the owner's record, identity stays the public key, and a coordinator still
holds no key and no plaintext. What changes is that one machine down stops nobody.

### Why there is one at all

Fully decentralised discovery — DHT, gossip membership — is achievable and was
the original preference. It was deferred for one reason: it doubles the attack
surface and the debugging surface at exactly the moment when neither the storage
layer nor the sync layer is proven.

### Why it is safe to have one

Its entire remit is control plane:

| Responsibility | Why it cannot become a data-plane risk |
| --- | --- |
| `username → public key` directory | Public keys are public |
| Presence and addresses | Metadata the peers exchange anyway |
| Signed node-set epoch | Signed; peers pin the last set they saw |
| Escrow blob storage | Argon2id-sealed under a passphrase it never sees |
| Relay (not built) | Would relay ciphertext it cannot open |

A compromised coordinator gets denial of service, lies about who is online, and
partition attempts. It does not get plaintext, keys, or the ability to forge a
signed log entry.

**Because the surface is control plane only, it stays replaceable.** Swapping it
for a DHT later touches no byte of the data plane.

### Escrow: convenience with an honest caveat

The escrow blob lets a user log in on a new machine with a username and
passphrase, rather than typing 24 words. Convenient, and it makes the passphrase
the weakest link for anyone who steals the coordinator's database.

Hence: Argon2id at 64 MiB / 3 passes / 1 lane, KDF parameters bound into the
associated data so cost downgrade fails
(`keystore::tests::downgrading_the_kdf_cost_is_detected`), and documentation
that is clear the **recovery phrase, not the passphrase, is the authoritative
backup**. Escrow is a convenience; the phrase is the guarantee.

---

## 9. Operational design

### It should feel like a folder

The daemon runs in the background; the user drops files in a directory and they
appear elsewhere. No sync button, no upload dialog.

### Invisible systems fail silently, so alert loudly

A system that is invisible when working must be conspicuous when broken. The
daemon raises explicit alerts for:

| Condition | Why it matters |
| --- | --- |
| Online node count below replication floor | New writes cannot reach their durability target |
| Chunks below minimum replicas past a grace period | Data is one failure from loss |
| No successful sync round in *N* minutes | Sync is broken, not merely quiet |
| A storage challenge fails | A host is not holding what it claims |
| Pledged space exhausted or unwritable | The node can no longer meet its side of the bargain |
| Free space below reserve | The host is about to start failing writes |

The distinction that matters is the third one: **quiet is not the same as
working.** A sync engine with nothing to do and a sync engine that has crashed
look identical from the outside, which is why elapsed-time-since-last-successful-round
is a first-class alert rather than an afterthought.

### What a host's refusal says

A host's refusal is a text, and the sender reads its kind from it: `PLEDGE_EXHAUSTED` (`PledgeFull`), `ACCOUNT_FULL` (`AccountFull`), `DAILY_SHARE` (`DailyShare`), `UNCONFIRMED`, `WITHDRAWN`, `CONTRADICTED`, `UNPROVEN_FULL` (`Unproven`), `UPDATE_REQUIRED` (`UpdateRequired`), `HOSTING_AWAY` (`Away`), `HOST_STORAGE_FAILING` (`HostFailing`). Only a segment the host found wrong, marked with the `SEGMENT_REJECTED` prefix, reads as `Rejected`. Any other text, including one from an older or newer host, reads as `Other` (`every_host_refusal_has_its_own_kind`). Texts rather than a wire type keep older peers compatible: an old host's refusal reads as `Other`, and an old client reads every new text as it did before. A host whose own disk or index fails while storing answers `HOST_STORAGE_FAILING` without the store's words, and a chunk store that fails no longer drops the connection (`a_host_whose_storage_fails_says_so`). On a lasting refusal (every kind but `Rejected`, `PledgeFull`, `AccountFull` and `DailyShare`) the sender offers that host no more chunks this round, as it already did for a full pledge or a spent day (`red_team_a_host_lending_no_more_is_offered_one_chunk`). `Unproven`, `Contradicted` and `Withdrawn` do not change within minutes: such a host is then offered nothing for `FULL_RETRY`, an hour, as one with a full pledge is, so room that comes back is used an hour later at most. The other kinds are tried again at the next round, with one chunk. A host that refuses the first segment of a log is not offered those chained to it (`red_team_a_host_that_refuses_costs_one_chunk_an_hour_and_takes_all_once_it_can`). The push report counts refusals per kind (`PushReport::refusals`), and the round's line names each kind met with its count (`every_refusal_kind_has_its_own_line_and_several_are_counted`).

### Request then answer: `Connection::exchange`

`Connection::exchange` (`itsanas-wire`) is request then answer. Once one exchange fails (a write error, a read timeout, a frame that does not decode, or a close with no answer), every later exchange on that connection returns `StreamError::Desynced` without reading, because a late answer would otherwise be taken for the next request's. When it is a request sent ahead (`ask`) that could not go, the answers to those before it are still read, in order: a line that breaks during a transfer has often brought chunks not read yet (`red_team_answers_that_came_are_read_after_a_request_that_could_not_go`). A new connection starts in step. `receive` alone is not affected: listeners poll it with read timeouts between requests, where nothing is owed. The field logs had shown a timed-out claim followed by places, challenge and heads each answered with the reply to the request before; `red_team_an_answer_late_after_a_timeout_is_never_taken_for_the_next_one` is that case.

### A stop on purpose on Windows

The Windows task has no execution time limit (the default of 72 hours stopped the daemon tree), starts one instance at most, and repeats every five minutes after logon, so a wrapper killed with its daemon returns (`the_windows_task_neither_expires_nor_stays_dead`). The wrapper rotates the daemon log inside its loop, before each daemon start (`red_team_the_wrapper_rotates_inside_its_loop`).

A stop on purpose is kept by a file, not by the task. The wrapper reads `%LOCALAPPDATA%\itsanas\stopped-NAME`. While that file exists and is younger than the last boot, a start by the task's repetition exits at once, and a running loop ends at its next turn. The file is written in three cases: a daemon exits 0 (a stop was asked for, or the node left its vault); `itsanas` stops the service to work on the home or the program; `provision.ps1` stops the task to work on the store. Any start asked for removes it: setup, update, sign-in, or opening the app. A file older than the boot is removed, so the first logon after a restart starts the node. Stopping by hand is `Set-Content $env:LOCALAPPDATA\itsanas\stopped-NAME stopped` and then `Stop-ScheduledTask`. When `update` re-registers an old task it keeps the task disabled if it was disabled. The wrapper's text is proved by `red_team_a_stop_on_purpose_survives_the_repetition` and `red_team_update_keeps_a_disabled_task_disabled`, and the file's path and its lifting by `the_stop_file_is_the_wrappers_and_a_start_lifts_it`. That a real Windows machine stays down for more than five minutes after a stop is not yet checked by hand (HANDOVER §8).

### A delete for good reads the protected record strictly

A delete for good reads the protected-files record strictly. If the record is there but cannot be read, nothing is removed and the delete reports an error. Read as empty, it would send a file this machine keeps to the tombstones on every machine (`red_team_an_unreadable_protected_record_deletes_nothing`). Putting many files in the trash, or emptying it, seals one segment rather than one per file (`red_team_a_mass_delete_writes_one_segment_and_keeps_the_listing_complete`, `purging_many_from_the_trash_writes_one_segment`).

### What an idle daemon costs

The loop turns every two seconds. A look at the folder, the index and the vault that found nothing is not made again before twenty times what it cost (a hundred times when the folder has a watcher), nor the snapshot written again before twenty times what counting the copies cost, and neither waits longer than a round (`daemon/pace.rs`). The folder's watcher, a push from another machine of the account, a change made in Settings or by a command, and a round each call for a look at once. Where the system gives no watcher, an edit waits for the next look: two seconds on a small account, at most a round on a large one. Before, an account of 32 000 chunks read its index, larger than its cache, at every turn (2026-12-17).

A round with nothing new reads a small part of the index, whatever the number of machines met. It used to walk it whole for each of them: a daemon with some 34 000 chunks, meeting about twenty machines a round, read 1.5 TB of its index in twelve hours (2026-12-22). What a walk found is now kept in memory until something it read moves (`index/kept.rs`, `Vault::chunk_summary_at`): the copies counted for the snapshot, the chunks closest to being lost, the summary of what is held here and of what is held for each account, and, per machine and per bucket, that the last walk found nothing to ask. The counts each answer is kept under move after every committed write that could change it; which machines count, the age of the records relied on and the end of a mark are part of the answer. Releasing or deleting a copy never reads these: it asks the tables. At 40 000 chunks and 20 machines, with the shipped 32 MB cache:

| Read in one idle round | Before | After |
| --- | --- | --- |
| The snapshot (5 in a round): `coverage`, `under_replicated`, `stats` | 1 330 MB | 0 |
| Hosts asking what to hold (`under_replicated`) | 1 025 MB | 0 |
| Sessions with hosts that refuse (`without_record_since`, the file table) | 331 MB | 0.4 MB |
| Sessions with full hosts (`without_record_since`) | 211 MB | 0.8 MB |
| Sessions with hosts that keep what was deleted here | 128 MB | 0.9 MB |
| Sessions with hosts that hold the same (`holdings_page`) | 31 MB | 1.5 MB |
| Summaries asked, looks at the folder and the vault | 5 MB | 0 |
| **All of it** | **3 062 MB** | **3.6 MB** |

What is left is the challenges and the repair scan. In `measured`, with every chunk below its goal, an idle round reads 15 MB: each host has a page of the queue ranked for it. The table is `measure_a_large_account` at `ITSANAS_READS_CHUNKS=40000`, run by hand; `red_team_an_idle_round_does_not_read_the_index_again_for_each_machine` holds a small account to a budget in bytes on every push. After a start the first two rounds walk everything once. A new chunk has its own bucket walked and no other. A record due a refresh is asked about up to an hour late, so that those of one upload are walked together.

### A machine that cannot keep up

After each full round the daemon reads host-wide io pressure (`/proc/pressure/io` some avg10) and the one-minute load (`the_kernel_s_files_are_read_as_they_are_written`). A pressure of 25% or more, or a load above twice the processors, is strain (`a_load_twice_the_cores_or_a_slow_round_on_a_busy_machine_strains_too`). A round longer than the interval counts only when the machine is not calm as well (pressure of 10% or more, or load at or above the processor count). A first upload over a slow link or unreachable peers therefore never backs off an idle machine. Where the kernel gives no such files (Windows, macOS), round length alone never counts (`red_team_a_slow_round_on_an_idle_machine_is_no_overload`). Each strained round doubles the wait before the next scheduled round, up to an hour. Audits, repairs, the deep re-hash and new hosting are held while it lasts (hosting for other accounts only until the kernel says calm, asked again at each offer; the files of its own account are taken), and the machine's own changes still go out (`red_team_a_machine_under_io_pressure_backs_off_then_returns`, `red_team_an_overloaded_machine_hosts_nothing_new_and_takes_its_own_files`). A calm round restores everything at once. Three rounds in a row that are neither strained nor calm bring the wait down one step (`red_team_a_machine_neither_strained_nor_calm_comes_down_step_by_step`). Six rounds at the longest wait stop the daemon cleanly and ask the service manager for a restart, which begins backed off (`a_machine_that_stays_overloaded_stops_cleanly_and_restarts_backed_off`). Each machine's deep re-hash falls at a point of the hour taken from its device id (`four_machines_started_together_re_hash_at_different_times`). A re-hash left out while overloaded moves to that machine's own point after the moment it was due, so machines that ease together do not re-hash together (`red_team_a_deep_re_hash_left_out_while_overloaded_does_not_run_in_step`). `ITSANAS_NO_STRAIN` turns all of it off, for the tests that run daemons on a CI machine other programs keep busy.

---

## 10. Language and dependencies

**Rust**, because: one static binary per platform with no runtime to install on
a Pi or a VM; clean cross-compilation to `x86_64-pc-windows-msvc` and
`aarch64-unknown-linux-gnu`; memory safety in code that parses attacker-supplied
bytes; and `unsafe_code = "forbid"` across the workspace.

Dependency policy for `itsanas-crypto` specifically: keep the list short enough
to audit. It pulls the RustCrypto primitives, BLAKE3, BIP-39, Argon2, and
nothing else. `zeroize`'s derive macro was declined in favour of a six-line
manual implementation, to avoid a proc-macro dependency in the crate whose whole
job is to be reviewable.

`cargo-deny` enforces licence compatibility with AGPL-3.0 and fails CI on any
unpatched advisory.

---

## 11. What a device keeps, and what it lets go of

A phone has a few gigabytes free and an account can have hundreds. This is the
ordinary case, not an edge case, and it has three parts that are easy to run
together and must not be.

### 11.1 How much — and what that number does *not* bound

`itsanas keep 2G` bounds this account's own content on this device. It does not
bound the disk, and pretending otherwise would be the kind of number that looks
enforced and is not. A node's directory holds three things:

| | Bounded by |
| --- | --- |
| your own content, and what your own devices push to it | `keep` |
| sealed data held for other people | `pledge` |
| your own account's log, pushed by a member of its roster | the free disk only |
| the databases: the index, and the vault's | nothing |

The third is proportional to the *number* of files and log entries rather than
their size, and on a nearly empty account it is most of the total. Measured on
the trial device: told to keep 200 KiB, its directory held 4.3 MiB — 907 KiB of
content and the rest index and vault. `itsanas status` now prints all three and
the total, because the only way to know whether this fits on a phone is to be
told the whole number.

### 11.2 Which — the part that was missing

A budget bounds the quantity and says nothing about the choice. The first
version simply stopped downloading when the allowance ran out, so what a device
ended up with was whatever the merge engine asked for first — which is the order
operations were written, possibly by another machine, years ago. "Keep two
gigabytes of my files" delivering "keep the two gigabytes you happened to create
first" is worse than no setting, because it invites trust it cannot repay.

`itsanas_policy::keeping` decides instead: rank by `--order` (newest, oldest or
smallest), restrict to `--only` prefixes, fill the budget, and skip — rather than
stop at — a file too large for the room left, so one film near the top of the
order cannot starve everything behind it. The function is pure and
deterministic, which is not tidiness: the same listing and settings must give
the same answer on every round, or two rounds disagree and spend a data plan
swapping the same two files back and forth.

What the person named with `keep --always` comes before all of it: it is kept
over the budget and outside `--only`, a file freed in it earlier is fetched
again, and freeing one by hand is refused. The list is this machine's alone
(`itsanas_store::always`), and follows a rename made anywhere
(`catalogue::follow_always`), which the logs say. A phone does not let go of it because it has the original.

### 11.3 Letting go — and the refusal that makes it safe

A budget that only ever refuses is a ratchet. It fills once, and from then on
the file edited this morning never arrives because the one from six years ago is
still there. So a device also **releases**: the content leaves this machine, the
file stays in the account, `itsanas ls` shows it as `not here`, and `itsanas
get` fetches it back.

The whole safety of that rests on one check. `Store::release` refuses unless
every chunk it would actually delete — a chunk another kept file still
references is not deleted and does not have to qualify — clears **two** bars:
`SAFE_TO_RELEASE` holders whose *machine* has been heard from within
`CONFIRMED_FOR`, and at least one holder whose record *for that chunk* was
refreshed inside the same window. Three things are being insisted on, and all
three were nearly got wrong:

* **Two, not one.** Releasing is the only operation that reduces the number of
  copies on purpose. One remaining copy is not a floor, it is the last one, and
  this project's promise is at least two reconstitutable copies at all times.
  Not `REPLICATION_TARGET`, which is three and counts *this* machine — the one
  stepping out; asking for three elsewhere would mean a household of three could
  never release anything, which is the size at which the setting is most needed.
  Two leaves the chunk one short of target, visible to `under_replicated`, and
  repair puts it back.
* **Heard from, not recorded.** A record from a machine nobody has seen in a
  fortnight is a memory, not a copy, and acting on a memory is how the last copy
  of somebody's file disappears.
* **Heard from about *this chunk*, not merely reachable.** The first version
  asked only whether the machine had answered the phone, which cannot tell a
  peer that still has your data from one that emptied its disk and stayed
  online. The per-`(chunk, device)` timestamp needed to tell them apart was
  already being written on every acknowledgement and was read by nothing. It is
  read now, and one holder must have confirmed that very chunk.

**What the number still does not mean.** Two is a floor on *counting*, and it is
not two independent copies:

* The confirmation is a **claim, not a proof**. A storage challenge is verified
  against a local copy, and a device that released a chunk has none — see §6.4.
  What the second bar buys is the ability to hear "no", not the ability to prove
  "yes".
* Nothing in this code knows about **failure domains**. §5 already argues that
  thirty holders on one power grid are not thirty chances; that argument was
  written about availability and has never been applied here, where correlation
  costs data rather than patience. The fleet this was tested on is the worst
  case: the Pi and the VM are in one house, on one subscription, and the VM runs
  on the box that gives the Pi its connectivity. Two live holders there is one
  power cut. `live_holder_count` counts `DeviceId`s and has no notion of a
  domain; neither does `itsanas-placement`. Until it does, "two copies" is two
  records, and this document should not be read as promising more.

When the check refuses, the device stays over its limit and says so, which is
the correct outcome: an over-full device is a nuisance and a lost file is not.
The consequence, stated rather than buried: **on an account with only one other
machine, nothing is ever released.**

**What was let go of stays away.** A home machine also holds, in its vault, the
sealed chunks the account's other machines pushed to it. `keeping::drain`, which
takes those in between rounds, asks the same choice as the round
(`choose_here`): without it the vault gave back what each round let go of, and the
folder wrote and removed the same files for ever. A file left out is counted as
left out, not as work deferred; a file freed by hand is left out everywhere,
limit or not. A photo a phone sent is freed there the same way, its original
being in the phone's library (`phone_folder::sent`), and a round with a freed
file still here, claimed by enough machines for it to go, challenges the peer and releases, with no limit set too; at most
a thousand are tried a round, another part every five minutes
(`red_team_a_freed_file_leaves_a_device_with_no_limit_once_proved_elsewhere`).
What a sibling pushed waits in the vault until the store has it, and leaves the
vault then (`keep_once`): one content is on a disk once.

Two consequences worth stating rather than discovering:

* **On a device that mirrors a real folder, releasing removes the file from
  disk.** That is what "this device keeps two gigabytes" has to mean, it is what
  selective sync did everywhere before placeholder filesystems, and it is safe
  only because of the refusal above. A file created locally is never released
  before two other machines have it, and a local edit made since is never lost:
  the folder's decision table resolves "edited here, absent from the store" as
  an import, not a delete.

  It is still a file vanishing from somebody's Explorer window, seconds after a
  sync round, with no placeholder left behind — and the fact that `itsanas get`
  brings it back is knowledge only the author of this system has. `keep` and
  `folder` arm independently, so the combination can be reached without either
  command mentioning it. `itsanas keep` now says so, in plain words, at the
  moment the limit is set on a machine with a folder. That is the minimum; a
  placeholder file is the real answer and is not built.
* **`itsanas get` overrides the budget, and the next round may undo it.** An
  explicit request beats a background choice, so the fetch always works; but the
  choice has not changed, so a device short of room will let that content go
  again. On a device that cannot hold the file, "fetch on demand, release later"
  is the only honest behaviour available.

### 11.4 Saying so

A device that lets go of content and does not tell anybody becomes a liar, and
the lie inflates the one number somebody consults before believing their data is
safe. `Request::Dropped` says it outright on the connection that is already
open, and the have/missing exchange catches the rest for free. See §6.5 for why
neither can be left to the audit.

A record is not a copy. Until 2026-12-26 a release read what this machine had
written down of the others, good for a week: three machines of one account that
were never on together each let go of the same file, and none had it any more. A
copy that rests on the account's own machines now goes only when one of them says it
holds each chunk while this one is letting go (`Going::release`), and no machine says
so of what it is letting go of itself, so two that ask each other at once both keep
theirs. What two hosts of other accounts proved they hold goes on that proof: they
let go of nothing without the account's word.
