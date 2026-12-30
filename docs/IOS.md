# The iPhone app

A first version: open the account, list it folder by folder, add a file,
fetch a file, delete it to a trash, run a round, and the shared page for creating the account and
for Settings. It runs on iOS 14 and later, which includes the first iPhone SE
(it stops at iOS 15).

## How it is put together

| Piece | Where |
| --- | --- |
| The core | unchanged, built as a static library for `aarch64-apple-ios` |
| What both phones ask the core (open, list, fetch, add, free up, round, status) | `crates/itsanas-cli/src/phone.rs` and `phone/`, called by Android through JNI and by the iPhone through C |
| The C boundary | `crates/itsanas-ios`, its header in `crates/itsanas-ios/include/itsanas.h` |
| The setup engine and Settings, as a page | `crates/itsanas-cli`, served on 127.0.0.1 and shown in a `WKWebView`, as on Android |
| The application | `ios/`, Swift and UIKit, described by `ios/project.yml` (XcodeGen) |

**Every answer is one JSON envelope**, `{"ok": …}` or `{"error": "<sentence>"}`,
freed once by `Core.swift`. The sentence is the one the command line prints.

**Secrets are asked by the app, not by the page.** The page's engine leaves its
question in a mailbox; the app polls `itsanas_next_request` while the page is
on screen, asks in a native alert and answers with `itsanas_reply`. A reply to
a question nobody waits on is dropped
(`red_team_a_stray_reply_cannot_answer_the_next_question`), and an engine
whose page was left stops asking
(`red_team_an_iphone_engine_whose_page_was_left_asks_nothing`).

**The passphrase stays in the Keychain**, on this device and readable from the
first unlock after the phone starts, once it has opened the account
(`red_team_a_passphrase_that_does_not_open_is_not_remembered`). Coming back to
the app opens the account with it; Sign out forgets it
(`a_remembered_passphrase_comes_back_until_it_is_forgotten`).

**Touch ID or Face ID can lock the app's screen**, from Settings. The unlock
screen then asks for a finger before opening the account
(`red_team_touch_id_on_makes_the_unlock_screen_ask_for_a_finger`), and a refused
finger leaves the passphrase field. It locks the screen and does not encrypt the
item, which a round in the background has to read. The engine is told there is
no remembered passphrase
(`red_team_touch_id_keeps_the_passphrase_from_the_engine`), and the lock does not
turn on with nothing to open
(`red_team_touch_id_with_nothing_remembered_stays_off_and_says_so`). A finger
enrolled after the lock was turned on opens nothing: the first finger records
which ones are enrolled (the system's `evaluatedPolicyDomainState`), and then
only the passphrase opens, until the lock is turned off and on again
(`red_team_a_finger_enrolled_after_touch_id_was_turned_on_opens_nothing`).
That state does not always change: the simulator kept it through an enrolment
change (2026-11-16), and kept the sealed item below as well (2026-11-17), so
step 5 of the hand test is a person's, on a real iPhone. So turning the lock on also seals an item to the fingers
enrolled then (`.biometryCurrentSet`), which iOS deletes itself when a finger
is added, and the unlock screen reads it with the finger it has just asked
(`red_team_touch_id_on_seals_an_item_to_the_fingers_enrolled_then`). A lock
turned on by 0.1.20 or before has no such item: only the passphrase opens until
Touch ID is turned off and on again in Settings.

**A delete follows this phone's rules**, as on every machine: by default the
file goes to the account's trash for 30 days; the trash screen restores it or
deletes it from every machine, asking who is there first (Face ID, Touch ID or
the passcode, the passphrase without them), once for its Empty button too
(`a_trashed_file_leaves_the_list_comes_back_and_can_be_deleted`). The rules and
the days are set in Settings, Trash (HANDOVER §8 13).

**Settings hides what an iPhone does not do**: lending space, the mobile-data
choices and the update check (`Features::IPHONE`), and `/api/hosting` refuses
(`red_team_an_iphone_is_refused_hosting_whatever_the_page_hides`).

**A round runs while the app is away**, when iOS grants the time and chooses
when: a short refresh brings the listing, a longer task on the charger moves
contents unless the network is metered
(`a_background_pass_opens_with_what_is_remembered_and_goes_for_a_round`). The
trash empties in it too
(`a_background_pass_deletes_what_the_trash_has_held_long_enough`). It runs with Touch ID on too
(`a_background_pass_runs_with_touch_id_on`).

**The unsafe code is two blocks**, in `crates/itsanas-ios/src/c.rs`: reading a C
string and taking back one the app was given. `scripts/check-unsafe.py` fails
if it spreads.

The #387 build has been installed by hand on a first iPhone SE, signed with a
free Apple ID.

## The photo library

*Photos of this iPhone*, in Settings, off until it is turned on. The application copies a few
photos at a time out of the library (`ios/ITSaNAS/Roll.swift`), and the core decides which, where they
go and what was sent (`phone::roll`): the newest first, the films last, under
`Phone/<phone>/<year>/<month>/`, both files of a Live Photo together. It goes on over Wi-Fi alone, while the
application is open and in the time iOS gives it closed, and waits when the other machines have not taken
what was sent yet or when the phone has little room left.

*Free this iPhone* offers what was sent, has not changed since and is older than the age chosen. The
application runs a round first, over Wi-Fi alone as for sending, reads each photo again, and it is erased only when its bytes are the account's file as it
is now and two other machines have just proved every chunk of it; iOS then asks the person, and keeps it in
*Recently Deleted*. Deleting a photo on the iPhone never deletes it from the account.

## What iOS does not allow that Android does

| Android | iPhone |
| --- | --- |
| Jobs of the system, a new photo and an alarm run the app closed | No equivalent. The app closes the store when it leaves the screen |
| Hosting for other members while charging | Not offered: iOS ends a background process within minutes |
| Scheduled sync by the policy | `BGTaskScheduler` runs a round when iOS grants one; see above |
| Install an APK by hand | Every app is signed by an Apple ID, see below |

## Building

CI builds it on every change to `crates/itsanas-ios`, `ios/`, the crates it
depends on, or `scripts/build-ios.sh`: job **The iPhone app** in
`.github/workflows/ci.yml`, on a GitHub macOS runner. It builds the core for
the phone and the simulator, runs the Swift tests on a simulator, and keeps
an unsigned package, `ITSaNAS-unsigned-ipa`, as an artifact of the run.

On a Mac with Xcode:

```sh
brew install xcodegen
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
sh scripts/build-ios.sh test
open ios/ITSaNAS.xcodeproj
```

## Installing on an iPhone with a free Apple ID

Apple lets an app onto an iPhone only when it is signed by an Apple ID. A free
Apple ID can do this, but the certificate expires after about 7 days, and then
you install the build again. The free option is enough for personal use; it is
not the same as the App Store or TestFlight.

### On a recent iPhone

The same app runs on every iPhone from the first SE to the current models
(iOS 14 and later, arm64). It fills the screen of each: the unit tests check
it on the SE simulator and on the newest iPhone the CI's Xcode simulates
(`testTheAppFillsTheScreenOfAnyIPhoneRatherThanTheFirstSEsBox`). Two things
differ from an old phone:

- **Developer Mode.** Since iOS 16, an app signed by an Apple ID rather than
  bought from the App Store opens only once Developer Mode is on: Settings →
  Privacy & Security → Developer Mode, then restart. The switch appears after
  the first such app is installed.
- **Face ID** instead of Touch ID: the app asks for it with its own sentence
  (`NSFaceIDUsageDescription`), and the account unlocks the same way.

Without a free Apple ID's weekly re-signing, the routes Apple supports are
TestFlight and the App Store, both through a paid Apple Developer membership,
which is the project owner's to take or not.

### From a Mac, with Xcode

1. Plug the iPhone into the Mac and trust the Mac on the phone.
2. `sh scripts/build-ios.sh`, then `open ios/ITSaNAS.xcodeproj`.
3. Xcode → Settings → Accounts: add the Apple ID.
4. Select the ITSaNAS target → Signing & Capabilities: choose the team of that
   Apple ID. If `fr.ngas.itsanas` is refused, change the bundle identifier to
   one of your own.
5. Choose the iPhone as destination, then Product → Run.
6. On the phone: Settings → General → Device Management (or Profiles & Device
   Management) → trust the developer.

### From Windows, with the package from CI

1. Download the CI artifact `ITSaNAS-unsigned-ipa` (step 0 of the hand test
   gives the command).
2. Install it with a sideloading tool that signs it with your Apple ID, such as
   AltStore or SideStore (Sideloadly also works).
3. The same 7-day limit applies with a free Apple ID; after that, sign again.
4. The signed app is for your own phone; distribution to other people still
   needs an Apple-supported distribution route.

## The hand test

Steps 1 to 4, 8 and 9 run by themselves now, on a simulator, in the Mac job
of every run that touches the iPhone app: `scripts/iphone-e2e.sh` (called by
`sh scripts/build-ios.sh test`) starts a coordinator and a computer of the
account on the Mac, and the UI tests in `ios/ITSaNASUITests` do what a person
did by hand:

1. log in to an existing account with its name and passphrase: the file list appears;
2. a file put on the computer is listed after Sync, and opens;
3. the trash: a deleted file waits in the trash with its days, Restore brings
   it back, and "Delete" from the trash asks who is there (the passphrase, on a
   simulator without a passcode), then removes it from the computer too after a
   round;
4. Touch ID on in Settings: back from the home screen a finger is asked, one
   that is not enrolled leaves the passphrase field, which opens; the enrolled
   one opens;
8. Settings, its sections opened, shows no Disks, no USB key, no Advanced
   section, and no lending of space, not even an empty section for it;
9. Sign out locks the app, and the app opened again asks for the passphrase.

`FreeTest` adds one more, as Android's does: the file from the computer,
fetched to the phone, swiped and freed up, stays, and the line above the list
says it was kept, since no two machines have proved yet that they hold it. After
a round that changed anything, that line names it ("2 new: a, b · 1 changed:
c"), from the `new`, `changed` and `gone` of the round's answer.

`AlwaysTest` keeps a file always on the iPhone from a long press, and finds it
among the files that came last, behind the clock of the search field, as
Android's does. `OrderTest` puts a folder in another order from the line above
it, and opens a file's details from the same long press.

`FileEditsTest` adds two, as Android's `VersionsTest` and `RenameTest` do: a
file the computer put twice shows its earlier version on the Versions screen
(a swipe, then Versions), and a tap brings it back as the file now; a file
renamed from its swipe leaves its old name, on the phone and, the script
checks afterwards, on the computer.

`RollTest` turns *Photos of this iPhone* on, lets iOS ask, and the script finds the simulator's photos on
the computer.

`FileEditsTest`, which runs first, and steps 1 and 4 start from an empty phone; the others open the account the
step before left on it. A login fetches the account's recovery copy, which the
coordinator gives one username five times in 15 minutes, and a run has more
steps than that.

The fingers are the simulator's. What is left for a person is what no
simulator does: a real iPhone, a real finger, and iOS deciding when a round
runs. Each step says what to do and what must be seen; note the step's number
and OK or KO, with a screenshot for a KO.

0. **Get the build** from the last green run of `main` (or of the release's tag), then sign and install
   it with your Apple ID in Sideloadly or AltStore:

   ```sh
   gh run download --repo SigSegGit/itsanas --name ITSaNAS-unsigned-ipa --dir ios-ipa $(gh run list --repo SigSegGit/itsanas --branch main --workflow CI --status success --limit 1 --json databaseId -q '.[0].databaseId')
   ```

   Keep `bash scripts/iphone-watch.sh` running on the PC, with the phone on
   USB, from the start: it keeps the app's log lines, collects its crash reports
   and ends with a verdict (background rounds seen, no crash, no panic). Open the
   account on the phone (log in, or create one).
5. **A finger added.** In the app's Settings, Account and security, turn on the
   fingerprint; then add a fingerprint in iOS's Settings, Touch ID & Passcode,
   and come back to the app: no finger opens it, the passphrase does. Turn the
   fingerprint off and on again in the app's Settings: a finger opens it again.
   The PC's log shows the `ITSaNAS finger` line of each try; for a KO, note its
   `item` status. The simulator cannot do this step: its enrolment change moves
   neither the fingers' state nor the item sealed to them.
6. **A round in the background.** First check that iOS's Settings, General,
   Background App Refresh lists ITSaNAS, switched on: if it is missing, the
   free signing dropped the background modes, and say so. Then put a new file
   on a computer, leave the app for the home screen, and leave the phone on
   its charger on Wi-Fi for an hour or more. The PC's log shows a line
   `ITSaNAS background` when iOS grants a round; open the app without pressing
   Sync: the new file is listed.
7. **The same with Touch ID on** (Settings, Account and security, the fingerprint), as
   step 6: the round still runs, and the app still asks for a finger when opened.

And on Windows, for the passphrase sealed behind Windows Hello:

11. **The library.** Settings, *Photos of this iPhone*, turn it on and allow all photos: the count goes up,
    and the photos are on `/photos` of a computer, a Live Photo as one that plays. Then *Free this iPhone*, *a year
    ago*: iOS asks, the photos leave the library, and are still on the computer. Note how many went in how long.
    (This one is on the iPhone.)
10. On a PC brought to the release that carries it (`itsanas update`), in
    Settings, Account and security, turn on Windows Hello, then
    "Change my passphrase".
    Windows Hello is asked before anything changes; refuse it: the passphrase
    is unchanged and the old one still opens. Do it again and accept: sign out
    of Windows and back in, and the service starts, with Windows Hello, on the
    new passphrase.

## From the PC, with the iPhone on USB

Windows sees the phone through Apple's driver (iTunes or Apple Devices).
`libimobiledevice` reads it from there without Xcode:

```sh
ideviceinfo -k ProductVersion
idevicesyslog | grep -i itsanas
```

These read the device's information and log; they do not build or sign.
