# Quickstart

Getting two machines syncing. Every command below has been run; the output is
copied from a real session rather than written from memory.

> **Before you start.** Keep another copy of anything that matters: this is an
> alpha. Its limits are in [ROADMAP.md](ROADMAP.md), "Known ceilings".

## Build

```bash
cargo build --release -p itsanas-cli
```

The binary lands at `target/release/itsanas`. Build in release: `init` and every
subsequent command run Argon2id at production cost, which is about half a second
optimised and unpleasantly slow otherwise.

## 1. Create an account on your first machine

```bash
itsanas --home ~/.itsanas init --username nicolas
```

You are asked for a passphrase twice, then shown 24 words:

```text
Account created.
  username : nicolas
  user id  : 486b33f0c6d44cd8cb9beca41b8d37405966c541c297adad17f79d2e1b2d1584
  device   : 92e6c4dba44784899518ddb33804ec0504379db5f53957cc34dfb54b3806d165

┌─ RECOVERY PHRASE ─────────────────────────────────────────────┐
│ Write these 24 words down, on paper, and keep them somewhere  │
│ your house burning down would not reach.                      │
...
 1. ██████       2. ██████       3. ██████       4. ██████
 5. ██████       6. ██████       7. ██████       8. ██████
...
```

(The words are redacted here on purpose. This output came from a real run, and
printing even part of a real phrase in documentation is exactly the habit this
project is trying not to have — see [TEST-USERS.md](TEST-USERS.md) for the only
keys that are ever published deliberately, and the ban list that keeps them out
of production.)

**Write them down now.** They are never written in clear on the machine — a
phrase readable on the disk it protects is not a backup — and `itsanas words`
shows them again, from the keystore, for the passphrase. There is a test
(`the_phrase_is_not_written_anywhere_under_the_node_directory`) that fails if
that ever stops being true.

The passphrase and the phrase do different jobs. The passphrase unlocks *this
machine's* copy of your keys and can be changed. The phrase **is** your identity:
anyone holding it can read everything you store, and losing both it and your
passphrase means every byte is gone.

## 2. Point it at a folder

```bash
itsanas folder ~/ITSaNAS
```

```text
synced folder set to /home/nicolas/ITSaNAS
the folder and the store already agree.
```

From here on, that directory is the product. Files you put in it are uploaded,
files you delete from it are deleted on every machine, and changes from your
other devices appear in it.

If you point this at a directory that already has files in it, the first pass
imports them and says how many — nothing is deleted, and nothing is overwritten.

## 2b. Or drive it by hand

```bash
itsanas put notes/hello.txt ./hello.txt
itsanas put archive/big.bin ./big.bin
itsanas ls
```

```text
stored 43 B as notes/hello.txt (1 chunks)
stored 2.0 MiB as archive/big.bin (27 chunks)
     2.0 MiB     27 chunks  archive/big.bin
        43 B      1 chunks  notes/hello.txt
```

## 3. Offer some space, and serve

Two numbers, bound to each other. `pledge` is room you offer other members;
`keep` (§"A machine that cannot hold everything") is room this machine may use
for your own data. **Keeping three bytes of your own costs seven pledged** — a
**30/70** split of everything this machine commits, because a network where
everyone stores and nobody hosts has no storage in it — with a 10 GiB allowance
for the first thirty days so a new member is useful before it has earned
anything.

Ask before you commit to either:

```bash
itsanas space --pledge 70G --keep 30G
```

```text
this machine
  node at         /home/nicolas/.itsanas
  free space      412.0 GiB
  your data here  1.2 GiB
  held for others 0 B

the bargain
  you offer       70.0 GiB
  that earns you  30.0 GiB (a 30/70 split: 30 of your own for every 70 you lend)
  first 30 days    at least 10.0 GiB, whatever you pledge

keeping 30.0 GiB of your own here is within both limits
```

Ask for one gigabyte more and it says why, before anything is set:

```text
that does not fit:
  keeping 31.0 GiB needs 73G pledged; you are offering 70.0 GiB
```

It changes nothing without `--apply`, and it refuses to apply what it has just
said does not fit. The free space it reports is on the disk the node actually
sits on, not the default drive — a laptop with a small system disk and a large
second one is the ordinary case. Both provisioners call this command rather
than doing the arithmetic themselves.

Then:

```bash
itsanas pledge 10G
itsanas serve
```

```text
serving on 0.0.0.0:9797
```

Every connection is TLS 1.3, and both ends prove which device they are by
signing the session's exporter value with their device key. Listening on a real
network is a normal thing to do; there is no override to pass and no warning to
read.

> **One process at a time holds a node's state.** Use `itsanas daemon`: while it
> runs, it carries out what the everyday commands and the Settings page ask. A
> command that opens the store itself pauses it for as long as it takes.

## 4. Bring up a second machine

On the Pi, with the same 24 words:

```bash
itsanas login --username nicolas
```

You are prompted for the phrase, then for a passphrase for *this* machine — it
does not have to match the first machine's.

```text
Account restored.
  user id : 486b33f0c6d44cd8cb9beca41b8d37405966c541c297adad17f79d2e1b2d1584
  device  : 3ca674652bf69bd48c61d759b394918eb4fa8f387769d777cd09c9c67f2d25a5 (new for this machine)
```

Same user id, different device id. That is the point: your identity survives
losing every machine you own, and each machine gets its own revocable key.

## 5. Sync

```bash
itsanas sync 192.168.1.20:9797
itsanas ls
```

```text
192.168.1.20:9797: sent 0 B in 0 chunks, 0 segments; received 2 files, 0 conflicts
     2.0 MiB     27 chunks  archive/big.bin
        43 B      1 chunks  notes/hello.txt
```

Read one back and check it:

```bash
itsanas get archive/big.bin ./recovered.bin
sha256sum ./recovered.bin ./big.bin   # identical
```

### On a connection that costs money

A laptop tethered to a phone, or a machine on a capped link, can take the log
without the files:

```bash
itsanas sync 192.168.1.20:9797 --metadata-only
itsanas ls
```

```text
         8 B  not here  notes/todo.txt
   292.9 KiB  not here  photos/holiday.jpg

2 file(s) are known but not downloaded. `itsanas sync` fetches them.
```

Everything is listed at its real size; nothing was downloaded. A later
`itsanas sync` without the flag fetches them. Nothing is half-written in
between: an operation is either applied with its content or left for later,
which is the same guarantee a sleeping peer already gets.

To avoid typing the address every time:

```bash
itsanas peer add 192.168.1.20:9797
itsanas sync              # uses every configured peer
```

## 5b. Reaching a machine somewhere else, and recovering from nothing

Everything above works on one network with no server. Two things need one: a
machine on a *different* network, and restoring an account from a passphrase
instead of 24 words.

On an always-on machine with a public address — a VPS, or a VM on a Freebox
Delta:

```bash
itsanas-coordinator --state /var/lib/itsanas-coordinator --listen 0.0.0.0:9898
```

It prints its device id at start-up. Pin it, or an address that resolves
somewhere else is trusted:

```bash
itsanas coordinator coord.example.net:9898 --device <the id it printed>
itsanas register
```

`register` claims the username, enrols this device, and publishes its address.
An account has at most 20 live devices: a twenty-first is refused, by the
machine being enrolled and by the coordinator, until
`itsanas device forget <full-id>` withdraws one and frees its slot. Registering
again on a device already enrolled takes no slot.
The daemon then republishes and asks for the account's other devices each round.

To make passphrase recovery possible, lodge a container:

```bash
itsanas register --recovery
```

Then a brand-new machine needs neither the 24 words nor an address:

```bash
itsanas login --username nicolas --from coord.example.net:9898
```

```text
Account restored.
  user id : 7d572490c91f20dd12798a1edf2625be048a467ff41ca51570867c91bdec436e
  device  : a863c43c0f6985781768f0dc2ec61b1cfda5c28928a6877deb47d009f43484c7 (new for this machine)
```

Same identity, new device key. **The trade, plainly:** anybody who steals the
coordinator's database can attack that passphrase offline, and only the Argon2id
cost and the passphrase's strength stand in their way: the limit of five attempts
per account per quarter-hour applies only to guesses sent through the coordinator.
It is off until you ask for it, and `itsanas register --withdraw-recovery`
takes it back — after which only the 24 words work.

**An email address closes the online half of that trade.** On a coordinator
that sends mail:

```bash
itsanas email set you@example.org     # mails a code; type it when asked
itsanas email                         # the address, and whether it is verified
```

The same is in Settings, *Email address*, on a computer and on a phone.

Once the address is verified, a recovery from the passphrase also needs a code
mailed there: `itsanas login --from` asks the coordinator to send it and then
asks you for it (`ITSANAS_EMAIL_CODE` holds it where there is no terminal). The
setup page of a computer and of a phone has a button that has it mailed, and a
box for it, beside the choice to recover from the network's copy. A
mistyped passphrase is then asked again, with no new code. The 24 words never
need one. Lose that mailbox and only the 24 words, or another
machine of the account (`itsanas email remove`), get you back in. A forgotten
account name is mailed to a verified address on request:

```bash
itsanas email remind you@example.org --coordinator coord.example.net:9898
```

The coordinator answers a stranger who asks for a code or a reminder the same
way whether the name or address exists, mails at most 200 messages a day
split by purpose, an account at most five a day and one a minute, an address
at most three a day. A stolen database still holds the container: the mailed
code stops guesses sent through the coordinator, not an offline attack on a
copy. The setup page and the phones do not ask the code yet.

The coordinator holds no keys, no chunks and no plaintext, and it can be
switched off without stopping anything already known. That is deliberate;
[DESIGN.md](DESIGN.md) §8 works through why it holds so little.

**Where your machines are** is for finding a phone again, or seeing how your
machines are spread. It is off until you turn it on, on the machine itself:

```sh
itsanas locate exact            # or: approximate (about ten kilometres), off
itsanas locate at 45.764 4.836  # a machine whose system does not know, or that never moves
itsanas locate                  # every machine: its position, how precise, how old
itsanas locate answer on        # this machine answers when another of yours asks where it is
itsanas locate ask 3f9a0c       # ask that machine (the start of its id, as listed) where it is now
```

A machine answers an ask only if `answer on` was chosen on it, and only while it
gives its position. It hears the ask at its next round that meets one of your
machines, reads its position at once and says it; the ask holds 24 hours.
Settings has the same: the switch under the choice, and "Ask where it is now"
beside each machine.

Settings → Where my machines are does the same, phones included. Android and
Windows say where they are by themselves, once you allow it; a Mac, a Linux
machine and an iPhone are told by hand. "Go there" beside a machine
opens the way to it, on Android in the application you choose, and after the list
one Google Maps route goes through the positions of the last 24 hours. Only your account's machines can read a
position, and only the last one is kept. It travels when two of them sync: turn
it on before the phone is lost, and keep one of your machines running. A machine
you withdraw (`itsanas device forget`) is shown no more, so look first.

**How available the hosts of your copies must be** is one choice for
the account, in Settings → Copies of your files on any of its machines, a phone
included (`host_availability = 99` in the config counts while the account has
chosen nothing): cheapest (the default: any host that passes its
audits), 90, 95, 99, 99.9 (never missed in four weeks) or best. Each machine
measures its hosts itself, hour by hour over four weeks; the hosts that meet
the level are tried first and the others still take copies when they are
needed, so a strict level never leaves a file with too few.

**Where your copies go** is another, beside it (`copies_where = 2` in the
config): `anywhere` (the default), `near` (machines in the sender's part of the
world first), or at least `2` or `3` parts of the world, each copy with another
member and on another network. The world is cut into six bands of time zones,
numbered 0 (the Pacific and the west of America), 1 (the rest of America), 2
(the Atlantic and western Europe), 3 (eastern Europe to the Gulf), 4 (Asia) and
5 (the far east and Oceania). A machine that offers space says the band of its
own clock, which nothing checks; `zone = off` says nothing, and `zone = 4` says
that one. Asking for several bands may take one or two copies more. When no
machine is there, the copies go where they would have gone.

**A machine that offers space can declare the availability it keeps**
(`declared_availability = 99` in the config; `off`, 90, 95, 99 or 99.9; off
by default). The declaration is not a measure: it only makes the coordinator
dial this machine more often, at random times, with the handshake that proves
it is this machine. What those probes find is counted per day over 90 days,
and the lower end of its 95 % confidence interval is what other members'
machines read: where they have little history of their own with a host, that
figure stands in for it when they order hosts for their level. A machine
declaring nothing is still probed, less often.

## 6. Check on it

```bash
itsanas status
itsanas doctor --deep     # reassembles and re-hashes every file
itsanas compare           # asks each other machine whether it shows the same files
itsanas gc                # reclaims deleted and overwritten chunks
```

While the background service runs, it answers these commands itself, beside its
rounds, without being stopped and without asking the passphrase: `ls`, `put`,
`get`, `mv`, `rm`, `free`, `versions`, `trash`, `whoami`, `holdings`,
`duplicates`, `sizes`, `activity`, `rewind`, `prove`, `compare`, `space`, `keep`,
`pledge`, `peer`, `device list`, `device name`, `locate`, `country`, `room`,
`market`, `share`, `import`, and `folder` to see or choose the synced folder.
With the passphrase sealed by the system, `rm --now`, what `trash` deletes or
keeps less, and `duplicates --remove` ask for it. `status` reads what the last
round wrote, and moving the vault, a backup and `convert-packs` are handed to
the service.

The others stop the service, ask the passphrase and start the service again:
`sync` (`sync-now` asks the service for a round instead), `folder --confirm`,
`--undo` and `--only-here`, `scan`, `device forget`, `email`, `invite`, `register`, `coordinator`,
`listen`, `announce`, `leave`, `rejoin`, `delete-account`, `doctor` and `gc`.

If a peer has ever failed a storage challenge, `status` says so:

```text
peers that have failed a storage challenge
  9a172f45f52f answered 12 and failed 3, and is answering now
```

Each round the daemon asks every peer it reaches to prove it still holds a
handful of the chunks the ledger says it took. Which chunks is drawn fresh every
round, in an order derived from your own master secret: a host that could
predict the questions would only have to keep the answers, and a host that can
work out the order can do almost as well. Measured, that second one is the
difference between a host quietly losing a tenth of your data and passing 92% of
audits, and passing 18%.

A host that fails three rounds in a row stops being sent new data. It keeps
receiving the log, and one chunk a round — the *probe*, chosen by you and the
only thing the next audit asks it about. Each answered round pays off one
failure, so coming back takes as many rounds as falling did:

```text
9a172f45f52f: answered for the chunk it was given — no longer paused.
```

Nothing of its own is ever touched, and nothing is deleted.

`status` separates two things a node holds that are easy to confuse:

```text
hosting for other people
  pledged         10.0 GiB
  used            0 B
  peers hosted    0

relaying for your own devices
  segments held   2 (so this machine can pass your other devices' work along)
```

## Letting somebody else in

A coordinator started plainly admits anybody who can reach it, which is right
for a household: you are the only person who knows the address. Once that
address is somewhere a stranger could find it, start it differently:

```bash
itsanas-coordinator --invite-only
```

New accounts then need a code that an existing member signed. To make one:

```bash
itsanas invite
```

```text
invitation code

  ff129762b1920f1869bffeacca224f2ce10fd7ee20703c723ffa927b081815fa

Send it to whoever is joining. They run:

  itsanas init --username <their-name>
  itsanas coordinator 192.0.2.10:9898
  itsanas register --invite <the code above>

Good for one account, for 7 day(s).
It is not stored anywhere. Lose it and issue another.
```

To send somebody everything at once, with room on your machines for their copies:

```bash
itsanas invite --room 200G --for "my sister"
```

It prints a message with a link, and the link as a QR code. They install ITSaNAS,
choose "I was invited" and paste the message, or open the link on their phone: no
address and no code to type. `itsanas invite --list` says who joined, and
`itsanas invite --back CODE`, the code shown there, takes one back, or ends the
room it gave. How it works: [`ECONOMICS.md`](ECONOMICS.md) §6b.

`--uses` and `--days` change those two numbers. The code is printed once and
nowhere else: the coordinator only ever holds its hash, so somebody who steals
the coordinator's database gets a list of endorsements they cannot redeem.

**The first member is a special case**, because an invitation to admit them
would have nobody to sign it. Start the coordinator once with
`--invite-only --admit-first`, register your own account, and restart without
it. The window admits exactly one account and closes by itself; the flag exists
so that the window is open only while you are watching it, rather than making
the founder whoever finds the port first.

Members already registered are never asked for a code. Re-registering is how you
refresh your keys, and it keeps working.

**Questions about names are counted per address.** Each address may ask 30 an
hour (`Lookup`, a recovery fetch, a refused registration), and an IPv6 /48
four times that, so a list of the accounts costs addresses and time. Past it,
that address is told to try again later. If many of your members reach the
coordinator from one address (a campus, a carrier's shared NAT), raise it with
`--name-questions <n>` or `ITSANAS_COORD_NAME_QUESTIONS`.

## A machine that cannot hold everything

A phone, or a laptop you do not want to give the whole account to. Say how much
of *your own* data it should hold, and which files matter most when that is not
all of them:

```bash
itsanas keep 2G --order newest
```

```text
keeping at most 2.0 GiB of your own data here
  when it does not all fit: most recently changed first
```

`--order` takes `newest` (the default), `oldest` — for a machine you keep as an
archive — or `smallest`, which fits the largest number of files. Add `--only` to
restrict it to part of the account, repeated as often as you like:

```bash
itsanas keep 2G --only Documents --only Photos/2026
```

`--only all` clears the restriction, and `itsanas keep all` removes the limit.
`itsanas keep` on its own prints the current settings without changing them.

A folder or a file can be on this machine always, whatever the limit and
`--only` say; the limit then chooses among the rest:

```bash
itsanas keep --always Documents/Work
itsanas keep --not-always Documents/Work
```

To see what to limit first, `itsanas sizes` prints the space each folder and
each kind of file takes, and the largest files; `itsanas sizes Photos` looks
inside one. Settings has both, under *Files* and *This machine*.

It also refuses a figure this machine has not earned — the same rule `itsanas
space` explains, enforced where the number is typed rather than a fortnight
later by a coordinator:

```text
itsanas: keeping 31.0 GiB needs 73G pledged, and this node offers 70.0 GiB.
`itsanas space --pledge 73G --keep 31G --apply` sets both, or keep less.
```

**What the rest of the account looks like on that machine.** Everything is
listed; what is not held says so, and asking for one fetches it:

```text
itsanas ls
      59 B            note.txt
  700.0 KiB  not here  gros.bin

1 file(s) are known and not on this device.
  `itsanas get <path>` fetches one, whatever the limit.
  `itsanas sync` fetches whatever this device's limit chooses to hold.
```

**The limit works in both directions.** When something better-ranked arrives,
the device lets go of what the order puts last — the content leaves this
machine, the file stays in the account, and it can be fetched again. If the
machine syncs a folder, the file leaves that folder too; that is what a limit
smaller than the account means.

It will *not* let go of anything unless **two other live machines** are known to
hold it. One copy left standing is not a floor, it is the last one. Until two
machines have it, the device stays over its limit and says so — which means that
on an account with only one other machine, nothing is ever released.

**`keep` bounds your own content, and nothing else.** `itsanas status` shows the
three things a node's directory holds and the total:

```text
disk used by this node
  your content    907.0 KiB
  vault           1.2 MiB
  indexes         3.2 MiB
  total           5.3 MiB
  `keep` bounds the first line only; the rest is index and vault.
```

The vault is bounded by `itsanas pledge`; the databases are bounded by nothing
and grow with the number of files and log entries rather than their size. On a
nearly empty account they are most of the total.

## Your photos, and what you have elsewhere

```bash
itsanas photos                        # the gallery, in your browser
itsanas import ~/Downloads --look     # what a folder would bring, nothing written
itsanas import ~/Downloads/takeout-20260101T000000Z-1-001.zip
itsanas import /media/key/2019 --into Archive/2019 --albums
```

What Google Photos gives (Google Takeout) is read from its `.zip` files, where
they were downloaded: name one and all its parts come, name their folder and
nothing beside them does. The parts may also come one at a time, in any order: a
photo whose date is in another part gets it when that one is imported, and the
look says which part is missing and how many photos have no date yet. The dates,
the albums and the favourites are kept;
what Google had in its trash stays out. A photo the
account has already is not written twice, so an import stopped half way is asked
again and goes on. The same is behind **Photos** in Settings.

`itsanas activity` lists which machine added, edited, moved or deleted what
these last seven days (`--days 30`, or a folder: `itsanas activity Documents`).
What was deleted by mistake comes back with `itsanas rewind`;
`--by MACHINE` undoes what that machine alone did since the date.

## When it syncs, and how much

The daemon does not carry a hard-coded schedule. `itsanas-policy` decides, and
it is the same decision table the phone and the Mac shell use, so every machine
reaches the same answer instead of each keeping its own number.

```text
itsanas daemon
  interval  300s
  syncing   everything
  because   running as a service on an unmetered connection
```

On a connection that costs money — a laptop tethered to a phone, a capped plan
— tell it so:

```bash
itsanas daemon --metered
```

```text
  interval  86400s
  syncing   the log only (no file contents)
  because   metered connection — checking for changes only, once a day
```

It then exchanges the signed log, which is kilobytes, and downloads no file
contents at all. `--interval <seconds>` overrides the schedule when you want to
decide yourself; the reason line still says what the policy would have chosen.

A running machine's pace is also chosen with `itsanas interval` (or the slider
under Settings → Syncing, the same on a phone): `auto`, or `1d` down to `1m`,
and, in application mode only (`itsanas app on`), `30s` and `live`:

```text
$ itsanas interval 10m
The daemon syncs every 10 min.
$ itsanas interval live
live needs application mode (`itsanas app on`): a round dials every machine the account knows, so outside it once a minute is the most a machine asks of the others
```

A chosen pace never beats the guards: on mobile data the background still
checks once a day (`itsanas daemon --metered` too), on a low battery every two
hours at most, and a phone that hosts on battery keeps its hosting pace. On a phone, a
pace under fifteen minutes holds while the app is open: closed, Android lets it
check every fifteen minutes or so, and a new photo in a chosen folder asks for a
pass of its own. Settings, "Work with the app closed", says what the phone must
allow for that.

This is asked for rather than detected. Windows and macOS both expose whether a
connection is metered, and reading it here would mean a platform crate for one
flag — but guessing it from the interface type is how a sync tool ends up
costing somebody fifty euros, because a phone's own hotspot is Wi-Fi and plenty
of mobile plans are not capped.

## Running it unattended

```bash
itsanas peer add 192.168.1.20:9797
itsanas daemon --interval 300
```

`daemon` serves peers *and* syncs on a timer, in one process:

```text
itsanas daemon
  serving   0.0.0.0:9797
  pledged   10.0 GiB
  interval  300s
  peers     192.168.1.20:9797

Ctrl-C to stop.

192.168.1.20:9797: sent 0 B (0 chunks, 0 segments), received 1 files, 0 conflicts
```

Both halves in one process is not tidiness — it is the only arrangement that
works. The index is held under an exclusive lock, so `serve` and `sync` cannot
run at the same time against the same node, and two cron entries would fight
over it. It also means the passphrase is entered once instead of paying a full
Argon2id derivation on every scheduled sync.

A quiet round prints nothing, so a journal only shows real activity. An
unreachable peer is logged and the loop continues — machines being off is the
normal state of this network, not a fault.

For a service manager, the passphrase comes from `ITSANAS_PASSPHRASE` when there
is no terminal to prompt at. Anything able to read the process's environment can
then read it, so this is a trade you are making, not a default.

```ini
# /etc/systemd/system/itsanas.service
[Service]
Environment=ITSANAS_PASSPHRASE=…
ExecStart=/usr/local/bin/itsanas --home /var/lib/itsanas daemon
Restart=always
```

The daemon watches the folder, so a saved file starts syncing in under a second
rather than waiting for the interval, and the round that sends it to the other
machines follows 5 seconds later (never sooner than 30 seconds after the last
one, however busy the folder). A portable copy (`itsanas portable`) syncs every
60 seconds rather than 300, and its banner says `portable  yes`. The watcher is never trusted alone — every
platform's drops events under load and none report changes made while the
process was stopped — so a full rescan runs on the interval regardless, and once a
day a deep rescan re-hashes everything.

**One process at a time still applies.** While the daemon runs, other commands
against the same home refuse to start. Stop it first.

### A machine with no screen

`itsanas tend allow on`, typed on it, lets your phone and your other computers change the space it
offers, and pause it, from **Settings**, **My machines** or with `itsanas tend set`. It is off until
then, and every installer offers the choice: [REMOTE-SETTINGS.md](REMOTE-SETTINGS.md).

## What a working setup looks like

Two machines, each with a folder, one pointed at the other:

```bash
# on the laptop
itsanas folder ~/ITSaNAS
itsanas pledge 10G
itsanas daemon                                        # listens on 0.0.0.0:9797

# on the Pi
itsanas folder /srv/itsanas
itsanas pledge 500G
itsanas peer add laptop.lan:9797
itsanas daemon
```

Then drop a file in `~/ITSaNAS` on the laptop and watch it appear in
`/srv/itsanas` on the Pi. Delete it, and it goes from both. Only one side needs
the other configured as a peer — a node that only accepts connections still
applies whatever was pushed to it.

## Three machines

The design does not require any two machines to be online together. If the Pi
pushes to a host and switches off, a VM that has never spoken to the Pi still
gets the Pi's work from that host — the host relays segments it cannot read.
That is tested end to end in
`a_host_relays_one_device_to_another_that_it_never_met`.

## When something goes wrong

**You emptied the synced folder to make room, or a program did.** When more than half of it goes at
once, nothing is deleted from your account: ITSaNAS waits for your answer, in Settings or by
command. `itsanas folder --undo` puts the files back. `itsanas folder --only-here` keeps them in the
account and off this computer: a sealed copy of each stays here until your other machines have proved
they hold it, and it says how many still wait for that. `itsanas free PATH --keep` brings one back.
`itsanas folder --confirm` deletes them everywhere. `itsanas status` opens with the question until it
is answered.

| Symptom | What it means |
| --- | --- |
| `already open in another process` | The daemon, or `itsanas serve`, is running against the same home. Stop it; `itsanas status` still answers while it runs. |
| `wrong passphrase, or the keystore has been tampered with` | Exactly that. The two are indistinguishable on purpose. |
| `nothing opens with this username and passphrase` | A recovery by name failed. The name, the passphrase, or both are wrong, or the account keeps no recovery copy on that coordinator: the message is the same for each, on purpose. Recover with the 24 words. |
| `no node found at …` | Run `init` for a new account or `login` to restore one. |
| `expected to reach device X but Y answered` | The address resolved to the wrong machine. Refused on purpose — the coordinator is not trusted to say who lives at an address. |
| `sync` reports `deferred` | A peer had the log but not yet the chunks. Sync again once the device holding them is up. |
| `doctor` reports missing chunks | Those files cannot be read until the chunks are refetched from a peer. |
