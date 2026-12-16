title: A map of your repo in plain words, drawn by a bot
description: Back in a repo after three weeks? kwant's Map has a bot draw its parts, arrows and risky spots. Then a bot adds rate limiting and the map shows it.
date: 2026-12-08
author: Oleksandr Ivanchenko
tags: dev-mode, map, self-hosted, coding, go
slug: a-map-of-your-repo-in-plain-words
card: Your repo, drawn in plain words.
card_title: A map of your repo
image: assets/media/mapstory-after.webp
draft: no
---

You know the feeling. You open a side project you haven't touched in three weeks and you don't remember how it fits together. Which folder answers requests? Where does the data live? What talks to the outside world? What will hurt if you break it?

You can read every file again. Or you can look at a map.

kwant's Dev desk has a **Map** tab. Press **Draw the map** and the team's lead bot reads the repo and draws it as 5 to 12 parts in plain words, with arrows between them and the outside services at the edge. It also marks the risky parts. I tried it on a small real project, then had a bot change that project and drew the map again. Here's how it went.

<div class="frame"><img src="{{root}}assets/media/mapstory-after.webp" width="1800" height="674" loading="lazy" decoding="async" alt="kwant's Dev desk Map of snip: Command line tool, Web page, Front door, Speed limiter, API keys, Server start-up, Click counter, Daily digest, Database and Packaging, with Fly.io, Slack and GitHub Actions at the edge"></div>

## The project: snip

**snip** is a tiny self-hosted link shortener in Go, the kind of thing you build over a weekend and then forget. About 800 lines, one binary, one SQLite file:

- an HTTP API to create links with an API key, plus the redirects,
- API keys stored only as hashes,
- a click counter that batches clicks in memory and writes daily totals every 5 seconds,
- a daily digest that posts yesterday's top links to a Slack webhook,
- a one-page web UI and a CLI (`snip add`, `snip ls`, `snip stats`),
- a Dockerfile, a `fly.toml` and a GitHub Actions workflow.

Small, but it has eight packages and three outside services. Too much to keep in your head after three weeks.

## Drawing the map

In kwant I made a team from the **Coding** template (Ada leads, Rex builds the backend, Pixel the frontend, Sam tests) and pointed its folder at the snip checkout. Dev mode picks the repo up from the team's folder. It doesn't need a GitHub remote, a local git checkout is enough. Then **Dev desk › Map › Draw the map**.

Ada, the lead, read the folders, the entry points, `go.mod`, the Dockerfile, `fly.toml`, the CI workflow and the README. That drawing turn can only read: it may read and search files and save the map, and nothing else runs, whatever a file says. It's told to look at env file names, never their values. Then kwant checks the map before storing it. About a minute later:

<div class="frame"><img src="{{root}}assets/media/mapstory-before.webp" width="1800" height="611" loading="lazy" decoding="async" alt="The first map of snip, drawn by Ada from main at fdf3b85: Web page, Command line tool, Server start-up, Links and redirects, Key check, Click counter, Daily Slack summary, Link storage, Packaging and shipping, and Slack, Fly.io and GitHub Actions outside"></div>

That's snip. The web page and the CLI call the front door, the front door checks keys and feeds clicks to the counter, everything ends up in the SQLite file, and the shipping part deploys to Fly.io. Under the map, **Dependencies** lists what `go.mod` pulls in (10 Go modules from proxy.golang.org), read from the manifest and never run.

The side panel opens with a short summary, so a newcomer gets the whole idea in three sentences.

## Click a part

Click any part and the rest of the map fades, except its neighbours. The panel says what the part does, which folders it holds, its key files and who it talks to, both ways:

<div class="frame"><img src="{{root}}assets/media/mapstory-part-redirects.webp" width="1800" height="913" loading="lazy" decoding="async" alt="The Links and redirects part selected: folder internal/api/, key files api.go and api_test.go, a Live system flag the bot added, and its arrows to Web page, Key check, Click counter and Link storage"></div>

Every name in **Talks to** is a button, so you can walk the project part by part. The arrow keys work too.

## Live wires: the parts that can hurt

The striped parts with a ⚡ are **live wires**: parts that touch money, production, secrets, customer data or a live system. There are two kinds, and the map tells them apart:

- **kwant's own rules** draw solid stripes. They come from the same path rules kwant uses to size a change's risk: sign-in or password files mean *secrets*, database migrations mean *customer data*, deploy and CI files mean *production*, payment files mean *money*.
- **The bot's read** draws faint stripes and says so: "The bot's read: not checked by a rule".

On snip, the rules flagged the key checker (secrets), the database (`001_init.sql` is a migration, so customer data) and the shipping part (Dockerfile, `fly.toml` and the workflow, so production). Ada added her own read on the redirects: real visitors hit them, so it's a live system.

<div class="frame"><img src="{{root}}assets/media/mapstory-part-storage.webp" width="1800" height="731" loading="lazy" decoding="async" alt="The Link storage part selected: Customer data, Why it's a live wire: Has database migrations, from the risk rules, with key files store.go and migrations/001_init.sql"></div>

That's the part I care about most when I come back to a repo: before I touch anything, I know which corners need care. **Live wires**, **Bots working** and **Dependencies** are toggles above the map, so you can turn a layer off when you just want the shape.

## Then a bot changes something

A map you only look at once is a poster. The point is to keep it next to the work. So I asked the team for a real change, in the @coding chat:

> @Rex please add rate limiting to snip. People could hammer POST /api/links and the redirects. Make a small internal/ratelimit package (token bucket, standard library only), 10 new links per minute per API key and 60 redirects per minute per client IP, 429 with Retry-After, configurable with env vars, with tests. Work on a branch called rate-limit. I'll merge it.

Rex built it on the branch: a `ratelimit` package, the limits wired into the API, a README line and tests. He asked before each command he wanted to run (building and smoke-testing the server locally), and I allowed them. Then he handed it to Sam. Sam ran vet and the race tests three times, broke the code on purpose to make sure the new tests catch it, added edge-case tests (IPv6 visitors, Fly's client IP header, bad env values) and wrote back: "I didn't edit fly.toml, push or merge. The branch is yours to merge."

<div class="frame"><img src="{{root}}assets/media/mapstory-team-chat.webp" width="1260" height="1000" loading="lazy" decoding="async" alt="Sam's review in the @coding chat: what was checked, what was run, the tests added on the rate-limit branch, and 'The branch is yours to merge'"></div>

I merged. The Dev desk's **What landed** tab turned both commits into plain-words cards with a risk label:

<div class="frame"><img src="{{root}}assets/media/mapstory-landed.webp" width="1440" height="1800" loading="lazy" decoding="async" alt="Dev desk What landed: 'Snip now limits how fast links are made and how often short links are opened', marked high risk, and Sam's test commit, marked low risk"></div>

## The map after the change

A drawn map doesn't redraw by itself yet, so I asked Ada for a new drawing. While she drew, the old map stayed on screen with a "drawing a new map" banner. A minute later the new map was drawn from the merged commit:

<div class="frame"><img src="{{root}}assets/media/mapstory-before-after.webp" width="1800" height="1425" loading="lazy" decoding="async" alt="Before and after: the first map at fdf3b85 and the new map at 508a0b9 with a new Speed limiter part between the Front door and API keys"></div>

There's a new part, **Speed limiter**: "Stops any one key or visitor from making too many links or redirects per minute, answering 'too many requests' when they do." It holds `internal/ratelimit/`, and the front door has a new arrow into it: *checks the limits*.

<div class="frame"><img src="{{root}}assets/media/mapstory-speed-limiter.webp" width="1800" height="521" loading="lazy" decoding="async" alt="The Speed limiter part selected: folder internal/ratelimit/, key file ratelimit.go, the per-key token bucket, called from Front door (links and redirects): checks the limits"></div>

Ada reads the repo fresh each time, so some names shift between drawings ("Links and redirects" became "Front door"). The shape stays the same, and the change is right where you'd look for it. She also marked Fly.io as a live system this time, because it hosts the public short links.

Here's the map in motion: picking parts, the side panel, and the layers on and off.

<div class="frame"><video data-autoplay controls muted playsinline loop preload="none" width="1600" height="900" aria-label="Exploring the snip map in kwant: selecting Speed limiter, Front door and Database, then turning Live wires and Dependencies off and on" data-poster="{{root}}assets/media/mapstory-explore-poster.webp"><source src="{{root}}assets/media/mapstory-explore.mp4" type="video/mp4"></video><noscript><video controls muted playsinline loop width="1600" height="900" poster="{{root}}assets/media/mapstory-explore-poster.webp"><source src="{{root}}assets/media/mapstory-explore.mp4" type="video/mp4"></video></noscript></div>

## Why I like it

- **Coming back to a repo:** you see its shape in one screen instead of re-reading everything.
- **A new contributor** gets parts in plain words, the folders behind each one, and where it's dangerous.
- **Before you hand work to a bot**, you can see which part the change lands in and whether it's a live wire.
- **After the bot is done**, a new drawing shows where the change landed.

The Map needs Dev mode on and a team whose lead runs on Claude or Codex with tool checks on. kwant won't run a read-only drawing turn on a plain API key, because there it can't hold the bot to reading.

## Try it

1. Install kwant (open source, AGPL-3.0, runs on your laptop or a VPS): [kwant.si](https://kwant.si).
2. Make a team from the Coding template and point its folder at a repo.
3. Turn on Dev mode, open **Dev desk › Map** and press **Draw the map**.

Then tell me what it drew for your repo. I'm curious which parts it gets right on the first try and which ones surprise you. More about Dev mode is in the [docs](https://kwant.si/docs/dev-mode), and the code is on [GitHub](https://github.com/alexsergivan/kwant).
