# ITSaNAS on a NAS

One image, `ghcr.io/sigseggit/itsanas`, for 64-bit Intel, AMD and ARM: the NAS
becomes one more machine of your account, keeps a folder in step with the others
and offers the space you choose. Nothing is compiled on the NAS, and no terminal
is needed.

A prototype: keep another copy of anything that matters.

## Before: on a phone or a computer

1. Make your account there, if you have none ([README](../../README.md#install)).
2. **Settings**, **Account and security**, **Keep a recovery copy**. The NAS joins with your
   account's name and the passphrase you type there. Choose a long one: the copy is
   sealed under it. Once the NAS has joined, **Remove it** takes the copy back.

## On the NAS

Everywhere the same four things: a directory for the keys and what you hold for
others (`/data`, on the disk whose space you offer), the folder of your files
(`/files`), your account, and the user of the NAS the files belong to. Make the two
directories first, neither inside the other; on most NAS, make the second a shared
folder that this user can write.

[`compose.yml`](compose.yml) is the whole configuration. Change the lines marked
`<--` and paste it here:

| NAS | Where to paste it | User and group | Usual directories |
|---|---|---|---|
| **OpenMediaVault** 7 and 8 | The **compose** plugin of omv-extras: **Services**, **Compose**, **Files**, **Add**; then select it and press **Up** | `id NAME` in a terminal, or 1000 and 100 for the first user | the path of the shared folders, `/srv/dev-disk-by-uuid-.../` |
| **Synology**, DSM 7.2 and later | **Container Manager**, **Project**, **Create**, source "Create docker-compose.yml" | `id NAME` over SSH; the first user is often 1026 and 100 | `/volume1/docker/itsanas`, `/volume1/ITSaNAS` |
| **Unraid** | Put [`unraid.xml`](unraid.xml) in `/boot/config/plugins/dockerMan/templates-user/` as `my-itsanas.xml`, then **Docker**, **Add Container**, and choose it under **Template** | 99 and 100, already filled in | `/mnt/user/appdata/itsanas`, `/mnt/user/ITSaNAS` |
| **TrueNAS**, 24.10 and later | **Apps**, **Discover Apps**, the menu beside **Custom App**, **Install via YAML** | the owner of your dataset; 568 and 568 for `apps` | `/mnt/POOL/itsanas`, `/mnt/POOL/ITSaNAS` |
| **QNAP** | **Container Station** 3, **Applications**, **Create** | `id NAME` over SSH | `/share/Container/itsanas`, `/share/ITSaNAS` |
| **CasaOS**, **ZimaOS** | **+**, **Install a customized app**, **Import**, Docker Compose | 1000 and 1000 | `/DATA/AppData/itsanas`, `/DATA/ITSaNAS` |
| **Ugreen**, **Asustor**, **TerraMaster**, or Portainer on anything | the Docker or Portainer application: a new project or stack | `id NAME` over SSH | the path its file manager shows |
| A terminal | `docker compose up -d` beside the file | `id` | yours |

Where the compose form refuses `network_mode: host`, the NAS still works through the
coordinator, and your machines at home reach it the long way round.

Then open the container's log. It says `account "NAME" on this machine` and runs, or
says which setting to change. If your account has an email address, a
code is mailed: put it in `ITSANAS_EMAIL_CODE` within 15 minutes and start the
container again.

## After

- **It is healthy** in the NAS's list when it runs, reaches another machine and waits for
  nobody; otherwise the log says why.
- **From your phone or a computer**: **Settings**, **My machines**, the NAS: the space it
  offers, a pause of eight hours. Off until you choose it, with
  `ITSANAS_REMOTE_SETTINGS: "on"` in the form or `itsanas tend allow on` in the container's
  terminal. What it opens and what it cannot do:
  [docs/REMOTE-SETTINGS.md](../../docs/REMOTE-SETTINGS.md).
- **Change the offer or the user** in the same form, and start it
  again. What you changed from a phone or a computer since is left alone.
- **Update**: the log and `itsanas status` name a newer release. Pull the image and
  start the container again; the NAS calls it update, pull or rebuild. The account,
  its keys and the files stay in the two directories.
- **Commands**: in the container's terminal, `itsanas status`, `itsanas doctor`,
  `itsanas pledge 1T`.
- **Never delete `/data`** while the NAS is a machine of your account: its key is
  there. To take the NAS out, withdraw it first, on another machine: **Settings**, **Account and security**, **Devices of this account**.
- **The passphrase** is in the container's settings, which an administrator of the NAS
  reads. To keep it in a file instead, mount the file and give its path in
  `ITSANAS_PASSPHRASE_FILE`.
- **A network of your own**: `ITSANAS_COORDINATOR` and `ITSANAS_COORDINATOR_DEVICE`.

A NAS in the same house as your other machines is one copy, not one elsewhere.

## What was run where

`scripts/nas-image.sh` makes the image and lives with it, in CI on Ubuntu for every
change here, and by hand on a Raspberry Pi 4 (Debian, ARM) on 2027-01-01: it joins by
its settings alone, the files belong to the user asked for, it stops cleanly and comes
back as the same machine. The forms of the table were written from each maker's
documentation and **not yet tried on those NAS**.

## How the image is made

`.github/workflows/image.yml`, when a release is published: the release's own Linux
programs, checked against its signed manifest, in a Debian with `curl`. The signature
covers the program; the image around it is trusted through GitHub, as a first download
is ([docs/RELEASING.md](../../docs/RELEASING.md)).
