"""kwant.si sends people to screens by the names the app shows: Apps & accounts (once Accounts) and Needs you (once the
Inbox). The changelog keeps the names of its day. python3 -m unittest discover -s scripts -p 'test_*.py'"""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TAGS = re.compile(r"</?\w+[^>]*>|\*\*")
OLD_NAMES = {
    # "This space → Accounts" or "Space settings → Accounts"
    re.compile(r"(?:this space|space settings)\s*(?:→|›|>|&rarr;|&rsaquo;|&gt;)\s*accounts\b", re.I): "Apps & accounts",
    # The page, not an email inbox or the ready-made Inbox team
    re.compile(r"\b(?:[Tt]he|an) Inbox\b(?! (?:pack|team))"): "Needs you",
}


def old_names(text):
    """(line, what it says, what the app says) for every old screen name in a page source."""
    return [(n, m.group(0), new) for n, line in enumerate(text.splitlines(), 1)
            for old, new in OLD_NAMES.items() for m in old.finditer(TAGS.sub(" ", line))]


class AppNames(unittest.TestCase):
    def test_the_pages_use_the_names_the_app_shows(self):
        pages = [p for p in (ROOT / "site-src").rglob("*") if p.suffix in (".html", ".md") and p.name != "changelog.html"]
        self.assertGreater(len(pages), 40)
        found = [f"{p.relative_to(ROOT)}:{n}: \"{said}\" is \"{new}\" in the app"
                 for p in sorted(pages) + [ROOT / "scripts" / "build_site.py"] for n, said, new in old_names(p.read_text())]
        self.assertEqual(found, [], "\n" + "\n".join(found))

    def test_it_sees_the_old_names_and_leaves_the_rest(self):
        for old in ("<strong>Settings → This space → Accounts</strong>", "**Settings → This space → Accounts**",
                    "under Space settings → Accounts (", "This space → <strong>Accounts</strong>", "The Inbox keeps questions",
                    "<h3>The Inbox</h3><p>Every question"):
            self.assertEqual(len(old_names(old)), 1, old)
        for fine in ("Settings → This space → Apps &amp; accounts", 'See <a href="accounts.html">Accounts &amp; profiles</a>',
                     "ready-made Inbox, Sales and Coding teams", "The Inbox pack sorts it", "It lands in your inbox"):
            self.assertEqual(old_names(fine), [], fine)


if __name__ == "__main__":
    unittest.main()
