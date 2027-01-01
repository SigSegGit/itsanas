# Settings of a machine, changed from another one

A NAS, a Raspberry Pi or a server shows no screen. The other machines of its account, a phone
included, can change a few of its settings: how much space it offers, and a pause. This page says
how to choose it, use it and end it, and what it can never do.

**It is off until somebody turns it on, on the machine itself**: in its installer, by a command, or
in its Settings. No other machine can turn it on, and a machine that never says yes holds no more
ways in than before.

## Choose it when installing

| How the machine is installed | The choice |
|---|---|
| The page that opens on a computer (`itsanas setup`) | **Folder and space**, **Advanced**, the box "Let my other machines change what this one offers, and pause it". Empty at first. |
| In a terminal (`itsanas setup --text`) | It asks while it is off; Enter says no. |
| An answers file (`itsanas setup --answers FILE.toml`) | `remote_settings = true` or `false` |
| `install/provision.sh` | `--remote-settings on` or `off` |
| `install\provision.ps1` | `-RemoteSettings on` or `off` |
| A NAS, `compose.yml` | `ITSANAS_REMOTE_SETTINGS: "on"` or `"off"`; the file says `"off"` |
| A NAS, Unraid | the field "Settings from your other machines" |

Left out, nothing is turned on, and running an installer again without it keeps what was chosen.

The NAS image of 0.1.40 turned it on by itself at its first start. A later image turns it off, once,
unless the form says `"on"`. Until you pull one, `itsanas tend allow off` in its terminal does it.

## Turn it on or off later

On the machine itself, at any time:

```sh
itsanas tend              # does this machine let the others? and how the others stand
itsanas tend allow on
itsanas tend allow off
```

In a container, the same commands in its terminal, or `docker exec NAME itsanas tend allow off`. On a
computer with a screen, **Settings**, **My machines** has the box too. It takes effect at once,
whether the background service runs or not: while it is off, nothing asked is done. Turned off for more
than 24 hours, whatever had been asked before has expired.

For a NAS whose container is set up again after you changed a line of its form, the form wins: give
`ITSANAS_REMOTE_SETTINGS` the value you want to keep.

## Use it

**From a phone or a computer**: **Settings**, **My machines**. A machine that lets you shows the space
it offers, a button to pause it for eight hours, and **Resume**.

**By command**, from any computer of the account:

```sh
itsanas tend                                # NAS: offers 500.0 GiB
itsanas tend set NAS --offer 1T
itsanas tend set NAS --pause 8h
itsanas tend set NAS --resume
```

`NAS` is the machine's name, its id, or the start of it. The offer and a pause can go in one command.

The machine does it when the two next meet, at once when both are on, or through a third machine of
the account. What you asked holds 24 hours. The answer comes back the same way:

| You read | It means |
|---|---|
| Asked | The two have not met yet. |
| Done, as you asked | It is changed, and written in its configuration. |
| Its disk can offer … at most | The offer did not change: there is no room for more. |
| It must offer at least … | The offer did not change: the files it keeps need that much. |
| It could not do what you asked | Its own log says why. |
| That machine does not let your other machines change it, or its clock is ahead | Turn it on there, or set its clock. |

When both an offer and a pause were asked, the pause is made even if the offer is refused; `itsanas
tend` and **My machines** show how the machine stands.

**On the machine itself**, its own commands work whatever the choice: `itsanas pledge 1T`,
`itsanas pause 8h`, `itsanas resume`, `itsanas space`.

## What it cannot do

Only the two settings above exist in what one machine can ask of another. Nothing in it deletes,
reads, moves or shares a file, changes a passphrase, withdraws a machine, or runs a command.

- **A pause ends by itself** within a day, whatever was asked: a paused machine calls nobody and might
  never hear that it should resume. A longer pause chosen on the machine is not
  shortened by another one; **Resume** ends any pause, that one too.
- **The offer never goes below what the machine needs** for the files it keeps, nor above what its
  disk holds.

## What it adds to what can be attacked

- **No port, no page, no password.** The ask travels inside the connections the machines of an account
  already open to each other. Nothing new listens on the house's network or on the internet.
- **Who can ask**: a machine enrolled in the account and not withdrawn. Each ask is signed by the
  machine that makes it and sealed for the account: the coordinator, the hosts and the other members
  can neither read nor write one.
- **An ask is done once.** A copy of it sent again later is not done again, and one dated more
  than five minutes ahead is refused.
- **What is left**: somebody who holds one of your machines, unlocked, can change what the others that
  allow it offer, pause them for a day at a time, and end a pause. Withdraw a lost or stolen machine
  (**Settings**, **Account and security**, **Devices of this account**) and its asks are refused.
  If nobody in the house needs it, leave it off.

## How it is made

`itsanas_node::places::tending` holds the two messages, `itsanas-cli/src/tending.rs` the commands and
what a machine does when asked; the design is in [DESIGN.md](DESIGN.md), "A machine with no screen".
The tests are in [TESTING.md](TESTING.md), "Looking after a machine from another one", and
`scripts/nas-image.sh` does it between a computer and a container at every change of the image.
