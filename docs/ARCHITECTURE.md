# ITSaNAS — Global Architecture

> Companion documents: [ROADMAP.md](ROADMAP.md) (what is built vs planned),
> [DESIGN.md](DESIGN.md) (why each mechanism works the way it does),
> [ECONOMICS.md](ECONOMICS.md) (what a member gives and gets),
> [TESTING.md](TESTING.md) (every automated test and what it proves),
> [TEST-USERS.md](TEST-USERS.md) (the published fixture identities).

## 1. What the system is

ITSaNAS is a mutual-storage network. Each member pledges disk space and
bandwidth; in return their files are replicated onto other members' machines.
The defining constraint is that **hosting is blind**: the machine storing your
data has no ability to read it, and no ability to learn anything useful about
it.

Three properties have to hold at once, and each one constrains the design:

| Requirement | What it forces |
| --- | --- |
| A host cannot read what it stores | All encryption is client-side; addresses are blinded; a host never receives a key |
| Devices are frequently offline | Writes cannot require a quorum of the owner's devices; state must be replayable from third parties |
| A user can recover on a fresh machine | Identity must derive from something memorable/portable, not from device state |

## 2. Layer map

```
┌───────────────────────────────────────────────────────────────────────┐
│  itsanas (CLI)   itsanas-android (JNI)   itsanas-ios (C)   …        │
├───────────────────────────────────────────────────────────────────────┤
│  itsanas-node                                                         │
│  keystore, configuration, and one sync round that honours what this   │
│  device keeps. Every shell opens a node the same way, with the same   │
│  passphrase handling and the same refusals                            │
├───────────────────────────────────────────────────────────────────────┤
│  itsanas-sync     itsanas-policy    itsanas-placement                 │
│  version vectors, when to sync,    rendezvous hashing, replica        │
│  op-log merge,    and what a       targets, repair, quota accounting  │
│  conflict         device keeps                                        │
│  materialisation  when it cannot                                      │
│                   keep everything                                     │
├───────────────────────────────────────────────────────────────────────┤
│  itsanas-store   itsanas-folder    itsanas-net                        │
│  FastCDC chunking, blob store,     peer protocol, sessions,           │
│  op-log, index, vault, a synced    proof-of-storage challenges        │
│  directory with a watcher          ├─ itsanas-tls  (device auth)      │
│                                    └─ itsanas-wire (framing)          │
├───────────────────────────────────────────────────────────────────────┤
│  itsanas-discover                  itsanas-crypto                     │
│  signed UDP announcements,         identity, key schedule, sealing,   │
│  no server involved                blinded addressing, keystore       │
└───────────────────────────────────────────────────────────────────────┘
                                    │
                    ┌───────────────┴────────────────┐
                    │  itsanas-coord  (optional)     │
                    │  control plane only, untrusted │
                    └────────────────────────────────┘
```

Every arrow points downward: no lower layer knows about a higher one.
`itsanas-crypto` depends on nothing in this project, which is what makes it
auditable in isolation.

## 2b. One interface, many shells

A feature lives in the library, and a shell draws only what it alone can.

- `itsanas-cli` is a library (`src/lib.rs`, `pub fn run`) with a thin binary
  (`src/main.rs`); another shell links the library and takes what
  `itsanas_cli::shell` names.
- The setup engine and the page it serves on 127.0.0.1 are the only first run and
  settings there are. A shell supplies the two things the engine asks of it: where
  a secret is asked (`SecretPrompt`) and how the node runs in the background
  (`ServiceControl`: the OS service on a computer, the app's own on a phone).
- What a shell lacks is data, not a second page: `Features` names it, the page
  hides every element carrying that `data-feature`, and the routes behind it
  answer 403. What a phone has that a computer lacks (the fingerprint, the keep
  question, mobile data) is in the same table.
- A phone differs where it is a phone: `Answers.phone` skips the synced folder and
  the updater, asks the coordinator for no dial-back, and judges what it may keep
  against what the whole account pledges.
- The words and the passphrase never cross the page: they stay in the shell's own
  screens, which is why those stay native.
- Fixing something on the page or in the engine fixes it on every platform, and the
  French and the theme come with it. `docs/PARITY.md` lists, for every capability,
  which platform has it; `scripts/check-parity.py` reads it against the source.

## 3. Data model

### 3.1 Chunks

A file is split by content-defined chunking (FastCDC; 16 KiB minimum, 64 KiB
average, 256 KiB maximum). Splitting on content rather than offset means
inserting a byte at the start of a large file re-chunks only the neighbourhood
of the edit, not the whole file.

Each chunk is sealed independently:

```
plaintext chunk
   │
   ├─ chunk_id  = BLAKE3_keyed(user.blinding_key, BLAKE3(plaintext))
   │              deterministic for the owner → deduplication works
   │              opaque to everyone else     → host learns nothing
   │
   └─ ciphertext = XChaCha20-Poly1305(
                     key   = BLAKE3_XOF(user.chunk_root, context),
                     nonce = BLAKE3_XOF(user.chunk_root, context ‖ "/nonce"),
                     aad   = version ‖ purpose ‖ owner_id ‖ chunk_id)
```

Sealing is **deterministic**, which buys two things beyond deduplication: an
owner can re-derive exactly the bytes a host should be holding (making audits
possible without keeping a second copy of the ciphertext), and re-uploading
unchanged data is a no-op.

### 3.2 The operation log

This is the mechanism that makes live sync work across offline devices.

Each device keeps an append-only log. Entries are:

```
Put    { path, size, mtime, mode, chunk_ids[], version_vector }
Delete { path, version_vector }
Rename { from, to, version_vector }
```

Entries batch into **segments**: small, sealed, signed objects that replicate to
blind hosts exactly like chunks. A host can order segments by their signed
`(device_id, sequence)` without decrypting a single field.

Each device publishes a signed `Head { user, device, sequence, segment_id,
lamport }` record. Peers discover new work by comparing heads.

### 3.3 Why the log makes offline devices work

```
t0   Pi writes report.pdf  ─────► seals chunks + log segment
t1   Pi pushes both to Alice's laptop and Carol's VM (blind hosts)
t2   Pi powers off
t3   Alice's laptop wakes, sees Pi's head advanced, pulls the segment
     from Carol's VM, replays it, fetches chunks, materialises the file
```

At no point did the Pi need to be online at the same time as the laptop. The
blind hosts acted as a store-and-forward relay for data they could not read.

### 3.3b Whether two machines agree

Two machines whose logs end at the same place must show the same files. Once a
day each asks another of its account where its logs end, as one figure, and when
the two are the same, a figure for each of 256 groups of paths, then the paths
of the groups that differ (`Request::Compare`, peer protocol 17, answered to a
machine of the account alone). A difference found again an hour later is said by
name in `status`, on the page and by `itsanas compare`, with the machine that no
longer shows what its own logs say. When more groups differ than the eight that
are read, the count is said to be "at least". Nothing is put right on the word of
another machine.

One difference a machine puts right by itself, from its own logs. A version
before 0.1.34 set aside the version of a file that lost its name even when both
held the same, and wrote it nowhere: the copy stayed in the index of the machines
that had met both logs, and no other ever listed it. Once after a start and once
a day, after a round or a look at its vault (a phone's rounds are the same code),
a machine looks for files that have the name of a conflict copy and that no log
names (`settle_leftovers`):

| What the copy holds | What becomes of it |
| --- | --- |
| The same as its file | Let go of here, as today's rule makes one file of the two; a machine that had the copy alone keeps the content under the file's name |
| A version its file came after, with no other content ever written apart from it | Let go of here: it is one of the versions of the file |
| Anything else: its file is deleted, in the trash, or was edited over another version | Put in the log at the version it has, so it is a file of every machine; two machines that do it at once write the same |

Letting go writes nothing in the log. The plain copy leaves the synced folder on
the next pass as any file a machine lets go of, which is no delete and does not
count towards the many deletes a pass holds. While a log is not all here, or for
a copy in the trash, nothing is judged; nor while the folder holds deletes that wait for a yes. Tests: `red_team_copies_no_log_names_...`
and its neighbours, `red_team_hundreds_of_leftover_copies_leave_the_folder_...`.

### 3.4 Conflicts

Every entry carries a version vector (`device_id → counter`). Two entries on the
same path are concurrent when neither vector dominates the other. Concurrent
edits are **materialised side by side**:

```
report.pdf
report.conflict-a3f21c8d0e91-7.pdf
```

Nothing is silently overwritten and nothing is discarded. Deletes are
tombstones, garbage-collected only after a retention window, so a delete that
raced with an edit cannot destroy the edit.

## 4. Placement and durability

### 4.1 Where a chunk goes

Placement uses **rendezvous (highest-random-weight) hashing** over the signed
node set, weighted by pledged capacity:

```
slots(node)        = clamp(pledge / smallest pledge in the swarm, 1, 64)
score(node, chunk) = max over its slots of BLAKE3(node ‖ slot ‖ owner ‖ chunk)
replicas           = top R nodes by score
```

**No floating point, deliberately.** The textbook weighted formula is
`weight / -ln(uniform_hash(…))`, and `f64::ln` is the platform's libm: two
machines can differ in the last unit in the last place, and when two candidates
land that close the Pi and the laptop disagree about where a chunk lives —
silently, permanently, with no error. Taking the maximum over integer slots
gives the same proportionality (the chance of holding the swarm's highest hash
is exactly a node's share of the slots) computed identically everywhere.

Properties that matter here:

- **Deterministic.** Any node computes the same placement from the same node
  set, so no agreement protocol is needed for "where does this live".
- **Minimal churn.** Adding or removing a node moves only the chunks that node
  should own, not a reshuffle of the whole keyspace.
- **Owner affinity.** A user's own devices are always preferred replicas, so
  reading your own data never depends on anyone else being online.

**Availability, behind a switch.** The configuration line
`placement = everyone | measured` (default `everyone`) chooses. `everyone` offers
every chunk to every host reached and weights by pledged capacity and nothing
else, so nothing guarantees a replica lands somewhere reachable while your own
machines sleep. `measured` weights by what this device measured of each host
(a 28-day ring per device, always recorded and shown by `status` in both modes)
and wants a chunk on hosts until two other accounts hold it and the chance that
none is reachable is at most 1 %. A host asked to make room may be told by peer
protocol 10 (`MayEvict`) that it can evict a chunk of that same account; that
marks, and never deletes. Durability and availability are separate purchases;
[ECONOMICS.md](ECONOMICS.md) §2 has the arithmetic, and `measured` has not run on
the fleet.

Since peer protocol 11 a host also keeps the claims devices presented to it
and hands an account its own (`Request::Claims`), and every node applies a
device's chain only once that device is on its account's roster: a claim
signed by the account's key (HANDOVER §10 7).

### 4.2 Redundancy

v1 uses plain replication, default factor **3**, minimum 2. The shard interface
is deliberately shaped for Reed–Solomon so that erasure coding can replace
replication once a swarm has enough independent nodes — RS(4,2) gives the same
two-failure tolerance at 1.5× overhead instead of 3×.

### 4.3 Where a replica is, as opposed to where it should be

Rendezvous hashing says where a chunk *should* live. Where it *does* live is
recorded by the owner, in a `HOLDERS` table alongside the index, filled on every
sync round from what a peer says it already has.

This replaced a coordinator-published node set, and it is strictly smaller: no
membership to agree, no epoch to pin, and nothing that stops working when the
coordinator does. [DESIGN.md](DESIGN.md) §8 has the argument for why ITSaNAS
never needed global agreement here — every chunk has exactly one owner, who
already keeps a log of it.

`itsanas status` reports it as the question it answers:

```text
is it anywhere else?
  NO             1 of 1 chunks exist only on this machine
  below target   1 chunks are on fewer than 3 machines
```

### 4.4 Repair

A background loop tracks live replica counts. A chunk below target replication —
because a node left, or has been unreachable past a threshold — is re-pushed to
the next-best nodes by rendezvous score.

> **Planning only.** `placement::repair::plan` computes what should be pushed
> where, deterministically, and is tested. Nothing calls it: building the census
> it needs means querying every peer about what it holds, which needs the node
> set the coordinator would publish. The daemon runs no repair loop.

### 4.5 Proof of storage

Hosts are challenged periodically:

```
verifier → host:  chunk_id, random nonce
host     → verifier: BLAKE3_keyed(nonce, ciphertext)
```

The verifier re-derives the expected ciphertext locally (deterministic sealing
makes this possible) and compares. A host that discarded the data, or corrupted
it, cannot answer.

The daemon audits every peer it contacts, a handful of chunks per round,
working through the acknowledgements it has least recently confirmed. A host
that cannot answer has that record withdrawn, so the chunk immediately counts as
under-replicated and the same round re-uploads it. Nothing is deleted and nobody
is blocked — a failed challenge withdraws evidence, it does not punish.

> **What a passing challenge does not prove:** that the host will still have the
> bytes tomorrow, or that it is not fetching them from another replica just in
> time. Challenges raise the cost of lying without eliminating it, and the real
> protection is replication across parties with no reason to collude.
>
> **What is still missing:** a record of *repeated* failure. A host that fails
> every audit is corrected every round and is never remembered as unreliable, so
> nothing yet stops a node choosing it again.

## 5. The coordinator

Optional, and deliberately minimal. Intended to run on a small OVH VPS or an ARM
VM on a Freebox Delta.

> **Machines on one network need no coordinator at all.** `itsanas-discover`
> finds them with signed UDP announcements; see §6.1. What follows is only about
> reaching a machine on a *different* network.
>
> **Built**, as `itsanas-coordinator`. It does the two jobs below and nothing
> else: the node set it once published was cancelled, because placement is
> recorded by the owner — see [DESIGN.md](DESIGN.md) §8. Several of them can answer for one network:
> [LEDGER.md](LEDGER.md).

**What it does**

1. Account directory: `username → user public key`. Prevents name squatting and
   impersonation.
2. Presence: which device keys belong to which user, pledged capacity, last
   seen, reachable addresses.
3. Stores each user's opaque, passphrase-encrypted **escrow blob**, so a fresh
   machine can be restored with a username and a passphrase. This is the one
   job where a central component beats a distributed one, because it is the
   only place a rate limit can exist — see [DESIGN.md](DESIGN.md) §8.

It no longer publishes a node set, and it never held accounting state. Both were
removed rather than implemented.

**Relaying.** A node nobody can dial parks a connection on a reachable peer
(`Request::Park`), and a caller asks that peer to splice the two
(`Request::Splice`, `crates/itsanas-net/src/relay.rs`). The relay carries only
ciphertext, within bounded parks, splices and a shared rate. A node behind NAT
can also push, and `session::drain_vault` means the node it pushed to still
applies what arrived.

**What it explicitly cannot do**

- Read plaintext — it never receives a key or a decryptable object.
- Forge a user's data — every log segment and head is signed by the user's
  device key, which the coordinator does not hold.
- Read the escrow blob — it is Argon2id-sealed under a passphrase the
  coordinator never sees.

**What a stranger learns about names, and at what price:** `GetEscrow`
answers a decoy for a name with nothing, so a recovery attempt says nothing
of the name; an invite-only coordinator checks the code before the name;
`Lookup` answers anybody, since setup asks it before a machine has an
identity. Every question about a name is counted per address
(`NAME_QUESTIONS` an hour, an IPv6 address by its /64 and by its /48) and
none is answered before `NAME_ANSWER_FLOOR`, so a list costs addresses and
time rather than nothing. The tests are listed in ROADMAP, "Names a stranger can
list, and a censored path".

**What a compromised coordinator can do:** deny service, lie about who is
online, and attempt to partition the swarm. Mitigations: peers pin the node set
they last saw and treat unexplained shrinkage as an alert condition rather than
as truth. It is also who says which account a name is: what is given *by name* to
another account (a shared folder, room) goes to the one it answers with. The code
of the account, which the person reads on their own side and gives by another way,
is what settles it: typed after the name (`camille#1f2e3d4c5b6a`), it is held to,
and a name that was another account's here is given nothing without it.

The whole surface is control-plane, which is what keeps it replaceable by a DHT
later without touching a single byte of the data plane.

## 6. Transport

### 6.1 Finding a peer

On one network, nothing central is involved. A node broadcasts a fixed 147-byte
announcement on UDP 21037, signed by its device key. Since a `DeviceId` *is* the
Ed25519 verifying key, any receiver verifies it with no prior contact, so nobody
can advertise a device they do not hold.

The address is deliberately **not** in the packet — only the port is, and the
address comes from the UDP source, so a node cannot advertise a machine other
than itself. What is discovered is then dialled with the announcing device
pinned, so an address answering as somebody else is refused: discovery says who
*might* be worth talking to and never says who somebody *is*.

Across networks, a coordinator supplies addresses, each signed by the device
that published it (`SignedPeers`). A client checks every signature and drops
what fails, so a coordinator can withhold an address or hand out one a device
has since left. It can invent one only by pretending to predate signed lists,
and a node that has seen it sign does not fall for that, across restarts too
(the memory is kept in `<home>/address-book` with the signed addresses); a node that has not
reads the unsigned list and says so in its log. A signature says where a
device is and not whose, so the list also carries each device's owner-signed
claim (`ClaimedPeers`), and a client keeps only rows whose claim is a live one
of the account it asked about. One older than that hangs up on the question;
the client then reads `SignedPeers` and keeps nothing it could relay, which is
what gossip (§8 0o 2b.3) will need the claim for -- but that read does not
check whose a machine is, so a coordinator that hangs up on purpose can still
list another account's genuine machines as yours. The cost is a connect
timeout per such row, bounded by the address book, and none of them is ever
relayed. The book keeps each checked claim beside its address, re-checks it
against this node's account on load, and `Contact::relayable` hands out only
addresses that have both. Since peer protocol 6 a machine asks every machine
of its book, after syncing with it, where the others are
(`Request::Presences`). The answer goes only to a device the answering book
holds with this account's claim -- the device TLS proved, never one the
request names -- and each row is kept only if both signatures check out for
this account, its device is already in the book (a relay refreshes addresses
and never introduces a machine, so a withdrawn one cannot be replayed back),
and neither its claim nor its presence is older than what the book holds. A
kept row has never worked, so it is dialled after every address that has.
A private (RFC 1918) address of the book is dialled only for a machine
local discovery heard here within its expiry: two houses numbered 192.168.1.x
are not one network (hand test, 2026-10-22). Not hearing a machine is weak
evidence, though -- another VLAN, a VPN at 10.x, a Wi-Fi filtering multicast --
so the gate is open while discovery warms up (its first 60 s), at one round in
six (`PRIVATE_PROBE_EVERY`, about one connect timeout per such address every
half hour at the default round), and for an address that answered, until it
fails (red team, 2026-10-23). A beacon copy heard over a virtual adapter
refreshes nothing, so a replay there does not keep a machine "heard".
That is the only discovery job
left for it, and [DESIGN.md](DESIGN.md) §8 explains why it is not worth replacing
with a DHT at this size.

### 6.2 The connection

TLS 1.3 over TCP, with mutual authentication by device key and no certificate
authority.

Authentication sits *above* TLS rather than inside the certificate. Certificates
are anonymous and regenerated every start-up; each side proves itself by signing
the TLS session's **exporter value** with its device key. A man in the middle who
terminates TLS has two sessions with two different exporters, so a proof from one
is worthless in the other and they cannot produce their own. Two consequences:
no X.509 parsing anywhere in the trusted path, and an observer cannot correlate
two connections by their certificates.

Dialling pins the expected device id wherever one is known, so an address that
resolves to the wrong machine is refused rather than trusted — the coordinator
hands out addresses and is not trusted to say who lives at one.

**A listener anybody can reach.** A node's port is meant to be forwardable, so
the listener assumes strangers: a thread per connection, at most 32 at once, 8
from one IP address (an IPv6 /64) and 4 for one proven device key, and 15 seconds in total to
finish the handshake — a per-read timeout alone let a caller trickle bytes and
hold a slot for ever. Storing is the one thing still done one request at a
time, so that concurrent offers cannot overfill a pledge. The coordinator's
listener has the same deadline and a per-address cap.

**Behind NAT.** The daemon first asks the home router to open its port, by UPnP
IGD (`crates/itsanas-cli/src/upnp.rs`) and then NAT-PMP
(`crates/itsanas-cli/src/natpmp.rs`); failing both, it parks on a relay (above).
A node that only ever accepts connections still learns what was pushed to it
(`session::drain_vault`), so work flows both ways as long as one side can dial.
Hole punching is not built; it would want QUIC.

**What is built instead, since 2026-09-18, is the cheap half of the same
problem**: being dialable on purpose rather than by luck. `announce` in the
configuration is the address that reaches a machine from another network -- a
forwarded port, or a global IPv6 address -- and is published verbatim, port
included, instead of the address the node reached the coordinator from. A
wildcard `listen` takes a dual-stack socket on Unix, so a node accepts IPv6
callers as well as IPv4 ones -- **not on Windows**, where clearing
`IPV6_V6ONLY` means building the socket by hand and a hand-built socket there
loses `SO_EXCLUSIVEADDRUSE`, the option that stops another local process binding
this node's port and taking its traffic. A Windows node therefore keeps the IPv4
listener and cannot be dialled over IPv6; the trade was made knowingly, because
the machines that must be dialable in this fleet are the Linux ones that stay at
home. A name is dialled at *every* address it resolves to, not
only the first, because a dual-stack name whose IPv6 route is blocked would
otherwise read as the peer being down; and a connection attempt is given five
seconds rather than thirty, because a machine away from home is handed several
addresses that cannot answer and the round has a budget.

The order matters as much as the addresses: a lookup puts the addresses that can
work from anywhere before the ones only their own LAN can dial. That judgement
is the *receiver's*, never a claim in the presence -- the same rule as the one
that keeps a peer's clock out of ordering.

**Whether anybody can reach *you* is a question you cannot answer yourself**, and
since 2026-09-18 the system answers it rather than leaving a member to guess. A
node knows it reached the coordinator, because it just did; nothing tells it
whether the router in front of it forwards anything, and a member whose forward
is wrong looks exactly like one who is switched off.

Two sources, in order of cost. The **free** one is what already arrived: the
listener counts connections by whether their source address is private or
public, so a connection from outside is proof the way in works and costs nothing
to notice; for parking, only one that came over IPv4 counts. The **paid** one is `Request::CheckMe`, which makes the coordinator
dial the address this device *announced* — never one the caller names — and
complete a device-authenticated handshake, because an open port proves something
is there and a handshake proves it is you. A forward pointing at the wrong
machine on the LAN is an open port.

It is asked when the answer can have changed — a new published address, or
`itsanas doctor` — and never on a timer. The coordinator allows one per device
per hour, four at once, three seconds each. `itsanas doctor` prints the whole
picture in the order that makes the next line worth reading: can I get out, can
anybody get in, and would the addresses I was given be dialable from where I am
standing.

**What a round costs the centre**, because that is the number that decides
whether this design survives a thousand members: a round used to dial the
coordinator **twice**, once to announce and once to list — 576 connections per
node per day at the default interval, from machines usually sitting on one LAN
that had already found each other by broadcast. Then once. Since 2026-09-29 a
round dials it only when something is owed (`itsanas_node::contact`): a
publication at start, when the machine's address changes, and hourly so that a
presence never expires under a running node, with the account's devices read on
that same connection. A machine that never moves
makes 24 connections a day instead of 288; 3000 of them make 72 000, under one
a second. What stays is the hourly read, so a machine enrolled
elsewhere is learned within the hour, not at once. The one read on a
connection of its own follows a round in which a machine of the account
answered at none of the addresses held for it: it may have moved or restarted
on another port, so the next round asks, two minutes after the last read
(`REREAD_AFTER_MISS`; a hand test of 2026-10-22 waited up to an hour for a
key whose daemon ran on a port other than the one it registered). Each read
asked for while that machine is still missing, answered or not, doubles the
wait -- 2 minutes, 4, 8, 16, 32 -- up to the hour, where it meets the read
the publication makes anyway; a read that lists a new address for it, or the
machine answering again, puts the wait back to two minutes -- at most once per
ten minutes (`RESET_FLOOR`, red team 2026-10-23), since both are somebody
else's word: a machine answering one round in two beside a coordinator listing
a new port at every read cost 719 reads a day at 30 s rounds, and now at most
432 (three per ten minutes), and no more than one per round at the default
five minutes. A machine that
stays off therefore costs each of its peers about four extra connections,
then nothing: 27 reads in its first day instead of 24, not the 288 a fixed
two-minute wait would cost at the default round. The price is that a machine
that comes back on a new port after more than an hour away is found at the
next hourly read, not within two rounds. Since peer protocol 6 the
machines of one account also hand each other the signed addresses they hold,
but only of machines already known: a new machine is learned from the read,
which is why the read stays hourly ([HANDOVER.md](HANDOVER.md) §8 0o 2b, item 4).


## 7. Operational behaviour

The daemon is meant to be invisible: a folder that syncs. Invisible systems fail
silently, so the daemon should raise explicit alerts on the conditions below.

> **One row is built (2026-10-23):** fewer complete copies elsewhere than
> `SAFE_COPIES`, past a grace of two intervals when it follows a safe state
> and at once otherwise, turns the tray red or orange and raises one desktop
> notification (`safety.rs`, MVP.md test L). The trays also show a daemon that
> stopped writing its snapshot (`stale`) and a disk short of its pledge
> (`short`). **Two more (2026-10-30):** rounds that reached no other machine
> for the larger of six hours and twelve intervals turn the tray orange with
> one notification (`isolated`; the header's `reached T`), and a vault that
> refused the daemon's once-a-round write probe turns it orange and makes
> `status` say CANNOT KEEP and why (`unwritable`). **Two more (2026-11-03):**
> a machine that failed its last storage challenge (`failing`) and a disk below
> the reserve (`lowdisk`), orange with one notification, also on the phone.
> This table is the specification.

Conditions that must eventually alert:

| Condition | Why it matters |
| --- | --- |
| Online node count below the replication floor | New writes cannot reach their durability target. ✅ as `exposed`: a write made while a machine is off leaves fewer complete copies, which reads `exposed` past its grace (`red_team_a_write_made_while_a_machine_is_off_reads_exposed`) |
| Any chunk below minimum replicas past a grace period | Data is one failure from loss. ✅ as "fewer than two complete copies elsewhere" (the tray and a notification) |
| No successful sync round in *N* minutes | Sync is broken, not merely quiet. ✅ as "no round reached another machine" for max(6 h, 12 intervals) (`isolated`: the tray and a notification) |
| A proof-of-storage challenge fails | A host is not holding what it claims. ✅ `failing`: the tray and a notification until an answered round pays it off, `status` names the machine, the phone says how many |
| Local pledged space exhausted or unwritable | Node can no longer meet its side of the bargain. ✅ both: free space short of the pledge (`short`) and a vault that refuses the write probe (`unwritable`), the tray orange and `status` CANNOT KEEP |
| Many files of the synced folder rewritten or gone at once (over 20 rewritten within an hour and a quarter of the folder, or over 500; over 5 gone and half of it) | A program that encrypts files looks like this, and so does a folder emptied by mistake: the account would follow it on every machine. ✅ `held`: the pass takes none of them in, the tray and a notification, and the page asks whether they are meant or are to be put back (`itsanas_folder::rush`, `red_team_a_folder_rewritten_little_by_little_is_held`); files replaced under other names count, what was counted outlives a restart, and what cannot be put back yet is tried again for a week (`red_team_files_not_put_back_yet_are_not_forgotten`). A machine that backs up a program (app mode) holds nothing: its data is rewritten whole every night and nobody is there to answer |
| Local free space below reserve | Host is about to start failing writes. ✅ `lowdisk`, on the home's disk or the vault's: the tray and a notification, a line on the phone |
| A machine of the account unheard for over 30 hours (`SILENT_AFTER`: a phone on mobile data rounds once a day) | What it wrote since is on it alone. ✅ `unseen`: the tray orange, and `status` names it, "not seen for N h: its files since then are not backed up here" (`red_team_a_machine_long_unseen_is_never_drawn_green`). Past a week (`RESTING_AFTER`) it is resting: no longer orange, one calm line with `itsanas device forget` (`red_team_a_machine_resting_past_a_week_no_longer_turns_the_icon_orange`) |

## 8. What is deliberately not protected

Being explicit about the limits is part of the design:

- **Object sizes and counts** are visible to a host. Hiding them needs padding
  and cover traffic; that is a deliberate non-goal for now.
- **Access timing** is visible. A host can see when you read or write, though
  not what.
- **Availability** is not guaranteed against a fully offline swarm. Your own
  devices always hold your own data, so you are never locked out of your files,
  but replication targets need peers.
- **A published test identity is not protected at all** — by design. See
  [TEST-USERS.md](TEST-USERS.md).
