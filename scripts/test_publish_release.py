"""Tests for how mac.yml publishes a release: python3 -m unittest discover -s scripts -p 'test_*.py'

They run the workflow's own steps ("Publish the release", the image's "Tags", the Docker Hub copy) in a scratch folder, with small stand-ins for the built
files and a stand-in for `gh` that keeps its releases in a folder. Nothing here reaches GitHub.
"""

import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
WF = ROOT / ".github" / "workflows"
TAG = "mac-v9.9.9"
BOT = "github-actions[bot]"

# As gh 2.89 does it: `release create` refuses a tag with a published release (not one with a draft), makes a
# draft, uploads, publishes; `release upload` refuses a name that is there unless told to --clobber.
FAKE_GH = r'''#!/usr/bin/env python3
import hashlib, json, os, pathlib, re, sys
home = pathlib.Path(os.environ["FAKE_GH"])
args = sys.argv[1:]
with open(home / "calls", "a") as f:
    f.write(json.dumps(args) + "\n")
db = json.loads((home / "db.json").read_text())

def save():
    (home / "db.json").write_text(json.dumps(db))

def die(text):
    save()
    sys.exit(print(text, file=sys.stderr) or 1)

def add(release, path):
    data = pathlib.Path(path).read_bytes()
    db["next"] += 1
    (home / str(db["next"])).write_bytes(data)
    release["assets"].append({"id": db["next"], "name": os.path.basename(path), "state": "uploaded",
                              "digest": "sha256:" + hashlib.sha256(data).hexdigest()})

def options(rest, valued):
    flags, plain = {}, []
    while rest:
        a = rest.pop(0)
        if a in valued:
            flags[a] = rest.pop(0)
        elif a.startswith("-"):
            flags[a] = True
        else:
            plain.append(a)
    return flags, plain

if (home / "broken").exists():
    die("gh: Server Error (HTTP 502)")
published = lambda tag: next((r for r in db["releases"] if r["tag_name"] == tag and not r["draft"]), None)
if args[0] == "api":
    flags, (path,) = options(args[1:], ("-X", "-H"))
    method, path = flags.get("-X", "GET"), path.removeprefix("repos/o/kwant/")
    asset = re.fullmatch(r"releases/assets/(\d+)", path)
    release = re.fullmatch(r"releases/(\d+)", path)
    if method == "GET" and path.startswith("releases/tags/"):
        found = published(path.removeprefix("releases/tags/"))
        if not found:
            die("gh: Not Found (HTTP 404)")
        print(json.dumps(found))
    elif method == "GET" and path == "releases?per_page=100" and "--paginate" in flags and "--slurp" in flags:
        print(json.dumps([[r] for r in db["releases"]]))
    elif method == "GET" and asset and flags["-H"] == "Accept: application/octet-stream":
        sys.stdout.buffer.write((home / asset[1]).read_bytes())
    elif method == "DELETE" and asset:
        for r in db["releases"]:
            r["assets"] = [a for a in r["assets"] if a["id"] != int(asset[1])]
    elif method == "DELETE" and release:
        db["releases"] = [r for r in db["releases"] if r["id"] != int(release[1])]
    else:
        die(f"stand-in gh: unexpected api call {args}")
elif args[:2] == ["release", "create"]:
    flags, (tag, *files) = options(args[2:], ("-R", "--title", "--notes-file"))
    if published(tag):
        die(f"a release with the same tag name already exists: {tag}")
    db["next"] += 1
    r = {"id": db["next"], "tag_name": tag, "draft": True, "prerelease": "--prerelease" in flags, "name": flags["--title"],
         "body": pathlib.Path(flags["--notes-file"]).read_text(), "author": {"login": "github-actions[bot]"}, "assets": []}
    db["releases"].append(r)
    for f in files:
        add(r, f)
    r["draft"] = False
    if "--latest" in flags:
        db["latest"] = tag
elif args[:2] == ["release", "upload"]:
    flags, (tag, *files) = options(args[2:], ("-R",))
    r = published(tag)
    for f in files:
        same = [a for a in r["assets"] if a["name"] == os.path.basename(f)]
        if same and "--clobber" not in flags:
            die(f"asset under the same name already exists: [{same[0]['name']}]")
        r["assets"] = [a for a in r["assets"] if a not in same]
        add(r, f)
else:
    die(f"stand-in gh: unexpected call {args}")
save()
'''


def step_script(workflow: str, name: str) -> str:
    """The script of a workflow's step."""
    block = (WF / workflow).read_text().split(f"      - name: {name}\n", 1)[1].split("        run: |\n", 1)[1]
    lines = []
    for line in block.split("\n"):
        if line.strip() and not line.startswith(" " * 10):
            break
        lines.append(line[10:])
    return "\n".join(lines)


class Job(unittest.TestCase):
    """A scratch GitHub and the built files, to run steps against."""

    maxDiff = None

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = pathlib.Path(tmp.name)
        self.home = self.tmp / "github"
        self.home.mkdir()
        self.tag = TAG
        self.save({"releases": [], "latest": None, "next": 0})
        (self.tmp / "bin").mkdir()
        (self.tmp / "bin" / "gh").write_text(FAKE_GH)
        (self.tmp / "bin" / "gh").chmod(0o755)
        # what download-artifact leaves in dist/
        self.dist = self.tmp / "dist"
        for name in ("dmg/kwant_9.9.9_universal.dmg", "dmg/kwant.app.tar.gz", "dmg/kwant.app.tar.gz.sig",
                     "linux/kwant_9.9.9_amd64.deb", "linux/kwant_9.9.9_amd64.deb.sig",
                     "linux/kwant_9.9.9_amd64.AppImage", "linux/kwant_9.9.9_amd64.AppImage.sig",
                     "kwnt-linux-x86_64/kwnt-linux-x86_64.tar.gz", "kwnt-linux-aarch64/kwnt-linux-aarch64.tar.gz"):
            (self.dist / name).parent.mkdir(parents=True, exist_ok=True)
            (self.dist / name).write_text(f"the bytes of {name}\n")
        appimage = (self.dist / "linux/kwant_9.9.9_amd64.AppImage").read_bytes()
        (self.dist / "linux/kwant_x86_64.AppImage.zsync").write_text(f"zsync: 0.6.2\nSHA-1: {hashlib.sha1(appimage).hexdigest()}\n")
        for arch in ("x86_64", "aarch64"):
            f = self.dist / f"kwnt-linux-{arch}" / f"kwnt-linux-{arch}.tar.gz"
            pathlib.Path(f"{f}.sha256").write_text(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n")

    # the stand-in's GitHub

    def db(self):
        return json.loads((self.home / "db.json").read_text())

    def save(self, db):
        (self.home / "db.json").write_text(json.dumps(db))

    def release(self):
        (only,) = [r for r in self.db()["releases"] if not r["draft"]]
        return only

    def assets(self):
        return {a["name"]: a for a in self.release()["assets"]}

    def change(self, name, data=None, **fields):
        """Edits a published file: its bytes (and so its sha256), or its fields."""
        db = self.db()
        (asset,) = [a for r in db["releases"] for a in r["assets"] if a["name"] == name]
        if data is not None:
            (self.home / str(asset["id"])).write_bytes(data)
            asset["digest"] = "sha256:" + hashlib.sha256(data).hexdigest()
        asset.update(fields)
        self.save(db)

    def drop(self, *names):
        db = self.db()
        for r in db["releases"]:
            r["assets"] = [a for a in r["assets"] if a["name"] not in names]
        self.save(db)

    def add_draft(self, author, id, tag=TAG):
        db = self.db()
        db["releases"].append({"id": id, "tag_name": tag, "draft": True, "prerelease": False, "name": "a draft", "body": "",
                               "author": {"login": author}, "assets": [{"id": id + 1, "name": "kwant_universal.dmg",
                                                                        "state": "starter", "digest": None}]})
        self.save(db)

    def writes(self):
        """The last attempt's calls that change something on GitHub."""
        calls = [json.loads(line) for line in (self.home / "calls").read_text().splitlines()]
        return [c for c in calls if c[0] == "release" or "-X" in c]

    # the job

    def run_step(self, workflow, name, **env):
        """One attempt of a step, on a fresh runner with the same built files."""
        work = self.tmp / "work"
        shutil.rmtree(work, ignore_errors=True)
        (work / "scripts").mkdir(parents=True)
        for script in ROOT.glob("scripts/*.py"):
            shutil.copy(script, work / "scripts")
        version = self.tag.removeprefix("mac-v")
        (work / "CHANGELOG.md").write_text(f"## [Mac {version}] - 2026-12-28\n\n### Fixed\n- A thing.\n")
        shutil.copytree(self.dist, work / "dist")
        (self.home / "calls").write_text("")
        env = {"PATH": f"{self.tmp / 'bin'}{os.pathsep}{os.environ['PATH']}", "HOME": str(self.tmp), "LC_ALL": "C.UTF-8",
               "FAKE_GH": str(self.home), "GH_TOKEN": "none", "TAG": self.tag, "VERSION": version, "PRERELEASE": "false",
               "GITHUB_REPOSITORY": "o/kwant", "GITHUB_REPOSITORY_OWNER": "o", "GITHUB_OUTPUT": str(work / "output"), **env}
        run = subprocess.run(["bash", "-e", "-c", step_script(workflow, name)], cwd=work, env=env, text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return run.returncode, run.stdout

    def attempt(self, prerelease=False):
        return self.run_step("mac.yml", "Publish the release", PRERELEASE="true" if prerelease else "false")

    def publish(self, **kw):
        code, out = self.attempt(**kw)
        self.assertEqual(code, 0, out)
        return out


class PublishRelease(Job):
    def assert_finished_without_a_change(self, before):
        code, out = self.attempt()
        self.assertEqual(code, 0, out)
        self.assertEqual(self.writes(), [])
        self.assertEqual(self.db(), before)
        self.assertIn(f"the {TAG} release is already public with all 17 files", out)

    def assert_refused(self, name, before):
        code, out = self.attempt()
        self.assertNotEqual(code, 0, out)
        self.assertRegex(out, rf"::error::.*other content for: {re.escape(name)}\.")
        self.assertEqual(self.writes(), [])
        self.assertEqual(self.db(), before)

    # no release yet

    def test_no_release_yet_publishes_one_with_every_file(self):
        self.publish()
        r = self.release()
        self.assertEqual(sorted(self.assets()), [
            "kwant_amd64.deb", "kwant_amd64.deb.sha256", "kwant_amd64.deb.sig", "kwant_universal.app.tar.gz",
            "kwant_universal.app.tar.gz.sha256", "kwant_universal.app.tar.gz.sig", "kwant_universal.dmg",
            "kwant_universal.dmg.sha256", "kwant_x86_64.AppImage", "kwant_x86_64.AppImage.sha256",
            "kwant_x86_64.AppImage.sig", "kwant_x86_64.AppImage.zsync", "kwnt-linux-aarch64.tar.gz",
            "kwnt-linux-aarch64.tar.gz.sha256", "kwnt-linux-x86_64.tar.gz", "kwnt-linux-x86_64.tar.gz.sha256", "latest.json"])
        self.assertEqual((r["name"], r["prerelease"]), ("kwant 9.9.9 for Mac and Linux", False))
        self.assertTrue(r["body"].startswith("kwant 9.9.9 for Mac and Linux.\n"))
        self.assertEqual(self.db()["latest"], TAG)
        (create,) = [c for c in self.writes() if c[:2] == ["release", "create"]]
        self.assertIn("--verify-tag", create)

    def test_a_prerelease_never_becomes_the_latest(self):
        self.publish(prerelease=True)
        self.assertTrue(self.release()["prerelease"])
        self.assertNotIn("latest.json", self.assets())
        self.assertIsNone(self.db()["latest"])

    def test_a_failed_lookup_creates_nothing(self):
        (self.home / "broken").touch()
        code, out = self.attempt()
        self.assertNotEqual(code, 0, out)
        self.assertIn("HTTP 502", out)
        self.assertEqual(self.db()["releases"], [])

    # the release is already public

    def test_a_rerun_with_every_file_there_succeeds_and_changes_nothing(self):
        self.publish()
        self.assert_finished_without_a_change(self.db())

    def test_a_rerun_keeps_the_published_latest_json_when_only_its_date_differs(self):
        self.publish()
        feed = json.loads((self.home / str(self.assets()["latest.json"]["id"])).read_text())
        feed["pub_date"] = "2026-01-02T03:04:05Z"
        self.change("latest.json", json.dumps(feed, indent=2).encode())
        self.assert_finished_without_a_change(self.db())

    def test_a_rerun_uploads_only_the_missing_file(self):
        self.publish()
        before = self.assets()
        self.drop("kwant_amd64.deb")
        out = self.publish()
        self.assertEqual([c[:3] + c[5:] for c in self.writes()], [["release", "upload", TAG, "kwant_amd64.deb"]])
        after = self.assets()
        self.assertEqual(after.pop("kwant_amd64.deb")["digest"], before.pop("kwant_amd64.deb")["digest"])
        self.assertEqual(after, before)
        self.assertIn("uploaded what it missed: kwant_amd64.deb", out)

    def test_a_missing_latest_json_goes_up_after_the_files_it_points_to(self):
        self.publish()
        self.drop("latest.json", "kwant_universal.app.tar.gz")
        self.publish()
        self.assertEqual([c[5:] for c in self.writes()], [["kwant_universal.app.tar.gz"], ["latest.json"]])

    def test_a_rerun_replaces_a_half_uploaded_file(self):
        # what a cut-off upload leaves: the name is taken, and nobody can download it
        self.publish()
        self.change("kwant_amd64.deb", state="starter", digest=None)
        self.publish()
        self.assertEqual(self.assets()["kwant_amd64.deb"]["state"], "uploaded")
        self.assertEqual(len(self.assets()), 17)

    def test_a_file_with_other_content_fails_by_name_and_nothing_is_uploaded(self):
        self.publish()
        self.change("kwant_amd64.deb", b"another build")
        self.drop("kwant_universal.dmg")
        self.assert_refused("kwant_amd64.deb", self.db())

    def test_a_latest_json_that_says_something_else_fails(self):
        self.publish()
        feed = json.loads((self.home / str(self.assets()["latest.json"]["id"])).read_text())
        feed["platforms"]["darwin-aarch64"]["signature"] = "another signature"
        for data in (json.dumps(feed).encode(), b"not json"):
            with self.subTest(data=data[:8]):
                self.change("latest.json", data)
                self.assert_refused("latest.json", self.db())

    def test_a_file_without_a_sha256_on_github_is_downloaded_and_compared(self):
        self.publish()
        self.change("kwant_amd64.deb", digest=None)
        self.assert_finished_without_a_change(self.db())
        self.change("kwant_amd64.deb", b"another build", digest=None)
        self.assert_refused("kwant_amd64.deb", self.db())

    def test_the_windows_files_and_the_notes_stay(self):
        self.publish()
        db = self.db()
        db["releases"][0]["body"] += "\n### Windows (beta)\n"
        db["releases"][0]["assets"].append({"id": 900, "name": "kwant_9.9.9_windows_x64_beta_setup.exe",
                                            "state": "uploaded", "digest": "sha256:0"})
        self.save(db)
        self.assert_finished_without_a_change(db)

    # a draft of a cut-off attempt

    def test_a_leftover_draft_is_replaced_by_the_release(self):
        self.add_draft(BOT, 500)
        self.publish()
        self.assertEqual([(r["tag_name"], r["draft"], len(r["assets"])) for r in self.db()["releases"]], [(TAG, False, 17)])

    def test_other_drafts_stay(self):
        self.add_draft("a-person", 500)
        self.add_draft(BOT, 600, tag="mac-v9.9.8")
        self.publish()
        self.assertEqual([r["id"] for r in self.db()["releases"] if r["draft"]], [500, 600])
        self.assertEqual(len(self.assets()), 17)


class Latest(Job):
    """An older version's job, run again once a newer version is out, never moves `latest` back."""

    def out(self, tag, **fields):
        """Another version's release, on GitHub before this job runs."""
        db = self.db()
        db["next"] += 1
        db["releases"].append({"id": db["next"], "tag_name": tag, "draft": False, "prerelease": False, "name": tag, "body": "",
                               "author": {"login": BOT}, "assets": [], **fields})
        self.save(db)

    def image_tags(self, **env):
        """The outputs of the image job's "Tags" step, and its log."""
        code, log = self.run_step("mac.yml", "Tags", **env)
        self.assertEqual(code, 0, log)
        lines = (self.tmp / "work" / "output").read_text().splitlines()
        return dict(line.split("=", 1) for line in lines), log

    def assert_takes_latest(self, tag):
        self.tag = tag
        version = tag.removeprefix("mac-v")
        self.publish()
        self.assertEqual(self.db()["latest"], tag)
        self.assertEqual(self.image_tags()[0]["tags"], f"ghcr.io/o/kwnt:{version},ghcr.io/o/kwnt:latest")

    def assert_leaves_latest(self, tag, newer):
        self.tag = tag
        version = tag.removeprefix("mac-v")
        self.save({**self.db(), "latest": newer})
        line = f"{version} doesn't take latest: {newer.removeprefix('mac-v')} is out"
        log = self.publish()
        self.assertEqual(self.db()["latest"], newer)
        self.assertIn(line, log)
        # published all the same, as a full release with every file
        (ours,) = [r for r in self.db()["releases"] if r["tag_name"] == tag]
        self.assertEqual((ours["draft"], ours["prerelease"], len(ours["assets"])), (False, False, 17))
        outputs, log = self.image_tags()
        self.assertEqual(outputs, {"tags": f"ghcr.io/o/kwnt:{version}", "latest": "false"})
        self.assertIn(line, log)

    def test_the_newest_version_takes_latest(self):
        self.out("mac-v0.12.45")
        self.out("mac-v0.12.9")
        self.assert_takes_latest("mac-v0.12.46")

    def test_the_newest_version_says_so(self):
        self.out("mac-v0.12.45")
        self.tag = "mac-v0.12.46"
        self.assertIn("0.12.46 takes latest: no newer full release is out", self.publish())
        outputs, log = self.image_tags()
        self.assertEqual(outputs["latest"], "true")
        self.assertIn("0.12.46 takes latest: no newer full release is out", log)

    def test_an_older_version_leaves_latest_with_the_newer_one(self):
        self.out("mac-v0.12.46")
        self.out("mac-v0.12.44")
        self.assert_leaves_latest("mac-v0.12.45", "mac-v0.12.46")

    def test_versions_are_compared_as_numbers(self):
        self.out("mac-v0.12.46")
        self.assert_leaves_latest("mac-v0.12.9", "mac-v0.12.46")

    def test_a_newer_draft_prerelease_or_other_tag_does_not_count(self):
        self.out("mac-v0.12.47", draft=True)
        self.out("mac-v0.12.48", prerelease=True)
        self.out("mac-v0.13.0-rc.1", prerelease=True)
        self.out("v1.0.0")
        self.assert_takes_latest("mac-v0.12.46")

    def test_a_prerelease_image_is_never_latest(self):
        self.tag = "mac-v0.13.0-rc.1"
        self.assertEqual(self.image_tags(PRERELEASE="true")[0]["tags"], "ghcr.io/o/kwnt:0.13.0-rc.1")

    def test_a_failed_lookup_stops_the_image(self):
        (self.home / "broken").touch()
        code, log = self.run_step("mac.yml", "Tags")
        self.assertNotEqual(code, 0, log)
        self.assertRegex(log, r"::error::can't tell whether mac-v9\.9\.9 may be latest: .*HTTP 502")
        self.assertFalse((self.tmp / "work" / "output").exists())

    def test_docker_hub_gets_the_images_answer(self):
        jobs = (WF / "mac.yml").read_text().split("\njobs:\n", 1)[1]
        job = {name: re.search(rf"^  {name}:\n(?:(?!  \w).*\n)*", jobs, re.M)[0] for name in ("image", "dockerhub")}
        self.assertIn("    outputs:\n      latest: ${{ steps.tags.outputs.latest }}\n", job["image"])
        self.assertIn("      latest: ${{ needs.image.outputs.latest == 'true' }}\n", job["dockerhub"])

    def docker_hub_copies(self, latest):
        docker = self.tmp / "bin" / "docker"
        docker.write_text('#!/bin/sh\necho "$@" >> "$FAKE_GH/docker"\n')
        docker.chmod(0o755)
        (self.home / "docker").write_text("")
        code, log = self.run_step("dockerhub-mirror.yml", "Copy the multi-arch image", TAG="0.12.45", LATEST=latest)
        self.assertEqual(code, 0, log)
        return [line.removeprefix("buildx imagetools create ") for line in (self.home / "docker").read_text().splitlines()
                if " create " in line]

    def test_docker_hubs_latest_is_a_copy_of_ghcrs_latest(self):
        # only the dockerhub job run again keeps the first attempt's answer, which may be out of date
        ours = "--tag docker.io/alexsergivan/kwnt:0.12.45 ghcr.io/alexsergivan/kwnt:0.12.45"
        self.assertEqual(self.docker_hub_copies("true"), [
            ours, "--tag docker.io/alexsergivan/kwnt:latest ghcr.io/alexsergivan/kwnt:latest"])

    def test_docker_hub_without_latest_gets_only_the_version(self):
        self.assertEqual(self.docker_hub_copies("false"), [
            "--tag docker.io/alexsergivan/kwnt:0.12.45 ghcr.io/alexsergivan/kwnt:0.12.45"])


class TimeLimits(unittest.TestCase):
    def test_windows_waits_as_long_as_the_release_may_take(self):
        mac = (WF / "mac.yml").read_text().split("\njobs:\n", 1)[1]
        limit = {job: int(re.search(rf"^  {job}:\n(?:(?!  \w).*\n)*?    timeout-minutes: (\d+)$", mac, re.M)[1])
                 for job in ("version", "dmg", "release")}
        wait = int(re.search(r"WAIT_MINUTES: (\d+)", (WF / "windows-release.yml").read_text())[1])
        self.assertLessEqual(sum(limit.values()), wait, limit)


if __name__ == "__main__":
    unittest.main()
