#!/usr/bin/env python3
"""llms-full.txt copies page text, keeps words apart and rewrites a ~40 MB download figure to ~50 MB."""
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

    def test_cells_and_card_labels_stay_apart(self):
        html = ('<main><table><tr><th>Topic</th><th>kwant</th></tr>\n<tr><th scope="row">Price</th><td>Free</td></tr></table>'
                '<ul><li><a href="/packs/sales"><b>Sales</b><span>Finds leads.</span></a></li>'
                '<li><h3>On your phone</h3><p>Add it.</p></li></ul></main>')
        text = build_site.html_to_readable(html, "index.html")
        self.assertIn("Topic | kwant", text)
        self.assertIn("Price | Free", text)
        self.assertIn("- [Sales Finds leads.](https://kwant.si/packs/sales)", text)
        self.assertIn("### On your phone", text)
        self.assertNotIn("-", [line.strip() for line in text.splitlines()])

    def test_label_pairs_and_step_numbers_stay_apart(self):
        html = ('<main><dl><div><dt>Memory</dt><dd>The lighter one</dd></div></dl>'
                '<h2><span class="n">1</span>Your computer</h2><p>Plain <span>words</span>, then more.</p>'
                '<a href="install.html"><small>Next</small>Install &amp; run</a></main>')
        text = build_site.html_to_readable(html, "docs/quickstart.html")
        self.assertIn("Memory: The lighter one", text)
        self.assertIn("## 1 Your computer", text)
        self.assertIn("Plain words, then more.", text)
        self.assertIn("[Next Install & run](https://kwant.si/docs/install)", text)

    def test_copy_button_stays_out_of_commands(self):
        html = '<main><div class="cmd"><code>make run</code><button type="button">copy</button></div></main>'
        self.assertEqual(build_site.html_to_readable(html, "deploy.html").strip(), "make run")

    def test_faq_questions_become_links(self):
        path = build_site.OUT / "faq.html"
        self.assertTrue(path.is_file(), "site/faq.html is missing; run python3 scripts/build_site.py")
        links = build_site.faq_question_links()
        self.assertGreaterEqual(len(links), 26)
        self.assertTrue(any("What is kwant?" in line and "/faq#" in line for line in links))

    def test_wikidata_is_in_same_as_and_llms(self):
        wikidata = "https://www.wikidata.org/wiki/Q142910925"
        self.assertIn(wikidata, build_site.SAME_AS)
        self.assertIn(build_site.GITHUB, build_site.SAME_AS)
        self.assertIn(build_site.X_ACCOUNT, build_site.SAME_AS)
        self.assertIn(wikidata, build_site.LLMS_INTRO)
        llms = (build_site.OUT / "llms.txt").read_text()
        full = (build_site.OUT / "llms-full.txt").read_text()
        home = (build_site.OUT / "index.html").read_text()
        self.assertIn(wikidata, llms)
        self.assertIn(wikidata, full)
        self.assertGreaterEqual(home.count(wikidata), 2)


if __name__ == "__main__":
    unittest.main()
