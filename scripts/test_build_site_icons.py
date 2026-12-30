"""kwant.si's pixel icons: the "What's new" ones come from the app's own file, with softer pixels where it has them."""
import unittest

import build_site as site


class PixelIcons(unittest.TestCase):
    def test_soft_pixels_get_their_own_class(self):
        self.assertIn('<rect x="0" y="0" width="2" height="1"/><rect class="soft" x="2" y="0" width="1" height="1"/>',
                      site.px_icon(["##o", "..."]))

    def test_an_icon_without_soft_pixels_is_drawn_as_before(self):
        self.assertEqual(
            site.px_icon(["#.#", ".##"]),
            '<svg class="pi" viewBox="0 0 3 2" shape-rendering="crispEdges" fill="currentColor" aria-hidden="true">'
            '<rect x="0" y="0" width="1" height="1"/><rect x="2" y="0" width="1" height="1"/>'
            '<rect x="1" y="1" width="2" height="1"/></svg>')

    def test_every_whats_new_icon_works_in_a_page(self):
        names = [n for n in site.IC if n.startswith("wn-")]
        self.assertEqual(len(names), 14)
        for name in names:
            self.assertEqual(site.expand("{{icon:%s}}" % name, ""), site.px_icon(site.IC[name]))

    def test_a_release_date_is_part_of_the_kicker(self):
        # `.section-head p:not(.kicker)` would draw it at 18 px.
        self.assertIn('<p class="kicker rel-kick">', site.release_kickers('<p class="kicker">New in 0.12.34</p>'))


if __name__ == "__main__":
    unittest.main()
