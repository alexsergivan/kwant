# Self-hosting kwant

The long version of the README's [Self-hosting on a VPS](../README.md#self-hosting-on-a-vps). The step-by-step guide is [kwant.si/docs/install](https://kwant.si/docs/install).

## HTTPS by itself

With a domain name, kwant gets its own free Let's Encrypt certificate and renews it before it runs out. You don't need a reverse proxy:

```bash
kwnt serve --domain kwant.example.com
```

1. Point the domain's DNS **A** record (and **AAAA**, for IPv6) at the server.
2. Open ports **80** and **443** in the server's firewall. Let's Encrypt checks the domain on port 80, and port 80 also sends visitors on to `https://`.
3. Let kwnt use those ports without root: `sudo setcap cap_net_bind_service=+ep $(command -v kwnt)`. Run this again after each update, because the update replaces the program. If you skip it, `kwnt serve` exits and prints this command.

The address kwant prints at startup and its sign-in link use `https://kwant.example.com`, and that address is allowed without `KWNT_ALLOWED_ORIGINS`. Setting `KWNT_DOMAIN=kwant.example.com` in the environment (for example in `~/.kwnt/kwnt.env`) does the same as `--domain`; the one-line installer asks for it when you run it from a terminal. Until the first certificate arrives, port 80 shows why it hasn't yet, and kwant keeps trying, at most once every 30 minutes after a few failures. The certificate and keys are kept in `<data dir>/tls/<domain>/`, readable only by kwnt's user. Local use on `127.0.0.1:8799` keeps working for the bots, `kwnt signin-link` and an SSH tunnel. If you already run a reverse proxy such as Caddy, leave `--domain` off and keep that setup ([Caddy example](../README.md#vps-in-5-minutes-docker-compose)).

## The binary

`kwnt` is self-contained: SQLite and the web app are inside it.

```bash
scp target/release/kwnt user@your-vps:/usr/local/bin/kwnt
ssh user@your-vps "kwnt serve --host 0.0.0.0 --port 8799"
```

On your own computer there is nothing to sign in to. From another machine, open the one-time link `kwnt serve` prints at startup (it works once, for 15 minutes; with `KWNT_ALLOWED_ORIGINS` set it is ready to open and comes with a QR code), or make a new one with `kwnt signin-link`. The browser stays signed in for a year. To add your phone or another browser later, open **Settings → Signed-in devices → Add a phone or browser** in a signed-in browser and scan the one-time QR code (it also works once, for 15 minutes); the same list lets you sign those browsers out. A new browser can also choose **Sign in from another device** on the sign-in screen: it shows a code for 10 minutes, and a signed-in browser shows **New device wants access** with Approve or Deny. Approve only a code that is on a screen you are holding. Prefer the token? On the server, as the user that runs kwnt, `cat ~/.kwnt/api-token` (or `$KWNT_DATA_DIR/api-token`, e.g. `sudo cat /var/lib/kwnt/api-token` with the systemd unit below) prints the token to paste (`kwnt token --raw` does the same; `./target/release/kwnt` if kwnt isn't on your PATH), and `kwnt token` prints a new one-time link like `kwnt signin-link`. Run them as the same user: as another user they fail, because that user can't read the token file (for the systemd unit use `sudo cat` as above). Each install has its own token, so one copied from your laptop won't open kwnt on the server. Or skip sign-in: `ssh -N -L 8799:127.0.0.1:8799 user@your-vps`, then open http://127.0.0.1:8799 on your computer (not with Docker, where requests always count as remote). A one-time link signs in as you, so keep it private until you've used it; the token never appears in the server's output. Put a TLS reverse proxy in front: see [browser service and VPS hosting](browser-service.md).

## A systemd unit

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
# When memory runs out and the system ends a program a bot started, kwnt itself keeps running
OOMPolicy=continue
Environment=KWNT_DATA_DIR=/var/lib/kwnt

[Install]
WantedBy=multi-user.target
```

```bash
systemctl daemon-reload
systemctl enable --now kwnt
```

`KillMode=process` means an update or a restart stops only kwnt, not programs a bot deliberately started in the background (a dev server, a long build); kwant itself still stops a command that times out or a turn you cancel, with everything it started. Without that line, systemd stops every program kwnt ever started. `systemctl status kwnt` lists the ones still running; stop one with `kill <pid>`.

`OOMPolicy=continue` keeps kwant running when memory runs out and the system ends a program a bot started. Without that line, systemd stops kwant as well and starts it again, which interrupts every reply. If you wrote this file before the line was here, add it to its `[Service]` part, then run `systemctl daemon-reload` and `systemctl restart kwnt`.

## Docker Compose: sizes and upgrades

The steps are in the README: [VPS in 5 minutes](../README.md#vps-in-5-minutes-docker-compose).

- **Image sizes**, as `docker image ls` counts them: kwnt alone about 0.6 GB; with `KWNT_CLIS=claude,codex,grok` 2.2 GB (the CLIs add about 1.6 GB, so they are off by default). Laya 3.2 GB, the browser 1.2 GB. Idle RAM: Laya about 1.7–2.3 GB, the browser about 0.5 GB, kwnt about 77 MB.
- **Shell commands:** the CLIs' own shell tools work inside the kwnt container.
- **Upgrading from an older image:** kwnt now runs as uid 10001, not root. If it says `/data isn't writable`, run once: `docker compose run --rm -u root kwnt chown -R 10001:10001 /data`.

## Render, Railway, CasaOS, Umbrel and Coolify

The Render button reads [`render.yaml`](../render.yaml): one web service from the released image with a 1 GB disk on `/data`. **Render keeps files only on a disk, and disks need a paid instance** (Starter or up), so the free plan won't work. Render makes the sign-in token: copy `KWNT_API_TOKEN` from the service's **Environment** page and paste it on the sign-in screen.

The Railway button builds the same `docker/render.Dockerfile` with a volume on `/data`, plus the bots' private browser from `docker/browser.Dockerfile` on Railway's private network, without Laya: kwant then uses keyword routing. Deploy kwant + Laya also runs the Laya message router from `docker/laya.Dockerfile`, for smarter routing, and uses about 2 GB more RAM. Railway makes the sign-in token: copy `KWNT_API_TOKEN` from the kwant service's **Variables** tab.

For home servers, [`deploy/`](../deploy) has a listing for each store, pinned to the release: [CasaOS](../deploy/casaos/Kwnt/docker-compose.yml) (sign in with `kwnt token --raw` from the app's **Terminal**), [Umbrel](../deploy/umbrel/kwant) (sign in with the password Umbrel shows for kwant) and [Coolify](../deploy/coolify/kwnt.yaml) (sign in with `SERVICE_PASSWORD_64_KWNT` from the service's environment variables). Until a store lists kwant, CasaOS can import the file under **Custom Install** and Coolify can run it as a **Docker Compose** resource; Umbrel needs the listing. These run kwnt alone, without Laya or the bots' browser; see [docs/self-host-stores.md](self-host-stores.md).

## Guides by hosting companies

Written and kept up to date by the companies themselves, not by us. Check that a guide installs a [current release](https://github.com/alexsergivan/kwant/releases/latest).

- [Simafri](https://www.simafri.com/en/guides/self-host-kwant/): Docker Compose behind Caddy, with sign-in, backup and restore.

## Without Docker: `kwnt setup`

`kwnt setup` installs what kwant needs on this machine: Chromium or Chrome for the bots' browser, Laya (in kwant's data folder, with its own `uv` if you have no Python), and a CLI (`claude` unless you name others with `--clis`). It asks before each step (`--yes` skips the questions), never runs `sudo` itself (it prints the command for you instead), installs into your home folder where it can, skips Docker unless you pass `--docker`, and running it again changes nothing. `--dry-run` shows the plan. The app has the same checklist under **Setup**.

One line per platform, each followed by `kwnt doctor`:

| Platform | Install | Then |
|---|---|---|
| Mac app | Download the `.dmg` from [Releases](https://github.com/alexsergivan/kwant/releases) and open it | Run `kwnt doctor` |
| Linux app (beta, x86_64) | Download the `.deb` or the AppImage from [Releases](https://github.com/alexsergivan/kwant/releases) and [install it](../README.md#on-linux-the-app-beta) | Open **Setup** in the app |
| Mac, command line | `git clone https://github.com/alexsergivan/kwant.git && cd kwant && make build && ./target/release/kwnt setup` (uses Homebrew when you have it) | Run `kwnt doctor` |
| Linux desktop or server | The same clone and `make build`, then `kwnt setup`, or `sh scripts/install-linux-deps.sh --clis claude` on Debian/Ubuntu | Run `kwnt doctor` |
| VPS with Docker | [Docker Compose](../README.md#vps-in-5-minutes-docker-compose) | Run `docker compose exec kwnt kwnt doctor` |

On Linux (x86_64 or arm64, glibc 2.35+) you can skip the build: `curl -fsSL https://kwant.si/install.sh | sh` installs the prebuilt `kwnt` from the latest release after checking its `.sha256`, and every release also has `kwnt-linux-x86_64.tar.gz` and `kwnt-linux-aarch64.tar.gz`. There's no prebuilt command-line `kwnt` for macOS yet, so on a Mac the command line needs a clone and a build (Rust and Node).

## Laya settings

Laya runs as a small Python service, and **`kwnt serve` manages it for you**: on first run it installs `laya[serve]` into `~/.kwnt/laya/venv` (with `uv` when present, else `python3 -m venv`), starts it, and restarts it if it exits. The header shows its status. While Laya is unavailable, the rules still pick the bot, the model and effort come from a keyword estimate, and the reason line under a reply says it was a keyword match.

| Setting | `config.toml` | Environment | Default |
|---|---|---|---|
| Laya URL | `laya_url` | `LAYA_URL` | `http://127.0.0.1:8000` |
| Manage a local Laya | `laya_managed` | `KWNT_LAYA_MANAGED=0` to disable, or `kwnt serve --no-laya` | `true` |
| Checkpoints to preload | `laya_models` | `KWNT_LAYA_MODELS` | `english` |
| Use an existing `laya-serve` binary | | `KWNT_LAYA_SERVE_BIN` | |

The first start needs `huggingface.co`. Behind a proxy that blocks it, start kwant once on an open network or copy `~/.kwnt/laya/hf` from another machine.
