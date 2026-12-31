# Private folders

A folder of the account that opens with a password of its own. An account has as
many as its owner wants, each with another password of 4 to 128 characters (a code of four digits is one),
each with folders inside. Each is shown or hidden: a hidden one is in no list, and its password, typed in a search set to
Private, has the way in appear.

## What it protects, and what it does not

| Somebody who has | Sees |
|---|---|
| a host's disk, the coordinator | what they see of any file: sealed chunks |
| the account open, not the password | a shown folder's title, how many files and how large; a hidden one in no list of the application |
| the account open, and a program that reads its log or its store | that there are private folders, hidden ones too, the exact sizes of their files; no title of a hidden one, no name, no content |
| the account open and an old password | what was in the folder while that password was good, and what came since: see below |
| the password, not the account | nothing |

- A password forgotten is a folder lost. Nothing else opens it: not the 24 words,
  not another machine, not the coordinator.
- **A new password is no new key.** The folder's key is sealed again; the old lock
  stays in the account's log, and opens to whoever has the account and the old
  password. After a password was seen by somebody who has the account too: a new
  folder, the files moved to it, the old one deleted.
- While a folder is open, its key is in the memory of the program that opened it.
- **A file added straight to the folder was never readable by the account alone. A
  file moved in from the account leaves old copies the account's key still opens.**
  Each machine that sees the move sets the old content apart: it gives it to nobody
  any more, not to the account's own other machines either, and shows it in no
  history. It stays on the disk, for a machine that was away and still needs it, until
  somebody destroys it there: *Destroy old copies here*, or `itsanas private destroy`,
  on each computer. Refused while a log of the account is not whole on it. The hosts that
  have old copies are asked to delete them, and do when they need the room: until
  then the account's key still fetches them there.
- Before a move, ITSaNAS names where the same content stays readable: the same file
  under another name, a shared album, a folder another account reads. It leaves the
  albums of the account by itself. **What another account already received is theirs**,
  and no move takes it back.
- Outside ITSaNAS, the original in a phone's own gallery, a copy saved elsewhere or
  sent to somebody and a drive's backup stay where they are. The log keeps the name
  the file had.
- An application somebody rewrote opens no more than this one: what is private is not
  hidden by the program, it is sealed under a key only the password gives. Another
  account has not even the outer layer, the account's own.
- A version before this one shows no private folder, and does not know that a file
  went into one: its history of the file, and *Go back in time*, still offer it.

## Where it is

Ordinary files of the account, under the account's own reserved folder, so that
sync, copies, repair and backups carry them with no code of their own, and no
listing, search, gallery, drive or trash shows them:

```text
.itsanas/private/<folder id>/lock/<title>/<keystore>      an empty file
.itsanas/private/<folder id>/file/<file id>/<sealed name> the sealed content
.itsanas/private/gone/<digest of a path>                  an empty file
.itsanas/private/new/hidden|shown                         an empty file
```

- `folder id`, `file id`: 16 random bytes, in hexadecimal.
- `lock`: what it says is in its path, so a phone that downloads nothing reads it
  from the log. `title` is the title, or for a hidden folder the title sealed under
  the folder's key, marked `~`. The keystore holds the folder's random key, sealed
  under Argon2id of the password (twice the passes of the account's own keystore),
  bound to the folder id. Changing the title or the password writes the new lock,
  then removes the old one. Two machines changing it apart leave two locks, and each
  opens. Files with no lock left (the folder deleted on one machine while another put
  a file in) are still listed, to be deleted.
- `sealed name`: the path inside the folder and, when it is in the folder's trash,
  the day it was put there, and its date; sealed under a key derived from the folder's, bound to
  the file id; padded to a multiple of 64 bytes; cut into path components of 200
  characters. A move, a rename, the trash and the way back are the same file under
  another sealed name: nothing is sealed or sent again. One file id under two
  names (two machines moved it apart) is one file, under the newest. A name too long
  to seal is refused before anything is sealed or deleted.
- the content: records of 64 KiB, each sealed under a key derived from the
  folder's key and the file id, bound to its number and to whether it is the last.
  A record moved, dropped, repeated or taken from another file does not open, nor
  does a file cut short. A film is read from its middle.
- A file is never changed in place: another content is another file id.
- `gone`: a file of the account went into a folder. Its versions up to then are
  offered by no history, no *Go back in time* and no *What changed*; their chunks are
  set apart on each machine, and a machine that protects deletes keeps no copy of it
  in clear.
- `new`: whether the folders made from now on are hidden.

A folder whose password was changed on another machine since it was opened here
takes no other title from here, and closes: the old password would come back. A file
renamed as another of its folder gets a number.

A private file is never written into the synced folder. A machine with a limit does
not fetch one until somebody opens it, and lets it go once others are proved to hold
it. One that is on a single machine counts as not safe yet, like any file.

## A hidden folder and the search

What the search fields do is a setting: **Search**, which finds files and is where
every machine starts, or **Private**, where what is typed is the password of a hidden
folder and searches no file. Private goes back to Search when the application ends or
after 15 minutes without use, unless *Stay on Private after this session* is ticked.
It is a setting of the machine, there whether or not a folder is hidden.

On Private the field of the files, of the photos and of the private folders hides
what is typed and shows *Open the private folder …*, with no need of Enter, once
nobody has typed for 0.9 s, for 4 characters or more.

- **An ordinary search is never a try.** On Search no password is tried and nothing is
  counted, whatever is typed.
- **Guessing by typing.** On Private, five passwords that open nothing are free, then
  the next waits 30 s, doubling to an hour; one is forgotten for each hour without any.
  That is 24 of the ten thousand codes a day in the long run. One count for all the
  hidden folders, since nobody can say which was meant: with fifty of them, each with a
  code of its own, each try has fifty chances. Counted on the disk, so that closing the
  application gives none back; nor does opening one folder give back the tries of
  another. The same words again, and the beginning of a password still being typed, cost
  none.
- **The wait tells nothing.** It is counted the same with no hidden folder, and the
  answer takes as long.
- **Two hidden folders with one password** both appear, and the person chooses. The
  second is made without a word: refused, it would tell the password of the first.
- A shown folder has five wrong passwords free, then 30 s, doubling to an hour.
- **These limits stop a person at a keyboard.** A program that reads the account has
  the locks, and only what Argon2 costs for each try slows it: about an hour for every code of
  four digits, and a long password is what protects from that one. Somebody without the
  account, a host or another member, has no lock to try.
- **Keyboards.** On Android the search tells the keyboard to learn nothing of what is
  typed in it, on the screen and in the page; everywhere the field turns off
  correction and spelling. The words searched are never written to a file by ITSaNAS.
- It is the one password a page of ITSaNAS takes. Every other secret is typed in a
  window of the system, and so is this one when a folder is made, opened from the
  list or given another password.

## Who holds the key

The page's server, or the command, in memory; never the background service. The
service gives sealed bytes and takes sealed bytes. When a file of the account goes
into the folder, or out of it, the service seals or opens that one file with that
file's own key, which it is handed over the loopback connection and never through
a file. A change to a folder is taken with a proof that it was opened: the account
alone changes nothing in it, and can delete it whole.

A folder open in the page closes by itself after five minutes without use, after a
minute out of sight, when the page says so, and with the program. No picture of the
screen is taken of its page on an Android phone.

## What goes in

- From the account: the file is sealed under its new name, read back, and only
  then deleted from the account for good, everywhere, with its small picture here.
  Changed meanwhile, it stays where it is.
- From this device: the page sends it piece by piece, each sealed as it comes;
  nothing in clear is written by ITSaNAS.

What goes out is an ordinary file of the account again, or is saved on this device.

## The trash inside

A delete puts the file in the folder's own trash for 30 days: it is seen, restored
and emptied only with the password. The days are counted when the folder is opened:
nobody else can read which files are in the trash.

Deleting a private folder itself deletes everything in it for good, without its
password: that is what a forgotten password leaves to do. It asks for the title and
the account's passphrase. A hidden folder nobody opens any more is deleted from the
command line: `itsanas private list --hidden`, then `itsanas private forgotten`.
