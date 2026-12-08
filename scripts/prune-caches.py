#!/usr/bin/env python3
"""Delete the Actions caches of `main` that a newer cache has superseded.

GitHub keeps 10 GB of caches per repository and evicts the least recently used
beyond it. Every Cargo.lock change on `main` saves a new set of Rust caches,
about 4.4 GB, while the set it replaces stays until eviction; on 2026-12-08 the
eviction took the fleet runner's home with it, and the runner lost its identity.

A cache family is its key without the trailing hashes (lock file, toolchain,
commit). Only the newest cache of each Rust family and of each Gradle home on
`main` is kept. Gradle's extracted entries (dependencies, transforms) may still
be named by the newest home, and every other key, the fleet's home among them,
is never touched.

    python scripts/prune-caches.py             # delete (needs GH_TOKEN, actions: write)
    python scripts/prune-caches.py --dry-run   # print what would go
    python scripts/prune-caches.py --self-test
"""
import json
import re
import subprocess
import sys

MAIN = "refs/heads/main"
PRUNED = ("v0-rust-", "gradle-home-")
TRAILING_HASHES = re.compile(r"(-[0-9a-f]{8,})+$")


def family(key: str) -> str:
    return TRAILING_HASHES.sub("", key)


def stale(caches: list) -> list:
    """Ids of the `main` caches that a newer cache of the same family replaces."""
    newest = {}
    doomed = []
    for cache in sorted(caches, key=lambda c: c["createdAt"], reverse=True):
        if cache["ref"] != MAIN or not cache["key"].startswith(PRUNED):
            continue
        name = family(cache["key"])
        if name in newest:
            doomed.append(cache["id"])
        else:
            newest[name] = cache["id"]
    return sorted(doomed)


def self_test() -> int:
    def c(ident, key, when, ref=MAIN):
        return {"id": ident, "key": key, "createdAt": when, "ref": ref}

    caches = [
        c(1, "v0-rust-test-Linux-x64-0c0b627b-75c3c160", "2026-12-08T12:44"),
        c(2, "v0-rust-test-Linux-x64-0c0b627b-b73faddd", "2026-12-01T10:00"),
        c(3, "v0-rust-test-Darwin-arm64-5711143c-b73faddd", "2026-12-01T10:00"),
        c(4, "v0-rust-test-Linux-x64-1111aaaa-b73faddd", "2026-11-20T10:00"),
        c(5, "gradle-home-v2|Linux-X64|apk[b8a35c2f]-" + "f" * 40, "2026-12-08T14:07"),
        c(6, "gradle-home-v2|Linux-X64|apk[b8a35c2f]-" + "d" * 40, "2026-12-08T12:45"),
        c(7, "gradle-home-v2|Linux-X64|e2e[b8a35c2f]-" + "d" * 40, "2026-12-08T12:45"),
        c(8, "gradle-dependencies-v2-" + "5" * 32, "2026-11-05T00:14"),
        c(9, "gradle-dependencies-v2-" + "0" * 32, "2026-11-12T18:18"),
        c(10, "gradle-8.10.2", "2026-11-04T23:51"),
        c(11, "fleet-member-48083479015", "2026-12-08T15:24"),
        c(12, "fleet-member-48057940792", "2026-12-08T13:03"),
        c(13, "v0-rust-test-Linux-x64-0c0b627b-75c3c160", "2026-12-08T13:00",
          ref="refs/pull/505/merge"),
        c(14, "v0-rust-test-Linux-x64-0c0b627b-00000000", "2026-12-07T13:00",
          ref="refs/pull/505/merge"),
    ]
    got = stale(caches)
    # 2 and 4: older Linux test sets (lock file, then toolchain changed);
    # 6: the apk Gradle home of an older commit. 8 is an extracted Gradle
    # entry the newest home may name.
    # 3 is the only Darwin set, 7 the only e2e home, 10 has no hash; the fleet
    # home (11, 12) and other refs (13, 14) are not this script's.
    want = [2, 4, 6]
    if got != want:
        print(f"prune-caches self-test: expected {want}, got {got}")
        return 1
    print("prune-caches self-test: ok")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    listed = subprocess.run(
        ["gh", "cache", "list", "--ref", MAIN, "--limit", "500",
         "--json", "id,key,ref,createdAt,sizeInBytes"],
        check=True, capture_output=True, text=True).stdout
    caches = json.loads(listed)
    by_id = {c["id"]: c for c in caches}
    doomed = stale(caches)
    freed = sum(by_id[i]["sizeInBytes"] for i in doomed)
    for ident in doomed:
        print(f"stale: {by_id[ident]['key']}")
        if "--dry-run" not in sys.argv:
            subprocess.run(["gh", "cache", "delete", str(ident)], check=True)
    print(f"{len(doomed)} stale caches, {freed / 2**30:.2f} GiB"
          + (" (dry run)" if "--dry-run" in sys.argv else " deleted"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
