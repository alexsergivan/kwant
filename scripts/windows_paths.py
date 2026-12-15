#!/usr/bin/env python3
"""ln4 windows-off-the-pr-path: does this pull request need the Windows jobs of .github/workflows/windows.yml?

Reads the changed paths on stdin (one per line, as `git diff --no-renames --name-only BASE HEAD` prints them) and prints two lines
for $GITHUB_OUTPUT:

  windows=true|false     run `rust (windows)`: the kwnt crate's check, clippy, unit tests and Windows tests
  installer=true|false   run `app (windows installer)`: apps/mac's tests, the NSIS build and its install smoke

  git -c core.quotepath=off diff --no-renames --name-only HEAD^1 HEAD | python3 scripts/windows_paths.py [--root DIR] [--why]

`--why` also writes each path that turned an output on, and the reason, to stderr (the CI step shows it).

Only pull requests are gated: windows.yml runs everything on every push to main, on win-* and release-* branches and
on workflow_dispatch, so a release commit always has the full Windows set (kwant Lane ln4,
/home/maus/shared/ship-software-safely/kwant-deploy/lane.md). A Windows break that slips past this list turns main red
on its push, and the release waits for it.

Windows-relevant (both lists are prefix rules: an entry ending in "/" is a folder, any other entry is the exact file or,
ending in "*", a name prefix):
- the build itself: Cargo.toml, Cargo.lock, build.rs, build_manual.rs, rust-toolchain*, .cargo/, the two Windows
  workflows and this script;
- the Windows packaging: packaging/scoop/, packaging/winget/;
- the files the Windows-only test steps run: tests/shell_stop_tree_test.rs, tests/shell_tool_test.rs and the Dev mode
  git readers (src/server/dev/git.rs, src/server/dev/floor.rs, src/server/dev/poller.rs, src/server/gitfile.rs);
- any changed .rs file under src/, tests/, benches/ or examples/ whose text AT THE PR HEAD has platform code
  (PLATFORM_CODE: a cfg(...), cfg!(...) or cfg_attr(...) naming windows, unix, target_os or target_family,
  std::os::unix / std::os::windows, libc::, windows-sys / winapi). The files are read, not listed, so a file that
  gains Windows code is picked up the day it does. rust (windows) runs `cargo check/clippy --all-targets`, which
  compiles every test file too, so tests/ is scanned like src/;
- a changed .rs file there that no longer exists at the head (deleted or moved away): it can't be read, so it counts.
Installer: apps/mac/ (its own workspace: rust (windows) never builds it, so it turns on only the installer), the
packaging and build files above, and the two workflows and this script.
"""
import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The kwnt crate's build, the workflows that build it on Windows, and the files the Windows-only steps run
WINDOWS_PATHS = (
    "Cargo.toml", "Cargo.lock", "build.rs", "build_manual.rs", "rust-toolchain*", ".cargo/",
    ".github/workflows/windows.yml", ".github/workflows/windows-release.yml", "scripts/windows_paths.py",
    "packaging/scoop/", "packaging/winget/",
    "tests/shell_stop_tree_test.rs", "tests/shell_tool_test.rs",
    # "Dev mode git readers" step: server::dev::floor::, dev::poller and dev::git tests run on Windows by name
    "src/server/dev/git.rs", "src/server/dev/floor.rs", "src/server/dev/poller.rs", "src/server/gitfile.rs",
)
# The desktop app the installer is built from (apps/mac depends on the kwnt crate by path, so the crate's build files
# count too), its packaging, and the workflows
INSTALLER_PATHS = (
    "apps/mac/", "packaging/scoop/", "packaging/winget/",
    "Cargo.toml", "Cargo.lock", "build.rs", "build_manual.rs", "rust-toolchain*", ".cargo/",
    ".github/workflows/windows.yml", ".github/workflows/windows-release.yml", "scripts/windows_paths.py",
)
# Rust folders whose files are scanned for platform code (all compiled by rust (windows)'s --all-targets)
SCANNED_DIRS = ("src/", "tests/", "benches/", "examples/")
# A cfg(...), cfg!(...) or cfg_attr(...) on one line that names windows, unix, target_os or target_family anywhere in it
# (so cfg(all(unix, test)) and cfg(any(windows, ...)) count), or a platform module or crate in use
PLATFORM_CODE = re.compile(
    r"\bcfg(?:_attr)?!?\s*\([^\]\n]*?\b(?:windows|unix|target_os|target_family)\b"
    r"|std::os::(?:unix|windows)\b"
    r"|\blibc::"
    r"|\bwindows_sys::|\bwinapi::"
)


def matches(path, rules):
    """The rule in `rules` that `path` falls under, or None."""
    for rule in rules:
        if rule.endswith("/") or rule.endswith("*"):
            if path.startswith(rule.rstrip("*")):
                return rule
        elif path == rule:
            return rule
    return None


def platform_reason(path, root):
    """Why a changed Rust file counts as Windows code, or None. Only .rs files under SCANNED_DIRS are read."""
    if not path.endswith(".rs") or not path.startswith(SCANNED_DIRS):
        return None
    file = root / path
    if not file.is_file():
        return "not at the head (deleted or moved), so it can't be read"
    try:
        text = file.read_text(encoding="utf-8", errors="replace")
    except OSError as e:
        return f"unreadable ({e.__class__.__name__}), counted to be safe"
    found = PLATFORM_CODE.search(text)
    return f"has platform code: {found.group(0)}" if found else None


def classify(paths, root=ROOT):
    """(windows, installer, reasons) for a list of changed paths; reasons is [(path, output, why)]."""
    windows = installer = False
    reasons = []
    for raw in paths:
        path = raw.strip().strip('"')
        if not path:
            continue
        rule = matches(path, WINDOWS_PATHS)
        why = f"listed ({rule})" if rule else platform_reason(path, root)
        if why:
            windows = True
            reasons.append((path, "windows", why))
        rule = matches(path, INSTALLER_PATHS)
        if rule:
            installer = True
            reasons.append((path, "installer", f"listed ({rule})"))
    return windows, installer, reasons


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", default=str(ROOT), help="the checkout the paths are relative to (default: this repo)")
    ap.add_argument("--why", action="store_true", help="write each path that turned an output on to stderr")
    args = ap.parse_args(argv)
    windows, installer, reasons = classify(sys.stdin.read().splitlines(), Path(args.root))
    if args.why:
        for path, output, why in reasons:
            print(f"{output}: {path}: {why}", file=sys.stderr)
        if not reasons:
            print("no Windows-relevant path in this change", file=sys.stderr)
    print(f"windows={'true' if windows else 'false'}")
    print(f"installer={'true' if installer else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
