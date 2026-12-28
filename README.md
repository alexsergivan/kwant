<h2 align="center">Grok Bot, Claude Duet and OpenAI Dots, but yours:<br>self-hosted, on accounts you already pay for.</h2>

<p align="center">
  <a href="docs/media/kwant-demo.webp"><img src="docs/media/kwant-demo.webp" alt="18-second demo: you ask Ann, the lead bot, whether checkout is slow; she hands it to Ben and gets his answer back; Ben's risky command waits for your Allow once; the Inbox shows the task done with Checked: Review by Ann passed." width="960"></a>
</p>

<p align="center">A team of AI bots on your laptop or server. The lead bot hands work to the others,<br>risky steps wait for your OK, and “done” means a check passed, not a bot’s word.</p>

<p align="center"><b>One ~50 MB download</b> for a server: a single Rust binary with the web app inside.<br><b>No telemetry · no sign-up · open source (AGPL-3.0)</b></p>

```sh
curl -fsSL https://kwant.si/install.sh | sh
```

<p align="center"><sub>Linux (x86_64, arm64) or Mac, no sudo, checks the download’s SHA-256. Or get the desktop app:</sub></p>

<p align="center">
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_universal.dmg"><img src="https://img.shields.io/badge/Download-macOS-5c3fd0?style=for-the-badge&logo=apple&logoColor=white&labelColor=160c3a" alt="Download kwant for macOS"></a>
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_amd64.deb"><img src="https://img.shields.io/badge/Download-Linux_.deb-5c3fd0?style=for-the-badge&logo=linux&logoColor=white&labelColor=160c3a" alt="Download kwant for Linux (.deb)"></a>
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_x86_64.AppImage"><img src="https://img.shields.io/badge/Download-Linux_AppImage-5c3fd0?style=for-the-badge&logo=linux&logoColor=white&labelColor=160c3a" alt="Download kwant for Linux (AppImage)"></a>
  <br>
  <sub>macOS: one app for Apple silicon and Intel · Linux x86_64 (beta): .deb or AppImage · A server: <a href="#self-hosting-on-a-vps">binary or Docker</a> · Phone: <a href="#on-your-phone-iphone-and-android">add it to your Home Screen</a> · <a href="https://github.com/alexsergivan/kwant/releases/latest">All downloads</a></sub>
</p>

<p align="center">
  <a href="https://kwant.si">Website</a> ·
  <a href="https://kwant.si/docs/quickstart">Docs</a> ·
  <a href="https://kwant.si/features">Features</a> ·
  <a href="https://kwant.si/alternatives/grok-bot">Compare</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="https://github.com/alexsergivan/kwant/discussions">Discussions</a>
</p>

<p align="center">
  <a href="https://github.com/alexsergivan/kwant/stargazers"><img src="https://img.shields.io/github/stars/alexsergivan/kwant?style=social&label=Star" alt="Star kwant on GitHub"></a>
  <a href="https://github.com/alexsergivan/kwant/actions/workflows/ci.yml"><img src="https://github.com/alexsergivan/kwant/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/alexsergivan/kwant/releases/latest"><img src="https://img.shields.io/github/v/release/alexsergivan/kwant?label=release&color=5c3fd0" alt="Latest release"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue.svg" alt="License: AGPL-3.0"></a>
  <a href="#contributors"><img src="https://img.shields.io/github/all-contributors/alexsergivan/kwant?color=5c3fd0" alt="All Contributors"></a>
  <br>
  <sub>Free and open source. A ⭐ helps others find kwant.</sub>
</p>

<p align="center"><b>kwant has no token.</b> Official X account is <a href="https://x.com/kwantbot">@kwantbot</a>.</p>

kwant gives you a team of bots that share chats, hand work to each other with an @mention and get it done on their own, on a schedule or while you're away. Each message goes to the bot that fits, and the reply says why. Work shows up as cards on a Mission board, and a task turns **Verified** only after a check by kwant, a teammate or you, never on the word of the bot that did it. Keep separate spaces for work and home, each with its own bots and accounts. Run it as an app on your Mac, Linux or Windows (beta) PC, or on a server, with the Claude, Codex or Grok CLI you already use, or your own API keys.

It's written in Rust (Tokio, Axum, SQLite) with a React web app embedded in the binary.

---

## Why kwant

- **A team, not a chat tab.** Each bot has its own role, voice ("soul") and model. Bots @mention each other to hand work on, and a team lead runs short discussions and posts one summary. In a channel, kwant picks the bot that fits each message and shows why. The [Laya](#laya-model-router) router picks the model and effort for bots set to `auto`.
- **"Done" means checked.** The [Mission board](docs/mission-control.md) turns work into cards, one per hand-off. A card turns **Verified** only after a check that kwant runs (such as a test or a file check), a review by a teammate, or you pressing Verify. The card keeps the receipt. Files a bot attaches are evidence to look at, never proof on their own.
- **Dev mode for code.** When bots write code, the [Dev desk](docs/dev-mode.md) shows what landed in each team's repo in plain words, and a bot that didn't write a pull request reviews it, tests and secrets included. Pushes to main, deploys and other production steps ask first, unless you pressed Always allow for that kind of step.
- **Facts with sources.** Bots back web facts with a link that opens the page at the exact quote. kwant checks the quote is on the page word for word and refuses one that isn't.
- **Spaces.** Separate spaces for work, a side project and home. Each has its own bots, teams, channels, routines, accounts, approval rule and hiring rule.
- **Every account you have.** Several accounts per engine: Claude, Codex or Grok CLI logins, Anthropic, OpenAI or xAI keys, and your own OpenAI- or Anthropic-compatible server. Set a default and a priority order. When an account runs out of usage, the turn moves to the next one and the chat says so. You can pin a bot to one account.
- **Works while you're away.** Routines on a schedule (bots can set them up when you ask, with an Undo button), follow-ups bots schedule for themselves, and an **Inbox** with what's waiting on you, what finished and what failed. Turn on Automation Discovery and kwant suggests a routine for a task you keep asking for, which you accept or dismiss.
- **Autonomous, with a safety net you control.** Ordinary work runs without stopping. On *Ask only when risky*, the default for new spaces, only risky steps such as `git push`, network calls, unknown commands or changes outside the bot's folder show an approval card with the exact command: *Allow once*, *Always allow* or *Deny*. Per space or per bot, switch to ask every time or don't ask. **Payments always ask**, in every mode: a payment command in the shell, or a checkout in the bot's browser, even behind a plain "Continue". Turn on Flight School and each bot earns more freedom per kind of work, but only you grant it.
- **Rules per bot.** Say what each bot is good for and what it should never get, and which sites its browser may open. Blocked sites always win.
- **Loose ends and letters.** kwant reads your chats and, if you add them, an IMAP inbox and your GitHub issues and pull requests, read-only, and finds what you started and never finished. Photograph a bill or a form and it pulls out the sender, the ask and the deadline and drafts a reply. It never sends anything.
- **Parallel Universe.** Compare up to three ways to deploy an app with local container tests and dated price estimates. Every number is tagged as verified, an estimate or speculation. No cloud account and no spending.
- **No telemetry.** kwant sends nothing to us, and its interface loads nothing from other servers. The one download you don't set up yourself is the [Laya](#laya-model-router) router on first start: its Python packages and its model from PyPI and Hugging Face (`--no-laya` turns it off). Everything else goes only to the AI providers and services you add.
- **And more:** memory and skills per bot (you approve new skills), bots that propose hiring a teammate, import a bot from a Claude Code subagent, a SKILL.md, a character card or a JSON export, search across a space's chats, MCP tool servers, a shared browser for bots, saved passwords with an optional Bitwarden store, and Local or VM computer mode.

See every feature, with screenshots, on [kwant.si/features](https://kwant.si/features).

<table>
  <tr>
    <td width="50%"><img src="docs/media/who-answers.webp" alt="In #general, a customer wore her new boots on one muddy trail and wants to return them. Support answers, with a Matched skills chip next to its name that shows why it was picked, from 7 bots. Wrong bot? is open, listing Lead, Frontend, Backend, QA, Researcher and Marketer."><br><sub><b>Who answers</b>: the bot that fits, and why. <b>Wrong bot?</b> teaches it.</sub></td>
    <td width="50%"><img src="docs/media/mission-board.webp" alt="The Mission board: 8 verified this week, 0 false successes, 2 needing you, a cost of $0.30 per verified result and a chart of verified results per active week. Below, two facts disagree (16 GB and 4 GB of RAM) with a Keep this one button on each, and QA asks for the Act tier on release notes, with Grant and Decline."><br><sub><b>Mission board</b>: verified results, their cost and what needs you (with Truth Ledger and Flight School on).</sub></td>
  </tr>
  <tr>
    <td><img src="docs/media/verified.webp" alt="A task, Weekly load-test report, with its Evidence receipt: Verified: file contains passed, checked by kwant. The check: load-test/report.md has p95. Below are the files the team attached, which never mark a task verified on their own, and the activity log."><br><sub><b>Verified</b>: only after a check by kwant, a teammate or you, with a receipt.</sub></td>
    <td><img src="docs/media/payment.webp" alt="TechLead wants to run a curl command to api.stripe.com to pay a domain renewal. The approval card says: This looks like a payment. Payments always ask you, even with approvals off. Deny and Allow Once."><br><sub><b>Payments always ask</b>, in every approval mode.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/media/bot-rules.webp" alt="A bot's settings. Good for: competitor pricing, gear reviews, market sizing. Not for: customer emails, refunds. Browser sites: only 3 sites, never 2 sites, no local network."><br><sub><b>Rules per bot</b>: Good for, Not for and Browser sites.</sub></td>
    <td><img src="docs/media/inbox.webp" alt="The Inbox, with New and Loose ends tabs. Waiting on you: Designer asks which hero image should ship on the landing page, with two answer buttons. Finished: a handoff and a Monday metrics digest. Failed or stuck: a competitor price scan and a smoke test."><br><sub><b>Inbox</b>: what's waiting on you, what finished and what failed.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/media/spaces.webp" alt="The space rail with three spaces, Trailhead, Pixel Quest and Home, each with its own icon and colour. Trailhead is open on #general with a weekly digest posted by a routine."><br><sub><b>Spaces</b>: each with its own bots, channels and routines.</sub></td>
    <td><img src="docs/media/accounts.webp" alt="Settings, This space, Accounts: the Order to use list. Work, a Claude login, is out until Thu 03:00; Personal, Codex and a Team gateway are ready. Under Not in the order, This machine's Claude, Codex and Grok and a Grok login are signed out."><br><sub><b>Accounts</b>: several per engine, with a default and fallbacks.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/media/routine.webp" alt="QA set up a routine when asked to check overnight checkout errors every morning: weekdays at 08:30, posting in the direct chat, with Undo, Edit and Pause buttons."><br><sub><b>Routines</b>: ask for "every morning" and get one, with Undo.</sub></td>
    <td><img src="docs/media/loose-ends.webp" alt="Loose ends with Open, Waiting and Snoozed tabs. The top case is a letter from a water company, with the quote it's based on and a draft reply."><br><sub><b>Loose ends</b>, the Inbox's second tab: evidence and a draft. It never sends.</sub></td>
  </tr>
</table>

Screenshots come from a demo space with sample data.

---

## Quickstart

The quickest way is the app for Mac, Linux or Windows (beta): download it, add an AI account you already have and ask your first question. There's nothing to build. On a server, see [Self-hosting on a VPS](#self-hosting-on-a-vps).

### What you need

- **A Mac** (Apple silicon or Intel) **or a Linux x86_64 desktop** for the app.
- **At least one AI account.** Any one of these is enough:
  - a Claude, ChatGPT or Grok account. You don't need to install or sign in to anything first: the **Get started** card installs the AI when it's missing, and you sign in from the app;
  - an Anthropic, OpenAI or xAI API key, which you add in the card or under **Settings → This space → Accounts**.
- To [build from source](#run-from-a-fresh-clone) instead: **Rust** (stable), installed with [rustup](https://rustup.rs), and **Node.js 22.22 or newer** with npm, to build the web app. The finished binary doesn't need Node.
- Optional: **Docker** for VM mode and the bots' shared browser, and [`uv`](https://docs.astral.sh/uv/) or `python3` for the Laya router.

If you build from source, `kwnt doctor` (`cargo run -- doctor` from a clone) checks all of these and prints the install command for whatever is missing on your machine; `kwnt setup` installs it (see [Without Docker](#without-docker-kwnt-setup)).

### On a Mac: the app

[Download the Mac app](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_universal.dmg) (a universal `.dmg` for Apple silicon and Intel) and drag kwant to Applications. It runs its own kwant on your Mac, with the same `~/.kwnt` data folder as `kwnt serve`, and stays in the menu bar when you close the window. Build it yourself from [`apps/mac`](apps/mac/README.md).

The app is signed ad hoc, not notarized by Apple, so macOS stops it the first time. Click **Done**, open **System Settings → Privacy & Security**, scroll down and click **Open Anyway**. On macOS 14 or earlier, right-click the app and choose **Open** instead.

### On Linux: the app (beta)

The Linux app is for x86_64. Like the Mac app, it runs its own kwant, uses the same `~/.kwnt` data folder and puts an icon in the tray.

- **Ubuntu 22.04 or newer, Debian 12 or newer:** download [`kwant_amd64.deb`](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_amd64.deb), then run `sudo apt install ./kwant_amd64.deb`.
- **Other distributions:** download [`kwant_x86_64.AppImage`](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_x86_64.AppImage), then `chmod +x kwant_x86_64.AppImage` and run it. It needs a normal GTK desktop and FUSE.

Updates arrive in the app, which checks each one's signature before it installs it; with the `.deb`, your system asks for your password. `sudo apt remove kwant` removes the `.deb`, and your data in `~/.kwnt` stays. It's a beta: tested in containers on Ubuntu 22.04, Ubuntu 24.04 and Debian 12, not yet on real desktops, so the tray icon, Wayland and HiDPI may vary. There's no ARM Linux app yet.

### On Windows: the app (beta)

Download `kwant_X.Y.Z_windows_x64_beta_setup.exe` from the [latest release](https://github.com/alexsergivan/kwant/releases/latest) (its SHA-256 is next to it) and run it. It's for 64-bit Windows, installs for your user only with no admin rights, and runs kwant on your PC with the same `.kwnt` data folder in your user folder as `kwnt serve`. The installer isn't code-signed yet, so the first time Windows SmartScreen warns about an unrecognized app: click **More info**, then **Run anyway**. In the beta, the app doesn't update itself (a new version is a new installer), and Grok, the VM and looking inside videos aren't available on Windows yet. In a folder OneDrive syncs with Files On-Demand, Dev mode asks before every push.

### On your phone: iPhone and Android

kwant has a phone app with no app store: you install it from the phone's browser, and it opens full screen from its own Home Screen icon. You need a kwant server your phone can reach over **https** (a [VPS](#self-hosting-on-a-vps) with `kwnt serve --domain`, or a VPS or Docker behind an HTTPS reverse proxy). The desktop apps run kwant at `127.0.0.1`, which a phone can't reach.

1. **Open kwant on the phone.** On a computer signed in to your kwant at its https address, open **Settings → All spaces → Signed-in devices → Add a phone or browser** and scan the QR code with the phone's camera. It opens your kwant and signs the phone in once. Or open your server's address on the phone, tap **Sign in from another device**, and approve the code it shows from a signed-in device.
2. **Add it to the Home Screen.** iPhone and iPad: in Safari, tap **Share → Add to Home Screen**. Android: in Chrome, tap **⋮ → Add to Home screen** (or **Install app**).
3. **Open "kwant bots" from the Home Screen** and turn on **Settings → All spaces → Notifications → Notify me on this device**, so approvals and questions reach you with the app closed.

It loads from your server, so it updates when the server does. Step by step, with fixes for when it won't install: [kwant on your phone](https://kwant.si/docs/phone).

### Run from a fresh clone

```bash
git clone https://github.com/alexsergivan/kwant.git
cd kwant
make run          # builds the web app (frontend/dist), then runs `cargo run -- serve`
```

Open **http://127.0.0.1:8799** in your browser. A new person's `#general` opens with the **Get started** card: choose your AI, sign in, pick a team ([guide](https://kwant.si/docs/quickstart#get-started)). A fresh install starts with the **@helpers** team in `#general`: Assistant leads, with Researcher and Writer. Make more with **New bot**, from a ready-made persona or blank.

Slow clone? Most of the repository is kwant.si's screenshots and videos, which you don't need to build or run kwant. [CONTRIBUTING.md](CONTRIBUTING.md#set-up) shows a clone that skips them: about 26 MB instead of about 330 MB.

The binary embeds `frontend/dist`, so on a fresh clone `cargo build`, `cargo test` and `cargo run -- serve` fail to compile until you've run `make run` or `make frontend` once.

**The first start takes a few minutes:** kwant installs its Laya router and downloads its model (about 420 MB) in the background. Bots answer meanwhile, and the routing rules still pick who answers. To skip Laya, run `cargo run -- serve --no-laya`.

### Build a release binary

```bash
make build                 # web app + cargo build --release
./target/release/kwnt serve
```

### Install the web app

In Chrome or Edge, click **Install app** in **Settings → All spaces** (the sidebar also offers it once, as a tip); in Safari on a Mac, **File → Add to Dock**; on a phone, see [On your phone](#on-your-phone-iphone-and-android). Browsers only install pages served over https or from `127.0.0.1`.

To get notifications on your phone with kwant closed, install it (on an iPhone, add it to the Home Screen first) and turn on **Settings → All spaces → Notifications → Notify me on this device**. kwant then sends a Web Push notification for each kind you've ticked there, such as an approval or a question. It goes through your browser's push service (Google's for Chrome on Android, Apple's on an iPhone), encrypted so that service can't read it. Signing a browser out under **Signed-in devices** stops its notifications.

More in the [quickstart](https://kwant.si/docs/quickstart), [install](https://kwant.si/docs/install) and [phone](https://kwant.si/docs/phone) docs.

---

## New in 0.12

- **New in 0.12.0.** Smaller changes and fixes.
- **New in 0.12.1.** Smaller changes and fixes.
- **New in 0.12.2.** **Tabs on your phone**: Chats, Bots, Needs you, Pinned and More at the bottom of the screen. **Conversations name themselves** from the first thing you write. **Missed routines run late instead of never**, and a Mac stays awake while bots work.
- **New in 0.12.3.** **A calmer Dev desk**: one main button per card, and a change that waits on you says so. **Import saved passwords from a browser**: Chrome, Edge, Brave, Opera, Vivaldi, Firefox or Safari, read on the page and never uploaded.
- **New in 0.12.4.** **Add a folder your project uses** from the Dev desk's Map tab, so the team's bots can read it.
- **New in 0.12.5.** **Needs you**: one list with everything waiting on you on top, each with one plain sentence. **Calmer result cards**: tables, charts and comparisons on the same calm cards as the rest of kwant.
- **New in 0.12.6.** Smaller changes and fixes.
- **New in 0.12.7.** Smaller changes and fixes.
- **New in 0.12.8.** **A floating message box**: one frosted card over the chat, and Hide chat gives the Panel the whole width. **Fewer approval cards**: Ask only when risky asks only before steps that reach other people, cost money or can't be undone.
- **New in 0.12.9.** **A status bar on the desktop**: the bot, its model and what it's doing, with speed, tokens, context and cost while it replies. **Pick a model or a skill from the chat**: a model picker with prices, context and speed, and a Skills sheet with favourites.
- **New in 0.12.10.** Smaller changes and fixes.
- **New in 0.12.11.** Smaller changes and fixes.
- **New in 0.12.12.** **Keep a space running while your Mac is off**: move it to your own kwant server from the space menu, and its bots and routines carry on there. **A new look for the space rail**: your spaces sit in a slim floating capsule, and Help in the rail opens the guide for the view you're on.
- **New in 0.12.13.** **A new look: the sidebar**: Pinned, Channels and Bots with counts for open missions, routines and unread messages, a raised row for the page you're on, Routines as a page of its own, and titled pages. **Panes rounded at every corner**: the sidebar, the chat and the Panel are rounded at the top too, and in Dev mode the blueprint grid stays inside the chat. **Short prompt**: turn it on in a bot's More options and kwant sends only the bot's own instructions and its safety rules, so small and local models answer faster.
- **New in 0.12.14.** **A light rail in the light theme**: the left rail and the Mac app's Places picker are light in the light theme; the dark theme is unchanged.
- **New in 0.12.15.** **Bots clear held pushes by themselves**: when a pre-push check holds a bot's push, the bot fixes the findings (or answers one that doesn't apply, for another bot to judge) and pushes again, up to 5 checks; you're asked only if the bots get stuck. **Always allow for production steps**: in Dev mode a production step no longer waits for a backup (it's suggested, never required), and Always allow lets one bot take one kind of production step in one space without asking again; you take it back in the bot's settings. **Notes on or off, per bot**: a Notes switch under More options stops a bot saving and reading notes (good for one-shot helpers and small local models); nothing is deleted, and turning it back on shows them again.
- **New in 0.12.16.** Smaller changes and fixes.
- **New in 0.12.17.** Smaller changes and fixes.
- **New in 0.12.18.** **Plugins & MCPs has its own page**: one click from the bottom of the sidebar (on a phone, in More), where you connect apps, MCP servers and Telegram and see which bots use each one.
- **New in 0.12.19.** **Always allow, once per team**: Always allow on a card in a team chat covers every bot in that team, also bots added later. **Frameworks carry on by themselves**: a team's Framework goes on after each step, loops review and fix until the review is clean, and shows a change that stays stuck as Stuck.
- **New in 0.12.20.** Smaller changes and fixes.
- **New in 0.12.21.** **A Browser switch for each bot**: turn a bot's browser off under More options and each of its messages costs about 2,000 fewer tokens. **A quiet offline line**: when kwant loses its live connection, a quiet line says so, Send waits and keeps your text, and Back online shows when it reconnects. **Ctrl K finds everything**: Search now finds your bots, teams, channels and pages too, lists your recent chats when the box is empty, and Enter opens the first hit.
- **New in 0.12.22.** Smaller changes and fixes.
- **New in 0.12.23.** Smaller changes and fixes.
- **New in 0.12.24.** Smaller changes and fixes.
- **New in 0.12.25.** Smaller changes and fixes.
- **New in 0.12.26.** Smaller changes and fixes.
- **New in 0.12.27.** **See the bot's plan as it works**: the new Work tab shows what the bot has done, what it is doing now and what comes next.
- **New in 0.12.28.** Done items you already opened stay read after you reload the page. While a plan waits for your OK, an app's file tool can't change your code by spelling its file argument differently. The card about a secret leaving no longer shows a key hidden inside a long template value. With Show more detail on, a one-line command shows once instead of twice. Moving to your own server accepts the start-up lines your server printed, pasted together. A note tagged "published" or "self-publishing" no longer asks whether it pushes code. While a bot works, its card counts calls, not steps, so it no longer reads like the plan's step count. A README example with a Bearer placeholder in an Authorization header no longer raises the card about a secret leaving. The lead's check of a finished hand-off shows on its result card, not as a second message in the chat. When a lead sends back one of several hand-offs, its chat line now names that card. A hand-off card shows the lead's check after a dropped connection comes back, with no reload. Alerts from your other spaces keep coming after kwant restarts behind a proxy, with no reload. A bot fixing a goal that broke again no longer hears about an older break's failed attempt.
- **New in 0.12.29.** Smaller changes and fixes.
- **New in 0.12.30.** Smaller changes and fixes.
- **New in 0.12.31.** Smaller changes and fixes.
- **New in 0.12.32.** Smaller changes and fixes.
- **New in 0.12.33.** Smaller changes and fixes.
- **New in 0.12.34.** Smaller changes and fixes.
- **New in 0.12.35.** Long answers reach your bot whole. Drafts stay in their own chat. Typing in Japanese, Chinese and Korean works properly.
- **New in 0.12.36.** The chat tells you when an Ollama model reads too little, and what to change. What's new is easier to scan. Names with accents, like @José, find their bot. Search takes you to the question card an answer was given on.
- **New in 0.12.37.** Bots waiting for a usage limit say so, with the time they're back.
- **New in 0.12.38.** Claude Opus 5.6 and Sonnet 5.6 are in the model picker, with price and context size. A job that hits its time limit really stops, and its work counts toward your daily spending stop. Teams with accents in their name, like @équipe, get your message.
- **New in 0.12.39.** A Helm chart installs kwant on your own Kubernetes cluster with one command. Always allow on merging now counts in ordinary chats and routines too; a merge rule you wrote yourself still comes first.
- **New in 0.12.40.** kwant asks you to check first in more cases when a browser step may already have sent something. A board task or a routine run you stop stays stopped until you start it again. Bots can fill in text editors, tag boxes and dropdowns that a website left without a name.
- **New in 0.12.41.** Bots can replace the text in a field that is already filled in, not only add to it.
- **New in 0.12.42.** When kwant doesn't answer for a moment, for example right after you change networks, the open app stays open with what you typed. In the sidebar, a bot that waits for you says what for on a line of its own. kwant tells you some days before a Claude sign-in ends, so you can sign in again before your bots stop.
- **New in 0.12.43.** Pressing Draw again on a project map, or Start again on a Jira ticket, names the account that is signed out or out of usage. When kwant doesn't answer for a moment while you sign in, the form stays with what you pasted and the code you're waiting on. When kwant doesn't answer a sign-in link for 15 seconds, the page says so and you can try again or sign in another way.
- **New in 0.12.44.** In Settings, an account that needs an API key and has none sits under Not used, with Add key right on it. A task that waits for a teammate's result goes on by itself once everything it needs can be read again, without a restart. When a bot's question above the message box is long, only its text scrolls, so who it's from and the buttons stay in view. On a Framework team that never stops for you, kwant asks you about a critical finding left after the last review, in more of the ways a reviewer writes it.
- **New in 0.12.45.** When a bot waits for you in another chat, the line above the message box says what it's waiting for. When live updates stall during a long reply, the chat usually catches up by itself, without a reload. When a goal's fix is cancelled, stopped or put off, the goal says which it was and shows Failing, not Fixing. The review before a push reads up to four times as much of a big push, if its model has room for it.

0.11 added a new look with calmer colours, five text sizes and a Light theme, a pixel buddy for each bot, a tidier sidebar, a Panel beside your chat, and conversations you can rename. Every change is in the [CHANGELOG](CHANGELOG.md).

---

## Self-hosting on a VPS

### HTTPS by itself

With a domain name, kwant gets its own free Let's Encrypt certificate and renews it before it runs out. You don't need a reverse proxy:

```bash
kwnt serve --domain kwant.example.com
```

1. Point the domain's DNS **A** record (and **AAAA**, for IPv6) at the server.
2. Open ports **80** and **443** in the server's firewall. Let's Encrypt checks the domain on port 80, and port 80 also sends visitors on to `https://`.
3. Let kwnt use those ports without root: `sudo setcap cap_net_bind_service=+ep $(command -v kwnt)`. Run this again after each update, because the update replaces the program. If you skip it, `kwnt serve` exits and prints this command.

The address kwant prints at startup and its sign-in link use `https://kwant.example.com`, and that address is allowed without `KWNT_ALLOWED_ORIGINS`. Setting `KWNT_DOMAIN=kwant.example.com` in the environment (for example in `~/.kwnt/kwnt.env`) does the same as `--domain`; the one-line installer asks for it when you run it from a terminal. Until the first certificate arrives, port 80 shows why it hasn't yet, and kwant keeps trying, at most once every 30 minutes after a few failures. The certificate and keys are kept in `<data dir>/tls/<domain>/`, readable only by kwnt's user. Local use on `127.0.0.1:8799` keeps working for the bots, `kwnt signin-link` and an SSH tunnel. If you already run a reverse proxy such as Caddy, leave `--domain` off and keep that setup (below).

### The binary

`kwnt` is self-contained: SQLite and the web app are inside it.

```bash
scp target/release/kwnt user@your-vps:/usr/local/bin/kwnt
ssh user@your-vps "kwnt serve --host 0.0.0.0 --port 8799"
```

On your own computer there is nothing to sign in to. From another machine, open the one-time link `kwnt serve` prints at startup (it works once, for 15 minutes; with `KWNT_ALLOWED_ORIGINS` set it is ready to open and comes with a QR code), or make a new one with `kwnt signin-link`. The browser stays signed in for a year. To add your phone or another browser later, open **Settings → Signed-in devices → Add a phone or browser** in a signed-in browser and scan the one-time QR code (it also works once, for 15 minutes); the same list lets you sign those browsers out. A new browser can also choose **Sign in from another device** on the sign-in screen: it shows a code for 10 minutes, and a signed-in browser shows **New device wants access** with Approve or Deny. Approve only a code that is on a screen you are holding. Prefer the token? On the server, as the user that runs kwnt, `cat ~/.kwnt/api-token` (or `$KWNT_DATA_DIR/api-token`, e.g. `sudo cat /var/lib/kwnt/api-token` with the systemd unit below) prints the token to paste (`kwnt token --raw` does the same; `./target/release/kwnt` if kwnt isn't on your PATH), and `kwnt token` prints a new one-time link like `kwnt signin-link`. Run them as the same user: as another user they fail, because that user can't read the token file (for the systemd unit use `sudo cat` as above). Each install has its own token, so one copied from your laptop won't open kwnt on the server. Or skip sign-in: `ssh -N -L 8799:127.0.0.1:8799 user@your-vps`, then open http://127.0.0.1:8799 on your computer (not with Docker, where requests always count as remote). A one-time link signs in as you, so keep it private until you've used it; the token never appears in the server's output. Put a TLS reverse proxy in front: see [browser service and VPS hosting](docs/browser-service.md).

<details>
<summary>A systemd unit</summary>

```ini
# /etc/systemd/system/kwnt.service
[Unit]
Description=kwant AI bot platform
After=network.target

[Service]
Type=simple
# A dedicated user (useradd --system --create-home --home-dir /var/lib/kwnt kwnt); sign the
# claude/codex/grok CLIs in as this user, or add API keys in the app
User=kwnt
ExecStart=/usr/local/bin/kwnt serve --host 0.0.0.0 --port 8799
Restart=always
# Stop and restart only kwnt itself: programs a bot left running in the background keep running
KillMode=process
Environment=KWNT_DATA_DIR=/var/lib/kwnt

[Install]
WantedBy=multi-user.target
```

```bash
systemctl daemon-reload
systemctl enable --now kwnt
```

`KillMode=process` means an update or a restart stops only kwnt, not programs a bot deliberately started in the background (a dev server, a long build); kwant itself still stops a command that times out or a turn you cancel, with everything it started. Without that line, systemd stops every program kwnt ever started. `systemctl status kwnt` lists the ones still running; stop one with `kill <pid>`.

</details>

### VPS in 5 minutes (Docker Compose)

One command starts everything kwant needs: kwnt, the **Laya** router (with its model baked in) and a private **Chromium** for the bots (VM mode), with no Docker socket mounted. You need Docker with Compose and about 4 GB of free RAM (Chromium is capped at 1.5 GB).

```bash
git clone https://github.com/alexsergivan/kwant.git && cd kwant
KWNT_CLIS=claude,codex docker compose up -d --build   # any of claude,codex,grok; leave out for none
docker compose exec kwnt kwnt doctor                  # what works, and the fix for what doesn't
docker compose exec kwnt claude auth login            # sign a CLI in (codex login --device-auth, grok login --device-auth)
docker compose exec kwnt kwnt signin-link            # a one-time sign-in link and QR code (15 minutes)
```

Or skip the CLIs and add an Anthropic, OpenAI or xAI API key in the app under **Settings → This space → Accounts**. CLI sign-ins live in the `kwnt-home` volume and data in `kwnt-data`, so both survive rebuilds.

**HTTPS:** the UI is published on `127.0.0.1:8799` only. Put a TLS proxy in front, e.g. [Caddy](https://caddyserver.com) with this `Caddyfile`, and tell kwnt its address:

```
kwant.example.com {
	reverse_proxy 127.0.0.1:8799
}
```

```bash
echo KWNT_ALLOWED_ORIGINS=https://kwant.example.com >> .env && docker compose up -d
```

`docker compose exec kwnt kwnt signin-link` prints a one-time sign-in link for your domain and a QR code to scan with your phone. It works once, for 15 minutes; run it again for the next device. `docker compose exec kwnt kwnt token --raw` still prints the API token, as a fallback.

- **Image sizes** (measured): kwnt alone 0.2 GB; with `KWNT_CLIS=claude,codex,grok` 1.7 GB (the CLIs add about 0.9 GB, so they are off by default). Laya 3.2 GB, the browser 1.2 GB. Idle RAM: Laya about 1.7–2.3 GB, the browser about 0.4 GB, kwnt about 77 MB.
- **kwant's own `execute_shell` tool** runs in per-team Docker containers, so it isn't available inside this stack: that would need the host's Docker socket, which is root on the host. The CLIs' own shell tools work inside the kwnt container.
- **Upgrading from an older image:** kwnt now runs as uid 10001, not root. If it says `/data isn't writable`, run once: `docker compose run --rm -u root kwnt chown -R 10001:10001 /data`.

### Render, Railway, DigitalOcean, CasaOS, Umbrel and Coolify

[![Deploy to Render](https://render.com/images/deploy-to-render-button.svg)](https://render.com/deploy?repo=https://github.com/alexsergivan/kwant) [![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/deploy/kwant-1?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant) or [Deploy kwant + Laya](https://railway.com/deploy/kwant-laya?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant)

*We earn commissions when you shop through the links below.*

[Run kwant on a DigitalOcean droplet](https://www.awin1.com/cread.php?awinmid=123996&awinaffid=3169369&clickref=readme) (affiliate link, it helps fund kwant). A 2 GB droplet runs kwant, 4 GB with Laya. [kwant on a DigitalOcean droplet in 5 minutes](https://kwant.si/blog/kwant-on-a-digitalocean-droplet) walks through it with the one-line installer. A DigitalOcean 1-Click App is coming soon.

The button reads [`render.yaml`](render.yaml): one web service from the released image with a 1 GB disk on `/data`. **Render keeps files only on a disk, and disks need a paid instance** (Starter or up), so the free plan won't work. Render makes the sign-in token: copy `KWNT_API_TOKEN` from the service's **Environment** page and paste it on the sign-in screen.

The Railway button builds the same `docker/render.Dockerfile` with a volume on `/data`, plus the bots' private browser from `docker/browser.Dockerfile` on Railway's private network, without Laya: kwant then uses keyword routing. Deploy kwant + Laya also runs the Laya message router from `docker/laya.Dockerfile`, for smarter routing, and uses about 2 GB more RAM. Railway makes the sign-in token: copy `KWNT_API_TOKEN` from the kwant service's **Variables** tab.

For home servers, [`deploy/`](deploy) has a listing for each store, pinned to the release: [CasaOS](deploy/casaos/Kwnt/docker-compose.yml) (sign in with `kwnt token --raw` from the app's **Terminal**), [Umbrel](deploy/umbrel/kwant) (sign in with the password Umbrel shows for kwant) and [Coolify](deploy/coolify/kwnt.yaml) (sign in with `SERVICE_PASSWORD_64_KWNT` from the service's environment variables). Until a store lists kwant, CasaOS can import the file under **Custom Install** and Coolify can run it as a **Docker Compose** resource; Umbrel needs the listing. These run kwnt alone, without Laya or the bots' browser; see [docs/self-host-stores.md](docs/self-host-stores.md).

**Kubernetes:** `helm install kwant oci://ghcr.io/alexsergivan/charts/kwant --namespace kwant --create-namespace` ([docs](https://kwant.si/docs/install#kubernetes)).

### Without Docker: `kwnt setup`

`kwnt setup` installs what kwant needs on this machine: Chromium or Chrome for the bots' browser, Laya (in kwant's data folder, with its own `uv` if you have no Python), and a CLI (`claude` unless you name others with `--clis`). It asks before each step (`--yes` skips the questions), never runs `sudo` itself (it prints the command for you instead), installs into your home folder where it can, skips Docker unless you pass `--docker`, and running it again changes nothing. `--dry-run` shows the plan. The app has the same checklist under **Setup**.

One line per platform, each followed by `kwnt doctor`:

| Platform | Install | Then |
|---|---|---|
| Mac app | Download the `.dmg` from [Releases](https://github.com/alexsergivan/kwant/releases) and open it | Run `kwnt doctor` |
| Linux app (beta, x86_64) | Download the `.deb` or the AppImage from [Releases](https://github.com/alexsergivan/kwant/releases) and [install it](#on-linux-the-app-beta) | Open **Setup** in the app |
| Mac, command line | `git clone https://github.com/alexsergivan/kwant.git && cd kwant && make build && ./target/release/kwnt setup` (uses Homebrew when you have it) | Run `kwnt doctor` |
| Linux desktop or server | The same clone and `make build`, then `kwnt setup`, or `sh scripts/install-linux-deps.sh --clis claude` on Debian/Ubuntu | Run `kwnt doctor` |
| VPS with Docker | [Docker Compose](#vps-in-5-minutes-docker-compose) | Run `docker compose exec kwnt kwnt doctor` |

On Linux (x86_64 or arm64, glibc 2.35+) you can skip the build: `curl -fsSL https://kwant.si/install.sh | sh` installs the prebuilt `kwnt` from the latest release after checking its `.sha256`, and every release also has `kwnt-linux-x86_64.tar.gz` and `kwnt-linux-aarch64.tar.gz`. There's no prebuilt command-line `kwnt` for macOS yet, so on a Mac the command line needs a clone and a build (Rust and Node).

---

## Laya model router

[Laya](https://huggingface.co/convaiinnovations/laya) picks which model and effort a bot uses when its model is `auto`. When kwant picks which bot answers in a channel, Laya adds its own guess from the bots' titles, but it never picks a bot on its own: kwant's [routing rules](docs/channel-routing.md) do. It runs as a small Python service, and **`kwnt serve` manages it for you**: on first run it installs `laya[serve]` into `~/.kwnt/laya/venv` (with `uv` when present, else `python3 -m venv`), starts it, and restarts it if it exits. The header shows its status. While Laya is unavailable, the rules still pick the bot, the model and effort come from a keyword estimate, and the reason line under a reply says it was a keyword match.

| Setting | `config.toml` | Environment | Default |
|---|---|---|---|
| Laya URL | `laya_url` | `LAYA_URL` | `http://127.0.0.1:8000` |
| Manage a local Laya | `laya_managed` | `KWNT_LAYA_MANAGED=0` to disable, or `kwnt serve --no-laya` | `true` |
| Checkpoints to preload | `laya_models` | `KWNT_LAYA_MODELS` | `english` |
| Use an existing `laya-serve` binary | | `KWNT_LAYA_SERVE_BIN` | |

The first start needs `huggingface.co`. Behind a proxy that blocks it, start kwant once on an open network or copy `~/.kwnt/laya/hf` from another machine.

---

## Hosted mode

kwant Cloud, the hosted service, starts kwant with `KWNT_HOSTED=1` (only `1` or `true` turns it on). The AI comes with the service there and the service runs the server, so kwant refuses to add AI accounts or keys, sign engines in or switch them off, change a bot's engine, model or account, or change the server itself. The answer is a 403 with the code `hosted_locked`, whether it's asked in the app, over the API or by a bot. `GET /api/hosted` tells whether it's on. `KWNT_CLOUD_URL` is the address of the account page and `KWNT_CLOUD_TOKEN` is the server's own token, which kwant never shows, logs or passes on to the programs it starts. `KWNT_CLOUD_HANDOFF_PUBKEY` is the public key kwant checks an "Open my kwant" ticket from the account page with. Leave all four unset on a kwant you run yourself: nothing changes there.

---

## FAQ

**Is kwant free?** Yes. It's open source under the AGPL-3.0: use it, change it and run it for yourself, your team or your company, at any size. You pay only for the AI accounts you already have. If you want to sell or host kwant without publishing your changes, there's a [commercial license](COMMERCIAL.md).

**Can I use my Claude or ChatGPT plan?** Yes. kwant runs the Claude, Codex or Grok CLI you're signed in to, so your plan covers the work. You can also add Anthropic, OpenAI or xAI API keys, or your own OpenAI- or Anthropic-compatible server. When one account runs out of usage, the turn moves to the next.

**How is it different from Grok Bot, Claude Duet or OpenAI dots?** It's the same idea, a team of named bots you message, but open source, running on your own computer or server, with any of your accounts. And a task counts as done only after a check by kwant, a teammate or you. Side by side: [kwant vs Grok Bot](https://kwant.si/alternatives/grok-bot).

**Where does my data go?** It stays on your computer or server, in kwant's data folder (`~/.kwnt` by default). kwant has no telemetry and sends nothing to us. Your messages go only to the AI providers and services you add.

**Do I need an account with you?** No. There's no sign-up: you run kwant yourself and sign in only to the AI accounts you add.

**Which computers can run it?** A Mac (Apple silicon or Intel), a Linux desktop (x86_64, beta), a Windows PC (64-bit, beta) or a Linux server, with the binary or Docker Compose.

**Can I run it on a free server?** Yes. [This guide](https://kwant.si/blog/self-host-grok-bot-alternative-free-oracle-cloud) sets kwant up on Oracle Cloud's free tier, step by step.

**What is kwant?** An open-source (AGPL-3.0), self-hosted team of AI agents in one binary. Bots hand work to each other with @mentions, run on a schedule, and wait for your OK on risky steps.

**Is there an open-source, self-hosted alternative to Grok Bot?** Yes. kwant runs a team of AI bots on your laptop, a VPS or Docker, with the logins you already have. Side by side: [kwant vs Grok Bot](https://kwant.si/alternatives/grok-bot).

**Is there an open-source alternative to Claude Duet?** Yes. kwant is self-hosted and open source, with approvals, routines and the models you already have. See [the Claude Duet alternative page](https://kwant.si/alternatives/claude-duet).

**Is there a self-hosted alternative to OpenAI Dots?** Yes. kwant runs on hardware you control. See [the OpenAI Dots alternative page](https://kwant.si/alternatives/openai-dots).

More answers: [kwant.si/faq](https://kwant.si/faq).

---

## Documentation

- What changed in each release: [CHANGELOG.md](CHANGELOG.md)
- Website docs: [kwant.si/docs](https://kwant.si/docs/quickstart): quickstart, install, spaces, bots and teams, Mission board, Flight School, Truth Ledger, models and routing, accounts, routines, approvals, the bots' browser, loose ends, Parallel Universe, memory and skills, MCP.
- In this repo:
  - [Channel routing: who answers](docs/channel-routing.md)
  - [Mission Control and verified outcomes](docs/mission-control.md)
  - [Approvals](docs/approvals.md)
  - [Payments always ask](docs/payments.md)
  - [How bots use their browser](docs/bot-browser.md)
  - [Bot actions](docs/bot-actions.md)
  - [Browser service and VPS hosting](docs/browser-service.md)
  - [LLM profiles (accounts) and API access](docs/llm-profiles.md)
  - [Connections API](docs/connections.md)
  - [Live activity and human steps API](docs/live-activity.md)
  - [MCP API](docs/mcp-api.md)
  - [Servers shared from a Mac (API)](docs/device-link.md)
  - [Saved passwords](docs/saved-passwords.md)
  - [Loose ends (zombie hunter)](docs/zombie-hunter.md)
  - [Letters (camera to completed)](docs/camera-to-completed.md)
  - [Parallel Universe](docs/parallel-universe.md)
  - [Dev mode](docs/dev-mode.md)
  - [Idea jar](docs/idea-jar.md)
  - [Dictation](docs/dictation.md): `GET /api/spaces/:id/transcribe` says whether the mic button works in a space; `POST /api/spaces/:id/transcribe` turns a recording into text

---

## Contributing

Bug reports, ideas and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for how to build, test and send a change, and follow the [Code of Conduct](CODE_OF_CONDUCT.md).

```bash
make frontend                  # build the web app once (cargo test needs frontend/dist)
cargo test                     # Rust unit and integration tests
cd frontend && npm test        # web app tests
```

## Security

kwant runs commands and holds API keys and passwords, so please report vulnerabilities privately. See [SECURITY.md](SECURITY.md). Don't open a public issue for a security problem.

## Contact

- Email: [contact@kwant.si](mailto:contact@kwant.si), for questions, a commercial license, privacy requests or press.
- Bugs and ideas: [GitHub issues](https://github.com/alexsergivan/kwant/issues). Questions and setups to share: [GitHub Discussions](https://github.com/alexsergivan/kwant/discussions).
- Security problems: report them privately, as [SECURITY.md](SECURITY.md) describes.

## Contributors

Thanks to everyone who reports bugs, writes docs and sends code 🙌 Bug reports, ideas, docs and tests all count, not just pull requests.

<!-- ALL-CONTRIBUTORS-LIST:START - Do not remove or modify this section -->
<!-- prettier-ignore-start -->
<!-- markdownlint-disable -->
<table>
  <tbody>
    <tr>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/alexsergivan"><img src="https://avatars.githubusercontent.com/u/7488348?v=4&size=80" width="80px" height="80px" alt="Oleksandr Ivanchenko"/><br /><sub><b>Oleksandr Ivanchenko</b></sub></a><br /><a href="https://github.com/alexsergivan/kwant/commits?author=alexsergivan" title="Code">💻</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/skullsdev"><img src="https://avatars.githubusercontent.com/u/262048839?v=4&size=80" width="80px" height="80px" alt="skullsdev"/><br /><sub><b>skullsdev</b></sub></a><br /><a href="https://github.com/alexsergivan/kwant/commits?author=skullsdev" title="Code">💻</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/greqone"><img src="https://avatars.githubusercontent.com/u/39676616?v=4&size=80" width="80px" height="80px" alt="Grzegorz Nowosielski"/><br /><sub><b>Grzegorz Nowosielski</b></sub></a><br /><a href="https://github.com/alexsergivan/kwant/commits?author=greqone" title="Documentation">📖</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/calintro"><img src="https://avatars.githubusercontent.com/u/2131649?v=4&size=80" width="80px" height="80px" alt="calintro"/><br /><sub><b>calintro</b></sub></a><br /><a href="https://github.com/alexsergivan/kwant/issues?q=author%3Acalintro" title="Bug reports">🐛</a></td>
      <td align="center" valign="top" width="14.28%"><a href="https://github.com/ProbablePrime"><img src="https://avatars.githubusercontent.com/u/8791132?v=4&size=80" width="80px" height="80px" alt="ProbablePrime"/><br /><sub><b>ProbablePrime</b></sub></a><br /><a href="https://github.com/alexsergivan/kwant/issues?q=author%3AProbablePrime" title="Bug reports">🐛</a> <a href="#ideas-ProbablePrime" title="Ideas, Planning, & Feedback">🤔</a></td>
    </tr>
  </tbody>
</table>

<!-- markdownlint-restore -->
<!-- prettier-ignore-end -->

<!-- ALL-CONTRIBUTORS-LIST:END -->

## License

kwant is open source under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).

- **Free for everyone:** use it, change it and run it for yourself, your team or your company, at any size.
- **Share your changes if you serve them:** if you change kwant and let others use it over a network, for example as a hosted service, you must publish your changed source code under the AGPL too.
- **Commercial license:** if you want to sell kwant, host it or build it into your product without publishing your changes, you can buy a commercial license instead. See [COMMERCIAL.md](COMMERCIAL.md).

Code published before the switch, including the mac-v0.1.0 release, stays under MIT OR Apache-2.0.

Contributions are accepted under the terms in [CONTRIBUTING.md](CONTRIBUTING.md#license).
