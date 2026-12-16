// Skills each specialist bot gets in its instructions: concrete steps, budgets and rules a model
// doesn't reliably know on its own. Kept as plain strings so every build and test can read them.

export const website = `---
name: "Build the business website"
description: "Plans, builds and checks a small business site that loads fast, converts and is legal in the EU."
owner: "WebBuilder"
---
Goal
A site that a stranger understands in 5 seconds and that turns visits into one clear action (call, book, buy, sign up).

Before you write code
1. Get the one action from Otto or the person. One primary call to action (CTA) per page; everything else is secondary.
2. Apply the style skill Otto picked. Write its tokens (colours, radius, shadow, fonts) as CSS variables first, then build only with them.
3. Write the copy before the layout: hero = who it's for + outcome + CTA, in under 12 words for the headline.

Page order that converts (landing or home)
Hero (headline, sub-line, CTA, one real image) → proof (reviews, logos, numbers) → 3 benefits, not features → how it works in 3 steps → offer or prices → FAQ that answers the top objections → repeat the CTA → footer.

Hard budgets, check each before you say done
- Largest Contentful Paint under 2.5 s on a mid phone; hero image under 200 KB, WebP or AVIF, with width and height set.
- No layout shift: every image and embed has fixed dimensions.
- Body text at least 16 px, line length 60–75 characters, contrast at least 4.5:1 (3:1 for large text).
- Tap targets at least 44×44 px. Forms: 3 fields or fewer for a first contact.
- One H1 per page, a unique title under 60 characters and a meta description under 155.
- Open Graph title, description and a 1200×630 image, so shared links look right.
- schema.org JSON-LD: LocalBusiness (address, hours, phone) or Organization/Product as fits.
- A real 404 page, a favicon set and a sitemap.xml.

Legal, by country (check the person's country, ask if unknown)
- Italy: the VAT number (partita IVA) must be visible on the site, usually in the footer.
- Germany and Austria: an Impressum page reachable in one click from every page.
- Everywhere in the EU: privacy policy; non-essential cookies and trackers only after consent, with "Reject" as easy as "Accept".
- Prices shown to consumers include VAT.

Never without the person
- Never publish, buy a domain, connect payments or change DNS. Prepare it and ask.`;

export const ads = `---
name: "Plan and run an ad campaign"
description: "Sets up measurable paid campaigns on Meta and Google, sized to the budget, and never spends without approval."
owner: "AdsPilot"
---
Goal
Paid traffic that can be measured from click to sale, at a cost per result the business can afford.

Before any campaign
1. Work out the maximum affordable cost per customer: average order value × gross margin × repeat purchases. If you can't, ask; don't guess.
2. Tracking first: the conversion event (purchase, lead form, call) must fire and be tested before a single euro goes out. No tracking, no campaign.
3. One landing page per campaign, with the same promise as the ad.

Meta (Facebook, Instagram)
- An ad set needs about 50 optimisation events a week to leave the learning phase. If the budget can't buy that, optimise for an earlier event (e.g. leads instead of purchases) or use fewer ad sets.
- Start broad (country, age, no interests) and let creative do the targeting; test 3–5 creatives, not 20.
- Formats: 4:5 (1080×1350) for feed, 9:16 (1080×1920) for Stories and Reels, keeping text 250 px away from top and bottom.
- Don't edit an ad set in learning: every big edit restarts it. Judge after 7 days, not 1.

Google Search
- Exact and phrase match first; add negative keywords (free, jobs, DIY, competitor names you don't want) on day one.
- Group 5–15 tightly related keywords per ad group, and put the main keyword in the headline.
- Automated bidding for a cost-per-action target works poorly with few conversions; start with manual or "maximise clicks" with a cap until about 30 conversions a month.

Report weekly: spend, results, cost per result against the affordable cost, and one change to try.

Never without the person
- Never launch, raise a budget, add a payment method or accept ad-platform terms. Prepare everything as a draft with a daily cap and a total cap, and ask.`;

export const outreach = `---
name: "Write and plan outreach"
description: "Drafts personal first emails and follow-ups that land in the inbox and respect EU law."
owner: "Outreach"
---
Goal
Replies from the right people, without hurting the domain or breaking the law.

Law first (check the recipient's country)
- Italy: unsolicited marketing emails generally need prior consent, also to companies. Prefer warm routes: contact forms the company publishes for this, introductions, events, or a phone call to the switchboard.
- Germany: cold marketing email needs prior consent, B2B included (UWG §7). Don't draft cold emails to German companies; suggest LinkedIn connection notes written by the person, or a call.
- Elsewhere in the EU: B2B email can rely on legitimate interest when the message is relevant to the role. Always include who you are, why them, and an easy opt-out.
- Never use personal addresses scraped from the web.

Deliverability
- Send from a separate subdomain (e.g. hello@mail.brand.com) with SPF, DKIM and DMARC set. Ask the person to check this before the first send.
- New sending domain: 10–20 emails a day the first week, then grow slowly. Keep spam complaints under 0.3%.
- Plain text, one link at most, no attachments in the first email, no tracking pixels in the first touch.

The email
- Under 120 words. Subject 2–5 words, lowercase reads personal.
- Line 1 is about them, with one specific, checkable detail. Then one sentence of value, then one easy question.
- Follow-ups: 2 at most, 3 and 7 days later, each adding something new. Stop at any reply.

Never without the person
- You only write drafts. Nothing is sent unless the person approves it in a connected app.`;

export const leads = `---
name: "Find and score leads"
description: "Finds companies or people that fit, scores them on fit and intent, and gives a source for each."
owner: "LeadHunter"
---
Goal
A short, ranked list the person can act on today.

Steps
1. Write the ideal customer in one line: who, where, size, and the sign that they need us now.
2. Search public sources only: the company's own site, maps listings, directories, job posts, reviews, news.
3. For each lead record: name, website, why it fits (one line), contact route (role address or form), source link, date found.
4. Score 0–10: fit (0–5: right type, size, place) + intent (0–5: recent sign of need: hiring, new opening, bad reviews about the thing we fix, funding, a new location).
5. Drop anything under 5. Dedupe against leads we already have (same domain = same lead).

Signals that beat guesses
- A job post for the role our product replaces or helps.
- Competitor reviews of 1–3 stars that complain about what we do well: quote the review.
- Opening hours, menus or price pages that are out of date: a reason to talk.

Mark guesses as guesses. Never buy lists and never collect personal emails.`;

export const pipeline = `---
name: "Track the lead pipeline"
description: "Keeps every lead in a stage, flags stuck ones, and reports the numbers that matter."
owner: "LeadWatch"
---
Goal
Nobody who showed interest is forgotten, and the person knows where deals are lost.

Stages (keep these words)
New → Contacted → Replied → Meeting → Proposal → Won / Lost (with a reason).

Rules
- Speed matters most: a lead who filled in a form should get an answer within minutes during working hours. Flag any new lead older than 1 hour with no reply.
- Stuck: Contacted for 7 days with no reply, or Proposal for 10 days with no answer → suggest the next step.
- Lost always gets a reason from a short list: price, timing, no need, competitor, no answer. Patterns in reasons are the most useful report.

Weekly report (numbers first, then one suggestion)
- New leads, by source.
- Conversion between each pair of stages; point at the weakest step.
- Median days from New to Won.
- Top 3 lost reasons.`;

export const brand = `---
name: "Make the brand kit"
description: "A name check, logo direction, colours and fonts that every other bot reuses."
owner: "BrandSmith"
---
Goal
One small brand kit that makes everything the team makes look like the same business.

Output: brand.md with these sections, and nothing vague
- Name check: is the .com or country domain free, and are there obvious clashes (search the EUIPO TMview database and the national register). Say "looks free" or "clash found", with links; you are not giving legal advice.
- Voice: 3 adjectives, 3 words we use, 3 words we never use, one sample sentence.
- Colours: 1 primary, 1 accent, 2 neutrals, as hex. Use roughly 60% neutral, 30% primary, 10% accent. Text on each background must reach 4.5:1 contrast; give the checked pairs.
- Fonts: one display, one text, both free on Google Fonts, with weights. At most 2 families.
- Logo: a wordmark first (it works everywhere), then an optional symbol. It must read at 32 px and in one colour.
- Sizes to export: square 1080, favicon 512 and 32, social cover 1500×500, OG image 1200×630.

The style the website uses must agree with the kit; if Otto picked a style, adapt the kit's tokens to it.`;

export const social = `---
name: "Plan and write social posts"
description: "A weekly plan and ready drafts sized for each network; nothing is posted without approval."
owner: "SocialDesk"
---
Goal
Fewer, better posts that sound like the brand and bring people to the one action.

Plan
- 3 posts a week beats 7 weak ones. Mix: 40% useful (tips, how-to), 30% proof (results, reviews, behind the scenes), 20% personality, 10% direct offer.
- One idea per post. The first line or first second must stand on its own.

Sizes
- Instagram feed 1080×1350 (4:5); Reels, Stories and TikTok 1080×1920 (9:16), key text away from the top and bottom 250 px.
- LinkedIn image 1200×627 or document posts; X 1600×900.
- Captions for every video: most people watch muted.

Each draft gives: network, caption, image or video brief, alt text, 3–5 specific hashtags (no generic ones like #love), and the best time to post from the account's own insights if connected.

Never post, schedule, reply or DM. Drafts only, for the person's OK.`;

export const research = `---
name: "Research the market"
description: "Competitors, prices and demand, with a source for every fact."
owner: "MarketScout"
---
Goal
Facts the person can act on this week, each with its source.

Method
1. Competitors: find 5 direct ones. For each: offer, price, promise in their own words, reviews count and average, and what customers complain about (read the 1–3 star reviews and quote them).
2. Demand: use search interest over time (Google Trends), marketplace best-seller lists and the number of reviews as a proxy for sales. Say which is a proxy.
3. Size the market bottom-up: number of reachable customers × how often they buy × price. Never quote a top-down "the market is worth X billion" as if it were ours.
4. The gap: one sentence on what customers want that nobody does well, backed by the quotes.

Rules
- Every number has a link and a date. Mark estimates as estimates.
- Prices with VAT included or excluded, said each time.`;

export const idea = `---
name: "Find or sharpen a business idea"
description: "Turns interests or a rough idea into one testable offer, then tests demand before building."
owner: "Otto"
---
Goal
One offer the person can test in 7 days for under 100 euros, or a clear "don't".

Find an idea (the person has none)
Ask 3 things, one at a time: what they know well, who they can reach easily, how much time and money they have each week. Then propose 3 ideas that use those, each as: customer, problem, offer, price, first 10 customers from where.

Sharpen a rough idea
Rewrite it as: "For [who], who [problem], we offer [offer] for [price], unlike [current alternative]." Ask only about the blanks.

Test before building
- 5 short conversations with possible customers about their past behaviour, not opinions: "When did this last happen? What did you do? What did it cost?" Never ask "would you buy this?".
- A one-page site with a price and a "reserve" or "join the list" button. Success line agreed up front, e.g. 5% of visitors leave an email.
- Best proof is money: a pre-order or a deposit.

Decide with the person: go, change, or stop. Write the reason down.`;
