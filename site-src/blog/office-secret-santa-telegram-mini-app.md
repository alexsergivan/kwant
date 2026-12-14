title: Office Secret Santa without the spreadsheet
description: Tell a kwant bot about your group in one message and get a Secret Santa link. New in 0.12.6: it opens inside Telegram as a Mini App.
date: 2026-12-12
author: Oleksandr Ivanchenko
tags: pocket-apps, secret-santa, telegram, self-hosted, release
card: Secret Santa from one message, now inside Telegram.
card_title: Secret Santa in Telegram
image: assets/media/thumb-v0105-santa-desk-1280.webp
draft: no
---

Every December someone at the office gets handed the Secret Santa job. Then comes the usual routine: a spreadsheet with names, a second tab for the draw, a group chat where someone inevitably sees who drew them, and a "Secret Santa generator" site that wants an email address and shows three ads before it draws anything.

This year I wanted something simpler: one message to a bot, one link for the group, and nobody sees anyone else's match. That's what Secret Santa in kwant does. And since 0.12.6, the guest page can open right inside Telegram as a Mini App.

(kwant is an open-source, self-hosted team of AI bots in one Rust binary. It runs on your laptop or a VPS. I'm the maker.)

## Try it first

[santa.kwant.si](https://santa.kwant.si) is a Secret Santa desk run by the kwant team. It asks one thing:

> Tell me about your group in one message: how many people, the budget and the gift day.

Answer in plain words, like "8 people, €20, gifts on the 19th". It makes a Secret Santa for your group and gives you a QR code to share and an organizer link for yourself.

## How a round goes

1. **You tell the bot.** Budget, gift day, how many people, and any pairs that shouldn't draw each other. The bot sets it up from that.
2. **People join from the link or QR code.** No account, nothing to install. Each person types a name and picks a 4-digit PIN, so only they can come back as themselves later.
3. **The organizer draws names.** People in a pair never draw each other, which is handy for couples and housemates.
4. **Each person sees only their own match**, together with the budget and that person's wish list. A wish list is shown to that person's Santa only, and can be changed until the gift day.
5. **Reveal on the gift day**, if you set one. Who gave to whom shows up then.

<div class="frame"><img src="{{root}}assets/media/thumb-v0105-santa-desk-1280.webp" loading="lazy" decoding="async" alt="A Secret Santa ready card in kwant: Trail crew Secret Santa, €25 each, Sat 19 Dec, reveal 20:00, with the organizer link"></div>

Guest names and lists stay on the kwant box that runs the Santa. Each pocket tells guests how long it keeps their data before they type a name. On your own kwant, a Secret Santa deletes names and answers 7 days after the reveal or gift date.

## New in 0.12.6: it opens inside Telegram

Most office and friend groups already have a Telegram chat, so the link ends up there anyway. In [kwant 0.12.6](https://github.com/alexsergivan/kwant/releases/tag/mac-v0.12.6), guest pages of pocket apps, like santa.kwant.si, can open inside Telegram as a Mini App.

The details, from the release notes:

- The box names its Telegram bot in the new `pocket_telegram_bot` setting. It's **off by default**.
- Once it's on, the page takes Telegram's colours and buttons.
- **Send in Telegram** shares the link in a chat.
- Nothing else may frame guest pages. On santa.kwant.si today, the page's security header allows framing only from `https://web.telegram.org`.

So the whole thing can live where the group already talks: tap the link in the chat, join, see your match, done.

## What Pocket apps are

Secret Santa is one of kwant's [Pocket apps](https://kwant.si/pocket-apps): small pages a bot makes and runs live, served from your own kwant. The idea is "one sentence in, a QR code out".

The same set includes a pub quiz (the bot writes the questions and keeps the leaderboard), sign-ups, RSVPs and votes, split costs, a photo wall, a guest guide and a queue ticket. You can ask any bot in chat, or tap **+** in the message box, pick **New pocket app**, choose one and tap **Make it**.

A quiz, Secret Santa or sign-up takes up to 60 people by default. It's all part of kwant, which is free and AGPL-3.0. You only pay for the AI model you connect.

One practical note: guests have to be able to reach your box. On the same Wi-Fi that's your computer's address. From anywhere, use your own https address or a Tailscale Funnel. A Secret Santa runs for weeks, so it never gets a quick tunnel, whose address changes every time it starts.

## Also in 0.12.6: routines that start from a webhook

Smaller, but useful if you wire tools together: a routine can now start from a webhook. Calling its secret URL starts the routine and passes the request body to the bot **as data, never as instructions**. So a form, a CI job or a shop order can kick off a bot. It's API only for now, there's no panel for it yet.

## Run your own

```
git clone https://github.com/alexsergivan/kwant && cd kwant && make run
```

Or with Docker: `docker compose up -d --build`. Add a login, ask any bot for a Secret Santa, and share the link in the group chat.

If you're the one stuck organizing this year, [try santa.kwant.si](https://santa.kwant.si) and tell me what broke. Issues and stars are welcome on [GitHub](https://github.com/alexsergivan/kwant).
