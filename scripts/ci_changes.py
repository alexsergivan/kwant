#!/usr/bin/env python3
"""Which CI jobs a pull request needs (ci-queue-relief, Dec 7 2026).

The Actions queue reached 62 runs, and two kinds of PR made up much of it:

- A red-proof PR (branch ending in -red, -red-proof or -redproof) exists only to show a test going red. Only the
  `rust` and `frontend` jobs can show that, so it skips the Windows, mac-local and kwnt-linux builds and the heavy
  ci.yml jobs (docker-tests, fresh-machine, perf-release, ui-perf, web-stage).
- A docs-only PR (the website, the blog, Markdown, media) can't break the Rust build, so it skips rust,
  docker-tests, fresh-machine, perf-release, ui-perf, Windows and mac-local. site and frontend still run.

Reads the changed paths (`git diff --no-renames --name-only`, so a moved file's old path counts too) on stdin and
writes GitHub step outputs:
red_proof=, docs_only= and full= (full=false when either one holds). Jobs test `!= 'true'` / `!= 'false'`, so if
this job fails its outputs are empty and every job runs: it fails open. A skipped job counts as passing for a
required check, so nothing waits as "expected".

Usage: git -c core.quotepath=off diff --no-renames --name-only HEAD^1 HEAD |
         python3 scripts/ci_changes.py --head-ref "$GITHUB_HEAD_REF"
"""
import argparse
import re
import sys

RED_PROOF = re.compile(r"-(red|red-proof|redproof)$")

# A path under one of these is read by a build or a test even when it is Markdown or an image: CHANGELOG.md and
# docs/manual/ go into the kwnt binary (build_manual.rs), src/ and packs/ hold include_str! Markdown, tests/ holds
# image fixtures, frontend/ is embedded via frontend/dist, and site/oauth/client.json is read by Rust tests. So are
# README.md (src/db/mod.rs, readme_starter_facts) and docs/dev-mode.md (src/server/dev/structure/tests.rs).
NOT_DOCS_PREFIXES = (
    ".github/",
    "apps/",
    "deploy/",
    "docker/",
    "docs/manual/",
    "frontend/",
    "packaging/",
    "packs/",
    "proto/",
    "scripts/",
    "site-src/",
    "site/oauth/",
    "src/",
    "tests/",
)
NOT_DOCS_FILES = {"CHANGELOG.md", "README.md", "docs/dev-mode.md"}
DOCS_PREFIXES = ("site/", "blog/")
MEDIA = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico", ".mp4", ".webm", ".mov", ".mp3", ".m4a"}


def is_red_proof(head_ref: str) -> bool:
    return bool(RED_PROOF.search(head_ref or ""))


def is_docs_file(path: str) -> bool:
    if path in NOT_DOCS_FILES or path.startswith(NOT_DOCS_PREFIXES):
        return False
    if path.startswith(DOCS_PREFIXES):
        return True
    lower = path.lower()
    return lower.endswith(".md") or any(lower.endswith(ext) for ext in MEDIA)


def is_docs_only(paths) -> bool:
    paths = [p.strip() for p in paths if p.strip()]
    # No changed paths means we couldn't tell: run everything
    return bool(paths) and all(is_docs_file(p) for p in paths)


def outputs(head_ref: str, paths) -> dict:
    red = is_red_proof(head_ref)
    docs = is_docs_only(paths)
    return {"red_proof": red, "docs_only": docs, "full": not (red or docs)}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--head-ref", default="", help="the PR's head branch (github.head_ref)")
    args = ap.parse_args(argv)
    out = outputs(args.head_ref, sys.stdin.read().splitlines())
    for key, value in out.items():
        print(f"{key}={'true' if value else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
