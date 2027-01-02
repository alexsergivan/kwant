# Approvals

Each space has an approvals mode, and each bot can override it (`inherit` follows the space).
Only the person changes it: `PUT /api/spaces/:id/approvals` and `PUT /api/kwants/:id/approvals`
with `{"approvals": "ask" | "smart" | "off"}` (a bot also takes `inherit`). Bots' own tools
refuse it.

| Mode | UI label | What happens |
|---|---|---|
| `ask` | Ask before running commands | Commands that can change something show an approval card. So does reading or changing files outside the bot's folder, and using a connected MCP tool. |
| `smart` (default for new spaces) | Ask only when risky | Ordinary work runs without a card; anything risky or unclear shows the card, with the reason. |
| `off` | Don’t ask | Everything runs, except what always asks: payments (see [payments.md](payments.md)) and the calls below. |

A new space, and a fresh install's Default space, start on `smart`. A space made before that
default (it has no approvals row) keeps asking after an upgrade, so updating kwnt never loosens
an install; switch it in Settings when you're ready. While the built-in password store holds
passwords, a new space starts on `ask` instead (see below). An unknown bot always asks.

Whatever the mode, a call that looks like a payment shows a card, even when `smart` finds it
safe or an Always allow was given: see [payments.md](payments.md). That includes paid
generations: a FLUX (Black Forest Labs) or Picsart tool that spends the person's credits asks
every time, and its card says whose credits it uses, without a price. Their reads (a balance, a
job's status) don't ask.

Whatever the mode, on a Home Assistant MCP server (it answers `initialize` with `serverInfo.name`
`home-assistant`), a call that acts on a lock, a door, a garage door, a gate or an alarm shows a
card (since 0.9.21), approvals `off` included, the way payments do: a `domain` of `lock` or
`alarm_control_panel`; `cover` with a `device_class` of garage, door or gate, or none; or any
string argument (a name, an area, a `schedule_command` command) with the whole word lock, unlock,
door, garage, gate, alarm or disarm, plurals too, in any case. Such a card has no Always allow, and
an earlier one for the tool doesn't cover these calls; the lights still run on it. Reads
(tools the server marks read-only, and `GetLiveContext`) never ask for this. The card carries
`details.home_always_ask: true` and `details.home_reason` ("Locks, doors, garage doors, gates and alarms always ask. Always allow isn’t offered for them.").
What the server is comes from what it said on kwnt's own connections, stored at its test
(`POST /api/mcp/servers/:id/test`) so it holds after a restart, never from its address; a server
kwnt never heard from asks for these calls.

Whatever the mode, a bot's change to a file that sets what its tools may do in a folder shows a
card, by a file tool or by a shell command: `settings.json`, `settings.local.json`, `hooks/`,
`skills/`, `commands/` and `agents/` in a `.claude` folder, `config.toml`, `hooks.json`, `hooks/`
and `rules/` in a `.codex` folder, those folders themselves, and `.claude.json`. Allow and "Always
allow" on such a card cover that one call, and the card carries `details.settings_reason`.
Reading these files doesn't ask for this.

Whatever the mode, a call that names kwnt's own secret files (the vault, its key, the API token)
is refused and recorded as `denied`. Calls that run without a card are recorded as
`auto_allowed` (`GET /api/approvals?status=auto_allowed`); under `smart` the row's
`details.smart_reason` says why it was safe (e.g. "runs inside the bot's folder and does nothing risky"), and a card's `details.smart_reason` says why it asked.

`smart` and `off` both need Bitwarden while the built-in password store holds passwords, unless the
person accepts the risk once for the server (0.7.3): see [saved-passwords.md](saved-passwords.md).

**`smart` is a guard against accidents, not a sandbox.** Scripts in the bot's folder (`./run.sh`,
`bash x.sh`, `python data.py`), `make`, `cargo run`/`cargo build` (build scripts), `npm install`
(install scripts, of a new package too) and `npm run` (package scripts) run without a card, and can
do anything the bot's user can, including the network and kwnt's own API. That includes a script the
bot wrote a moment earlier in the same turn. Choose `ask` for bots or folders you don't trust, and
when you want to see new packages before they're installed. Answer those cards with Allow once: after
Always allow, later packages can go in without a card.

## What `smart` runs without a card

- **Shell commands**, meaning claude's `Bash`, judged by `classify_in` in `src/mcp/shell_risk.rs`.
  Since 0.12.8 ("lighter approvals", #1712) ordinary work in the space's folders runs. It is still a
  look at the command as written: it can't catch everything, and what a script or program does inside
  isn't judged. These run:
  - reading and changing files in the space's folders (the bot's own folder, its teammates' and the
    shared workspace), and reading files elsewhere, away from the places listed under **Reads**;
  - build tools, scripts in the space's folders, and programs kwnt doesn't list;
  - commands kwnt can't fully read (`$VAR`, `$(…)`, backticks, `( )`, heredocs, several lines) and
    inline code (`bash -c`, `python -c`, `node -e`). `bash -c "…"` is judged like the command inside
    it. The rest get a looser look, word by word: they ask when they name a program or module that
    goes online or to another account, a web or email address, a path outside the space, a password
    or key, or `$HOME`;
  - a plain GET or HEAD with `curl` or `wget` to a public address, with no data, file or login sent
    and the result saved inside the space; also requests to this computer's own dev servers
    (`localhost:3000`);
  - everyday local git (`status`, `add`, `commit`, …), and `git clone`, `fetch`, `pull` and
    `ls-remote`, as long as an address in the command is a public `https` or `http` one without a
    login in it;
  - **adding packages to the project.** The package is downloaded and its code runs, npm-style
    install scripts at once, the others when the project builds or runs: `npm install <pkg>`,
    `pnpm add`, `yarn add`, `bun add`, `cargo add`, `uv add`, `uv pip install`, `uv pip sync` and
    `go get`, and `pip install` with a virtual environment's own pip in the space
    (`.venv/bin/pip`). A package given as a web address asks. Installing or updating what the project
    already lists runs too (`npm ci`, `yarn`, `cargo update`, …);
  - a leading `VAR=value`, except names that change which program runs or what it loads (`PATH`,
    `HOME`, `LD_*`, `NODE_OPTIONS`, `GIT_SSH*`, `*_PROXY`, `NPM_CONFIG_*`, …).

  These ask. kwnt goes by the commands it knows, so these are the usual ones, not every way to do the
  same thing:
  - packages: `deno add` and `deno install <pkg>`, `poetry add`, `dotnet add package`,
    `gem install`, `go install`, `cargo install`, `poetry install`, `pip install` with any other pip
    (`-r requirements.txt` too), `npm install -g`, `pipx`, `conda`, `brew` and `apt`;
  - these, which download code and run it at once: `npx`, `bunx`, `uvx`, `npm exec`/`npm x`,
    `pnpm dlx`, `yarn dlx`, `bun x` wherever the verb sits (so a script named `x` asks as well), starters
    (`npm create vite`, `npm init vite`; a bare `npm init` or `npm init -y` runs), `deno run` of a URL
    or `npm:`/`jsr:` spec, and `uv run --with <pkg>`. The one exception is the pinned lookup of the
    [`modern-web` skill](dev-mode.md);
  - the usual publish and login commands (`npm publish`, `npm login`, `cargo publish`, `cargo login`,
    `uv publish`, `poetry publish`, `gem push`, `twine upload`, …);
  - anything that sends: `curl` and `wget` with data, a file, a login, a proxy, a config file or an
    option kwnt doesn't know, `ssh`, `scp`, `rsync`, `nc`, mail senders, and a script or program that
    is given an email address or an outside web address;
  - the local network, and kwnt itself (see below);
  - `sudo`/`su`, containers and cloud CLIs, tools that stop processes (`kill`, `pkill`) or
    change the system (`systemctl`, `crontab`), credential tools, clipboard and screen tools, `xargs`/`parallel`, `eval`, `source`, `exec`, a pipe into a shell, and
    `env`/`printenv` on their own;
  - less common local git commands, such as `git check-ignore` and `git lfs`;
  - `git push`, `archive`, `send-email`, a git address over ssh or with a login in it, `remote`
    other than `-v`/`get-url`/`rename`/`remove`, `submodule` other than `status`/`summary`/`init`,
    and git commands that change git's config or make it run a command (`-c`, `rebase -x`,
    `--upload-pack`, `grep -O`, …);
  - `find -delete`, and options that run another program or write files: `sed` scripts beyond
    print/delete/substitute, `awk` programs that write, pipe or call `system`, `tar` with
    `--checkpoint-action`, `--to-command` or `-I`, `rg --pre`, `sort --compress-program`, `zip -TT`,
    and options kwnt doesn't know of the wrappers `env`, `command`, `nice`, `nohup`, `time`,
    `timeout`, `setsid` and `stdbuf`;
  - writing outside the space's folders, `rm` outside the bot's own folder, and `rm -r` of that
    whole folder or of a wildcard straight under it (`rm -rf ./*`);
  - a password or key file outside the bot's own folder, read or written. Symlinks are followed, also
    for links a wildcard could match.
- **Other engines' commands.** Codex runs its own shell, which kwnt never sees, so no mode shows a
  card for it: its sandbox keeps writes in the bot's folder and has no network unless the person's
  own codex config allows it. Grok's shell is refused, because it can't wait for a card, and API
  engines have no shell. kwnt's own `execute_shell` keeps the stricter rules from before 0.12.8
  (`classify`: every new package, unknown program, inline code and network call asks), but no engine
  offers that tool to a bot today. An MCP server's shell tool is judged as an MCP tool.
  Codex bots use the apps and servers connected in kwnt (Plugins & MCPs) and follow the rules on
  this page there. Apps connected only in ChatGPT, and Codex's own plugins with their skills, are
  off in kwnt: a bot has no such tool until the app is connected in kwnt. On a managed computer
  whose admin sets Codex's features (`requirements.toml`), the admin's choice applies instead.
- **Reads** (Read, Glob, Grep, LS, NotebookRead) outside the folder, unless they touch:
  - live system data: `/proc`, `/sys`, `/dev`, `/run` (`/proc/self/environ` holds the gateway
    token);
  - the system's secrets: `/etc/shadow*`, `/etc/gshadow`, `/etc/master.passwd`, `/etc/sudoers*`,
    ssh host keys in `/etc/ssh`, `/etc/ssl/private`;
  - credentials, matched without regard to case: `.ssh`, `.aws`, `.azure`, `.gnupg`, `.kube`,
    `.docker`, `.netrc`, `.pgpass`, `.vault-token`, `.claude`, `.codex`, `.cargo/credentials`,
    `.config/gh`, `.config/gcloud`, password managers, browser profiles, keychains and keyrings,
    shell histories, `.env*` files, key files (`.pem`, `.key`, `.p12`, `.kdbx`, `id_rsa`, …) and
    files named `credentials`, `secrets` or `token` (the full list is in
    `src/mcp/builtin_tools.rs`);
  - for Grep and Glob, a search rooted at `/`, at a home folder or above one, or at a folder with
    any of the above (or a symlink, or more than 5,000 entries) somewhere below it.

  Paths are checked as written and with symlinks followed; relative paths count from the bot's
  folder, and a Glob/Grep root that is a symlink is judged where it points. A `~` path asks. A
  Glob's `{a,b}` alternatives are each checked (more than 64 ask). Input kwnt can't read (not an
  object, a path that is `null`, a number or a list, a Read with no `file_path`) asks under every
  mode; Grep/Glob/LS with no `path` search the folder, as before.

  Known gaps, left as they are: options that follow symlinks (`grep -R`, `rg -L`, `find -L`,
  `ls -R`, `zip -r`) run without a card, so a symlink already in the folder that points out of
  it can be read through them.
- **MCP tools** the server marks `readOnlyHint: true`, or whose name starts with a lookup verb (get,
  list, search, read, fetch, find, query) and has no word that changes, sends or pays. As the MCP spec says, `destructiveHint`
  counts only when `readOnlyHint` is false, so a tool marked both (Home Assistant's reads, like
  GetLiveContext) runs too. That is the server's own claim. If kwnt can't check it, the call asks.

**kwnt itself always asks.** kwnt's person-only routes take no token from this computer, so a
request to kwnt from a bot could turn approvals off or answer its own cards. A curl, wget or
WebFetch to a loopback host (`localhost`, `127.x`, `0.0.0.0`, `[::1]`, …) on kwnt's serve port,
8799 or 8800 (no port counts as 80/443), or to any loopback path starting with `/api/` (after
decoding `%xx` and working out `..`), shows a card. For WebFetch this holds under `ask` too.
Other local dev servers (`localhost:3000`, `localhost:5173`) still run.

Writes and edits outside the space's folders and unknown tools still ask. Under every mode, a Glob whose
`pattern` is absolute, starts with `~` or contains `..` counts as a read outside the folder.

## What "Always allow" covers, and for how long

How far it goes depends on the card, and so does the button's name. Each answer is stored, holds after kwnt restarts and ends
when the person takes it back:

| Button | What runs without a card afterwards | Where | Table |
|---|---|---|---|
| **Always allow for \<bot\>** | what the card names: a program with its subcommand (`git push`, `npm install`), a website, or one tool of a connected app (`src/mcp/risk_key.rs`) | every chat and routine of that bot | `always_allowed_risks` |
| **Always allow for the team**, on a card in a team's chat or a thread of it | the same | every chat and routine of every bot in that team, also bots added later; a bot that leaves the team asks again | `always_allowed_team_risks` |
| **Always allow any command**, on a card of a command that names no such thing: several commands in one line, `python3 -c …` | every command, not only this one: the whole `Bash` tool | that bot in that conversation (a thread, else the channel or direct chat); not in a turn kwnt starts on its own | `always_allowed` |
| **Always allow any file**, on a card of a file written or edited outside the bot's folder | writing and editing every file: `Write`, `Edit`, `MultiEdit` and `NotebookEdit` | the same as the row above | `always_allowed`, one row named `any file` |
| **Always allow in this chat**, on a card of any other claude tool | every use of that tool | the same as the row above | `always_allowed` |
| **Always allow**, on a card of kwnt's own tools, or of an app's tool that a [Flight School](mission-control.md) tier made ask | that tool | the same as the row above | `always_allowed` |
| **Always allow** on a [production step](dev-mode.md) | that kind of step | that bot in that space, or every bot in the team | `always_allowed_risks`, `always_allowed_team_risks` |

- **Taking it back:** in the app, the bot's **Edit › More options › Approvals › Allowed without
  asking** lists every one that covers the bot, with **Take back** on each and **Take back all**
  at two or more. Taking back a team's one ends it for the whole team. By API:
  `DELETE /api/kwants/:id/always-allowed`, see [mcp-api.md](mcp-api.md). The next call asks again.
- **Deleting** the bot, the team, or the thread or channel ends its answers too.
- **If it can't be stored** (the database refused), a bot's answer holds until kwnt restarts, and
  the server log says so.
- **Cards without it:** payments, Home Assistant locks, doors and alarms, a turn kwnt started on its
  own, a change to a file that sets what a bot's tools may do, a connected app's call with several
  different actions or one that runs any code or doesn't show for certain what will run, a production
  card about several kinds of step or a call that does more than its step, and a card answered after
  its turn ended.
  Payments, locks, doors and alarms also ask over an earlier answer for the tool, and so do production
  steps in a space with Dev mode on.
- **The widest are the three for one conversation.** Their line above the buttons says so: where, for
  what and until when. Allow once covers only the step on the card.
- **Up to 0.12.48** all three were called "Always this session", and writing and editing files were two
  answers. One given then covers what it did then: an older `Write` never lets an `Edit` through. The
  next "Always allow any file" in that conversation takes it in, so one row is left to take back. A card
  that offers it has `details.always_covers: "any_file"`; one without it keeps only its own tool.

## "Always allow" on a connected app's tool

It covers that tool for the bot in every chat and routine, or for every bot in the team when the
card is in a team's chat. A tool that runs other actions is different (`src/mcp/app_actions.rs`):

- `COMPOSIO_MULTI_EXECUTE_TOOL` runs the app actions in its arguments, so the answer covers the one
  action on the card ("using Gmail: fetch emails"), kept as `<tool>#<action>`. A later call runs
  without a card only when every action in it is covered. A call with several different actions, or
  one whose actions kwnt can't read for certain, offers no "Always allow".
- A tool that runs any code (a workbench, a remote shell) never offers one. Nor does a tool whose call
  doesn't show for certain what will run: a saved recipe (`COMPOSIO_EXECUTE_RECIPE`), a request to any
  connected app (`COMPOSIO_PROXY_EXECUTE`), Zapier's `execute_zapier_read_action` and
  `execute_zapier_write_action`. An answer an older version kept for one of these covers nothing.
- An answer given for the whole tool in an older version goes on covering only actions that surely just
  read (get, list, fetch, search, read or find right after the app's name, and no word that changes
  anything). Settings list it as "reading from your connected apps".

Such a card has `details.app_actions` (the actions in words) and, when no answer can be kept,
`details.asks_every_time`: `several_actions`, `unclear` or `any_code`. An `always_allow` sent
anyway allows that one call.

A card with a reason and no `app_actions` names the kind of step and the server, then what the call
itself says, in quotes: "send a DELETE request through Composio to “Gmail”"
(`frontend/src/appSteps.ts`). A request whose `endpoint` is a whole address names its host, as a browser
reads it: "to “api.example.com”, with the “Gmail” sign-in". Both cards show it in an "address" row; one that
isn't surely a path or a readable address is called "an unclear address". The words in quotes are the bot's: cleaned to one plain line and cut. A new
name in `HIDES_STEPS` needs its words there too. The small "Waiting for your OK" card with a reason has
"Show details".

## Starting several helpers

claude's `Workflow` starts several helpers at once, and each of them uses the person's plan or credit. Under
`ask` and `smart` it asks for every call, also for the same one again in the same turn: its card offers no
"Always allow", and an `always_allow` sent anyway allows that one call. `Task` and `Agent`, one helper
each, run without asking. The card has `details.asks_every_time: "several_helpers"` and, when it can be read for
certain, `details.helpers_for`: the `description`, else the `name`, in the first statement of the script, else
the name of the saved one it calls (`src/drivers/helpers_name.rs`). The script is the bot's and is only read as
text; the words are masked and cut at 80 characters.

## "Yes, and don't ask again" on a question

This allows no tool. A bot that asks (`ask_user`) before it updates something already public can say
what in the optional `update` field: `{name, address, yes_choice, tests}`. After two yeses in a row
for the same address, tapped on the card in the same team (or, outside a team, to the same bot), the
next card's `meta` has an `offer`. `POST /api/questions/:id/answer` with `{"choice", "always": true}`
then answers it and saves the standing yes, or neither (`409` with `code: "standing_yes_refused"`,
and the card stays open). It is kept as kind `update` in `always_allowed_team_risks` or
`always_allowed_risks`, listed and taken back like the others.

From then on the bot still asks, and kwant answers with one line in the chat (`kind:
"standing_yes_used"`): no card and no notification. kwant can't check the address, nor most tests: it
goes by what the bot says, so the line shows the address and what the bot said about the tests.
A standing yes ends 30 days after the tap. The person is asked as before when it costs money
or can't be undone, the bot (or a check of kwant's own) says a test failed or didn't finish, kwant holds a push the question names, it was used
5 times in 24 hours, or the turn is a customer's, a guest's or one kwant started by itself. Where the
person's yes on a bot's card finishes a step of a project, kwant's answer doesn't. The rules are in
`src/server/standing_yes.rs`.

## A rule for the whole team

When the person gives a team a lasting rule in its chat ("from now on finished updates go out without asking me"), the bot
that answers saves it with `team_rule_save`, and every bot of the team has it in its prompt from its next turn. The bot
only names the place: the rule is always the person's own whole sentence (or a short list with the line above it) from a
message they wrote in that chat. So a page, a file, a tool, another bot, an outside person or a routine can't word one. A
choice tapped on a card doesn't count either. Where the person wrote more than the rule, the bots
read the whole message beside it, because what stands around a sentence can turn it into the opposite; a message over 1,000
characters, or one with something quoted, indented or in a code block, makes no rule, and the bot asks for the rule in a
message of its own. The chat shows one line with Undo, and the Memory
tab lists the team's rules with Remove; after either, the bots are told that it no longer counts, and nothing the person
wrote before that makes a rule any more.

A rule spares a question a bot would ask in its own words. It is text in the prompt and nothing else: no card, floor,
"Always allow" or standing yes reads it, so every card on this page comes as before. The rules are in
`src/server/team_rules.rs`.

## A no stays a no

When the person presses Deny, the bot is told not to try it again or another way, and for the
rest of that conversation (a thread, else the channel or direct chat) kwnt refuses a call of the
same family from that bot at once, with no card. A family is a shell program and its first
subcommand (`gh pr`, `git push`), or a URL program and its host (`curl` to `api.github.com`); a
file and whether it's read or written; a page's host; an MCP server's tool. Other built-in tools
keep asking. The bot hears `DECLINED_BEFORE_TEXT` and the step shows as declined. It lasts until
the person writes in that conversation again, and only in memory: a restart, another conversation
or another bot asks as before. An unanswered card, a card its turn dropped, and kwnt's own refusals
don't count, and a late Allow on an earlier card still runs that call (`src/mcp/declined.rs`).
A Deny with a reason (the person says why on the card) isn't remembered: the bot hears the reason,
may try the other way it points to, and that call gets its own card (29o).

## Tests

`cargo test --test smart_approvals_test --test approvals_off_test --test approvals_passwords_test --test payment_floor_test --test home_locks_always_ask_test --test mcp_media_test`
and the classifier tables in `src/mcp/shell_risk.rs` (`cargo test --lib shell_risk`); a no that
stays a no: `cargo test --lib declined`.
