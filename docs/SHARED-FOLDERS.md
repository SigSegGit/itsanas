# A folder shared by two accounts

Decided by Nicolas, 2026-12-23. Two people who each have an account keep one folder together: a
couple's photos, a trip, papers. Never a public link.

## The rule everything follows

**No key is shared.** Each account keeps its own copy of the folder, under its own keys, in its own
log, on its own hosts. A device of one account hands the files, inside the encrypted session, to a
device of the other, which writes them in its account as it would any edit of its own. Hosts stay
blind. Ending a share needs no re-encryption and takes nothing back: what the other person received
is theirs, as with anything one gives.

What it costs is said where the share is made: the folder counts in both accounts.

## What a person does

1. *Give*: a folder of the account, a name (the other account's), "can edit" or "can only read".
   `itsanas share give FOLDER --with NAME [--read-only]`, and Settings → Shared folders. The name is
   looked up where names are kept, as for an invitation: `NAME#CODE`, with the code of their account
   (`itsanas status`, Shared folders), holds that answer to the account meant. One folder may be
   given to several accounts.
2. *Accept*: the other person sees "NAME shares FOLDER with you" and accepts or refuses. Nothing is
   written in an account that did not accept. `itsanas share accept|refuse`. The offer comes with a
   connection between machines of the two accounts; when there is none yet, `itsanas share from NAME`
   goes to ask. The name shown is the one the directory gives for that account, never what the offer
   says of itself; it is looked up once a session at most, and what a person was shown does not change.
3. The folder is in both accounts, for the one who accepted under `Shared/<name>/<folder>/`, and
   every machine and phone of each sees it as any folder.
4. *Stop*, by either: both keep what they have, and it no longer moves.

## An album, or a few files

The same shared folder, made by the app. Nothing else moves data, and the other account may run a
version that knows no album: it has a shared folder like any other.

- **An album** shared for the first time becomes the folder `Albums/<name>/`: each photo is named there
  a second time and its content stored once. From then on what the folder holds is what the album
  shows. A photo added is a file added there; taken out, that copy goes to the trash on both sides and
  the photo stays wherever else the account has it; one that is nowhere else, as one the other person
  added, is first kept in `Photos`. The other person sees an album of the same name by
  itself, and what they add is in it, when they were given to add.
- `itsanas share album NAME --with ACCOUNT [--can-add]`; on the page and on Android from the album's
  own bar; the iPhone draws the page. The favourites are not shared, nor an album with no photo.
- **Files** go as a small folder made for them, `Sent/<account>/<first file>`, to read only:
  `itsanas share files PATH... --with ACCOUNT`, or *Send to a member* on files chosen in the Trash and
  Files page, on Android and on an iPhone. The same files sent twice to one person are one folder.
- **Before it is made it says**: the other person will have a copy of their own, and stopping takes
  nothing back.
- **A photo is shown once** in the gallery, though the album holds a second name of it. To delete it
  there deletes the copy in an album made here too, and the question says so. What was sent, a folder
  shared as it is and one received keep theirs. *Duplicates*, *Alike* and *Free the
  phone* leave out what an album or a folder shares.
- An album holds the photo it was given: the person's own, edited afterwards, is another photo; one
  edited inside the album is edited for both. A new name is this account's alone, the folder keeps its
  own.
- An older version on the same account, or a second machine, puts photos in the album one by one as it
  always did: a machine that knows shared albums moves them into the folder at its next round.
- Stopped, by either, or deleted: both keep the photos they have.

**An offer reaches every machine of the account.** A phone answers no call, so the machine that hears
of an offer writes it in the account (`.itsanas/shared-offered/`), sixteen a day at most, and any
machine answers it. Android says it in one quiet notification, once, and shows it over the photos and
the files with *Accept* and *Refuse*; an iPhone asks when its Files screen opens.

## How it is said

Agreements are files of the account, read by all its machines, as `itsanas_store::rooms` does:
`.itsanas/shared-given/…` and `.itsanas/shared-with/…`. One row a share: an id only this
account can work out, from its key, the folder and the other account, so that two of its machines that
share one folder at once make one share (a version up to 0.1.35 draws it at random), the other account (id and name), the folder's path here, the rights, and whether it stands. Both sides
must stand for anything to move. Two machines that say different things at once: the end wins, then
"only read". The rights may be made less under the same id; to let change what was given to read is a
new share, which the other accepts again, because the giver would then read what they put there. An id that ended never stands again; sharing the folder anew is a new share, which goes
on in the same place. Paths under `.itsanas/` are never shared, nor is a folder inside another shared
one, nor the root, nor a folder received: only who gave it says who has it. At most 32 at once.

## How it moves

Four requests at protocol 16, appended, answered only to a device confirmed as one of the account
named in the share. A claim alone is not enough. The answer about a device is asked for again after
five minutes: a device its account withdrew reads for five minutes more at most, no longer once a
machine of the account passed the withdrawal on, and up to two hours if the coordinator cannot be
asked (no answer, or its questions of the minute are spent):

- `SharedOffers`: the shares with the caller's account (id, folder's name, rights, whether each side
  stands).
- `SharedList { share, groups, after }`: a page of the folder, by path. The paths are in 256 groups,
  and the caller sends one 8-byte digest a group of what it holds: only the groups that differ are
  listed, and nothing has to be remembered between two sessions. A row has the size, date, content
  hash, version and its author, or that it is deleted, and what the path held before, the newest
  first, at most 40.
- `SharedRead { share, path, hash, chunk }`: one chunk of that content as its account cut it, opened
  there and sent in the session. Several are asked at once. What came is sealed in the home and is
  not asked again after a cut; the whole is checked against the hash before it takes the path.
- `SharedTurn`: the listener takes its turn on the same connection. A phone, or a machine nobody can
  dial, gives what it changed that way.

What a path held is read from the account's logs, for the shared folders alone, and kept until a log
moves. It is what a person saw there: a file that went to the trash was deleted, one taken out of it
came back. A rename is a delete and a new file; the content is found here under its old name and is
not fetched.

Each side only ever writes in its own account, from what it reads of the other. For a path, with
`mine` and `theirs` (deleted counts as a value) and each one's past:

1. the same content: nothing;
2. `mine` is in their past and `theirs` not in mine: they moved on from what I have: take theirs (a
   delete goes to this account's trash, by this account's own rules);
3. `theirs` is in my past and `mine` not in theirs: they are behind: nothing, they will take mine;
4. each in the other's past (a file put back as it was): the history that went through all the other
   did, in that order, is ahead. Only when neither did, the later date, then the greater hash. (By
   the date alone, an older file put back would be undone by the side that is behind.)
5. neither: both edited. The same rule on both sides picks which keeps the name (the later date, then
   the greater hash; always the giver's in a folder given to read) and the other is kept beside it,
   as a conflict copy named from its content, so both accounts end with the same two files. An edit
   stands before a delete that did not know of it.

**The version is kept.** What is taken carries the version and the author it has in the other
account, when that version has seen all this account's: two machines that take one after the other
then agree on which came last, and what goes back is the same version. What it says of this account's
own devices beyond what their logs show is dropped: believed, it would hide edits made here.
Otherwise the new version comes after both, the same on whichever machine makes it.

**An account's own conflicts stay its own.** A conflict copy inside one account has a name that says
which device's version it was, and that name means nothing in the other. Such a copy is not told and
not accepted; before the comparison it takes the name its content gives it, and is then a file like
any other in both. A version that lost its name, and whose copy was
settled, is over for the account: a machine that still held it deletes it, or nothing the other sends
could be written over it there.

A side that may only read takes, and is never taken from. A side whose own log is still being read
(a restored machine), or that is behind on it, takes nothing yet. Several machines of one account may
do the same at once: they write alike versions, which are one file already.

**Shared again, a folder starts from what both hold.** What each side deleted while it was not shared
is not replayed on the other: a file only one side still has is given back, never taken away
(`red_team_a_folder_shared_again_does_not_replay_the_deletes_made_apart`).

## What must not happen

- A path that leaves the folder (`..`, absolute, `.itsanas`, a name the system cannot hold): looked
  at on both sides.
- A file the other side can make arbitrarily large, or a listing without end: bounded, and the
  account's free space and split are looked at before anything is fetched; a share that no longer fits
  says which file and stops there. One session takes at most 45 seconds and 2 GiB, then goes on at the
  next.
- A device withdrawn, an account that has not accepted, or a third account reading a page or a byte.
- An emptied folder on one side (a disk that dropped, a restore under way) deleting the other's: many
  deletes at once (over half the folder and over 20 files), or all of a folder of several files, wait
  and ask. All are counted before one goes: when the list was not read to its end, none goes. The yes
  is for a day and for the number shown; one more, and it is asked again.
- Two names that differ by case only: the account has both, and a disk that cannot keep both shows one.
- A file edited in the synced folder and not read yet when a newer one comes: both are kept.
- A share making a file of the account reach the other because it was moved into the folder by a
  rename of another machine: that is what the folder is for, and it is said when giving.
- What came of a long file lost because the next machine met of the other account let that content go,
  or has not heard of the file: the pieces stay until the whole is here, or fourteen days after the
  last. A file the other side sends wrong, or cannot read, stops no other.
- A folder said to be up to date while a file of it did not come: a file seen there and not received is
  noted, and a machine that has not heard of it settles nothing. Who gives the folder is told that it
  was accepted, not that all of it was received.
- A round begun again every half minute for a file on no machine that answers: one is hurried only
  when the last brought something.
- An older version of ITSaNAS: it does not know the requests and is not asked; the share waits, and
  says for what.

## Steps

All done, 2026-12-23, with their tests:

1. Agreements (`itsanas_store::sharing`). 2. The rule as a pure function (`sharing/rule.rs`), every
pair of short histories, and drawn ones of two accounts with five machines, and of three on the one folder
(`itsanas-node/src/sharing/tests/drawn.rs`; `ITSANAS_SHARED_SEEDS="0..100 60"` runs more of them).
3. Requests and serving (`itsanas-net/src/protocol/shared.rs`, `itsanas-node/src/sharing.rs`).
4. The round (`sharing/taking.rs`). 5. `itsanas share`, Settings, the phone's page.
6. Two real daemons of two accounts, a cut network, a laptop lost and restored from its words
(`itsanas-cli/src/daemon/shared_folders.rs`).

Left: twenty deletes a session are under the guard, so a peer that spreads them out empties a folder
slowly; they go to this account's trash, by its own days.
