# Asking a machine where it is, now

Asked by Nicolas on 2026-12-09. A lost phone with battery left and a data
allowance should be found on demand, not by hoping it said where it was
recently. A line marked ✅ is built, and names its test; the rest is not.

## The case

A machine of the account (a computer that is on, or another phone) asks
another machine of the same account to read its position again and say it.
The asked machine answers only if its owner turned on **"Answer when another
of my machines asks where this one is"**, a switch of its own, off by
default, set only on that machine.

## What exists (DESIGN.md, "Where the account's machines are")

- One sealed, signed row per machine, a higher `seq` replacing a lower one
  (`itsanas_node::places`), exchanged on a connection a round already opened
  (`Request::Places`, peer protocol 14). No trail.
- A reading is taken at most every 15 minutes (`SPACING`); on Android by
  `Whereabouts.tell`, called from `Vault.hostTick` (every 60 s while the
  service runs) and from `SyncWorker` (every 15 min nominal).
- No push channel: no FCM, the coordinator is no mailbox. A machine is reached
  now only when it hosts (listener, or parked on a relay). A phone on mobile
  data does not host by default (`metered_allowance = 0`); its background job
  still runs a metadata round, positions included, on every pass.

## Why build it (Nicolas, 2026-12-09)

**Where is my data**, the question at the heart of a peer-to-peer network of
NAS, not only "where is my phone". Any machine of the account that knows its
position answers: a phone, a computer, and the portable copy on a USB drive
wherever it was plugged in (it says the position of the computer it runs on).
A mislaid phone is one case; a drive left in another office is another. A
thief who turns a machine off is out of reach, as with any such service.

Later, the same view for the chunks: which machine of the account holds what
(`itsanas holdings`, §8 25) placed on the map, so a professional can show
where their data is. The hosts of other members are not the account's
machines: their position is theirs, and a map of them would need their own
consent and a coarser grain (country or region), a decision of its own.

## The plan (after Rodin, 2026-12-09)

1. **The switch.** `answer_locate: bool` in the node's configuration, default
   false, its line in the file, a checkbox in Settings → Where my machines are,
   usable only when "Say where this machine is" is not Off. Nothing received
   from another machine changes it. Offered where the system gives a position:
   Android, Windows, and a portable copy on Windows. Its help says what it needs: the passphrase remembered
   (a phone restarted without it no longer answers) and a machine of the
   account that is on.
2. **The ask travels like a position.** `itsanas locate ask MACHINE` and an
   "Ask where it is now" button write an ask: signed by the asking machine,
   sealed with the places key, one per asked machine, valid 24 hours. It is
   exchanged in the same `Places` exchange as the positions, so the machines
   that are always on hold it for the asker. It goes when it expires or when a
   position newer than it arrives. One ask per asked machine, replaced: no
   trail.
3. **No new poll.** A phone's background job already runs a metadata round
   every worker period on mobile data too (`SyncWorker`, 15 min nominal, longer
   in Doze; see §9 of HANDOVER: the policy's "once a day" is not what the
   worker does). The ask arrives in that round's `exchange_places`. A machine
   whose switch is on and that finds an ask for itself takes a reading at once
   (past `SPACING` and the one-hour `RECENT_MS`, once) and exchanges again in
   the same run.
4. **What a reading can be.** Within the permissions already granted
   (charging, in front, or the position allowed at all times); otherwise the
   system's last known fix with its own date, shown first by the asker. Below
   the battery floor and not charging, the last known fix only. A position
   written by hand stays; `Approximate` still rounds.
5. **Who may ask** (Nicolas, 2026-12-09). Only a machine of the same
   account, proved by its key, behind the account's passphrase: that is the
   protection. A notice on the asked machine naming the asker is an option of
   that machine, off by default, not a condition of answering.
6. **Versioning.** The ask needs its own encoding (a peer at 14 must not choke
   on it): read first what `take_places` does with a row it cannot open, then
   either a separate list in a new protocol 15 request or a row variant
   skipped by older peers.
7. **A direct ask to a machine that hosts** (parked on a relay) waits until
   the delay of 3 is measured on a real phone in deep Doze.

## What is built (2026-12-09)

- ✅ **The switch.** `answer_locate`, off by default, written only when on;
  `itsanas locate answer on|off`, refused while the position is off; a
  checkbox in Settings → Where my machines are, disabled while it is Off
  (`answering_where_this_machine_is_is_off_until_chosen_and_kept`,
  `the_ask_button_asks_another_machine_and_the_list_says_it_waits`).
- ✅ **The ask.** A row of its own (`places/asks.rs`: asker, asked, the `seq`
  the asker knew, when), signed under `itsanas v1 machine place ask`, sealed
  with the places key under `machine-place-ask`, kept in `<home>/place-asks`,
  sent after the positions in the same `Places` list within its 256 rows.
  `itsanas locate ask MACHINE` and "Ask where it is now" (`POST
  /api/places/ask`), the ask shown pending in the list
  (`red_team_a_strangers_ask_is_refused_and_never_relayed`,
  `red_team_a_machine_is_asked_by_its_id_and_only_one_of_the_account`,
  `an_ask_expires_and_goes_when_a_newer_position_arrives`).
- ✅ **Versioning** (plan 6): the row variant. `take_places` of a peer at 14
  skips a row it cannot open, and an ask does not open as a position
  (`an_older_peer_ignores_an_ask_among_positions`).
- ✅ **The answer.** `Node::place_asked`; `place_read` asked reads past
  `SPACING` once and writes a newer row even for the same point; a position
  written by hand is said again as it is when the ask arrives
  (`red_team_the_switch_off_reads_nothing_for_an_ask`,
  `an_asked_reading_lands_within_spacing`,
  `a_typed_position_is_kept_when_asked_and_the_ask_closes`).
- ✅ **Carried at once.** On Windows, a portable copy included, the daemon
  reads at once and calls a full round (`Steering::round_soon`,
  `an_answer_to_an_ask_calls_one_round_at_once`). On Android, `Whereabouts`
  asks the system once past the hour and the half hour, within the same
  permissions and above the battery floor; the background job runs a round of
  metadata at every pass while the phone answers (`placeListens`,
  `the_phone_listens_for_an_ask_only_when_it_answers`) and one more after an
  answer. The Kotlin is compiled, not run.
- **Left:** the delay measured on a real phone in deep Doze (plan 7); the
  notice on the asked machine naming the asker (an option, off by default);
  a phone that hosts from the background job carries its answer at its own
  next round; the chunk map.

## Tests that must bite

A stranger's ask refused and never relayed; the switch off reads nothing for
an ask; an asked reading lands within `SPACING`; a typed position kept; a peer
at 14 still exchanges positions; below the floor no new reading; an ask
expires and goes when a newer position arrives.
