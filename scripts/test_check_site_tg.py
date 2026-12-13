"""pocket-telegram: check_site.check_tg on kwant.si/tg/ (the Telegram launcher). The real site passes, and each way
the launcher could go wrong (no /tg/* block, a missing detach, the block before /*, a beacon, indexable, in the
sitemap, an inline script, a script from elsewhere) is caught."""
import shutil
import tempfile
import unittest
from pathlib import Path

import check_site

SITE = Path(__file__).resolve().parent.parent / "site"


class CheckTg(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        shutil.copytree(SITE / "tg", self.tmp / "tg")
        shutil.copy(SITE / "_headers", self.tmp / "_headers")
        self.old = check_site.OUT
        check_site.OUT = self.tmp

    def tearDown(self):
        check_site.OUT = self.old
        shutil.rmtree(self.tmp)

    def run_check(self, sitemap=()):
        errors = []
        check_site.check_tg(errors, {u: "2026-12-10" for u in sitemap})
        return errors

    def edit(self, name, old, new):
        p = self.tmp / name
        text = p.read_text()
        self.assertIn(old, text)
        p.write_text(text.replace(old, new, 1))

    def test_real_site_passes(self):
        self.assertEqual(self.run_check(["https://kwant.si/"]), [])

    def test_headers_block(self):
        self.assertIn("Content-Security-Policy: default-src 'self'; frame-src https:; frame-ancestors https://web.telegram.org", check_site.tg_headers((SITE / "_headers").read_text()))

    def test_missing_detach(self):
        self.edit("_headers", "  ! X-Frame-Options\n", "")
        self.assertTrue(any("! X-Frame-Options" in e for e in self.run_check()))

    def test_block_before_star(self):
        text = (self.tmp / "_headers").read_text()
        start = text.index("/tg/*")
        end = text.index("\n\n", start) + 2
        block = text[start:end]
        (self.tmp / "_headers").write_text(block + text[:start] + text[end:])
        self.assertTrue(any("comes before /*" in e for e in self.run_check()))

    def test_no_block(self):
        self.edit("_headers", "/tg/*", "/tgx/*")
        self.assertTrue(any("no /tg/* block" in e for e in self.run_check()))

    def test_beacon(self):
        self.edit("tg/index.html", "</body>", '<script defer src="https://static.cloudflareinsights.com/beacon.min.js" id="cf-beacon"></script></body>')
        self.assertTrue(any("beacon" in e for e in self.run_check()))

    def test_indexable(self):
        self.edit("tg/index.html", 'content="noindex, nofollow"', 'content="index"')
        self.assertTrue(any("noindex" in e for e in self.run_check()))

    def test_in_sitemap(self):
        self.assertTrue(any("sitemap" in e for e in self.run_check(["https://kwant.si/tg/"])))

    def test_inline_script(self):
        self.edit("tg/index.html", "</body>", "<script>alert(1)</script></body>")
        self.assertTrue(any("inline" in e or "not from /tg/" in e for e in self.run_check()))

    def test_foreign_script(self):
        self.edit("tg/index.html", 'src="/tg/launch.js"', 'src="https://example.com/x.js"')
        self.assertTrue(any("not from /tg/" in e for e in self.run_check()))


if __name__ == "__main__":
    unittest.main()
