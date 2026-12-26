"""site-screens-refresh: check_site.picture_age_warnings names app pictures on evergreen pages that nobody has re-shot
in 30 days, leaves the changelog and blog alone, and says so when the clone is too shallow to know."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import check_site

DAY = 86400
NOW = 1_800_000_000


class PictureAge(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.repo = self.tmp / "repo"
        (self.repo / "site" / "blog").mkdir(parents=True)
        (self.repo / "site" / "assets" / "media").mkdir(parents=True)
        self.git("init", "-q")

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def git(self, *args, when=NOW):
        env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.com", GIT_COMMITTER_NAME="t",
                   GIT_COMMITTER_EMAIL="t@example.com", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull,
                   GIT_COMMITTER_DATE=f"{when} +0000", GIT_AUTHOR_DATE=f"{when} +0000")
        subprocess.run(["git", "-C", str(self.repo), *args], env=env, check=True, capture_output=True)

    def commit(self, days_ago, *media, content="x"):
        for name in media:
            (self.repo / "site" / "assets" / "media" / name).write_text(f"{content} {name}")
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "c", when=NOW - days_ago * DAY)

    def page(self, rel, *media):
        html = "".join(f'<img src="assets/media/{m}?v=1">' for m in media)
        (self.repo / "site" / rel).write_text(html)

    def test_names_only_old_evergreen_pictures(self):
        self.page("docs.html", "old-1440.webp", "fresh-1440.webp", "clip-a.mp4", "clip-a-poster.webp",
                  "open-anyway-phone-390.webp")
        self.page("changelog.html", "then-1440.webp")
        self.page("blog/post.html", "post-1440.webp")
        self.commit(45, "old-1440.webp", "fresh-1440.webp", "clip-a.mp4", "clip-a-poster.webp", "then-1440.webp",
                    "post-1440.webp", "open-anyway-phone-390.webp")
        self.commit(2, "fresh-1440.webp", "clip-a-poster.webp", content="new")
        self.assertEqual(check_site.picture_age_warnings(self.repo, now=NOW),
                         ["1 of 3 pictures on evergreen pages are over 30 days old: old (45d)"])

    def test_nothing_old_says_nothing(self):
        self.page("docs.html", "a-1440.webp")
        self.commit(30, "a-1440.webp")
        self.assertEqual(check_site.picture_age_warnings(self.repo, now=NOW), [])

    def test_shallow_clone_is_not_called_fresh(self):
        self.page("docs.html", "a-1440.webp")
        self.commit(45, "a-1440.webp")
        self.commit(1)
        clone = self.tmp / "shallow"
        subprocess.run(["git", "clone", "-q", "--depth", "1", self.repo.as_uri(), str(clone)], check=True)
        self.assertEqual(check_site.picture_age_warnings(clone, now=NOW),
                         ["picture age not checked: this is a shallow clone"])


if __name__ == "__main__":
    unittest.main()
