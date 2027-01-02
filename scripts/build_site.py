#!/usr/bin/env python3
"""Builds the static kwant website in site/ from the page sources in site-src/.

The output is committed, so serving or deploying site/ needs no build step.
Run `python3 scripts/build_site.py` after editing anything in site-src/.

Each page source starts with a header block of `key: value` lines, then `---`, then HTML.
Keys: title, description, path (output path under site/), nav (docs nav id, docs pages only),
active (header link to mark current on non-docs pages), faq (yes: FAQPage JSON-LD from the page's
<section class="faq">, each <h3> question and the <p> after it), and card, card_title, card_art for the
social card (see scripts/build_og.py).
Shortcodes in the HTML:
  {{root}}                                relative path back to site/
  {{shot:NAME|ALT|SIZES}}                 a zoomable responsive screenshot (desktop-* or phone-*); desktop ones not in
                                          CLOSEUPS get class="app", the window bar in site.css
  {{video:NAME|LABEL}}                    a muted looping demo clip; site.js sets its poster near the screen, <noscript> has it (class="app", window bar too)
  {{install:ID}}                          the install command box with macOS/Linux and Docker tabs
  {{CONTACT_EMAIL}}                       the contact address, from OPERATOR below (marked placeholder while empty)
  {{avatar:ROLE}}                         a kwant app avatar (the same CRT-framed creature the app draws)
  {{char:ROLE}}                           the same creature without its frame (hero and footer crew)
  {{releases}}                            the release line under the hero: latest Mac version and date, release count
                                          since the first one, licence (from CHANGELOG.md, see release_line)
  {{windows_exe}}                         the latest release's Windows (beta) installer URL (from CHANGELOG.md, see
                                          windows_installer); its file name carries the version, so it can't use
                                          releases/latest/download like the .dmg

Every local asset URL in the pages and in site.css gets a `?v=<content hash>` query, so a deploy never pairs new HTML
with a browser's cached old CSS, JS, fonts or images.

Pages also get their social tags (Open Graph, Twitter), JSON-LD structured data and a sitemap with lastmod dates.
The build also writes llms.txt (https://llmstxt.org): a short summary of kwant for AI assistants, listing every page with
its title and description, so new pages show up there without extra work. llms-full.txt is the same intro plus the
readable text of the main pages (home, features, FAQ, alternatives, install, deploy, docs index and comparison pages).
Each page's og:image is its own card from scripts/build_og.py (site/assets/og/), so run that first when titles or cards change.
lastmod and the docs' dateModified come from the last git commit that changed the page body (today if it's uncommitted).

The blog: each post is a Markdown file in site-src/blog/ (see BLOG_HELP below for its header keys and what the Markdown
supports). Posts become blog/<file name>.html, with BlogPosting JSON-LD, a reading time and related posts; the build also
writes blog/index.html and the RSS feed blog/feed.xml, and adds the posts to the sitemap and llms.txt. A post with
`draft: yes` is left out of everything; `python3 scripts/build_site.py --drafts` builds drafts too, for a local preview
only (never commit that build). The Blog link in the header and footer appears once one post is published.

It also writes the favicons (favicon.svg, favicon-32.png, apple-touch-icon.png, favicon.ico) from LOGO_RECTS,
so the tab icon is always the header logo.
"""
import datetime
import hashlib
import html
import json
import os
import pathlib
import posixpath
import re
import shutil
import struct
import subprocess
import sys
import urllib.request
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "site-src"
MEDIA = ROOT / "site" / "assets" / "media"
OUT = ROOT / "site"
SITE_URL = "https://kwant.si"
GITHUB = "https://github.com/alexsergivan/kwant"
# How to reach whoever runs kwant.si, for the privacy policy and terms ({{CONTACT_EMAIL}} in the page sources).
# An empty value leaves the marked placeholder in the page, and check_site.py fails until it is filled in.
OPERATOR = {
    "CONTACT_EMAIL": "contact@kwant.si",
}

# Cloudflare Web Analytics: counts page views without cookies, local storage or fingerprinting. The token is the kwant.si
# site in Cloudflare (automatic install is off there). site/_headers allows its two hosts in script-src and connect-src.
# The page only carries the token; site.js adds the beacon script after the first paint, so it never competes with the
# page's own files.
CF_ANALYTICS = '<script type="application/json" id="cf-beacon">{"token": "7f6ed395033a43eea3885ad0943890c2"}</script>'


# On the home page every lazy image waits for site.js, which loads it when it comes within 600 px of the screen. Native
# lazy loading starts them at the first layout, before the first paint, where on a phone they compete with the hero
# poster (the LCP image). Until then the image shows an empty picture of the same size; <noscript> keeps the real one.
LAZY_IMG = re.compile(r'<img\b[^>]*\bloading="lazy"[^>]*>')


def defer_images(page_html):
    def one(m):
        tag = m[0]
        before = m.string[:m.start()]
        if before.rfind("<picture") > before.rfind("</picture>"):
            return tag  # a <picture> picks its own source; leave it to the browser's lazy loading
        w, h = re.search(r'\bwidth="(\d+)"', tag)[1], re.search(r'\bheight="(\d+)"', tag)[1]
        empty = f"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}'/%3E"
        lazy = re.sub(r'\ssrc="', f' src="{empty}" data-src="', tag, count=1).replace(' srcset="', ' data-srcset="', 1)
        return f"{lazy}<noscript>{tag}</noscript>"
    return LAZY_IMG.sub(one, page_html)


DOC_GROUPS = [
    ("Get started", [("quickstart", "Quickstart"), ("install", "Install & run"), ("phone", "On your phone")]),
    ("Using kwant", [
        ("spaces", "Spaces"),
        ("bots-and-teams", "Bots & teams"),
        ("accounts", "Accounts & profiles"),
        ("models", "Models & routing"),
        ("approvals", "Approvals & passwords"),
        ("agents-in-vm", "Run Claude in the VM"),
        ("flight-school", "Flight School"),
        ("smart-results", "Smart Results"),
        ("dev-mode", "Dev mode"),
        ("frameworks", "Frameworks"),
    ]),
    ("Works on its own", [
        ("mission-board", "Mission board"),
        ("goals", "Goals"),
        ("idea-jar", "Idea jar"),
        ("routines", "Routines & bot actions"),
        ("memory-skills", "Memory, skills & search"),
        ("lessons", "Lessons"),
        ("truth-ledger", "Truth Ledger"),
        ("loose-ends", "Loose ends & letters"),
        ("parallel-universe", "Parallel Universe"),
    ]),
    ("Connect", [("mcp", "MCP tools"), ("home-assistant", "Home Assistant"), ("agents-connect", "Coding agents"), ("telegram", "Telegram"), ("browser", "Browser"),
                 ("browser-proxy", "Browser proxy")]),
]
DOCS = [d for _, items in DOC_GROUPS for d in items]

# The mark is the kwant app's antenna bot, the same 8-bit creature the bots use as avatars.
LOGO_RECTS = [
    (10, 4, 1, 1, "#1d1147"), (10, 1, 2, 2, "#ddd5ff"), (4, 5, 8, 1, "#fff"), (3, 6, 10, 1, "#fff"), (2, 7, 12, 7, "#fff"),
    (3, 14, 10, 1, "#fff"), (4, 15, 8, 1, "#ddd5ff"), (13, 7, 1, 7, "#ddd5ff"), (5, 8, 2, 3, "#1d1147"), (9, 8, 2, 3, "#1d1147"),
    (3, 11, 2, 1, "#b8a9fb"), (11, 11, 2, 1, "#b8a9fb"), (6, 12, 1, 1, "#1d1147"), (9, 12, 1, 1, "#1d1147"), (7, 13, 2, 1, "#1d1147"),
    (4, 16, 2, 1, "#ddd5ff"), (10, 16, 2, 1, "#ddd5ff"),
]
LOGO = (
    '<svg viewBox="0 0 16 17" width="38" height="38" shape-rendering="crispEdges" aria-hidden="true">'
    + "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{c}"/>' for x, y, w, h, c in LOGO_RECTS)
    + "</svg>"
)
GH_ICON = (
    '<svg viewBox="0 0 16 16" width="17" height="17" fill="currentColor" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 '
    '5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52'
    '-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59'
    '.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82'
    '.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 '
    '.21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>'
)


# ---- App avatars, ported from frontend/src/components/ModernAvatar.tsx (framed, 26-grid) ----
AV_FRAME, AV_PANEL, AV_SCAN, AV_INK, AV_BLUSH = "#4a3f8a", "#15112e", "#0d0a1f", "#1b1033", "#ff6b81"
AV_PALETTES = {
    "yellow": ("#fdc934", "#d98a1f", "#fff0a0", "#5ce1ff"),
    "green": ("#3ccf6e", "#1f8f4c", "#a8f5bf", "#c6ff6b"),
    "cyan": ("#5ce1ff", "#2a92c9", "#d2f7ff", "#ff6b81"),
    "violet": ("#a98bff", "#6d4fd6", "#e1d6ff", "#ffd23f"),
    "blue": ("#6d9bff", "#3c5fcf", "#cddcff", "#ff7eb6"),
    "coral": ("#ff8a7a", "#cf5446", "#ffd6cf", "#6d4fd6"),
    "red": ("#ff6b6b", "#c43c4c", "#ffc9c9", "#5ce1ff"),
    "mint": ("#9be564", "#5e9e33", "#e2ffc7", "#ffe066"),
}
AV_ROLES = {
    "brand": ("yellow", "antenna"), "user": ("blue", "ears"), "architect": ("violet", "horns"),
    "tech_lead": ("cyan", "visor"), "devops": ("green", "spikes"), "designer": ("coral", "beret"),
    "qa": ("red", "goggles"), "research": ("mint", "bulb"),
}


def avatar_rects(role):
    pal, acc = AV_ROLES[role]
    body, shade, light, accent = AV_PALETTES[pal]
    head = {
        "antenna": [(15, 6, 1, 1, AV_INK), (15, 3, 2, 2, accent), (15, 3, 1, 1, "#ffffff")],
        "spikes": [(10, 5, 1, 2, body), (13, 4, 1, 3, body), (16, 5, 1, 2, body), (6, 10, 1, 1, shade), (6, 13, 1, 1, shade),
                   (19, 10, 1, 1, shade), (19, 13, 1, 1, shade), (13, 4, 1, 1, light)],
        "ears": [(8, 5, 2, 3, body), (16, 5, 2, 3, shade), (8, 6, 1, 1, AV_BLUSH), (17, 6, 1, 1, AV_BLUSH)],
        "horns": [(8, 5, 1, 2, accent), (9, 6, 1, 1, accent), (17, 5, 1, 2, accent), (16, 6, 1, 1, accent)],
        "visor": [(9, 5, 8, 1, accent), (8, 6, 1, 3, accent), (17, 6, 1, 3, accent), (6, 10, 2, 3, accent), (18, 10, 2, 3, accent)],
        "beret": [(9, 5, 8, 2, accent), (8, 6, 1, 1, accent), (13, 4, 1, 1, accent), (10, 5, 2, 1, "#9a7cff")],
        "bulb": [(12, 2, 2, 1, accent), (11, 3, 4, 2, accent), (12, 3, 1, 1, "#ffffff"), (12, 5, 2, 1, "#8a8aa8"), (12, 6, 2, 1, AV_INK)],
    }.get(acc, [])
    face = {
        "goggles": [(7, 8, 12, 1, AV_INK), (9, 7, 3, 2, accent), (14, 7, 3, 2, accent), (9, 7, 1, 1, "#ffffff"), (14, 7, 1, 1, "#ffffff")],
    }.get(acc, [])
    return [(7, 20, 12, 1, "#261d4a")] + head + [
        (9, 7, 8, 1, body), (8, 8, 10, 1, body), (7, 9, 12, 7, body), (8, 16, 10, 1, body), (9, 17, 8, 1, shade),
        (18, 9, 1, 7, shade), (17, 16, 1, 1, shade), (7, 15, 1, 1, shade), (8, 16, 1, 1, shade), (10, 8, 2, 1, light), (9, 9, 1, 1, light),
        (10, 10, 2, 3, AV_INK), (14, 10, 2, 3, AV_INK), (10, 10, 1, 1, "#f5f2ff"), (14, 10, 1, 1, "#f5f2ff"),
        (8, 13, 2, 1, AV_BLUSH), (16, 13, 2, 1, AV_BLUSH), (11, 14, 1, 1, AV_INK), (14, 14, 1, 1, AV_INK), (12, 15, 2, 1, AV_INK),
        (9, 18, 2, 1, AV_INK), (15, 18, 2, 1, AV_INK),
    ] + face


AV_FRAME_FILL = [(6, 2, 14, 22), (4, 3, 18, 20), (3, 4, 20, 18), (2, 6, 22, 14)]


def avatar(role):
    r = lambda x, y, w, h, c: f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{c}"/>'
    parts = [r(x - 1, y - 1, w + 2, h + 2, AV_FRAME) for x, y, w, h in AV_FRAME_FILL]
    parts += [r(x, y, w, h, AV_PANEL) for x, y, w, h in AV_FRAME_FILL]
    parts += [r(3.5, 4.5 + i, 19, 0.25, AV_SCAN) for i in range(16)]
    parts += [r(*a) for a in avatar_rects(role)]
    return f'<svg class="av" viewBox="0 0 26 26" width="34" height="34" shape-rendering="crispEdges" aria-hidden="true">{"".join(parts)}</svg>'


def char(role):
    """{{char:role}}: the avatar creature alone, no frame or screen (the redesign's hero and footer crew)."""
    rects = "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{c}"/>' for x, y, w, h, c in avatar_rects(role))
    return f'<svg class="char-svg" viewBox="5 1 16 20" shape-rendering="crispEdges" aria-hidden="true">{rects}</svg>'


def px_icon(rows, cls="pi", label=None):
    """A pixel icon from strings of '#', 'o' (softer) and '.', one rect per run, drawn in currentColor."""
    h, w = len(rows), max(len(r) for r in rows)
    soft = 'class="soft" '
    rects = "".join(
        f'<rect {soft if m[0][0] == "o" else ""}x="{m.start()}" y="{y}" width="{m.end() - m.start()}" height="1"/>'
        for y, row in enumerate(rows) for m in re.finditer(r"#+|o+", row)
    )
    aria = f'role="img" aria-label="{label}"' if label else 'aria-hidden="true"'
    return f'<svg class="{cls}" viewBox="0 0 {w} {h}" shape-rendering="crispEdges" fill="currentColor" {aria}>{rects}</svg>'


# Pixel icons (Mira's site redesign, Nov 2026). One string per row, '#' is a filled pixel.
IC = {
    "handoff": [".........", "....#....", "....##...", "#######..", "########.", "#######..", "....##...", "....#....", "........."],
    "shield": [".#######.", ".#######.", ".##...##.", ".##...##.", ".##...##.", "..##.##..", "..##.##..", "...###...", "....#...."],
    "cursor": ["#........", "##.......", "###......", "####.....", "#####....", "######...", "###......", "#..##....", "....##..."],
    "moon": ["...####..", "..##.....", ".##......", ".##......", ".##......", ".##......", "..##...#.", "...#####.", "........."],
    "check": [".........", ".......##", "......##.", ".....##..", "##..##...", ".####....", "..##.....", ".........", "........."],
    "down": ["...##...", "...##...", "...##...", "#..##..#", "##.##.##", ".######.", "..####..", "...##...", "########"],
    "star": ["....#....", "...###...", "#########", ".#######.", "..#####..", "..##.##..", ".##...##.", "........."],
    "heart": [".##.##.", "#######", "#######", ".#####.", "..###..", "...#..."],
    "pause": ["##..##", "##..##", "##..##", "##..##", "##..##", "##..##"],
    "play": ["#.....", "###...", "#####.", "#####.", "###...", "#....."],
    "full": ["###..###", "#......#", "#......#", "........", "........", "#......#", "#......#", "###..###"],
    "arrow": ["....#...", ".....#..", "########", ".....#..", "....#..."],
    "up": ["########", "...##...", "..####..", ".######.", "##.##.##", "#..##..#", "...##...", "...##...", "...##..."],
    "server": ["#########", "#.......#", "#.##..#.#", "#########", "#.......#", "#.##..#.#", "#########", "....#....", "..#####.."],
    "phone": [".#####.", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#..#..#", ".#####."],
    "chev": ["#.....#", "##...##", ".##.##.", "..###..", "...#..."],
    "close": ["#.....#", ".#...#.", "..#.#..", "...#...", "..#.#..", ".#...#.", "#.....#"],
    "menu": ["#########", ".........", ".........", "#########", ".........", ".........", "#########"],
    "cloud": [
        "......####......", "....########....", "...##########...", ".#############..", "#######..#######",
        "######....######", "#####......#####", "#######..#######", "#######..#######", ".######..######.",
    ],
}

# The in-app "What's new" icons, for the "New in" sections: {{icon:wn-keyboard}}.
IC.update({f"wn-{n}": rows for n, rows in json.loads((ROOT / "frontend/src/whatsNewParts.json").read_text())["icons"].items()})

# One-click deploys on Railway: the two published templates from the README (Oleks's Railway workspace). Railway pays
# the template's publisher a share of what deploys of it cost, so every Railway link on the site uses exactly these.
# referralCode is Oleks's Railway referral code (Dashboard → Refer); the README buttons carry the same code.
RAILWAY_KWANT = "https://railway.com/deploy/kwant-1?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant"
RAILWAY_LAYA = "https://railway.com/deploy/kwant-laya?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant"


# The Railway wording, said once (site-v2 plan §2, Oleks Dec 1: "referral deployments to railway should be structured
# better and more visible"). railway() and railway_card() both read these, so every page says exactly the same thing.
# No prices: Railway bills by use and sets its own prices, so the copy links to its pricing page instead.
RAILWAY_PRICING = "https://railway.com/pricing?referralCode=1WRbgr"  # every Railway link carries the referral code
RW_TITLE = "Run kwant on Railway in one click"
RW_SAY = ("Railway sets up kwant, the bots' private browser and a disk for your data, so routines keep going while your "
          "laptop sleeps. It makes your sign-in token too.")
RW_BILL = "Railway bills you directly"  # no trial or setup-time claims (Ada, PR 2a brief)
RW_SUPPORT = ("Deploying with these buttons supports kwant: Railway shares part of what it charges with the project, at no "
              "extra cost to you.")
# The two templates side by side. Every line is from the README's Railway section and its measured image sizes.
RW_OPTIONS = [
    {"key": "kwant", "name": "kwant", "tag": "The simple start", "url": RAILWAY_KWANT, "btn": "Deploy kwant",
     "rows": [("What you get", "kwant, always on, with the bots' private browser, a disk for your data and your sign-in token"),
              ("Who answers", "kwant picks the bot by keyword, with your routing rules"),
              ("Memory", "The lighter one: kwant alone idles at about 77 MB, the browser at about 0.4 GB"),
              ("Setup", "Deploy, copy the sign-in token from Variables, add an API key")]},
    {"key": "laya", "name": "kwant + Laya", "tag": "Smarter routing", "url": RAILWAY_LAYA, "btn": "Deploy kwant + Laya",
     "rows": [("What you get", "Everything in kwant, plus the Laya router"),
              ("Who answers", "Laya picks the model and effort for bots set to auto, and adds its guess when kwant "
                              "picks who answers"),
              ("Memory", "Uses about 2 GB more RAM"),  # the README and docs/install wording
              ("Setup", "The same three steps. Laya's image is bigger (3.2 GB), so the first build takes longer")]},
]


def railway_fine(root):
    return (f'<strong class="rw-bill">{RW_BILL}</strong>: see <a href="{RAILWAY_PRICING}" rel="noopener">Railway\'s pricing</a>. {RW_SUPPORT} '
            f'<a href="{root}docs/install.html#railway">How to sign in</a>')


def railway(uid, root, h="h3"):
    """{{railway:ID}} or {{railway:ID:h2}}: the "run it on Railway" card: what Railway sets up, then kwant and kwant +
    Laya side by side, each with its own deploy button, then who bills you. Its title is an h3 by default; pass h2
    where the card sits right under the page's h1 (docs, /deploy), so headings don't skip. One <h4> per option sits
    under that title, so the options take the next level down."""
    sub = f"h{int(h[1]) + 1}"
    opts = "".join(
        f'<div class="rw-opt rw-{o["key"]} px" aria-labelledby="{uid}-rw-{o["key"]}">'
        + (f'<span class="ink-tag">Start here</span>' if uid == "deploy" and o["key"] == "kwant" else "") +
        f'<p class="rw-tag mono-label">{html.escape(o["tag"])}</p>'
        f'<{sub} class="rw-name" id="{uid}-rw-{o["key"]}">{html.escape(o["name"])}</{sub}>'
        f'<dl>' + "".join(f'<div><dt>{html.escape(k)}</dt><dd>{html.escape(v)}</dd></div>' for k, v in o["rows"]) + '</dl>'
        f'<a class="btn {"btn-violet" if o["key"] == "kwant" else "btn-line"} px" href="{html.escape(o["url"])}" '
        f'rel="noopener">{px_icon(IC["up"])}<span>{html.escape(o["btn"])}</span></a></div>'
        for o in RW_OPTIONS
    )
    return (
        f'<aside class="cloud cloud-{uid} px" id="{uid}-railway" aria-labelledby="{uid}-cloud-title">'
        f'<div class="cloud-art" aria-hidden="true">{px_icon(IC["cloud"], "cloud-pi")}</div>'
        f'<div class="cloud-copy">'
        f'<{h} class="cloud-h" id="{uid}-cloud-title">{RW_TITLE}</{h}>'
        f'<p class="cloud-say">{html.escape(RW_SAY)}</p>'
        f'</div>'
        f'<div class="rw-opts">{opts}</div>'
        f'<p class="cloud-fine">{railway_fine(root)}</p>'
        f'</aside>'
    )


def railway_card(root):
    """The Railway card in "Run it your way": the same title, words and kwant button as railway(), short, with the
    kwant + Laya choice one click away on /deploy."""
    return (
        f'<div class="ryw-head"><span class="ryw-ic" aria-hidden="true">{px_icon(IC["cloud"], "cloud-pi")}</span></div>'
        f'<h3>{RW_TITLE}</h3>'
        f'<p>{html.escape(RW_SAY)}</p>'
        f'<p class="ryw-fine">{RW_BILL}.</p>'
        f'<div class="ryw-foot"><a class="btn btn-violet px" href="{html.escape(RAILWAY_KWANT)}" rel="noopener">'
        f'{px_icon(IC["up"])}<span>Deploy on Railway</span></a>'
        f'<a class="ryw-more" href="{root}deploy.html#railway">Compare kwant and kwant + Laya</a></div>'
    )


def run_your_way(root, h="h2"):
    """{{run-your-way}}: the four equal ways to run kwant (site-v2 plan §3.8): the app, Railway, a VPS or Docker, the
    phone. Home's bottom; PR 2 ends every page with it."""
    dl = "https://github.com/alexsergivan/kwant/releases/latest/download"
    cards = [
        ("app", f'<div class="ryw-head"><span class="ryw-ic" aria-hidden="true">{px_icon(IC["down"])}</span></div>'
                f'<h3>The Mac, Windows or Linux app</h3>'
                f'<p>Download it, open it and add an AI account. Your bots, chats and files stay on your computer.</p>'
                f'<div class="ryw-foot"><div class="dl" data-dl data-os="mac">'
                f'<a class="btn btn-line px on-mac" href="{dl}/kwant_universal.dmg" rel="noopener" data-os-link="mac">{px_icon(IC["down"])}<span>Download for Mac</span></a>'
                f'<a class="btn btn-line px on-windows" href="{windows_installer()}" rel="noopener" data-os-link="windows">{px_icon(IC["down"])}<span>Download for Windows</span> <span class="beta">beta</span></a>'
                f'<a class="btn btn-line px on-linux" href="{dl}/kwant_amd64.deb" rel="noopener" data-os-link="linux">{px_icon(IC["down"])}<span>Download for Linux</span> <span class="beta">beta</span></a>'
                f'</div>'
                f'<a class="ryw-more" href="{root}deploy.html#download">All downloads <span aria-hidden="true">→</span></a></div>'),
        ("railway", railway_card(root)),
        ("server", f'<div class="ryw-head"><span class="ryw-ic" aria-hidden="true">{px_icon(IC["server"])}</span></div>'
                   f'<h3>A VPS or Docker</h3>'
                   f'<p>One command starts kwant, the Laya router and the bots\' private browser. You need Docker with '
                   f'Compose and about 4 GB of free memory.</p>'
                   f'<div class="ryw-foot"><a class="btn btn-line px" href="{root}deploy.html#server">See the one-liner</a>'
                   f'<a class="ryw-more" href="{root}docs/install.html">Install and run kwant</a></div>'),
        ("phone", f'<div class="ryw-head"><span class="ryw-ic" aria-hidden="true">{px_icon(IC["phone"])}</span></div>'
                  f'<h3>On your phone</h3>'
                  f'<p>Open your kwant\'s https address in Safari or Chrome and add it to the Home Screen. It tells you '
                  f'when a bot needs you.</p>'
                  f'<div class="ryw-foot"><a class="btn btn-line px" href="{root}docs/phone.html">Set up your phone</a>'
                  f'<a class="ryw-more" href="{root}docs/approvals.html">Approvals on your phone</a></div>'),
    ]
    items = "".join(f'<li class="ryw-card ryw-{k} px">{c}</li>' for k, c in cards)
    return (f'<section class="ryw" id="run" aria-labelledby="ryw-title"><div class="wrap">'
            f'<div class="sec-head">'
            f'<{h} id="ryw-title">Run it your way</{h}>'
            f'<p>Free and open source. Pick where your team lives.</p></div>'
            f'<ul class="ryw-grid">{items}</ul></div></section>')


# ---- Site v2 PR 2a: Home v2 and the three /for/ pages (Mira's design/mockups home-*.html and persona-*.html) ----
# One set of building blocks for both: media figures that only show a video when its file is there, pack tiles and
# cards read from packs/<id>/pack.json, an accordion FAQ that the FAQPage JSON-LD reads, and the persona template.

def webp_size(path):
    """(width, height) of a .webp file from its header (VP8, VP8L or VP8X), so every <img> carries its real size."""
    b = path.read_bytes()[:30]
    kind = b[12:16]
    if kind == b"VP8 ":
        return int.from_bytes(b[26:28], "little") & 0x3FFF, int.from_bytes(b[28:30], "little") & 0x3FFF
    if kind == b"VP8L":
        n = int.from_bytes(b[21:25], "little")
        return (n & 0x3FFF) + 1, ((n >> 14) & 0x3FFF) + 1
    if kind == b"VP8X":
        return int.from_bytes(b[24:27], "little") + 1, int.from_bytes(b[27:30], "little") + 1
    sys.exit(f"{path.name}: not a webp this build can read")


def media_img(root, name, alt="", sizes="(max-width: 860px) calc(100vw - 52px), 400px", eager=False):
    """An <img> for a site/assets/media file (the 640w one), with its 1280w twin in srcset when there is one:
    thumb-x-640.webp + thumb-x-1280.webp, clip-x-poster-640.webp + clip-x-poster.webp, phone-x-390 + phone-x-780."""
    path = MEDIA / name
    if not path.exists():
        sys.exit(f"media_img: assets/media/{name} is missing")
    w, h = webp_size(path)
    big = next((n for n in (name.replace("-640.", "-1280."), name.replace("-poster-640.", "-poster."),
                            name.replace("-390.", "-780."), name.replace("-1440.", "-2880."))
                if n != name and (MEDIA / n).exists()), None)
    src = f"{root}assets/media/{name}"
    srcset = (f' srcset="{src} {w}w, {root}assets/media/{big} {webp_size(MEDIA / big)[0]}w" sizes="{sizes}"' if big else "")
    lazy = "" if eager else ' loading="lazy"'
    return (f'<img src="{src}"{srcset} width="{w}" height="{h}"{lazy} decoding="async" '
            f'alt="{html.escape(alt, quote=True)}">')


# The demo videos Kit records (storyboards.md): H on the home hero, D, B and E on the /for/ pages. A slot is only drawn
# when site/assets/media/demo-<x>.mp4 is there; until then the place shows a still and there is no Watch button.
# Optional next to it: demo-<x>-poster.webp (the poster), demo-<x>.vtt (captions), demo-<x>.json {"length": "0:45"}.
def demo(x):
    """{"src", "poster", "vtt", "length"} for demo x, or None when its video isn't in site/assets/media yet."""
    if not (MEDIA / f"demo-{x}.mp4").exists():
        return None
    extra = MEDIA / f"demo-{x}.json"
    length = json.loads(extra.read_text()).get("length", "") if extra.exists() else ""
    return {"src": f"assets/media/demo-{x}.mp4", "length": length,
            "poster": f"assets/media/demo-{x}-poster.webp" if (MEDIA / f"demo-{x}-poster.webp").exists() else None,
            "vtt": f"assets/media/demo-{x}.vtt" if (MEDIA / f"demo-{x}.vtt").exists() else None}


def demo_video(root, d, label):
    poster = f' poster="{root}{d["poster"]}"' if d["poster"] else ""
    track = f'<track kind="captions" srclang="en" label="English" src="{root}{d["vtt"]}">' if d["vtt"] else ""
    return (f'<video controls playsinline preload="none"{poster} aria-label="{html.escape(label, quote=True)}">'
            f'<source src="{root}{d["src"]}" type="video/mp4">{track}</video>')


SPRITE = {"product": "architect", "writer": "designer", "data": "research", "home": "brand"}
PACK_ORDER = ["online-shop", "local-services", "agency", "sales", "real-estate", "recruiting", "content-creator",
              "helpers", "inbox", "home", "coding"]
_BUSINESS = PACK_ORDER[:7]
_PACKS = None


def packs():
    """{id: pack.json} for every ready-made team in packs/."""
    global _PACKS
    if _PACKS is None:
        _PACKS = {p.parent.name: json.loads(p.read_text()) for p in sorted((ROOT / "packs").glob("*/pack.json"))}
        missing = sorted(set(_PACKS) - set(PACK_ORDER))
        if missing:
            sys.exit(f"build_site: packs/ has packs that PACK_ORDER doesn't list: {', '.join(missing)}. "
                     "Add them to PACK_ORDER in scripts/build_site.py.")
    return _PACKS


def pack_ids():
    """PACK_ORDER, keeping only the packs this checkout has (content-creator is on main but not on every branch)."""
    return [k for k in PACK_ORDER if k in packs()]


def business_packs():
    return [k for k in _BUSINESS if k in packs()]


def all_packs_label():
    return f"All {len(packs())} packs"


def pack_href(root, pid):
    """The pack's own page once Iris's /packs pages are built, else the ready-made teams docs."""
    return nav_href(root, f"packs/{pid}.html", NAV_PACKS[1])


def team_avs(p, n=3):
    return ('<span class="avs" aria-hidden="true">'
            + "".join(avatar(SPRITE.get(b["avatar_sprite"], b["avatar_sprite"])) for b in p["bots"][:n]) + "</span>")


def plural(n, word):
    return f"{n} {word}{'' if n == 1 else 's'}"


def pack_counts(p):
    r = len(p.get("routines", []))
    return plural(len(p["bots"]), "bot") + (f", {plural(r, 'routine')}" if r else "")


def pack_tile(root, pid):
    p = packs()[pid]
    return (f'<li><a class="vcard px pack-tile" href="{pack_href(root, pid)}">{team_avs(p)}'
            f'<h3>{html.escape(p["label"])}</h3><p>{html.escape(p["card_line"])}</p>'
            f'<span class="meta">{pack_counts(p)}</span></a></li>')


def lower1(s):
    return s[0].lower() + s[1:]


def merge_unless_allowed(n):
    """The Coding pack's merge rule for the website: Always allow lets a bot merge, so the site names that exception. The
    pack keeps its own words, because its bots read them."""
    return n.replace("tags a release. You merge.", "tags a release unless you allow it.")


def never_text(n):
    """A pack's "never" line for the website. The site says a draft waits for you to send it, not for "your OK"
    (Mira 1521-4), so the Agency line loses its " without your OK"; the pack itself is unchanged."""
    return merge_unless_allowed(n.replace(" without your OK.", "."))


def pack_card(root, pid, h="h3"):
    p = packs()[pid]
    ticks = "".join(f'<li>{px_icon(IC["check"])}<span><b>{html.escape(b["name"])}</b>: {html.escape(b["line"])}</span></li>'
                    for b in p["bots"][:3])
    never = f'<p class="never"><b>Never</b> {html.escape(lower1(never_text(p["never"][0])))}</p>' if p.get("never") else ""
    return (f'<li class="vcard px pcard"><div class="top">{team_avs(p)}<span class="meta">{pack_counts(p)}</span></div>'
            f'<{h}>{html.escape(p["label"])}</{h}><p class="line">{html.escape(p["card_line"])}</p>'
            f'<ul class="ticks">{ticks}</ul>{never}'
            f'<a class="go" href="{pack_href(root, pid)}">The {html.escape(p["label"])} pack</a></li>')


def faq_block(items, title="Questions people ask first", uid="faq"):
    """An accordion FAQ: <details> rows, the first one open. Each question is an <h3> inside its <summary>, so headings stay
    in order and faq_items() (the FAQPage JSON-LD) reads exactly what the page shows."""
    rows = "".join(f'<details{" open" if i == 0 else ""}><summary><h3>{q}</h3></summary><p>{a}</p></details>'
                   for i, (q, a) in enumerate(items))
    return (f'<section class="faq faq-v2" id="{uid}" aria-labelledby="{uid}-title"><div class="wrap">'
            f'<div class="sec-top"><div><h2 id="{uid}-title">{title}</h2></div></div>'
            f'<div class="faq-acc">{rows}</div></div></section>')


def sec_top(h2, hid, sub="", more=None):
    sub = f'<p class="sub">{sub}</p>' if sub else ""
    link = f'<a class="more-link" href="{more[0]}">{more[1]} <span aria-hidden="true">→</span></a>' if more and more[0] else ""
    return (f'<div class="sec-top"><div><h2 id="{hid}">{h2}</h2>{sub}</div>'
            f'{link}</div>')


# ---- Home v2 blocks ----
HOME_PERSONAS = [
    ("developers", "tech_lead", "A coding team in your repo",
     "TechLead plans, Frontend and Backend build, and QA tests every change. Dev mode watches one repo; you merge.",
     "thumb-v074-coding-agents-640.webp", "d", "kwant for developers"),
    ("business", "architect", "Bots for your shop, inbox and bookings",
     "They draft answers to customer questions, sort enquiries and keep track of bookings. You send every reply "
     "yourself.", "thumb-v0102-online-shop-640.webp", "b", "kwant for business"),
    ("everyone", "user", "Everyday help, no code",
     "It plans, looks things up and writes. Routines check things while you sleep, and payments always ask you.",
     "thumb-v0960-inbox-job-640.webp", "e", "kwant for everyone"),
]


def home_personas(root):
    cards = []
    for key, role, h3, line, still, x, go in HOME_PERSONAS:
        href = nav_href(root, f"for/{key}.html", None) or f"{root}deploy.html"
        d = demo(x)
        media = (f'<div class="poster">{demo_video(root, d, f"Demo: {go}")}</div>' if d
                 else f'<div class="poster">{media_img(root, still, "", "(max-width: 860px) calc(100vw - 52px), 380px")}</div>')
        cards.append(f'<li class="vcard px persona">{media}<div class="body"><span class="who" aria-hidden="true">{char(role)}</span>'
                     f'<h3>{h3}</h3><p>{line}</p>'
                     f'<a class="go" href="{href}">{go}</a></div></li>')
    return (f'<section class="sec" id="who" aria-labelledby="who-title"><div class="wrap">'
            + sec_top("Pick your team.", "who-title", "The same app, set up three ways. Each page shows what it does for you.")
            + f'<ul class="grid3 plain">{"".join(cards)}</ul></div></section>')


TEAM_TILES = [
    ("handoff", "They hand work on", "One bot answers, then hands the next step to a teammate with an @mention.",
     "clip-handoff-poster-640.webp"),
    ("shield", "They ask before risky steps", "A git push or sending data to a website shows the exact command first. Payments always ask.",
     "clip-approval-poster-640.webp"),
    ("check", "“Done” means checked", "A card turns Verified only after a check by kwant, a teammate or you, and keeps the receipt.",
     "thumb-v090-review-inbox-640.webp"),
    ("cursor", "Point at what’s wrong", "Click the exact spot on a page and the bot gets it, with no long description.",
     "clip-v090-point-at-it-poster-640.webp"),
]


def home_team(root):
    tiles = "".join(f'<li class="vcard px"><span class="ico" aria-hidden="true">{px_icon(IC[i])}</span><h3>{t}</h3><p>{p}</p>'
                    f'<div class="poster shot">{media_img(root, s, "", "(max-width: 860px) calc(100vw - 52px), 290px")}</div></li>'
                    for i, t, p, s in TEAM_TILES)
    return (f'<section class="sec band" id="team" aria-labelledby="team-title"><div class="wrap">'
            + sec_top("Bots that work as a team.", "team-title",
                      "Each bot has a job, and they talk to each other, so you don’t pass messages along.",
                      (f"{root}features.html", "All features"))
            + f'<ul class="grid4 team-tiles plain">{tiles}</ul></div></section>')


def home_packs(root):
    n = len(packs())
    more_href = f"{root}packs.html" if "packs.html" in built_paths() else nav_href(root, *NAV_PACKS)
    tiles = "".join(pack_tile(root, k) for k in pack_ids())
    tiles += (f'<li><a class="vcard px pack-tile more" href="{more_href}">All {n} packs <span aria-hidden="true">→</span></a></li>')
    return (f'<section class="sec" id="packs" aria-labelledby="packs-title"><div class="wrap">'
            + sec_top("Start with a ready-made team.", "packs-title",
                      "Pick a pack and answer a few questions. Its bots, skills and routines are set up, and routines stay "
                      "off until you turn them on.")
            + f'<ul class="grid4 packs-home plain">{tiles}</ul></div></section>')


POCKET_KITS = ["Quiz night", "Secret Santa", "Sign-ups, RSVPs, votes", "Photo wall", "Guest guide", "Queue ticket"]
QR = "###.#.######.#.###.#..##..#####..#...#..#..###...#.#.####.##..#..#.#.##.###.#.##..#.##.###"


def pocket_block(root, uid="pocket", h="h2"):
    qr = '<div class="qr" aria-hidden="true">' + "".join("<i></i>" if c == "#" else '<i class="o"></i>' for c in QR) + "</div>"
    kits = "".join(f"<li class=\"chip\">{k}</li>" for k in POCKET_KITS)
    return (f'<section class="sec band" id="{uid}" aria-labelledby="{uid}-title"><div class="wrap pocket-split">'
            f'<div><{h} id="{uid}-title">One sentence in, a QR code out.</{h}>'
            f'<p class="sub">Ask for a quiz night, a Secret Santa or a sign-up sheet. A bot builds it, plays it with 30 '
            f'pretend players, then shows a QR code. Guests join from their phones with no account.</p>'
            f'<ul class="chips kits plain" aria-label="Pocket app kits">{kits}</ul>'
            f'<p class="pocket-go"><a class="btn btn-line px" href="{root}pocket-apps.html">See pocket apps</a></p></div>'
            f'<div class="pocket-art"><div class="phone-frame px">'
            f'{media_img(root, "phone-v0100-pocket-switch-390.webp", "kwant on a phone: Settings, Bots on their own, with the Pocket apps switch turned on.", "(max-width: 640px) 220px, 280px")}'
            f'</div>{qr}<span class="qrlabel" aria-hidden="true">Scan to join</span></div>'
            f'</div></section>')


def trust_strip():
    return ('<div class="trust" aria-label="At a glance"><div class="wrap"><ul>'
            f'<li><b>★ {stars()}</b> on GitHub</li><li>Claude, Codex, Grok or API keys</li>'
            '<li>Runs on Mac, Windows, Linux, Railway or Docker</li><li><b>No telemetry</b></li></ul></div></div>')


# ---- The /for/ pages: one template, three sets of words ----
CODING_WORKS = [
    ("Claude Code, Codex, Grok CLI", "Use the logins you already pay for. When one runs out, the next takes over."),
    ("API keys or your own server", "Anthropic, OpenAI or xAI keys, local Ollama, or an OpenAI-compatible server."),
    ("Any MCP server", "Give bots your own tools."),
    ("A private browser", "Bots open pages in their own browser, and you can point at what’s wrong."),
    ("VM mode", "Run a bot’s work inside a container."),
    ("Jira tickets", "Dev mode can take work from Jira."),
    ("GitHub", "Loose ends reads issues and pull requests, read-only."),
    ("One binary or Docker", "On your laptop or a VPS."),
]
PERSONAS = {
    "developers": {
        "crumb": "For developers", "role": "tech_lead", "demo": "d",
        "h1": "A self-hosted AI coding team. You merge.",
        "lede": "TechLead turns a request into a small plan, Frontend and Backend build it, and QA tests every change. "
                "Dev mode watches each team’s repo, and nothing reaches main unless you allow it.",
        "small": "Free and open source. Works with the Claude Code, Codex or Grok logins you have.",
        "also": ("self-hosted-ai-agents.html", "Self-hosted AI agents, compared"),
        "still": ("thumb-v074-coding-agents-640.webp", "The coding team at work: a request split into tasks for TechLead, Frontend, Backend and QA."),
        # The still is the Coding agents screen, so the caption says what it shows. The demo-video caption
        # ("A request becomes a plan, a branch, a tested change and a Verified card.") comes back in PR 3.
        "caption": "Your Claude Code and Codex logins, connected as coding agents.",
        "steps_h": "From request to merge in three steps.",
        "steps": [("thumb-v01242-frameworks-640.webp", "Pick a repo and a method",
                   "Dev mode watches each team’s repo. Use kwant’s own method, BMad Method, OpenSpec, Spec Kit or Superpowers."),
                  ("thumb-v01238-dev-desk-640.webp", "Ask for a change",
                   "The team plans it, splits the work and builds it on a branch. The Dev desk shows what landed, in plain words."),
                  ("thumb-v090-review-inbox-640.webp", "Check and merge",
                   "A bot that didn’t write the pull request reviews it. A card turns Verified only after a check by kwant, a teammate or you. You merge.")],
        "packs": ["coding"], "packs_h": "The Coding pack.", "methods": True,
        "works_h": "Bring your own agents and keys.", "works": CODING_WORKS,
        "safe_line": "On Ask only when risky, a git push, sending data to a website, npx or a change outside the space’s "
                     "folders shows the exact command: Allow once, Always allow or Deny.",
        "safe_packs": ["coding"],
        "safe_extra": "Pushes to main, deploys and other production steps ask first, unless you pressed Always allow "
                      "for that kind of step.",
        "faq_h": "Developer questions",
        "faq": [("Which coding agents does it use?", "The Claude Code, Codex or Grok CLI logins you already have, or an API key. "
                 "Set a priority order; when one account runs out, the turn moves to the next."),
                ("Can it push to main?", "Not unless you allow it. You merge, and pushes to main ask first. "
                 "Always allow for either one covers both, but not deploys or other production steps."),
                ("Does it work with my framework?", "Yes, if it’s BMad Method, OpenSpec, Spec Kit or Superpowers. Each keeps its "
                 "files in your repo. kwant’s default method writes no extra files."),
                ("Where does my code go?", "It stays on your computer or server. Your prompts go only to the AI accounts you "
                 "add. There is no telemetry.")],
    },
    "business": {
        "crumb": "For business", "role": "architect", "demo": "b",
        "h1": "AI agents for your business. They draft; you send.",
        "lede": "A team for your shop, your clients or your bookings. Bots read new mail, draft the answers and route each "
                "enquiry to the right place. The ready-made teams leave sending to you.",
        "small": "Free and open source. One space per client or shop. Runs on your computer, Railway or your server.",
        "also": None,
        "still": ("thumb-v0102-online-shop-640.webp", "The Online shop pack: Orders, Reviews and Listings bots with their routines."),
        # Describes the Online shop still. The demo-video caption ("A customer question comes in, a bot drafts
        # the answer, and you OK it.") comes back in PR 3.
        "caption": "The Online shop team: three bots, one job each.",
        "steps_h": "A message in, a draft out, your OK.",
        "steps": [("thumb-v0960-inbox-job-640.webp", "A message comes in",
                   "A customer question, a new enquiry or a booking request lands in your mail. A routine checks it on a schedule."),
                  ("thumb-v0100-local-services-640.webp", "A bot drafts the answer",
                   "The right bot drafts a reply from your notes and the order or booking email, and routes anything unusual to you."),
                  ("clip-approval-poster-640.webp", "You send it, even from your phone",
                   "The draft waits, unsent, in kwant or in your mail app. Refunds, complaints and prices always come to you.")],
        "packs": "business", "packs_h": "Ready-made teams for your business.", "methods": False,
        "works_h": "It works with the tools you already use.",
        "works": [("Gmail or Outlook drafts", "Replies are saved in your mail app, still unsent."),
                  ("Any mailbox, read-only", "Loose ends reads it over IMAP to find replies you owe and questions nobody "
                   "answered. It never sends anything."),
                  ("Inbox", "What finished, what’s stuck and the one thing that waits for you."),
                  ("Routines", "Morning orders, new enquiries, a Friday wrap-up. Off until you turn them on."),
                  ("A space per client", "Each space has its own bots, chats, accounts and rules. Nothing leaks between them."),
                  ("A CRM", "The Sales pack skips companies you already have."),
                  ("On your phone", "Approve and answer from the phone’s browser. No app store."),
                  ("Telegram", "Get questions and approvals in a Telegram chat.")],
        "safe_line": "Every business pack drafts and routes. Sending to a customer, a client or a candidate is left "
                     "to you.",
        "safe_packs": ["online-shop", "agency", "local-services"],
        "safe_extra": "Payments always ask you, even behind a plain “Continue”.",
        "faq_h": "Business questions",
        "faq": [("Does it send email for me?", "Not on its own. The ready-made teams are set up to draft, and you send. If "
                 "you ask a bot to send from a connected Gmail or Outlook, it asks for your OK first, unless you chose "
                 "“Always allow” or “Don’t ask”."),
                ("Can it handle complaints or refunds?", "No. A complaint, a refund, a discount or a price change always comes to "
                 "you. The bot flags it and leaves it to you."),
                ("Can I keep clients apart?", "Yes. Give each client or shop its own space, with its own bots, chats, accounts "
                 "and rules."),
                ("What does it cost?", "kwant is free and open source. You bring an AI account, and if you run it on Railway "
                 "or a server, that host bills you.")],
    },
    "everyone": {
        "crumb": "For everyone", "role": "user", "demo": "e",
        "h1": "A personal AI assistant team that works while you’re away.",
        "lede": "Ask in plain words. A small team plans, looks things up and writes, runs routines while you sleep and asks "
                "before anything risky. No code, and it works on your phone.",
        "small": "Free and open source. No code. Runs on your phone with no app store.",
        "also": None,
        "still": ("thumb-v0960-inbox-job-640.webp", "A bot working through a job from your inbox, step by step."),
        "caption": "Ask in one sentence, come back to finished work and one question for you.",
        "steps_h": "Ask once, get it done.",
        "steps": [("thumb-v0100-pocket-switch-640.webp", "Ask in one sentence",
                   "“Plan a quiz night”, “Check my mail every morning”, “Find a cheaper phone plan”."),
                  ("thumb-v0921-home-assistant-640.webp", "It builds it or checks it",
                   "A bot makes the pocket app, sets up the routine or looks it up, and shows its sources."),
                  ("clip-approval-poster-640.webp", "It asks before anything risky",
                   "Payments, unlocking a door and risky commands show you exactly what will happen first.")],
        "packs": ["helpers", "inbox", "home"], "packs_h": "Three teams to start with.", "methods": False,
        "pocket": True,
        "works_h": "It fits into your day.",
        "works": [("Your phone", "Add kwant to the Home Screen. It tells you when a bot needs you."),
                  ("Home Assistant", "Check the house and switch things. Locks, doors and alarms always ask."),
                  ("Pocket apps", "Quiz nights, sign-ups and guest guides your guests open with a QR code."),
                  ("Morning routines", "An inbox digest, a weather check or lights out, on a schedule you set."),
                  ("Your mail", "The Inbox pack sorts it and drafts replies for you to send."),
                  ("Telegram", "Write to your bots and answer their questions from a Telegram chat."),
                  ("Letters and bills", "Photograph one and kwant pulls out the deadline and amounts."),
                  ("Any AI account", "A Claude, Codex or Grok login you already pay for, or an API key.")],
        "safe_line": "Bots do ordinary work on their own. Payments, unlocking a door and anything risky show you the "
                     "exact step first.",
        "safe_packs": ["inbox", "home"],
        "safe_extra": "Payments always ask you, even behind a plain “Continue”.",
        "faq_h": "Questions",
        "faq": [("Do I need to know how to code?", "No. Pick a pack, answer a few questions and talk to your bots in plain words."),
                ("Does it work on my phone?", "Yes. Open your kwant in Safari or Chrome and add it to the Home Screen. "
                 "There’s no app store, and it tells you when a bot needs you."),
                ("Will it spend money or unlock things on its own?", "No. Payments always ask, and the Home pack never unlocks a "
                 "door, opens the garage or turns off the alarm without you."),
                ("Is it free?", "Yes. kwant is free and open source. You bring an AI account you already have, or an API key.")],
    },
}


def persona_media(root, p):
    d = demo(p["demo"])
    if d:
        inner = f'<div class="poster">{demo_video(root, d, p["caption"])}</div>'
    else:
        inner = f'<div class="poster">{media_img(root, p["still"][0], p["still"][1], "(max-width: 860px) calc(100vw - 52px), 600px", eager=True)}</div>'
    return f'<figure class="vid-big px">{inner}<figcaption>{p["caption"]}</figcaption></figure>'


def persona(key, root):
    """{{persona:KEY}}: a whole /for/ page from PERSONAS[KEY] (Mira's persona-1440/390 mockups, design.md § Persona)."""
    p = PERSONAS[key]
    also = f'<a class="ph-also" href="{root}{p["also"][0]}">{p["also"][1]}</a>' if p["also"] else ""
    d = demo(p["demo"])
    watch = ""
    if d:
        length = f' <span class="beta">{d["length"]}</span>' if d["length"] else ""
        watch = f'<a class="btn btn-line px" href="#demo">{px_icon(IC["play"])}<span>Watch the demo</span>{length}</a>'
    head = (f'<section class="ph"><div class="wrap ph-grid"><div>'
            f'<nav class="crumbs" aria-label="Breadcrumb"><a href="{root or "./"}">kwant</a><span aria-hidden="true">/</span>'
            f'<span aria-current="page">{p["crumb"]}</span></nav>'
            f'<h1>{p["h1"]}</h1>'
            f'<p class="lede">{p["lede"]}</p>'
            f'<div class="ph-row"><a class="btn btn-solid px" href="{root}deploy.html">Download &amp; deploy</a>{watch}</div>'
            f'<p class="small">{p["small"]}</p>{also}</div>'
            f'<div id="demo">{persona_media(root, p)}</div></div></section>')
    steps = "".join(f'<li class="vcard px"><div class="poster">{media_img(root, s, "", "(max-width: 860px) calc(100vw - 52px), 380px")}</div>'
                    f'<div class="body"><span class="n">{i}</span><h3>{t}</h3><p>{line}</p></div></li>'
                    for i, (s, t, line) in enumerate(p["steps"], 1))
    how = (f'<section class="sec band" aria-labelledby="how-title"><div class="wrap">'
           + sec_top(p["steps_h"], "how-title") + f'<ol class="steps3 plain">{steps}</ol></div></section>')
    pk = packs()
    if p["methods"]:
        c = pk["coding"]
        team = "".join(f'<span>{avatar(SPRITE.get(b["avatar_sprite"], b["avatar_sprite"]))}<span><b>{html.escape(b["name"])}</b>, '
                       f'{html.escape(b["title"])}</span></span>' for b in c["bots"])
        ticks = "".join(f'<li>{px_icon(IC["check"])}<span><b>{html.escape(b["name"])}</b>: {html.escape(b["line"])}</span></li>'
                        for b in c["bots"])
        mdir = ROOT / "packs/methods"
        meths = [json.loads((mdir / m / "method.json").read_text()) for m in json.loads((mdir / "index.json").read_text())]
        mhtml = "".join(f'<li class="vcard px method"><h4>{html.escape(m["name"])}</h4><p>{html.escape(m["best_for"])}</p></li>' for m in meths)
        body = (f'<div class="packrow"><div class="vcard px pack-big">'
                f'<div class="poster">{media_img(root, "thumb-v074-coding-agents-640.webp", "", "(max-width: 860px) calc(100vw - 52px), 640px")}</div>'
                f'<div class="body"><h3>{html.escape(c["label"])}</h3><div class="team-line">{team}</div><ul class="ticks">{ticks}</ul>'
                f'<a class="go" href="{pack_href(root, "coding")}">The Coding pack</a></div></div>'
                f'<div><h3 class="mono-label method-h">Pick a method</h3><ul class="plain">{mhtml}</ul></div></div>')
        sub = html.escape(c["card_line"])
    else:
        ids = business_packs() if p["packs"] == "business" else [k for k in p["packs"] if k in packs()]
        body = f'<ul class="grid3 plain pcards">{"".join(pack_card(root, k) for k in ids)}</ul>'
        sub = "Pick one and answer a few questions. Routines stay off until you turn them on."
    more = (f"{root}packs.html", all_packs_label()) if "packs.html" in built_paths() else (nav_href(root, *NAV_PACKS), "Ready-made teams")
    packs_sec = (f'<section class="sec" aria-labelledby="pk-title"><div class="wrap">'
                 + sec_top(p["packs_h"], "pk-title", sub, more) + body + '</div></section>')
    pocket = pocket_block(root, "pocket", "h2") if p.get("pocket") else ""
    works = "".join(f'<li><b>{t}</b><span>{dsc}</span></li>' for t, dsc in p["works"])
    works_sec = (f'<section class="sec{"" if pocket else " band"}" aria-labelledby="works-title"><div class="wrap">'
                 + sec_top(p["works_h"], "works-title") + f'<ul class="works">{works}</ul></div></section>')
    nevers = []
    for pid in p["safe_packs"]:
        for n in pk[pid].get("never", [])[:2 if len(p["safe_packs"]) > 1 else 6]:
            nevers.append(f'<li>{px_icon(IC["shield"])}<span><b>{html.escape(pk[pid]["label"])}</b> never '
                          f'{html.escape(lower1(never_text(n)))}</span></li>')
    nevers.append(f'<li>{px_icon(IC["shield"])}<span>{p["safe_extra"]}</span></li>')
    safe = (f'<section class="sec" aria-labelledby="safe-title"><div class="wrap"><div class="safe px">'
            f'<div><h2 id="safe-title">Risky steps ask first.</h2>'
            f'<p>{p["safe_line"]}</p></div><ul class="ticks nos">{"".join(nevers)}</ul></div></div></section>')
    faq = faq_block([(html.escape(q), html.escape(a)) for q, a in p["faq"]], p["faq_h"])
    return head + how + packs_sec + pocket + works_sec + safe + faq + run_your_way(root)


def home_block(name, root):
    """{{home:NAME}}: one Home v2 section (see site-src/index.html for the order)."""
    return {"trust": trust_strip, "who": lambda: home_personas(root), "team": lambda: home_team(root),
            "packs": lambda: home_packs(root), "pocket": lambda: pocket_block(root)}[name]()


# The GitHub star count in the nav, read once per build. The build never needs the network: offline, rate-limited or
# slow, it falls back to STARS_FALLBACK. KWANT_STARS=<n> pins it (KWANT_STARS=off skips the call).
STARS_FALLBACK = 522
_STARS = None


def stars():
    global _STARS
    if _STARS is None:
        pinned = os.environ.get("KWANT_STARS", "")
        n = STARS_FALLBACK
        if pinned.isdigit():
            n = int(pinned)
        elif pinned != "off":
            try:
                req = urllib.request.Request(
                    "https://api.github.com/repos/alexsergivan/kwant",
                    headers={"Accept": "application/vnd.github+json", "User-Agent": "kwant-site-build"},
                )
                with urllib.request.urlopen(req, timeout=4) as r:
                    n = int(json.load(r)["stargazers_count"]) or STARS_FALLBACK
            except Exception:
                n = STARS_FALLBACK
        _STARS = f"{n / 1000:.1f}k".replace(".0k", "k") if n >= 1000 else str(n)
    return _STARS


def parse(path):
    text = path.read_text()
    head, body = text.split("\n---\n", 1)
    meta = {}
    for line in head.strip().splitlines():
        k, v = line.split(":", 1)
        meta[k.strip()] = v.strip()
    return meta, body


# Desktop shots that are close-ups, not the whole app window, so they get no window bar (see img.app in site.css).
CLOSEUPS = {"v69-signin-card", "v69-working-card", "v611-reply-close", "v611-human-check-card",
            "v071-post-github-card", "v071-dev-on-card", "v071-dev-off-armed-card", "v071-lgtm-card",
            "v072-dev-repos-card", "v072-dev-explainer-card", "v072-dev-repo-chips-card", "v072-switch-on-card",
            "v07-dev-review-card", "v076-get-started-card", "v076-device-sign-in-card",
            "v076-linux-install-card", "v076-whats-new-card",
            "v077-claude-vm-card", "v077-isolation-notice-card", "v077-bring-your-bots-card",
            "v077-dev-fresh-card", "v077-import-several-card", "v077-whats-new-card",
            "v080-queued-under-running-card", "v080-import-card", "v080-prepush-card-card",
            "v080-fresh-eyes-chip-card", "v080-before-after-card", "v080-drop-files-card", "v080-import-preview-card",
            "v090-attention-card", "v090-ci-fixit-card", "v090-ci-verdict-card", "v090-line-notes-card", "v090-point-at-it-card", "v090-review-inbox-card", "v090-roll-back-card", "v090-roll-back-restore-card", "v090-scope-warning-card", "v090-tool-notes-card", "v090-tool-notes-chat-card", "v090-verdict-card", "v090-watch-chat-card", "v090-watch-mission-card", "v090-worktrees-card",
            "v095-apps-accounts-tiles", "v095-budget-overview-card", "v095-bot-budget-card", "v095-tool-failure-line-card",
            "v096-real-chrome-signin-card",
            "v097-working-avatar-card",
            "v098-done-check-card",
            "v099-update-off-race-card",
            "v0913-browser-upload-card",
            "v01230-prepush-compared",
            "v01231-failure-last",
            "v01232-search-skips-open-chat",
            "v01238-dev-mode-off-card",
            "v01242-device-sign-in-card", "v01242-add-a-server-card", "v01242-linux-install-card",
            # The changelog's own copies of pictures the docs have since re-shot.
            "v071-post-github-card-then", "v072-dev-repos-card-then", "v077-isolation-notice-card-then"}


def shot(root, name, alt, sizes):
    phone = name.startswith("phone-")
    small, big, w, h = (390, 780, 390, 844) if phone else (1440, 2880, 1440, 900)
    base = f"{root}assets/media/{name}"
    sizes = sizes or "(max-width: 1024px) 100vw, 680px"
    a = html.escape(alt, quote=True)
    app = "" if phone or name in CLOSEUPS else ' class="app"'
    # A 720w copy, where one exists, keeps phones from fetching the 1440w file.
    mid = f"{base}-720.webp 720w, " if not phone and (MEDIA / f"{name}-720.webp").exists() else ""
    return (
        f'<a class="zoom" href="{base}-{big}.webp" data-caption="{a}">'
        f'<img{app} src="{base}-{small}.webp" srcset="{mid}{base}-{small}.webp {small}w, {base}-{big}.webp {big}w" '
        f'sizes="{sizes}" width="{w}" height="{h}" loading="lazy" decoding="async" alt="{a}"></a>'
    )


def video(root, name, label, eager=False):
    base = f"{root}assets/media/{name}"
    lbl = html.escape(label, quote=True)
    attrs = (f'class="app" data-autoplay controls muted playsinline loop preload="{"metadata" if eager else "none"}" '
             f'width="1280" height="800" aria-label="{lbl}"')
    src = f'<source src="{base}.mp4" type="video/mp4"></video>'
    # The poster waits in data-poster for site.js. Without JS, site.css hides this copy and the <noscript> one, with its
    # real poster, shows instead (the same way as the home page's lazy images).
    return (f'<video {attrs} data-poster="{base}-poster.webp">{src}'
            f'<noscript><video {attrs} poster="{base}-poster.webp">{src}</noscript>')


INSTALL = [
    ("src", "macOS · Linux", "git clone https://github.com/alexsergivan/kwant && cd kwant && make run"),
    ("docker", "Docker", "git clone https://github.com/alexsergivan/kwant && cd kwant && docker compose up -d --build"),
]


NOTAB = ' tabindex="-1"'


def install(uid):
    tabs = "".join(
        f'<button type="button" role="tab" id="{uid}-t-{k}" aria-controls="{uid}-p-{k}" '
        f'aria-selected="{"true" if i == 0 else "false"}"{"" if i == 0 else NOTAB}>{html.escape(label)}</button>'
        for i, (k, label, _) in enumerate(INSTALL)
    )
    panels = "".join(
        f'<div class="cmd" role="tabpanel" id="{uid}-p-{k}" aria-labelledby="{uid}-t-{k}"{"" if i == 0 else " hidden"}>'
        f'<span class="p" aria-hidden="true">$</span><code>{html.escape(cmd)}</code>'
        f'<button type="button" class="copy-cmd" aria-label="Copy the {html.escape(label)} install command">copy</button></div>'
        for i, (k, label, cmd) in enumerate(INSTALL)
    )
    return (
        f'<div class="install" data-tabs><div class="install-top"><span class="install-k" aria-hidden="true">Install</span>'
        f'<div class="tabs" role="tablist" aria-label="Install with">{tabs}</div></div>{panels}</div>'
    )


RELEASE_HEAD = re.compile(r"^## \[Mac (\d+\.\d+\.\d+)\] - (\d{4}-\d{2}-\d{2})\s*$", re.M)


def releases(changelog=None):
    """Mac releases as (version, date), newest first, from the CHANGELOG headings `## [Mac X.Y.Z] - YYYY-MM-DD`.

    CHANGELOG.md is the source because it is checked in: every release adds its heading in the same commit as the
    version bump, so the count can't fall behind, and the build needs no git tags or network. Pre-releases
    (mac-v0.1.0-test.1) never get a heading, so they don't count."""
    text = (ROOT / "CHANGELOG.md").read_text() if changelog is None else changelog
    found = [(v, datetime.date.fromisoformat(d)) for v, d in RELEASE_HEAD.findall(text)]
    if not found:
        raise SystemExit("CHANGELOG.md has no '## [Mac X.Y.Z] - YYYY-MM-DD' release headings")
    return sorted(found, key=lambda r: (r[1], tuple(int(n) for n in r[0].split("."))), reverse=True)


def short_date(d):
    return f"{d:%b} {d.day}"


def release_line(changelog=None):
    rel = releases(changelog)
    (latest, day), first = rel[0], rel[-1][1]
    if len(rel) > 1:
        count = f'one of <a href="{GITHUB}/releases" rel="noopener">{len(rel)} releases since {short_date(first)}</a>'
    else:
        count = f'<a href="{GITHUB}/releases" rel="noopener">its first release</a>'
    return (
        f'<p class="proof">{latest} came out on {short_date(day)}, {count}. '
        f'kwant is <a href="{GITHUB}" rel="noopener">open source under AGPL-3.0</a>.</p>'
    )


def windows_installer(changelog=None):
    """The latest release's Windows (beta) installer. windows-release.yml names it kwant_<version>_windows_x64_beta_setup.exe
    and attaches it to the mac-v<version> release, so the link points at that exact file."""
    latest = releases(changelog)[0][0]
    return f"{GITHUB}/releases/download/mac-v{latest}/kwant_{latest}_windows_x64_beta_setup.exe"


def operator(key):
    value = OPERATOR[key].strip()
    if not value:
        return f'<span class="placeholder">{{{{{key}}}}}</span>'
    if key == "CONTACT_EMAIL":
        return f'<a href="mailto:{html.escape(value, quote=True)}">{html.escape(value)}</a>'
    return html.escape(value)


RELEASE_KICKER = re.compile(r'<p class="kicker">New in (\d+(?:\.\d+)+)(?: to (\d+(?:\.\d+)+))?(?: · ([^<]*))?</p>')
JUMP_VERSIONS = 6


def release_kickers(body):
    """changelog.html: the "New in 0.9.7" kicker above each release h2 becomes an amber `v0.9.7` chip and the release
    date (design.md: "amber v0.9.7 chip + date"). The page source keeps "New in X" so release edits stay the same."""
    dates = {v: d for v, d in releases()}

    def chip(m):
        first, last, extra = m[1], m[2], m[3]
        newest = last or first
        day = dates.get(newest if newest.count(".") == 2 else newest + ".0")
        ver = f"v{first}" + (f"–{last}" if last else "")
        when = f'<time datetime="{day.isoformat()}">{day:%b} {day.day}, {day.year}</time>' if day else ""
        more = f"<span>{extra}</span>" if extra else ""
        return f'<p class="kicker rel-kick"><span class="sr-only">New in </span><span class="ver">{ver}</span>{when}{more}</p>'

    return RELEASE_KICKER.sub(chip, body)


def jump_versions(body):
    """The newest releases as mono links at the start of the changelog jump bar, then a divider before the topics."""
    found = re.findall(r'<section id="(new-\d+)"[^>]*>\s*<div class="wrap">\s*<div class="section-head">\s*'
                       r'<p class="kicker">New in (\d+(?:\.\d+)+)(?: to (\d+(?:\.\d+)+))?', body)
    links = "".join(f'<li><a class="ver" href="#{sid}">{last or first}</a></li>' for sid, first, last in found[:JUMP_VERSIONS])
    return f'<ul class="jump">{links}</ul><span class="sep" aria-hidden="true"></span>' if links else ""


def jump_all(body):
    """/changelog: every release as a link, newest first, in a <details> under the page head."""
    found = re.findall(r'<section id="(new-\d+)"[^>]*>\s*<div class="wrap">\s*<div class="section-head">\s*'
                       r'<p class="kicker">New in (\d+(?:\.\d+)+)(?: to (\d+(?:\.\d+)+))?', body)
    links = "".join(f'<li><a class="ver" href="#{sid}">{last or first}</a></li>' for sid, first, last in found)
    return (f'<details class="all-rel"><summary class="px">Jump to any release</summary>'
            f'<ul>{links}</ul></details>') if found else ""


def changelog_ids():
    """Every id on /changelog. They all lived on /features before site-v2, so features.html lists them for site.js,
    which sends an old link such as /features#new-0102 or /features#runaway-command on to /changelog."""
    return sorted(set(re.findall(r'\bid="([^"{}]+)"', parse(SRC / "changelog.html")[1])))


def expand(body, root):
    body = body.replace("{{root}}", root)
    body = re.sub(r"\{\{(" + "|".join(OPERATOR) + r")\}\}", lambda m: operator(m[1]), body)
    body = re.sub(r"\{\{install:([a-z0-9-]+)\}\}", lambda m: install(m[1]), body)
    body = re.sub(r"\{\{railway:([a-z0-9-]+)(?::(h[23]))?\}\}", lambda m: railway(m[1], root, m[2] or "h3"), body)
    body = body.replace("{{run-your-way}}", run_your_way(root))
    body = re.sub(r"\{\{home:([a-z]+)\}\}", lambda m: home_block(m[1], root), body)
    body = re.sub(r"\{\{persona:([a-z]+)\}\}", lambda m: persona(m[1], root), body)
    if "{{demo-button}}" in body:
        body = body.replace("{{demo-button}}", reel_markup(root)[0])
    if "{{moved:changelog}}" in body:
        body = body.replace("{{moved:changelog}}", " ".join(changelog_ids()))
    if "{{jump:all}}" in body:
        body = body.replace("{{jump:all}}", jump_all(body))
    body = body.replace("{{railway_url}}", html.escape(RAILWAY_KWANT)).replace("{{railway_laya_url}}", html.escape(RAILWAY_LAYA))
    if "{{releases}}" in body:
        body = body.replace("{{releases}}", release_line())
    if "{{jump:versions}}" in body:
        body = body.replace("{{jump:versions}}", jump_versions(body))
    if '<p class="kicker">New in ' in body:
        body = release_kickers(body)
    if "{{windows_exe}}" in body:
        body = body.replace("{{windows_exe}}", windows_installer())
    body = re.sub(r"\{\{avatar:([a-z_]+)\}\}", lambda m: avatar(m[1]), body)
    body = re.sub(r"\{\{char:([a-z_]+)\}\}", lambda m: char(m[1]), body)
    body = re.sub(r"\{\{icon:([a-z-]+)\}\}", lambda m: px_icon(IC[m[1]]), body)
    body = re.sub(r"\{\{shot:([^|}]+)\|([^|}]+)(?:\|([^}]*))?\}\}", lambda m: shot(root, m[1], m[2], m[3]), body)
    body = re.sub(
        r"\{\{video(!?):([^|}]+)\|([^}]+)\}\}", lambda m: video(root, m[2], m[3], eager=m[1] == "!"), body
    )
    return body


# The home demo (ia.md #4: the hero's second button, "Watch the demo"). Kit's demo H (site-media-kit/demos-v2). The
# button and its lightbox are only emitted once the video is in site/assets/media, so the site never links to a
# missing file. The description is the reel's text alternative.
REEL = "assets/media/demo-h.mp4"
REEL_VTT = "assets/media/demo-h.vtt"
REEL_POSTERS = ("assets/media/demo-h-poster-960.webp", "assets/media/demo-h-poster.webp")
REEL_DESC = ("kwant demo, 78 seconds, with a voiceover. You ask a team of AI bots to fix a slow checkout page. The "
             "lead hands it to a teammate and checks the answer, and the task turns Verified. Before the code is "
             "pushed, kwant finds a test that was switched off and holds the push until the bot turns it back on "
             "(this check is part of Dev mode, which you turn on). A deploy waits for your OK with the exact "
             "command, and is allowed from a phone (the phone app needs kwant on a server with an https address). "
             "One sentence sets up a daily routine, and a friend joins a quiz with a QR code, no account needed. "
             "kwant is free and open source. Recorded in a sample workspace, with no real account or repo.")
# Shown under the player for the demo only (the feature clips share the dialog): what the video shows that not
# every install has.
REEL_NOTE = "The phone app needs kwant on a server with https. The push check is part of Dev mode."
# The real length (demos-v3/final/demo-h.json: 1:18; ffprobe says 78.30 s).
REEL_LENGTH = "1:18"


def reel_markup(root):
    """The hero's Watch the demo button and its <dialog>. Without JS the button is a plain link to the mp4. hero.js opens the dialog and only
    then sets the video's src and poster, so nothing of the reel loads with the page."""
    if not (OUT / REEL).exists():
        return "", ""
    posters = " ".join(f'data-poster-{w}="{root}{p}"' for w, p in zip(("sm", "lg"), REEL_POSTERS) if (OUT / p).exists())
    track = (f'\n      <track kind="captions" srclang="en" label="English" data-src="{root}{REEL_VTT}">'
             if (OUT / REEL_VTT).exists() else "")
    pill = (f'<p class="hero-demo"><a class="btn btn-line px" href="{root}{REEL}" data-reel aria-haspopup="dialog" '
            f'aria-controls="reel-dialog">{px_icon(IC["play"])}Watch the demo <span>{REEL_LENGTH}</span></a></p>')
    dialog = f"""
<dialog class="reel-dialog" id="reel-dialog" aria-labelledby="reel-title" aria-describedby="reel-desc">
  <div class="reel-bar"><h2 id="reel-title">Watch kwant work</h2><button type="button" class="reel-close" data-reel-close aria-label="Close video">Close</button></div>
  <div class="reel-frame">
    <video controls playsinline preload="none" data-src="{root}{REEL}" {posters} aria-describedby="reel-desc">{track}
    </video>
    <button type="button" class="reel-play" data-reel-play hidden aria-label="Play video">{px_icon(IC["play"])}</button>
  </div>
  <p class="reel-note">{REEL_NOTE}</p>
  <p class="sr-only" id="reel-desc">{REEL_DESC}</p>
</dialog>"""
    return pill, dialog


# The main nav (site-v2 ia.md, Mira Dec 1): Product ▾ · Who it's for ▾ · Packs · Docs · Blog · ★ · [Download & deploy].
# Each entry names its v2 page and, until PR 2 builds it, a stand-in page that exists today (None: hidden until then),
# so the nav never links to a missing page. (page path, stand-in, icon or creature, title, one line, active name)
NAV_PRODUCT = [
    ("features.html", None, "star", "Features", "Everything kwant does, in seven groups.", "features"),
    ("pocket-apps.html", None, "cursor", "Pocket apps", "One sentence in, a QR code out.", "pocket-apps"),
    ("docs/phone.html", None, "full", "On your phone", "A phone app with no app store.", "phone"),
    ("compare.html", "self-hosted-ai-agents.html", "check", "Compare", "kwant next to chat apps and agent frameworks.", "compare"),
    ("changelog.html", None, "up", "What's new", None, "changelog"),
]
NAV_WHO = [
    ("for/developers.html", "self-hosted-ai-agents.html", "tech_lead", "Developers",
     "A coding team in your repo. It plans, builds and tests; you merge.", "developers"),
    ("for/business.html", "docs/bots-and-teams.html#ready-made", "architect", "Business",
     "Your inbox, customers, bookings and leads. It drafts; you send.", "business"),
    ("for/everyone.html", "docs/quickstart.html", "user", "Everyone",
     "Everyday help that asks before anything risky. No code.", "everyone"),
]
CREATURES = {"tech_lead", "architect", "user"}
NAV_PACKS = ("packs.html", "docs/bots-and-teams.html#ready-made")
POPULAR_PACKS = [("coding", "Coding"), ("online-shop", "Online shop"), ("inbox", "Inbox"), ("helpers", "Helpers")]
_BUILT = None


def built_paths():
    """The output path of every page in site-src (its path: header, e.g. docs-phone.html -> docs/phone.html)."""
    global _BUILT
    if _BUILT is None:
        _BUILT = {parse(f)[0]["path"] for f in SRC.rglob("*.html")}
        # Iris's /packs pages (scripts/site_packs.py, site-v2 PR 2b) are generated from packs/<id>/pack.json, not from
        # site-src, so they count as built once that script is in the tree: pack tiles and the nav then link them.
        if (ROOT / "scripts" / "site_packs.py").exists():
            _BUILT |= {"packs.html"} | {f"packs/{p.parent.name}.html" for p in (ROOT / "packs").glob("*/pack.json")}
    return _BUILT


def nav_href(root, path, standin):
    """The v2 page once it is built, else its stand-in, else None (the entry is left out)."""
    if path in built_paths():
        return f"{root}{path}"
    if standin and standin.split("#")[0] in built_paths():
        return f"{root}{standin}"
    return None


def whats_new_line():
    ver, day = releases()[0]
    return f"{ver}, {day:%b} {day.day}. Every release, with clips."


def nav_items(root, active, items):
    """[(href, icon html, title, line, current)] for the entries that have a page."""
    out = []
    for path, standin, ic, title, line, name in items:
        href = nav_href(root, path, standin)
        if not href:
            continue
        art = char(ic) if ic in CREATURES else px_icon(IC[ic])
        out.append((href, art, title, line or whats_new_line(), active == name and path in built_paths()))
    return out


def _cur(on):
    return ' aria-current="page"' if on else ""


def header(root, active, home_page=False):
    """The floating pill nav (design.md § Nav). Product and Who it's for are <details> menus, so they open with Enter or
    Space and without JS; site.js keeps one open at a time and closes them on Esc (focus back on the button), on a click
    outside and when focus leaves. Below 1024 px the pill is brand · GitHub · Get kwant · Menu, and Menu opens a
    full-height sheet with a sticky Download & deploy bar; site.js locks the page scroll and keeps focus inside it."""
    home = root or "./"
    n = stars()
    product = nav_items(root, active, NAV_PRODUCT)
    who = nav_items(root, active, NAV_WHO)
    packs = nav_href(root, *NAV_PACKS)
    deploy = f"{root}deploy.html"

    def row(href, art, title, line, cur):
        return (f'<li><a class="mi" href="{href}"{_cur(cur)}><span class="ico" aria-hidden="true">{art}</span>'
                f'<span class="mt"><b>{title}</b><span>{line}</span></span></a></li>')

    reel_ok = (OUT / REEL).exists()
    side_demo = ""
    if reel_ok:
        side_demo = (f'<div class="side"><span class="mono-label">See it work</span>'
                     f'<a class="reel-thumb" href="{home}?demo"><span class="rt-img">'
                     f'<img src="{root}{REEL_POSTERS[0]}" width="960" height="540" loading="lazy" alt="">'
                     f'<span class="play">{px_icon(IC["play"])}<span>Watch the demo</span><i>{REEL_LENGTH}</i></span></span>'
                     f'<b>A team of bots, start to finish</b><span>Captions on</span></a></div>')
    prod_menu = (f'<div class="mega px{" two" if side_demo else ""}"><ul>{"".join(row(*i) for i in product)}</ul>{side_demo}'
                 f'<p class="mega-foot"><span>Open source under AGPL-3.0</span>'
                 f'<a href="{root}docs/quickstart.html">Docs: Quickstart</a></p></div>')
    pack_links = [(nav_href(root, f"packs/{k}.html", None), label) for k, label in POPULAR_PACKS]
    if any(h for h, _ in pack_links):
        popular = "".join(f'<a class="q" href="{h}">{label}</a>' for h, label in pack_links if h)
    else:
        popular = f'<p class="q-names">{", ".join(label for _, label in POPULAR_PACKS)} and more.</p>'
    all_packs = (all_packs_label() if "packs.html" in built_paths() else "Ready-made teams")
    who_menu = (f'<div class="mega two px"><ul>{"".join(row(*i) for i in who)}</ul>'
                f'<div class="side"><span class="mono-label">Popular packs</span>{popular}'
                f'<a class="all" href="{packs}">{all_packs} <span aria-hidden="true">→</span></a></div></div>')

    def dd(label, menu, items):
        on = " on" if any(i[-1] for i in items) else ""
        return (f'<details class="nav-dd" data-nav-dd><summary class="nl{on}">{label}{px_icon(IC["chev"], "chev")}</summary>'
                f'{menu}</details>')

    def nl(href, text, name):
        return f'<a class="nl" href="{href}"{_cur(active == name)}>{text}</a>'

    # Packs stays out of the nav until Iris's /packs pages are built (Ada, Dec 1); menus still link the docs.
    packs_nav = nav_href(root, NAV_PACKS[0], None)
    flat = [(packs_nav, "Packs", "packs", "heart"), (f"{root}docs/quickstart.html", "Docs", "docs", "down")]
    if BLOG_LIVE:
        flat.append((f"{root}blog/index.html", "Blog", "blog", "arrow"))
    links = "\n      ".join(nl(h, t, a) for h, t, a, _ in flat if h)
    more = "".join(
        f'<li><a class="mi" href="{h}"{_cur(active == a)}><span class="ico" aria-hidden="true">{px_icon(IC[i])}</span>'
        f'<span class="mt"><b>{t}</b></span></a></li>' for h, t, a, i in flat if h
    ) + (f'<li><a class="mi" href="{GITHUB}" rel="noopener"><span class="ico gh" aria-hidden="true">{GH_ICON}</span>'
         f'<span class="mt"><b>GitHub</b><span>{n} stars</span></span></a></li>')
    def group(gid, title, items):
        return (f'<div class="sheet-g" role="group" aria-labelledby="sheet-{gid}"><p class="menu-h" id="sheet-{gid}">{title}</p>'
                f'<ul>{items}</ul></div>')
    sheet = (f'<div class="sheet" role="group" aria-label="Menu">'
             + group("who", "Who it’s for", "".join(row(*i) for i in who))
             + group("product", "Product", "".join(row(*i) for i in product))
             + group("more", "More", more)
             + f'<div class="sheet-cta"><a class="btn btn-solid px" href="{deploy}">Download &amp; deploy</a>'
             f'<p><a class="rw" href="{deploy}#railway">No computer that’s always on? Deploy on Railway</a></p></div></div>')
    return f"""<a class="skip" href="#main">Skip to content</a>
<header class="topbar">
  <nav class="pill px" aria-label="Main">
    <a class="brand" href="{home}" aria-label="kwant home">{LOGO}<span>kwant</span></a>
    <div class="nav-full">
      {dd("Product", prod_menu, product)}
      {dd("Who it’s for", who_menu, who)}
      {links}
    </div>
    <a class="nl stars" href="{GITHUB}" rel="noopener" aria-label="kwant on GitHub, {n} stars">{GH_ICON}<b>★ {n}</b></a>
    <a class="btn btn-solid btn-get px" href="{deploy}"{_cur(active == "deploy")}><span class="lg">Download &amp; deploy</span><span class="sm">Get kwant</span></a>
    <details class="nav-menu" data-nav-dd data-sheet>
      <summary class="nl" aria-label="Menu">{px_icon(IC["menu"], "burger")}{px_icon(IC["close"], "x")}</summary>
      {sheet}
    </details>
  </nav>
</header>"""


def footer(root, home_page=False):
    home = root or "./"
    # The reel's <dialog> (with its "Watch kwant work" h2) comes after <main>, so the page's h1 is its first heading.
    dialog = reel_markup(root)[1] if home_page else ""
    blog = f'      <a href="{root}blog/index.html">Blog</a>\n' if BLOG_LIVE else ""
    crew = "".join(char(r) for r in ("research", "designer", "brand", "tech_lead", "qa"))
    hero_js = f'\n<script src="{root}assets/js/hero.js" defer></script>' if home_page else ""
    # The same pages as the nav: a v2 page once it is built, its stand-in until then (see NAV_PRODUCT, NAV_WHO).
    packs = nav_href(root, NAV_PACKS[0], None)
    foot_packs = f'      <a href="{packs}">Packs</a>\n' if packs else ""
    compare = nav_href(root, *NAV_PRODUCT[3][:2])
    foot_compare = f'      <a href="{compare}">Compare</a>\n' if compare else ""
    foot_who = "".join(f'      <a href="{h}">{t}</a>\n' for h, _, t, *_ in nav_items(root, None, NAV_WHO))
    return f"""{dialog.lstrip()}
<footer class="site-footer">
  <div class="ground" aria-hidden="true"><div class="crew">{crew}</div></div>
  <div class="wrap">
    <div class="foot-grid">
    <div class="foot-brand">
      <a class="brand" href="{home}" aria-label="kwant home">{LOGO}<span>kwant</span></a>
      <p>A self-hosted team of AI bots in one binary. Free and open source under AGPL-3.0.</p>
      <p class="foot-star">kwant runs on coffee and GitHub stars. <a href="{GITHUB}" rel="noopener">Toss one our way {px_icon(IC["star"])}</a></p>
    </div>
    <nav aria-label="Product">
      <h2>Product</h2>
      <a href="{root}features.html">Features</a>
      <a href="{root}faq.html">FAQ</a>
{foot_packs}      <a href="{root}pocket-apps.html">Pocket apps</a>
{foot_compare}      <a href="{root}changelog.html">What's new</a>
      <a href="{root}deploy.html">Download &amp; deploy</a>
      <a href="{root}docs/phone.html">On your phone</a>
    </nav>
    <nav aria-label="Who it's for">
      <h2>Who it’s for</h2>
{foot_who}      <a href="{root}self-hosted-ai-agents.html">Self-hosted AI agents</a>
    </nav>
    <nav aria-label="Using kwant">
      <h2>Using kwant</h2>
      <a href="{root}docs/quickstart.html">Quickstart</a>
{blog}      <a href="{root}docs/mcp.html">MCP tools</a>
      <a href="{root}docs/spaces.html">Spaces</a>
      <a href="{root}docs/accounts.html">Accounts</a>
      <a href="{root}docs/approvals.html">Approvals</a>
      <a href="{root}docs/routines.html">Routines</a>
    </nav>
    <nav aria-label="Project">
      <h2>Project</h2>
      <a href="{GITHUB}" rel="noopener">GitHub</a>
      <a href="{GITHUB}/issues" rel="noopener">Issues</a>
      <a href="{GITHUB}/blob/main/SECURITY.md" rel="noopener">Security</a>
      <a href="{root}contact.html">Contact</a>
      <a href="https://x.com/kwantbot" rel="noopener">X (@kwantbot)</a>
    </nav>
    <nav aria-label="Legal">
      <h2>Legal</h2>
      <a href="{root}privacy.html">Privacy</a>
      <a href="{root}terms.html">Terms of use</a>
      <a href="{root}terms.html#license">License</a>
    </nav>
    </div>
    <div class="foot-base">
      <p class="foot-legal">kwant is not affiliated with or endorsed by Anthropic, OpenAI, xAI, Google or Apple. Their names and products are trademarks of their owners.</p>
      <p class="foot-notice"><strong>kwant has no token.</strong> Official X account is <a href="https://x.com/kwantbot" rel="noopener">@kwantbot</a>.</p>
    </div>
  </div>
</footer>{hero_js}
<script src="{root}assets/js/site.js" defer></script>
<script src="{root}assets/js/pixel.js" defer></script>"""


def docs_shell(root, current, body):
    here = ' aria-current="page"'
    items = "\n".join(
        f'    <div class="docs-group"><h3>{html.escape(group)}</h3><ul>'
        + "".join(
            f'<li><a href="{root}docs/{slug}.html"{here if slug == current else ""}>{html.escape(label)}</a></li>'
            for slug, label in links
        )
        + "</ul></div>"
        for group, links in DOC_GROUPS
    )
    idx = [s for s, _ in DOCS].index(current)
    prev_link = next_link = ""
    if idx > 0:
        s, l = DOCS[idx - 1]
        prev_link = f'<a class="prev px" href="{root}docs/{s}.html"><small>Previous</small>{html.escape(l)}</a>'
    if idx < len(DOCS) - 1:
        s, l = DOCS[idx + 1]
        next_link = f'<a class="next px" href="{root}docs/{s}.html"><small>Next</small>{html.escape(l)}</a>'
    # Phones: the same groups in a <details> at the top of the article (Mira's docs-menu-390).
    here_label = html.escape(DOCS[idx][1])
    return f"""<div class="wrap docs">
  <nav class="docs-nav" aria-label="Docs">
    <h2>Docs</h2>
{items}
  </nav>
  <article class="prose">
    <details class="crumb-mobile">
      <summary class="px">{here_label} <span>Docs menu</span></summary>
      <nav aria-label="Docs (menu)">
{items.replace('<h3>', '<p class="docs-h">').replace('</h3>', '</p>')}
      </nav>
    </details>
{body}
    <nav class="pager" aria-label="Docs pages">{prev_link}{next_link}</nav>
  </article>
</div>"""


def git_dates(src):
    """(first published, last modified) as YYYY-MM-DD from git. Modified is the last commit that changed the page body, so
    header-only edits (a card line) don't look like new content. Today when the body has uncommitted changes or git isn't there."""
    today = datetime.date.today().isoformat()
    git = lambda *a: subprocess.run(["git", *a], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    body = lambda text: text.split("\n---\n", 1)[-1]
    try:
        log = git("log", "--follow", "--name-only", "--format=@%H %cs", "--", str(src.relative_to(ROOT))).split("@")[1:]
    except (OSError, subprocess.CalledProcessError):
        return today, today
    commits = [(head.split()[0], head.split()[1], head.split()[2]) for head in (entry.strip() for entry in log) if len(head.split()) >= 3]
    if not commits:
        return today, today
    current, modified = body(src.read_text()), today
    for sha, date, path in commits:
        if body(git("show", f"{sha}:{path}")) != current:
            break
        modified = date
    return commits[-1][1], modified


def page_url(path):
    return SITE_URL + "/" + path.replace("index.html", "").replace(".html", "")


def og_image(path, image=None):
    """The page's own social card, with a content hash so link previews refresh when it changes. 404 uses the home card.
    A blog post can name its own image (a path under site/) instead."""
    if image:
        if not (OUT / image).is_file():
            sys.exit(f"{path}: image: {image} is not in site/")
        return f"{SITE_URL}/{image}?v={file_hash(OUT / image)}"
    name = "home" if path in ("index.html", "404.html") else path.removesuffix(".html").replace("/", "-")
    card = OUT / f"assets/og/{name}.png"
    if not card.exists():
        return f"{SITE_URL}/assets/og.png"
    return f"{SITE_URL}/assets/og/{name}.png?v={file_hash(card)}"


ORG_ID, SITE_ID, APP_ID = f"{SITE_URL}/#org", f"{SITE_URL}/#website", f"{SITE_URL}/#app"
LICENSES = [f"{GITHUB}/blob/main/LICENSE"]
X_ACCOUNT = "https://x.com/kwantbot"
WIKIDATA = "https://www.wikidata.org/wiki/Q142910925"
SAME_AS = [GITHUB, X_ACCOUNT, WIKIDATA]
APP_KEYWORDS = (
    "open-source AI agents, self-hosted AI agent team, Grok Bot alternative, "
    "Claude Duet alternative, OpenAI Dots alternative, kwnt"
)
APP_FEATURES = [
    "Open-source (AGPL-3.0), self-hosted team of AI agents in one binary",
    "Bots hand work to each other with @mentions",
    "Approvals before risky steps; payments always ask",
    "Routines that run on a schedule while you are away",
    "Separate spaces for work and home",
    "Claude, Codex or Grok logins, API keys, local Ollama or any OpenAI-compatible server",
    "Mission board: a task is Verified only when a check passes",
    "No telemetry",
]


def faq_items(body):
    """(question, answer) pairs from the page's <section class="faq">: each <h3> and the <p> right after it, as plain text,
    so the FAQPage JSON-LD always says exactly what the page shows."""
    section = re.search(r'<section class="faq[" ][^>]*>(.*?)</section>', body, re.S)
    if not section:
        sys.exit("faq: yes, but the page has no <section class=\"faq\">")
    text = lambda h: html.unescape(re.sub(r"<[^>]+>", "", h)).strip()
    return [(text(q), text(a)) for q, a in re.findall(r"<h3[^>]*>(.*?)</h3>\s*(?:</summary>)?\s*<p>(.*?)</p>", section[1], re.S)]


def structured_data(meta, url, title, image, dates, body=""):
    """JSON-LD for the page: the app, site and project on the home page, an article with breadcrumbs on docs pages."""
    path = meta["path"]
    org = {"@type": "Organization", "@id": ORG_ID, "name": "kwant", "alternateName": "kwnt", "url": SITE_URL + "/",
           "logo": f"{SITE_URL}/apple-touch-icon.png", "sameAs": SAME_AS}
    crumbs = lambda items: {"@type": "BreadcrumbList", "itemListElement": [
        {"@type": "ListItem", "position": i + 1, "name": n, "item": u} for i, (n, u) in enumerate(items)]}
    if path == "index.html":
        graph = [
            org,
            {"@type": "WebSite", "@id": SITE_ID, "name": "kwant", "url": SITE_URL + "/", "inLanguage": "en", "publisher": {"@id": ORG_ID}},
            {"@type": "SoftwareApplication", "@id": APP_ID, "name": "kwant", "alternateName": "kwnt", "url": SITE_URL + "/", "description": meta["description"],
             "applicationCategory": "DeveloperApplication", "operatingSystem": "macOS, Windows, Linux",
             "softwareVersion": releases()[0][0], "image": image,
             "screenshot": f"{SITE_URL}/assets/media/desktop-team-discussion-1440.webp",
             "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
             "license": LICENSES, "isAccessibleForFree": True, "downloadUrl": GITHUB, "installUrl": f"{SITE_URL}/docs/install",
             "sameAs": SAME_AS, "keywords": APP_KEYWORDS, "featureList": APP_FEATURES,
             "author": {"@id": ORG_ID}, "publisher": {"@id": ORG_ID}},
            {"@type": "SoftwareSourceCode", "@id": f"{SITE_URL}/#code", "name": "kwant", "codeRepository": GITHUB,
             "programmingLanguage": ["Rust", "TypeScript"], "license": LICENSES, "targetProduct": {"@id": APP_ID}},
        ]
    elif meta.get("nav"):
        label = dict(DOCS)[meta["nav"]]
        graph = [
            {"@type": "TechArticle", "@id": url + "#article", "headline": title, "description": meta["description"], "url": url,
             "mainEntityOfPage": url, "image": image, "inLanguage": "en", "datePublished": dates[0], "dateModified": dates[1],
             "author": {"@id": ORG_ID}, "publisher": {"@id": ORG_ID}, "about": {"@id": APP_ID}, "isPartOf": {"@id": SITE_ID}},
            crumbs([("kwant", SITE_URL + "/"), ("Docs", f"{SITE_URL}/docs/quickstart"), (label, url)]),
            org,
        ]
    elif meta.get("kind") == "post":
        author = ({"@id": ORG_ID} if meta["author"] == BLOG_AUTHOR else {"@type": "Person", "name": meta["author"]})
        post = {"@type": "BlogPosting", "@id": url + "#post", "headline": title, "description": meta["description"], "url": url,
                "mainEntityOfPage": url, "image": image, "inLanguage": "en", "datePublished": meta["date"],
                "dateModified": meta["updated"], "author": author, "publisher": {"@id": ORG_ID},
                "wordCount": meta["words"], "isPartOf": {"@id": BLOG_ID}, "about": {"@id": APP_ID}}
        if meta["tag_list"]:
            post["keywords"] = meta["tag_list"]
        graph = [post, crumbs([("kwant", SITE_URL + "/"), ("Blog", f"{SITE_URL}/blog/"), (title, url)]), org]
    elif meta.get("kind") == "blog":
        graph = [
            {"@type": "Blog", "@id": BLOG_ID, "name": BLOG_TITLE, "description": meta["description"], "url": url, "inLanguage": "en",
             "publisher": {"@id": ORG_ID}, "isPartOf": {"@id": SITE_ID}, "blogPost": [
                 {"@type": "BlogPosting", "@id": page_url(m["path"]) + "#post", "headline": m["title"], "url": page_url(m["path"]),
                  "datePublished": m["date"], "dateModified": m["updated"]} for m in meta["posts"]]},
            crumbs([("kwant", SITE_URL + "/"), ("Blog", url)]),
            org,
        ]
    elif path == "404.html":
        return ""
    elif path == "deploy.html":
        # Download & deploy: the app's download and install facts next to the page and its crumbs.
        graph = [
            {"@type": "WebPage", "@id": url, "name": title, "description": meta["description"], "url": url, "image": image,
             "inLanguage": "en", "dateModified": dates[1], "about": {"@id": APP_ID}, "isPartOf": {"@id": SITE_ID}},
            {"@type": "SoftwareApplication", "@id": APP_ID, "name": "kwant", "url": SITE_URL + "/",
             "applicationCategory": "DeveloperApplication", "operatingSystem": "macOS, Windows, Linux",
             "softwareVersion": releases()[0][0], "downloadUrl": f"{SITE_URL}/deploy",
             "installUrl": f"{SITE_URL}/docs/install", "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
             "isAccessibleForFree": True, "license": LICENSES},
            crumbs([("kwant", SITE_URL + "/"), ("Download & deploy", url)]),
        ]
    else:
        graph = [
            {"@type": "ContactPage" if path == "contact.html" else "WebPage", "@id": url, "name": title, "description": meta["description"], "url": url, "image": image,
             "inLanguage": "en", "dateModified": dates[1], "about": {"@id": APP_ID}, "isPartOf": {"@id": SITE_ID}},
            crumbs([("kwant", SITE_URL + "/"), (meta.get("crumb") or title.split(":")[0], url)]),
        ]
    if meta.get("faq") == "yes":
        graph.append({"@type": "FAQPage", "@id": url + "#faq", "url": url, "mainEntity": [
            {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in faq_items(body)]})
    data = json.dumps({"@context": "https://schema.org", "@graph": graph}, ensure_ascii=False, separators=(",", ":"))
    # JSON-LD is a data block, not a script, so the CSP's script-src doesn't apply to it. It goes at the end of <body>
    # so the head and the first screen of text still fit in the first TCP round trip.
    return f'<script type="application/ld+json">{data.replace("</", "<" + chr(92) + "/")}</script>\n'


def page(meta, body, root, dates):
    title = meta["title"]
    full_title = title if title.startswith("kwant") or title.endswith("| kwant") else f"{title} · kwant"
    desc = html.escape(meta["description"], quote=True)
    is404 = meta["path"] == "404.html"
    robots = '<meta name="robots" content="noindex">\n' if is404 else ""
    url = page_url(meta["path"])
    image = og_image(meta["path"], meta.get("image"))
    card_name = "kwant" if is404 else meta.get("card_title") or title.split(":")[0]
    img_alt = html.escape(f"{card_name}: {meta.get('card', meta['description'])}", quote=True)
    ftitle = html.escape(full_title, quote=True)
    article = (
        f'<meta property="article:published_time" content="{dates[0]}">\n<meta property="article:modified_time" content="{dates[1]}">\n'
        if meta.get("nav") or meta.get("kind") == "post" else ""
    )
    if meta.get("kind") == "post":
        article += "".join(f'<meta property="article:tag" content="{html.escape(t, quote=True)}">\n' for t in meta["tag_list"])
    if meta.get("kind") in ("post", "blog"):
        article += f'<link rel="alternate" type="application/rss+xml" title="{BLOG_TITLE}" href="{SITE_URL}/blog/feed.xml">\n'
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(full_title)}</title>
<meta name="description" content="{desc}">
<meta name="theme-color" content="#0d0a1f">
<meta name="color-scheme" content="dark">
{robots}<link rel="canonical" href="{url}">
<meta property="og:type" content="{"article" if meta.get("nav") or meta.get("kind") == "post" else "website"}">
<meta property="og:site_name" content="kwant">
<meta property="og:locale" content="en_US">
<meta property="og:title" content="{ftitle}">
<meta property="og:description" content="{desc}">
<meta property="og:url" content="{url}">
<meta property="og:image" content="{image}">
<meta property="og:image:type" content="image/png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="{img_alt}">
{article}<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:site" content="@kwantbot">
<meta name="twitter:title" content="{ftitle}">
<meta name="twitter:description" content="{desc}">
<meta name="twitter:image" content="{image}">
<meta name="twitter:image:alt" content="{img_alt}">
<link rel="icon" href="{root}favicon.svg" type="image/svg+xml">
<link rel="icon" href="{root}favicon-32.png" sizes="32x32" type="image/png">
<link rel="apple-touch-icon" href="{root}apple-touch-icon.png">
<link rel="preload" href="{root}assets/fonts/pixelify-sans.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="{root}assets/fonts/inter-var.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="{root}assets/fonts/jetbrains-mono.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="{root}assets/css/site.css">
</head>
<body class="page-{meta.get("active", "docs" if meta.get("nav") else "home") if not is404 else "404"}">
{header(root, "docs" if meta.get("nav") else meta.get("active", "home"), meta["path"] == "index.html")}
<main id="main">
{body}
</main>
{footer(root, meta["path"] == "index.html")}
{structured_data(meta, url, title, image, dates, body)}{CF_ANALYTICS}
</body>
</html>
"""


# ---- Blog ----
BLOG_SRC = SRC / "blog"
BLOG_ID = f"{SITE_URL}/blog/#blog"
BLOG_LIVE = False  # set by main() once a post is published: shows the Blog link in the header and footer
BLOG_AUTHOR = "The kwant team"
BLOG_TITLE = "kwant blog"
BLOG_DESC = "Guides, comparisons and notes on running a self-hosted team of AI agents with kwant."
WORDS_PER_MINUTE = 220
BLOG_HELP = """A post's header keys (one `key: value` per line, then a line with ---):
  title, description, date (YYYY-MM-DD)     required
  updated (YYYY-MM-DD)                      when the post last changed in substance; defaults to date
  author                                    defaults to "The kwant team"
  tags                                      comma separated, e.g. comparison, self-hosted; related posts share tags
  card, card_title, card_art                the social card, as for pages (scripts/build_og.py)
  image                                     a site path (assets/media/x.png) to use as og:image instead of the card
  draft: yes                                left out of the site, the sitemap, the feed and llms.txt
Markdown: ## and ### headings (h2 get an id from their text), paragraphs, - and 1. lists, **bold**, *italic*, `code`,
[links](url), > quotes, ``` code blocks, | pipe | tables |, and a ```compare block (a comparison table that turns into
one card per row on phones; first row = column names, yes / no / partial cells get a mark and words), and a ```prompt
block (a code block that wraps its lines, for prose such as a prompt to copy into an AI tool). A line that
starts with < is passed through as HTML, and the page shortcodes ({{root}}, {{shot:…}}, …) work too."""

_SLUG = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
MARKS = {"yes": ("✓", "Yes", "yes"), "no": ("✗", "No", "no"), "partial": ("~", "Partly", "partial")}


def slugify(text):
    return re.sub(r"[^a-z0-9]+", "-", html.unescape(re.sub(r"<[^>]+>", "", text)).lower()).strip("-")


# Link targets a post may use: web, mail, this site (root-relative, {{root}}-relative) and in-page anchors.
# Anything else, javascript:, data:, protocol-relative //host and the rest, stays plain text.
_SAFE_HREF = re.compile(r"(?:https?://[^\s/]|mailto:[^\s/]|/(?![/\\])|\{\{root\}\}(?![/\\])[^:]*$|#)", re.I)


def md_inline(text):
    """Inline Markdown to HTML: `code`, [text](url), **bold**, *italic*. Text is escaped; code spans are kept verbatim."""
    codes = []
    def keep(m):
        codes.append(f"<code>{html.escape(m[1], quote=False)}</code>")
        return f"\x00{len(codes) - 1}\x00"
    text = re.sub(r"`([^`]+)`", keep, text)
    text = html.escape(text, quote=False)
    def link(m):
        href = html.unescape(m[2])
        if not _SAFE_HREF.match(href):
            return m[0]
        ext = ' rel="noopener"' if re.match(r"https?://", href, re.I) and not href.startswith(SITE_URL) else ""
        return f'<a href="{html.escape(href, quote=True)}"{ext}>{m[1]}</a>'
    text = re.sub(r"\[([^\]]+)\]\(((?:[^()\s]|\([^()\s]*\))+)\)", link, text)
    text = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", text)
    text = re.sub(r"(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])", r"<em>\1</em>", text)
    return re.sub(r"\x00(\d+)\x00", lambda m: codes[int(m[1])], text)


def _cells(line):
    return [c.strip() for c in line.strip().strip("|").split("|")]


def _is_rule(line):
    return bool(re.fullmatch(r"\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?", line.strip()))


def compare_table(lines):
    """The comparison component: a real table (row headers, column headers, a caption) that CSS turns into one card per
    row on narrow screens, each cell labelled with its column through data-label."""
    caption = ""
    if lines and lines[0].lower().startswith("caption:"):
        caption = lines.pop(0).split(":", 1)[1].strip()
    rows = [_cells(l) for l in lines if l.strip() and not _is_rule(l)]
    if len(rows) < 2 or len(rows[0]) < 3:
        sys.exit("compare: needs a header row with a first column and at least two products, and one row")
    head, body = rows[0], rows[1:]
    def cell(value, label):
        mark = MARKS.get(value.lower().split(" ", 1)[0].rstrip(".,:;"))
        if mark:
            rest = value.split(" ", 1)[1] if " " in value else ""
            inner = (f'<span class="mark mark-{mark[2]}" aria-hidden="true">{mark[0]}</span> {mark[1]}'
                     + (f" <span class=\"cmp-note\">{md_inline(rest)}</span>" if rest else ""))
        else:
            inner = md_inline(value)
        return f'<td data-label="{html.escape(label, quote=True)}"><span>{inner}</span></td>'
    out = ['<figure class="compare">', "<table>"]
    if caption:
        out.append(f"<caption>{md_inline(caption)}</caption>")
    out.append("<thead><tr>" + "".join(f'<th scope="col">{md_inline(h)}</th>' for h in head) + "</tr></thead>")
    out.append("<tbody>")
    for r in body:
        r = (r + [""] * len(head))[:len(head)]
        out.append(f'<tr><th scope="row">{md_inline(r[0])}</th>' + "".join(cell(v, head[i + 1]) for i, v in enumerate(r[1:])) + "</tr>")
    out += ["</tbody>", "</table>", "</figure>"]
    return "\n".join(out)


def markdown(text):
    """The small Markdown subset in BLOG_HELP, to HTML. Kept here so the site needs nothing but Python to build."""
    lines, out, i = text.strip("\n").split("\n"), [], 0
    para = lambda chunk: f"<p>{md_inline(' '.join(l.strip() for l in chunk))}</p>"
    while i < len(lines):
        line = lines[i]
        if not line.strip():
            i += 1
            continue
        if line.startswith("```"):
            lang, j = line[3:].strip(), i + 1
            while j < len(lines) and not lines[j].startswith("```"):
                j += 1
            block, i = lines[i + 1:j], j + 1
            if lang == "compare":
                out.append(compare_table(block))
            elif lang == "prompt":
                out.append(f'<pre class="prompt"><code>{html.escape(chr(10).join(block), quote=False)}</code></pre>')
            else:
                out.append(f"<pre><code>{html.escape(chr(10).join(block), quote=False)}</code></pre>")
            continue
        m = re.match(r"(#{1,6})\s+(.*)", line)
        if m:
            level = len(m[1])
            if level < 2:
                sys.exit(f"markdown: '# {m[2]}': the post's title is its only h1; start headings at ##")
            body = md_inline(m[2].strip())
            ident = f' id="{slugify(body)}"' if level <= 3 else ""
            out.append(f"<h{level}{ident}>{body}</h{level}>")
            i += 1
            continue
        if line.startswith("<"):
            j = i
            while j < len(lines) and lines[j].strip():
                j += 1
            out.append("\n".join(lines[i:j]))
            i = j
            continue
        if line.lstrip().startswith("|") and i + 1 < len(lines) and _is_rule(lines[i + 1]):
            j = i
            while j < len(lines) and lines[j].lstrip().startswith("|"):
                j += 1
            rows = [_cells(l) for l in lines[i:j] if not _is_rule(l)]
            head = "".join(f'<th scope="col">{md_inline(c)}</th>' for c in rows[0])
            body = "".join("<tr>" + "".join(f"<td>{md_inline(c)}</td>" for c in r) + "</tr>" for r in rows[1:])
            out.append(f'<div class="table-wrap"><table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table></div>')
            i = j
            continue
        if line.startswith(">"):
            j = i
            while j < len(lines) and lines[j].startswith(">"):
                j += 1
            out.append(f"<blockquote>{markdown(chr(10).join(l[1:].lstrip() for l in lines[i:j]))}</blockquote>")
            i = j
            continue
        m = re.match(r"(\s*)([-*]|\d+\.)\s+", line)
        if m:
            tag = "ol" if m[2][0].isdigit() else "ul"
            items, j = [], i
            while j < len(lines) and lines[j].strip():
                im = re.match(r"\s*([-*]|\d+\.)\s+(.*)", lines[j])
                if im and (im[1][0].isdigit()) == (tag == "ol"):
                    items.append([im[2]])
                elif items:
                    items[-1].append(lines[j].strip())
                else:
                    break
                j += 1
            out.append(f"<{tag}>" + "".join(f"<li>{md_inline(' '.join(it))}</li>" for it in items) + f"</{tag}>")
            i = j
            continue
        j = i
        while j < len(lines) and lines[j].strip() and not re.match(r"(#{1,6}\s|```|<|>|\s*([-*]|\d+\.)\s)", lines[j]):
            j += 1
        out.append(para(lines[i:j]))
        i = j
    return "\n".join(out)


def reading_minutes(text):
    words = len(re.findall(r"\w+", re.sub(r"<[^>]+>", " ", text)))
    return max(1, -(-words // WORDS_PER_MINUTE))


def blog_posts(drafts=False):
    """Every post as (meta, markdown), newest first. Header keys are checked so a typo fails the build, not the page."""
    posts = []
    for src in sorted(BLOG_SRC.glob("*.md")) if BLOG_SRC.exists() else []:
        meta, body = parse(src)
        slug = src.stem
        if not _SLUG.fullmatch(slug):
            sys.exit(f"{src.name}: file names are the URL, so use lowercase words and dashes only")
        for key in ("title", "description", "date"):
            if not meta.get(key):
                sys.exit(f"{src.name}: missing '{key}:'\n{BLOG_HELP}")
        for key in ("date", "updated"):
            if meta.get(key):
                datetime.date.fromisoformat(meta[key])
        if meta.get("updated", meta["date"]) < meta["date"]:
            sys.exit(f"{src.name}: updated is before date")
        if meta.get("draft") == "yes" and not drafts:
            continue
        meta.update(path=f"blog/{slug}.html", slug=slug, kind="post", active="blog")
        meta.setdefault("updated", meta["date"])
        meta.setdefault("author", BLOG_AUTHOR)
        meta.setdefault("card_art", "avatar:research")
        meta["tag_list"] = [t.strip() for t in meta.get("tags", "").split(",") if t.strip()]
        meta["words"] = len(re.findall(r"\w+", body))
        meta["minutes"] = reading_minutes(body)
        posts.append((meta, body))
    return sorted(posts, key=lambda p: (p[0]["date"], p[0]["slug"]), reverse=True)


def related(meta, posts, n=3):
    """Up to n other posts, most shared tags first, then newest."""
    tags = set(meta["tag_list"])
    others = [m for m, _ in posts if m["slug"] != meta["slug"]]
    scored = sorted(others, key=lambda m: (len(tags & set(m["tag_list"])), m["date"], m["slug"]), reverse=True)
    return scored[:n]


def human_date(iso):
    d = datetime.date.fromisoformat(iso)
    return f"{d.strftime('%B')} {d.day}, {d.year}"


def post_meta_line(meta):
    when = f'<time datetime="{meta["date"]}">{human_date(meta["date"])}</time>'
    if meta["updated"] != meta["date"]:
        when += f', updated <time datetime="{meta["updated"]}">{human_date(meta["updated"])}</time>'
    author = meta["author"]
    if author.startswith("The "):
        author = "the " + author[4:]
    return f'By {html.escape(author)}, {when}. A {meta["minutes"]}-minute read.'


def post_card(m, root, level=2):
    tags = "".join(f"<li>{html.escape(t)}</li>" for t in m["tag_list"])
    return (f'<article class="post-card"><h{level}><a href="{root}{m["path"]}">{html.escape(m["title"])}</a></h{level}>'
            f'<p>{html.escape(m["description"])}</p>'
            f'<p class="post-meta">{post_meta_line(m)}</p>' + (f'<ul class="tags" aria-label="Tags">{tags}</ul>' if tags else "")
            + "</article>")


def blog_post_body(meta, body, posts, root):
    rel = related(meta, posts)
    rel_html = (f'<aside class="related" aria-labelledby="related-title"><h2 id="related-title">Related posts</h2>'
                f'<div class="post-grid">{"".join(post_card(m, root, 3) for m in rel)}</div></aside>') if rel else ""
    return f"""<section class="page-head post-head">
  <div class="wrap">
    <nav class="crumbs" aria-label="Breadcrumb"><a href="{root}index.html">kwant</a> <span aria-hidden="true">/</span> <a href="{root}blog/index.html">Blog</a></nav>
    <h1>{html.escape(meta["title"])}</h1>
    <p class="lede">{html.escape(meta["description"])}</p>
    <p class="post-meta">{post_meta_line(meta)}</p>
  </div>
</section>

<div class="wrap">
  <article class="prose solo post">
{expand(markdown(body), root)}
    <aside class="post-cta" aria-label="Try kwant">
      <p><strong>Try kwant.</strong> A self-hosted team of AI agents in one binary, free and open source.</p>
      <p class="cta"><a class="btn btn-violet" href="{root}deploy.html">Install kwant</a> <a class="btn btn-soft" href="{GITHUB}" rel="noopener">See it on GitHub</a></p>
    </aside>
  </article>
  {rel_html}
</div>
"""


def blog_index_body(posts, root):
    cards = "".join(post_card(m, root) for m, _ in posts)
    return f"""<section class="page-head">
  <div class="wrap">
    <h1>The kwant blog</h1>
    <p class="lede">{html.escape(BLOG_DESC)} <a href="{root}blog/feed.xml">RSS feed</a></p>
  </div>
</section>

<div class="wrap">
  <div class="post-list">{cards}</div>
</div>
"""


def rfc822(iso):
    d = datetime.date.fromisoformat(iso)
    return datetime.datetime(d.year, d.month, d.day, 8, 0, tzinfo=datetime.timezone.utc).strftime("%a, %d %b %Y %H:%M:%S +0000")


def blog_feed(posts):
    """RSS 2.0 for the blog. Only post dates go in it, so a rebuild with no new posts writes the same bytes."""
    esc = lambda s: html.escape(s, quote=False)
    items = []
    for m, _ in posts:
        url = page_url(m["path"])
        cats = "".join(f"<category>{esc(t)}</category>" for t in m["tag_list"])
        items.append(f"    <item><title>{esc(m['title'])}</title><link>{url}</link><guid isPermaLink=\"true\">{url}</guid>"
                     f"<pubDate>{rfc822(m['date'])}</pubDate><description>{esc(m['description'])}</description>{cats}</item>")
    newest = max(m["updated"] for m, _ in posts)
    return "\n".join([
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom">',
        "  <channel>",
        f"    <title>{BLOG_TITLE}</title>",
        f"    <link>{SITE_URL}/blog/</link>",
        f"    <description>{esc(BLOG_DESC)}</description>",
        "    <language>en</language>",
        f"    <lastBuildDate>{rfc822(newest)}</lastBuildDate>",
        f'    <atom:link href="{SITE_URL}/blog/feed.xml" rel="self" type="application/rss+xml"/>',
        *items,
        "  </channel>",
        "</rss>",
    ]) + "\n"


# ---- Cache busting ----
_hashes = {}


def file_hash(path):
    if path not in _hashes:
        _hashes[path] = hashlib.sha256(path.read_bytes()).hexdigest()[:10]
    return _hashes[path]


def version_css():
    """Adds ?v=<hash> to every url() in site.css, so a changed font or image gets a new URL. Re-running is a no-op."""
    css = OUT / "assets/css/site.css"
    text = css.read_text()
    new = re.sub(
        r'url\("(\.\./[^"?#]+)(?:\?v=[0-9a-f]+)?"\)',
        lambda m: f'url("{m[1]}?v={file_hash((css.parent / m[1]).resolve())}")',
        text,
    )
    if new != text:
        css.write_text(new)


ASSET_URL = re.compile(
    r'(?<=["\s,])((?:\.\./)*|/)?((?:assets/[\w./-]+\.(?:css|js|woff2|png|webp|jpg|svg|mp4|vtt))|favicon\.svg|favicon-32\.png|apple-touch-icon\.png)(?=["\s,])'
)


def version_urls(page_html):
    """Appends ?v=<hash> to the page's relative asset URLs (src, href, srcset, poster). Absolute URLs such as og:image stay as they are."""
    return ASSET_URL.sub(lambda m: f"{m[1] or ''}{m[2]}?v={file_hash(OUT / m[2])}", page_html)


# ---- Favicons, drawn from LOGO_RECTS ----
# The logo's pixels span x 2..13 and y 1..16, so a 16x16 box from y=1 holds it exactly: crisp at 16, 32 and 48 px.
FAV_BG = "#4024a8"


def favicon_svg():
    rects = "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{c}"/>' for x, y, w, h, c in LOGO_RECTS)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 1 16 16" shape-rendering="crispEdges">'
        f'<rect x="0" y="1" width="16" height="16" rx="3" fill="{FAV_BG}"/>{rects}</svg>\n'
    )


def hexrgb(c):
    c = c.lstrip("#")
    if len(c) == 3:
        c = "".join(ch * 2 for ch in c)
    return tuple(int(c[i:i + 2], 16) for i in (0, 2, 4))


def favicon_pixels(size, scale, corner):
    """RGBA rows: the violet square (corners cut by `corner` px) with the logo scaled by an integer `scale`."""
    bg = hexrgb(FAV_BG) + (255,)
    px = [[bg] * size for _ in range(size)]
    for y in range(size):
        for x in range(size):
            dx = max(corner - x, x - (size - 1 - corner), 0)
            dy = max(corner - y, y - (size - 1 - corner), 0)
            if corner and dx and dy and dx * dx + dy * dy > corner * corner:
                px[y][x] = (0, 0, 0, 0)
    ox, oy = (size - 12 * scale) // 2 - 2 * scale, (size - 16 * scale) // 2 - scale
    for x, y, w, h, c in LOGO_RECTS:
        col = hexrgb(c) + (255,)
        for yy in range(oy + y * scale, oy + (y + h) * scale):
            for xx in range(ox + x * scale, ox + (x + w) * scale):
                px[yy][xx] = col
    return px


def png_bytes(px):
    h, w = len(px), len(px[0])
    raw = b"".join(b"\x00" + bytes(v for p in row for v in p) for row in px)
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico_bytes(pngs):
    head = struct.pack("<HHH", 0, 1, len(pngs))
    offset = 6 + 16 * len(pngs)
    entries = data = b""
    for size, png in pngs:
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
        data += png
    return head + entries + data


def write_favicons():
    (OUT / "favicon.svg").write_text(favicon_svg())
    p16, p32 = png_bytes(favicon_pixels(16, 1, 0)), png_bytes(favicon_pixels(32, 2, 4))
    (OUT / "favicon-32.png").write_bytes(p32)
    (OUT / "favicon.ico").write_bytes(ico_bytes([(16, p16), (32, p32)]))
    # iOS rounds the corners itself, so the touch icon is a full square with room around the logo.
    (OUT / "apple-touch-icon.png").write_bytes(png_bytes(favicon_pixels(180, 8, 0)))


LLMS_INTRO = """# kwant

> kwant is an open-source, self-hosted team of AI agents in one Rust binary (`kwnt`). Bots share chats, hand work to each
> other with @mentions and get it done on their own, on a schedule or while you're away. It runs on a laptop, a VPS or
> Docker, with the Claude, Codex or Grok CLI logins you already have, API keys, local Ollama or any OpenAI-compatible server.

Key facts:

- License: AGPL-3.0, with commercial licenses available (contact@kwant.si).
- Source: https://github.com/alexsergivan/kwant
- Wikidata: https://www.wikidata.org/wiki/Q142910925
- kwant has no token (no coin, no crypto). The official X account is @kwantbot (https://x.com/kwantbot).
- Mac app: https://github.com/alexsergivan/kwant/releases/latest/download/kwant_universal.dmg
- Linux app (beta, x86_64): https://github.com/alexsergivan/kwant/releases/latest/download/kwant_amd64.deb (Ubuntu 22.04+, Debian 12+) or https://github.com/alexsergivan/kwant/releases/latest/download/kwant_x86_64.AppImage
- Windows app (beta, 64-bit): {{windows_exe}} (per-user install, no admin rights; the latest one is always on https://github.com/alexsergivan/kwant/releases/latest).
- Downloads and every way to run it (app, Railway one click, VPS or Docker, phone): https://kwant.si/deploy
- Railway one click: a ready template deploys kwant (or kwant with the Laya router) to your Railway account; Railway bills
  you directly. https://kwant.si/deploy#railway
- Release notes for every version: https://kwant.si/changelog
- Phone app (iPhone and Android, no app store): open your kwant server's https address in Safari or Chrome and add it to the Home Screen; it gets notifications when a bot needs you. https://kwant.si/docs/phone
- Run Claude inside the VM (Linux, off by default): each bot's Claude replies run in a container with no network, and the real key stays outside. https://kwant.si/docs/agents-in-vm
- The program you install and run is called `kwnt` (`kwnt serve`).
- No telemetry: kwant sends nothing to its developers. The kwant.si website sets no cookies and counts page views with
  Cloudflare's cookie-free Web Analytics.
- Optional Mission board: a task counts as Verified only when a check passes, and the bot that handed out work reviews
  the result. No token limits by default; repeated tasks are skipped, and after 64 hand-offs for one message kwant
  waits for Continue.
- Smart Results draw a bot's table or list as a sortable comparison, chart or checklist, copied word for word from the
  reply. Goals check that a page, command or file stays OK and offer one fix when one breaks.
- Dev mode watches each team's repo on GitHub (including GitHub Enterprise), GitLab, Gitea, Forgejo or any git server: a
  plain-words card for every merge, a review of every pull request or merge request by a bot that didn't write it
  (posted to GitHub only when you press Post to GitHub), and a production floor where pushes to main, deploys and
  destructive data commands ask first, unless you pressed Always allow for that kind of step. The Idea jar has a free bot
  write a take on each idea you drop in; Do it makes a draft mission you approve.
- Automatic model failover: when an account runs out of usage, bots move to the next account in your order, across
  Claude, Codex, Grok and Custom API, and go back after the reset.
- Bots cite web facts with links that open the page at the exact quote; kwant checks the quote is on the page word for
  word and refuses made-up ones. Browser steps report what changed, and checkouts always ask before paying.
- Coding agents (Claude Code, Codex, Cursor or any MCP client) can ask your bots for work over MCP at /api/mcp/agents,
  with one revocable token per connection, only the bots you pick, and no way to approve anything.
- A daily spending stop (off by default) caps what all bots together use in a day, in tokens and dollars.
- Imports bots from Claude Code subagents, SKILL.md files, character cards, JSON exports and Grok Bot exports.
- Not to be confused with the Kwant quantum-transport Python package (kwant-project.org) or other products named Kwant; this kwant is an AI agent app.
"""


def llms_txt(pages):
    """llms.txt: the intro above, then every page as a markdown link with its description, docs in nav order."""
    line = lambda path: f"- [{pages[path]['title']}]({page_url(path)}): {pages[path]['description']}"
    docs = [f"docs/{d}.html" for d, _ in DOCS if f"docs/{d}.html" in pages]
    alternatives = sorted(p for p in pages if p.startswith("alternatives/"))
    blog = ["blog/index.html"] * ("blog/index.html" in pages) + sorted((p for p in pages if p.startswith("blog/") and p != "blog/index.html"),
                                                                        key=lambda p: pages[p]["date"], reverse=True)
    who = [p for p in ("for/developers.html", "for/business.html", "for/everyone.html") if p in pages]
    main = sorted((p for p in pages if p not in docs + alternatives + blog + who and p not in ("privacy.html", "terms.html", "404.html")), key=lambda p: p != "index.html")
    legal = [p for p in ("privacy.html", "terms.html") if p in pages]
    out = [LLMS_INTRO.replace("{{windows_exe}}", windows_installer()), "## Site", *map(line, main), ""]
    if who:
        out += ["## Who it's for", *map(line, who), ""]
    out += ["## Docs", *map(line, docs), ""]
    if alternatives:
        out += ["## Alternatives", *map(line, alternatives), ""]
    if blog:
        out += ["## Blog", *map(line, blog), ""]
    questions = faq_question_links()
    if questions:
        out += ["## Common questions", *questions, ""]
    out += ["## Optional", *map(line, legal),
            "",
            f"- [llms-full.txt]({SITE_URL}/llms-full.txt): the intro above plus the readable text of the main pages."]
    return "\n".join(out) + "\n"


# Pages whose readable text goes into llms-full.txt, in this order.
LLMS_FULL_PAGES = [
    "index.html",
    "features.html",
    "faq.html",
    "deploy.html",
    "docs/quickstart.html",
    "docs/install.html",
    "self-hosted-ai-agents.html",
    "eu.html",
    "alternatives/grok-bot.html",
    "alternatives/claude-duet.html",
    "alternatives/openai-dots.html",
    "alternatives/openclaw.html",
    "alternatives/hermes-agent.html",
]


def faq_question_links():
    """Markdown links to each FAQ question, for the Common questions block in llms.txt."""
    path = OUT / "faq.html"
    if not path.is_file():
        return []
    body = path.read_text()
    section = re.search(r'<section class="faq[" ][^>]*>(.*?)</section>', body, re.S)
    if not section:
        return []
    links = []
    for m in re.finditer(r'<details\b([^>]*)>.*?<h3[^>]*>(.*?)</h3>', section[1], re.S):
        ident = re.search(r'\bid="([^"]+)"', m[1])
        q = html.unescape(re.sub(r"<[^>]+>", "", m[2])).strip()
        href = f"{SITE_URL}/faq#{ident[1]}" if ident else f"{SITE_URL}/faq"
        links.append(f"- [{q}]({href})")
    return links


def html_to_readable(page_html, page_path):
    """Plain readable text of a built page's <main>, for llms-full.txt."""
    main = re.search(r"<main\b[^>]*>(.*)</main>", page_html, re.S)
    text = main[1] if main else page_html
    text = re.sub(r"<(script|style|svg|noscript|video|canvas|dialog|button)\b[^>]*>.*?</\1>", " ", text, flags=re.S | re.I)
    text = re.sub(r"<br\s*/?>", " ", text, flags=re.I)
    text = re.sub(r"<img\b[^>]*\balt=\"([^\"]*)\"[^>]*>", lambda m: f" {html.unescape(m[1])} ", text)
    # indentation means something in a code block (YAML), so it is held as \0 while the other spaces are tidied
    text = re.sub(r"<pre\b.*?</pre>", lambda m: re.sub(
        r"^((?:<[^>]+>)*)([ \t]+)", lambda i: i[1] + i[2].expandtabs(4).replace(" ", "\0"), m[0], flags=re.M), text, flags=re.S | re.I)
    # cells, label and value pairs, step numbers and tags with nothing between them would run together as one word
    text = re.sub(r"</t[hd]>\s*(?=<t[hd]\b)", " | ", text, flags=re.I)
    text = re.sub(r"(</(?:a|b|strong|small|span|h[1-6]|p)>)(?=<[a-z])", r"\1 ", text, flags=re.I)
    text = re.sub(r"</dt>\s*(?=<dd\b)", ": ", text, flags=re.I)
    text = re.sub(r"(</(?:small|span)>)(?=\w)", r"\1 ", text, flags=re.I)
    def link(m):
        href, label = m[1], html.unescape(re.sub(r"<[^>]+>", "", m[2])).strip()
        if href.startswith("#") or not label:
            return label
        if href.startswith("/"):
            href = SITE_URL + href
        elif not re.match(r"[a-z]+:", href):
            href = SITE_URL + "/" + posixpath.normpath(posixpath.join(posixpath.dirname(page_path), href)).lstrip("./")
            href = href.replace("/index.html", "/").removesuffix(".html")
        return f"[{label}]({href})"
    text = re.sub(r'<a\b[^>]*\bhref="([^"]+)"[^>]*>(.*?)</a>', link, text, flags=re.S | re.I)
    text = re.sub(r"<h1\b[^>]*>", "\n\n# ", text, flags=re.I)
    text = re.sub(r"<h2\b[^>]*>", "\n\n## ", text, flags=re.I)
    text = re.sub(r"<h3\b[^>]*>", "\n\n### ", text, flags=re.I)
    text = re.sub(r"<h[4-6]\b[^>]*>", "\n\n#### ", text, flags=re.I)
    text = re.sub(r"</h[1-6]>", "\n", text, flags=re.I)
    text = re.sub(r"<li\b[^>]*>", "\n- ", text, flags=re.I)
    text = re.sub(r"<(br|p|div|section|article|tr|blockquote|pre|ul|ol|table|figure|figcaption|details|summary)\b[^>]*>", "\n", text, flags=re.I)
    text = re.sub(r"</(p|div|section|article|tr|blockquote|pre|ul|ol|table|figure|figcaption|details|summary|li)>", "\n", text, flags=re.I)
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text)
    lines = [re.sub(r"[ \t]+", " ", line).strip() for line in text.splitlines()]
    lines = [line for line in lines if line != "-"]  # a list item that starts with a heading
    lines = [line.replace("\0", " ").rstrip() for line in lines]
    out, blank = [], False
    for line in lines:
        if not line:
            if not blank and out:
                out.append("")
            blank = True
        else:
            out.append(line)
            blank = False
    return "\n".join(out).strip() + "\n"


def llms_full_txt():
    """llms-full.txt: the llms.txt intro, then the readable text of the main pages."""
    parts = [LLMS_INTRO.replace("{{windows_exe}}", windows_installer()).rstrip(), ""]
    for path in LLMS_FULL_PAGES:
        src = OUT / path
        if not src.is_file():
            sys.exit(f"llms-full.txt: missing {path} (run the site build first)")
        parts += [f"# {page_url(path)}", "", html_to_readable(src.read_text(), path).rstrip(), ""]
    return "\n".join(parts).rstrip() + "\n"


def clean_links(page_html, path):
    """Points every internal page link at its clean, root-relative URL (/docs/install, not ../docs/install.html), the form
    Pages serves without a 308 redirect and the sitemap and canonicals use."""
    def clean(m):
        target, frag = m[2], m[3] or ""
        if not target.startswith("/"):
            target = posixpath.normpath(posixpath.join(posixpath.dirname("/" + path), target))
        target = re.sub(r"(^|/)index\.html$", r"\1", target).removesuffix(".html")
        return f'{m[1]}{target}{frag}"'
    return re.sub(r'(<a\b[^>]*?\bhref=")((?![a-z]+:|#)[^"#?]*\.html)(#[^"]*)?"', clean, page_html)


def main(argv=None):
    global BLOG_LIVE
    argv = sys.argv[1:] if argv is None else argv
    write_favicons()
    version_css()
    written, lastmod, metas = [], {}, {}
    posts = blog_posts(drafts="--drafts" in argv)
    BLOG_LIVE = bool(posts)
    __import__("site_packs").build(sys.modules[__name__], written, lastmod, metas)  # /packs and /packs/<id> (site_packs.py)
    # Every blog file is rebuilt from site-src/blog, so a post that was deleted or turned back into a draft goes away too.
    shutil.rmtree(OUT / "blog", ignore_errors=True)
    for src in sorted(SRC.glob("*.html")):
        meta, body = parse(src)
        dates = git_dates(src)
        lastmod[meta["path"]] = dates[1]
        metas[meta["path"]] = meta
        out = OUT / meta["path"]
        # The 404 page is served for any missing path, so it needs root-absolute links.
        root = "/" if meta["path"] == "404.html" else "../" * meta["path"].count("/")
        body = expand(body, root)
        if meta.get("nav"):
            body = docs_shell(root, meta["nav"], body)
        out.parent.mkdir(parents=True, exist_ok=True)
        built = version_urls(page(meta, body, root, dates))
        if meta["path"] == "index.html":
            built = defer_images(built)
        out.write_text(clean_links(built, meta["path"]))
        written.append(meta["path"])
    if posts:
        root = "../"
        index = {"path": "blog/index.html", "title": "Blog: guides and comparisons for self-hosted AI agents",
                 "card_title": "Blog", "card": "Guides, comparisons and notes on self-hosted AI agents", "card_art": "team",
                 "description": BLOG_DESC, "active": "blog", "kind": "blog", "posts": [m for m, _ in posts]}
        newest = max(m["updated"] for m, _ in posts)
        for meta, body in posts:
            out = OUT / meta["path"]
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(clean_links(version_urls(page(meta, blog_post_body(meta, body, posts, root), root, (meta["date"], meta["updated"]))), meta["path"]))
            lastmod[meta["path"]], metas[meta["path"]] = meta["updated"], meta
            written.append(meta["path"])
        (OUT / index["path"]).write_text(clean_links(version_urls(page(index, blog_index_body(posts, root), root, (newest, newest))), index["path"]))
        lastmod[index["path"]], metas[index["path"]] = newest, index
        written.append(index["path"])
        (OUT / "blog/feed.xml").write_text(blog_feed(posts))
    urls = [p for p in written if p != "404.html"]
    sitemap = ['<?xml version="1.0" encoding="UTF-8"?>', '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">']
    for p in urls:
        sitemap.append(f"  <url><loc>{page_url(p)}</loc><lastmod>{lastmod[p]}</lastmod></url>")
    full_mod = max((lastmod[p] for p in LLMS_FULL_PAGES if p in lastmod), default=datetime.date.today().isoformat())
    sitemap.append(f"  <url><loc>{SITE_URL}/llms-full.txt</loc><lastmod>{full_mod}</lastmod></url>")
    sitemap.append("</urlset>")
    (OUT / "sitemap.xml").write_text("\n".join(sitemap) + "\n")
    (OUT / "llms-full.txt").write_text(llms_full_txt())
    (OUT / "llms.txt").write_text(llms_txt(metas))
    (OUT / "robots.txt").write_text(f"User-agent: *\nAllow: /\n\nSitemap: {SITE_URL}/sitemap.xml\n")
    print("wrote", ", ".join(written), file=sys.stderr)


if __name__ == "__main__":
    main()
