# The Bargain

What a member gives, what they get, and what happens when they stop giving.

This document exists because the project had a hole in exactly this shape: the
code could store a stranger's data and could refuse to store more than a
configured limit, and that was the whole of the "mutual" in mutual storage.
Nothing measured who owed whom, nothing noticed a member who took without
giving, and nothing decided what to do about it.

Everything here is a decision, not a description. Where a decision is arbitrary,
it says so. Where it is forced by arithmetic, the arithmetic is shown.

> **This is a specification, and most of it is not built yet.** Reading a
> mechanism here does not mean the code does it. Every section carries one of
> these markers, and the rule for the whole document is that an unmarked
> present-tense sentence is a bug in the document:
>
> | Marker | Meaning |
> | --- | --- |
> | ✅ **built** | Implemented and covered by tests named in [TESTING.md](TESTING.md) |
> | 🟨 **partly built** | The rule exists in code; the thing that would apply it does not |
> | ⬜ **specified only** | Decided here, no code. Nothing enforces it today |
>
> [ROADMAP.md](ROADMAP.md) is the authority on status; if the two disagree,
> ROADMAP is right.

---

## 1. The core exchange ✅ **built: each host enforces it, promises up to 3/10**

> **Correction, 2026-09-11.** This section used to be marked ✅ built. What is
> built is the *rule* and its *local* enforcement: `itsanas keep`, `itsanas
> space --apply` and the provisioners refuse a figure the pledge has not earned,
> and since 2026-09-28 every write -- `put`, the synced folder, the phone --
> refuses a file that would take the account past it.
> What is not built is anything that makes a **modified client** obey it.
> `accounting::assess()` — the function that turns a member's pledge, usage and
> availability into a standing — is called only from its own tests; so are
> `Directory::report_usage`, `set_over_since` and `tick`. A client that deletes
> the local check keeps whatever it likes, and no host or coordinator notices.
> The one live network-side limit is a host refusing to store beyond *its own*
> pledge, which protects that host and says nothing about the balance of the
> network. Found by an adversarial sweep that asked "what does a rebuilt client
> get away with?"; the fix is the bilateral ledger in §3, which is specified and
> not written.
>
> **2026-10-04, hosts bound accounts (§8 1c, first part).** A device now
> presents its account's signed claim before storing, and a host holds for an
> account at most three sevenths of the pledges its devices claim -- of what
> they have proved they host for it, once its audits contradict the offer.
> Credit on the claim alone is immediate (Nicolas's rule) but shared: what goes
> beyond what proof earns comes, for every account together, out of 3/10 of
> the host's pledge. Still 🟨: the claim is signed with the account key every
> node holds, so the pledge is the account's own word until a host tests it.
> Since 2026-10-05 a host does, on the devices it dials: one that refused its
> chunks for a full pledge within the hour counts for what it proved, not what
> it claimed. A device behind a router is never dialled, so never tested. A
> withdrawn device can no longer re-sign its way back: a host asks the
> coordinator before storing for another account's device, and stores
> nothing for one it cannot confirm (2026-10-05). A client without claims is refused, so every machine
> updates together (`PROTOCOL_WITH_CLAIMS`, peer protocol 7).
>
> **2026-10-05, back to ✅ (HANDOVER §8 1c).** A rebuilt client no longer
> keeps what it likes: the hosts that store for it bound it. What it still
> gets, named rather than hidden: on a host that never dials it, its pledge
> is a promise, and promises share 3/10 of that host's pledge, first come;
> a withdrawn device stores up to an hour past its withdrawal (two with the
> coordinator silent); and the bound is per host -- `accounting::assess`
> is still called only from its tests, so there is no network-wide
> standing (that is §3's bilateral ledger, ⬜). Tests:
> `red_team_an_account_stores_at_most_three_sevenths_of_its_pledge`,
> `red_team_a_giant_self_signed_claim_takes_at_most_the_share_lent_on_promises`,
> `red_team_a_terabyte_claim_from_a_device_that_refused_this_host_loses_its_credit`,
> `red_team_a_withdrawn_device_that_re_signs_stores_nothing_on_a_host`; the
> rest in ROADMAP, "Known ceilings".

> **Lend seven parts to keep three.**

A member who wants `S` bytes of their own data protected offers the network
`7/3 × S` bytes of their own disk: a **30/70 split** of everything the machine
commits. It is `accounting::Split::DEFAULT` and it is a *default*, not a
constant — a configuration field may make it stricter, never more generous.

### Why seven thirds, and not the three this section used to say

It is not arbitrary, and the number it replaced was wrong in a way worth writing
down rather than quietly correcting. The naive arithmetic: with a replication
factor of `R` the network must physically hold `R × S` for every `S` a member
stores, so every member should pledge `C × S` with `C = R`. Three replicas,
pledge three times. That is where `C = 3` came from, and it is half again more
than the network needs.

`REPLICATION_TARGET = 3` counts **machines, the owner's own included** — see
`store/src/lib.rs` and `holders.rs`, and the `a_target_counts_this_device_so_three_asks_for_two_elsewhere`
test that pins it. For data the owner keeps locally, the copies *other people*
hold are therefore `R − 1`:

```
network capacity needed   =  (R − 1) × S  =  2S
network capacity offered  =  C × S
balanced when             =>  C = R − 1 = 2        (a 33/67 split)
```

So break-even is two, and `C = 7/3` — the 30/70 split — sits about a sixth above
it. That sixth is the headroom for machines that are asleep, for sealing
overhead and for the operation log; `C = 2` exactly would leave none, and
anything below it is a network that has promised more than it can hold, which
will discover this by losing files.

**Where this stops being true, and why the split is a value.** Data a device has
*released* — a phone under `keep`, holding nothing of its own locally — costs the
network all three copies, and only `C = 3` breaks even on that. A network of
phones should therefore set a stricter split, which is what the configuration
field is for. Stricter only: until the network enforces the split, `itsanas
keep` and the write path are the places it is applied, and a field that could loosen it would
switch that off from a text editor. The default assumes machines that keep their own data. If the
membership ever stops looking like that, the value may have to depend on how
much of an account is held locally rather than being one number per network.

### What this is not

It is not a market, a currency, or a reputation score. There is no price, no
trading, and no way to buy your way out of contributing. Those are interesting
and they are all a second system to secure and get wrong. The rule is one
number, checkable by anyone with the node set, and a member can verify their own
standing without asking permission.

---

## 2. The uptime problem, which is bigger than it looks 🟨 **partly built**

Nicolas's observation, which turned out to be structural rather than a detail:

> *a laptop can store data, but you cannot expect it to be online more than a
> quarter of the day*

Bytes on a machine that is usually off are not worth the same as bytes on a
machine that is always on. Pretending otherwise makes the whole accounting a
fiction. But the honest version is worse than "worth less" — it is worth
working out how much worse.

### The arithmetic nobody wants

For a chunk with `R` replicas on hosts each online a fraction `u` of the time,
the chance that **none** of them is reachable right now is `(1 - u)^R`. To read
a file with probability `A`:

```
R  =  ln(1 - A) / ln(1 - u)
```

| Host availability `u` | Replicas needed for 99% read availability |
| --- | --- |
| 0.99 (a server) | 1 |
| 0.90 (a NAS that reboots) | 2 |
| 0.50 (a desktop) | 7 |
| **0.25 (a laptop)** | **16** |
| 0.10 (a laptop that travels) | 44 |

Sixteen replicas is not a tuning problem. It is a different system. A network of
laptops alone cannot offer read-on-demand at any sane storage cost, and any
design that claims otherwise is either lying or quietly accepting that your
files are often unavailable.

### The consequence: durability and availability are separate purchases

They have been conflated throughout this project so far, and they should not be.

- **Durability** — the data is not lost. Needs `R = 3` distinct nodes. Uptime is
  irrelevant: a switched-off laptop still holds its bytes.
- **Availability** — you can read it *now*. Needs at least one replica on a node
  that is actually up.

So the rule becomes two rules:

> **Three replicas for durability. At least one of them on a high-availability
> node — an *anchor* — for availability.**

An anchor is any node whose measured availability exceeds
`ANCHOR_AVAILABILITY` (0.90). A Raspberry Pi that stays on qualifies. A VPS
qualifies. A laptop does not.

This makes Nicolas's "reserve" idea — his own always-on equipment absorbing the
uncertainty of everyone else's laptops — **not a nice-to-have but the thing that
makes the network work at all**. The decision that follows is that it must be a
first-class placement rule rather than a special-cased favour: any member who
runs an always-on machine becomes an anchor automatically, with no
configuration, no blessing and no central decision.

> 🟨 **Built another way, behind a switch.** `accounting.rs` still computes
> `is_anchor` and `has_anchor` from the coordinator's measured availability, and
> only to label a member's standing; placement does not read them.
> `placement = measured` (default `everyone`, which is unchanged) places by what
> *this device* measured: a chunk is wanted on hosts until it has copies on two
> other accounts and a probability of at most 1 % that none of its holders is
> reachable (`two_proven_reliable_accounts_satisfy_the_goal`,
> `correlated_hosts_need_more_copies_than_independent_ones_with_the_same_averages`).
> There is no 0.90 threshold: see [DESIGN.md](DESIGN.md) §5, "Anchors". ⬜ Not run
> on the fleet, and with the default nothing guarantees that one replica lands
> on a machine that is up.

### A network with no anchors ⬜ **specified only**

The intended behaviour: placement falls back to three replicas chosen normally,
the coordinator marks the swarm `anchorless`, and clients warn that files may be
unreadable when peers are asleep. (With `placement = measured` the nearest
thing that runs is `status` saying how many chunks are below their goal of copies
(`measured_shows_the_short_queue_and_the_census_slice`) and the copy cap of 12;
and, since 2026-10-19, a `warning` line in `status` for the chunks no host left
can make 99 % reachable, saying those files may be unreadable while the other
machines are off (`red_team_a_network_that_cannot_reach_99_percent_says_so`,
`red_team_a_census_counts_the_chunks_no_host_can_make_reachable`). The
coordinator's `anchorless` marking of the swarm is still not built.) Data stays safe; it is just not always
reachable, and the member is told so. Failing loudly is the whole point — the
alternative is discovering it at the moment you need a file.

The warning exists only in `measured`. Placement has no anchor concept, so with
the default `placement = everyone` **every swarm is the anchorless case and
nothing says so**; with `measured`, `status` names the chunks no host can make
99 % reachable in a `warning` line, on the CLI only (not on Android, not in the
tray). That is the honest reading of the current state: durability is
implemented, availability is opt-in, and the silence is the part to fix first —
before the placement rule, because a wrong belief about availability is worse
than a known absence of it.

---

## 3. What a pledge is actually worth 🟨 **partly built**

> **Superseded in part.** This section originally described a *global* ledger:
> a coordinator measuring everyone's availability, computing everyone's
> entitlement, and publishing the result. That needs a trusted accountant, which
> is the one role the rest of the design refuses to grant anybody, and it was
> giving the coordinator a job it should never have had.
>
> The direction is now **bilateral** — each pair of members tracks what it holds
> for the other — with the arithmetic below kept as a member's **self-assessment**
> of their own standing, which needs nobody's cooperation. See
> [DESIGN.md](DESIGN.md) §8 for the full argument and §4 below for what changes.

```
effective contribution  =  pledged bytes × availability
entitlement             =  effective contribution × 30 ÷ 70
```

A 1 TB always-on Pi contributes 1 TB and earns 428 GB. A 1 TB laptop online a
quarter of the time contributes 250 GB and earns 107 GB.

That is harsh, and it is correct. The alternative — counting laptop bytes at
face value — means the network promises durability it cannot deliver, and the
people who discover this are the ones who lose files.

### Bilateral, not global ⬜ **specified only**

> **Decided 2026-10-05 (Nicolas):** bilateral, with occasional checks
> against the coordinator so ledgers cannot drift unseen. Not built.

Two members who host for each other each keep one number per counterparty:

```
what I hold for them   —   what they hold for me
```

Both sides can compute it, neither can forge the other's view of it, and no
third party is consulted. If it goes badly out of balance the injured side stops
accepting new data from the other. That is BitTorrent's tit-for-tat, which has
survived twenty years on an openly hostile network.

Two properties fall out of it that the global model had to be told explicitly:

- **The split appears on its own.** Wanting three copies of 100 GB — one of them
  the one already on your own disk — means finding **two** counterparties and
  giving each of them 100 GB back. That is a ratio of two, which is the 33/67
  break-even §1 derives; the 30/70 default is that plus slack. Note that the
  bilateral model arrives at it without being told, and that it arrives at *two*
  rather than the three the global model was wrongly told for months.
- **Availability needs no third-party measurement.** A peer that is never
  reachable is worth nothing to you, and you can see that yourself. Each side
  measures the other directly, and nobody is in a position to lie to them about
  it.

What this costs: matching is less efficient. There is no common pot to draw
from, so a member has to find counterparties who want roughly what they want.
At the scale of a household, or a few friends, that is not a problem — and by
the time it is, there are enough members for it to be solvable in ways that do
not exist yet at three.

### How availability is measured, and who can lie about it

A member computes their **own** availability from their own uptime, and that
needs nobody. Where a coordinator is used, it also observes presence and can
publish an estimate — `Directory::tick` measures this from observed presence
rather than accepting a claim, and is tested — and a coordinator that does so is
in a position to lie: inflating a
colluder's availability lets them store more than they contribute; deflating an
honest member's is denial of service.

This is tolerated, deliberately, and bounded:

- A dishonest coordinator can already refuse to list a member at all. Lying
  about a number is not a *new* power, it is a smaller version of one the threat
  model already grants.
- The damage is economic, never confidential and never destructive. No amount of
  lying about uptime lets anyone read a byte or delete one.
- **Nothing a coordinator says reaches placement.** This is a rule, not an
  accident: the decision that risks *data* must never depend on a number an
  untrusted party produced. An owner records which peers hold each of its
  chunks, from peers it has itself reached — see [DESIGN.md](DESIGN.md) §8. The
  *recording* is built. The *choosing* is built behind `placement = measured`
  (default `everyone`, "offer to every peer", correct by accident at a
  household size), and its availability input is what this device measured
  from its own sessions, never a number a coordinator or another peer reported
  (`unknown_availability_counts_as_unreachable`,
  `red_team_a_stranger_never_gets_a_ring`). A lie about uptime can therefore
  cost fairness and cannot cost a replica.

  > Owner-recorded placement is **built**: the `HOLDERS` table records which
  > peers hold each chunk, filled on every sync round, and `itsanas status`
  > reports whether the data exists anywhere but this disk.
  >
  > The reliability input — hosts that answered **this node's own** storage
  > challenges, which no third party can forge — is read by `measured`: only a
  > holder with a passed audit, not paused, counts, and extra ranking weight
  > goes only to such hosts with a week of history
  > (`red_team_an_unproven_holder_satisfies_nothing`,
  > `red_team_ranking_weight_goes_only_to_proven_hosts_with_a_week_of_history`).
- Members pin the last node set they saw and can change coordinator without
  losing anything, because the coordinator holds no data and no keys.

Availability is clamped to `[0.05, 1.0]`. The floor stops a member who has been
offline for a month from having their entitlement collapse to zero and being
declared in default the moment they come back — a punishment for going on
holiday.

---

## 4. Reducing what you offer ⬜ **specified only**

A member may lower their pledge at any time. Nobody should be trapped in a
network by their own disk.

What must never happen: their peers' data silently disappearing because someone
wanted their disk back.

**Lowering the pledge below what is already stored is allowed.** The node keeps
serving everything it already accepted and simply accepts nothing new. It stays
a good citizen for the data it already holds while draining naturally as peers
delete files and repair moves replicas elsewhere.

A node that wants its space back *now* uses `itsanas evict`. **This command does
not exist**; what follows is the specification for it. Today, lowering a pledge
is the only exit, and it drains at whatever rate peers delete files:

1. announces the eviction to the coordinator, so repair can start immediately;
2. keeps serving every affected chunk for `EVICTION_NOTICE` (7 days) while other
   nodes take copies;
3. only then deletes, and only chunks confirmed to be at or above the
   replication floor elsewhere.

A node that simply vanishes gets none of this, which is why repair exists. The
notice period is the difference between leaving politely and leaving rudely, and
the network survives both — it just does more work for the second.

What exists today is most of politeness: `itsanas leave`, run with the
daemon stopped, first asks every owner to stop counting this device and to
re-place what rests on it alone (`Draining`, peer protocol 8; asked again every
minute for `--drain-for` minutes, 30 by default, 120 at most; the owner stops
counting it for at most two hours, so an interrupted drain cannot exclude it
for ever -- `red_team_a_draining_holder_stops_counting_so_repair_starts_before_it_goes`,
`red_team_a_drain_expires_and_cannot_exclude_a_holder_for_a_week`,
`red_team_a_draining_notice_uncounts_only_the_caller`). It never refuses to
finish, and its last sentence gives counts only, never an owner's name; an owner
it could not ask is not counted as done
(`red_team_a_drain_never_counts_an_owner_it_could_not_ask_as_done`). Then it
tells every peer that keeps a ledger about this device to stop
counting it (`red_team_a_leaving_notice_withdraws_only_the_caller`), so repair
starts at once instead of after the seven days a silence takes to be noticed,
and the coordinator records the departure apart from a silence
(`a_departure_is_recorded_apart_from_a_silence`). It does **not** keep serving
while copies are taken (a drain asks for replacements, it does not hold the door) — that is `evict`'s notice period — and nothing reads the
recorded departures yet. Leaving is not withdrawing: the device keeps its
claim, and so its slot among the account's five
(`red_team_a_departed_device_keeps_its_slot`); `itsanas leave` ends by saying
to run `itsanas device forget <id>` from another device to free it.

---

## 5. When a member takes more than they give 🟨 **partly built**

Their entitlement drops below their usage. This happens innocently: a disk dies,
a machine is retired, a member's uptime falls after a job change.

The response is graduated, and the first principle is worth stating in isolation
because it constrains everything else:

> **The network never deletes a member's data as a punishment.**

Deleting someone's files because they were short on disk space is a
disproportionate response to a bookkeeping problem, and a system that can do it
by accident will eventually do it by accident. Sanctions restrict *new*
commitments; they never destroy existing ones.

| State | Condition | What changes |
| --- | --- | --- |
| **Good** | usage ≤ entitlement | Nothing. |
| **Over** | usage > entitlement | A warning in `status`. Everything keeps working. |
| **Grace** | Over for more than `GRACE` (14 days) | New writes are stored on the member's own devices and are not replicated to peers. Existing data is untouched and still repaired. |
| **Default** | Over for more than `DEFAULT_AFTER` (60 days) | Hosts may reclaim space from this member, oldest and best-replicated chunks first, never below one remaining copy on the member's own devices. |

Even in default, a member's data survives on their own machines — which is where
it was before they joined. The worst outcome of total economic failure is
returning to a local backup. That is a floor worth engineering for.

Fourteen and sixty days are arbitrary. They are chosen to be longer than a
holiday and shorter than a forgotten machine, and they are configuration, not
constants in the protocol.

### Grace is entered on a schedule, not on a spike ⬜ **specified only**

State transitions are meant to use a usage figure smoothed over seven days.
`Assessment` documents this as its caller's responsibility and is tested against
whatever figure it is handed; the caller that would do the smoothing is part of
the coordinator server and does not exist. A member who
copies a large folder in and deletes it an hour later has not defaulted on
anything, and a system that reacts within the hour would tell them they had.

---

## 6. Joining, and the bootstrapping problem 🟨 **partly built**

A new member has contributed nothing and has data to protect. Requiring
contribution before storage means nobody can ever start.

**A joining member gets `JOINING_ALLOWANCE` (10 GB) of entitlement for
`JOINING_PERIOD` (30 days), regardless of pledge.** Enough to be useful
immediately, small enough that farming it with throwaway identities buys little.

Identities are free — they are just keypairs — so the allowance is deliberately
not a defence against a determined attacker. It is a defence against *friction*.

**The defence against identity farming is invitation, and it is now built.** A
coordinator started with `--invite-only` admits a stranger only if they present
a secret an existing member signed. The member draws the secret, publishes its
hash inside a signed invitation, and hands the secret over by whatever channel
they were going to use anyway; the coordinator never holds a working code, so a
stolen directory is a list of endorsements nobody can redeem.

Three properties this was built for, in order of how much they matter:

- **The coordinator cannot admit anybody.** It verifies a signature it cannot
  produce, from a member it already knows. It can still *refuse*, which is
  denial of service and is already in the threat model, and is the one thing a
  notice board can inherently do.
- **The endorsement is attributable.** Every invitation names its inviter and
  the directory keeps that link after redemption, so "who let these forty
  accounts in" is a question with an answer.
- **One invitation admits the number of accounts it says.** A code posted in a
  group chat admits one stranger, not everybody who read it, and re-lodging a
  spent invitation does not refill it.

The first member is the exception that had to be handled rather than named: an
invitation to admit them would have no author. `--admit-first` opens the door
for exactly one account. It is a flag rather than automatic because otherwise,
on a public address, the founder is whoever finds the port first and the
operator discovers this by being refused from their own coordinator.

What invitation does not buy: it is not proof of good behaviour, and a member
can invite themselves as often as they like. Rate-limiting invitations per
member is the next lever and is not built.

---

## 6b. Room given ✅ **built**

Somebody who can lend nothing earns nothing past the joining allowance, and the
hosts of a network bound them by what they pledge: a phone that offers nothing had
no copy anywhere. (One that offers space goes on to the hosts the coordinator names
until its files have two copies, `rounds::meet_hosts`.) So an account may **give room** to another, by its name: `itsanas room
give NAME SIZE [--days N]`, or Settings, "Room between accounts". The other
account says from whom it takes some (`itsanas room from NAME`), and its machines,
phones included, then dial the giver's.

- **The host enforces it.** Each machine of the giver that offers space lets that
  account store so much beyond what its pledge earns there
  (`red_team_an_account_given_room_stores_that_much_and_no_more`). It comes out of
  the space offered, which still bounds everybody together, and it is no credit on
  a promise: the share lent on promises is untouched.
- **It counts for half.** A file is kept on two machines elsewhere, so an account
  may keep half of all the room it is given beyond its own entitlement
  (`red_team_room_that_ended_or_whose_machine_went_silent_earns_nothing`).
- **Giving no more deletes nothing**: nothing new is taken, what is held stays
  (`red_team_room_given_no_more_takes_nothing_new_and_deletes_nothing`).
- **The coordinator keeps nothing of it.** Both choices are files of each account,
  sealed like the rest; the host says what it gives to the machine it serves
  (`Request::RoomGiven`, peer protocol 15), never more than it offers to
  everybody. It is asked for a name and for where the giver's machines are, so it
  sees that one account looks the other up.
- **A giver left is still asked for what it keeps**: nothing more is sent to it,
  and a file it alone holds is still fetched
  (`red_team_leaving_a_giver_does_not_strand_the_files_it_alone_keeps`).

What it does not do: reserve the room (a host already full refuses the account
it gave some to), or give a giver its space back at a date.

### Inviting somebody with room, in one link ✅ **built**

`itsanas invite --room 200G [--for WORD] [--days N]`, or Settings, "Invite
somebody", makes a message to send to one person: what it is, where to install
it, and a link, `itsanas://join#...`, also drawn as a QR code. Who receives it
pastes the message in setup ("I was invited", or `itsanas setup --invitation
TEXT`, or `invitation` in an answers file) or opens the link on a phone, is told
who invites and what they give, says yes, and is asked a name, a passphrase and a
folder: no address, no code. An account that exists uses it in Settings, or with
`itsanas invite --accept TEXT`; `-` for the text asks for it, and leaves it in no
history.

The link says: a version, the coordinator's address and device id, the code of an
invitation to that coordinator, the inviter's account and name, the room, its end,
a secret of 32 bytes, and a checksum. It is letters and digits of one case, so
spaces, line breaks and quote marks added by a messaging program change nothing
(`red_team_an_invitation_survives_what_messaging_programs_do_to_it`), and a link
cut or altered is refused, never read as another
(`red_team_a_damaged_or_hostile_link_is_refused_and_never_read_as_another`). What
follows `#` is sent to no server, and no web site is involved.

- **What it says is checked before it is shown as true.** The coordinator it names,
  which must be the device it names, is asked whose the inviter's name is
  (`red_team_a_false_invitation_leaves_no_account_behind`). A network that is not the
  usual one is named, with the advice to go on only for somebody known. An account
  or an app that uses another network changes nothing and does not contact it
  (`red_team_an_invitation_that_does_not_fit_changes_nothing_and_calls_nobody`).
- **The inviter's account keeps the hash of the secret, never the secret**, in
  empty files whose paths say it, under `.itsanas/invitations/`: the bytes, until
  when, for whom, then who used it, then that it is over. Every machine of the
  account honours it.
- **The secret is shown at the rounds** (`Request::Invited`, peer protocol 18) by the
  account invited to a machine of the inviter, until one takes it; then it is
  forgotten. Until then it is a file of that account, sealed like the rest, so a
  second machine or a restore goes on with it. During setup, before there is an
  account, the message is in a private file of the home. A machine at protocol 17
  is not asked, and Settings says that it runs an older version
  (`an_older_machine_of_the_inviter_leaves_the_invitation_waiting`). Only a device
  the coordinator confirmed is answered
  (`red_team_a_device_nobody_confirmed_uses_no_invitation`).
- **One use, one account.** Forwarded to a group, the first account has the room, the
  others are told no; the inviter sees who joined and ends the room with one button
  (`red_team_an_invitation_gives_its_room_once_and_says_no_the_same_way_to_all`). Two
  accounts that use it at two machines apart end with the earlier of them on every
  machine
  (`red_team_two_accounts_that_use_one_invitation_apart_end_with_one_of_them_everywhere`);
  the list names the other.
- **A refusal does not say why**: wrong, used, over and taken back read the same. Ten
  wrong secrets in ten minutes, and an account is not looked at until they pass
  (`red_team_guessing_at_an_invitation_stops_being_looked_at`).
- **Taken back, it gives no room.** The code for the coordinator inside it is another
  thing: a coordinator has no request that withdraws one, so until its end it still
  admits one account, which has no room from the inviter.

At most 32 invitations wait at once. The message is shown when it is made and kept
nowhere: lost, it is taken back and another is made.

### At a price, in test credits 🟨 **counted and shown, nothing more**

`itsanas room give NAME SIZE --price N` writes a price in **test credits** a
terabyte a month. They are worth nothing: no money moves, nothing is refused for a
debt, and the price is there to see what a host's months would add up to.

```
cost  =  each hour: what the account's ledger proves the host held
                    x the part of the time it found the host answering
                    x the price of that hour
         and no more than the host's own count asks for
```

Each side counts for itself, hour by hour (`rooms/meter.rs`): the host what it
keeps, the account what it can prove. A price raised counts from that hour
(`red_team_a_price_raised_later_is_not_paid_for_the_hours_before`), and a month that
ended stays readable on both sides for a year
(`both_sides_count_the_same_month_and_can_read_it_afterwards`). The host is not
believed past what its audits prove
(`red_team_a_host_is_owed_no_more_than_it_proves_and_answers_for`); a machine that
was off is not counted for the gap
(`red_team_a_machine_that_was_off_is_not_paid_for_the_gap`). So a host's
availability is in what it earns, measured by the account that would pay, and no
third party states it. Both sides show the figure: `itsanas room`, Settings.

## 7. What the coordinator is, and is not ✅ **built**

It is a **notice board**. It holds:

| It holds | Why it is safe |
| --- | --- |
| `username → user id` | User ids *are* public keys. A coordinator that lies names a key of its own; the code of the account, given by the person, tells the two apart ([ARCHITECTURE.md](ARCHITECTURE.md) §5). |
| Presence and addresses | Metadata peers exchange anyway. A device's address and the date it was last heard from are erased once it has been silent for thirty days; its enrolment stays. |
| Escrow blobs | Argon2id-sealed under a passphrase it never sees. This is the one job where centralisation is genuinely better than the alternative, because it is somewhere a rate limit can exist — see [DESIGN.md](DESIGN.md) §8. |

**Removed from this list, deliberately.** Earlier versions of this document also
gave the coordinator a signed node-set epoch, availability estimates that fed
entitlement, and the accounting state for every member. All three are gone:

| Was | Now |
| --- | --- |
| Signed node-set epoch | Nothing. Placement is recorded by the owner, so no global membership list has to be agreed. |
| Availability estimates | A member measures their own, and each pair measures each other. A coordinator may still publish a hint; nothing depends on it. |
| Accounting state | Bilateral, held by the two parties to each arrangement. |

What is left is an address book. That is the point: a component that holds
nothing vital can be switched off, replaced, self-hosted, or eventually swapped
for a DHT without any of it being a migration.

It does not hold: keys, plaintext, chunks, or the authority to delete anything.

**Its operator can suspend an account, and cannot read it.** For an abuse
report or a legal request, `itsanas-coordinator --suspend <username>` (on a
stopped coordinator; `--unsuspend` lifts it): the account's machines are no
longer confirmed to hosts, so nothing new is stored for them, they cannot
enrol or announce, and nobody is handed their address. What hosts already keep
for the account stays where it is, sealed as before: a suspension can be
lifted and a deletion cannot, so only the account itself can have its data
freed. Hosts that confirmed a machine shortly before keep storing for it until
that confirmation lapses.

**A member can run their own.** The coordinator address is configuration. Three
friends can run one between them; Nicolas can run one on a VPS; someone who
trusts nobody can run one alone and lose only the ability to find strangers.
This is the property that keeps the coordinator from becoming the product.

---

## 8. Constants, in one place

"Live" means a constant in the code that something reads. "Paper" means the
number is decided here and nothing consumes it.

| Identifier in the code | Value | Kind | Status |
| --- | --- | --- | --- |
| `accounting::Split::DEFAULT` | 30/70 (`C = 7/3`) | Judgement: break-even is 33/67; this leaves about a sixth in slack | live: `keep`/`space` read it on the owner's side, and every host bounds what each other account stores here to its `room_earned` (`node/src/owners/admission.rs`) |
| `repair::DEFAULT_REPLICATION_FLOOR` | 3 | Judgement: smallest R where one loss is not an emergency | live |
| `accounting::ANCHOR_AVAILABILITY_PER_MILLE` | 900 (0.90) | Judgement | live, but only to *label* an anchor — placement never reads it (`measured` placement uses this device's own rings, DESIGN §5) |
| `accounting::AVAILABILITY_FLOOR_PER_MILLE` | 50 (0.05) | Judgement: stops a holiday becoming a default | **read only by tests** — see §1 |
| `accounting::GRACE_SECONDS` | 14 days | Judgement: longer than a holiday | **read only by tests** — see §1 |
| `accounting::DEFAULT_AFTER_SECONDS` | 60 days | Judgement: shorter than a forgotten machine | **read only by tests** — see §1 |
| `accounting::JOINING_ALLOWANCE` | 10 GiB | Judgement | local only: `keep`/`space` read it, nothing on the network does |
| `accounting::JOINING_PERIOD_SECONDS` | 30 days | Judgement | **read only by tests** — see §1 |
| `directory::SMOOTHING_ALPHA_PER_MILLE` | 10 | Judgement: how fast measured availability moves | **read only by tests** — see §1 |
| `EVICTION_NOTICE` | 7 days | Judgement | **paper** — no such constant; no eviction exists |
| `USAGE_SMOOTHING` | 7 days | Judgement: longer than a transient copy | **paper** — `Assessment` documents that its caller must smooth; no caller exists |

---

## 9. Questions this document does not answer

Recorded rather than hidden, because they are the ones that will matter next.

- **What stops a host claiming to store data it discarded?** Audits, now — the
  daemon challenges every peer it contacts on a sample of what the ledger says
  that peer holds, and a host that cannot answer has the record withdrawn, so
  the chunk counts as under-replicated and is re-uploaded in the same round.
  Verified by running it: a host that deleted everything it had accepted was
  caught on the next round and the data was restored automatically.

  **The questions are drawn, and the host cannot work out the draw.** This is
  the property the whole mechanism rests on, and it took three attempts.

  The first version worked through the least recently confirmed records, which
  reads like diligence — but a push round re-stamps every record the peer
  *claims* to hold, a whole batch per clock reading, so within a batch every
  timestamp was equal and the sort fell through to its tie-break, the chunk id.
  The same sixteen lowest ids, every round, for ever. A host could keep sixteen
  chunks out of fourteen million and hold a spotless record.

  The second drew a random cursor and asked about the record at or after it.
  That is not uniform: it picks each record with probability proportional to the
  **gap** before it, and gaps between random 256-bit ids are exponentially
  distributed, so they are very uneven. Harmless only while the host cannot tell
  which of its chunks sit behind the widest gaps — and ordered by chunk id it
  could, because it received the chunks. Simulated at sixteen questions a round:

  | host keeps | discarding at random | discarding the narrow gaps |
  | --- | --- | --- |
  | 90% | passes 18% of rounds | passes **92%** |
  | 50% | passes 0.0015% | passes 6.9% |
  | 10% | passes 1e-16 | passes 2e-08 |

  A host silently losing a tenth of somebody's files would have been invisible.

  So the ledger is ordered by `BLAKE3_keyed(audit key, chunk)`, a key derived
  from the owner's master secret that never leaves their machine. The gaps stay
  exactly as uneven and become unguessable, the host's best remaining strategy
  is to discard at random, and a host keeping a fraction `f` then does survive a
  round of `n` questions with probability `f` to the `n`: 18% at nine tenths of
  the data, one in fifty million over ten rounds.

  Coverage becomes probabilistic instead of exhaustive, which is no loss at all:
  the exhaustive version was exhaustive over sixteen chunks.

  A host that fails three rounds in a row stops being sent new content, which
  is the same sanction shape as everything else here: it restricts new
  commitments, destroys nothing, keeps receiving the log so it can still relay,
  and is cleared by answering. It also keeps receiving **one chunk per round**
  — a probe, and not a rounding error. A paused peer's other records are the
  ones it is paused *for*, so drawing its questions from them would guarantee
  failure and make the suspension a ban with a friendlier message. The probe is
  written down when it is accepted, and a paused peer is audited on that chunk
  **and nothing else**.

  Two details of that probe, each of which was wrong once and each of which
  decides whether the sanction means anything.

  **The owner picks the chunk.** The first version took it from the peer's own
  answer to "what are you missing?", which handed a host its own examination
  question: name one small chunk, keep it, buy back the terabyte you threw away.

  **Answering pays off one failure, not all of them.** Zeroing the counter was
  the other half of the same mistake. A host could discard everything, take its
  three failures, keep one probe chunk for one round, be fully trusted again,
  receive the whole store, discard it, and repeat for ever — the sanction
  costing it one chunk held for one round. So three failures now cost three
  answered rounds and thirty cost thirty, bounded at thirty-five so that
  probation never becomes a ban by arithmetic. A machine that genuinely lost a
  disk is back within a quarter of an hour.

  The limit is unchanged and still honest: a challenge proves possession at a
  moment, not continuously, and a host that fetches a chunk from another replica
  just in time passes. Challenges raise the cost of lying without eliminating
  it, and the real protection is replication across parties with no reason to
  collude. Erasure coding across six or more independent nodes would change
  this; it is deferred.

  What is still missing, and worth naming: the sample is drawn from the
  **owner's ledger**, so it can only ask about chunks the owner recorded the
  peer as taking. It says nothing about a host that accepted nothing in the
  first place, which is what the pledge accounting is for.
- **What if the coordinator disappears?** Peers keep their pinned node set and
  keep syncing with known addresses. New members cannot join and addresses go
  stale. Nothing is lost; the network stops growing. A second coordinator, or a
  DHT, removes this and is deferred rather than dismissed.
- **Should members be able to share files with each other?** Not in v1. Mutual
  *storage* needs no key exchange — a host stores opaque bytes.
  `UserKeys::agree` exists, is tested, and is deliberately unused: it is the
  primitive sharing will need, kept because removing and re-adding cryptographic
  code is how mistakes enter.
- **Is a single number the right unit?** It ignores bandwidth and IOPS. A member
  offering 10 TB on a 1 Mbit uplink is worth much less than the number says.
  Bandwidth accounting is deferred, deliberately: it is easy to measure badly and
  the failure mode of measuring it badly is punishing people for their ISP.
