# LLM profiles and API access

## Profiles

A profile is one account for an engine (`claude`, `codex` or `grok`), for example a work Claude
subscription and a personal one. Every engine starts with a **system** profile, "This machine",
which runs exactly as kwnt did before profiles: the CLI's own login, or the key from Settings or
the environment. Existing setups keep working without any change.

| Kind | Runs with | Signed in by |
|---|---|---|
| `system` | the CLI's default config dir, Settings/env key | whatever you did on the host |
| `cli_home` | its own config dir (`CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `GROK_HOME`); host credential env vars are removed | the in-app sign-in, or your own dir |
| `api_key` | the provider API with the profile's key only (never a host env key) | the key you paste |
| `custom_api` | engine `custom` only: the account's own server (see below), with its key if any | a check of the server's model list |

A `cli_home` profile without `home_dir` gets a kwnt-managed dir, `<data_dir>/profiles/<id>`
(mode 0700). A chosen `home_dir` must be an existing, absolute, non-symlinked directory owned by
kwnt's user, and must not be `/`, `$HOME`, the engine's default dir or another profile's dir.
Deleting a profile never deletes its dir.

**Sign-in.** `POST /api/profiles/:id/login` runs the CLI's own login with the profile's home:
`claude auth login --claudeai` (open the link, then paste the code shown back into kwnt),
`codex login --device-auth` and `grok login --device-auth` (open the link and enter the code).
Only links to the providers' sign-in hosts are passed on, one sign-in runs per home at a time and
it expires after 10 minutes.

**Which profile a turn uses.** A kwant may be pinned to a profile (`profile_id`); otherwise the
engine's default profile runs. When that profile is out of usage or signed out, and nothing has
been shown or done yet in the turn, the turn moves to the engine's next enabled profile by
priority (at most 3 attempts), the chat shows a notice and a `profile_switched` event is sent.
Set `profile_failover: false` on a kwant to stay on its profile and get an explanation instead.
A profile that ran out of usage is skipped until its reset time (or one hour when the provider
didn't say). Overloads and rate limits are retried, not failed over.

**Custom API accounts.** Engine `custom`, kind `custom_api`: any server that speaks the OpenAI
chat API (`openai-chat`: OpenRouter, NVIDIA's `https://integrate.api.nvidia.com/v1`, llama.cpp's
`llama-server`, vLLM, LM Studio, Agent Maestro's `/api/openai/v1`, …) or the
Anthropic Messages API (`anthropic-messages`: Agent Maestro's `/api/anthropic`). A space can have
several; they belong to that space only. Requests to OpenRouter name kwant as the app
(https://kwant.si), so they count on OpenRouter's app page. Nothing about you or your space is sent. The base URL is cut back to the API root (a pasted
`…/chat/completions` or `…/messages` is removed; Anthropic gets `/v1` added), must be http(s), and
may not carry a user, password, query or fragment, so a key never sits in it. The account is
checked with `GET {base}/models` when it is created or changed, on `POST …/check`, and again
when the account list or the Engines page is read and the last check is over a minute old: `ready`, `unreachable` ("Nothing is answering at <url>. Is the server running?", naming Agent Maestro
instead for its address), `key_rejected` or `error`, with a readable `detail`. A server that lists
no models is ready when the account has a `model`. A turn runs the bot's pinned model
(`custom:<model id>`) as is, else the account's `model`, else the first listed model for the
effort's tier; replies stream. MCP tools are offered on both `openai-chat` and
`anthropic-messages` servers (`supports_tools` is true for both protocols). Custom API never falls back to the host:
a space without an enabled account answers "No Custom API account is on in this space".

**Your own models.** Start the server, then pick llama.cpp (`http://localhost:8080/v1`), vLLM
(`http://localhost:8000/v1`) or LM Studio in the form and change the address if yours is another computer
or port. A bot sends about 8,500 tokens with its first message, so give llama-server a context to match
(`-c 32768` or more). vLLM answers tool calls only when started with `--enable-auto-tool-choice` and the
model's `--tool-call-parser`. Port 8000 is also where kwant runs its own router, Laya: when another
program has it, kwant puts Laya on a free port.

**Which model a turn runs on.** A bot's pinned model always wins. Else the effort of the message picks the
tier: low is fast, medium is balanced, high is deep. In a team:

- The bot that plans its teammates' work runs on the deepest model at high effort, or at xhigh when the
  request is hard itself (`planning_effort` in `src/router/analyzer.rs`). That is the bot the delivery planner
  picked to answer while others do parts, or, without that planner's model, a team's lead with a request of
  more than 12 words that isn't a question.
- A part that is already planned (an @mention, a `delegate` task or a mission task) has a model and an effort
  of its own (`src/router/runs_on.rs`). The planner can write them after the name, "@Ann (fast, high): …", or
  first in a `delegate` task: fast, balanced or deep, then low, medium, high or xhigh. Without them the part
  runs on the balanced tier at medium, or on the deepest at low when it asks for depth ("find the root
  cause"). Only the part is read, not the quoted request or kwant's rules around it. A high impact mission
  task is rated by its whole prompt.
- When the bot's model is pinned, or its account has no model of that tier, the effort alone says how hard the
  part is: low, medium or high.

Ollama's models have no tiers, as loading another one takes seconds. To use them anyway, name a model in
`OLLAMA_MODEL_FAST` (low effort) or `OLLAMA_MODEL_DEEP` (high effort); the rest runs on `OLLAMA_MODEL`, else
the first one pulled. A Custom API account with a model set runs every turn on it, so leave it empty to use
tiers, or pin a model per bot (`custom:<model id>`). Its server's models get a tier from the usual words in
their names (haiku, mini, flash or lite is fast; sonnet balanced; opus, pro or heavy deep); one whose name says
nothing, such as most Qwen, GLM or DeepSeek ids, has none.

| Engine | Tiers (fast, balanced, deep) | Effort |
|---|---|---|
| Claude Code, Anthropic API | Haiku, Sonnet, Opus | up to xhigh (high on older models; not sent to Haiku 4.5 and older by key) |
| Codex, OpenAI API | from the model's description or name | up to xhigh from GPT-5.2, else high |
| Grok, xAI API | from the model's name | up to xhigh from Grok 4.6, else high |
| OpenRouter | from the model's name | low, high and xhigh; at medium the model keeps its default |
| Mistral | Small, Medium, Large | not sent: the model runs at its default |
| Ollama, other servers | see above | not sent: the model runs at its default |

If a provider refuses the effort, kwant sends the request again without it.

What a model thinks counts in its reply's tokens, so on an API account or your own server a bot at high effort
gets at least 16,000 (Anthropic, OpenAI, xAI), 20,000 (OpenRouter) or 10,000 (the rest), or its own "max tokens"
when that is more, or when the model or its context is too small for it. Low effort gets 4,096 at most. kwant
waits about a minute per 1,200 tokens of that room for a reply from a provider (5 to 30 minutes), and 15 to 60
minutes for one from your own server, which may have others to answer first. A reply that was all thinking is asked for once more; if
nothing comes then, the turn fails and says so.

The accounts need database schema version 2; if that change failed at start (see the log),
creating one answers `503`.

Keys are write-only: no API response contains one, only `has_key`. Provider error text is kept
only as a class (`quota`, `auth`).

## API access (token)

Browsers may call `/api` only from kwnt's own page: requests with an `Origin` other than
`http://127.0.0.1|localhost|[::1]` on kwnt's port or 5199 (Vite), the page's own host, or an entry
in `KWNT_ALLOWED_ORIGINS` (comma separated) get `403`.

Requests that don't come from this machine need the API token. "This machine" means a loopback
peer, a loopback `Host` and no proxy headers (`X-Forwarded-*`, `Forwarded`, `X-Real-IP`). So:

- `kwnt serve` on your laptop, or a VPS reached through `ssh -L`: no token, no sign-in, and
  `kwnt serve` prints nothing about it.
- A VPS reached directly or through a reverse proxy, and Docker (the published port arrives from
  the bridge network): open the link printed at startup once.

On a bind other than loopback, `kwnt serve` prints a one-time sign-in link on stdout (never through
the log): `<address>/#kwnt_token=kl1.<code>`. The address is the first `KWNT_ALLOWED_ORIGINS` entry
(then a QR code follows for a phone), else the bound host, or `<this-host>` with a note to swap in the
server's address when it listens on `0.0.0.0`/`::`. The link works once, for 15 minutes; `kwnt
signin-link` (Docker: `docker compose exec kwnt kwnt signin-link`) asks the running server for a new
one, and a signed-in browser can make one with `POST /api/signin/links`. The code sits in the URL
fragment, so it never reaches access logs or a `Referer`. The UI posts it to `/api/auth/session`,
which starts a session: a random secret in an HttpOnly, SameSite=Strict cookie for a year, stored on
the server only as a SHA-256 hash in `<data_dir>/sessions.json` (0600). Signing out
(`DELETE /api/auth/session`) ends that session on the server. The cookie never holds the API token;
browsers that signed in before sessions keep working with the token cookie they have.

A new browser can also be let in from one that is already signed in, with nothing to copy: it
calls `POST /api/auth/device` and gets a secret `device_code` (kept by that browser) and a short
`user_code` such as `BCDF-2345`, which it shows. A signed-in device lists waiting requests
(`GET /api/signin/requests`: code, browser, address, time) and approves or denies one by its code
(`POST /api/signin/requests/approve` or `/deny` with `{user_code}`). The new browser polls
`POST /api/auth/device/poll {device_code}` and gets its session cookie once approved. Requests last
10 minutes and every code works once. One address may ask 5 times a minute (30 a minute from
everyone, at most 10 waiting); more get `429`. Only approve a code you see on the device you are
signing in: someone else can make a request show up too. `GET /api/signin/sessions` lists signed-in
browsers and `DELETE /api/signin/sessions/<id>` signs one out.

`kwnt token` prints a new one-time link, like `kwnt signin-link`, and says where the token is for
typing by hand; it never prints the token. `kwnt token --raw` prints just the token, for scripts, which send `Authorization: Bearer <token>`. The token
lives in `<data_dir>/api-token` (mode 0600), or set `KWNT_API_TOKEN` (16+ characters). Run `kwnt token` as the
user that runs `kwnt serve` (`./target/release/kwnt` from a source build without kwnt on the `PATH`):
as any other user it fails with an error, because it can't find or read the token file (with the
systemd unit, `sudo cat /var/lib/kwnt/api-token`). Each
install has its own token, so a token from another computer won't work either. The
sign-in screen asks where kwant runs (a server, Docker, or this computer) and shows the matching steps.
`KWNT_SIGNIN_HINT` puts one line of your own at the top of the sign-in screen, before anyone signs
in, with the token box right under it. App-store listings use it to say where their generated
password is, e.g. "Use the password Umbrel shows for kwant". It is shown as plain text (no HTML),
cut to one line of at most 300 characters, and left out entirely if it contains the API token.
`GET /api/auth/status` returns it as `signin_hint`.

Person-only routes (sign-in links, saved passwords and the vault, answering approval cards, the approvals switch,
deleting a bot or team, undo, Loose ends, Parallel Universe, letters) refuse a bot's turn token, or
any bearer that isn't the API token, with 403 from anywhere. From another machine they need the API
token (401 `{person_only:true}`); from this machine they don't, so the person on it is never asked.
A bot with a shell here could call them with a bare `curl`, but it could also read the token file.
One route asks for the sign-in on this machine too, whatever `KWNT_REQUIRE_TOKEN` says:
`POST /api/export/everything`, which hands out every saved password in one file.

`KWNT_REQUIRE_TOKEN=always` requires the token for local requests too, person-only routes included
(the strict setup; `kwnt serve` then prints the sign-in link on loopback too); `never` turns the check
off (only behind your own authentication). Always open: `/api/health`, `/api/ready`, `/api/auth/*`, the MCP
OAuth callback and the MCP endpoints, which carry their own per-turn tokens.

## Back up and restore

Everything kwant keeps is in its data folder (`--data-dir`, `KWNT_DATA_DIR` or `~/.kwnt`). `kwnt snapshot` writes all of it into one tar file while kwant runs; `kwnt restore` puts that file back into an empty folder. Run both as the user that runs `kwnt serve`.

```bash
kwnt snapshot --out kwant.tar                      # or --out - for stdout
KWNT_DATA_DIR=/srv/kwant-copy kwnt restore kwant.tar
KWNT_DATA_DIR=/srv/kwant-copy KWNT_PORT=8899 KWNT_SCHEDULER=off kwnt serve   # look at the copy

docker compose exec -T kwnt kwnt snapshot --out - > kwant.tar   # kwant in Docker
```

**Keep the file private.** It isn't encrypted unless you add `--lock` ([below](#take-kwant-to-another-computer)), and it holds your saved passwords and keys together with the key that opens them. `--out <file>` makes it readable only by you; a file your shell makes (`> kwant.tar`) gets your usual permissions, so run `umask 077` first.

`kwnt snapshot`:

- needs free room for one more copy of the database, besides the snapshot itself: next to the output file, or in the temp folder for `--out -`. With a passphrase the copy is made in the data folder instead, so nothing unlocked ever reaches the disk the file goes to. It stops before it starts when that would leave less than 256 MB free there. A copy left by a snapshot or an export that was killed is removed when kwant starts, so don't start kwant while a locked snapshot is being made: the snapshot would fail, and you'd run it again;
- ends with `SNAPSHOT integrity=ok objects=N` on stderr and exit code 0 only when the database copy passed SQLite's `integrity_check`. Anything else is a failed snapshot: with `--out <file>` there is no new file, and what reached stdout has no end mark, so `kwnt restore` refuses it;
- leaves out sockets and pipes, and whatever lives outside the data folder: folders you connected elsewhere on the disk, and the sign-ins the engines' own apps keep in your home folder (`/home/kwnt` in Docker). A link is stored as a link.

`kwnt restore <file>`:

- only writes into an empty or missing folder. Otherwise it stops with `not_empty` and changes nothing;
- refuses a file that isn't a kwant snapshot, is cut short or damaged, or comes from a newer kwant, and leaves the folder as empty as it was. If it is killed half way, empty the folder yourself before trying again;
- keeps the files' permissions, not their owner. A `config.toml` in the snapshot that sets `data_dir` still names the old folder, so pass the new one as above.

**`KWNT_SCHEDULER=off`** starts a kwant that never acts by itself, so a copy can run next to the original without doing its work twice: no routines (a webhook call is recorded as skipped), follow-ups, missions or resumed work, no notifications, no Telegram or bot email polling, no pocket apps listener. Your own chats and **Run now** still work, and so do sign-in, the update check (`KWNT_UPDATE_CHECK`) and HTTPS for your own domain. kwant says so once at startup. Any other value, or none, is the usual kwant.

### Take kwant to another computer

Lock the file with a passphrase, move it any way you like, and open it into an empty folder over there:

```bash
kwnt snapshot --lock --out kwant.tar.age           # asks for a passphrase, twice
KWNT_DATA_DIR=/srv/kwant kwnt restore kwant.tar.age   # sees that it is locked and asks for it
```

- **Without the passphrase nobody can open the file, you included.** kwant doesn't keep it anywhere. It has at least 8 characters, on one line. Accents work however a computer types them: kwant brings the passphrase to one form (Unicode NFC) first.
- kwant asks for it in the terminal. A script gives `--passphrase-file <file>`, or `--passphrase-file -` to read it from stdin: just the passphrase, on one line. It is never part of the command itself, where other programs on the computer could read it.
- A wrong passphrase, or a file that was cut short or changed on the way, is refused, and the folder stays as empty as it was.
- Locking and opening take about 128 MB of memory for a moment. The file is in the standard [age](https://age-encryption.org) format, so the `age` tool opens it as well: `age -d kwant.tar.age > kwant.tar`. A file locked with that tool and a passphrase restores too, and takes 256 MB; kwant refuses files that ask for more.
- Stop the old kwant, or start one of the two with `KWNT_SCHEDULER=off`, so they don't both do the same work.

The same file comes from a running kwant over the API: [Export everything](#export-everything).

## API reference

Errors are `{"error": "<message>"}`. Bodies with unknown fields are refused.

### Health and readiness

- `GET /api/health` → always `200` with `{"status": "ok", "app": "kwnt", "version", "laya_url", "laya", "scheduler"}`. It only says kwnt answers; `scheduler.stale` is reported, never acted on.
- `GET /api/ready` → `200` only when this kwant really works, else `503` with the same body (kwant Cloud O2). Public like `/api/health`, `Cache-Control: no-store`. Use it for a health check that should restart or roll back a kwant that answers but doesn't work. Give that check a start period: it is `503` until the scheduler's first pass ends. A restart doesn't fix a failed `vault` or `version`:
  - `db`: the database takes a write (one upsert of the single `ready_heartbeat` row);
  - `scheduler`: the background loop (routines, follow-ups, missions…) is running and finished a pass in the last 90 s. It wakes at least every 30 s, so 90 s is two missed wake-ups plus a slow pass. Not ready before its first pass ends either. A kwant started with `KWNT_SCHEDULER=off` never runs that loop on purpose, so there it passes as `{ "ok": true, "off": true }`;
  - `version`: equals `KWNT_EXPECT_VERSION` when that is set and not empty; unset, it passes and reports the version;
  - `vault`: the built-in password store opens with its key (`kwnt-vault.key` decrypts at least one saved-password file, when there are any). A locked Bitwarden vault is not a failure.

  The `db` and `vault` results are reused for 1 s, so polling costs at most one write a second. Reasons are plain sentences; database and vault errors go to the log, not the answer.

```jsonc
// GET /api/ready → 503
{
  "ready": false,
  "version": "0.12.14",
  "failed": ["scheduler"],               // names of failed checks; [] when ready
  "checks": {
    "db":        { "ok": true },
    "scheduler": { "ok": false, "reason": "the scheduler has not finished a pass in 214 s (limit 90 s, running missions)" },
    "version":   { "ok": true, "expected": null },   // expected: KWNT_EXPECT_VERSION, or null
    "vault":     { "ok": true }
  }
}
```

### Auth

- `GET /api/auth/status` → `{"auth_required": bool, "authenticated": bool, "person_auth_required": bool, "person_authenticated": bool}`
- `POST /api/auth/session` `{"token": "..."}` → `204` + `Set-Cookie: kwnt_token=...`; `401` when wrong
- `DELETE /api/auth/session` → `204`, clears the cookie

### Export everything

`POST /api/export/everything` → the whole kwant as one download, the same file `kwnt snapshot` writes. Only the person gets it, signed in (session cookie or API token), on this computer too; a bot's turn token never does.

```jsonc
{ "passphrase": "…" }        // → kwant-2026-12-23-091512.tar.age, locked
{ "no_passphrase": true }    // → kwant-2026-12-23-091512.tar, readable by anyone who has it
```

The name has the local date and time of the computer kwant runs on.

Refusals are `{"error", "code"}`:

| Status | `code` | When |
| --- | --- | --- |
| 400 | `passphrase_missing`, `passphrase_both` | neither field, or both |
| 400 | `passphrase_bad` | shorter than 8 characters, longer than 1024, or more than one line |
| 400 | `bad_body` | anything else in the body |
| 401, 403 | `person_only` | not signed in; a bot's token |
| 403 | `hosted_locked` | on kwant Cloud |
| 409 | `export_running` | one export at a time |
| 507 | `disk_low` | no room for a copy of the database with 256 MB to spare |
| 500 | `file_unreadable` | kwant can't read one of its files or folders; `error` names it |
| 500 | `export_failed` | the copy failed; the log says why |

The answer starts once kwant could open every file and the database is copied. If something fails after that, the connection breaks off instead of ending normally: treat such a download as failed. `kwnt restore` refuses it as well. Closing the connection stops the export and removes the copy.

Some browsers (WebKit on Linux) show a page such a break as a normal end. A page can therefore add `"end_mark": true` to either body. After the last byte of a whole file comes one more line, and never after a failure:

```text
\nkwant-export-complete:<bytes>\n
```

`\n` is a line break, and `<bytes>` is the length of the file before the mark, as a decimal number. Check that it is there and that the number is what you received, then cut it off: it isn't part of the file. Without `end_mark` (or with `false`) you get the file alone, which is what `curl` and scripts want.

### Profiles

- `GET /api/profiles` → `[Profile]`, by engine, default first, then priority
- `POST /api/profiles` `{"engine", "name", "kind": "cli_home"|"api_key"|"custom_api", "home_dir"?, "priority"?, "enabled"?, "is_default"?, "api_key"?, "protocol"?, "base_url"?, "model"?}` → `201 Profile`; `409` on a duplicate name or home. `custom_api` (engine `custom`) needs `protocol` and `base_url`; its server is checked before the response
- `PATCH /api/profiles/:id` `{"name"?, "priority"?, "enabled"?, "is_default"?, "protocol"?, "base_url"?, "model"?}` → `Profile`; the last three only for `custom_api`, `"model": ""` clears it, and a change re-checks the server
- `POST /api/profiles/:id/check` → `Profile` (`custom_api`: checks the server again now)
- `DELETE /api/profiles/:id` → `204` (not for system profiles; pinned kwants go back to the default)
- `PUT /api/profiles/:id/key` `{"api_key"}` → `204` (`api_key` and `custom_api` profiles)
- `DELETE /api/profiles/:id/key` → `204`
- `POST /api/profiles/:id/login` → `Login` (cli_home profiles; returns the running one if any)
- `GET /api/profiles/:id/login/:flow_id` → `Login`
- `POST /api/profiles/:id/login/:flow_id/code` `{"code"}` → `Login` (Claude)
- `DELETE /api/profiles/:id/login/:flow_id` → `204`
- `POST /api/profiles/:id/logout` → `204`

```jsonc
// Profile
{
  "id": "prf_…" | "prf_system_claude",
  "engine": "claude" | "codex" | "grok" | "custom",
  "name": "Work",
  "kind": "system" | "cli_home" | "api_key" | "custom_api",
  "enabled": true,
  "is_default": false,
  "priority": 100,
  "home_dir": "/home/me/.kwnt/profiles/prf_…" | null,
  "has_key": false,
  "signed_in": true | false | null,      // null: couldn't tell (CLI missing)
  "account_label": "me@example.com" | "API key" | null,
  "limited_until": "2026-10-16T17:00:00Z" | null,
  "last_error": "quota" | "auth" | null,
  "custom": null | {                     // custom_api only
    "protocol": "openai-chat" | "anthropic-messages",
    "base_url": "http://localhost:23333/api/openai/v1",
    "model": "gpt-4.1" | null,
    "status": "ready" | "unreachable" | "key_rejected" | "error" | null,
    "detail": "Connected · 12 models" | null,
    "models": [{"id": "gpt-4.1", "label": "gpt-4.1", "tier": "fast" | "balanced" | "deep" | null, "default": true}],
    "checked_at": "2026-10-18T12:00:00Z" | null,
    "supports_tools": true
  }
}
// Login
{
  "flow_id": "login_…",
  "profile_id": "prf_…",
  "status": "starting" | "waiting" | "succeeded" | "failed" | "expired" | "cancelled",
  "url": "https://claude.ai/oauth/authorize?…" | null,
  "user_code": "ABCD-1234" | null,
  "needs_code": true,                    // Claude: paste the code from the page
  "error": null,
  "expires_at": "2026-10-16T12:10:00Z"
}
```

### Kwants

`GET /api/kwants`, `POST /api/kwants` and `PUT /api/kwants/:id` return kwants with two more
fields, and the writes accept them: `"profile_id": "prf_…" | null` (null: engine default; omit to
leave unchanged) and `"profile_failover": bool`. A profile for another engine than the kwant's
model gets `400`.

### Events (`/api/events`)

- `turn_started` `{"kwant_id", "context_id"}`: the kwant is working
- `turn_ended` `{"kwant_id", "context_id", "outcome": "completed"|"failed"|"cancelled"}`: always follows `turn_started`
- `profile_switched` `{"kwant_id", "from_profile_id", "from_name", "to_profile_id", "to_name", "class": "quota"|"auth", "retry_at"?}`
- `TurnComplete` gains `"kwant_id"` and `"profile_id"`; `Error` gains `"kwant_id"`
