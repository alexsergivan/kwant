#!/usr/bin/env python3
"""Checks the built site/ for the SEO and accessibility basics. Exits 1 if anything fails.

  - every internal link, src, srcset, poster, data-poster, data-src, data-srcset and asset resolves to a file in site/ (or a _redirects rule)
  - one <h1> per page, and headings never skip a level going down (h2 -> h4)
  - every <img> has an alt attribute
  - title, description, canonical, og:* and twitter:* tags are present; og:image points at an existing 1200x630 card
  - JSON-LD parses and every node has an @type; the sitemap lists every indexable page with a lastmod
  - 404.html is noindex and not in the sitemap
  - blog: every published post in site-src/blog is built with BlogPosting and breadcrumb JSON-LD, article meta, a 15-70
    character title and 50-160 character description, is linked from blog/index.html and listed in the sitemap and in
    blog/feed.xml (which must parse as RSS); draft posts are nowhere
  - docs/frameworks.html gives each Framework's version, steps, roles, file folders and stops as packs/methods/<id>/
    has them, and no role of its own

It also warns, and never fails, about app pictures on evergreen pages (not the changelog or blog) that were last
changed over 30 days ago.

Run `python3 scripts/check_site.py` after build_site.py (`--drafts` after `build_site.py --drafts`, to check drafts too).
"""
import datetime
import email.utils
import html.parser
import json
import pathlib
import re
import struct
import subprocess
import sys
import time
import urllib.parse
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "site"
SITE_URL = "https://kwant.si"
REQUIRED_META = [
    "description", "og:type", "og:title", "og:description", "og:url", "og:image", "og:image:alt", "og:image:width",
    "og:image:height", "og:locale", "twitter:card", "twitter:title", "twitter:description", "twitter:image", "twitter:image:alt",
]


class Page(html.parser.HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.refs, self.headings, self.imgs_no_alt, self.meta, self.ids = [], [], 0, {}, set()
        self.canonical, self.title, self.jsonld, self._in = None, "", [], None

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if "id" in a:
            self.ids.add(a["id"])
        if re.fullmatch(r"h[1-6]", tag):
            self.headings.append(int(tag[1]))
        if tag == "img" and "alt" not in a:
            self.imgs_no_alt += 1
        if tag == "meta":
            key = a.get("property") or a.get("name")
            if key:
                self.meta[key] = a.get("content", "")
        if tag == "link" and a.get("rel") == "canonical":
            self.canonical = a.get("href")
        for attr in ("href", "src", "poster", "data-poster", "data-src"):
            if a.get(attr) and not (tag == "link" and a.get("rel") == "canonical"):
                self.refs.append(a[attr])
        for attr in ("srcset", "data-srcset"):
            if a.get(attr):
                self.refs += [part.split()[0] for part in a[attr].split(",")]
        if tag == "title":
            self._in = "title"
        if tag == "script" and a.get("type") == "application/ld+json":
            self._in = "ld"
            self.jsonld.append("")

    def handle_endtag(self, tag):
        self._in = None

    def handle_data(self, data):
        if self._in == "title":
            self.title += data
        elif self._in == "ld":
            self.jsonld[-1] += data


def redirects():
    path = OUT / "_redirects"
    return {line.split()[0] for line in path.read_text().splitlines() if line.strip()} if path.exists() else set()


def resolve(page_path, ref):
    """The file a local reference points at, or None for external and fragment-only links."""
    url = urllib.parse.urlsplit(ref)
    if url.scheme in ("http", "https"):
        if not ref.startswith(SITE_URL):
            return None
        url = urllib.parse.urlsplit(ref[len(SITE_URL):] or "/")
    elif url.scheme:  # mailto:, data:
        return None
    if not url.path:
        return None
    base = OUT if url.path.startswith("/") else page_path.parent
    target = (base / url.path.lstrip("/")).resolve()
    return target, url.path


def exists(target, raw):
    if raw in redirects() or raw.rstrip("/") in redirects():
        return True
    # Pages serves /packs from packs.html even when a packs/ folder (packs/<id>.html) sits next to it.
    if target.is_dir() and (target / "index.html").exists():
        return True
    return target.is_file() or target.with_suffix(".html").is_file()


def png_size(path):
    with open(path, "rb") as f:
        head = f.read(24)
    return struct.unpack(">II", head[16:24])


def iso_date(value):
    try:
        datetime.date.fromisoformat(value)
        return True
    except (TypeError, ValueError):
        return False


def check_blog(errors, sitemap_urls, drafts):
    """The blog: each published post has its page, BlogPosting and breadcrumb JSON-LD, article meta, a sensible title and
    description, and is linked from the index, listed in the sitemap and in the feed; drafts appear nowhere."""
    src = ROOT / "site-src/blog"
    sources = sorted(src.glob("*.md")) if src.exists() else []
    draft = lambda f: re.search(r"^draft:\s*yes\s*$", f.read_text().split("\n---\n", 1)[0], re.M)
    published = [f.stem for f in sources if drafts or not draft(f)]
    for f in sources:
        if draft(f) and not drafts:
            rel = f"blog/{f.stem}.html"
            if (OUT / rel).exists():
                errors.append(f"{rel}: draft post was built")
            if f"{SITE_URL}/blog/{f.stem}" in sitemap_urls:
                errors.append(f"{rel}: draft post is in sitemap.xml")
            feed = OUT / "blog/feed.xml"
            if feed.exists() and f"{SITE_URL}/blog/{f.stem}<" in feed.read_text():
                errors.append(f"{rel}: draft post is in the feed")
    built = sorted(p.stem for p in (OUT / "blog").glob("*.html") if p.name != "index.html") if (OUT / "blog").exists() else []
    for extra in sorted(set(built) - set(published)):
        errors.append(f"blog/{extra}.html: no published source in site-src/blog")
    if not published:
        for name in ("blog/index.html", "blog/feed.xml"):
            if (OUT / name).exists():
                errors.append(f"{name}: exists with no published posts")
        return
    index = OUT / "blog/index.html"
    if not index.exists():
        errors.append("blog/index.html: missing, but there are published posts")
        return
    index_html = index.read_text()
    for slug in published:
        rel = f"blog/{slug}.html"
        err = lambda msg: errors.append(f"{rel}: {msg}")
        page = OUT / rel
        if not page.exists():
            err("published post was not built")
            continue
        p = Page()
        p.feed(page.read_text())
        title, desc = p.title.strip(), p.meta.get("description", "")
        if not 15 <= len(title) <= 70:
            err(f"<title> is {len(title)} characters (keep it 15-70 so search results show all of it)")
        if not 50 <= len(desc) <= 160:
            err(f"description is {len(desc)} characters (keep it 50-160)")
        if p.meta.get("og:type") != "article":
            err("og:type is not article")
        for key in ("article:published_time", "article:modified_time"):
            if not iso_date(p.meta.get(key)):
                err(f"missing or bad {key}")
        nodes = [n for block in p.jsonld for n in json.loads(block).get("@graph", [])]
        post = next((n for n in nodes if n.get("@type") == "BlogPosting"), None)
        if not post:
            err("no BlogPosting JSON-LD")
        else:
            for key in ("headline", "description", "url", "image", "datePublished", "dateModified", "author", "publisher"):
                if not post.get(key):
                    err(f"BlogPosting has no {key}")
            if not (iso_date(post.get("datePublished")) and iso_date(post.get("dateModified"))):
                err("BlogPosting dates are not YYYY-MM-DD")
            elif post["dateModified"] < post["datePublished"]:
                err("BlogPosting is modified before it was published")
            if post.get("url") != p.canonical:
                err("BlogPosting url differs from canonical")
            if len(post.get("headline", "")) > 110:
                err("BlogPosting headline is over 110 characters")
        crumbs = next((n for n in nodes if n.get("@type") == "BreadcrumbList"), None)
        if not crumbs or [i.get("name") for i in crumbs.get("itemListElement", [])][:2] != ["kwant", "Blog"]:
            err("no kwant > Blog breadcrumb JSON-LD")
        if f'href="/blog/{slug}"' not in index_html:
            err("not linked from blog/index.html")
    feed_path = OUT / "blog/feed.xml"
    if not feed_path.exists():
        errors.append("blog/feed.xml: missing, but there are published posts")
        return
    try:
        channel = ET.parse(feed_path).getroot().find("channel")
    except ET.ParseError as e:
        errors.append(f"blog/feed.xml: does not parse: {e}")
        return
    if channel is None or not all(channel.findtext(k) for k in ("title", "link", "description")):
        errors.append("blog/feed.xml: channel needs title, link and description")
        return
    links = []
    for item in channel.findall("item"):
        for key in ("title", "link", "guid", "pubDate", "description"):
            if not item.findtext(key):
                errors.append(f"blog/feed.xml: item without {key}")
        try:
            email.utils.parsedate_to_datetime(item.findtext("pubDate") or "")
        except (TypeError, ValueError):
            errors.append(f"blog/feed.xml: bad pubDate {item.findtext('pubDate')}")
        link = item.findtext("link") or ""
        links.append(link)
        if link not in sitemap_urls:
            errors.append(f"blog/feed.xml: {link} is not in sitemap.xml")
    for slug in published:
        if f"{SITE_URL}/blog/{slug}" not in links:
            errors.append(f"blog/feed.xml: blog/{slug} is missing")


def check_release_line(errors):
    """The hero's release line must match CHANGELOG.md, so a release can't leave kwant.si with an old count."""
    import build_site

    want = build_site.release_line()
    home = (OUT / "index.html").read_text()
    if want not in home:
        found = re.search(r'<p class="proof">.*?</p>', home)
        errors.append(
            "index.html: release line does not match CHANGELOG.md (run python3 scripts/build_site.py): "
            + (found[0] if found else "missing")
        )
    exe = build_site.windows_installer()
    for page in ("index.html", "docs/install.html", "llms.txt", "llms-full.txt"):
        if exe not in (OUT / page).read_text():
            errors.append(f"{page}: no link to {exe}, the latest Windows installer (run python3 scripts/build_site.py)")


TG_CSP = "default-src 'self'; frame-src https:; frame-ancestors https://web.telegram.org"


def tg_headers(text):
    """The /tg/* block of _headers as its list of lines (stripped), or None."""
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.strip() == "/tg/*":
            out = []
            for rest in lines[i + 1 :]:
                if not rest.startswith((" ", "\t")) or not rest.strip():
                    break
                out.append(rest.strip())
            return out
    return None


def check_tg(errors, sitemap_urls):
    """pocket-telegram: kwant.si/tg/ (@kwantAppsBot's Main Mini App). Telegram's web client may frame it, so _headers
    detaches the site-wide X-Frame-Options and CSP for /tg/* (after /*, since Cloudflare merges matching rules) and sets
    its own; no analytics beacon, no referrer, noindex and not in the sitemap; only same-origin scripts, none inline."""
    page = OUT / "tg" / "index.html"
    if not page.exists():
        errors.append("tg/index.html: missing (the Telegram launcher)")
        return
    html = page.read_text()
    err = lambda msg: errors.append(f"tg/index.html: {msg}")
    headers = (OUT / "_headers").read_text()
    block = tg_headers(headers)
    if block is None:
        err("_headers has no /tg/* block")
    else:
        for want in ("! X-Frame-Options", "! Content-Security-Policy", "! Referrer-Policy", f"Content-Security-Policy: {TG_CSP}", "Referrer-Policy: no-referrer"):
            if want not in block:
                err(f"_headers /tg/* lacks `{want}`")
        if any(l.lower().startswith("x-frame-options:") for l in block):
            err("_headers /tg/* sets X-Frame-Options again")
        if headers.index("/tg/*") < headers.index("/*\n"):
            err("_headers /tg/* comes before /*, so its detaches do nothing")
    if "cf-beacon" in html or "cloudflareinsights" in html or "{{" in html:
        err("carries the analytics beacon or a placeholder")
    if 'name="robots" content="noindex' not in html:
        err("is not noindex")
    if any("/tg" in u for u in sitemap_urls):
        err("is in sitemap.xml")
    for tag in re.findall(r"<script\b[^>]*>", html):
        if 'src="/tg/' not in tag:
            err(f"script not from /tg/: {tag}")
    if re.search(r"<script\b[^>]*>[^<]+</script>", html) or re.search(r"\son[a-z]+=", html) or "<style" in html:
        err("inline script, handler or style (the /tg/ CSP is default-src 'self')")
    for asset in re.findall(r'(?:src|href)="(/tg/[^"]+)"', html):
        if not (OUT / asset.lstrip("/")).exists():
            err(f"{asset} not found")


def check_faq_llms(errors, sitemap_urls):
    """FAQ page, llms.txt Common questions, llms-full.txt and the sitemap entries that point at them."""
    faq = OUT / "faq.html"
    if not faq.is_file():
        errors.append("faq.html: missing (run python3 scripts/build_site.py)")
        return
    html = faq.read_text()
    if 'href="/faq"' not in (OUT / "index.html").read_text():
        errors.append("index.html: footer does not link to /faq")
    if f"{SITE_URL}/faq" not in sitemap_urls:
        errors.append("sitemap.xml: missing https://kwant.si/faq")
    if f"{SITE_URL}/llms-full.txt" not in sitemap_urls:
        errors.append("sitemap.xml: missing https://kwant.si/llms-full.txt")
    if '"@type":"FAQPage"' not in html and '"@type": "FAQPage"' not in html:
        errors.append("faq.html: no FAQPage JSON-LD")
    questions = len(re.findall(r"<h3[\s>]", html))
    if questions < 26:
        errors.append(f"faq.html: {questions} questions, need about 26")
    llms = (OUT / "llms.txt").read_text()
    if "## Common questions" not in llms:
        errors.append("llms.txt: missing Common questions block")
    if f"{SITE_URL}/faq" not in llms:
        errors.append("llms.txt: Common questions do not link to /faq")
    full = OUT / "llms-full.txt"
    if not full.is_file():
        errors.append("llms-full.txt: missing (run python3 scripts/build_site.py)")
        return
    text = full.read_text()
    if not text.startswith("# kwant"):
        errors.append("llms-full.txt: does not start with the llms.txt intro")
    if "~40 MB" in text or "40 MB download" in text:
        errors.append("llms-full.txt: still says 40 MB; the download is about 50 MB")
    for needle in (f"{SITE_URL}/", f"{SITE_URL}/faq", f"{SITE_URL}/features", f"{SITE_URL}/docs/install"):
        if needle not in text:
            errors.append(f"llms-full.txt: missing readable text from {needle}")
    home = (OUT / "index.html").read_text()
    if ("https://x.com/kwantbot" not in home or '"featureList"' not in home or '"installUrl"' not in home
            or '"keywords"' not in home):
        errors.append("index.html: SoftwareApplication JSON-LD is missing keywords, featureList, installUrl or the X account")
    wikidata = "https://www.wikidata.org/wiki/Q142910925"
    if wikidata not in home:
        errors.append("index.html: JSON-LD sameAs is missing the Wikidata item")
    if wikidata not in llms:
        errors.append("llms.txt: missing the Wikidata item")
    if wikidata not in text:
        errors.append("llms-full.txt: missing the Wikidata item")


def framework_stops(m, path, every=False):
    """The labels of the steps on `path` ("all" or "fewer") a Framework stops after: at every check, or once before
    building. The same rule as stops_after and build_index in src/server/stage_engine.rs; change them together."""
    stage = {s["id"]: s for s in m["stages"]}
    steps = [stage[i] for i in m["tracks"][path]]
    stops = [i for i, s in enumerate(steps[:-1]) if s["gate"] == "person"]
    if not every:
        build = next((i for i, s in enumerate(steps) if s["id"] == "build"), None)
        if build is None:
            build = next((i for i, s in enumerate(steps) if s["role_id"] == "dev"), len(steps) - 1)
        stops = [i for i in stops if i < build][-1:]
    return ", ".join(steps[i]["label"] for i in stops)


def check_framework_stops(errors, text, methods):
    """The table under "Where it stops for you" has one row per Framework, with the stops the app makes."""
    section = re.search(r'<h2 id="stops">(.*?)(?=<h2 |</main>|$)', text, re.S)
    rows = {}
    for row in re.findall(r"<tr>(.*?)</tr>", section[1] if section else "", re.S):
        cells = [html.unescape(re.sub(r"<[^>]+>", "", c)).strip() for c in re.findall(r"<td>(.*?)</td>", row, re.S)]
        if cells:
            if cells[0] in rows:
                errors.append(f"docs/frameworks.html: the stops table lists {cells[0]} twice")
            rows[cells[0]] = cells[1:]
    for m in methods:
        before = framework_stops(m, "all")
        fewer = framework_stops(m, "fewer") if m["tracks"]["fewer"] else before
        if fewer != before:
            before += f", or {fewer} with fewer steps"
        want, got = [before, framework_stops(m, "all", every=True)], rows.pop(m["name"], None)
        if got != want:
            errors.append(f'docs/frameworks.html: the stops table should have {m["name"]} | {" | ".join(want)}, '
                          f'not {" | ".join(got) if got else "no row"} (the gates in packs/methods/{m["id"]}/method.json)')
    for name in rows:
        errors.append(f"docs/frameworks.html: the stops table has {name}, which is not a Framework in packs/methods")


def check_framework_files(errors, m, block):
    """The Files line names the folders in method.json's files_line, and any folder inside them is one the
    Framework's own texts use."""
    line = re.search(r"<li><strong>Files:</strong>(.*?)</li>", block, re.S)
    on_page = [html.unescape(c) for c in re.findall(r"<code>(.*?)</code>", line[1] if line else "", re.S)]
    folders = re.findall(r"(?<!\S)[\w.-]+(?:/[\w.-]+)*/(?!\S)", m["files_line"])
    for folder in folders:
        if folder not in on_page:
            errors.append(f'docs/frameworks.html: {m["name"]} should name the folder {folder} (packs/methods/{m["id"]}/method.json)')
    texts = "\n".join(p.read_text() for p in sorted((ROOT / "packs/methods" / m["id"]).rglob("*.md")))
    for code in on_page:
        if code not in folders and not (code.startswith(tuple(folders)) and code in texts):
            errors.append(f'docs/frameworks.html: {m["name"]} names {code}, which is not a folder it writes to (packs/methods/{m["id"]}/)')


def check_frameworks(errors):
    """docs/frameworks.html says what packs/methods/<id>/method.json says: each Framework's version, its steps (and
    the fewer-steps path) in order, which role does each step, its file folders and where it stops."""
    text = (OUT / "docs/frameworks.html").read_text()
    methods = []
    for path in sorted((ROOT / "packs/methods").glob("*/method.json")):
        m = json.loads(path.read_text())
        methods.append(m)
        block = re.search(rf'<h2 id="{re.escape(m["id"])}">(.*?)(?=<h2 |<div class="note)', text, re.S)
        if not block:
            errors.append(f'docs/frameworks.html: no section for {m["name"]}')
            continue
        section = html.unescape(re.sub(r"<[^>]+>", "", block[1]))
        label = {s["id"]: s["label"] for s in m["stages"]}
        want = ["Steps: " + " → ".join(label[i] for i in m["tracks"]["all"])]
        if m["tracks"]["fewer"]:
            want.append("Fewer steps: " + " → ".join(label[i] for i in m["tracks"]["fewer"]))
        elif "Fewer steps:" in section:
            errors.append(f'docs/frameworks.html: {m["name"]} has one path, the page lists fewer steps')
        for role in m["roles"]:
            does = [s["label"] for s in m["stages"] if s["role_id"] == role["role_id"]]
            want.append(f'{role["label"]}: ' + (", ".join(does) + "." if does else ""))
        if m["source"]:
            want.append(f'{m["name"]} {m["source"]["version"]} by {m["source"]["attribution"]} ({m["source"]["license"]})')
        lines = section.splitlines()
        for w in want:
            # A steps line must match to its end, so an extra step on the page is caught too.
            if not (any(line.strip() == w for line in lines) if "teps: " in w else w in section):
                errors.append(f'docs/frameworks.html: {m["name"]} should say "{w}" (packs/methods/{m["id"]}/method.json)')
        roles = [r["label"] for r in m["roles"]]
        who = next((line for line in lines if "Who does what: " in line), "").partition("Who does what: ")[2]
        for name in re.findall(r"([^:.,]+):", who):
            if name.strip() in roles:
                roles.remove(name.strip())  # so a role listed twice is caught too
            else:
                errors.append(f'docs/frameworks.html: {m["name"]} has an extra role, {name.strip()} (packs/methods/{m["id"]}/method.json)')
        check_framework_files(errors, m, block[1])
    check_framework_stops(errors, text, methods)


PICTURE_MAX_AGE_DAYS = 30


def picture_age_warnings(root=ROOT, now=None):
    """App pictures go stale quietly, so name the old ones on evergreen pages. A warning, never a failure."""
    def git(*args):
        return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=True).stdout

    try:
        # A shallow clone dates every file at its oldest commit, which would call old pictures fresh.
        if git("rev-parse", "--is-shallow-repository").strip() == "true":
            return ["picture age not checked: this is a shallow clone"]
        log = git("log", "--format=%x00%ct", "--name-only", "HEAD", "--", "site/assets/media")
    except (OSError, subprocess.CalledProcessError):
        return ["picture age not checked: no git history here"]
    changed = {}
    for commit in log.split("\0")[1:]:
        when, *files = commit.split()
        for f in files:
            name = f.rsplit("/", 1)[-1]
            changed[name] = max(changed.get(name, 0), int(when))
    site = pathlib.Path(root) / "site"
    newest = {}
    for page in site.rglob("*.html"):
        rel = page.relative_to(site).as_posix()
        if rel == "changelog.html" or rel.startswith(("blog/", "tg/")):
            continue  # they keep the pictures of their day
        for f in re.findall(r"assets/media/([A-Za-z0-9._-]+)", page.read_text(encoding="utf-8")):
            name = re.sub(r"(-poster)?(-\d{3,4})?\.(webp|png|jpe?g|mp4)$", "", f)
            if name == f or name.startswith("open-anyway-") or f not in changed:
                continue  # not a picture, macOS's own screen, or not committed yet
            # One re-shot size or poster means the picture was re-shot.
            newest[name] = max(newest.get(name, 0), changed[f])
    now = time.time() if now is None else now
    ages = sorted(((int((now - when) // 86400), name) for name, when in newest.items()), key=lambda a: (-a[0], a[1]))
    old = [f"{name} ({days}d)" for days, name in ages if days > PICTURE_MAX_AGE_DAYS]
    if not old:
        return []
    return [f"{len(old)} of {len(newest)} pictures on evergreen pages are over {PICTURE_MAX_AGE_DAYS} days old: {', '.join(old)}"]


def main():
    drafts = "--drafts" in sys.argv[1:]
    errors = []
    pages = sorted(OUT.rglob("*.html"))
    check_release_line(errors)
    sitemap = (OUT / "sitemap.xml").read_text()
    sitemap_urls = dict(re.findall(r"<loc>([^<]+)</loc><lastmod>(\d{4}-\d\d-\d\d)</lastmod>", sitemap))
    for path in pages:
        rel = path.relative_to(OUT).as_posix()
        if rel.startswith("tg/"):
            continue  # the Telegram launcher is not a site page: check_tg below
        p = Page()
        p.feed(path.read_text())
        err = lambda msg: errors.append(f"{rel}: {msg}")
        for name in sorted(set(re.findall(r"\{\{([A-Za-z_:]+)", path.read_text()))):
            err(f"unfilled placeholder {{{{{name}}}}} (set it in OPERATOR in scripts/build_site.py)")
        if p.headings.count(1) != 1:
            err(f"{p.headings.count(1)} h1 elements")
        for prev, cur in zip(p.headings, p.headings[1:]):
            if cur > prev + 1:
                err(f"heading skips from h{prev} to h{cur}")
                break
        if p.imgs_no_alt:
            err(f"{p.imgs_no_alt} img without alt")
        if not p.title.strip():
            err("empty <title>")
        for key in REQUIRED_META:
            if not p.meta.get(key):
                err(f"missing meta {key}")
        if not p.canonical:
            err("missing canonical")
        if p.meta.get("og:url") != p.canonical:
            err("og:url differs from canonical")
        image = p.meta.get("og:image", "")
        card = OUT / urllib.parse.urlsplit(image).path.lstrip("/")
        if not card.exists():
            err(f"og:image {image} not found")
        elif card.suffix == ".png" and png_size(card) != (1200, 630):
            err(f"og:image is {png_size(card)}, not 1200x630")
        elif card.stat().st_size > 150_000:
            err(f"og:image is {card.stat().st_size} bytes")
        for block in p.jsonld:
            try:
                data = json.loads(block)
            except json.JSONDecodeError as e:
                err(f"JSON-LD does not parse: {e}")
                continue
            for node in data.get("@graph", [data]):
                if "@type" not in node:
                    err("JSON-LD node without @type")
        noindex = "noindex" in p.meta.get("robots", "")
        if rel == "404.html":
            if not noindex:
                err("404 page is indexable")
            if p.canonical in sitemap_urls:
                err("404 page is in the sitemap")
        else:
            if noindex:
                err("indexable page has noindex")
            if not p.jsonld:
                err("no JSON-LD")
            if p.canonical not in sitemap_urls:
                err("not in sitemap.xml (with a lastmod)")
        for ref in p.refs:
            if ref.startswith("#"):
                if ref[1:] and ref[1:] not in p.ids:
                    err(f"anchor {ref} has no target")
                continue
            hit = resolve(path, ref.split("?")[0].split("#")[0] if not ref.startswith("http") else ref)
            if hit and not exists(*hit):
                err(f"broken link {ref}")
    for url in sitemap_urls:
        target = resolve(OUT / "index.html", url)
        if target and not exists(*target):
            errors.append(f"sitemap.xml: {url} has no page")
    check_blog(errors, sitemap_urls, drafts)
    check_tg(errors, sitemap_urls)
    check_frameworks(errors)
    check_faq_llms(errors, sitemap_urls)
    robots = (OUT / "robots.txt").read_text()
    if f"Sitemap: {SITE_URL}/sitemap.xml" not in robots or "Disallow: /\n" in robots:
        errors.append("robots.txt: missing sitemap line or blocks the site")
    print(f"checked {len(pages)} pages, {len(sitemap_urls)} sitemap URLs")
    # Is kwant.si current with the newest CHANGELOG release? Only a warning here: the release PR bumps CHANGELOG.md
    # before the site PR lands. The release script runs site_release_gate.py strictly.
    import site_release_gate

    for gap in site_release_gate.gaps() + picture_age_warnings():
        print("WARN", gap)
    for e in errors:
        print("FAIL", e)
    sys.exit(1 if errors else 0)


if __name__ == "__main__":
    main()
