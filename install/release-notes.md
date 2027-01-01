**Install: pick your device.**

- **Android phone**: [ITSaNAS-{version}-Android.apk](https://github.com/SigSegGit/itsanas/releases/download/{tag}/ITSaNAS-{version}-Android.apk). Open it from the download notification or from the Files app, Downloads (choose "Package installer" if the phone asks which app should open it).
- **Windows PC**: [ITSaNAS-{version}-Windows-Setup.exe](https://github.com/SigSegGit/itsanas/releases/download/{tag}/ITSaNAS-{version}-Windows-Setup.exe), then open it.
- **Mac** and **Linux**: no file to download; open Terminal and paste
  `curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh`
- **NAS** (OpenMediaVault, Synology, Unraid, TrueNAS, QNAP, CasaOS…): the image `ghcr.io/sigseggit/itsanas:{version}`; [what to fill in](https://github.com/SigSegGit/itsanas/blob/main/install/nas/README.md).
- **iPhone**: not offered here; see [docs/IOS.md](https://github.com/SigSegGit/itsanas/blob/main/docs/IOS.md).

Every file is named `ITSaNAS-<version>-<platform>`. The others below (`-Windows-x64.exe`, `-macOS-…`, `-Linux-…`) are the bare programs the installers and the automatic updates fetch: leave them.

Machines on 0.1.26 or older do not see this update: install it on them once more as above, over the old version (no need to uninstall).

The programs and the Android application are signed with the ITSaNAS release key (`manifest.txt.sig`), which every update checks; the Windows installer is not covered by that signature. How: [docs/RELEASING.md](https://github.com/SigSegGit/itsanas/blob/main/docs/RELEASING.md).
