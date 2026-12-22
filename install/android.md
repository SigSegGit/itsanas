# Android

How to build the app, and what Termux is for. What the app does and does not do is
in [`docs/PARITY.md`](../docs/PARITY.md), one row per capability; how it is signed,
installed, updated and tested is in
[`docs/ANDROID-RELEASE.md`](../docs/ANDROID-RELEASE.md).

## The app

Kotlin and Compose over the same Rust core, through a JNI boundary in
`crates/itsanas-android`. It is not a port: the data path, the crypto, the
store, the sync round and the keystore handling are the same code the desktop
runs, cross-compiled. `crates/itsanas-node` holds the parts both shells use, so
the passphrase handling exists once rather than twice.

Build it:

```sh
sh scripts/build-apk.sh
```

It needs the Android SDK and NDK 27.3, and it produces
`android/app/build/outputs/apk/`. About 19.5 MB with three ABIs inside.

Each release carries the signed application (`ITSaNAS-<version>-Android.apk`).
The phone finds the account's other machines by itself, through the coordinator
and on the local network.

## Termux, for a shell

Different thing, still useful, and it predates the app:

```sh
pkg install git && git clone https://github.com/SigSegGit/itsanas && cd itsanas
sh install/android-termux.sh
```

`install/linux.sh` will not work there — Termux has no `apt-get` (it uses
`pkg`), no systemd, and on some devices no `/proc/meminfo` the script can read.

This builds the command-line tool for the phone's own processor and stores a
file and reads it back on it. The app proves the core runs on ARM through JNI;
this proves the **whole test suite** runs on the real silicon, which is a
different guarantee and the reason it stays. Half the constants in this project
— the chunk size, the memory the key derivation may use, how much work an audit
round is allowed — are chosen for ARM devices.

It refuses a 32-bit Termux (the Google Play build, which is unmaintained), and
it handles the stale package mirror by name, because "E: Unable to locate
package rust" is the most common way this fails and it reads as if the package
did not exist.

Two things to know before you spend the time:

- **Android kills background processes aggressively.** Termux needs a wake-lock
  and an exemption from battery optimisation, and Samsung's One UI is stricter
  than stock. A daemon left running overnight will usually be dead by morning.
  The app runs under the system's own jobs instead; Termux has no such thing.
- **This is a shell, not a client.** No notification, no file picker, no
  integration with the gallery or Documents. Use the app for that.

## What the app shares with the computers

The setup and Settings page, the rules it applies (a username is checked at the
coordinator before an account is made, a new passphrase has six to 128
characters, space is suggested by one rule from the disk and from what the
account's other machines offer), its French and its dark theme are those of the
library `itsanas-cli`, the same on every platform. `docs/PARITY.md` lists, for
each capability, where it exists and why not where it does not. What must never
be a web page stays in the app's own screens: the 24 words, the passphrase and
Unlock.

## Removing either of them

The app: uninstall it like any other, which takes the account with it — its
keystore and store live in the app's private directory and Android deletes
them. **That is the only copy of this device's sealed master secret.** If it is
also the only device on the account, the twenty-four words are all that is left.

Termux: `sh install/android-termux.sh --clean` inside Termux, which hands over
to `install/clean.sh` like every other entry point here.
