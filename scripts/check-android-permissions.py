# -*- coding: utf-8 -*-
"""The Android permissions of each build, written here one by one.

Each permission an app asks for is one more reason for Android, Play Protect or
Google Play to hold its installation back, and one more thing a person is asked
to trust. So none enters by itself, from this code or from a library: a change
to the lists below is a decision, read in a diff.

    python scripts/check-android-permissions.py            # the manifests as written
    python scripts/check-android-permissions.py --merged   # what Gradle packages

`--merged` reads what `:app:processReleaseMainManifest` and
`:app:processPlayMainManifest` wrote: the libraries' permissions are in it.
"""

import io
import sys
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ANDROID = '{http://schemas.android.com/apk/res/android}'
TOOLS = '{http://schemas.android.com/tools}'
APP = Path(__file__).resolve().parent.parent / 'android' / 'app'

# Ours, in both builds.
EVERYWHERE = {
    'INTERNET',
    'ACCESS_NETWORK_STATE',
    'ACCESS_WIFI_STATE',
    'RECEIVE_BOOT_COMPLETED',
    'POST_NOTIFICATIONS',
    'ACCESS_COARSE_LOCATION',
    'ACCESS_FINE_LOCATION',
    'RUN_USER_INITIATED_JOBS',
}
# In the build a person downloads from the releases, and never in Play's:
# Google Play restricts each of them.
RELEASE_ONLY = {
    'REQUEST_INSTALL_PACKAGES',
    'ACCESS_BACKGROUND_LOCATION',
    'REQUEST_IGNORE_BATTERY_OPTIMIZATIONS',
    'READ_MEDIA_IMAGES',
    'READ_MEDIA_VIDEO',
    'READ_MEDIA_VISUAL_USER_SELECTED',
    'READ_EXTERNAL_STORAGE',
}
# From the libraries: WorkManager, the fingerprint, and androidx.core's own.
LIBRARIES = {
    'WAKE_LOCK',
    'FOREGROUND_SERVICE',
    'USE_BIOMETRIC',
    'USE_FINGERPRINT',
    'DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION',
}


def asked(path, node=None):
    """The permissions `path` asks for; with `node`, those it marks that way."""
    root = ElementTree.parse(io.open(path, encoding='utf-8')).getroot()
    found = set()
    for element in root:
        if not element.tag.startswith('uses-permission'):
            continue
        if element.get(TOOLS + 'node') == node:
            found.add(element.get(ANDROID + 'name').rsplit('.', 1)[-1])
    return found


def merged(variant):
    found = list((APP / 'build/intermediates').glob('merged_manifest*/%s/**/AndroidManifest.xml' % variant))
    if not found:
        sys.exit('no merged manifest of %s: run :app:process%sMainManifest first' % (variant, variant.title()))
    return asked(max(found, key=lambda path: path.stat().st_mtime))


def main():
    if '--merged' in sys.argv:
        builds = {
            'release': (merged('release'), EVERYWHERE | RELEASE_ONLY | LIBRARIES),
            'play': (merged('play'), EVERYWHERE | LIBRARIES),
        }
    else:
        main_manifest = asked(APP / 'src/main/AndroidManifest.xml')
        play = APP / 'src/play/AndroidManifest.xml'
        builds = {
            'release': (main_manifest, EVERYWHERE | RELEASE_ONLY),
            'play': ((main_manifest | asked(play)) - asked(play, 'remove'), EVERYWHERE),
        }
    wrong = False
    for build, (has, wants) in builds.items():
        for name in sorted(has - wants):
            wrong = True
            print('%s asks for %s, which is not in the list of scripts/check-android-permissions.py' % (build, name))
        for name in sorted(wants - has):
            wrong = True
            print('%s no longer asks for %s: take it out of scripts/check-android-permissions.py' % (build, name))
    if wrong:
        return 1
    print('check-android-permissions: %s' % ', '.join(
        '%s asks for %d' % (build, len(has)) for build, (has, _) in builds.items()))
    return 0


if __name__ == '__main__':
    sys.exit(main())
