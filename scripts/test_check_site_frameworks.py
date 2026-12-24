"""frameworks-docs-page: check_site.check_frameworks on docs/frameworks.html. The real page passes, and a page that
drifts from packs/methods/<id>/ (an old version, a missing or extra step, another role, a wrong stop or folder) is
caught."""
import shutil
import tempfile
import unittest
from pathlib import Path

import check_site

PAGE = Path(__file__).resolve().parent.parent / "site/docs/frameworks.html"


class CheckFrameworks(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        (self.tmp / "docs").mkdir()
        shutil.copy(PAGE, self.tmp / "docs")
        self.old = check_site.OUT
        check_site.OUT = self.tmp

    def tearDown(self):
        check_site.OUT = self.old
        shutil.rmtree(self.tmp)

    def errors_after(self, old="", new=""):
        page = self.tmp / "docs/frameworks.html"
        text = page.read_text()
        self.assertIn(old, text)
        page.write_text(text.replace(old, new, 1))
        errors = []
        check_site.check_frameworks(errors)
        return errors

    def test_real_page_passes(self):
        self.assertEqual(self.errors_after(), [])

    def test_old_version(self):
        self.assertTrue(any("v7.2.1" in e for e in self.errors_after("v7.2.1", "v7.1.0")))

    def test_missing_step(self):
        self.assertEqual(len(self.errors_after("Explore → ", "")), 1)

    def test_extra_step(self):
        self.assertEqual(len(self.errors_after("Code review → Finish", "Code review → Finish → Archive")), 1)

    def test_other_role(self):
        self.assertTrue(any("Spec writer: Specify, Clarify." in e for e in self.errors_after("Spec writer: Specify, Clarify.", "Spec writer: Specify.")))

    def test_missing_framework(self):
        self.assertEqual(self.errors_after('<h2 id="openspec">', '<h2 id="other">'), ["docs/frameworks.html: no section for OpenSpec"])

    def assert_one(self, errors, *words):
        self.assertEqual(len(errors), 1, errors)
        for w in words:
            self.assertIn(w, errors[0])

    def test_wrong_stops_row(self):
        for old, new, want in [
            ("<td>Propose</td>", "<td>Explore</td>", "OpenSpec | Propose | Explore, Propose, Verify"),
            ("<td>Brainstorm, Plan</td>", "<td>Brainstorm, Plan, Finish</td>", "Superpowers | Plan | Brainstorm, Plan"),
            ("Analyze, or Plan with fewer steps", "Analyze", "Spec Kit | Analyze, or Plan with fewer steps | "),
        ]:
            with self.subTest(new=new):
                self.assert_one(self.errors_after(old, new), "stops table", want)
                shutil.copy(PAGE, self.tmp / "docs")

    def test_missing_or_made_up_stops_row(self):
        self.assert_one(self.errors_after("<tr><td>kwant default</td><td>Plan</td><td>Plan</td></tr>", ""), "kwant default | Plan | Plan", "no row")
        shutil.copy(PAGE, self.tmp / "docs")
        row = "<tr><td>Superpowers</td><td>Plan</td>"
        self.assert_one(self.errors_after(row, "<tr><td>Waterfall</td><td>Plan</td><td>Plan</td></tr>" + row), "Waterfall", "not a Framework")

    def test_wrong_folder(self):
        errors = self.errors_after("<code>_bmad-output/</code>", "<code>_bmad/</code>")
        self.assertEqual(len(errors), 2, errors)
        self.assertIn("BMad Method should name the folder _bmad-output/", errors[0])
        self.assertIn("BMad Method names _bmad/", errors[1])

    def test_wrong_folder_inside(self):
        self.assert_one(self.errors_after("<code>openspec/specs/</code>", "<code>openspec/live/</code>"), "OpenSpec names openspec/live/")

    def test_folder_for_a_framework_without_files(self):
        self.assert_one(self.errors_after("none. The plan stays in the chat.", "<code>docs/plans/</code> in your repo."), "kwant default names docs/plans/")

    def test_extra_role(self):
        self.assert_one(self.errors_after("QA: Verify.", "QA: Verify. Architect: Design."), "OpenSpec has an extra role, Architect")

    def test_role_listed_twice(self):
        self.assert_one(self.errors_after("QA: Verify.", "QA: Verify. Lead: Verify."), "OpenSpec has an extra role, Lead")


if __name__ == "__main__":
    unittest.main()
