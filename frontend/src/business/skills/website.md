---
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
- Never publish, buy a domain, connect payments or change DNS. Prepare it and ask.
