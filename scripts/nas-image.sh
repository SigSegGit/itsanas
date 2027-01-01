#!/usr/bin/env bash
# Build the NAS image around the binaries given and live with it for a minute,
# as the owner of a NAS does: the container joins an account made on another
# machine, a file of that machine arrives in the NAS's folder as the NAS's
# user, and the container made again keeps its keys.
#
#   bash scripts/nas-image.sh [itsanas-binary] [coordinator-binary]
#
# Linux with Docker. The account, its coordinator and both directories are
# made for this run and removed after it.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN=$(realpath "${1:-target/debug/itsanas}")
COORD=$(realpath "${2:-target/debug/itsanas-coordinator}")
WORK=$(mktemp -d)
NAME="itsanas-nas-test-$$"
IMAGE="$NAME:test"
CPORT=$((20000 + RANDOM % 5000))
PASS=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')
# Two accounts of the machine, neither of them the one that runs this.
OWNER=4321
GROUP=1234
pids=()

cleanup() {
    docker rm -f "$NAME" >/dev/null 2>&1
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null; done
    # Files of the container's user: only a container may remove them.
    docker run --rm -v "$WORK:/work" --entrypoint sh "$IMAGE" -c 'rm -rf /work/nas /work/share' >/dev/null 2>&1
    docker image rm "$IMAGE" >/dev/null 2>&1
    rm -rf "$WORK"
}
trap cleanup EXIT
fail() {
    echo "FAILED: $*"
    docker logs --tail 40 "$NAME" 2>&1 | sed 's/^/    container: /'
    exit 1
}
ok() { printf '  ok    %s\n' "$*"; }
within() {
    local limit=$1
    shift
    for _ in $(seq "$limit"); do "$@" >/dev/null 2>&1 && return 0; sleep 1; done
    return 1
}
here() { ITSANAS_HOME="$WORK/laptop" ITSANAS_PASSPHRASE="$PASS" ITSANAS_UPDATES=off "$BIN" "$@" </dev/null; }

case "$(uname -m)" in aarch64) arch=arm64 ;; *) arch=amd64 ;; esac
mkdir -p "$WORK/context/bin/$arch" "$WORK/folder"
cp install/nas/Dockerfile install/nas/itsanas.sh "$WORK/context/"
cp "$BIN" "$WORK/context/bin/$arch/itsanas"
docker build -q --build-arg "TARGETARCH=$arch" -t "$IMAGE" "$WORK/context" >/dev/null || fail "the image does not build"
docker run --rm "$IMAGE" --version || fail "the program does not start in the image"
ok "the image builds and its program starts"

"$COORD" --state "$WORK/coord" --listen "127.0.0.1:$CPORT" >"$WORK/coord.log" 2>&1 &
pids+=($!)
within 30 grep -qE '[0-9a-f]{64}' "$WORK/coord.log" || fail "no coordinator: $(cat "$WORK/coord.log")"
DEVICE=$(grep -oE '[0-9a-f]{64}' "$WORK/coord.log" | head -1)

{
    here init --username camille &&
        here folder "$WORK/folder" &&
        here coordinator "127.0.0.1:$CPORT" --device "$DEVICE" &&
        here register --recovery
} >"$WORK/laptop.log" 2>&1 || fail "the first machine: $(tail -5 "$WORK/laptop.log")"
echo "made on the laptop" >"$WORK/folder/hello.txt"
here daemon >"$WORK/daemon.log" 2>&1 &
pids+=($!)

# What install/nas/compose.yml asks Docker for.
start_it() {
    docker run -d --name "$NAME" --network host --cap-drop ALL \
        --cap-add CHOWN --cap-add DAC_OVERRIDE --cap-add FOWNER \
        --cap-add SETGID --cap-add SETUID --cap-add SETPCAP \
        --security-opt no-new-privileges:true --stop-timeout 60 \
        -e ITSANAS_USERNAME=camille -e ITSANAS_PASSPHRASE="$PASS" -e ITSANAS_OFFER=100M \
        -e ITSANAS_COORDINATOR="127.0.0.1:$CPORT" -e ITSANAS_COORDINATOR_DEVICE="$DEVICE" \
        -e PUID=$OWNER -e PGID=$GROUP \
        -v "$WORK/nas:/data" -v "$WORK/share:/files" "$IMAGE" >/dev/null || fail "the container does not start"
}
start_it
within 180 test -f "$WORK/share/hello.txt" || fail "the laptop's file never reached the NAS"
ok "the NAS joined the account by its settings alone, and has the laptop's file"
[ "$(stat -c %u:%g "$WORK/share/hello.txt")" = "$OWNER:$GROUP" ] ||
    fail "the file belongs to $(stat -c %u:%g "$WORK/share/hello.txt"), not to the NAS's user"
ok "the file belongs to the NAS's user"
within 60 docker exec "$NAME" itsanas healthy || fail "the health check is not green"
docker exec "$NAME" itsanas whoami >"$WORK/who" || fail "a command typed in the container's terminal"
[ -z "$(docker exec "$NAME" find /data/home ! -user $OWNER)" ] || fail "a command left files the service cannot read"
ok "healthy, and a command in its terminal leaves nothing of root's"

docker stop "$NAME" >/dev/null
[ "$(docker inspect -f '{{.State.ExitCode}}' "$NAME")" = 0 ] || fail "it was killed rather than stopped"
docker rm "$NAME" >/dev/null
start_it
within 60 docker exec "$NAME" itsanas healthy || fail "made again, it does not come back"
docker exec "$NAME" itsanas whoami >"$WORK/who2"
cmp -s "$WORK/who" "$WORK/who2" || fail "the container made again is another machine"
ok "stopped cleanly; made again, it is the same machine"
