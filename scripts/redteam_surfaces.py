# -*- coding: utf-8 -*-
"""Red-team tests by attack surface (HANDOVER §8 6b).

Every `red_team_*` test belongs to exactly one surface, by the file it lives
in. `check-counts.py` imports this and fails when a file with red-team tests
maps to no surface, or when the per-surface counts in `docs/TESTING.md`
disagree with the source.

Run one surface's red-team tests:

    python3 scripts/redteam_surfaces.py run identity

or print the nextest filter only (`filter identity`), or the table (`table`).

Why files and not a move into `tests/redteam_<surface>.rs`, which is what 6b
first asked for: most red-team tests reach private items of the module they
test, so moving them means widening APIs for tests, and CI is already
selective by crate. A map costs one file and no API; a mixed file goes to the
surface most of its tests attack, and the table says so.
"""

import os
import re
import subprocess
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')

# Order is the order of the table in docs/TESTING.md. A path ending in "/"
# covers every file under it.
SURFACES = [
    ('wire', 'peer and coordinator framing, versions, verb numbering', [
        'itsanas-net/src/protocol.rs',
        'itsanas-net/src/protocol/',
        'itsanas-coord/src/protocol.rs',
        'itsanas-coord/src/protocol/',
        'itsanas-wire/src/stream.rs',
    ]),
    ('tls', 'handshakes, session limits', [
        'itsanas-tls/src/limits.rs',
        'itsanas-tls/src/session.rs',
    ]),
    ('identity', 'keys, accounts, devices, claims, invitations', [
        'itsanas-crypto/src/identity.rs',
        'itsanas-crypto/src/keystore.rs',
        'itsanas-crypto/src/folder.rs',
        'itsanas-crypto/src/log_end.rs',
        'itsanas-crypto/src/seal.rs',
        'itsanas-coord/src/claim.rs',
        'itsanas-coord/src/invitation.rs',
        'itsanas-node/src/contact.rs',
        'itsanas-node/src/contact/',
        'itsanas-node/src/places/',
        'itsanas-cli/src/locating/ask.rs',
        'itsanas-cli/src/tending/tests.rs',
        'itsanas-cli/src/copy_to_key/',
        'itsanas-cli/src/drives.rs',
        'itsanas-cli/src/devices.rs',
        'itsanas-cli/src/account.rs',
        'itsanas-cli/src/failure.rs',
        'itsanas-node/tests/five_devices.rs',
        'itsanas-node/tests/withdrawals.rs',
        'itsanas-node/tests/suspension.rs',
    ]),
    ('coordinator', 'directory, presences, accounting, the coordinator as an adversary', [
        'itsanas-coord/src/directory.rs',
        'itsanas-coord/src/directory/',
        'itsanas-coord/src/service.rs',
        'itsanas-coord/src/service/',
        'itsanas-coord/src/server.rs',
        'itsanas-coord/src/server/',
        'itsanas-coord/src/accounting.rs',
        'itsanas-coord/src/mail.rs',
        'itsanas-coord/src/lands.rs',
        'itsanas-coord/tests/coordinator/',
        'itsanas-coordinator/tests/crash.rs',
        'itsanas-coordinator/src/mailjet.rs',
        'itsanas-coordinator/src/chain.rs',
        'itsanas-coordinator/src/till.rs',
        'itsanas-node/src/coordinator.rs',
        'itsanas-node/src/coordinator/',
        'itsanas-node/tests/away_from_home.rs',
        'itsanas-node/tests/recovery_by_name.rs',
        'itsanas-node/tests/email_recovery.rs',
        'itsanas-node/tests/many_coordinators.rs',
    ]),
    ('ledger', 'what several coordinators agree on', [
        'itsanas-ledger/src/',
        'itsanas-ledger/tests/',
        'itsanas-coord/src/many/',
        'itsanas-coord/src/choosing.rs',
        'itsanas-node/src/market.rs',
        'itsanas-cli/src/market.rs',
        'itsanas-cli/src/market/',
    ]),
    ('host-storage', 'what a host stores for whom: pledges, owner caps, eviction', [
        'itsanas-node/src/owners.rs',
        'itsanas-node/src/owners/',
        'itsanas-node/src/pledges.rs',
        'itsanas-store/src/spares.rs',
        'itsanas-node/src/rooms.rs',
        'itsanas-node/src/filling/',
        'itsanas-node/src/meeting.rs',
        'itsanas-crypto/src/filler.rs',
        'itsanas-crypto/src/held.rs',
        'itsanas-node/src/rooms/',
        'itsanas-store/src/rooms.rs',
        'itsanas-store/src/promises.rs',
        'itsanas-node/src/invited/',
        'itsanas-cli/src/inviting/',
        'itsanas-cli/src/rooms.rs',
        'itsanas-node/src/pledges/pledge_tests.rs',
        'itsanas-net/src/service.rs',
        'itsanas-net/src/service/',
        'itsanas-store/src/vault.rs',
        'itsanas-store/src/vault/',
        'itsanas-net/tests/eviction.rs',
        'itsanas-net/src/transport.rs',
        'itsanas-net/src/transport/',
        'itsanas-cli/tests/route.rs',
    ]),
    ('placement-audit', 'where copies go, audits, reliability, release', [
        'itsanas-store/src/countries.rs',
        'itsanas-placement/src/',
        'itsanas-net/src/placed.rs',
        'itsanas-net/src/session.rs',
        'itsanas-net/src/session/',
        'itsanas-net/tests/placement/',
        'itsanas-store/src/index/placement.rs',
        'itsanas-store/src/index/placement/',
        'itsanas-store/src/reliability.rs',
        'itsanas-cli/src/placing.rs',
        'itsanas-cli/src/host_run.rs',
        'itsanas-policy/src/lib.rs',
        'itsanas-policy/src/tests.rs',
    ]),
    ('reach', 'LAN discovery, UPnP and NAT-PMP, relays, address classes', [
        'itsanas-discover/src/',
        'itsanas-cli/src/discovery.rs',
        'itsanas-cli/src/natpmp.rs',
        'itsanas-cli/src/upnp.rs',
        'itsanas-tls/src/reach.rs',
        'itsanas-net/src/relay.rs',
        'itsanas-net/tests/relay.rs',
    ]),
    ('peers-sync', 'two nodes over sockets, logs and convergence', [
        'itsanas-net/tests/two_nodes/',
        'itsanas-node/src/keeping/tests.rs',
        'itsanas-node/src/keeping/tests/held.rs',
        'itsanas-node/src/keeping/tests/private.rs',
        'itsanas-sync/tests/convergence/',
        'itsanas-sync/tests/deletion.rs',
        'itsanas-sync/tests/replay.rs',
        'itsanas-store/src/store/own_log.rs',
        'itsanas-store/src/store/peers.rs',
        'itsanas-store/src/store/set_aside.rs',
        'itsanas-store/src/store/reading.rs',
        'itsanas-store/src/conflict.rs',
        'itsanas-store/src/store/write.rs',
        'itsanas-store/src/catalogue/past/tests.rs',
        'itsanas-store/src/catalogue/rewind.rs',
        'itsanas-store/src/catalogue/private/',
        'itsanas-store/src/catalogue/apart/tests.rs',
        'itsanas-store/src/catalogue/taking_over.rs',
        'itsanas-store/src/catalogue/dating.rs',
        'itsanas-store/src/database.rs',
        'itsanas-store/src/store/damaged.rs',
        'itsanas-store/src/catalogue/compared/',
        'itsanas-store/src/catalogue/leftovers/',
        'itsanas-cli/src/agreement/',
        'itsanas-store/src/sharing/',
        'itsanas-node/src/sharing/',
        'itsanas-cli/src/sharing/',
        'itsanas-store/src/catalogue/walk.rs',
        'itsanas-store/src/oplog.rs',
    ]),
    ('local-store', 'the index, packs, folders, the virtual drive, crash', [
        'itsanas-store/src/chunker.rs',
        'itsanas-folder/src/disk.rs',
        'itsanas-store/src/index.rs',
        'itsanas-store/src/index/audits.rs',
        'itsanas-store/src/index/chain.rs',
        'itsanas-store/src/index/chunks.rs',
        'itsanas-store/src/index/kept.rs',
        'itsanas-store/src/index/coverage.rs',
        'itsanas-store/src/index/files.rs',
        'itsanas-store/src/index/ledger.rs',
        'itsanas-store/src/index/losses.rs',
        'itsanas-store/src/index/peer_notes.rs',
        'itsanas-store/src/index/roster.rs',
        'itsanas-store/src/index/upgrade.rs',
        'itsanas-store/src/traces.rs',
        'itsanas-store/src/trash.rs',
        'itsanas-store/src/freed.rs',
        'itsanas-folder/src/steady.rs',
        'itsanas-folder/src/taken_back.rs',
        'itsanas-store/src/disk_bytes.rs',
        'itsanas-store/src/pack.rs',
        'itsanas-store/src/store/arriving.rs',
        'itsanas-store/src/path.rs',
        'itsanas-store/src/pack/',
        'itsanas-store/tests/store/',
        'itsanas-store/tests/packs.rs',
        'itsanas-store/tests/keyed_chunking.rs',
        'itsanas-folder/tests/',
        'itsanas-folder/src/scan.rs',
        'itsanas-folder/src/spelling.rs',
        'itsanas-folder/src/report.rs',
        'itsanas-drive/src/projfs.rs',
        'itsanas-node/src/node.rs',
        'itsanas-node/src/node/',
        'itsanas-node/src/config.rs',
        'itsanas-node/src/config/',
        'itsanas-node/tests/says_what_is_wrong.rs',
    ]),
    ('local-control', 'setup, secrets, the control socket, the daemon, updates', [
        'itsanas-cli/src/lib.rs',
        'itsanas-cli/src/cli.rs',
        'itsanas-cli/src/coverage.rs',
        'itsanas-cli/src/holdings.rs',
        'itsanas-cli/src/private/',
        'itsanas-cli/src/holdings/',
        'itsanas-cli/src/device_command.rs',
        'itsanas-cli/src/doctor.rs',
        'itsanas-cli/src/backup.rs',
        'itsanas-cli/src/backup/',
        'itsanas-cli/src/drive_commands.rs',
        'itsanas-cli/src/fetching.rs',
        'itsanas-cli/src/files.rs',
        'itsanas-cli/src/instances.rs',
        'itsanas-cli/src/joining.rs',
        'itsanas-cli/src/leaving.rs',
        'itsanas-cli/src/opening.rs',
        'itsanas-cli/src/ports.rs',
        'itsanas-cli/src/refusals.rs',
        'itsanas-cli/src/registration.rs',
        'itsanas-cli/src/space.rs',
        'itsanas-cli/src/status.rs',
        'itsanas-cli/src/unseen.rs',
        'itsanas-cli/src/machines.rs',
        'itsanas-cli/src/news.rs',
        'itsanas-cli/src/usage.rs',
        'itsanas-cli/src/steering.rs',
        'itsanas-cli/src/syncing.rs',
        'itsanas-cli/src/control.rs',
        'itsanas-cli/src/desk.rs',
        'itsanas-cli/src/desk/',
        'itsanas-cli/src/terminal/',
        'itsanas-cli/src/control/',
        'itsanas-cli/src/app_mode.rs',
        'itsanas-cli/src/jobs.rs',
        'itsanas-cli/src/daemon.rs',
        'itsanas-cli/src/daemon/',
        'itsanas-cli/src/left_to_send.rs',
        'itsanas-cli/src/phone_folder.rs',
        'itsanas-cli/src/trash.rs',
        'itsanas-cli/src/freeing.rs',
        'itsanas-cli/src/deleting.rs',
        'itsanas-cli/src/duplicates.rs',
        'itsanas-cli/src/rewind.rs',
        'itsanas-cli/src/elsewhere.rs',
        'itsanas-cli/src/importing/tests.rs',
        'itsanas-cli/src/proof/',
        'itsanas-store/src/bursts.rs',
        'itsanas-store/src/gallery.rs',
        'itsanas-cli/src/phone.rs',
        'itsanas-cli/src/phone/',
        'itsanas-cli/src/rounds.rs',
        'itsanas-cli/src/file_tree.rs',
        'itsanas-cli/src/safety.rs',
        'itsanas-drive/src/writes.rs',
        'itsanas-drive/src/keeper.rs',
        'itsanas-drive/src/lib.rs',
        'itsanas-drive/src/names.rs',
        'itsanas-drive/src/folder.rs',
        'itsanas-drive/src/served.rs',
        'itsanas-cli/src/lifecycle.rs',
        'itsanas-cli/src/portable.rs',
        'itsanas-cli/src/portable/refresh/tests.rs',
        'itsanas-cli/src/carried.rs',
        'itsanas-cli/src/setup/',
        'itsanas-cli/src/update/',
        'itsanas-cli/tests/steering/',
        'itsanas-release/tests/release.rs',
        'itsanas-android/src/',
        'itsanas-ios/src/host.rs',
        'itsanas-ios/src/tests.rs',
    ]),
]

RED_TEAM = re.compile(r'#\[(?:tokio::)?test\][^\n]*\n(?:\s*#\[[^\]]*\][^\n]*\n)*\s*(?:async\s+)?fn\s+(red_team_[a-z_0-9]+)')


def red_team_by_file():
    """{path under crates/: [test names]} for every file with red-team tests."""
    found = {}
    crates = os.path.join(ROOT, 'crates')
    for directory, _, files in os.walk(crates):
        for name in files:
            if not name.endswith('.rs'):
                continue
            path = os.path.join(directory, name)
            with open(path, encoding='utf-8') as source:
                names = RED_TEAM.findall(source.read())
            if names:
                found[os.path.relpath(path, crates).replace(os.sep, '/')] = names
    return found


def surface_of(path):
    """The surface a file belongs to, or None. Exactly one matches, or the
    table is ambiguous and `problems` says so."""
    matches = [key for key, _, paths in SURFACES
               if any(path == p or (p.endswith('/') and path.startswith(p)) for p in paths)]
    return matches[0] if len(matches) == 1 else None


def problems():
    """What is wrong with the map, as sentences; empty when it is right."""
    out = []
    for path in sorted(red_team_by_file()):
        matches = [key for key, _, paths in SURFACES
                   if any(path == p or (p.endswith('/') and path.startswith(p)) for p in paths)]
        if not matches:
            out.append(f'{path} has red-team tests and no attack surface in '
                       f'scripts/redteam_surfaces.py: add it to one')
        elif len(matches) > 1:
            out.append(f'{path} maps to {len(matches)} surfaces ({", ".join(matches)}): one only')
    return out


def counts():
    """{surface: number of red-team tests}."""
    totals = {key: 0 for key, _, _ in SURFACES}
    for path, names in red_team_by_file().items():
        key = surface_of(path)
        if key:
            totals[key] += len(names)
    return totals


def filter_for(key):
    """A nextest filterset for one surface's red-team tests."""
    parts = []
    for path, _ in sorted(red_team_by_file().items()):
        if surface_of(path) != key:
            continue
        crate, rest = path.split('/', 1)
        if rest.startswith('tests/'):
            # tests/x.rs, or tests/x/main.rs and its modules: binary x.
            parts.append(f'binary_id({crate}::{rest[6:-3].split("/")[0]})')
            continue
        module = rest[4:-3]
        if module.endswith('/mod'):
            module = module[:-4]
        if module in ('lib', 'main'):
            prefix = 'tests::'
        else:
            prefix = module.replace('/', '::') + '::'
        parts.append(f'(package({crate}) & test(/^{re.escape(prefix)}/))')
    if not parts:
        raise SystemExit(f'no red-team tests on surface {key!r}')
    return '(' + ' | '.join(parts) + ') & test(/red_team_/)'


def main(argv):
    keys = [key for key, _, _ in SURFACES]
    if len(argv) >= 2 and argv[0] in ('run', 'filter') and argv[1] in keys:
        expression = filter_for(argv[1])
        if argv[0] == 'filter':
            print(expression)
            return 0
        return subprocess.call(['cargo', 'nextest', 'run', '--profile', 'ci',
                                '--workspace', '--all-features', '--run-ignored', 'all', '-E', expression], cwd=ROOT)
    if argv[:1] == ['table']:
        for key, what, _ in SURFACES:
            print(f'| `{key}` | {what} | {counts()[key]} |')
        return 0
    print('usage: redteam_surfaces.py run|filter <surface> | table\nsurfaces: ' + ', '.join(keys))
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
