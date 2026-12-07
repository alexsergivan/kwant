title: kwant got a new look: light mode, bot buddies and a calmer screen
description: kwant 0.11.0 ships a Light theme, a pixel buddy with a status ring for every bot, a tidier sidebar, a "N working" pill and a Panel. What changed and why.
date: 2026-12-07
author: Oleksandr Ivanchenko
tags: release, design, light-mode, new-look, self-hosted
slug: kwant-got-a-new-look
card: Light + dark. Calmer. Status at a glance.
card_title: kwant got a new look
image: assets/media/newlook-hero-split.webp
draft: no
---

kwant 0.11.0 shipped on December 5 with a complete new look. The old one was dark only and showed a lot at once. The new one has two modes, light and dark, and one rule: you should be able to look at the screen for two seconds and know who's working, who's waiting for you, and what needs your answer.

Here's the same screen, same demo data, in both modes:

<div class="frame"><img src="{{root}}assets/media/newlook-hero-split.webp" width="1600" height="900" loading="lazy" decoding="async" alt="The same kwant chat screen split diagonally: light mode on the left, dark mode on the right"></div>

And here's the theme switching live. Light, dark, light again, first by following the computer's setting, then by picking it in Settings:

<div class="frame"><video data-autoplay controls muted playsinline loop preload="none" width="1600" height="900" aria-label="kwant switching from light to dark and back, first by following the system setting, then from Settings, Appearance" data-poster="{{root}}assets/media/newlook-theme-switch-poster.webp"><source src="{{root}}assets/media/newlook-theme-switch.mp4" type="video/mp4"></video><noscript><video controls muted playsinline loop width="1600" height="900" poster="{{root}}assets/media/newlook-theme-switch-poster.webp"><source src="{{root}}assets/media/newlook-theme-switch.mp4" type="video/mp4"></video></noscript></div>

## Light mode, finally

kwant had one look for a long time. Now it has two. Open **Settings › All spaces › Appearance** and pick **System**, **Light** or **Dark**. System follows your computer, so kwant flips when your Mac or Linux box does.

While I was in there I added a few more dials, all saved on the device you're using:

- **Text size:** 90, 100 or 115%.
- **Reduce motion**, **Blur** and **Shine**, if you want it quieter or you're on a slow machine.
- **Show more detail:** tool calls and commands open in the chat instead of behind "Show details".

<div class="frame"><img src="{{root}}assets/media/newlook-appearance.webp" width="1600" height="900" loading="lazy" decoding="async" alt="kwant's Settings, Appearance page with the Theme choice (System, Light, Dark), shown in light and in dark"></div>

One thing to know if you're upgrading: Theme starts on **System**. If your computer is set to light, kwant opens in Light. Want the old look back? Pick **Dark** and you're home.

## Every bot is a little buddy now

Each bot is a small pixel buddy on a softly tinted tile, with a **ring that shows what it's doing**. Next to it, one plain status line, the same words everywhere (the bot list, the chat header, team cards):

- **Working**
- **Waiting for you**
- **Standing by**
- **Done**
- **Stuck**

The AI a bot runs on used to sit in the corner of its picture. It moved into the tooltip, so the picture stays clean.

## A calmer sidebar

The old sidebar tried to show everything at once. The new one has an order: **Search**, then **Needs you** with one count, then **Pinned** pages (All pages holds the rest), then **Bots** and **Channels**. Each bot says what it's doing in its own row, and a team shows a one-line summary like "1 needs you".

<div class="frame"><img src="{{root}}assets/media/newlook-sidebar.webp" width="1600" height="1070" loading="lazy" decoding="async" alt="The kwant sidebar before (0.10) and after (0.11) in light and dark: the new one has Search, Needs you, Pinned, Bots with status lines and Channels"></div>

A few smaller changes in the same spirit:

- A bot that needs you says it once, in words, instead of a ✋ count.
- One + per section adds a bot, a channel or a team, and you can start a team from a template.
- The space rail shows a quiet dot where something needs you, not a number.
- You can drag the sidebar's edge to resize it. Each space remembers its own width.

Same chat, before and after, in dark:

<div class="frame"><img src="{{root}}assets/media/newlook-before.webp" width="1440" height="1000" loading="lazy" decoding="async" alt="The old kwant look (0.10) in dark mode: Inbox, a Needs you box in the sidebar and Bot browser in the header"></div>

<div class="frame"><img src="{{root}}assets/media/newlook-dark.webp" width="1440" height="1000" loading="lazy" decoding="async" alt="The new kwant look (0.11) in dark mode: Needs you, Pinned, Bots with status rings and a Panel button"></div>

And in light:

<div class="frame"><img src="{{root}}assets/media/newlook-light.webp" width="1440" height="1000" loading="lazy" decoding="async" alt="The new kwant look (0.11) in light mode, the same chat with Ben waiting for an answer"></div>

## Who's busy, at a glance

On desktop there's a **"N working · View"** pill in the chat header. Click View and you get each busy bot, what it's doing, for how long, with **Open** and **Stop** buttons. It replaces the strip of working bots above the chat (the phone keeps the strip).

<div class="frame"><img src="{{root}}assets/media/v0110-working-pill-1440.webp" width="1440" height="800" loading="lazy" decoding="async" alt="The 1 working pill in the kwant chat header opened: Ann is working, with Open and Stop buttons"></div>

## A Panel beside every chat

The **Bot browser** button became a **Panel** button. It opens a Panel on the right with **Browser**, **Terminal**, **Files** and **Side tasks** tabs. Drag its edge to set the width (it's kept per space), hit Enlarge for the whole screen, Esc closes it. Logins now live inside Browser, and the side-task bar above the chat moved into the Side tasks tab, with Stop and Archive on each row. In a chat with one bot there's also a **Tools** tab.

<div class="frame"><img src="{{root}}assets/media/v0110-panel-1440.webp" width="1440" height="800" loading="lazy" decoding="async" alt="The kwant Panel open beside a chat, on its Files tab"></div>

## Why bother

Because kwant is a team of bots, and a team only works if you can see what it's up to without reading everything. A calmer screen means the one thing that needs you stands out. Status colours now mean the same thing everywhere, there's one button style (primary, quiet or danger), labels are sentence case, and there are five text sizes instead of a pile of one-offs.

It's all in 0.11.0 and later, and it's all open source, so if something about the look bugs you, you can [open an issue](https://github.com/alexsergivan/kwant/issues) or send a pull request. The main pieces: the new look and Light theme ([#1586](https://github.com/alexsergivan/kwant/pull/1586)), calmer sizes and buttons ([#1592](https://github.com/alexsergivan/kwant/pull/1592)), bot buddies ([#1587](https://github.com/alexsergivan/kwant/pull/1587)), the tidier sidebar ([#1601](https://github.com/alexsergivan/kwant/pull/1601)), the working pill ([#1606](https://github.com/alexsergivan/kwant/pull/1606)), the Panel ([#1617](https://github.com/alexsergivan/kwant/pull/1617)) and the Tools tab ([#1628](https://github.com/alexsergivan/kwant/pull/1628)).

## Try it

1. Install kwant (open source, AGPL-3.0, runs on your laptop or a VPS): [kwant.si](https://kwant.si).
2. Open **Settings › All spaces › Appearance** and pick your mode.
3. Tell me which one you stayed on. I'm genuinely curious if it's light or dark.

The full list is in the [changelog](https://kwant.si/changelog) and the [0.11.0 release](https://github.com/alexsergivan/kwant/releases/tag/mac-v0.11.0).
