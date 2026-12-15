"""Tests for scripts/changelog_fragments.py: changelog.d/ fragments fold into CHANGELOG.md's ## Unreleased exactly as
hand-written bullets would."""
import contextlib
import io
import pathlib
import re
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import changelog_fragments as cf  # noqa: E402

REPO = pathlib.Path(__file__).resolve().parent.parent

HEAD = """# Changelog

Intro.

## Unreleased

"""
OLD = """## [Mac 0.1.0] - 2026-10-25

### Added
- First release (#1)
"""


def run(*args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = cf.main(list(args))
    return code, out.getvalue(), err.getvalue()


class Tmp(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self._tmp.name)
        self.dir = self.root / "changelog.d"
        self.dir.mkdir()
        (self.dir / "README.md").write_text("# Changelog fragments\n\nNot a fragment.\n")
        self.cl = self.root / "CHANGELOG.md"

    def tearDown(self):
        self._tmp.cleanup()

    def reset(self):
        """Empty changelog.d/ again (README.md stays), for a test that tries several bad fragments."""
        for p in self.dir.iterdir():
            if p.name != "README.md":
                p.rmdir() if p.is_dir() else p.unlink()

    def frag(self, name, text):
        (self.dir / name).write_text(text)

    def assemble(self):
        code, out, err = run("--assemble", "--changelog", str(self.cl), "--dir", str(self.dir))
        self.assertEqual(code, 0, err)
        return self.cl.read_text()

    def fragments_left(self):
        return sorted(p.name for p in self.dir.iterdir())


class Assemble(Tmp):
    def test_two_fragments_under_the_same_heading(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("12-b.md", "### Fixed\n- Second fix (#12)\n")
        self.frag("11-a.md", "### Fixed\n- First fix (#11)\n")
        self.assertEqual(self.assemble(), HEAD + "### Fixed\n- First fix (#11)\n- Second fix (#12)\n\n" + OLD)
        self.assertEqual(self.fragments_left(), ["README.md"])

    def test_a_fragment_with_two_headings_goes_in_keep_a_changelog_order(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("20-two.md", "### Fixed\n- A fix (#20)\n\n### Added\n- A thing\n- Another thing\n")
        self.assertEqual(self.assemble(), HEAD + "### Added\n- A thing\n- Another thing\n\n### Fixed\n- A fix (#20)\n\n"
                         + OLD)

    def test_bullets_already_under_unreleased_stay_and_come_first(self):
        self.cl.write_text(HEAD + "### Added\n- Hand-written (#5)\n\n### Fixed\n- Hand fix (#6)\n\n" + OLD)
        self.frag("30-x.md", "### Added\n- From a fragment (#30)\n### Fixed\n- Fragment fix (#30)\n")
        self.assertEqual(self.assemble(), HEAD + "### Added\n- Hand-written (#5)\n- From a fragment (#30)\n\n"
                         "### Fixed\n- Hand fix (#6)\n- Fragment fix (#30)\n\n" + OLD)

    def test_a_missing_heading_is_created_in_its_place(self):
        self.cl.write_text(HEAD + "### Added\n- A (#1)\n\n### Fixed\n- F (#2)\n\n" + OLD)
        self.frag("40-c.md", "### Changed\n- C (#40)\n")
        self.frag("41-s.md", "### Security\n- S (#41)\n")
        self.assertEqual(self.assemble(), HEAD + "### Added\n- A (#1)\n\n### Changed\n- C (#40)\n\n### Fixed\n- F (#2)\n\n"
                         "### Security\n- S (#41)\n\n" + OLD)

    def test_running_twice_changes_nothing_the_second_time(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("50-a.md", "### Added\n- A (#50)\n")
        first = self.assemble()
        self.assertEqual(self.fragments_left(), ["README.md"])
        self.assertEqual(self.assemble(), first)

    def test_no_fragments_leaves_the_file_byte_for_byte(self):
        odd = HEAD + "### Added\n- A\n\n\n" + OLD  # even an odd blank line stays when there's nothing to add
        self.cl.write_text(odd)
        self.assertEqual(self.assemble(), odd)

    def test_fragments_go_in_pr_number_order_not_name_order(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("100-z.md", "### Fixed\n- Hundred (#100)\n")
        self.frag("99-z.md", "### Fixed\n- Ninety-nine (#99)\n")
        self.frag("9-z.md", "### Fixed\n- Nine (#9)\n")
        self.assertIn("### Fixed\n- Nine (#9)\n- Ninety-nine (#99)\n- Hundred (#100)\n", self.assemble())

    def test_a_wrapped_bullet_becomes_one_line(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("60-w.md", "### Changed\n- A long line\n  that wraps\n  twice (#60)\n- Short (#60)\n")
        self.assertIn("### Changed\n- A long line that wraps twice (#60)\n- Short (#60)\n\n## [Mac", self.assemble())

    def test_unreleased_as_the_last_section_keeps_one_final_newline(self):
        self.cl.write_text(HEAD)
        self.frag("70-a.md", "### Added\n- A (#70)\n")
        self.assertEqual(self.assemble(), HEAD + "### Added\n- A (#70)\n")

    def test_preview_prints_the_section_and_touches_nothing(self):
        self.cl.write_text(HEAD + "### Fixed\n- Old (#1)\n\n" + OLD)
        self.frag("80-a.md", "### Fixed\n- New (#80)\n")
        code, out, _ = run("--preview", "--changelog", str(self.cl), "--dir", str(self.dir))
        self.assertEqual(code, 0)
        self.assertEqual(out, "## Unreleased\n\n### Fixed\n- Old (#1)\n- New (#80)\n")
        self.assertEqual(self.cl.read_text(), HEAD + "### Fixed\n- Old (#1)\n\n" + OLD)
        self.assertEqual(self.fragments_left(), ["80-a.md", "README.md"])

    def test_a_bad_fragment_stops_assemble_before_anything_changes(self):
        self.cl.write_text(HEAD + OLD)
        self.frag("90-good.md", "### Fixed\n- Good (#90)\n")
        self.frag("91-bad.md", "### Notes\n- Bad\n")
        code, _, err = run("--assemble", "--changelog", str(self.cl), "--dir", str(self.dir))
        self.assertEqual(code, 1)
        self.assertIn("91-bad.md:1: unknown heading", err)
        self.assertEqual(self.cl.read_text(), HEAD + OLD)
        self.assertEqual(self.fragments_left(), ["90-good.md", "91-bad.md", "README.md"])

    def test_no_unreleased_heading_is_an_error(self):
        self.cl.write_text("# Changelog\n\n" + OLD)
        self.frag("95-a.md", "### Fixed\n- A (#95)\n")
        code, _, err = run("--assemble", "--changelog", str(self.cl), "--dir", str(self.dir))
        self.assertEqual(code, 1)
        self.assertIn("no \"## Unreleased\" heading", err)


class Check(Tmp):
    def check(self):
        return run("--check", "--dir", str(self.dir))

    def bad(self, name, text, want):
        self.frag(name, text)
        code, _, err = self.check()
        self.assertEqual(code, 1, f"{name} should fail")
        self.assertIn(want, err)

    def test_only_the_readme_passes(self):
        code, out, _ = self.check()
        self.assertEqual(code, 0)
        self.assertIn("0 fragment(s)", out)

    def test_a_missing_dir_passes(self):
        code, _, _ = run("--check", "--dir", str(self.root / "nope"))
        self.assertEqual(code, 0)

    def test_good_fragments_pass(self):
        self.frag("1-a.md", "### Added\n- A (#1)\n\n### Fixed\n- F\n  wrapped (#1)\n")
        code, out, _ = self.check()
        self.assertEqual(code, 0)
        self.assertIn("1 fragment(s), 2 bullet(s)", out)

    def test_file_name(self):
        for name in ("a-1.md", "12.md", "12-Upper.md", "12-under_score.md", "12-x.txt", "12-.md"):
            with self.subTest(name=name):
                self.reset()
                self.bad(name, "### Fixed\n- F\n", "isn't a fragment")

    def test_unknown_heading(self):
        self.bad("1-a.md", "### Fixed\n- F\n### Improved\n- I\n", "1-a.md:3: unknown heading \"### Improved\"")

    def test_bullet_before_a_heading(self):
        self.bad("1-a.md", "- F\n", "1-a.md:1: bullet before any ### heading")

    def test_empty_file(self):
        self.bad("1-a.md", "\n\n", "1-a.md:1: empty fragment")

    def test_heading_with_no_bullets(self):
        self.bad("1-a.md", "### Added\n### Fixed\n- F\n", "1-a.md:1: \"### Added\" has no bullets")
        self.reset()
        self.bad("1-a.md", "### Fixed\n- F\n\n### Added\n", "1-a.md:4: \"### Added\" has no bullets")

    def test_other_text(self):
        for text, line in (("# Title\n### Fixed\n- F\n", 1), ("### Fixed\n- F\nProse here\n", 3),
                           ("### Fixed\n* F\n", 2), ("## Unreleased\n### Fixed\n- F\n", 1),
                           ("#### Fixed\n- F\n", 1)):
            with self.subTest(text=text):
                self.reset()
                self.bad("1-a.md", text, f"1-a.md:{line}: only")

    def test_wrapped_line_after_a_blank(self):
        self.bad("1-a.md", "### Fixed\n- F\n\n  more\n", "1-a.md:4: a wrapped bullet line must follow")

    def test_empty_bullet_and_repeated_heading(self):
        self.bad("1-a.md", "### Fixed\n- \n", "1-a.md:2: empty bullet")
        self.reset()
        self.bad("1-a.md", "### Fixed\n- F\n### Fixed\n- G\n", "1-a.md:3: \"### Fixed\" appears twice")

    def test_a_subdirectory_is_refused(self):
        (self.dir / "12-dir.md").mkdir()
        code, _, err = self.check()
        self.assertEqual(code, 1)
        self.assertIn("a directory", err)


class SameTextAsByHand(Tmp):
    """The proof: fragments give CHANGELOG.md the text hand-written bullets would."""

    def real(self):
        return (REPO / "CHANGELOG.md").read_text()

    def test_0123_section_rebuilt_from_one_fragment_per_bullet(self):
        text = self.real()
        m = re.search(r"^## \[Mac 0\.12\.3\] - [0-9-]+\n\n.*?\n\n(### .*?)\n(?=## \[Mac )", text, re.S | re.M)
        self.assertIsNotNone(m, "0.12.3's entry not found in CHANGELOG.md")
        want = m[1]
        heading, n = None, 0
        for line in want.splitlines():
            if line.startswith("### "):
                heading = line
            elif line.startswith("- "):
                n += 1
                # One fragment per bullet, numbered in the entry's order (0.12.3's order came from the release kit's
                # scope list, so the numbers stand in for the merge order a hand-edited Unreleased would have).
                self.frag(f"{n}-bullet.md", f"{heading}\n{line}\n")
        self.assertEqual(n, 14)
        self.cl.write_text(HEAD + OLD)
        got = self.assemble()
        self.assertEqual(got, HEAD + want + "\n" + OLD)
        self.assertEqual(self.fragments_left(), ["README.md"])

    def test_0123_bullets_under_their_real_pr_numbers_keep_every_line(self):
        # With the real PR numbers the same lines land under the same headings, in PR-number order.
        text = self.real()
        m = re.search(r"^## \[Mac 0\.12\.3\] - [0-9-]+\n\n.*?\n\n(### .*?)\n(?=## \[Mac )", text, re.S | re.M)
        want, heading = {}, None
        for line in m[1].splitlines():
            if line.startswith("### "):
                heading = line[4:]
            elif line.startswith("- "):
                pr = int(re.search(r"\(#(\d+)", line)[1])
                want.setdefault(heading, []).append((pr, line))
                self.frag(f"{pr}-real.md", f"### {heading}\n{line}\n")
        self.cl.write_text(HEAD + OLD)
        got = cf.section(self.assemble())
        expect = "## Unreleased\n"
        for h in cf.ORDER:
            if h in want:
                expect += f"\n### {h}\n" + "".join(l + "\n" for _, l in sorted(want[h]))
        self.assertEqual(got, expect)

    def test_two_fixed_fragments_on_mains_changelog_match_hand_written_bullets(self):
        text = self.real()
        a = "- Fragment one fixes a thing (#9001)"
        b = "- Fragment two fixes another thing (#9002)"
        self.cl.write_text(text)
        self.frag("9001-one.md", f"### Fixed\n{a}\n")
        self.frag("9002-two.md", f"### Fixed\n{b}\n")
        got = self.assemble()
        # By hand: each PR adds its bullet under ## Unreleased's ### Fixed (made after the last heading there, in
        # Keep a Changelog order, when Unreleased has none).
        lines = text.split("\n")
        start, end = cf.unreleased_span(lines)
        body = lines[start + 1:end]
        while body and not body[-1].strip():
            body.pop()
        if "### Fixed" in body:
            i = body.index("### Fixed") + 1
            while i < len(body) and body[i].startswith("- "):
                i += 1
            body[i:i] = [a, b]
        else:
            later = [j for j, l in enumerate(body) if l == "### Security"]
            at = later[0] if later else len(body)
            body[at:at] = ([""] if body and at == len(body) else []) + ["### Fixed", a, b] + ([""] if later else [])
        if body and body[0].strip():
            body.insert(0, "")
        by_hand = "\n".join(lines[:start + 1] + (body or [""]) + [""] + lines[end:])
        self.assertEqual(got, by_hand)
        # Everything from the first released entry on is untouched.
        i = text.index("## [Mac ")
        self.assertEqual(got[got.index("## [Mac "):], text[i:])


if __name__ == "__main__":
    unittest.main()
