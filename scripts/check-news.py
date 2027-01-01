# -*- coding: utf-8 -*-
"""Refuse a version that says nothing of what it brings to the people who use it.

After an update the page and the phone show, once, a few lines of what is new:
the text of `crates/itsanas-cli/src/news.txt`, bundled in the program. A
version released without its lines would show nothing, or the lines of the one
before. The version is the workspace's, the one `scripts/release.ps1` tags; it
runs this too before tagging.

Refused: no entry for the workspace version (the ones up to LAST_WITHOUT were
released before there was any news); an entry with a language missing, a
different number of lines from one language to another, fewer than three or
more than six; a line longer than LONGEST, or one that holds a word of the
trade; an iPhone application that says it is another version, as it did from
0.1.26 to 0.1.39.
"""

import io
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NEWS = 'crates/itsanas-cli/src/news.txt'
IPHONE = 'ios/project.yml'
LANGUAGES = ('en', 'fr', 'zh')
LAST_WITHOUT = (0, 1, 31)
LONGEST = 120
TRADE = re.compile(
    r'\b(daemon|protocol\w*|chunks?|segments?|cache|commit|bug|API|CLI|JSON|QUIC|TLS|SHA|'
    r'coordinat\w*|snapshot|itsanas [a-z]|d[ée]mon|protocole|\d+\.\d+\.\d+)\b|`',
    re.IGNORECASE,
)


def workspace_version(cargo):
    found = re.search(r'(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"', cargo)
    return tuple(int(part) for part in found.groups()) if found else None


def named(version):
    return '.'.join(str(part) for part in version)


def parse(text):
    """The entries, by version, and what does not read."""
    entries, problems, current = {}, [], None
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith('#'):
            continue
        head = re.match(r'^\[(\d+)\.(\d+)\.(\d+)\]$', line)
        if head:
            version = tuple(int(part) for part in head.groups())
            if version in entries:
                problems.append('line %d: %s is there twice' % (number, named(version)))
            current = entries.setdefault(version, {language: [] for language in LANGUAGES})
            continue
        word, _, said = line.partition(' ')
        if word not in LANGUAGES or not said.strip() or current is None:
            problems.append('line %d reads as nothing: %r' % (number, line))
            continue
        current[word].append(said.strip())
    return entries, problems


def judge(version, text):
    entries, problems = parse(text)
    if version > LAST_WITHOUT and version not in entries:
        problems.append(
            'no entry [%s]: write what this version brings, or rename the entry of the coming one'
            % named(version)
        )
    for at, entry in sorted(entries.items()):
        count = len(entry['en'])
        if not 3 <= count <= 6:
            problems.append('%s: %d lines, three to six are read' % (named(at), count))
        for language in LANGUAGES:
            if len(entry[language]) != count:
                problems.append(
                    '%s: %d lines in %s and %d in en' % (named(at), len(entry[language]), language, count)
                )
            for said in entry[language]:
                if len(said) > LONGEST:
                    problems.append('%s: longer than %d characters: %s' % (named(at), LONGEST, said))
                word = TRADE.search(said)
                if word:
                    problems.append('%s: %r is a word of the trade: %s' % (named(at), word.group(0), said))
    return problems


def judge_iphone(version, project):
    """What the iPhone application says it is, which iOS shows in its settings."""
    said = re.findall(r'(?m)^\s*MARKETING_VERSION:\s*"([^"]*)"', project)
    return [] if said == [named(version)] else ['MARKETING_VERSION is %s, not %s' % (said, named(version))]


def self_check():
    project = '    MARKETING_VERSION: "0.2.0"\n'
    assert judge_iphone((0, 2, 0), project) == []
    assert judge_iphone((0, 2, 1), project) and judge_iphone((0, 2, 0), '')
    good = '[0.2.0]\n' + ''.join('%s a line\n' % language * 3 for language in LANGUAGES)
    assert judge((0, 2, 0), good) == [], judge((0, 2, 0), good)
    assert judge((0, 1, 31), '') == []
    refused = {
        'a version with no text': ((0, 2, 1), good),
        'a language left out': ((0, 2, 0), good.replace('zh a line\n', '')),
        'a language with a line less': ((0, 2, 0), good.replace('fr a line\n', '', 1)),
        'two lines': ((0, 2, 0), '[0.2.0]\nen a\nen b\nfr a\nfr b\nzh a\nzh b\n'),
        'a word of the trade': ((0, 2, 0), good.replace('en a line', 'en the daemon', 1)),
        'a line too long': ((0, 2, 0), good.replace('en a line', 'en ' + 'a' * 121, 1)),
        'a line that reads as nothing': ((0, 2, 0), good + 'de eine Zeile\n'),
    }
    for what, (version, text) in refused.items():
        assert judge(version, text), '%s passes' % what


def main():
    self_check()
    with io.open(os.path.join(ROOT, 'Cargo.toml'), encoding='utf-8') as handle:
        version = workspace_version(handle.read())
    if version is None:
        print('check-news: no version under [workspace.package] in Cargo.toml')
        return 1
    with io.open(os.path.join(ROOT, NEWS), encoding='utf-8') as handle:
        problems = judge(version, handle.read())
    for problem in problems:
        print('check-news: %s: %s' % (NEWS, problem))
    with io.open(os.path.join(ROOT, IPHONE), encoding='utf-8') as handle:
        stale = judge_iphone(version, handle.read())
    for problem in stale:
        print('check-news: %s: %s' % (IPHONE, problem))
    if problems or stale:
        return 1
    print('check-news: the news reads in %d languages; version %s may be released' % (len(LANGUAGES), named(version)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
