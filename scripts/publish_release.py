#!/usr/bin/env python3
"""Publishes a tag's GitHub release with its files, or finishes the one an earlier attempt left.

mac.yml's `release` job runs this. `gh release create` refuses a tag whose release is already public, so a
job cut off after publishing (0.12.45: its time limit) could never be re-run, and the jobs that need it (the
server image, Docker Hub, the Helm chart) never ran. What this does instead:

- No public release yet: `gh release create`, which makes a draft, uploads, then publishes. A draft that a
  cut-off attempt left for the tag is deleted first: it was never public, and this run has all its files.
- A public release: files that are there with the same sha256 stay, missing ones are uploaded. A file that is
  there with other content fails the job before anything is uploaded; a published file is never replaced.
- latest.json holds the time it was made, so it is compared without `pub_date` and the published one stays.
- Files only the release has (the Windows installer, from windows-release.yml), its notes and what `latest`
  points to are left alone.

A new full release becomes GitHub's `latest` unless a newer one is already out (an older version's job, run
again). takes_latest.py gives the image job the same answer for `kwnt:latest`.

    python3 scripts/publish_release.py --repo OWNER/NAME --tag mac-v0.1.2 --title "..." --notes-file notes.md \\
        --latest kwant_universal.dmg latest.json ...
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys

FEED = "latest.json"
# Who a release made with the workflow's own token belongs to; a draft a person wrote is never deleted
WORKFLOW_BOT = "github-actions[bot]"


class GhError(Exception):
    pass


def gh(*args) -> bytes:
    run = subprocess.run(["gh", *args], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if run.returncode != 0:
        raise GhError(run.stderr.decode(errors="replace").strip() or f"gh {args[0]} exited with {run.returncode}")
    return run.stdout


def public_release(repo: str, tag: str):
    """The tag's published release, or None. This lookup never finds a draft."""
    try:
        return json.loads(gh("api", f"repos/{repo}/releases/tags/{tag}"))
    except GhError as e:
        # anything but "not found" stops here: guessing "no release" could make a second one
        if "(HTTP 404)" in str(e):
            return None
        raise


def all_releases(repo: str) -> list:
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/releases?per_page=100"))
    return [r for page in pages for r in page]


def full_version(tag: str):
    """mac-v0.12.46 as (0, 12, 46), so 0.12.9 is older; None for a prerelease's tag and anything else."""
    m = re.fullmatch(r"mac-v([0-9]+)\.([0-9]+)\.([0-9]+)", tag)
    return tuple(map(int, m.groups())) if m else None


def takes_latest(tag: str, releases: list) -> bool:
    """The one rule for every `latest`: a full release takes it unless a newer full release is public."""
    ours = full_version(tag)
    if ours is None:
        raise ValueError(f"{tag} is not a full release's tag (mac-vX.Y.Z)")
    public = [full_version(r["tag_name"]) for r in releases if not r["draft"] and not r["prerelease"]]
    newest = max((v for v in public if v), default=ours)
    name = tag.removeprefix("mac-v")
    if newest > ours:
        print(f"{name} doesn't take latest: {'.'.join(map(str, newest))} is out", file=sys.stderr)
        return False
    print(f"{name} takes latest: no newer full release is out", file=sys.stderr)
    return True


def leftover_drafts(releases: list, tag: str) -> list:
    return [r for r in releases
            if r["draft"] and r["tag_name"] == tag and (r.get("author") or {}).get("login") == WORKFLOW_BOT]


def download(repo: str, asset: dict) -> bytes:
    return gh("api", "-H", "Accept: application/octet-stream", f"repos/{repo}/releases/assets/{asset['id']}")


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def same_feed(a: bytes, b: bytes) -> bool:
    """Whether two latest.json files say the same, apart from when they were made."""
    try:
        docs = [json.loads(a), json.loads(b)]
    except ValueError:
        return False
    for doc in docs:
        if not isinstance(doc, dict):
            return False
        doc.pop("pub_date", None)
    return docs[0] == docs[1]


def same_file(repo: str, asset: dict, path: str) -> bool:
    ours = sha256(path)
    # GitHub gives every upload's sha256; if it ever doesn't, hash the file itself
    theirs = asset.get("digest") or "sha256:" + hashlib.sha256(download(repo, asset)).hexdigest()
    if theirs == "sha256:" + ours:
        return True
    if os.path.basename(path) != FEED:
        return False
    with open(path, "rb") as f:
        return same_feed(download(repo, asset), f.read())


def finish(repo: str, tag: str, release: dict, files: list) -> int:
    there = {a["name"]: a for a in release["assets"]}
    missing, broken, different = [], [], []
    for path in files:
        asset = there.get(os.path.basename(path))
        if asset is None:
            missing.append(path)
        elif asset["state"] != "uploaded":
            # a cut-off upload: nobody can download it, but it holds the name
            broken.append(asset)
            missing.append(path)
        elif not same_file(repo, asset, path):
            different.append(os.path.basename(path))
    if different:
        print(f"::error::the {tag} release is already public with other content for: {', '.join(different)}. "
              "Nothing was uploaded: a published file is never replaced. \"Re-run failed jobs\" keeps the "
              "files of the first attempt; \"Re-run all jobs\" builds new ones.")
        return 1
    if not missing:
        print(f"the {tag} release is already public with all {len(files)} files of this run; nothing to upload")
        return 0
    for asset in broken:
        gh("api", "-X", "DELETE", f"repos/{repo}/releases/assets/{asset['id']}")
    # installed apps read latest.json, so it goes up once the files it points to are there
    for batch in ([p for p in missing if os.path.basename(p) != FEED],
                  [p for p in missing if os.path.basename(p) == FEED]):
        if batch:
            gh("release", "upload", tag, "-R", repo, *batch)
    print(f"the {tag} release was already public; uploaded what it missed: "
          + ", ".join(os.path.basename(p) for p in missing))
    return 0


def create(args) -> int:
    releases = all_releases(args.repo)
    if args.prerelease:
        kind = "--prerelease"
    else:
        kind = "--latest" if takes_latest(args.tag, releases) else "--latest=false"
    for draft in leftover_drafts(releases, args.tag):
        print(f"deleting the draft a cut-off attempt left for {args.tag} ({len(draft['assets'])} files, never public)")
        gh("api", "-X", "DELETE", f"repos/{args.repo}/releases/{draft['id']}")
    out = gh("release", "create", args.tag, "-R", args.repo, "--verify-tag", "--title", args.title,
             "--notes-file", args.notes_file, kind, *args.files)
    print(out.decode(errors="replace").strip())
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--repo", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--title", required=True)
    ap.add_argument("--notes-file", required=True)
    kind = ap.add_mutually_exclusive_group(required=True)
    kind.add_argument("--latest", action="store_true", help="a full release: latest, unless a newer one is out")
    kind.add_argument("--prerelease", action="store_true")
    ap.add_argument("files", nargs="+")
    args = ap.parse_args(argv)
    try:
        release = public_release(args.repo, args.tag)
        if release is not None:
            return finish(args.repo, args.tag, release, args.files)
        return create(args)
    except (GhError, OSError, ValueError) as e:
        print(f"::error::publishing {args.tag}: {e}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
