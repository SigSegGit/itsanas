# The phone as the account's library

How ITSaNAS serves the people the network is most likely to be made of: a
phone with a large library of photos and videos, little time to sort it, and a
second machine that is not always on, or none.

> **A specification, decided by Nicolas on 2026-12-07; nothing in it is built
> yet** unless a line says ✅ with its test. Each part is ⬜ until then.
> [HANDOVER.md](HANDOVER.md) §8 26 orders the work; [ROADMAP.md](ROADMAP.md)
> is the authority on status.

## The case

A beta tester: a 512 GB Android phone holding 150 GB of photos and 90 GB of
videos, 130 GB free; up to a thousand photos a day when travelling; a 500 GB
laptop that is rarely on; a power bank and a large data plan. She has never
sorted her library and wants a constant backup without choosing file by file.

## What the code does today (2026-12-07)

- **A phone folder is an import, not a backup in place.** `PhoneFolder.copy`
  stages each file and `Store::write_stream` seals every chunk into the app's
  own store (`crates/itsanas-store/src/store/write.rs`). The phone holds the
  original and a sealed copy, until `Store::release` lets the copy go once two
  holders proved it (`SAFE_TO_RELEASE`). For 240 GB, the disk is full on the
  first day.
- **The bargain** (`Split::DEFAULT`, 30 parts own for 70 offered,
  `crates/itsanas-coord/src/accounting.rs`) already assumes the owner keeps a
  copy: the network then holds two, break-even is 33/67. Data a device has
  released costs three copies; 25/75 breaks even on it. 240 GB kept on the
  phone needs 560 GB offered; 130 GB offered earns about 56 GB.
- **A phone hosts new data only while charging on an unmetered network**, and
  moves its own files over mobile data only if asked, once a day in the
  background (`itsanas-policy`).
- **Upload**: one 64 KiB chunk per round trip, one peer at a time, 300 s per
  peer per round (`PEER_SESSION_BUDGET`). Not measured on a phone.
- **No gallery link, no duplicate finder.** Identical chunks are already
  stored once per account, and each file carries a whole-file `content_hash`.
- **A restore** reads a whole file into memory (`get_file`): a 4 GB video does
  not fit.

## Decisions (Nicolas, 2026-12-07)

1. **The phone is a host, not only a source.** In Europe today a phone is
   reachable more than 95% of the time. It hosts on battery down to a
   **degraded mode at 20%**, not only while charging, and it accepts the
   network's **regulation transfers over mobile data**: audits, repairs and
   rebalancing of other members' chunks, within its data allowance. A restore
   of several gigabytes is not regulation; it waits for an unmetered network or
   for the owner asking.
2. **Sorting is part of the service.** Her real problem is that she never
   sorts. Until the network can carry people who keep everything, ITSaNAS
   leads gently towards managing data well: it measures what sorting would
   free, and offers it in one click.
3. **Who the network is for.** Most of its capacity will come from people who
   offer terabytes, to rent space out or to secure their own data. Most of its
   people will be phone owners: either with a large machine that is not always
   on and no wish to sync by hand, or with a phone that has more free space to
   share than data to save, once sorting has helped them across.

## The parts

Each part is useful alone; the order is in HANDOVER §8 26.

### 0. Measure first ⬜

Before building, on a real phone with the current release: one month of
photos (about 10 GB) backed up over 4G and over Wi-Fi, with the time, the
battery spent and the data used. The numbers decide whether part D is a
setting or a rewrite.

### A. Back up in place: the original is the local copy 🟨

Built (2026-12-16), the first half: a photo the account has as it is on the phone is noted as
freed there (`phone_folder::sent`), and a round lets its sealed copy go once two other machines
have proved they hold it, with no limit set too (`keeping::round_placed`). Until then the phone
holds both, so an account with one other machine still spends the room twice, and a first backup
larger than the free space goes in parts. Left: what follows, where nothing is sealed ahead; and a
photo a computer rewrote, then edited on the phone after its sealed copy went, makes a conflict
copy, the phone writing it without the version it had (`base_version`).

Sealing is deterministic, so a sealed chunk can be made again from the
plaintext at any time. For a phone folder the store keeps the index entry and
the chunk ids and no sealed blob; a chunk is sealed from the original when a
host asks for it (upload, repair, audit), through a bounded staging area that
empties as hosts acknowledge.

- An original that changes or goes before its chunks are proved elsewhere is
  "not backed up yet", and the phone says so.
- The original is the owner's copy for `REPLICATION_TARGET`, as the sealed
  copy is today; audits and repairs re-derive the ciphertext from it.
- Gain: 240 GB no longer spent twice; the free space can be offered.

### B. Sorting, measured, in one click 🟨

Built (2026-12-08): exact duplicates listed, the oldest to keep first, with the
space removing the copies frees: `itsanas duplicates [--json]` and Settings →
Duplicates (`/api/duplicates`), every system, the phone through its Settings
page (`itsanas_store::duplicates`). What is not hers, with its size (2026-12-09).
The removal (2026-12-16): one button for the copies of every photo, film and
recording, one per file for the rest (a licence is in every project on purpose),
`itsanas duplicates --remove media|all`; the copies go to the account's trash,
the photo in the phone's own library stays. Bursts (2026-12-18): three shots or more of
one folder a second apart, the largest to keep, listed with their gain and removed one burst at a time
on its own button (`itsanas_store::bursts`); by dates and sizes, not by the pictures. Near-duplicates
(2026-12-24, `phone::alike`, *Photos that look alike* in the Photos screen): a 128-bit look of each photo,
taken on the phone and sealed there; the same picture saved again on any day, or another shot of the same
two minutes, grouped with the largest, the rest to the trash on her word. Left: the removal from that
library through Android's confirmation, and the gain against the space offered.

- **Exact duplicates**: the same `content_hash` at two paths (a photo saved by
  WhatsApp and by the camera, an export, a copy). Listed with the space they
  take; "keep the oldest, remove the others" in one click. Cheap: the hash is
  in the index already.
- **Bursts and near-duplicates**: ten shots of one scene, grouped by a
  perceptual hash of a small preview; the sharpest kept, the rest offered for
  removal.
- **What is not hers**: forwarded media (WhatsApp, Telegram), screenshots,
  downloads, shown apart with their size; off by default in the backup.
- **The gain stated first**: "Removing 3 400 duplicates and 8 100 burst shots
  frees 41 GB on this phone and 41 GB of backup: you would need 96 GB less
  space offered." Then one button. Every removal goes through Android's own
  confirmation (`MediaStore.createDeleteRequest`) and the phone's trash.
- **Automatic, as far as it is safe**: exact duplicates may be removed
  without asking each time once she has said yes once; near-duplicates are
  always a suggestion.

### C. What to back up, suggested 🟨

Built (2026-12-17): Settings → Folders sent by themselves lists the phone's folders
of photos and films not sent yet, with their count and size, the owner's own first
and what was received, saved or copied from the screen after (`phone_media.rs`,
`PhoneMedia.kt`). Add opens the system's picker at that folder, whose answer is what
lets the app read it. Without the permission, and in the build for Google Play, the
camera's folder is offered uncounted. When the owner's own folders hold more than the
account has room for, the list says both figures. Left: the same on first run, and whether the position stays in the photos read through
the picker (to check on a real phone).

On first run and in Settings, the phone's media by folder, with sizes, read
from MediaStore (`READ_MEDIA_IMAGES`, `READ_MEDIA_VIDEO`,
`ACCESS_MEDIA_LOCATION` to keep the position in the photos): the camera
ticked, forwarded media, screenshots and downloads not; the total set against
what the account can hold, and against what sorting (part B) would free. The
folder picker stays for anything else.

### D. A constant backup, and a phone that hosts 🟨

Built: hosting on battery down to a 20% reserve (2026-12-09). 2026-12-17: up to
sixteen chunks on the way to a host at once, whole files first, photos before films
and the newest first, in what the phone copies in and in what it sends; a photo keeps
its own date in the account; a restore asks ahead the same way. Then: a sending stops by
itself before the host hangs up, so each round also hears the other machines; a backlog
goes to two machines at once and on without a pause while some of it leaves; the Files
screen says what no other machine holds yet and, from the last pace, how long it takes.
A computer that places by measure sends half of each page of its queue from the files first in that
order (2026-12-18). Not measured on a real phone. Left: regulation on mobile data.

- The policy (`itsanas-policy`) follows decision 1: hosting on battery down to
  20%, degraded mode below (answer audits only); regulation transfers on
  mobile data within an allowance; her own new photos sent every round on
  mobile data within that allowance, not once a day.
- While the backlog is not empty, rounds follow one another instead of one
  every fifteen minutes (or the pace chosen on the Settings slider): on the
  screen without a pause, with the app closed by passes that follow a cut one
  (six on battery), and on Android 14 and later under "Send now", a transfer
  job the person starts, with no foreground service and no six-hour cap
  (DESIGN, "A phone with its app closed");
  the first big backup is planned for nights on Wi-Fi, with an estimate shown.
- Throughput: several `store_chunk` in flight per session, two or three hosts
  at once, a longer `PEER_SESSION_BUDGET` while the backlog is large; newest
  first, photos before videos.

### E. Restore, whole 🟨

Built (2026-12-08): a phone's `get` streams each file into a temporary file
beside the destination, renamed once its hash matched
(`a_phone_restores_a_large_file_without_holding_it_in_memory`). Left: the
whole library restored onto an empty phone.

A restore streams each file to disk instead of reading it into memory, and is
tested on the whole library onto an empty phone: a backup is proved by its
restore.

### F. Free the phone, keep the memories 🟨

Built (2026-12-23), the gallery alone: the Photos screen of the Android application, every photo
and film of the account by month (`itsanas_store::gallery`), small pictures made from what is on the
phone, sealed and bounded (`phone::thumbs`), one that is elsewhere fetched when opened. No preview
travels between machines: a photo this phone never held is a placeholder until it is opened.

Built (2026-12-24), freeing the phone (`phone::offload`, *Free this phone* in the Photos screen):
photos older than a year, six months, a month, or all, leave the phone's own folders. The
application reads each original again; it goes only when its bytes are the account's file as it is
now and two other machines each prove, at that moment, every one of its chunks, with questions no
other machine was asked. A photo changed between the reading and the delete stays. What messaging
applications show is not offered. The small picture of each is kept for good, sealed, outside the
bounded ones; the whole photo is fetched on a tap, and *Put it back on this phone* writes it where
it was. The screen says, before she confirms, that opening one then needs a connection and one of
those machines on.

Built (2026-12-24), the same by itself (`Offload.byItself`), off until the person asks for it on the
same screen: under 5, 10 or 20 GB left, a background pass frees the oldest photos and films, just
enough for that room and a tenth more, never one of the last month, never from a memory card. Same
proof by two other machines, same small picture kept; tried at most every six hours, when the policy
lets files move, and said in a quiet notification. One touch turns it off.

Built (2026-12-24), looking back: albums and favourites (`itsanas_store::albums`), empty files of the
account whose paths say them, so that albums filled apart on two devices join; a photo is known in them
by its content, moved or restored. The photos of these days in other years are above the months
(`gallery::memories`). A photo edited is another photo, and leaves its albums.

Built (2026-12-26), the iPhone (`phone::roll`, `ios/ITSaNAS/Roll.swift`, *Photos of this iPhone* in
Settings): its library goes to the account, the last photos first and the films after them, both files
of a Live Photo together, over Wi-Fi, held back while no other machine has taken what was sent. When the
person asks, the photos of more than a month, six months, a year, or all leave it: each is read again,
two other machines prove every chunk of it at that moment, and iOS asks before it erases. The page of
the photos shows them, a Live Photo as one.

Left: the library of a real iPhone; a reduced copy in the system gallery, a choice at its cost in space; a
motion photo in two files or a burst freed as one.

## What can go wrong

- An original edited in place after its chunks were sent: the index must not
  serve the old chunks as the current file, nor remove the new one.
- A removal of a duplicate whose "copy" is the only one that is backed up.
- MediaStore ids reused after a delete; SD cards; HEIC and motion photos.
- Previews are personal data: sealed like everything else.
- A backlog of 240 GB must never spend the data plan beyond its allowance nor
  the battery below its floor.
