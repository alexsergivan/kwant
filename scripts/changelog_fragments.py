#!/usr/bin/env python3
"""Changelog fragments: one file per pull request in changelog.d/, folded into CHANGELOG.md at the release cut.

Every PR used to add its bullet under `## Unreleased` in CHANGELOG.md, so the second PR to land conflicted with the
first. A PR now writes `changelog.d/<pr>-<slug>.md` instead (format: changelog.d/README.md), and the release cut folds
the fragments into `## Unreleased` before the release kit moves Unreleased into the new `## [Mac X.Y.Z]` entry.

    python3 scripts/changelog_fragments.py --check
        Every fragment parses. Exit 1 with "<file>:<line>: <problem>" on the first problem. CI runs this.
    python3 scripts/changelog_fragments.py --assemble [--changelog CHANGELOG.md] [--dir changelog.d]
        Adds every fragment's bullets under `## Unreleased`, per heading in Keep a Changelog order, after the bullets
        already there, fragments in PR-number order; creates a missing heading; then deletes the fragments it used
        (README.md stays). The result is what CHANGELOG.md would hold had each PR written its bullets there by hand,
        in PR order. A bullet wrapped over several lines in a fragment becomes one line, as CHANGELOG.md's bullets
        are. With no fragments it changes nothing, so a second run is a no-op.
    python3 scripts/changelog_fragments.py --preview [--changelog CHANGELOG.md] [--dir changelog.d]
        Prints the `## Unreleased` section --assemble would write and touches nothing.

Stdlib only; run from anywhere (paths default to the repo root next to this script).
"""
import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ORDER = ("Added", "Changed", "Deprecated", "Removed", "Fixed", "Security")
NAME = re.compile(r"^([0-9]+)-[a-z0-9-]+\.md$")
HEADING = re.compile(r"^### (\S.*?)\s*$")
UNRELEASED = "## Unreleased"


class FragmentError(Exception):
    pass


def parse_fragment(path):
    """[(heading, [bullet, ...])] in file order, each bullet one line starting with "- ". Raises FragmentError."""
    name = path.name
    if not NAME.match(name):
        raise FragmentError(f"{path}:1: file name must be <pr>-<slug>.md, like 1234-short-slug.md "
                            f"(digits, a dash, then lowercase letters, digits and dashes)")
    try:
        text = path.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        raise FragmentError(f"{path}:1: not UTF-8 text")
    sections, seen, cur, bullet, blank_after = [], set(), None, None, False
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip()
        h = HEADING.match(line)
        if h:
            if h[1] not in ORDER:
                raise FragmentError(f"{path}:{n}: unknown heading \"### {h[1]}\" (use one of: {', '.join(ORDER)})")
            if h[1] in seen:
                raise FragmentError(f"{path}:{n}: \"### {h[1]}\" appears twice; put all its bullets under one heading")
            if cur is not None and not cur[1]:
                raise FragmentError(f"{path}:{n - 1}: \"### {cur[0]}\" has no bullets")
            seen.add(h[1])
            cur, bullet = (h[1], []), None
            sections.append(cur)
        elif line == "-" or line.startswith("- "):
            if cur is None:
                raise FragmentError(f"{path}:{n}: bullet before any ### heading")
            if not line[2:].strip():
                raise FragmentError(f"{path}:{n}: empty bullet")
            cur[1].append(line)
            bullet, blank_after = len(cur[1]) - 1, False
        elif not line.strip():
            blank_after = bullet is not None
        elif raw[:1] in (" ", "\t") and bullet is not None and not blank_after:
            # A wrapped bullet: an indented line right after a bullet (or its last wrapped line).
            cur[1][bullet] += " " + line.strip()
        elif raw[:1] in (" ", "\t") and bullet is not None:
            raise FragmentError(f"{path}:{n}: a wrapped bullet line must follow its bullet with no blank line between")
        else:
            raise FragmentError(f"{path}:{n}: only \"### <heading>\" lines and \"- \" bullets (wrapped lines indented) "
                                f"are allowed: {line[:60]}")
    if not sections:
        raise FragmentError(f"{path}:1: empty fragment (needs a ### heading and at least one \"- \" bullet)")
    if not sections[-1][1]:
        raise FragmentError(f"{path}:{len(text.splitlines())}: \"### {sections[-1][0]}\" has no bullets")
    return sections


def fragment_files(d):
    """Fragment paths in PR-number order (then by name), and the first stray file, if any."""
    if not d.is_dir():
        return [], None
    files, stray = [], None
    for p in sorted(d.iterdir()):
        if p.name == "README.md":
            continue
        if not p.is_file() or not NAME.match(p.name):
            stray = stray or p
            continue
        files.append(p)
    files.sort(key=lambda p: (int(NAME.match(p.name)[1]), p.name))
    return files, stray


def load(d):
    """[(path, sections)] for every fragment, in PR order. Raises FragmentError on the first problem."""
    files, stray = fragment_files(d)
    if stray is not None:
        what = "a directory" if stray.is_dir() else "a file"
        raise FragmentError(f"{stray}:1: {what} that isn't a fragment; changelog.d/ holds only README.md and "
                            f"<pr>-<slug>.md fragments")
    return [(p, parse_fragment(p)) for p in files]


def unreleased_span(lines):
    """(start, end): lines[start] is "## Unreleased", lines[end] the next "## " heading (or len(lines))."""
    try:
        start = next(i for i, l in enumerate(lines) if l.rstrip() == UNRELEASED)
    except StopIteration:
        raise FragmentError(f"CHANGELOG.md has no \"{UNRELEASED}\" heading")
    end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("## ")), len(lines))
    return start, end


def fold(changelog_text, fragments):
    """CHANGELOG.md's text with every fragment bullet added under ## Unreleased. Unchanged when no bullet is added."""
    add = {}
    for _, sections in fragments:
        for heading, bullets in sections:
            add.setdefault(heading, []).extend(bullets)
    if not add:
        return changelog_text
    lines = changelog_text.split("\n")
    start, end = unreleased_span(lines)
    body = lines[start + 1:end]
    # Split the body into what comes before the first ### heading and one block per heading.
    first = next((i for i, l in enumerate(body) if HEADING.match(l)), len(body))
    prefix = body[:first]
    blocks = []
    for l in body[first:]:
        if HEADING.match(l):
            blocks.append([HEADING.match(l)[1], [l]])
        else:
            blocks[-1][1].append(l)

    def trim(ls):
        while ls and not ls[-1].strip():
            ls = ls[:-1]
        return ls

    blocks = [[h, trim(ls)] for h, ls in blocks]
    for heading in ORDER:
        if heading not in add:
            continue
        found = next((b for b in blocks if b[0] == heading), None)
        if found:
            found[1].extend(add[heading])
            continue
        new = [heading, [f"### {heading}"] + add[heading]]
        rank = ORDER.index(heading)
        at = next((i for i, b in enumerate(blocks) if b[0] in ORDER and ORDER.index(b[0]) > rank), len(blocks))
        blocks.insert(at, new)
    # Text between "## Unreleased" and its first ### heading (normally none) stays, set off by blank lines.
    kept = trim(prefix)
    while kept and not kept[0].strip():
        kept = kept[1:]
    out = [""] + (kept + [""] if kept else [])
    for i, (_, ls) in enumerate(blocks):
        out.extend(ls)
        if i < len(blocks) - 1:
            out.append("")
    # One blank line before the next "## " heading, or the file's final newline when Unreleased is last.
    out.append("")
    return "\n".join(lines[:start + 1] + out + lines[end:])


def section(changelog_text):
    """The ## Unreleased section's text, from its heading to the last non-blank line before the next ## heading."""
    lines = changelog_text.split("\n")
    start, end = unreleased_span(lines)
    part = lines[start:end]
    while part and not part[-1].strip():
        part.pop()
    return "\n".join(part) + "\n"


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="every fragment parses")
    mode.add_argument("--assemble", action="store_true", help="fold fragments into CHANGELOG.md, then delete them")
    mode.add_argument("--preview", action="store_true", help="print the Unreleased section --assemble would write")
    ap.add_argument("--changelog", type=Path, default=ROOT / "CHANGELOG.md")
    ap.add_argument("--dir", type=Path, default=ROOT / "changelog.d")
    a = ap.parse_args(argv)
    try:
        fragments = load(a.dir)
        if a.check:
            n = sum(len(b) for _, s in fragments for _, b in s)
            print(f"changelog.d: {len(fragments)} fragment(s), {n} bullet(s), all fine")
            return 0
        text = a.changelog.read_text(encoding="utf-8")
        new = fold(text, fragments)
        if a.preview:
            sys.stdout.write(section(new))
            return 0
        if new != text:
            a.changelog.write_text(new, encoding="utf-8")
        for p, _ in fragments:
            p.unlink()
        print(f"{a.changelog.name}: folded {len(fragments)} fragment(s) into {UNRELEASED}"
              + (f": {', '.join(p.name for p, _ in fragments)}" if fragments else ""))
        return 0
    except FragmentError as e:
        print(e, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
