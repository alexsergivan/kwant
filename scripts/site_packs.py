"""/packs and /packs/<id>: one page per pack in packs/index.json, all from one template (site-v2 PR 2b).

build_site.main() calls build() once, before any page is rendered, so the nav's Packs entries and the popular packs
light up on every page. Each pack page is built from packs/<id>/pack.json and packs/<id>/skills/*.md: the team, the
setup questions, what it needs, its routines, its never rules and its skills come straight from the pack, so the site
says what the app does. Only the title, h1, meta description and the Demo K caption live here (ia.md, research.md).

Everything from a pack file is escaped: no HTML from data.
"""
import datetime
import html
import json
import re
import subprocess

E = lambda s: html.escape(str(s), quote=True)

GROUPS = [
    ("business", "For business", "Business", "Customers, enquiries, leads and posts. Every pack drafts; nothing goes out until you send or post it.",
     ["online-shop", "local-services", "agency", "sales", "real-estate", "recruiting", "content-creator"]),
    ("personal", "For you", "Personal", "Everyday help, your mail and your home.", ["helpers", "inbox", "home"]),
    ("developers", "For developers", "Developers", "A team that works in your repo.", ["coding"]),
]
GROUP_OF = {pid: g for g in GROUPS for pid in g[4]}

# Titles and h1s: ia.md (Mira's corrected h1s win; the rest are Radar's, trimmed to 45 characters or less).
# Meta descriptions: research.md, rewritten against pack.json so none says a bot sends, answers calls or handles
# complaints on its own. 160 characters or less.
COPY = {
    "online-shop": ("kwant Online Shop: AI Agents for Order & Support",
                    "AI agents for your online shop",
                    "AI agents for your online shop: they draft replies to customer questions, review requests and "
                    "listings for your OK. Complaints, refunds and returns come to you."),
    "local-services": ("kwant Local Services: AI Agents for Trades & Shops",
                       "AI agents for your local service business",
                       "AI agents for trades and local businesses: they draft replies to enquiries, keep your bookings, "
                       "draft reminders and review replies. You send each one."),
    "agency": ("kwant Agency: AI Agents for Agencies & Freelancers",
               "AI agents for agencies and freelancers",
               "AI agents for agencies and freelancers: they keep track of clients, sort new enquiries and draft "
               "status updates and payment reminders. You send each one."),
    "sales": ("kwant Sales: AI Agents for Follow-Up & Outreach",
              "AI sales agents that draft your follow-ups",
              "AI sales agents that find leads that fit, with a source for each, and draft first emails and "
              "follow-ups. They never send or message anyone; you do."),
    "real-estate": ("kwant Real Estate: AI Agents for Listings & Leads",
                    "AI agents for every real estate enquiry",
                    "AI agents for estate and letting agents: they draft replies to enquiries, keep your viewings and "
                    "draft listings from your notes. Offers and prices stay with you."),
    "recruiting": ("kwant Recruiting: AI Agents for Hiring & Interviews",
                   "AI agents for your hiring pipeline",
                   "AI agents for hiring: they keep your pipeline, write a match note per application, book interviews "
                   "and draft job posts. You decide on every candidate."),
    "helpers": ("kwant Helpers: Your Self-Hosted AI Assistant Team",
                "A self-hosted AI assistant for everyday tasks",
                "A self-hosted AI assistant team for everyday tasks: one bot plans, one looks things up and checks "
                "the facts, one drafts emails, posts and documents."),
    "inbox": ("kwant Inbox: AI Agents for Email Triage & Replies",
              "AI agents that triage mail and draft replies",
              "AI agents that sort your mail, tell you what needs you today and draft replies in your voice. They "
              "never send, delete or unsubscribe; you do."),
    "coding": ("kwant Coding: Self-Hosted AI Dev Agent Team",
               "A self-hosted AI coding agent team",
               "A self-hosted AI coding team for your repo: a tech lead plans, frontend and backend engineers build, "
               "QA tests every change. It never merges; you merge."),
    "content-creator": ("kwant Content Creator: AI Agents for Posts & Comments",
                        "AI agents for content creators",
                        "AI agents for content creators: they keep your idea list, draft a weekly post plan, sort "
                        "comments and turn one piece into drafts for other platforms. You post."),
    "home": ("kwant Home: a Self-Hosted AI Agent for Home Assistant",
             "An AI home helper for Home Assistant",
             "A self-hosted AI agent for Home Assistant: it checks your home and switches things when you ask. "
             "Unlocking a door or turning off the alarm always asks you."),
}
PACKS_META = ("Ready-made AI agent teams: {n} packs", "Ready-made AI agent teams",
              "Ready-made AI agent teams for a shop, an inbox, sales, hiring, posts, a home or a repo. Each pack sets up its "
              "bots, skills and routines, and says what it never does.")
# The "Already use kwant?" path, as in the app on main (frontend/src/components/TeamTemplatePicks.tsx, Sidebar.tsx).
IN_APP = "Press + Team in the sidebar and pick {label} under From a template."
# Mira's sprite map for avatar_sprite values that have no avatar of their own (design/tools/gen.py).
SPRITE = {"product": "architect", "writer": "designer", "data": "research", "home": "brand"}
WORDS = {1: "one", 2: "two", 3: "three", 4: "four", 5: "five", 6: "six"}
DEMO = "k-packs-tour"
LEAD = ' <span class="lead">Lead</span>'
TICK = ["........", "......##", ".....##.", "....##..", "##.##...", ".###....", "..#.....", "........"]


# Mira's design check PR 2 (1520-4): skill text is written about "the person"; the site speaks to you.
YOU_FORM = [
    ("the person's", "your"),
    ("the person knows", "you know"),
    ("the person gives", "you give"),
    ("ready for them", "ready for you"),
    ("in their voice", "in your voice"),
    ("what they have said", "what you have said"),
    ("for their other platforms", "for your other platforms"),
    ("keeping their facts", "keeping your facts"),
    ("their topics", "your topics"),
    ("the person", "you"),
]
YOU_AGREE = []  # explicit (wrong, right) pairs for verb agreement after YOU_FORM


def you_form(s):
    """Rewrite a skill description into second person for the public page."""
    for a, b in YOU_FORM + YOU_AGREE:
        s = s.replace(a, b)
    # "You"/"Your" at the start of the text or of a sentence.
    return re.sub(r"(^|[.!?]\s+)(you|your)\b", lambda m: m.group(1) + m.group(2).capitalize(), s)


def drafts_rule(p):
    """The pack's own "It drafts; you send." (or "you post.") sentence, if it has one."""
    for r in p.get("never", []):
        m = re.search(r"It drafts; you (send|post)\.", r)
        if m:
            return m[0]
    return None


def plural(n, word):
    return f'{n} {word}{"" if n == 1 else "s"}'


def counts(p):
    r = len(p.get("routines", []))
    return plural(len(p["bots"]), "bot") + (f" · {plural(r, 'routine')}" if r else "")


def never_line(rule):
    """A never rule from pack.json ("Sends anything ...") as a sentence ("Never sends anything ...")."""
    return "Never " + rule[0].lower() + rule[1:]


def parse_skill(text):
    """name and description from a skill's frontmatter (quoted YAML strings, with \\" escapes)."""
    head = text.split("\n---", 1)[0]
    out = {}
    for key in ("name", "description"):
        m = re.search(rf'^{key}:\s*"((?:[^"\\]|\\.)*)"\s*$', head, re.M) or re.search(rf"^{key}:\s*(.+?)\s*$", head, re.M)
        out[key] = m[1].replace('\\"', '"').replace("\\\\", "\\") if m else ""
    return out


class Site:
    def __init__(self, b):
        self.b = b
        self.dir = b.ROOT / "packs"
        self.ids = json.loads((self.dir / "index.json").read_text())
        self.packs = {pid: json.loads((self.dir / pid / "pack.json").read_text()) for pid in self.ids}
        for pid, p in self.packs.items():
            p["skills"] = [parse_skill(f.read_text()) for f in sorted((self.dir / pid / "skills").glob("*.md"))]
        missing = (set(self.ids) - set(COPY)) | (set(self.ids) - set(GROUP_OF))
        if missing:
            raise SystemExit(f"site_packs: no title, h1, description or group for {', '.join(sorted(missing))}")

    # ---- small parts ----
    def av(self, sprite, cls="av"):
        return self.b.avatar(SPRITE.get(sprite, sprite)).replace('class="av"', f'class="{cls}"', 1)

    def avs(self, p, n=3):
        return '<span class="avs">' + "".join(self.av(x["avatar_sprite"]) for x in p["bots"][:n]) + "</span>"

    def icon(self, name):
        return self.b.px_icon(TICK if name == "tick" else self.b.IC[name])

    def demo(self):
        """Demo K, only once its video and poster are in site/assets/media (Kit's demos-v2)."""
        media = self.b.MEDIA
        return (media / f"{DEMO}.mp4").is_file() and (media / f"{DEMO}-poster.webp").is_file()

    def demo_figure(self, root, caption):
        vid = self.b.video(root, DEMO, "Demo K: a pack sets up a team")
        if (self.b.MEDIA / f"{DEMO}.vtt").is_file():
            track = f'<track kind="captions" src="{root}assets/media/{DEMO}.vtt" srclang="en" label="English">'
            vid = vid.replace("</video>", track + "</video>")
        return f'<figure class="pk-demo px" id="demo">{vid}<figcaption>{E(caption)}</figcaption></figure>'

    def demo_button(self):
        return (f'<a class="btn btn-line px" href="#demo">{self.icon("play")}<span>Watch demo K</span></a>'
                if self.demo() else "")

    def card(self, root, p):
        """A pack card for /packs and "Other packs": avatars, group, name, line, what each bot does, one never rule."""
        g = GROUP_OF[p["id"]]
        does = "".join(f'<li>{self.icon("tick")}<span>{E(x["line"])}</span></li>' for x in p["bots"][:3])
        never = (f'<p class="never"><b>Never:</b> {E(p["never"][0][0].lower() + p["never"][0][1:])}</p>'
                 if p.get("never") else "")
        return (f'<article class="pcard px"><div class="top">{self.avs(p)}<span class="chip">{g[2]}</span></div>'
                f'<h3>{E(p["label"])}</h3><p class="line">{E(p["card_line"])}</p><ul class="ticks">{does}</ul>{never}'
                f'<div class="meta"><span>{counts(p)}</span><a href="{root}packs/{p["id"]}.html">See the pack'
                f'<span class="sr-only">: {E(p["label"])}</span> <span aria-hidden="true">→</span></a></div></article>')

    def faq(self, p):
        label = p["label"]
        items = [("How do I add this pack?",
                  f"In kwant, {IN_APP.format(label=label)[0].lower()}{IN_APP.format(label=label)[1:]} "
                  f"A new space also shows it under Or start with a team.")]
        sends = [r for r in p.get("never", []) if re.search(r"you (send|post|merge)\b|ask you", r, re.I)]
        if sends:
            q = {"coding": "Does it merge or push on its own?", "home": "Does it unlock doors on its own?",
                 "content-creator": "Does it post anything on its own?"}.get(
                p["id"], "Does it send anything on its own?")
            items.append((q, "No. It n" + never_line(sends[0])[1:]))
        if p.get("needs"):
            parts = [f'{n["label"]} ({"needed" if n.get("required") else "optional"}): {n["why"]}' for n in p["needs"]]
            items.append(("What does it need?", " ".join(parts)))
        if p.get("routines"):
            rs = "; ".join(f'{r["name"]} ({r["when"]})' for r in p["routines"])
            items.append(("Does it run on a schedule?",
                          f"Only if you turn it on. It comes with {plural(len(p['routines']), 'routine')}, all off at first: {rs}."))
        items.append(("Is it free?", "Yes. kwant and its packs are free and open source (AGPL-3.0). You bring your own "
                                     "AI account: a Claude, Codex or Grok login, or an API key."))
        qa = "".join(f'<div class="faq-item px"><h3>{E(q)}</h3><p>{E(a)}</p></div>' for q, a in items)
        return (f'<section class="faq" id="faq" aria-labelledby="faq-title"><div class="wrap">'
                f'<div class="sec-head"><p class="kicker mono-label">Questions</p><h2 id="faq-title">{E(label)} questions</h2></div>'
                f'<div class="faq-list">{qa}</div></div></section>')

    # ---- pages ----
    def packs_body(self, root):
        chips = [("all", "All", len(self.ids))] + [(g[0], g[2], len([k for k in g[4] if k in self.packs])) for g in GROUPS]
        nav = "".join(f'<a class="px" href="#{k}">{t} <i>{n}</i></a>' for k, t, n in chips)
        groups = "".join(
            f'<section class="pgroup" id="{g}" aria-labelledby="g-{g}"><h2 id="g-{g}">{t}</h2><p class="gsub">{E(s)}</p>'
            f'<div class="grid3">{"".join(self.card(root, self.packs[k]) for k in ids if k in self.packs)}</div></section>'
            for g, t, _, s, ids in GROUPS)
        demo = (self.demo_figure(root, "Demo K: pick a pack, answer its questions, see the first drafts.")
                if self.demo() else "")
        return (
            f'<section class="ph center"><div class="wrap">'
            f'<p class="kicker mono-label">Packs</p><h1>{E(PACKS_META[1])}</h1>'
            f'<p class="lede">A pack sets up a team in a minute: bots with clear jobs, their skills, and routines that '
            f'stay off until you turn them on. Each pack says what it never does.</p>'
            + (f'<div class="row">{self.demo_button()}</div>' if self.demo() else "") +
            f'</div></section>'
            f'<section class="sec sec-tight" id="all" aria-label="All packs"><div class="wrap">'
            f'<nav class="pfilter" aria-label="Pack groups">{nav}</nav>{groups}</div></section>'
            f'<section class="sec band" aria-labelledby="hw-title"><div class="wrap">'
            f'<div class="sec-top"><div><p class="kicker mono-label">How packs work</p>'
            f'<h2 id="hw-title">Three steps, then it runs.</h2></div></div>'
            f'<ol class="how3">'
            f'<li><span class="n" aria-hidden="true">1</span><h3>Pick a pack</h3><p>In kwant, press + Team in the sidebar '
            f'and pick one under From a template. Its bots join a new team in your space.</p></li>'
            f'<li><span class="n" aria-hidden="true">2</span><h3>Answer a few questions</h3><p>Like “What is your shop '
            f'called?” or “What do you sell?”. The bots keep your answers.</p></li>'
            f'<li><span class="n" aria-hidden="true">3</span><h3>Connect, then switch on</h3><p>Connect what it needs, '
            f'like your email. Routines stay off until you turn them on.</p></li>'
            f'</ol>{demo}</div></section>'
            + self.b.run_your_way(root)
        )

    def pack_body(self, root, p):
        b, pid, label = self.b, p["id"], p["label"]
        g = GROUP_OF[pid]
        bots = p["bots"]
        lead = next((x for x in bots if x.get("lead")), bots[0])
        hero_avs = "".join(self.av(x["avatar_sprite"], "av av-lead" if x is lead else "av") for x in [lead] + [x for x in bots if x is not lead])
        drafts = drafts_rule(p)
        lede = E(p["card_line"]) + (f" {drafts}" if drafts and "for you to send" not in p["card_line"] else "")
        demo = self.demo()
        hero = (
            f'<section class="ph"><div class="wrap ph-grid{"" if demo else " solo"}"><div>'
            f'<nav class="crumbs" aria-label="Breadcrumb"><a href="{root}index.html">kwant</a> <span aria-hidden="true">/</span> '
            f'<a href="{root}packs.html">Packs</a> <span aria-hidden="true">/</span> <span aria-current="page">{E(label)}</span></nav>'
            f'<div class="hero-avs" aria-hidden="true">{hero_avs}</div>'
            f'<p class="kicker mono-label">Pack · {g[2]} · {counts(p)}</p>'
            f'<h1>{E(COPY[pid][1])}</h1>'
            f'<p class="lede">{lede}</p>'
            f'<div class="row"><a class="btn btn-solid px" href="{root}deploy.html">Get kwant, free</a>{self.demo_button()}</div>'
            f'<p class="small">Already use kwant? {E(IN_APP.format(label=label))}</p></div>'
            + (self.demo_figure(root, "Demo K: pick a pack, answer its questions, see the first drafts.") if demo else "")
            + "</div></section>"
        )
        n = len(bots)
        cards = "".join(
            f'<article class="bot px"><span class="bot-av">{self.av(x["avatar_sprite"])}</span>'
            f'<h3>{E(x["name"])}{LEAD if x is lead and n > 1 else ""}</h3>'
            f'<p class="role">{E(x["title"])}</p><p>{E(x["line"])}</p></article>' for x in bots)
        team = (f'<section class="sec band" aria-labelledby="team-title"><div class="wrap">'
                f'<div class="sec-top"><div><p class="kicker mono-label">The team</p>'
                f'<h2 id="team-title">{"One bot, one clear job." if n == 1 else WORDS.get(n, str(n)).capitalize() + " bots, one job each."}</h2></div></div>'
                f'<div class="bots3{" one" if n == 1 else ""}">{cards}</div></div></section>')
        setup = ""
        asks, needs, routines = p.get("asks", []), p.get("needs", []), p.get("routines", [])
        if asks or needs or routines:
            side = ""
            if needs:
                side += ('<article class="listbox px"><h3>It needs</h3><ul class="rt">' + "".join(
                    f'<li>{E(x["label"])}<span>{"Needed" if x.get("required") else "Optional"}</span></li>' for x in needs) + "</ul></article>")
            if routines:
                side += ('<article class="listbox px"><h3>Routines <span class="chip">Off until you turn them on</span></h3><ul class="rt">'
                         + "".join(f'<li>{E(r["name"])}<span>{E(r["when"])}</span></li>' for r in routines) + "</ul></article>")
            if asks:
                bubbles = "".join(f'<li>{self.av(lead["avatar_sprite"])}<div class="bub px">{E(a["label"])}'
                                  f'<small>For example: {E(a["example"])}</small></div></li>' for a in asks)
                head = f"It asks you {WORDS.get(len(asks), str(len(asks)))} thing{'s' if len(asks) != 1 else ''}."
                main = f'<ul class="asks" aria-label="{E(lead["name"])} asks">{bubbles}</ul>'
                setup = (f'<section class="sec" aria-labelledby="ask-title"><div class="wrap split2">'
                         f'<div><p class="kicker mono-label">Setup</p><h2 id="ask-title">{head}</h2>{main}</div>'
                         f'<div class="side">{side}</div></div></section>')
            else:
                setup = (f'<section class="sec" aria-labelledby="ask-title"><div class="wrap">'
                         f'<div class="sec-top"><div><p class="kicker mono-label">Setup</p><h2 id="ask-title">What it needs</h2></div></div>'
                         f'<div class="side side-2">{side}</div></div></section>')
        never = ""
        if p.get("never"):
            rules = p["never"]
            if drafts:
                h = drafts.replace(";", ".").replace(" you", " You")
            elif any("you merge" in r.lower() for r in rules):
                h = "It builds. You merge."
            else:
                h = "It asks you first."
            rows = "".join(f'<li>{self.icon("shield")}<span>{E(never_line(r))}</span></li>' for r in rules)
            never = (f'<section class="sec band" aria-labelledby="nv-title"><div class="wrap"><div class="safe px">'
                     f'<div><p class="kicker mono-label">Never without you</p><h2 id="nv-title">{h}</h2>'
                     f'<p class="safe-say">Word for word from the pack\'s rules. Anything on this list comes to you.</p></div>'
                     f'<ul class="nos">{rows}</ul></div></div></section>')
        skills = ""
        if p["skills"]:
            items = "".join(f'<li class="px"><b>{E(s["name"])}</b><span>{E(you_form(s["description"]))}</span></li>' for s in p["skills"])
            skills = (f'<section class="sec" aria-labelledby="sk-title"><div class="wrap">'
                      f'<div class="sec-top"><div><p class="kicker mono-label">Skills</p><h2 id="sk-title">What it knows how to do.</h2></div></div>'
                      f'<ul class="skills">{items}</ul></div></section>')
        same = [k for k in g[4] if k != pid and k in self.packs]
        rel = (same + [k for k in self.ids if k not in same and k != pid])[:3]
        rel_h = f"Other {g[2].lower()} packs" if len(same) >= 3 else "More packs"
        related = (f'<section class="sec band" aria-labelledby="rel-title"><div class="wrap">'
                   f'<div class="sec-top"><div><h2 id="rel-title">{rel_h}</h2></div>'
                   f'<a class="more-link" href="{root}packs.html">All packs <span aria-hidden="true">→</span></a></div>'
                   f'<div class="grid3">{"".join(self.card(root, self.packs[k]) for k in rel)}</div></div></section>')
        return hero + team + setup + never + skills + self.faq(p) + related + b.run_your_way(root)

    # ---- JSON-LD ----
    def graph(self, path, title, desc, dates, body, pid=None):
        b = self.b
        url = b.page_url(path)
        crumbs = [("kwant", b.SITE_URL + "/"), ("Packs", b.page_url("packs.html"))]
        page = {"@type": "CollectionPage" if pid is None else "WebPage", "@id": url, "name": title, "description": desc,
                "url": url, "image": b.og_image(path), "inLanguage": "en", "dateModified": dates[1],
                "about": {"@id": b.APP_ID}, "isPartOf": {"@id": b.SITE_ID}}
        graph = [page]
        if pid is None:
            page["mainEntity"] = {"@type": "ItemList", "@id": url + "#packs", "numberOfItems": len(self.ids), "itemListElement": [
                {"@type": "ListItem", "position": i + 1, "name": self.packs[k]["label"], "url": b.page_url(f"packs/{k}.html")}
                for i, k in enumerate(self.ids)]}
        else:
            crumbs.append((self.packs[pid]["label"], url))
            graph.append({"@type": "FAQPage", "@id": url + "#faq", "url": url, "mainEntity": [
                {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in b.faq_items(body)]})
        graph.append({"@type": "BreadcrumbList", "itemListElement": [
            {"@type": "ListItem", "position": i + 1, "name": n, "item": u} for i, (n, u) in enumerate(crumbs)]})
        if self.demo():
            graph.append({"@type": "VideoObject", "@id": url + "#demo", "name": "Demo K: a pack sets up a team",
                          "description": "Pick a pack, answer its questions, see the first drafts.",
                          "thumbnailUrl": f"{b.SITE_URL}/assets/media/{DEMO}-poster.webp",
                          "contentUrl": f"{b.SITE_URL}/assets/media/{DEMO}.mp4", "uploadDate": dates[1]})
        data = json.dumps({"@context": "https://schema.org", "@graph": graph}, ensure_ascii=False, separators=(",", ":"))
        return f'<script type="application/ld+json">{data.replace("</", "<" + chr(92) + "/")}</script>\n'

    def dates(self, *paths):
        """(first, last) commit day of the pack files behind a page; today when uncommitted or without git."""
        today = datetime.date.today().isoformat()
        rel = [str((self.dir / x).relative_to(self.b.ROOT)) for x in paths]
        try:
            out = subprocess.run(["git", "log", "--format=%cs", "--", *rel], cwd=self.b.ROOT, capture_output=True,
                                 text=True, check=True).stdout.split()
            dirty = subprocess.run(["git", "status", "--porcelain", "--", *rel], cwd=self.b.ROOT, capture_output=True,
                                   text=True, check=True).stdout.strip()
        except (OSError, subprocess.CalledProcessError):
            return today, today
        if not out:
            return today, today
        return out[-1], today if dirty else out[0]

    def render(self, path, meta, body, dates):
        b = self.b
        root = "../" * path.count("/")
        built = b.page(meta, body, root, dates)
        css = f'<link rel="stylesheet" href="{root}assets/css/site.css">'
        built = built.replace(css, css + f'\n<link rel="stylesheet" href="{root}assets/css/packs.css">', 1)
        built = re.sub(r'<script type="application/ld\+json">.*?</script>\n',
                       lambda _: self.graph(path, meta["title"], meta["description"], dates, body, meta.get("pack")), built, count=1, flags=re.S)
        out = b.OUT / path
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(b.clean_links(b.version_urls(built), path))


def build(b, written, lastmod, metas):
    """Writes site/packs.html and site/packs/<id>.html, and adds them to the sitemap, llms.txt and the nav."""
    s = Site(b)
    paths = ["packs.html"] + [f"packs/{pid}.html" for pid in s.ids]
    b.built_paths().update(paths)  # the nav's Packs link and Popular packs point at these pages from now on
    for stale in (b.OUT / "packs").glob("*.html"):
        if stale.name.removesuffix(".html") not in s.ids:
            stale.unlink()
    all_dates = s.dates(*s.ids, "index.json")
    pages = [("packs.html", {"path": "packs.html", "title": PACKS_META[0].format(n=len(s.ids)), "description": PACKS_META[2],
                             "card_title": "Packs", "active": "packs"}, s.packs_body, all_dates)]
    for pid in s.ids:
        title, _, desc = COPY[pid]
        pages.append((f"packs/{pid}.html", {"path": f"packs/{pid}.html", "title": title, "description": desc,
                                            "card_title": s.packs[pid]["label"], "active": "packs", "pack": pid},
                      lambda root, p=s.packs[pid]: s.pack_body(root, p), s.dates(pid)))
    for path, meta, body_of, dates in pages:
        s.render(path, meta, body_of("../" * path.count("/")), dates)
        written.append(path)
        lastmod[path], metas[path] = dates[1], meta
