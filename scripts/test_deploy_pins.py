"""deploy_pins.py: every advertised deploy (Render, Railway, CasaOS, Umbrel, Coolify) runs the newest release's image."""
import tempfile
import unittest
from pathlib import Path

import deploy_pins as pins

D1 = "sha256:" + "a" * 64
D2 = "sha256:" + "b" * 64


def pin_files(root, version, digest=D1):
    """The five listing files in the shape the real ones have, pinned to version."""
    ref = f"ghcr.io/alexsergivan/kwnt:{version}@{digest}"
    files = {
        "docker/render.Dockerfile": f"# Render and Railway\nFROM {ref}\nUSER root\n",
        pins.CASAOS: (f"name: kwnt\nservices:\n  kwnt-init:\n    image: {ref}\n    user: \"0:0\"\n  kwnt:\n"
                      f"    image: {ref}\nx-casaos:\n  architectures:\n    - amd64\n  version: \"{version}\"\n"
                      f"  update_at: \"2026-11-06\"\n  release_notes:\n    en_us: |\n"
                      f"      - kwnt {version}. What's new: https://github.com/alexsergivan/kwant/releases/tag/mac-v{version}\n"),
        "deploy/umbrel/kwant/docker-compose.yml": f"version: \"3.7\"\nservices:\n  web:\n    image: {ref}\n",
        pins.UMBREL_APP: f"manifestVersion: 1\nid: kwant\nversion: \"{version}\"\nport: 8799\n",
        "deploy/coolify/kwnt.yaml": f"services:\n  kwnt:\n    image: \"ghcr.io/alexsergivan/kwnt:{version}\"\n",
    }
    for rel, text in files.items():
        (root / rel).parent.mkdir(parents=True, exist_ok=True)
        (root / rel).write_text(text)
    return root


class Pins(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def snapshot(self):
        return {p: p.read_text() for p in self.root.rglob("*") if p.is_file()}

    def test_current_pins_pass(self):
        self.assertEqual(pins.gaps("0.7.2", pin_files(self.root, "0.7.2")), [])

    def test_every_stale_listing_is_a_gap_with_the_fix(self):
        found = pins.gaps("0.7.2", pin_files(self.root, "0.7.1"))
        self.assertEqual(len(found), 5, found)
        for g in found:
            self.assertIn("bump 0.7.2", g)
        self.assertTrue(found[0].startswith("docker/render.Dockerfile: new Render and Railway deploys get kwnt 0.7.1"))

    def test_missing_file_and_missing_digest_are_gaps(self):
        pin_files(self.root, "0.7.2")
        (self.root / "deploy/coolify/kwnt.yaml").unlink()
        render = self.root / "docker/render.Dockerfile"
        render.write_text("FROM ghcr.io/alexsergivan/kwnt:0.7.2\n")
        found = pins.gaps("0.7.2", self.root)
        self.assertEqual(len(found), 2, found)
        self.assertIn("@sha256 digest", found[0])
        self.assertIn("deploy/coolify/kwnt.yaml is missing", found[1])

    def test_casaos_version_and_notes_must_follow(self):
        pin_files(self.root, "0.7.2")
        casaos = self.root / pins.CASAOS
        casaos.write_text(casaos.read_text().replace('version: "0.7.2"', 'version: "0.7.1"').replace("kwnt 0.7.2.", "kwnt 0.7.1."))
        found = pins.gaps("0.7.2", self.root)
        self.assertEqual(len(found), 2, found)

    def test_bump_moves_everything_once(self):
        pin_files(self.root, "0.7.1", D1)
        changed = pins.bump("0.7.2", D2, self.root, today="2026-11-28")
        self.assertEqual(len(changed), 5)
        self.assertEqual(pins.gaps("0.7.2", self.root), [])
        casaos = (self.root / pins.CASAOS).read_text()
        self.assertEqual(casaos.count(f"kwnt:0.7.2@{D2}"), 2)
        self.assertIn('update_at: "2026-11-28"', casaos)
        self.assertIn("mac-v0.7.2", casaos)
        self.assertIn('version: "3.7"', (self.root / "deploy/umbrel/kwant/docker-compose.yml").read_text())
        self.assertIn('image: "ghcr.io/alexsergivan/kwnt:0.7.2"\n', (self.root / "deploy/coolify/kwnt.yaml").read_text())
        self.assertEqual(pins.bump("0.7.2", D2, self.root, today="2026-12-01"), [])
        self.assertIn('update_at: "2026-11-28"', (self.root / pins.CASAOS).read_text())

    def test_new_digest_for_the_same_tag_is_taken(self):
        pin_files(self.root, "0.7.2", D1)
        changed = pins.bump("0.7.2", D2, self.root, today="2026-11-28")
        self.assertEqual(sorted(changed), sorted(["docker/render.Dockerfile", pins.CASAOS,
                                                  "deploy/umbrel/kwant/docker-compose.yml"]))

    def test_off_shape_file_changes_nothing(self):
        pin_files(self.root, "0.7.1")
        casaos = self.root / pins.CASAOS
        casaos.write_text(casaos.read_text().replace(f"    image: ghcr.io/alexsergivan/kwnt:0.7.1@{D1}\n", "    build: .\n", 1))
        before = self.snapshot()
        with self.assertRaises(SystemExit):
            pins.bump("0.7.2", D2, self.root)
        self.assertEqual(self.snapshot(), before)

    def test_never_moves_to_an_older_version(self):
        pin_files(self.root, "0.7.2")
        before = self.snapshot()
        with self.assertRaises(SystemExit):
            pins.bump("0.7.1", D2, self.root)
        self.assertEqual(self.snapshot(), before)

    def test_bump_needs_a_real_digest(self):
        with self.assertRaises(SystemExit):
            pins.main(["bump", "0.7.2", "--digest", "sha256:nope"])
        with self.assertRaises(SystemExit):
            pins.main(["bump", "v0.7.2", "--digest", D1])


class RealListings(unittest.TestCase):
    """The repo's own listing files keep the shape bump can rewrite, whatever version they're on."""

    def test_shapes(self):
        for rel, (count, digest, _) in pins.PINS.items():
            found = pins.PIN.findall((pins.ROOT / rel).read_text())
            self.assertEqual(len(found), count, rel)
            self.assertEqual(len({t for t, _ in found}), 1, rel)
            self.assertTrue(all(bool(d) == digest for _, d in found), rel)
        casaos = (pins.ROOT / pins.CASAOS).read_text()
        for rx in (pins.CASAOS_VERSION, pins.CASAOS_UPDATE, pins.CASAOS_NOTE):
            self.assertEqual(len(rx.findall(casaos)), 1, rx.pattern)
        self.assertEqual(len(pins.UMBREL_VERSION.findall((pins.ROOT / pins.UMBREL_APP).read_text())), 1)


if __name__ == "__main__":
    unittest.main()
