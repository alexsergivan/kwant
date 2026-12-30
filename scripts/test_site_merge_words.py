"""The website says when a bot may merge: "unless you allow it" wherever it retells the Coding pack's merge rule, and the
pack's own words where it quotes them. python3 -m unittest discover -s scripts -p 'test_*.py'"""
import unittest

import build_site
import site_packs

RULE = "Merges, pushes to main or tags a release. You merge."
SITE = "erges, pushes to main or tags a release unless you allow it."


class MergeWords(unittest.TestCase):
    def setUp(self):
        self.site = site_packs.Site(build_site)
        self.coding = self.site.packs["coding"]

    def test_the_pack_still_has_the_rule_the_site_rewords(self):
        self.assertEqual(self.coding["never"][0], RULE)

    def test_the_cards_name_the_exception(self):
        for card in (self.site.card("", self.coding), build_site.pack_card("", "coding")):
            self.assertIn("m" + SITE, card)
            self.assertNotIn("You merge.</p>", card.split('class="never"')[1])

    def test_the_faq_keeps_its_question_and_names_the_exception(self):
        faq = self.site.faq(self.coding)
        self.assertIn("Does it merge or push on its own?", faq)
        self.assertIn("No. It never m" + SITE, faq)

    def test_other_packs_rules_are_not_reworded(self):
        for pid, p in self.site.packs.items():
            if pid != "coding":
                for rule in p.get("never", []):
                    self.assertEqual(build_site.merge_unless_allowed(rule), rule)

    def test_a_pack_page_quotes_its_rules_and_promises_nothing_about_them(self):
        for pid, p in self.site.packs.items():
            if p.get("never"):
                page = self.site.pack_body("", p)
                self.assertIn('<p class="safe-say">Word for word from the pack\'s rules.</p>', page, pid)

    def test_the_developers_intro_and_llms_txt_name_the_exception(self):
        lede = build_site.PERSONAS["developers"]["lede"]
        self.assertTrue(lede.endswith("Dev mode watches each team’s repo, and nothing reaches main unless you allow it."), lede)
        self.assertIn("and a production floor where pushes to main, deploys and destructive data commands ask first, unless you "
                      "pressed Always allow for that kind of step.", " ".join(build_site.LLMS_INTRO.split()))


if __name__ == "__main__":
    unittest.main()
