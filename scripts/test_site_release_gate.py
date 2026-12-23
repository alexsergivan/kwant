"""The release gate's README and What's new checks: README.md's "New in X.Y" section must name the newest release,
and frontend/src/whatsnew/<version>.json must exist and keep the sheet's limits. The deploy pins (check 8) have
their own tests in test_deploy_pins.py; here they only have to be wired in."""
import json
import tempfile
import unittest
from pathlib import Path

import site_release_gate as gate
from test_deploy_pins import pin_files

CHANGELOG = "# Changelog\n\n## Unreleased\n\n## [Mac 0.7.2] - 2026-11-06\n\n### Added\n- Things.\n\n" \
            "## [Mac 0.7.1] - 2026-11-06\n"


NAV = "export const SPACE_SETTINGS_TABS = ['general', 'accounts', 'bots', 'teams', 'connections'] as const;\n"


def whatsnew(**over):
    entry = {
        "version": "0.7.2",
        "date": "2026-11-06",
        "highlights": [
            {"id": "teams", "title": "Ready-made teams", "text": "One step.", "image": None, "open": "settings/teams"},
            {"id": "jira", "title": "Jira", "text": "Tickets.", "image": None, "open": None},
        ],
        "fixes": ["A fix."],
    }
    entry.update(over)
    return entry


def readme(section):
    return "# kwant\n\nIntro.\n\n---\n\n" + section + "\n---\n\n## Why kwant\n\n- 0.7.2 is mentioned here too.\n"


class ReadmeGap(unittest.TestCase):
    def test_section_naming_the_release_passes(self):
        self.assertIsNone(gate.readme_gap("0.7.2", readme("## New in 0.7\n\n- **Repos** (0.7.2). Text.\n")))

    def test_covers_comment_passes(self):
        text = readme("## New in 0.7\n\n- **Dev mode** (0.7.0).\n<!-- covers: 0.7.2 -->\n")
        self.assertIsNone(gate.readme_gap("0.7.2", text))

    def test_old_minor_section_is_a_gap(self):
        gap = gate.readme_gap("0.7.2", readme("## New in 0.6\n\n- **Routing** (0.6.4).\n"))
        self.assertIn("no '## New in 0.7' section", gap)

    def test_section_missing_the_patch_is_a_gap(self):
        gap = gate.readme_gap("0.7.2", readme("## New in 0.7\n\n- **Dev mode** (0.7.0, 0.7.1).\n"))
        self.assertIn("doesn't name 0.7.2", gap)

    def test_version_outside_the_section_does_not_count(self):
        # "Why kwant" below the rule mentions 0.7.2; only the New in section counts.
        self.assertIn("doesn't name", gate.readme_gap("0.7.2", readme("## New in 0.7\n\n- **A** (0.7.0).\n")))

    def test_longer_version_does_not_count(self):
        self.assertIn("doesn't name", gate.readme_gap("0.7.2", readme("## New in 0.7\n\n- **A** (0.7.20).\n")))
        self.assertIn("doesn't name", gate.readme_gap("0.7.2", readme("## New in 0.7\n\n- **A** (10.7.2).\n")))


class Gaps(unittest.TestCase):
    def tree(self, readme_text, wn=None, pinned="0.7.2"):
        root = Path(self.tmp.name)
        pin_files(root, pinned)
        (root / "frontend" / "src" / "whatsnew").mkdir(parents=True)
        (root / "frontend" / "src" / "nav.ts").write_text(NAV)
        if wn is not False:
            (root / "frontend" / "src" / "whatsnew" / "0.7.2.json").write_text(json.dumps(wn or whatsnew()))
        (root / "site-src").mkdir()
        (root / "site" / "assets" / "media").mkdir(parents=True)
        (root / "CHANGELOG.md").write_text(CHANGELOG)
        (root / "site-src" / "changelog.html").write_text('<section id="new-072" class="fgroup"></section>')
        (root / "site-src" / "features.html").write_text('<section id="team" class="fgroup"></section>')
        (root / "site-src" / "index.html").write_text('<a href="changelog.html#new-072">New in 0.7.2</a>')
        (root / "site-src" / "media-versions.json").write_text(json.dumps({"clip-a": "0.7.2", "reel": "0.1.0"}))
        if readme_text is not None:
            (root / "README.md").write_text(readme_text)
        return root

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()

    def tearDown(self):
        self.tmp.cleanup()

    def test_current_site_and_readme_have_no_gaps(self):
        self.assertEqual(gate.gaps(self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))), [])

    def test_stale_readme_is_the_only_gap(self):
        found = gate.gaps(self.tree(readme("## New in 0.6\n\n- **A** (0.6.4).\n")))
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("README.md: no '## New in 0.7' section"))

    def test_missing_readme_is_a_gap(self):
        self.assertEqual(gate.gaps(self.tree(None)), ["README.md is missing"])

    def test_release_without_a_changelog_section_is_a_gap(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))
        (root / "site-src" / "changelog.html").write_text('<section id="new-071" class="fgroup"></section>')
        found = gate.gaps(root)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("changelog.html: no 'New in 0.7.2' section"))

    def test_missing_changelog_page_is_a_gap(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))
        (root / "site-src" / "changelog.html").unlink()
        self.assertTrue(gate.gaps(root)[0].startswith("changelog.html: no 'New in 0.7.2' section"))

    def test_data_covers_counts_on_the_changelog(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))
        (root / "site-src" / "changelog.html").write_text('<section id="new-07" data-covers="0.7.1 0.7.2"></section>')
        (root / "site-src" / "index.html").write_text('<a href="changelog.html#new-07">New</a>')
        self.assertEqual(gate.gaps(root), [])

    def test_home_without_the_changelog_link_is_a_gap(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))
        (root / "site-src" / "index.html").write_text('<a href="features.html#new-072">New</a>')
        self.assertEqual(gate.gaps(root), ["index.html: the New in line doesn't link to changelog.html#new-072 "
                                           "(\"New in 0.7.2: <one sentence> · All releases\")"])

    def test_release_notes_left_in_features_are_a_gap(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"))
        (root / "site-src" / "features.html").write_text('<section id="new-073" class="fgroup"></section>')
        found = gate.gaps(root)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("features.html: has a 'New in' section"))

    def test_stale_deploy_pins_fail_unless_the_image_isnt_out_yet(self):
        root = self.tree(readme("## New in 0.7\n\n- **A** (0.7.2).\n"), pinned="0.7.1")
        found = gate.gaps(root)
        self.assertEqual(len(found), 5, found)
        self.assertTrue(all("deploy_pins.py bump 0.7.2" in g for g in found), found)
        self.assertEqual(gate.gaps(root, pins=False), [])


class WhatsNew(unittest.TestCase):
    """Check 6: a release fails without frontend/src/whatsnew/<version>.json, or with one that breaks the limits."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        Gaps.tree(self, readme("## New in 0.7\n\n- **A** (0.7.2).\n"), wn=False)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, entry):
        (self.root / "frontend" / "src" / "whatsnew" / "0.7.2.json").write_text(json.dumps(entry))

    def test_missing_file_fails_the_release(self):
        found = gate.gaps(self.root)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("frontend/src/whatsnew/0.7.2.json is missing"))

    def test_good_file_passes(self):
        self.write(whatsnew())
        self.assertEqual(gate.gaps(self.root), [])

    def test_wrong_version_and_bad_json(self):
        self.write(whatsnew(version="0.7.1"))
        self.assertIn("version is '0.7.1'", gate.whatsnew_gaps("0.7.2", self.root)[0])
        (self.root / "frontend" / "src" / "whatsnew" / "0.7.2.json").write_text("{nope")
        self.assertIn("isn't valid JSON", gate.whatsnew_gaps("0.7.2", self.root)[0])

    def test_limits(self):
        h = whatsnew()["highlights"][0]
        cases = [
            (whatsnew(highlights=[]), "0 highlights, needs 1-6"),
            (whatsnew(highlights=[dict(h, id=f"h{i}") for i in range(7)]), "7 highlights, needs 1-6"),
            (whatsnew(highlights=[dict(h, title="x" * 61), dict(h, id="b")]), "title is 61 characters, max 60"),
            (whatsnew(highlights=[dict(h, text="x" * 201), dict(h, id="b")]), "text is 201 characters, max 200"),
            (whatsnew(highlights=[h, h]), "is used twice"),
            (whatsnew(fixes=["x"] * 16), "16 fixes, max 15"),
            (whatsnew(fixes=["x" * 141]), "fixes[0] is 141 characters, max 140"),
            (whatsnew(highlights=[dict(h, open="settings/nope"), dict(h, id="b")]), "isn't an in-app place"),
            (whatsnew(highlights=[dict(h, image="pic.png"), dict(h, id="b")]), "image must be null or a .webp"),
            (whatsnew(highlights=[dict(h, image="pic.webp"), dict(h, id="b")]), "whatsnew/0.7.2/pic.webp is missing"),
        ]
        for entry, want in cases:
            with self.subTest(want=want):
                self.write(entry)
                found = gate.whatsnew_gaps("0.7.2", self.root)
                self.assertEqual(len(found), 1, found)
                self.assertIn(want, found[0])

    def test_icons_areas_and_more(self):
        h = whatsnew()["highlights"][0]
        fix = {"text": "A fix.", "area": "chat"}
        good = [whatsnew(highlights=[dict(h, icon="keyboard")], fixes=[fix]), whatsnew(fixes=[fix] * 15, more=9)]
        for entry in good:
            self.write(entry)
            self.assertEqual(gate.whatsnew_gaps("0.7.2", self.root), [])
        cases = [
            (whatsnew(highlights=[dict(h, icon="foo")]), "highlights[0].icon 'foo' isn't one of: keyboard, answer, "),
            (whatsnew(fixes=[fix, dict(fix, area="nope")]), "fixes[1].area 'nope' isn't one of: chat, bots, "),
            (whatsnew(fixes=["A fix.", fix]), "fixes must be all plain text or all {text, area}"),
            (whatsnew(fixes=[dict(fix, text="x" * 141)]), "fixes[0] is 141 characters, max 140"),
            (whatsnew(fixes=[fix] * 14, more=1), "more needs a full list: 14 fixes, not 15"),
            (whatsnew(fixes=[fix] * 15, more=0), "more must be a whole number, 1 or higher"),
            (whatsnew(fixes=[fix] * 15, more=True), "more must be a whole number, 1 or higher"),
        ]
        for entry, want in cases:
            with self.subTest(want=want):
                self.write(entry)
                found = gate.whatsnew_gaps("0.7.2", self.root)
                self.assertEqual(len(found), 1, found)
                self.assertIn(want, found[0])

    def test_icons_and_areas_are_required_from_0_12_36(self):
        folder = self.root / "frontend" / "src" / "whatsnew"
        for version in ("0.12.35", "0.12.36", "0.13.0"):
            (folder / f"{version}.json").write_text(json.dumps(whatsnew(version=version)))
        self.assertEqual(gate.whatsnew_gaps("0.12.35", self.root), [])
        for version in ("0.12.36", "0.13.0"):
            found = gate.whatsnew_gaps(version, self.root)
            self.assertEqual(len(found), 3, found)
            self.assertIn("highlights[0].icon is missing, use one of: keyboard, ", found[0])
            self.assertIn("highlights[1].icon is missing", found[1])
            self.assertIn("fixes[0].area is missing, use one of: chat, ", found[2])

    def test_one_highlight_is_enough(self):
        # A release whose only change people see is one fix ships with that one highlight (never a made-up second).
        h = whatsnew()["highlights"][0]
        self.write(whatsnew(highlights=[h]))
        self.assertEqual(gate.whatsnew_gaps("0.7.2", self.root), [])

    def test_missing_file_names_the_highlight_range(self):
        self.assertIn("(1-6 highlights and the fixes", gate.whatsnew_gaps("0.7.2", self.root)[0])

    def test_limits_count_characters_not_bytes(self):
        h = whatsnew()["highlights"][0]
        self.write(whatsnew(highlights=[dict(h, title="é" * 60), dict(h, id="b")]))
        self.assertEqual(gate.whatsnew_gaps("0.7.2", self.root), [])

    def test_image_over_80_kb_fails(self):
        pics = self.root / "frontend" / "public" / "whatsnew" / "0.7.2"
        pics.mkdir(parents=True)
        (pics / "small.webp").write_bytes(b"x" * 80 * 1024)
        (pics / "big.webp").write_bytes(b"x" * (80 * 1024 + 1))
        h = whatsnew()["highlights"][0]
        self.write(whatsnew(highlights=[dict(h, image="small.webp"), dict(h, id="b", image="big.webp")]))
        found = gate.whatsnew_gaps("0.7.2", self.root)
        self.assertEqual(len(found), 1, found)
        self.assertIn("big.webp is 80.0 KB, max 80 KB", found[0])

    def test_every_open_in_the_repo_file_is_an_app_place(self):
        # The real files: the gate reads the real nav.ts, so a renamed tab fails here first.
        for f in sorted((gate.ROOT / "frontend" / "src" / "whatsnew").glob("*.json")):
            with self.subTest(file=f.name):
                self.assertEqual(gate.whatsnew_gaps(f.stem, gate.ROOT), [])


class MediaFreshness(unittest.TestCase):
    """Check 7: site-src/media-versions.json must not fall behind the newest release."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Gaps.tree(self, readme("## New in 0.7\n\n- **A** (0.7.2).\n"))

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, versions):
        (self.root / "site-src" / "media-versions.json").write_text(json.dumps(versions))

    def test_current_version_passes(self):
        self.write({"clip-a": "0.7.2"})
        self.assertEqual(gate.media_freshness_gaps("0.7.2", self.root), [])

    def test_up_to_3_patches_behind_passes(self):
        self.write({"clip-a": "0.7.2"})
        self.assertEqual(gate.media_freshness_gaps("0.7.5", self.root), [])

    def test_more_than_3_patches_behind_is_a_gap(self):
        self.write({"clip-a": "0.7.2"})
        found = gate.media_freshness_gaps("0.7.6", self.root)
        self.assertEqual(len(found), 1, found)
        self.assertIn("clip-a was recorded on 0.7.2", found[0])
        self.assertIn("shoot.sh", found[0])
        self.assertIn("keeping the name clip-a", found[0])

    def test_older_minor_is_a_gap_even_with_patch_0(self):
        self.write({"clip-a": "0.6.9"})
        found = gate.media_freshness_gaps("0.7.0", self.root)
        self.assertEqual(len(found), 1, found)
        self.assertIn("clip-a was recorded on 0.6.9", found[0])

    def test_reel_is_never_checked(self):
        self.write({"reel": "0.1.0"})
        self.assertEqual(gate.media_freshness_gaps("0.9.11", self.root), [])

    def test_cut_of_the_reel_is_never_checked(self):
        self.write({"reel": "0.1.0", "reel-team": "0.1.0"})
        self.assertEqual(gate.media_freshness_gaps("0.9.11", self.root), [])

    def test_clip_named_like_the_reel_without_a_dash_is_checked(self):
        self.write({"reelish": "0.1.0"})
        self.assertEqual(len(gate.media_freshness_gaps("0.9.11", self.root)), 1)

    def test_missing_file_is_a_gap(self):
        (self.root / "site-src" / "media-versions.json").unlink()
        found = gate.media_freshness_gaps("0.7.2", self.root)
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("site-src/media-versions.json is missing"))

    def test_bad_json_is_a_gap(self):
        (self.root / "site-src" / "media-versions.json").write_text("{nope")
        self.assertIn("isn't valid JSON", gate.media_freshness_gaps("0.7.2", self.root)[0])

    def test_bad_version_string_is_a_gap(self):
        self.write({"clip-a": "not-a-version"})
        self.assertIn("should be a \"X.Y.Z\" version", gate.media_freshness_gaps("0.7.2", self.root)[0])


if __name__ == "__main__":
    unittest.main()
