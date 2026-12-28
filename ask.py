#!/usr/bin/env python3
"""Give a slow or simple piece of work to the owner's computer, and read a short answer.

    python3 ask.py alive
    python3 ask.py tests    [--crates C...] [--tests WORD...]     nextest, Windows
    python3 ask.py lint                                           fmt and clippy 1.101
    python3 ask.py gates                                          every scripts/check-*.py
    python3 ask.py sabotage --plans NAME...                       scripts/sabotage/NAME.json
    python3 ask.py qwen     --prompt TEXT|@FILE [--files F...] [--diff BASE] [--most N]
    python3 ask.py draft    --prompt TEXT|@FILE --files F... --crates C... --tests W... [--tries N]
    python3 ask.py wait     ID... [--minutes N]

Every kind but `alive` and `wait` works on --commit (default HEAD), which must be
pushed first. It prints an id and returns at once; add --minutes N to wait for the
answer. A draft's patch is written to ID.patch here, to be read before `git apply`.

This branch is public, and so are the answers: nothing private in a prompt.
"""
import argparse
import json
import os
import subprocess
import sys
import time


def git(*args, text=None, env=None):
    """Without git's background upkeep, which can hold this program for minutes."""
    line = ["git", "-c", "maintenance.auto=false", "-c", "gc.auto=0",
            "-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=20", *args]
    done = subprocess.run(line, input=text, capture_output=True, encoding="utf-8",
                          env=dict(os.environ, **(env or {})), check=False)
    if done.returncode:
        raise SystemExit(f"git {args[0]}: {done.stderr.strip()[-400:]}")
    return done.stdout.rstrip("\n")


def fetch(name):
    git("fetch", "-q", "origin", f"+refs/heads/relay/{name}:refs/remotes/origin/relay/{name}")


def shown(path):
    done = subprocess.run(["git", "show", f"origin/relay/answer:{path}"], capture_output=True,
                          encoding="utf-8", check=False)
    return done.stdout if done.returncode == 0 else None


def alive():
    fetch("answer")
    at, state = (shown("now.txt") or "0 never").split(" ", 1)
    age = int(time.time()) - int(at)
    # It speaks every five minutes when idle; while it works, only at the start.
    on = age < (3600 if state.startswith("busy") else 720)
    print(f"{'on' if on else 'OFF'}: {state.strip()}, said {age // 60} min ago")
    return on


def wait(ids, minutes):
    left, end = list(ids), time.time() + minutes * 60
    while True:
        fetch("answer")
        for one in list(left):
            said = shown(f"answers/{one}.md")
            if said is not None:
                print(said)
                patch = shown(f"answers/{one}.patch")
                if patch:
                    with open(f"{one}.patch", "w", encoding="utf-8", newline="\n") as out:
                        out.write(patch)
                    print(f"patch: {one}.patch")
                left.remove(one)
        if not left or time.time() > end:
            break
        time.sleep(15)
    if left:
        print("not answered yet:", " ".join(left))
        alive()


def push(name, body):
    """One more file on relay/ask; again from the new tip if someone else asked meanwhile."""
    for turn in range(5):
        try:
            return push_once(name, body)
        except SystemExit:
            if turn == 4:
                raise
            time.sleep(1 + turn)


def push_once(name, body):
    """One more file on relay/ask, without touching this checkout."""
    fetch("ask")
    index = os.path.join(git("rev-parse", "--absolute-git-dir"), "relay-index")
    env = {"GIT_INDEX_FILE": index}
    git("read-tree", "origin/relay/ask", env=env)
    blob = git("hash-object", "-w", "--stdin", text=body)
    git("update-index", "--add", "--cacheinfo", f"100644,{blob},asks/{name}.json", env=env)
    commit = git("commit-tree", git("write-tree", env=env), "-p", "origin/relay/ask", "-m", f"ask {name}")
    git("push", "-q", "origin", f"{commit}:refs/heads/relay/ask")


def main():
    read = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    read.add_argument("kind", choices=["alive", "wait", "tests", "lint", "gates", "sabotage", "qwen", "draft"])
    read.add_argument("ids", nargs="*")
    for many in ("crates", "tests", "plans", "files"):
        read.add_argument(f"--{many}", nargs="+")
    for one in ("prompt", "diff"):
        read.add_argument(f"--{one}")
    read.add_argument("--commit", default="HEAD")
    read.add_argument("--most", type=int)
    read.add_argument("--tries", type=int)
    read.add_argument("--minutes", type=float, default=0)
    given = read.parse_args()
    if given.kind == "alive":
        sys.exit(0 if alive() else 1)
    if given.kind == "wait":
        return wait(given.ids, given.minutes)
    if given.prompt and given.prompt.startswith("@"):
        with open(given.prompt[1:], encoding="utf-8") as text:
            given.prompt = text.read()
    ask = {key: value for key in ("crates", "tests", "plans", "files", "prompt", "diff", "most", "tries")
           if (value := getattr(given, key)) is not None}
    commit = git("rev-parse", given.commit + "^{commit}")
    name = f"{time.strftime('%m%d-%H%M%S', time.gmtime())}-{given.kind}"
    push(name, json.dumps(dict(ask, kind=given.kind, commit=commit), indent=1) + "\n")
    print(name)
    if given.minutes:
        wait([name], given.minutes)


if __name__ == "__main__":
    main()
