<h2 align="center">Grok Bot, Claude Duet and OpenAI Dots, but yours:<br>self-hosted, on accounts you already pay for.</h2>

<p align="center">A team of AI bots on your laptop or server. The lead bot hands work to the others,<br>risky steps wait for your OK, and “done” means a check passed, not a bot’s word.</p>

<p align="center">
  <a href="docs/media/kwant-demo.webp"><img src="docs/media/kwant-demo.webp" alt="15-second demo: you ask Ann, the lead bot, to sort out a slow checkout page. She hands it to Ben and checks his answer. The check before Ben's push finds a weakened test, Ben fixes it and the card turns Clear. You allow his deploy command once, from your phone." width="960"></a>
</p>

```sh
curl -fsSL https://kwant.si/install.sh | sh
```

<p align="center"><sub>Linux (x86_64, arm64) or Mac, no sudo, checks the download’s SHA-256. Or get the desktop app:</sub></p>

<p align="center">
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_universal.dmg"><img src="https://img.shields.io/badge/Download-macOS-5c3fd0?style=for-the-badge&logo=apple&logoColor=white&labelColor=160c3a" alt="Download kwant for macOS"></a>
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_amd64.deb"><img src="https://img.shields.io/badge/Download-Linux_.deb-5c3fd0?style=for-the-badge&logo=linux&logoColor=white&labelColor=160c3a" alt="Download kwant for Linux (.deb)"></a>
  <a href="https://github.com/alexsergivan/kwant/releases/latest/download/kwant_x86_64.AppImage"><img src="https://img.shields.io/badge/Download-Linux_AppImage-5c3fd0?style=for-the-badge&logo=linux&logoColor=white&labelColor=160c3a" alt="Download kwant for Linux (AppImage)"></a>
  <br>
  <sub>macOS: one app for Apple silicon and Intel · <a href="#on-windows-the-app-beta">Windows (beta)</a> · Linux x86_64 (beta): .deb or AppImage · A server: <a href="#self-hosting-on-a-vps">binary or Docker</a> · Phone: <a href="#on-your-phone-iphone-and-android">add it to your Home Screen</a> · <a href="https://github.com/alexsergivan/kwant/releases/latest">All downloads</a></sub>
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
  <sub>Free and open source. No telemetry, no sign-up. A ⭐ helps others find kwant.</sub>
</p>

<p align="center"><b>kwant has no token.</b> Official X account is <a href="https://x.com/kwantbot">@kwantbot</a>.</p>

---

## Why kwant

**A team, and “done” means checked.** The lead bot hands the job to the bot that fits and checks the answer. A task turns **Verified** only after a check by kwant, a teammate or you, and the card keeps the receipt. [Mission board](docs/mission-control.md)

<p align="center">
  <img src="docs/media/team-hand-off.webp" width="410" vspace="4" alt="A chat with Ann, the lead bot. A card says the Slow checkout job is delegated to Ben, and Ben finished. Ann writes: I've asked Ben to find out why and fix it. I'll check the answer. Below, the result from Ben is marked Checked by Ann, Passed, and says the card step waited before every try.">
  <img src="docs/media/verified.webp" width="410" vspace="4" alt="A task marked Verified, 1 of 1. It shows what done looks like, that Ben owns it, and an evidence receipt: teammate review passed, checked by Ann.">
</p>

**Code is checked, and risky steps ask.** In Dev mode, kwant looks for secrets, made-up packages and weakened tests before a bot pushes, and a second bot reviews the change. For a risky step you see the exact command. **Payments always ask.** [Dev mode](docs/dev-mode.md) · [Approvals](docs/approvals.md)

<p align="center">
  <img src="docs/media/pre-push.webp" width="410" vspace="4" alt="A card titled Before Ben pushes, marked Fixing. Secrets, new packages, risk rules and a fresh-eyes review by another bot are fine. The tests row is red: 1 test removed, skipped or weakened.">
  <img src="docs/media/approval.webp" width="410" vspace="4" alt="An Approval needed card: Ben wants to run a command, Deploy the shop to production, with the exact command npm run deploy and its folder. The buttons are Say why, Deny, Always allow for Ben and Allow once.">
</p>

**One list of what needs you, also on your phone.** Ordinary work runs without stopping. What only you can decide waits in **Needs you**, and you can answer from your phone. [Phone](https://kwant.si/docs/phone)

<p align="center">
  <img src="docs/media/needs-you.webp" width="410" vspace="4" alt="The Needs you page. Two items wait on the left. The open one, Speed up the search box, says Ann couldn't time it on the full 10,000-product catalogue, with the buttons Looks good and Ask Ann to redo.">
  <img src="docs/media/phone.webp" width="410" vspace="4" alt="Two phone screens: Ben's approval card with the command npm run deploy and a large Allow once button, and the open Needs you item Speed up the search box with the buttons Looks good and Ask Ann to redo.">
</p>

**Ask once, and it runs.** Say “every morning” and a bot sets up a routine, with Undo. Ask for a quiz or a sign-up sheet and guests join by QR code, with no account. [Routines](https://kwant.si/docs/routines) · [Pocket apps](https://kwant.si/pocket-apps)

<p align="center">
  <img src="docs/media/routine.webp" width="410" vspace="4" alt="You write: Check the overnight errors every morning. Below, a card says Ann set up a routine, Overnight error check, every day at 7:00 AM UTC, posting in the direct chat, with the buttons Undo, Edit and Pause.">
  <img src="docs/media/pocket-app.webp" width="410" vspace="4" alt="A live pocket app, Friday 90s Quiz, with a QR code and a link for guests, and the buttons Open the remote, Big screen, See questions and End quiz.">
</p>

**Your spaces, your accounts.** Keep work and home apart, each with its own bots. Use the Claude, Codex or Grok logins you have, API keys, or your own model server. When one runs out, the next takes over. [Spaces](https://kwant.si/docs/spaces) · [Accounts](docs/llm-profiles.md)

<p align="center">
  <img src="docs/media/spaces.webp" width="410" vspace="4" alt="Two spaces side by side, each with its own channels and bots. The shop, Trailhead Outfitters, has Ann, who is waiting for you, and Ben. Home has Planner and Paperwork.">
  <img src="docs/media/accounts.webp" width="410" vspace="4" alt="The AI accounts of a space: Claude is used first and Codex takes over if it runs out. Both are ready.">
</p>

**Private by default.** kwant sends nothing to us, and its interface loads nothing from other servers. Your messages go only to the AI providers and services you add. On first start it downloads the [Laya](#laya-model-router) router from PyPI and Hugging Face (`--no-laya` turns that off).

Also here: web facts with exact quotes, loose ends, memory and skills, MCP tools and a browser for the bots. See it all on [kwant.si/features](https://kwant.si/features).

<sub>Pictures are from kwant 0.12.44, in a demo space with sample data.</sub>

---

## Quickstart

1. **Get kwant.** On your own computer, download the app below. On a server, run the install line above or see [Self-hosting on a VPS](#self-hosting-on-a-vps).
2. **Add one AI account:** a Claude, ChatGPT or Grok account, or an Anthropic, OpenAI or xAI API key. The **Get started** card installs the AI when it's missing and signs you in.
3. **Ask your first question.** A fresh install starts with the **@helpers** team in `#general`: Assistant leads, with Researcher and Writer. Make more with **New bot**.

More in the [quickstart](https://kwant.si/docs/quickstart), [install](https://kwant.si/docs/install) and [phone](https://kwant.si/docs/phone) docs.

### On a Mac: the app

[Download the Mac app](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_universal.dmg) (Apple silicon and Intel) and drag kwant to Applications. It isn't notarized by Apple, so macOS stops it the first time: click **Done**, open **System Settings → Privacy & Security** and click **Open Anyway**. On macOS 14 or earlier, right-click the app and choose **Open**. [More about the Mac app](https://kwant.si/docs/install#mac)

### On Linux: the app (beta)

For x86_64. There's no ARM Linux app yet.

- **Ubuntu 22.04 or newer, Debian 12 or newer:** download [`kwant_amd64.deb`](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_amd64.deb), then run `sudo apt install ./kwant_amd64.deb`.
- **Other distributions:** download [`kwant_x86_64.AppImage`](https://github.com/alexsergivan/kwant/releases/latest/download/kwant_x86_64.AppImage), then `chmod +x kwant_x86_64.AppImage` and run it. It needs a GTK desktop and FUSE.

[Updates, removal and what's tested](https://kwant.si/docs/install#linux)

### On Windows: the app (beta)

Download `kwant_X.Y.Z_windows_x64_beta_setup.exe` from the [latest release](https://github.com/alexsergivan/kwant/releases/latest) and run it. It's for 64-bit Windows and needs no admin rights. The installer isn't code-signed yet, so SmartScreen warns the first time: click **More info**, then **Run anyway**. [What the beta can't do yet](https://kwant.si/docs/install#windows)

### On your phone: iPhone and Android

There's no app store step: you add kwant to the Home Screen from the phone's browser. You need a kwant server your phone can reach over **https**. The desktop apps run at `127.0.0.1`, which a phone can't reach.

1. On a computer signed in to your kwant, open **Settings → All spaces → Signed-in devices → Add a phone or browser** and scan the QR code.
2. iPhone: in Safari, tap **Share → Add to Home Screen**. Android: in Chrome, tap **⋮ → Add to Home screen**.
3. Open it from the Home Screen and turn on **Settings → All spaces → Notifications → Notify me on this device**.

Step by step, with fixes: [kwant on your phone](https://kwant.si/docs/phone).

### Run from a fresh clone

You need **Rust** (stable, from [rustup](https://rustup.rs)) and **Node.js 22.22 or newer** with npm.

```bash
git clone https://github.com/alexsergivan/kwant.git
cd kwant
make run          # builds the web app (frontend/dist), then runs `cargo run -- serve`
```

Open **http://127.0.0.1:8799** in your browser. `make build` makes a release binary, `./target/release/kwnt`, and `kwnt doctor` says what's missing on your machine and how to install it. The first start downloads the Laya router and its model (about 420 MB) in the background, and bots answer meanwhile.

Run `make run` or `make frontend` once before `cargo build` or `cargo test`: the binary embeds `frontend/dist`. Slow clone? [CONTRIBUTING.md](CONTRIBUTING.md#set-up) shows one of about 26 MB instead of about 330 MB.

---

## New in 0.12

- **New in 0.12.39.** A Helm chart installs kwant on your own Kubernetes cluster with one command. Always allow on merging now counts in ordinary chats and routines too; a merge rule you wrote yourself still comes first.
- **New in 0.12.40.** kwant asks you to check first in more cases when a browser step may already have sent something. A board task or a routine run you stop stays stopped until you start it again. Bots can fill in text editors, tag boxes and dropdowns that a website left without a name.
- **New in 0.12.41.** Bots can replace the text in a field that is already filled in, not only add to it.
- **New in 0.12.42.** When kwant doesn't answer for a moment, for example right after you change networks, the open app stays open with what you typed. In the sidebar, a bot that waits for you says what for on a line of its own. kwant tells you some days before a Claude sign-in ends, so you can sign in again before your bots stop.
- **New in 0.12.43.** Pressing Draw again on a project map, or Start again on a Jira ticket, names the account that is signed out or out of usage. When kwant doesn't answer for a moment while you sign in, the form stays with what you pasted and the code you're waiting on. When kwant doesn't answer a sign-in link for 15 seconds, the page says so and you can try again or sign in another way.
- **New in 0.12.44.** In Settings, an account that needs an API key and has none sits under Not used, with Add key right on it. A task that waits for a teammate's result goes on by itself once everything it needs can be read again, without a restart. When a bot's question above the message box is long, only its text scrolls, so who it's from and the buttons stay in view. On a Framework team that never stops for you, kwant asks you about a critical finding left after the last review, in more of the ways a reviewer writes it.
- **New in 0.12.45.** When a bot waits for you in another chat, the line above the message box says what it's waiting for. When live updates stall during a long reply, the chat usually catches up by itself, without a reload. When a goal's fix is cancelled, stopped or put off, the goal says which it was and shows Failing, not Fixing. The review before a push reads up to four times as much of a big push, if its model has room for it.
- **New in 0.12.46.** Turn your phone while a chat shows its newest message, and the chat stays there. When a second bot checks a task that was done in a chat, it can read what the first bot answered there, not only its notes. Send a message while a bot is still making a choice for its last answer, and your message waits for that answer first.
- **New in 0.12.47.** With an Anthropic API key, Claude keeps its reasoning while a bot works through several steps. Send a second message within a minute, and it goes to the bot still answering your first, unless you name another. Delete a bot or a guest's chat, and what kwant kept from those chats goes too, such as summaries and to-do lists. On a phone, the small switches in Settings, for skills and for a bot's tools are easy to tap.
- **New in 0.12.48.** When a bot needs you, the buttons above the message box fit on small phones, also next to Stop. Move through kwant with the Tab key, and you see where you are in more places. When nobody scores in a quiz, every screen shows the final scores, and equal scores share a place. In the light look, red buttons such as Delete, Revoke and Stop are easy to read. Before a push, Dev mode's code structure check now reads Rust, Go, C#, C and C++, PHP and Ruby too. After two yeses to updating the same public page, you can choose "Yes, and don't ask again" for 30 days.
- **New in 0.12.49.** When a bot finishes its part and ends with a question to you, the next bot in line still starts its own task. When a Claude bot wants to start several helpers at once, the card says so, and says that each one uses your Claude plan or credit. kwant clears bots' working files about six hours after a chat goes quiet. When they take up a lot of space before that, one button in Needs you clears them. Your own files stay.
- **New in 0.12.50.** Press Review in Inbox on a task, and that task opens, also when it's among the older results. On a phone, every sheet that opens from the bottom with a handle closes when you pull the handle down. Approval cards say what "Always allow" covers in a chat (any command, any file or one tool) and that it lasts until you take it back. Payments still ask.
- **New in 0.12.51.** On a phone with the keyboard open, a payment card shows much more of what is being paid above its buttons. When all your AI accounts are out of usage for days, the chat says which day your bots can answer again. Press Install on a tool your bot suggests, and the install finishes by itself, even if you close the window. Give a team a lasting rule in its chat. Once the chat says it's saved, it counts for every bot in that team.
- **New in 0.12.52.** When a bot shares a web page as a file, press View page on its card to look at it inside kwant. On Linux, the chat tells you when kwant probably restarted because the computer ran out of memory.

Every change is on [kwant.si/changelog](https://kwant.si/changelog) and in the [CHANGELOG](CHANGELOG.md).

---

## Self-hosting on a VPS

On Linux (x86_64 or arm64, glibc 2.35+), one line installs kwant (one ~50 MB binary with the web app inside), keeps it running and prints a one-time sign-in link. Run it again to update:

```sh
curl -fsSL https://kwant.si/install.sh | sh
```

**HTTPS by itself:** with a domain name, `kwnt serve --domain kwant.example.com` gets and renews a free Let's Encrypt certificate, with no reverse proxy. [How to set it up](docs/self-hosting.md#https-by-itself)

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

[Image sizes, memory and upgrading an older image](docs/self-hosting.md#docker-compose-sizes-and-upgrades)

### One-click deploys and home servers

[![Deploy to Render](https://render.com/images/deploy-to-render-button.svg)](https://render.com/deploy?repo=https://github.com/alexsergivan/kwant) [![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/deploy/kwant-1?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant) or [Deploy kwant + Laya](https://railway.com/deploy/kwant-laya?referralCode=1WRbgr&utm_medium=integration&utm_source=button&utm_campaign=kwant)

Render needs a paid instance, because only those have a disk. On both, copy `KWNT_API_TOKEN` from the service's settings and paste it on the sign-in screen.

*We earn commissions when you shop through the links below.*

[Run kwant on a DigitalOcean droplet](https://www.awin1.com/cread.php?awinmid=123996&awinaffid=3169369&clickref=readme) (affiliate link, it helps fund kwant). A 2 GB droplet runs kwant, 4 GB with Laya. [kwant on a DigitalOcean droplet in 5 minutes](https://kwant.si/blog/kwant-on-a-digitalocean-droplet) walks through it with the one-line installer. A DigitalOcean 1-Click App is coming soon.

**Kubernetes:** `helm install kwant oci://ghcr.io/alexsergivan/charts/kwant --namespace kwant --create-namespace` ([docs](https://kwant.si/docs/install#kubernetes)).

**CasaOS, Umbrel and Coolify:** each has a file in [`deploy/`](deploy). [How to add them](docs/self-hosting.md#render-railway-casaos-umbrel-and-coolify)

### Without Docker: `kwnt setup`

`kwnt setup` installs what kwant needs on this machine: a browser for the bots, Laya and an AI CLI. It asks before each step and never runs `sudo` itself; `--dry-run` shows the plan. [One line per platform](docs/self-hosting.md#without-docker-kwnt-setup)

Running the binary yourself, signing in from other devices and a [systemd unit](https://kwant.si/docs/install#systemd): [docs/self-hosting.md](docs/self-hosting.md).

---

## Laya model router

[Laya](https://huggingface.co/convaiinnovations/laya) picks which model and effort a bot uses when its model is `auto`, and adds a guess to kwant's [routing rules](docs/channel-routing.md) when they pick who answers in a channel. `kwnt serve` installs it on the first run, starts it and restarts it if it exits. Without it, the rules still pick the bot, and a keyword estimate picks the model.

To turn it off, run `kwnt serve --no-laya`. The settings, and what to do behind a proxy: [docs/self-hosting.md](docs/self-hosting.md#laya-settings).

---

## FAQ

**Is kwant free?** Yes. It's open source under the AGPL-3.0: use it, change it and run it for yourself, your team or your company, at any size. You pay only for the AI accounts you already have. If you want to sell or host kwant without publishing your changes, there's a [commercial license](COMMERCIAL.md).

**Can I use my Claude or ChatGPT plan?** Yes. kwant runs the Claude, Codex or Grok CLI you're signed in to, so your plan covers the work. You can also add Anthropic, OpenAI or xAI API keys, or your own OpenAI- or Anthropic-compatible server. When one account runs out of usage, the turn moves to the next.

**How is it different from Grok Bot, Claude Duet or OpenAI Dots?** It's the same idea, a team of named bots you message, but open source, running on your own computer or server, with any of your accounts. And a task counts as done only after a check by kwant, a teammate or you. Side by side: [kwant vs Grok Bot](https://kwant.si/alternatives/grok-bot).

**Where does my data go?** It stays on your computer or server, in kwant's data folder (`~/.kwnt` by default). kwant has no telemetry and sends nothing to us. Your messages go only to the AI providers and services you add.

**Which computers can run it?** A Mac (Apple silicon or Intel), a Linux desktop (x86_64, beta), a Windows PC (64-bit, beta) or a Linux server, with the binary or Docker Compose.

**Can I run it on a free server?** Yes. [This guide](https://kwant.si/blog/self-host-grok-bot-alternative-free-oracle-cloud) sets kwant up on Oracle Cloud's free tier, step by step.

Compare: [Grok Bot](https://kwant.si/alternatives/grok-bot) · [Claude Duet](https://kwant.si/alternatives/claude-duet) · [OpenAI Dots](https://kwant.si/alternatives/openai-dots). More answers: [kwant.si/faq](https://kwant.si/faq).

---

## Documentation

- What changed in each release: [CHANGELOG.md](CHANGELOG.md)
- Website docs: [kwant.si/docs](https://kwant.si/docs/quickstart): quickstart, install, spaces, bots and teams, Mission board, Flight School, Truth Ledger, models and routing, accounts, routines, approvals, the bots' browser, loose ends, Parallel Universe, memory and skills, MCP.
- In this repo:
  - [Self-hosting: HTTPS, the binary, Docker, home servers](docs/self-hosting.md)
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
  - [Saved passwords](docs/saved-passwords.md)
  - [Loose ends (zombie hunter)](docs/zombie-hunter.md)
  - [Letters (camera to completed)](docs/camera-to-completed.md)
  - [Parallel Universe](docs/parallel-universe.md)
  - [Dev mode](docs/dev-mode.md)
  - [Idea jar](docs/idea-jar.md)
  - [Dictation](docs/dictation.md): `GET /api/spaces/:id/transcribe` says whether the mic button works in a space; `POST /api/spaces/:id/transcribe` turns a recording into text
  - [Hosted mode](docs/hosted-mode.md): the settings kwant Cloud starts kwant with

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
