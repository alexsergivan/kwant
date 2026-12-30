#!/usr/bin/env python3
"""Every one-click deploy and app-store listing kwant advertises must run the newest release's image.

The released image is ghcr.io/alexsergivan/kwnt:<version> (kwnt-linux.yml pushes it once the release exists). These
files pin it, and nothing else moves them, so a release that skips them leaves new deploys on an old kwant:

  docker/render.Dockerfile                 Render (render.yaml) and both Railway templates (kwant-1, kwant-laya),
                                           which build this file from main
  deploy/casaos/Kwnt/docker-compose.yml    CasaOS / ZimaOS: two image lines, x-casaos version, update_at, release notes
  deploy/umbrel/kwant/docker-compose.yml   Umbrel image
  deploy/umbrel/kwant/umbrel-app.yml       Umbrel app version
  deploy/coolify/kwnt.yaml                 Coolify (a tag only: Coolify's service templates carry no digest)

docker-compose.yml (VPS in 5 minutes) and deploy/zeabur/kwant.yaml pull :latest, which kwnt-linux.yml moves on every
release, so they need nothing. Nor does deploy/helm/kwant: each release packages the chart with its own version.

  python3 scripts/deploy_pins.py check [VERSION]
      Exit 1 with one line per stale pin. VERSION defaults to the newest `## [Mac X.Y.Z]` release in CHANGELOG.md.
      Offline. site_release_gate.py runs the same check, so a release isn't done while a pin is behind.
  python3 scripts/deploy_pins.py bump VERSION [--digest sha256:<64 hex>]
      Rewrites every pin to VERSION. The digest is the multi-arch index digest GHCR serves for the tag (anonymous
      pull token, no sign-in), and the index must list linux/amd64 and linux/arm64; --digest skips the lookup.
      Fails, changing nothing, while the tag isn't published, and never moves a pin to an older version.

This replaces the release tools' self_host_bump.py (Juno, Nov 16), which nothing ran after 0.9.17. The CasaOS and
Umbrel store copies (the open PRs from the alexsergivan forks) take the same edit.
"""
import datetime
import json
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPO = "alexsergivan/kwnt"
IMAGE = f"ghcr.io/{REPO}"
PIN = re.compile(r"ghcr\.io/alexsergivan/kwnt:([0-9A-Za-z._-]+?)(@sha256:[0-9a-f]{64})?(?=[\"'\s]|$)", re.M)
VERSION = re.compile(r"^\d+\.\d+\.\d+$")
DIGEST = re.compile(r"^sha256:[0-9a-f]{64}$")
HEAD = re.compile(r"^## \[Mac (\d+\.\d+\.\d+)\] - \d{4}-\d{2}-\d{2}\s*$", re.M)
CASAOS = "deploy/casaos/Kwnt/docker-compose.yml"
CASAOS_VERSION = re.compile(r'^(\s+version:\s*)"(\d+\.\d+\.\d+)"', re.M)
CASAOS_UPDATE = re.compile(r'^(\s+update_at:\s*)"([^"]*)"', re.M)
UMBREL_APP = "deploy/umbrel/kwant/umbrel-app.yml"
UMBREL_VERSION = re.compile(r'^(version:\s*)"(\d+\.\d+\.\d+)"', re.M)
CASAOS_NOTE = re.compile(r"(- kwnt )(\d+\.\d+\.\d+)(\. What's new: https://github\.com/alexsergivan/kwant/releases/tag/mac-v)"
                         r"(\d+\.\d+\.\d+)")

# path -> (how many image lines it has, whether they carry the digest, who deploys from it)
PINS = {
    "docker/render.Dockerfile": (1, True, "Render and Railway"),
    CASAOS: (2, True, "CasaOS"),
    "deploy/umbrel/kwant/docker-compose.yml": (1, True, "Umbrel"),
    "deploy/coolify/kwnt.yaml": (1, False, "Coolify"),
}


def newest(root=ROOT):
    m = HEAD.search((root / "CHANGELOG.md").read_text())
    if not m:
        raise SystemExit("CHANGELOG.md has no '## [Mac X.Y.Z] - YYYY-MM-DD' release headings")
    return m[1]


def gaps(version, root=ROOT):
    """One line per pin that doesn't run `version`; [] when every advertised deploy is on it."""
    out = []
    for rel, (count, digest, who) in PINS.items():
        path = root / rel
        if not path.exists():
            out.append(f"{rel} is missing ({who} deploys from it)")
            continue
        text = path.read_text()
        found = PIN.findall(text)
        fix = f"run python3 scripts/deploy_pins.py bump {version}"
        if len(found) != count:
            out.append(f"{rel}: expected {count} {IMAGE} image line(s), found {len(found)}")
            continue
        old = sorted({tag for tag, _ in found if tag != version})
        if old:
            out.append(f"{rel}: new {who} deploys get kwnt {', '.join(old)}, not {version} ({fix})")
            continue
        if digest and (any(not d for _, d in found) or len({d for _, d in found}) != 1):
            out.append(f"{rel}: every {IMAGE}:{version} line needs the same @sha256 digest ({fix})")
            continue
        if rel == CASAOS:
            v = CASAOS_VERSION.search(text)
            n = CASAOS_NOTE.search(text)
            if not v or v[2] != version:
                out.append(f"{rel}: x-casaos version is {v[2] if v else 'missing'}, not {version} ({fix})")
            if not n or n[2] != version or n[4] != version:
                out.append(f"{rel}: the release notes line doesn't name kwnt {version} ({fix})")
    app = root / UMBREL_APP
    v = UMBREL_VERSION.search(app.read_text()) if app.exists() else None
    if not v or v[2] != version:
        out.append(f"{UMBREL_APP}: Umbrel's app version is {v[2] if v else 'missing'}, not {version} "
                   f"(run python3 scripts/deploy_pins.py bump {version})")
    return out


def vtuple(v):
    return tuple(int(x) for x in v.split("."))


def ghcr_digest(version):
    """The index digest GHCR serves for kwnt:<version>, with an anonymous pull token. None while it isn't there."""
    with urllib.request.urlopen(f"https://ghcr.io/token?scope=repository:{REPO}:pull", timeout=30) as r:
        token = json.load(r)["token"]
    accept = ", ".join([
        "application/vnd.oci.image.index.v1+json",
        "application/vnd.docker.distribution.manifest.list.v2+json",
        "application/vnd.oci.image.manifest.v1+json",
        "application/vnd.docker.distribution.manifest.v2+json",
    ])
    req = urllib.request.Request(f"https://ghcr.io/v2/{REPO}/manifests/{version}",
                                 headers={"Authorization": f"Bearer {token}", "Accept": accept})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            digest = r.headers.get("Docker-Content-Digest", "")
            body = json.load(r)
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None
        raise
    if not DIGEST.match(digest):
        raise SystemExit(f"GHCR answered for {IMAGE}:{version} without a sha256 digest ({digest!r})")
    plats = {f"{m['platform']['os']}/{m['platform']['architecture']}"
             for m in body.get("manifests", []) if "platform" in m}
    missing = {"linux/amd64", "linux/arm64"} - plats
    if missing:
        raise SystemExit(f"{IMAGE}:{version} has no {', '.join(sorted(missing))} image (the stores need both)")
    return digest


def bump(version, digest, root=ROOT, today=None):
    """Rewrites every pin to version@digest. Returns the files it changed. Writes nothing if any file is off-shape
    or already on a newer version."""
    today = today or datetime.date.today().isoformat()
    new = {}
    for rel, (count, with_digest, _) in PINS.items():
        path = root / rel
        text = path.read_text()
        found = PIN.findall(text)
        if len(found) != count:
            raise SystemExit(f"{rel}: expected {count} {IMAGE} image line(s); fix the file by hand first")
        newer = [t for t, _ in found if VERSION.match(t) and vtuple(t) > vtuple(version)]
        if newer:
            raise SystemExit(f"{rel} is on kwnt {newer[0]}, newer than {version}: nothing changed")
        ref = f"{IMAGE}:{version}" + (f"@{digest}" if with_digest else "")
        text = PIN.sub(lambda _m: ref, text)
        if rel == CASAOS:
            before = text
            text, nv = CASAOS_VERSION.subn(lambda m: f'{m[1]}"{version}"', text, count=1)
            text, nn = CASAOS_NOTE.subn(lambda m: f"{m[1]}{version}{m[3]}{version}", text, count=1)
            if nv != 1 or nn != 1:
                raise SystemExit(f"{rel}: no x-casaos version or release notes line to update; fix it by hand first")
            if text != before:
                text = CASAOS_UPDATE.sub(lambda m: f'{m[1]}"{today}"', text, count=1)
        new[rel] = text
    text = (root / UMBREL_APP).read_text()
    old = UMBREL_VERSION.search(text)
    if not old:
        raise SystemExit(f"{UMBREL_APP}: no version line to update; fix it by hand first")
    if vtuple(old[2]) > vtuple(version):
        raise SystemExit(f"{UMBREL_APP} is on {old[2]}, newer than {version}: nothing changed")
    new[UMBREL_APP] = UMBREL_VERSION.sub(lambda m: f'{m[1]}"{version}"', text, count=1)
    changed = []
    for rel, text in new.items():
        path = root / rel
        if path.read_text() != text:
            path.write_text(text)
            changed.append(rel)
    return changed


def main(argv):
    if not argv or argv[0] not in ("check", "bump"):
        raise SystemExit(__doc__)
    if argv[0] == "check":
        version = argv[1] if len(argv) > 1 else newest()
        found = gaps(version)
        for g in found:
            print("GAP " + g)
        if not found:
            print(f"Render, Railway, CasaOS, Umbrel and Coolify deploy kwnt {version}")
        return 1 if found else 0
    if len(argv) < 2 or not VERSION.match(argv[1]):
        raise SystemExit("usage: deploy_pins.py bump X.Y.Z [--digest sha256:<64 hex>]")
    version = argv[1]
    if "--digest" in argv:
        digest = argv[argv.index("--digest") + 1]
        if not DIGEST.match(digest):
            raise SystemExit("--digest must be sha256:<64 hex>")
    else:
        digest = ghcr_digest(version)
        if not digest:
            print(f"NOT_PUBLISHED {IMAGE}:{version} isn't on GHCR yet (kwnt-linux.yml pushes it after the release)")
            return 2
    changed = bump(version, digest)
    left = gaps(version)
    for g in left:
        print("GAP " + g)
    print(f"BUMPED {version} {digest[:19]} {len(changed)} file(s)" if not left else "BUMP_INCOMPLETE")
    return 1 if left else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
