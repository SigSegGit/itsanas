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
   `itsanas share give FOLDER --with NAME [--read-only]`, and Settings → Shared folders.
2. *Accept*: the other person sees "NAME shares FOLDER with you" and accepts or refuses. Nothing is
   written in an account that did not accept. `itsanas share accept|refuse`.
3. The folder is in both accounts, for the one who accepted under `Shared/<name>/<folder>/`, and
   every machine and phone of each sees it as any folder.
4. *Stop*, by either: both keep what they have, and it no longer moves.

## How it is said

Agreements are files of the account, read by all its machines, as `itsanas_store::rooms` does:
`.itsanas/shared-given/…` and `.itsanas/shared-with/…`. One row a share: an id drawn at random, the
other account (id and name), the folder's path here, the rights, and whether it stands. Both sides
must stand for anything to move. Paths under `.itsanas/` are never shared, nor is a folder inside
another shared one, nor the root.

## How it moves

New requests at the next protocol version, appended, answered only to a device whose claim proves
the account named in a share that stands:

- `SharedOffers`: the shares given to the caller's account (id, folder's name, rights).
- `SharedList { share, after }`: a page of the folder, by path: size, date, content hash, whether it
  is deleted, and the earlier content hashes of that path in this account's log, newest first,
  bounded. Computed from the log walk; the same digest as last time is answered "nothing new".
- `SharedRead { share, path, hash, from }`: a bounded piece of that content, opened here and sent in
  the session.

Each side only ever writes in its own account, from what it reads of the other. For a path, with
`mine` and `theirs` (absent counts as a value) and each one's past:

1. the same content: nothing;
2. `mine` is in their past and `theirs` not in mine: they moved on from what I have: take theirs (a
   delete goes to this account's trash, by this account's own rules);
3. `theirs` is in my past and `mine` not in theirs: they are behind: nothing, they will take mine;
4. each in the other's past (a file put back as it was): the later date wins, then the greater hash;
5. neither: both edited. The same rule on both sides picks which keeps the name (the later date, then
   the greater hash) and the other is kept beside it, as a conflict copy named from its hash, so
   both accounts end with the same two files.

A side that may only read takes, and is never taken from. A side whose own log is still being read
(a restored machine), or that is behind on it, takes nothing yet. Several machines of one account may
do the same at once: they write alike versions, which are one file already.

## What must not happen

- A path that leaves the folder (`..`, absolute, `.itsanas`, a name the system cannot hold).
- A file the other side can make arbitrarily large, or a listing without end: bounded, and the
  account's free space and split are respected; a share that no longer fits says so and stops there.
- A device withdrawn, an account that has not accepted, or a third account reading a page or a byte.
- An emptied folder on one side (a disk that dropped, a restore under way) deleting the other's: many
  deletes at once (over half the folder and over 20 files) wait and ask.
- A share making a file of the account reach the other because it was moved into the folder by a
  rename of another machine: that is what the folder is for, and it is said when giving.
- An older version of ITSaNAS: it does not know the requests; the share waits, and says for what.

## Steps

1. Agreements: rows, commands, tests. 2. The rule above as a pure function, with every case and
drawn histories (two accounts, several devices each) ending the same. 3. Requests and serving.
4. The round: taking, bounds, the deletes that wait. 5. Settings, notices, the phone's page.
6. Two real daemons of two accounts, a cut network, a restored machine.
