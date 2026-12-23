#!/usr/bin/env python3
"""llms-full.txt copies page text and rewrites a ~40 MB download figure to ~50 MB."""
import pathlib
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_site  # noqa: E402


class LlmsFullText(unittest.TestCase):
    def test_download_size_is_rewritten(self):
        html = '<main><p>One ~40 MB download for a server.</p></main>'
        text = build_site.html_to_readable(html, "index.html")
        self.assertIn("~50 MB", text)
        self.assertNotIn("~40 MB", text)
        self.assertNotIn("40 MB", text)

    def test_faq_questions_become_links(self):
        path = build_site.OUT / "faq.html"
        self.assertTrue(path.is_file(), "site/faq.html is missing; run python3 scripts/build_site.py")
        links = build_site.faq_question_links()
        self.assertGreaterEqual(len(links), 26)
        self.assertTrue(any("What is kwant?" in line and "/faq#" in line for line in links))


if __name__ == "__main__":
    unittest.main()
