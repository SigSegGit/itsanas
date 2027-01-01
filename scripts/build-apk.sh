#!/usr/bin/env bash
# Build the Android application, native library first.
#
# Two steps in one place, because doing them in the wrong order produces an APK
# with a stale `.so` inside it and no error anywhere: Gradle packages whatever
# is in `jniLibs`, and has no idea the Rust changed.
#
# Needs a JDK, the Android SDK, an NDK and `cargo-ndk`. Point ANDROID_HOME and
# ANDROID_NDK_HOME at them, or accept the defaults this project was set up with.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
export ANDROID_HOME="${ANDROID_HOME:-D:/Android/Sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/27.3.13750724}"
export JAVA_HOME="${JAVA_HOME:-D:/Android/jdk}"
gradle="${GRADLE:-D:/Android/gradle-8.10.2/bin/gradle}"

# `release` and `debug` build an APK, which is what a phone installs directly.
# `bundle` builds an Android App Bundle, which is the only thing Google Play
# accepts for a new application and which a phone cannot install at all. It is
# the `play` build: the release without the permissions Play restricts.
# `unsigned` is the release with no signature, which the release workflow builds;
# `sign IN OUT` signs one here, where the key is, and builds nothing.
variant="${1:-release}"

# The certificate of the key every published APK is signed with (public: it is
# in each of them).
published_key=a2682ffbe8914ec0698f1c644afa7a70bd9d4715bcb27c71febf267d091d0bee

tool() { ls -d "$ANDROID_HOME"/build-tools/*/"$1" | sort -V | tail -1; }

# One key for every APK anybody installs: Android takes no update signed with
# another, and 0.1.27 went out with one. Its owner had to uninstall, which
# takes the device's own keys with it.
check_key() {
    local printed
    printed="$("$JAVA_HOME/bin/java" -jar "$(tool lib/apksigner.jar)" verify --print-certs "$1")"
    if ! printf '%s' "$printed" | grep -q "certificate SHA-256 digest: $published_key"; then
        echo "this APK is not signed with the key of the published ones: phones would refuse it" >&2
        printf '%s\n' "$printed" >&2
        exit 1
    fi
}

# What android/keystore.properties says, the backslashes of its format undone.
key_property() { sed -n "s/^$1=//p" "$here/android/keystore.properties" | tr -d '\r' | sed 's/\\\(.\)/\1/g'; }

if [ "$variant" = sign ]; then
    unsigned="${2:?the APK to sign}" signed="${3:?where the signed one goes}"
    [ -f "$here/android/keystore.properties" ] || {
        echo "android/keystore.properties is absent here: sign from the checkout that holds it" >&2
        exit 1
    }
    # The application and the version of this checkout, or it is not the one.
    aapt="$(ls -d "$ANDROID_HOME"/build-tools/*/aapt2* | sort -V | tail -1)"
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)"
    badge="$("$aapt" dump badging "$unsigned" | sed -n 1p)"
    case "$badge" in
        "package: name='fr.ngas.itsanas' "*" versionName='$version' "*) ;;
        *) echo "this APK is not ITSaNAS $version: $badge" >&2; exit 1 ;;
    esac
    # Through the environment of this one command, never its arguments, which
    # every program of the machine can read.
    ITSANAS_STORE_PASS="$(key_property storePassword)" ITSANAS_KEY_PASS="$(key_property keyPassword)" \
        "$JAVA_HOME/bin/java" -jar "$(tool lib/apksigner.jar)" sign \
        --ks "$(key_property storeFile)" --ks-key-alias "$(key_property keyAlias)" \
        --ks-pass env:ITSANAS_STORE_PASS --key-pass env:ITSANAS_KEY_PASS \
        --v4-signing-enabled false --out "$signed" "$unsigned"
    check_key "$signed"
    exit 0
fi

if ! command -v cargo-ndk >/dev/null 2>&1; then
    echo "cargo-ndk is not installed: cargo install cargo-ndk" >&2
    exit 1
fi

echo "== the core, for three ABIs"
cd "$here"
# What is published is built from the dependencies checked on main.
locked=
if [ "$variant" = unsigned ] || [ -n "${ITSANAS_PUBLISH:-}" ]; then locked=--locked; fi
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 \
    -o android/app/src/main/jniLibs \
    build --release $locked -p itsanas-android

# cargo-ndk copies every shared object it finds beside the one that matters.
# The application links none of them -- checked with `llvm-readelf -d`, which
# lists only libdl and libc -- so they are weight in the APK and nothing else.
find android/app/src/main/jniLibs -name 'lib*-*.so' -delete

# Which key signed it, said before the build rather than discovered when Play
# rejects the upload. `release` means two different things depending on whether
# this machine holds the release key, and silence about that is how somebody
# ships a debug-signed build believing otherwise.
if [ "$variant" = unsigned ]; then
    echo "== unsigned: the PC that holds the key signs it"
elif [ ! -f "$here/android/keystore.properties" ] && [ -n "${ITSANAS_PUBLISH:-}" ]; then
    echo "android/keystore.properties is absent here, so this APK would be signed with a key no phone has: publish from the checkout that holds it" >&2
    exit 1
elif [ -f "$here/android/keystore.properties" ]; then
    echo "== signing with the release key named in android/keystore.properties"
else
    echo "== NO release key on this machine: android/keystore.properties is absent."
    echo "   The result will be DEBUG-SIGNED -- fine for sideloading onto a phone,"
    echo "   rejected by Google Play. See docs/ANDROID-RELEASE.md to make one."
fi

echo "== the application"
cd "$here/android"
if [ "$variant" = unsigned ]; then
    "$gradle" --no-daemon -Punsigned ":app:assembleRelease"
    ls -l "$here/android/app/build/outputs/apk/release/app-release-unsigned.apk"
elif [ "$variant" = bundle ]; then
    "$gradle" --no-daemon ":app:bundlePlay"
    echo
    find "$here/android/app/build/outputs/bundle" -name '*.aab' -newermt '-10 minutes' -print
else
    "$gradle" --no-daemon ":app:assemble${variant^}"
    if [ "$variant" = release ] && [ -f "$here/android/keystore.properties" ]; then
        check_key "$here/android/app/build/outputs/apk/release/app-release.apk"
    fi
    echo
    find "$here/android/app/build/outputs/apk" -name '*.apk' -newermt '-10 minutes' -print
fi
