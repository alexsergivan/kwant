#!/usr/bin/env python3
"""Says whether a full release's image may be `kwnt:latest`: prints true or false, and why on stderr.

The rule is publish_release.py's, so the image and GitHub's `latest` follow the same one. A failed lookup
exits 1: a re-run fixes that, a guess could give new installs an old version.

    python3 scripts/takes_latest.py --repo OWNER/NAME --tag mac-v0.1.2
"""

import argparse
import sys

from publish_release import GhError, all_releases, takes_latest


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--repo", required=True)
    ap.add_argument("--tag", required=True)
    args = ap.parse_args()
    try:
        print("true" if takes_latest(args.tag, all_releases(args.repo)) else "false")
        return 0
    except (GhError, OSError, ValueError) as e:
        # stdout is the answer, so this goes to stderr; GitHub reads ::error:: there too
        print(f"::error::can't tell whether {args.tag} may be latest: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
