# One interface, and where it stops

A feature lives in the library, and a shell draws only what it alone can
(`docs/ARCHITECTURE.md`). The setup page and Settings are the same page on a
computer and on a phone, from the same engine; what a phone lacks is hidden by
`Features` (`crates/itsanas-cli/src/setup/web/features.rs`) and refused by the
routes behind it. This table says, for every capability, whether each platform
has it.

Each cell is `✅` (it has it) or `⬜` followed by the fact that explains why not.
`scripts/check-parity.py` reads the source and refuses a table that has drifted:
a command, a page heading, a route or a `Features` field with no row, a phone
feature marked present when it is off (or the other way), an empty cell, a `⬜`
with no reason. A row is added in the commit that adds the thing.

A cell about Android describes what the library and the page do for the phone.
The app draws the page in a web view and keeps native only the screens that must
never be a web page (the secrets, Unlock, the file list, the picker, sharing and
the fingerprint); until the app does, `docs/HANDOVER.md` §8 says where it stands.

## The page

| Capability | Windows | macOS | Linux | Android |
|---|---|---|---|---|
| Copies of your files · `/api/copies` (how available their hosts must be, where they go: one choice for the account) | ✅ | ✅ | ✅ | ✅ |
| Copies of your files: what the choice takes on other machines against what the account's machines offer and others give, how much more to offer when it is less, and how much of the account has a copy at the level chosen | ✅ | ✅ | ✅ | ✅ |
| Where my machines are · `/api/places` (the choice of this machine, the list of the account's, a position by hand, a map on a tap) | ✅ | ✅ | ✅ | ✅ |
| Who holds what · `/api/holdings` (what this machine holds for each account, other nodes promising on its disk, the machines holding this account and what they pledge) | ✅ | ✅ | ✅ | ✅ |
| Room between accounts · `/api/rooms` (room given to an account by its name, on each machine that offers space, with what is used of it here; room taken from another account, and how much more this one may keep; a price in test credits, what the month comes to on each side, and the months that ended) | ✅ | ✅ | ✅ | ✅ |
| Invite somebody · `/api/invite` (room for them, whom it is for, how many days; then a message ready to send, its link as a QR code; the list: waiting, joined as whom, ended, with a button that takes it back or ends the room; how much of what the machines offer is given already) | ✅ | ✅ | ✅ | ✅ |
| Use an invitation · `/api/invited` (in Settings for an account that exists, and "I was invited" first in setup: who invites and what they give is said, and nothing is done before a yes) | ✅ | ✅ | ✅ | ✅ |
| An invitation's link opens the app (`itsanas://join`), from a message or a QR code read by the camera | ⬜ pasted in the page | ⬜ pasted in the page | ⬜ pasted in the page | ✅ |
| Room for rent, not released · `/api/market` (hidden where no ledger is kept) | ✅ | ✅ | ✅ | ✅ |
| Copies of your files: anywhere, in one's own country or in the countries picked, never two in one country, how sure the country of a host must be, and the country this machine says it is in · `/api/copies` | ✅ | ✅ | ✅ | ✅ |
| Shared folders · `/api/shared` (a folder given to an account by its name, to edit or to read only; an offer accepted or refused; stopped by either, both keeping their files; what a share waits for, deletes that wait for a yes among it) | ✅ | ✅ | ✅ | ✅ |
| An album shared with another account, to look at or to add to, said to be shared and with whom; stopped by either, both keeping the photos (`itsanas share album`, the page, Android's album bar; the iPhone draws the page) | ✅ | ✅ | ✅ | ✅ |
| Files chosen and sent to a member of the network, as a small shared folder made for them (`itsanas share files`, the page, the bar of the files chosen on Android and on an iPhone) | ✅ | ✅ | ✅ | ✅ |
| What another account offers, heard by one machine and said on all of them, accepted or refused in one tap | ✅ | ✅ | ✅ | ✅ |
| Space used · `usage` of `/api/state` (what this machine holds for other accounts and for how many, against its pledge; what this account keeps, against what it may; two bars, read without the store; the iPhone draws the same page) | ✅ | ✅ | ✅ | ✅ |
| Duplicates · `/api/duplicates` (the account's files whose content another holds, the oldest to keep first, and the space removing the copies frees; then forwarded media, screenshots and downloads with their size; then bursts, three shots or more of one folder a second apart, the largest to keep, each with its own button; Remove puts the copies of one file, of every photo, film and recording, or everything at once, in the account's trash, or lets them go here alone on a machine that deletes for itself) | ✅ | ✅ | ✅ | ✅ |
| What takes the space · `/api/sizes` (the bytes of each folder, a level at a time, of each kind of file, and the largest files, each opened or deleted from there) | ✅ | ✅ | ✅ | ✅ |
| Always here · `/api/always` (a folder or a file kept on this machine whatever its limit, brought back when it had been freed; a long press or the folder's menu on a phone) | ✅ | ✅ | ✅ | ✅ |
| What changed · `/api/activity` (which machine added, edited, moved, trashed, restored or deleted what, a line for each folder and day, and a button to that folder as it was just before) | ✅ | ✅ | ✅ | ✅ |
| Go back to a date · `/api/rewind` (a folder or the whole account as it was: what was edited, deleted, moved and added since, by every machine or by one alone, then put back on one press, what was added left alone unless asked, folders shared with another account left alone unless named) | ✅ | ✅ | ✅ | ✅ |
| Read back from other machines · `/api/proof` (in My machines: how many files the last weekly proof fetched from the others, opened and compared, and a button to do it now) | ✅ | ✅ | ✅ | ✅ |
| Many files rewritten or gone at once in the synced folder: held, said by the icon and the page, and kept, put back as they were, or (those gone) left off this computer alone, on one answer · `/api/held` | ✅ | ✅ | ✅ | ⬜ a phone sends its folders one way: nothing of the account is written over by them |
| Many files changed on another machine: one of the account that edits or deletes many files within an hour: named by the icon and the page, a notification on the phone, and what it did undone on one answer · `/api/held` | ✅ | ✅ | ✅ | ✅ |
| My machines: change what another machine of the account offers, or pause it, from here · `/api/tend` (one that allows it, such as a NAS; done when the two meet, and what became of it said) | ✅ | ✅ | ✅ | ✅ |
| My machines: let the others change this one (the switch of this machine; `itsanas tend allow on` with no screen, and the choice of every installer) | ✅ | ✅ | ✅ | ⬜ a phone has its screen in the hand |
| Where my machines are: ask another machine where it is now · `/api/places/ask` (the button beside each machine, the ask shown pending) | ✅ | ✅ | ✅ | ✅ |
| Where my machines are: give a machine a name, the same on every machine of the account · `/api/names` | ✅ | ✅ | ✅ | ✅ |
| Where my machines are: disconnect a machine · `/api/withdraw` | ✅ | ✅ | ✅ | ✅ |
| Where my machines are: answer when another machine asks, the switch of this machine (`answer=on` on `/api/places`) | ✅ | ✅ | ✅ | ✅ |
| Where my machines are: answer an ask with a reading taken at once | ✅ | ⬜ macOS gives a position to a signed application bundle only | ⬜ no location service every Linux has | ✅ |
| Where my machines are: read from the system by itself | ✅ | ⬜ macOS gives a position to a signed application bundle only | ⬜ no location service every Linux has | ✅ |
| Copies of your files: the availability this machine declares | ✅ | ✅ | ✅ | ⬜ a phone is not always on |
| Contribute to the network · `/api/hosting` (the switch and its settings; the battery and mobile-data ones draw on a phone only) | ✅ | ✅ | ✅ | ✅ |
| How much of the account this machine keeps · `/api/keep` | ✅ | ✅ | ✅ | ✅ |
| The synced folder, and what a new version does · `/api/machine` | ✅ | ✅ | ✅ | ⬜ a phone syncs the folders its app names, and its system installs updates |
| Update (the version that is ready, one button that installs it and restarts, how far it is, why it stopped and "Try again"; in the tray's menu too, `itsanas update --brief`) | ✅ | ✅ | ✅ | ✅ |
| What is new · `/api/news` (a few lines once after an update, every version missed; again from About; on the phone a window of the app) | ✅ | ✅ | ✅ | ✅ |
| A version ready, said with the app closed: a quiet notification, once a version, asked for once a day | ✅ | ✅ | ✅ | ✅ |
| My machines · `/api/machines` (each by its name, when it was last heard from, its version and whether it waits for an update, what it gives, keeps and has free, whether it is silent or its disk nearly full, the account's sum, and whether the files are safe; `itsanas status` says the same) | ✅ | ✅ | ✅ | ✅ |
| Welcome · `/api/state` · `/api/plan` · `/api/run` · `/api/quit` | ✅ | ✅ | ✅ | ✅ |
| A promise to others broken, at the top of Settings with what to do (lower the pledge to what fits), and notified when it starts and every 12 hours (the tray icon; on a phone, a notification of its own) | ✅ | ✅ | ✅ | ✅ |
| A machine of the account unheard for over 30 hours (`SILENT_AFTER`): named in `itsanas status`, "its files since then are not backed up here", and the tray orange (`unseen`); past a week, resting: one calm line, not orange | ✅ | ✅ | ✅ | ✅ |
| The same said in one quiet notification when the silence starts, and not again for that silence (on a computer, until its icon is started again) | ✅ | ✅ | ✅ | ✅ |
| Parts of the account's history still to be read on a new machine, counted in its status | ✅ | ✅ | ✅ | ✅ |
| The tray menu says what this machine holds for others, for how many accounts, of its pledge, and what the account keeps of what it may (`itsanas space --brief`) | ✅ | ✅ | ✅ | ⬜ the phone draws no tray; its Settings page shows the same figures |
| Work with the app closed: what the system must allow, one row at a time (the battery setting "Restricted" and the standby bucket among them), and how often it ran (`upkeep` on `/api/host`) | ⬜ a computer runs its daemon | ⬜ a computer runs its daemon | ⬜ a computer runs its daemon | ✅ |
| What no other machine holds yet, in bytes, and how long sending it takes (`leftBytes`, `leftSeconds` of `status_of` on a phone; `itsanas status` and the top of Settings on a computer) | ✅ | ✅ | ✅ | ✅ |
| Your account · `/api/name` · `/api/suggest` (existing account first, a positive check before a new one) | ✅ | ✅ | ✅ | ✅ |
| The space slider in Settings · `/api/space-default` | ⬜ a computer types the space | ⬜ a computer types the space | ⬜ a computer types the space | ✅ |
| Your folder and your space · `/api/free` | ✅ | ✅ | ✅ | ⬜ a phone picks its folder in the app, under Files |
| Space you offer (one suggestion rule on every platform) | ✅ | ✅ | ✅ | ✅ |
| Files kept here | ✅ | ✅ | ✅ | ✅ |
| Ready · Final check · This page is closed | ✅ | ✅ | ✅ | ✅ |
| Settings | ✅ | ✅ | ✅ | ✅ |
| Syncing · `/api/control` (pause, sync now) | ✅ | ✅ | ✅ | ⬜ a phone syncs on the policy's schedule and has its own Sync button; pause is hidden |
| The round-pace slider in Settings · `/api/control` `interval` (auto, 1 day to 1 min; 30 s and live with application mode) | ✅ | ✅ | ✅ | ✅ |
| This machine | ✅ | ✅ | ✅ | ✅ |
| Disks · `/api/disk` | ✅ | ✅ | ✅ | ⬜ a phone has one app-private store: no vault to move, no backup drive, no portable copy |
| Copy this account to a USB key · `/api/keys` · `/api/copy-to-key` | ✅ | ✅ | ✅ | ⬜ a phone cannot write a program for another system onto a key |
| Appearance · `/api/theme` | ✅ | ✅ | ✅ | ✅ |
| Security · `/api/host` · `/api/forgot` · `/api/words` · `/api/passphrase` · `/api/recovery-copy` · `/api/recovery-copy-off` | ✅ | ✅ | ✅ | ✅ |
| Email address · `/api/email` (bound with the code mailed there, or removed, once the person proved who they are) | ✅ | ✅ | ✅ | ✅ |
| At setup, the code mailed to the account's address when it is recovered with its passphrase · `/api/recovery-code` | ✅ | ✅ | ✅ | ✅ |
| Devices of this account · `/api/devices` · `/api/withdraw` | ✅ | ✅ | ✅ | ✅ |
| Files on this machine, searched by the words of their name (accents, case and order ignored) · `/api/files` | ✅ | ✅ | ✅ | ⬜ a phone has its Files screen, drawn by the app, with the same search on Android and on an iPhone |
| Start at login · `/api/autostart` | ✅ | ✅ | ✅ | ⬜ a phone's system starts the app; it has no service to switch |
| Private folders · `/api/private` (the page `/private`: folders of the account sealed under a password of their own, shown or hidden; files put in, looked at, moved, trashed and taken out; on a phone from the Files screen's lock and the menu of what is chosen) | ✅ | ✅ | ✅ | ✅ |
| What the search is for · `/api/private/search` (Search, or Private: a hidden private folder opened by typing its password in the search of the files, with no key to press) | ✅ | ✅ | ✅ | ✅ |
| What stays readable said before a file goes into a private folder, and the old copies this machine keeps destroyed when asked | ✅ | ✅ | ✅ | ✅ |
| Trash · `/api/trash` | ✅ | ✅ | ✅ | ⬜ a phone has its trash on its Files screen, drawn by the app |
| What a delete does, per machine or for the account · `/api/deletion` | ✅ | ✅ | ✅ | ✅ |
| How long the traces of deletes are kept, for the account · `/api/traces` | ✅ | ✅ | ✅ | ✅ |
| Machines to sync with (Advanced) · `/api/peers` | ✅ | ✅ | ✅ | ⬜ a phone offers no Advanced section: it syncs with the machines the coordinator lists |
| About and legal | ✅ | ✅ | ✅ | ✅ |
| Sign out · `/api/signout` | ✅ | ✅ | ✅ | ✅ |
| Account (remove this account from this machine, delete it) · `/api/remove` · `/api/delete` | ✅ | ✅ | ✅ | ✅ |
| Language · `/api/language` | ✅ | ✅ | ✅ | ✅ |
| Open and pin the folder · `/api/open` · `/api/pin` · `/api/pick` | ✅ | ✅ | ✅ | ⬜ a phone has no folder path to open or add to a file manager |
| Another account beside this one · `/api/another` | ✅ | ✅ | ✅ | ⬜ a phone keeps one account; a second is a second install |

## What a shell has

| Capability | Windows | macOS | Linux | Android |
|---|---|---|---|---|
| `feature:folder` | ✅ | ✅ | ✅ | ⬜ a phone picks its folder in the app, under Files |
| `feature:background_choice` | ✅ | ✅ | ✅ | ⬜ the app works by itself once it is set up; there is no logon to choose at |
| `feature:advanced` | ✅ | ✅ | ✅ | ⬜ a phone is built for one network and updates through the app, not the node |
| `feature:sync_controls` | ✅ | ✅ | ✅ | ⬜ a phone syncs on the policy's schedule |
| `feature:pace` | ✅ | ✅ | ✅ | ✅ |
| `feature:disks` | ✅ | ✅ | ✅ | ⬜ a phone has one app-private store |
| `feature:usb_key` | ✅ | ✅ | ✅ | ⬜ a phone cannot write a program for another system onto a key |
| `feature:another_account` | ✅ | ✅ | ✅ | ⬜ a phone keeps one account |
| `feature:keep_question` | ⬜ a computer keeps everything until Settings says otherwise | ⬜ a computer keeps everything until Settings says otherwise | ⬜ a computer keeps everything until Settings says otherwise | ✅ |
| `feature:biometric` | ⬜ not in `Features::DESKTOP`; `Features::THIS_COMPUTER` adds Windows Hello, optional | ⬜ not in `Features::DESKTOP`; `Features::THIS_COMPUTER` adds Touch ID, optional | ⬜ no reader this program can ask | ✅ |
| Background kept while locked | ⬜ a phone setting: the app's lock is what stops its background | ⬜ a phone setting: the app's lock is what stops its background | ⬜ a phone setting: the app's lock is what stops its background | ✅ |
| `feature:forgot_in_settings` | ✅ | ✅ | ✅ | ⬜ on a phone the node is open in the app itself and holds the store: "I forgot" is on its Unlock screen, with nothing open |
| `feature:photos` | ✅ | ✅ | ✅ | ⬜ the phone app has its own gallery, drawn by Android |
| `feature:share` | ⬜ a computer copies the message, then pastes it anywhere | ⬜ a computer copies the message, then pastes it anywhere | ⬜ a computer copies the message, then pastes it anywhere | ✅ |
| Import a folder or the `.zip` files of Google Photos, dates, albums and favourites kept, a photo the account has not written twice · `/api/photos/import` | ✅ | ✅ | ✅ | ⬜ a phone sends its photos by itself |
| `feature:roll` | ⬜ a computer's photos are files of its folder | ⬜ a computer's photos are files of its folder | ⬜ a computer's photos are files of its folder | ⬜ on an iPhone alone: an Android phone's photos are in folders, sent as *Folders sent by themselves* says |
| Photos of this iPhone: its library sent to the account by itself over Wi-Fi, and what two other machines prove they hold erased from it when the person asks (an Android phone has the two rows *Free the phone*, and its folders) | ⬜ a computer's photos are files of its folder | ⬜ a computer's photos are files of its folder | ⬜ a computer's photos are files of its folder | ⬜ on an iPhone alone: an Android phone's photos are in folders, sent as *Folders sent by themselves* says |
| `feature:phone_folders` | ⬜ a computer syncs its folder both ways | ⬜ a computer syncs its folder both ways | ⬜ a computer syncs its folder both ways | ✅ |
| Folders sent by themselves | ⬜ a computer syncs its folder both ways | ⬜ a computer syncs its folder both ways | ⬜ a computer syncs its folder both ways | ✅ |
| `feature:remove_account` | ✅ | ✅ | ✅ | ✅ |
| `feature:hosting` | ✅ | ✅ | ✅ | ✅ |
| `feature:update_check` | ✅ | ✅ | ✅ | ✅ |
| `feature:metered` | ⬜ a computer has no mobile-data choice to make | ⬜ a computer has no mobile-data choice to make | ⬜ a computer has no mobile-data choice to make | ✅ |
| The files that came last, from whichever machine, with when and which one: the page's *What changed* on a computer; on a phone the clock in the search field of the Files screen | ✅ | ✅ | ✅ | ✅ |
| A folder renamed or deleted with all that is in it, and files chosen moved together into a folder: on a computer the file manager, in the synced folder; on a phone the folder's own menu and the bar of the files chosen | ✅ | ✅ | ✅ | ✅ |
| Copy files, or a folder with all that is in it, into another folder: on a computer the file manager, in the synced folder; on an Android phone the bar of the files chosen and the folder's own menu, nothing sent again (not yet on an iPhone) | ✅ | ✅ | ✅ | ✅ |
| On an Android phone, a folder saved whole to the phone or freed from it, a photo taken into the folder shown, a photo of a folder opened on the whole screen with the next one a swipe away, and the search, an addition or the photos from a long press on the application's icon | ⬜ the synced folder, the file manager and `/photos` do it | ⬜ the synced folder, the Finder and `/photos` do it | ⬜ the synced folder, the file manager and `/photos` do it | ✅ |
| An invitation's link, `itsanas://join#...`, opened by a click on the page that shows it | ✅ | ⬜ pasted in the page: the application of a Mac is a script, which takes no link | ✅ | ✅ |
| Sort a folder by name, date, size or type, and read a file's whole name, size and date: in the file manager on a computer, in the Files screen on a phone | ✅ | ✅ | ✅ | ✅ |
| Choose several files and share, free or delete them together: on a computer the file manager's own selection in the synced folder; on Android a long press in the Files screen, on an iPhone its Select button, then the bar | ✅ | ✅ | ✅ | ✅ |
| A new folder, several files added at once, all of them chosen at once: on a computer the file manager, in the synced folder; on a phone the Files screen | ✅ | ✅ | ✅ | ✅ |
| ITSaNAS in your other apps: the account in the file picker of the other applications, to open, save, rename and delete to the trash, off in one tap | ⬜ a computer has its synced folder, which every application opens | ⬜ a computer has its synced folder, which every application opens | ⬜ a computer has its synced folder, which every application opens | ⬜ on Android alone: on an iPhone the Files app needs an extension of its own, not written; *Share* and *+* do it one way at a time |
| A delete undone in one tap where it was made, a file's small picture beside its name, several files saved into a folder of the phone (on an iPhone the trash, the page `/photos` and *Share*) | ✅ | ✅ | ✅ | ✅ |
| Photos and videos of the whole account, whatever machine brought them, by month, each opened on the whole screen with the next one key or swipe away; on a computer and an iPhone the page `/photos`, a film played as it is read, a photo saved; small pictures sealed, 256 MiB at most | ✅ | ✅ | ✅ | ✅ |
| Free the phone: old photos and videos leave its own gallery once two other machines prove they hold them, small pictures kept, and one goes back where it was (an iPhone: *Photos of this iPhone*) | ⬜ a computer's folder frees its files by itself (*Free this computer*, or its virtual folder) | ⬜ as on Windows | ⬜ as on Windows | ✅ |
| Free the phone by itself, under the room the person sets, off until asked for: the oldest photos, none of the last month, proved as by hand (an iPhone frees its library only when asked: iOS wants a yes each time) | ⬜ a computer's folder frees its files by itself (*Free this computer*, or its virtual folder) | ⬜ as on Windows | ⬜ as on Windows | ✅ |
| Photos that look alike, group by group, the largest kept and the others to the trash on the person's word (exact copies and bursts: *Duplicates*, on a computer) | ✅ | ✅ | ✅ | ✅ |
| Albums and favourites, the same on every device of the account, and the photos of these days in other years; several photos chosen to add or delete together | ✅ | ✅ | ✅ | ✅ |
| At setup, a folder on another disk for other people's copies, the space offered measured on it | ✅ | ✅ | ✅ | ⬜ a phone has one app-private store |
| An application to open from the system's list of programs, which starts the tray if it is not running and opens Settings | ✅ | ✅ | ✅ | ✅ |
| Share a file out through the system's share sheet, one person or app at a time (no public link), and take in what another app shares: on a computer the synced folder, with the file manager's own Share and drop; on a phone the app's Share button and the system's share target | ✅ | ✅ | ✅ | ✅ |

## The commands

Every `itsanas` command works in a terminal on the three computers. The phone has
no terminal: what a command does for a member is a screen of the page or of the
app, or it is not done there.

| Command | Windows | macOS | Linux | Android |
|---|---|---|---|---|
| `itsanas init` | ✅ | ✅ | ✅ | ✅ |
| `itsanas login` | ✅ | ✅ | ✅ | ✅ |
| `itsanas passphrase` | ✅ | ✅ | ✅ | ✅ |
| `itsanas setup` | ✅ | ✅ | ✅ | ✅ |
| `itsanas signout` | ✅ | ✅ | ✅ | ✅ |
| `itsanas signin` | ✅ | ✅ | ✅ | ✅ |
| `itsanas settings` | ✅ | ✅ | ✅ | ✅ |
| `itsanas open-link` | ✅ | ⬜ nothing gives it a link there | ✅ | ✅ |
| `itsanas status` | ✅ | ✅ | ✅ | ✅ |
| How many of the account's files are here, and how much of its history is still to come, on a machine just set up (`status`, and the files in Settings) | ✅ | ✅ | ✅ | ⬜ the files here and not here are shown, not what is left to read |
| `itsanas pause` | ✅ | ✅ | ✅ | ⬜ a phone syncs on the policy's schedule |
| `itsanas resume` | ✅ | ✅ | ✅ | ⬜ a phone syncs on the policy's schedule |
| `itsanas sync-now` | ✅ | ✅ | ✅ | ✅ |
| `itsanas interval` | ✅ | ✅ | ✅ | ⬜ terminal only: a phone sets its pace on the Settings slider |
| `itsanas app` | ✅ | ✅ | ✅ | ⬜ a phone syncs on the policy's schedule, never every minute |
| `itsanas whoami` | ✅ | ✅ | ✅ | ⬜ terminal only: the account's name is on the screen already |
| `itsanas check-passphrase` | ✅ | ✅ | ✅ | ✅ |
| `itsanas instances` | ✅ | ✅ | ✅ | ⬜ a phone keeps one account |
| `itsanas migrate` | ✅ | ✅ | ✅ | ⬜ a phone has one app-private home |
| `itsanas ls` (`--find WORDS`: the files whose name or folders hold them all) | ✅ | ✅ | ✅ | ✅ |
| `itsanas put` | ✅ | ✅ | ✅ | ✅ |
| `itsanas get` | ✅ | ✅ | ✅ | ✅ |
| `itsanas rm` | ✅ | ✅ | ✅ | ✅ |
| `itsanas mv` | ✅ | ✅ | ✅ | ✅ |
| `itsanas versions` | ✅ | ✅ | ✅ | ✅ |
| `itsanas free` | ✅ | ✅ | ✅ | ⬜ a phone frees space with its keep limit; it has no synced folder of plain copies |
| `itsanas trash` | ✅ | ✅ | ✅ | ✅ |
| `itsanas vault` | ✅ | ✅ | ✅ | ⬜ a phone has one app-private store |
| `itsanas backup` | ✅ | ✅ | ✅ | ⬜ a phone has no drive to back up to |
| `itsanas locate` | ✅ | ✅ | ✅ | ✅ |
| `itsanas locate ask` | ✅ | ✅ | ✅ | ✅ |
| `itsanas locate answer` | ✅ | ✅ | ✅ | ✅ |
| `itsanas tend` | ✅ | ✅ | ✅ | ✅ |
| `itsanas tend allow` | ✅ | ✅ | ✅ | ✅ |
| `itsanas tend set` | ✅ | ✅ | ✅ | ✅ |
| `itsanas room` | ✅ | ✅ | ✅ | ✅ |
| `itsanas market` | ✅ | ✅ | ✅ | ✅ |
| `itsanas country` | ✅ | ✅ | ✅ | ✅ |
| `itsanas share` | ✅ | ✅ | ✅ | ✅ |
| `itsanas holdings` | ✅ | ✅ | ✅ | ✅ |
| `itsanas duplicates` | ✅ | ✅ | ✅ | ✅ |
| `itsanas sizes` | ✅ | ✅ | ✅ | ✅ |
| `itsanas rewind` | ✅ | ✅ | ✅ | ✅ |
| `itsanas activity` | ✅ | ✅ | ✅ | ✅ |
| `itsanas private` | ✅ | ✅ | ✅ | ⬜ a phone has no terminal: its Files screen opens *Private folders* |
| `itsanas photos` | ✅ | ✅ | ✅ | ⬜ the phone app has its own gallery, drawn by Android |
| `itsanas import` | ✅ | ✅ | ✅ | ⬜ a phone sends its photos by itself |
| `itsanas prove` | ✅ | ✅ | ✅ | ✅ |
| `itsanas compare` | ✅ | ✅ | ✅ | ✅ |
| The way to a machine, and one route through those of the last 24 hours (Settings) | ✅ | ✅ | ✅ | ✅ |
| What the system refuses the app, where it is needed, with a button to its settings | ⬜ Windows' own refusal is said on the page, with where to change it | ⬜ asks the system for nothing | ⬜ asks the system for nothing | ✅ |
| `itsanas email` | ✅ | ✅ | ✅ | ⬜ a phone has no terminal: its Settings page has *Email address* |
| `itsanas portable` | ✅ | ✅ | ✅ | ⬜ a phone cannot write a program for another system onto a drive |
| `itsanas copy-to-key` | ✅ | ✅ | ✅ | ⬜ a phone cannot write a program for another system onto a key |
| `itsanas folder` | ✅ | ✅ | ✅ | ⬜ a phone picks its folder in the app, under Files |
| `itsanas scan` | ✅ | ✅ | ✅ | ⬜ terminal only: the app lists the account itself |
| `itsanas keep` (`--always`, `--not-always`: what stays whatever the limit) | ✅ | ✅ | ✅ | ✅ |
| `itsanas space` | ✅ | ✅ | ✅ | ✅ |
| `itsanas pledge` | ✅ | ✅ | ✅ | ✅ |
| `itsanas device` | ✅ | ✅ | ✅ | ✅ |
| `itsanas listen` | ✅ | ✅ | ✅ | ✅ |
| `itsanas announce` | ✅ | ✅ | ✅ | ✅ |
| `itsanas leave` | ✅ | ✅ | ✅ | ✅ |
| `itsanas rejoin` | ✅ | ✅ | ✅ | ⬜ a phone that left logs in again, with a new device id |
| `itsanas delete-account` | ✅ | ✅ | ✅ | ✅ |
| `itsanas serve` | ✅ | ✅ | ✅ | ✅ |
| `itsanas daemon` | ✅ | ✅ | ✅ | ✅ |
| `itsanas sync` | ✅ | ✅ | ✅ | ✅ |
| `itsanas coordinator` | ✅ | ✅ | ✅ | ⬜ a phone is built for one network |
| `itsanas invite` | ✅ | ✅ | ✅ | ✅ |
| `itsanas register` | ✅ | ✅ | ✅ | ✅ |
| `itsanas peer` | ✅ | ✅ | ✅ | ✅ |
| `itsanas update` | ✅ | ✅ | ✅ | ✅ |
| `itsanas words` | ✅ | ✅ | ✅ | ✅ |
| `itsanas doctor` | ✅ | ✅ | ✅ | ⬜ terminal only: the final check of the page says the same in sentences |
| `itsanas bench` | ✅ | ✅ | ✅ | ⬜ terminal only: a measurement for whoever tunes a node |
| `itsanas convert-packs` | ✅ | ✅ | ✅ | ⬜ terminal only: a migration of stores made before packs |
| `itsanas gc` | ✅ | ✅ | ✅ | ⬜ terminal only: the app's rounds clear what they replace |
