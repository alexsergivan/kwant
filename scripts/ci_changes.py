#!/usr/bin/env python3
"""Which CI jobs a pull request needs (ci-queue-relief, Dec 7 2026).

The Actions queue reached 62 runs, and two kinds of PR made up much of it:

- A red-proof PR (branch ending in -red, -red-proof or -redproof) exists only to show a test going red. Only the
  `rust` job and the frontend jobs can show that, so it skips the Windows, mac-local and kwnt-linux builds and the heavy
  ci.yml jobs (docker-tests, fresh-machine, perf-release, ui-perf, web-stage).
- A docs-only PR (the website, the blog, Markdown, media) can't break the Rust build, so it skips rust,
  docker-tests, fresh-machine, perf-release, ui-perf, Windows and mac-local. site and frontend still run.
- A PR that can't change what the screen tests or the guest page checks see (backend-prs-skip-screen-tests, Dec 22
  2026) still builds the frontend, but skips the `frontend-tests` and `guest-page` jobs (about 22 machine minutes).
  Release and batch branches always run them.

Reads the changed paths (`git diff --no-renames --name-only`, so a moved file's old path counts too) on stdin and
writes GitHub step outputs:
red_proof=, docs_only=, full= (full=false when either one holds) and screen_tests=. Jobs test `!= 'true'` / `!= 'false'`, so if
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

# The release PR (release-0.12.35) and the release kit's batch PRs (rel01235-batch-1) run the screen tests whatever they
# change: with pushes to main, they catch a wrong guess below before anything ships.
RELEASE = re.compile(r"^(release-|rel\d+-batch-)")

# Files outside frontend/ that the screen tests (npm test) or the guest page checks (frontend/guest/e2e) read; a name
# ending in / is a whole folder. test_ci_changes.py scans frontend/ for paths that leave it and fails when one is missing.
SCREEN_READS = (
    ".github/",
    "CHANGELOG.md",
    "apps/mac/loading/",
    "apps/mac/src/main.rs",
    "apps/mac/src/switcher.rs",
    "docs/agents-connect.md",
    "packs/methods/",
    "scripts/ci_changes.py",
    "scripts/release_required_checks.txt",
    "site/docs/phone.html",
    "site/tg/",
    "src/db/models.rs",
    "src/mcp/app_actions.rs",
    "src/mcp/registry.rs",
    "src/pocket/",
    "src/profiles/login.rs",
    "src/server/away.rs",
    "src/server/busy_retry.rs",
    "src/server/connections.rs",
    "src/server/mcp_oauth.rs",
    "src/server/mcp_suggest.rs",
    "src/server/profile_turn.rs",
    "src/server/scheduler.rs",
    "src/teams/presets.json",
    "tests/fixtures/mention_handles.json",
    "tests/fixtures/tool_words.json",
    "tests/fixtures/typed_names.json",
    "tests/kwant_help_eval.tsv",
)
# Everything else known not to reach the screens. A path in neither list (frontend/, a new top-level folder) runs them.
NOT_SCREENS_PREFIXES = (
    "apps/",
    "blog/",
    "changelog.d/",
    "deploy/",
    "docker/",
    "docs/",
    "packaging/",
    "packs/",
    "proto/",
    "scripts/",
    "site-src/",
    "site/",
    "src/",
    "tests/",
)
NOT_SCREENS_FILES = {"Cargo.lock", "Cargo.toml", "README.md", "build.rs", "build_manual.rs", "docker-compose.yml"}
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


def is_screen_read(path: str) -> bool:
    return any(path.startswith(p) if p.endswith("/") else path == p for p in SCREEN_READS)


def needs_screen_tests(head_ref: str, paths) -> bool:
    paths = [p.strip() for p in paths if p.strip()]
    # No branch name or no changed paths means we couldn't tell: run them
    if not head_ref or not paths or RELEASE.search(head_ref):
        return True
    return any(is_screen_read(p) or not (p in NOT_SCREENS_FILES or p.startswith(NOT_SCREENS_PREFIXES)) for p in paths)


def outputs(head_ref: str, paths) -> dict:
    red = is_red_proof(head_ref)
    docs = is_docs_only(paths)
    return {"red_proof": red, "docs_only": docs, "full": not (red or docs),
            "screen_tests": needs_screen_tests(head_ref, paths)}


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
