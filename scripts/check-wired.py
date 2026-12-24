# -*- coding: utf-8 -*-
"""Find public methods that nothing in the workspace calls.

Why this exists
---------------

Four times in one session a mechanism was designed, implemented, given tests,
documented, and wired to nothing: `itsanas-policy` sat unused for weeks holding
the sync behaviour the Android shell was meant to inherit; `unreliable_devices`
and `Reliability::complaint` were written to report failing peers and never
reached a status line; `PushReport::push_bytes` was an accessor for a public
field. Each was found by a human reading the code and noticing, which is not a
process.

It matters more here than in a library. ITSaNAS has no external consumers: the
workspace is the only caller there is, so "no call site" and "dead" are the same
statement. A `pub fn` nobody calls is either work that was never finished or
work that was finished and forgotten, and the two are indistinguishable from
outside.

Three things it deliberately gets right
---------------------------------------

**Comments do not count.** A doc link like ``[`Self::plan`]`` reads exactly like
a call site to a regex, and `itsanas-policy::plan` spent weeks unused with its
own documentation pointing at it.

**A wrapper does not vouch for what it wraps.** This codebase delegates in
layers: `Index::x`, wrapped by `Store::x`, called by a CLI command. Counting
`Store::x`'s call to `Index::x` lets a dead chain certify itself. Deleting the
only real caller of `unreliable_devices` left the two wrappers pointing at each
other and the first version of this check reported the wiring as fine. So the
body of a function is not a call site for a function of the same name.

**Two types may share a method name.** `moves_content` exists on two unrelated
enums, `observe` on a census and on a version vector. Matching by bare name and
then excluding every file that defines any of them flags all of them. Only the
same-named *body* is skipped, never the whole file.

What it does not catch: a function called only from a path that never runs.
`itsanas-policy::plan` would have passed this check the day it was written,
because its tests call it. Tests are counted deliberately anyway — a mechanism
with tests and no production caller is still evidence of intent, and excluding
them would flag every property this project pins down.

The allowlist is for work deferred by decision. Each entry says what would wire
it, so the list reads as unfinished work rather than as excuses.

What this deliberately does NOT try to catch, after trying
-----------------------------------------------------------

**"Public, and called only by tests."** That is a real failure mode and it cost
real time: `Directory::tick`, `contributions` and `accounting::assess` measure
an availability that `ECONOMICS.md` removed from the coordinator, they are
tested, and their silence reads as "finished and waiting". A whole step was held
up in 2026-09 while somebody waited for a decision about a heartbeat that feeds
nothing.

It was attempted here on 2026-09-21 and removed the same hour, because the only
cheap way to ask the question is to count call sites in the *production half* of
each file -- and `production_half` stops at the **first** `#[cfg(test)]`, so
every file with a test module before its last function loses the rest of itself.
Forty correctly wired functions were reported. A gate that cries wolf is a gate
somebody turns off, which is worse than no gate.

Doing it properly means understanding where `mod tests` ends rather than where
it begins, which is brace-matching, which is a parser. Until then the defence is
a comment on each of those functions saying the decision that keeps them
unreached -- see `Directory::tick`.
"""

import io
import os
import re
import sys

ALLOWED = {
    # The phone's app links this crate and builds the page's backends with it;
    # its call site is in that app, outside this workspace's Rust.
    'of_a_phone': 'called by the phone app, on the other side of the web view',

    # Kept for file sharing, which ECONOMICS.md §9 defers explicitly. Removing
    # and re-adding cryptographic code is how mistakes enter.
    'agree': 'key agreement, kept for the sharing ECONOMICS.md defers',
    'serialize': 'identity serialisation, kept with the sharing primitives',

    # The coordinator's entitlement and anchor bookkeeping: specified and tested,
    # inert because nothing writes usage and nothing chooses anchors.
    # ECONOMICS.md §3 records it as "partly built"; DESIGN.md records anchors as
    # "decided, not built".
    'report_usage': 'needs a Usage message in coord::protocol, reported each round',
    'set_over_since': 'needs report_usage first; nothing exceeds an unrecorded quota',
    'is_anchor': 'needs the anchor placement rule, which DESIGN.md defers',
    'needs_attention': 'needs a coordinator-to-member notice channel, which does not exist',

    # Tombstones are never pruned, so the table grows for the life of the
    # account: one small record per file ever deleted. This is the method that
    # would prune them and it cannot be called safely yet, because "every device
    # has seen the delete" needs a membership list this design deliberately does
    # not have. Recorded in ROADMAP.md so the gap lives somewhere a reader will
    # find it, not only in this file.
    'forget_tombstone': 'needs proof every device saw the delete; see ROADMAP.md',

    # Rendezvous placement: the mechanism that decides WHERE data goes, which is
    # the centre of this product. 1,187 lines, fully tested, and called by
    # nothing outside its own crate. It passed this gate for weeks because its
    # tests are call sites -- the weakness this file's own docstring admits to,
    # and which nobody had connected to the largest unwired thing in the
    # repository until an audit went looking.
    #
    # Naming them here does not wire them. It stops the gate reporting silence
    # as health: a `pub fn` in this list is unfinished work with a sentence
    # saying what would finish it, and the list is read by people. Silence is
    # not.
    #
    # What would wire them: a node needs the set of candidate holders and their
    # pledged capacity, which means a coordinator request that lists members --
    # `Lookup` answers about one name at a time. And spreading must stay off
    # below critical mass (`itsanas_placement::spreading`), or it costs copies
    # on exactly the small networks that cannot spare them.
    'replicas_for': 'rendezvous placement; needs a member list from the coordinator',
    'holds': 'rendezvous placement; needs a member list from the coordinator',
    'slots_for': 'rendezvous placement; needs a member list from the coordinator',
    'observe': 'repair census; needs repair to choose peers, see ROADMAP.md',
    'note': 'repair census; needs repair to choose peers, see ROADMAP.md',
}

# `pub fn` at any indentation, and it took two goes to get there. The first
# version matched only the indented form, which left the whole of `session.rs`
# outside the gate -- `push`, `pull`, `round`, `repair` and `drain_vault` are
# free functions, and so is `placement::repair::plan`, the canonical example of
# the problem this gate exists for. The second allowed zero or four spaces, and
# that still excluded eleven of the workspace's 466 public functions, among them
# the entire body of the `define_id!` macro in `crypto/src/ids.rs`, whose
# `from_bytes`, `as_bytes`, `to_bytes`, `from_slice`, `to_hex` and `short` are
# the accessors of every identifier type in the project.
#
# Both times it reported that every public function had a call site while
# reading a fraction of them. The lesson is not about indentation: a rule
# calibrated on the shapes in front of you passes on the shapes you did not
# look at, and says nothing while doing it. Hence the floor in `main`.
DEF = re.compile(r'\n[ \t]*pub (?:const )?(?:async )?fn (\w+)')


# A `#[cfg(test)]` at module indentation opens the test module. One indented
# inside an `impl` is a test-only helper method, and cutting there would hide
# every method defined after it. `index.rs` has such a helper a quarter of the
# way down, so the first version of this check silently skipped three quarters
# of the file — including the method whose deletion it was supposed to catch.
# What counts as a call: `name(`, a path used as a function value
# (`Cloud::method`, the form clippy insists on), or a method reference.
CALL = re.compile(r'\b(\w+)\s*\(|::\s*(\w+)|\.\s*(\w+)')

TEST_MODULE = re.compile('\\n#\\[cfg\\(test\\)\\]')


def production_half(text):
    """Everything before the test module, which is not the same as before the
    first `#[cfg(test)]`."""
    match = TEST_MODULE.search(text)
    return text[: match.start()] if match else text


def strip_comments(text):
    """Blank `//`, `///` and `//!` lines, keeping the line count intact."""
    return '\n'.join(
        '' if line.lstrip().startswith('//') else line for line in text.split('\n')
    )


def without_own_body(text, name):
    """Blank the body of any `pub fn <name>`, so a wrapper cannot vouch for itself.

    A body runs from its signature to the first line that closes at method
    indentation. Crude, and adequate: the wrappers this exists for are one
    expression long.
    """
    lines = text.split('\n')
    signature = re.compile(r'^\s*pub (?:const )?(?:async )?fn ' + re.escape(name) + r'\b')
    inside = False
    for i, line in enumerate(lines):
        if not inside:
            if signature.match(line):
                inside = True
                lines[i] = ''
            continue
        closing = line in ('    }', '}')
        lines[i] = ''
        if closing:
            inside = False
    return '\n'.join(lines)


def called_in(text):
    """Every name `text` calls."""
    return {name for match in CALL.finditer(text) for name in match.groups() if name}


def rust_files(root):
    for dirpath, dirnames, filenames in os.walk(os.path.join(root, 'crates')):
        dirnames[:] = [d for d in dirnames if d != 'target']
        for name in sorted(filenames):
            if name.endswith('.rs'):
                path = os.path.join(dirpath, name)
                yield os.path.relpath(path, root).replace(os.sep, '/'), path


def main():
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')

    code = {}
    definitions = {}
    for rel, path in rust_files(root):
        text = io.open(path, encoding='utf-8', errors='replace').read()
        code[rel] = strip_comments(text)
        # Definitions from the non-test half of the file; call sites from all of
        # it, because a test is a caller.
        for match in DEF.finditer(production_half(text)):
            definitions.setdefault(match.group(1), set()).add(rel)

    # Say what was read, and refuse to pass on nothing. With no files or no
    # matches this printed "every public function and method has a call site"
    # and returned 0 -- the same silence `check-messages.py` produced while
    # reading 24 of the 625 lines of `install/linux.sh`. A check whose empty
    # case is indistinguishable from its success case is a check that will one
    # day be quietly satisfied by a regex that stopped matching.
    if not code:
        print('no Rust files found under crates/. This check read nothing and')
        print('is refusing to call that a pass.')
        return 1
    if len(definitions) < 100:
        print('only %d public functions found across %d files, which is far too'
              % (len(definitions), len(code)))
        print('few for this workspace. The DEF pattern has probably stopped')
        print('matching rather than the code having shrunk.')
        return 1

    # Each file is read once, not once per function: that took two minutes,
    # and kept this gate out of the ones run before a push.
    called = {rel: called_in(text) for rel, text in code.items()}
    unwired = []
    for name, homes in sorted(definitions.items()):
        if name in ALLOWED:
            continue
        elsewhere = any(name in names for rel, names in called.items() if rel not in homes)
        if not elsewhere and not any(
            name in called_in(without_own_body(code[rel], name)) for rel in homes
        ):
            unwired.append((name, ', '.join(sorted(homes))))

    if unwired:
        print('public functions no code in this workspace calls:')
        for name, homes in unwired:
            print('  %-40s %s' % (name, homes))
        print('')
        print('This workspace is the only consumer there is, so a `pub fn` with')
        print('no call site is either unfinished work or forgotten work, and the')
        print('two look identical from outside. Wire it, delete it, or add it to')
        print('ALLOWED in this script with the reason it is deliberately kept.')
        return 1

    # What this actually checked, said precisely. "All of them have a call
    # site" was true and misleading: tests count as call sites, so a mechanism
    # with tests and no production caller passes -- which is how 1,187 lines of
    # rendezvous placement, the code that decides where data goes, sat unwired
    # for weeks behind a green line.
    print('wiring: %d public functions across %d files are called from somewhere'
          % (len(definitions), len(code)))
    print('        (tests count as callers, so this does not mean "in use")')

    if ALLOWED:
        print()
        print('known debt: %d public functions this gate is told to excuse.'
              % len(ALLOWED))
        for name in sorted(ALLOWED):
            print('  %-18s %s' % (name, ALLOWED[name]))
        print()
        print('        Printed every run on purpose. An allowlist nobody reads')
        print('        is a way of forgetting, and the largest thing on it is')
        print('        the placement mechanism this product is built around.')
    return 0


if __name__ == '__main__':
    sys.exit(main())
