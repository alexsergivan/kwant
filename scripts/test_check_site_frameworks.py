"""frameworks-docs-page: check_site.check_frameworks on docs/frameworks.html. The real page passes, and a page that
drifts from packs/methods/<id>/method.json (an old version, a missing or extra step, another role) is caught."""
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


if __name__ == "__main__":
    unittest.main()
