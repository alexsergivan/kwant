# Live activity and human steps: API

Backend for two UI features on branch `live-activity` (the third, Connections, is in
[connections.md](connections.md)):

1. **Live activity**: what a bot is doing while it works (thinking, each tool it runs, waits for
   approval or for the person), streamed over SSE and kept on the reply after a reload.
2. **Human step**: a bot (or kwnt itself, on a CAPTCHA) asks the person to do one step in the
   bot browser (sign in, solve a CAPTCHA, something else), then waits for Done or Skip.

All events arrive on the existing SSE stream as `{ "type": ..., "data": ... }`. Turn events are
*scoped*: `turn_id`, `kwant_id`, `context_id` and (in threads) `thread_id` sit next to `type`.

## 1. Live activity

### SSE `activity` (scoped)

Sent every time a step starts or changes. Replace the step with the same `data.step.id` in the
turn's list (keyed by `turn_id`); append it if it's new.

```json
{
  "type": "activity",
  "turn_id": "…", "kwant_id": "…", "context_id": "…", "thread_id": "…",
  "data": {
    "step": {
      "id": "s3",
      "kind": "tool",
      "status": "failed",
      "title": "Running `cargo test`",
      "tool": "Bash",
      "detail": "exit code 101",
      "started_at": "2026-10-22T10:00:01.120Z",
      "ended_at": "2026-10-22T10:00:09.480Z",
      "duration_ms": 8360
    }
  }
}
```

| field | meaning |
|---|---|
| `id` | `s1`, `s2`, … in start order, unique within the turn |
| `kind` | `thinking`, `tool`, `approval`, `human_step`, `note` |
| `status` | `running` (thinking/tool), `waiting` (approval/human_step), `ok`, `failed`, `done`, `declined`, `stopped` (the turn ended while it was open, or an approval timed out). A `tool` step the person said no to on its card ends `declined` with the detail "You said no; nothing ran" (0.9.24; before, `failed` with "The user denied this tool call.") |
| `title` | short, human, already redacted: "Running `cargo test`", "Opening github.com", "Reading …/src/main.rs", "Searching the web for “rust sse”", "Using tool (github)", "Waiting for your approval: Running `rm -rf build`", "Waiting for you: Log in to GitHub" |
| `tool` | optional. The raw tool name (`Bash`, `mcp__github__create_issue`, `command_execution`) |
| `detail` | optional. The full command or address, or why the tool failed (redacted, ≤500 chars) |
| `text` | optional. The thinking step's whole text, set once the step ends |
| `ref_id` | optional. For `approval` it is the approval ticket, and for `human_step` it is the human-step id. Use it to link to the card |
| `started_at`, `ended_at` | RFC 3339 with milliseconds. `ended_at` is missing while the step is open |
| `duration_ms` | set once the step ends |
| `page_title` | optional (0.9.8). On a `tool` step whose tool opens a page in the bot's browser (`browser_open`, `browser_navigate`, `navigate`, `open_url`, under any `mcp__<server>__` prefix), once it ends `ok`: the title of the page it landed on, redacted, ≤160 chars. Missing when the page had no title, and on replies saved before 0.9.8 |

**Thinking text streams live** as the existing `ThinkingDelta` event (`data` is a string chunk,
scoped to the turn). The `activity` step of kind `thinking` only marks start (`running`) and end
(`ok`, with `text`). While it's running, show the `ThinkingDelta` text under it.

A `note` step (status `ok`) explains a limit. It is the first step of a turn on an API engine:
"This AI shares its thinking only when it returns it; otherwise you'll see what it says between
steps and each tool it runs." Show it as a muted line, not an error.

### After a reload: `meta.activity` on the reply

The saved bot reply (message `meta`, a JSON string in the message row) gets:

```json
{ "activity": { "steps": [ <step>, … ], "dropped": 12 } }
```

`dropped` appears only when steps past the cap were left out. The caps are 200 steps per reply and
16,000 thinking characters per reply (the rest is cut with "…"). Titles are cut at 160 characters
and details at 500. Steps still open when the turn ended are saved as `stopped`.

### Loading mid-turn: `activity` on `GET /api/turns`

A turn that is still running has no saved reply yet. `GET /api/turns` lists each running turn with
its steps so far under `activity`, in the same shape (`{ "steps": [ <step>, … ] }`). Queued turns
and turns with no steps yet have no `activity`. Clients seed their live steps from it on load and
on every reconnect, so the working line shows the open step instead of "getting started". Steps
here never carry `text`: thinking text that streamed before the load is not included (a running
thinking step's text isn't redacted until the step ends), and the thinking step's title still
shows. Thinking that streams after the load arrives as `ThinkingDelta` as usual.

### Redaction

Titles, details and thinking text pass through redaction before they leave the server. That
includes the live stream: each `ThinkingDelta` chunk, every string in a `ToolCallPending`'s `args`
and in a `ToolCallCompleted`'s `result` is masked before it is broadcast, and an `args`/`result`
field named like a credential (`api_key`, `password`, `token`, …) loses its value whole, whatever
its type: a string, a number, an object or a list becomes `"[redacted]"` (`true` and `null` stay).
A plural name (`tokens`, `passwords`) loses its value when it holds any text, so counts such as
`"max_tokens": 100` stay readable, as does `"key": "Enter"`. Reply text (`TextDelta`) is not
touched.

So that a secret split across two `ThinkingDelta` chunks is matched whole, each chunk goes out
without its last two words; they are joined to the next chunk and redacted with it. Once a turn has
used up its steps, no thinking step is open and a chunk is a status line that replaces the one
before: then whole lines go out, or up to 256 characters of a longer one, and an empty line waits for
the text behind it. A credential whose value
has not fully arrived is held with it: `password:` or `password =` until the next word,
`Authorization: Basic` / `Bearer` until the credential after it, a bare `Bearer` before a word that
is not all lowercase, and a quoted value (`password = "two words"`) until its closing quote, and a
cookie until the line ends. At most 256 characters are held: of a longer value the middle is
dropped, because it is hidden anyway. A credential word in prose ("the password field is empty",
"Bearer tokens expire") is held no longer than any other word. By design, a bare `Bearer` before an
all-lowercase word (`Bearer abcdefghij`) is not held, so that word shows live. The saved text treats
it as prose too and leaves it unmasked, so the two match; `Authorization: Bearer` masks any word.
This keeps prose such as "Bearer tokens expire" or "bearer of bad news" from stalling the stream.
Held text is per turn (and per delegated turn), and it is all sent, redacted,
before the thinking step ends: on the next reply text or tool call, an approval or human step, and
when the turn finishes, fails or is cancelled. Chunks therefore split at spaces, a word or two
behind the model. The thinking text saved on the reply is redacted again as a whole when the step
ends. Masked:

- the turn's MCP secret values are masked as `********`
- `key=value` / `"key": "value"` credentials (password, token, secret, api_key, …)
- `Bearer …` headers
- passwords inside URLs
- Slack and AWS keys
- whole words that look like provider keys: `sk-…`, `xai-…`, `ghp_…`/`gho_…`/`ghu_…`/`ghs_…`/`ghr_…`, `github_pat_…`, `glpat-…`, `AIza…`, `hf_…`, `npm_…`

### The bot's plan: `plan` (work transparency slice 1)

When the engine has its own plan tool and uses it, kwnt keeps the bot's to-do list and sends it
next to the step: Claude's `TodoWrite`, Codex's `update_plan` and its `todo_list` item. Engines
without a plan tool (grok, the API engines) send no `plan` at all. The full contract, with
examples, is `s1-contract.md` / `s1-fixture.json` (work-transparency folder); in short:

- live: `data.plan` on an `activity` event, **only on the event where the plan changed** (the plan
  tool's own step). It is the whole plan; replace the turn's plan with it. A re-sent identical list
  sends nothing.
- after a reload: `meta.activity.plan`; mid-turn: `activity.plan` on `GET /api/turns`. Missing
  means the bot's plan tool sent no list this turn.

```json
{ "v": 1, "source": "todowrite", "scope": { "kind": "thread", "id": "…" },
  "updated_at": "2026-12-19T12:00:00.000Z", "total": 3, "done": 1, "current": "p2", "truncated": 0,
  "items": [ { "id": "p1", "n": 1, "text": "Read the brief", "status": "completed", "updated_at": "…" },
             { "id": "p2", "n": 2, "text": "Write the table", "active_text": "Writing the table",
               "status": "in_progress", "updated_at": "…" } ] }
```

- `items` follow the bot's latest order, then the dropped ones. `status` is `pending`,
  `in_progress`, `completed` or `dropped` (an item the bot took off its list; kept, never deleted).
  `total` and `done` leave dropped items out; `current` is the first `in_progress` item's id, or
  `null` (Codex's `todo_list` only says done or not).
- ids (`p1`, `p2`, …) are stable for the same text (case and spacing aside) in this bot's thread,
  or its chat when there is no thread, across turns: a re-sent or reordered list keeps its ids and
  ticks. They are saved in the `bot_plan_items` table, which exports and space moves leave behind.
- titles only: each text goes through the redaction above, home folders become `~`, it is put on
  one line and cut at 160 characters with "…". At most 50 items; `truncated` counts the rest of an
  over-long list. Only the turn's own plan tool counts, never a delegated turn's.
- a client that doesn't know `plan` ignores it: older frontends read only `data.step` and
  `meta.activity.steps` / `dropped`.
- Codex: each changed `todo_list` arrives as its own "Updating the plan" step (`<item id>`, then
  `<item id>#1`, …), like each Claude `TodoWrite`.
- Claude Code 2.1 (print mode) has no `TodoWrite`; kwnt starts it with
  `CLAUDE_CODE_ENABLE_TODO_TOOLS=1` (not on a no-tools or customer turn), which gives it the task
  tools instead: `TaskCreate {subject, description, activeForm?}`, `TaskUpdate {taskId, status?,
  subject?, activeForm?}`, `TaskList {}` and `TaskGet {taskId}`. They need no approval, stay
  allowed while a plan is locked, and fold into the same plan with `source` `task_tools`: one
  task per call (a create adds it, an update ticks or renames it, `deleted` drops it), and only
  `TaskList`, the whole list, drops what it leaves out. Each turn is a new Claude session whose
  task list starts empty, so the turn's first task call drops what earlier turns left live (ids
  stay; a task with the same title gets its old id back). A task past the 50-item cap counts once
  in `truncated`. Claude's ids are read from its
  `tool_use_result` (or the result text); the `description` is never read. Unused, the tools add
  about 26 prompt tokens per model call (they are deferred: names only until the bot loads them).
- A Claude helper's (sub-agent's) plan calls are not the bot's plan: their lines carry
  `parent_tool_use_id`, and they go out with no input, so a helper's `TodoWrite` never replaces
  the plan and its task calls never change it. A helper's task still lands in Claude's shared
  task list, so it shows once the bot itself calls `TaskList`.

### Per-engine coverage

| engine | thinking | tool steps | approvals |
|---|---|---|---|
| claude (CLI) | yes. Streamed `thinking_delta` blocks (or whole `thinking` blocks), when the model thinks | yes, from `tool_use` / `tool_result`. Failures carry the error text | yes |
| codex (CLI) | yes, from reasoning summaries (`codex exec --json` `reasoning` items) | yes: commands (with exit code), file changes, MCP calls, web searches, plan updates | yes (kwnt MCP tools) |
| grok (CLI) | yes, from `thought` stream events | yes, from `tool_call` / `tool_call_update` (failed status carries the error) | yes (kwnt MCP tools) |
| API engines (anthropic_api, openai_api, xai_api, ollama, custom_api) | **when the model returns it**, in full: OpenAI-style `reasoning_content` / `reasoning` (DeepSeek, xAI, Ollama, OpenRouter, vLLM…) and Anthropic `thinking` blocks, streamed (`thinking_delta`, `delta.reasoning_content`) or whole per reply. Redacted thinking is skipped. Turns get the `note` step first. The text the model writes before a tool call also arrives as `ThinkingDelta` | yes | yes |

kwnt doesn't switch on Anthropic extended thinking for API accounts itself (it costs tokens and
changes replies), so Anthropic API turns show thinking only for models that think by default.

## 2. Human step

### The agent tool

`request_human_step` on the agents' own MCP server (offered in chat turns that have a bot
browser):

```json
{ "reason": "Log in to GitHub so I can open the PR", "kind": "sign_in", "url": "https://github.com/login" }
```

`kind` is one of `sign_in`, `captcha`, `two_factor` (a one-time code, an authenticator or a
security key) or `other`. `reason` is required and at most 300
characters. `url` is optional, must be http(s), and is stored without user info, query or
fragment.

### Timeouts

- The turn waits **290 seconds** (the 300-second tool-call limit less 10 seconds) for the person to
  answer, unless the turn is stopped first (then the step is `cancelled`).
- If the wait runs out, the step **stays open** and the card stays live; the agent is told to end
  its turn and say what it is waiting for. The bot's browser stays held for the person.
- Open steps **never expire** on their own. When the person answers later, Done or Skip starts a
  **new turn** in the same chat with the outcome (`resumed: "new_turn"`), so the bot carries on
  from where it stopped.
- An open step remembers the **newest job it blocked** (0.12.39, `human_steps.blocked_job`): a later
  turn of the same bot in the same chat whose browser call was refused because of it, or that asked
  for the same sign-in and got this card back. The new turn then carries on with that job, not with
  the one the card was opened for, and is told to check first that it isn't already done. This holds
  however the step closes, except when an old ask gives way to its bot (below): that turn is the
  newest job. A turn under tighter rules (an outside person's message, work kwnt started by itself)
  is never remembered, because the new turn is an ordinary one. Nor is a work-ahead turn: the person
  didn't ask for it, so it never replaces the job they did ask for.
- "Skip" in the UI is `POST /api/human-steps/:id/decline`: the bot is told the person skipped the
  step and continues without it.

**Auto-raise:** when a `browser_open`, `browser_page` or `browser_act` tool lands on a CAPTCHA or
anti-bot wall (`detect_bot_wall`), kwnt raises a `captcha` step itself (`source: "auto"`), waits
the same way, and after Done shows the agent the page again. This also happens when the tool call
itself fails (a click that stalls, is covered or times out because a check slid over the page):
kwnt reads the page and raises the step if it shows a wall. Login pages are **not**
auto-detected. Agents ask for those with the tool.

kwnt also raises the step where no tool call can wait on it. It does not wait; the person's answer
(Done, Skip, solved or timed out) starts a **new turn** in the same chat:

- **The person's link.** When kwnt opens a link from the person's message before the turn starts
  and the page is a wall, the card is up before the bot runs. The bot's prompt says the person was
  asked and tells it to end its turn in one line.
- **The shell browser API.** A bot without kwnt's tools (agent tools off, or the tools didn't
  start) drives the browser with curl, on the address its prompt gives it:
  `/api/sandbox/:id/bot/:kwant_id/chat/:chat_id/` (the bot, and its turn's thread, channel or DM;
  see [bot-browser.md](bot-browser.md#the-shell-apis-addresses)). `POST /navigate`, `GET /page`
  and `POST /act` there raise the step in the chat of that bot's turn in that thread, even when
  other bots, or the same bot in another thread, run newer turns on the same team browser. The
  answer gets `"human_step": "asked"` and a `notice` telling the bot to end its turn. While the
  step is open, `navigate` and `act` answer **409** with the text of `human_steps::held_text`
  ("The browser is waiting on the person: a sign-in for example.com, asked 3 days ago … end your
  turn"). An address that matches no live turn there asks nobody, never another chat.
  - The older address without `/chat/:chat_id` still works and asks in that bot's newest turn on
    the browser.
  - The plain `/api/sandbox/:id/` address is the person's browser panel: a wall met there is asked
    in the newest turn on the browser, and while the step is open it answers **409** with
    `HELD_FOR_PERSON` ("Take control in the browser panel … or press Done or Skip on the card").
  - With no turn on the browser (someone curling it by hand), nobody is asked and the answer keeps
    the plain `blocked` notice.

Every bot's prompt says that a CAPTCHA met by the engine's own web fetch, search or built-in
browser goes to the person too. The bot opens that address in kwnt's browser, where the card comes
up, and never solves, bypasses or routes around the check. A bot with no browser at all is told to
name the page to the person.

**What counts as a wall** (`detect_bot_wall`, plus the in-page probe):

- Google's "unusual traffic" page.
- Cloudflare's "Just a moment", "Attention Required!" and "Checking your browser" pages, including
  Turnstile drawn in a closed shadow root.
- Pages that ask you to verify, confirm or prove you are human or not a robot (curly apostrophes
  included). This covers Amazon's "Enter the characters you see", PerimeterX "Press & Hold",
  DataDome, DuckDuckGo's "bots use DuckDuckGo too" and "solve the CAPTCHA" forms.
- An address whose host or path names a CAPTCHA.
- Widgets from reCAPTCHA, hCaptcha, Turnstile, Arkose, DataDome, GeeTest, PerimeterX and TikTok.

Phrases and addresses count only on a short page (at most 3000 characters of text) or in the
title. An article or a search about CAPTCHAs is not a wall.

While a step is open in a bot browser:

- the bot's browser tools are refused ("The browser is waiting on the person: a sign-in for
  example.com, asked 3 days ago …"); the text names each step's kind, its site and when it was asked,
  never the full address or the reason. The bot's own HTTP browser address answers the same text as a `409`
- unless every step open on that page is an old sign-in ask of the calling bot's own (0.12.39,
  old-sign-in-ask-lets-go): asked at least 30 minutes ago, with no turn waiting on it and nobody in the
  live view of that page. Then the steps close as `resolved_auto` with a `closed_reason` ("Nobody
  pressed Done on the sign-in, and Ben is using its browser again"), the chat gets that line, the call
  runs, and its result tells the bot that nobody pressed Done, to look at the page first, and to ask
  again only if it still asks for a sign-in. No new turn starts. A CAPTCHA, a sign-in code or any other step never closes this way.
  Neither does any step when the call comes from a work-ahead turn or a turn under tighter rules
  (above): the call is refused and the card stays for the person. A routine's turn is an ordinary one here
- the browser controller is held for the person, so live-view input goes through even without `take_control` (and `take_control` answers `{"type":"control","active":true}`)

The person can use the live view freely.

**Bots never see typed passwords.** The agent's browser tools are `browser_open`, `browser_page`
and `browser_act` (click by ref or text, type, key, scroll); there is no script tool. Page reads use
`innerText` and element labels, which never include the value of an input (only submit and button
labels), and all three tools are refused while the step is open. This covers kwnt's own browser
tools; a CLI engine's own built-in browser or shell is outside it.

A turn that asks again while its step is open gets the same step back, so no second card is
created. Each agent can have at most 5 open steps.

### SSE `human_step_updated` (not scoped; routed to the step's chat)

Sent when a step opens and when it closes.

```json
{ "type": "human_step_updated", "data": { "step": <HumanStep> } }
```

`HumanStep`:

```json
{
  "id": "uuid",
  "kwant_id": "…",
  "channel_id": null,
  "direct_kwant_id": "…",
  "thread_id": null,
  "turn_id": "…",
  "kind": "sign_in",
  "reason": "Log in to GitHub so I can open the PR",
  "url": "https://github.com/login",
  "sandbox_target": "…",
  "source": "bot",
  "status": "open",
  "message_id": "…",
  "created_at": "2026-10-22T10:00:00Z",
  "closed_at": null
}
```

`status` is one of `open`, `done`, `declined` or `cancelled` (the turn was stopped). `source` is
`bot` (the agent asked) or `auto` (kwnt saw a CAPTCHA). `sandbox_target` is the bot-browser id
(team, channel or kwant), which is the same id the live browser panel uses.

`closed_reason` (0.12.7, signin-clears-siblings) is only present on a step kwnt closed itself, and
says why in one line, for example "You signed in for EpisodeLead": the person pressed Done on a
sign-in for the same site in the same bot browser, so this one closed as `done` too. A step the
person closed has no `closed_reason`. Its time is `closed_at`.

### The card message

Opening a step also adds a chat message (`message_added`) from the bot. The first line names the kind: "Sign in needed", "Human check needed",
"Sign-in code needed" (two_factor) or "Your help is needed". Its text is something like:

> Sign in needed: Log in to GitHub so I can open the PR
> https://github.com/login
>
> Do it in the browser panel, then press Done.

Its `meta` holds:

```json
{ "kind": "human_step", "human_step_id": "…", "step_kind": "sign_in", "reason": "…", "url": "…",
  "sandbox_target": "…", "source": "bot", "status": "open" }
```

The card's `meta.status` is updated in place when the step closes. Render it as a card with
**Done** and **Skip** buttons while `status == "open"`, plus "Open browser" (the panel for
`sandbox_target`). When the person answers, a user message `Done` / `Declined` is added with
`meta: {"kind":"human_step_reply","human_step_id":"…","status":"done"}`.

### Notification

The standard `Notify` event and webhook use `kind: "human_step"`. The title is "<Bot> needs you in
the browser". The body is "<Sign in needed | Human check needed | Sign-in code needed | Your help is needed>. Open the
chat, do it in the browser panel, then press Done." The body never includes the reason or URL.

A sign-in ask shows its card but sends no notification, push, webhook or Telegram message when the ask before
it for the same site on the same browser page was let go (old-sign-in-ask-lets-go, above) and the person was
last notified about that site there less than 12 hours ago (0.12.39). After a Done or a Skip the next ask
notifies again. kwnt keeps the time in memory, so a restart can cost one extra notification.

`human_step` was added to `NOTIFY_KINDS`. People who saved a custom notification list must turn it
on, so the settings UI needs a label for it, e.g. "A bot needs you in the browser".

### Live activity

While the step is open, the turn shows an `activity` step with kind `human_step`, status `waiting`,
title "Waiting for you: <reason>" and `ref_id` set to the step id. When the step closes, that
activity step settles as `done`, `declined` or `stopped`.

### Endpoints

| method | path | body | result |
|---|---|---|---|
| GET | `/api/human-steps?status=&context_id=&space=` | | `[HumanStep]`, newest first, at most 100. `context_id` is a channel, thread or direct-chat kwant id. Use `status=open` after a reload |
| GET | `/api/human-steps/:id` | | `{ "step": HumanStep, "waiting": bool }`. `waiting` is true while a live turn waits on it |
| POST | `/api/human-steps/:id/done` | none | `{ "step": HumanStep, "resumed": "turn" \| "new_turn", "closed_siblings": ["id", …] }` |
| POST | `/api/human-steps/:id/decline` | none | same; `closed_siblings` is always `[]` |

Errors:

- `404` when the step is unknown
- `409 {"error":"the step is already done"}` when it is no longer open
- `400` for an unknown `status` in the list query

Done and Skip (`/decline`) hand the browser back to the bot (once no other step is open in it). Then
either the waiting turn continues with the outcome (`resumed: "turn"`), or a new turn starts in
the same chat (`resumed: "new_turn"`).

`closed_siblings` (0.12.7) lists the ids of the other open sign-in steps that Done closed with it:
browser sign-ins in the same bot browser (`sandbox_target`) whose URLs share a site. A site is
the host's registrable domain (`dashboard.rss.com` and `rss.com` are one site), worked out from a
short list of two-part suffixes rather than the full public-suffix list. The list covers country
suffixes (`co.uk`, `com.au`, `co.jp`, `co.za`, …) and shared hosts that give each customer their
own name (`github.io`, `vercel.app`, `netlify.app`, `pages.dev`, `herokuapp.com`, `web.app`,
`firebaseapp.com`), so `a.github.io` and `b.github.io` are two sites. Each closed step gets
`status: "done"` and a `closed_reason`. Its card gets a `human_step_reply` message with that
reason in `meta.closed_reason`, plus `meta.closed_at`, `meta.closed_by_step` and
`meta.closed_by_kwant`. Its bot carries on the same way as after the person's own Done. Every
closed step also sends `human_step_updated`.

### Known limits

- The person-hold on the browser lives in memory. After a kwnt restart an open step still blocks
  the bot's browser tools (that check reads the database), but live-view input needs
  `take_control` again.
- If the browser wasn't running when the step opened, only the database check protects it: bot
  tools are refused, and the person takes control as usual.

## 3. Needs attention: what each item asks, and when it closes (22i)

### `GET /api/away` item fields

Every item in `waiting`, `finished` and `failed` carries:

- `action`: `"retry" | "continue" | "ask_again" | "answer" | "decide" | "browser"`, or `null`
  for finished work (nothing to do but look).
- `dismissable`: `true` for a stop and for a failed or stuck hand-off or routine run.
- `link.thread_kwant_id`: present only when the item's thread belongs to another bot. Open the
  thread under this bot, not the item's `kwant_id`.
- `task_id`: only on a `failed` or `interrupted` hand-off (`kind: "delegation"`) whose board task
  is `failed`. Its Retry is `POST /api/tasks/:task_id/retry`, and `action` is `"retry"` only then.
  Without it (the board is off by default) a failed hand-off has `action: null` and
  `dismissable: true`: the person opens its thread and asks the bot again there, and that bot's
  next finished reply closes the row (`later_reply`), or they dismiss it. There is no
  `/api/waiting/:id/retry`.

### `POST /api/waiting/:id/dismiss` (the person only)

Optional body `{"kind": "<the item's kind>"}`. Clears one item, records why
(`attention_closed`, reason `dismissed`) and sends `waiting_updated`. It resumes nothing itself, but a
team that waited only for that check goes on once its chat has been quiet for 10 minutes, unless the
person pressed Stop there and hasn't written since.

| Status | `code` | When |
|---|---|---|
| 200 | | `{id, kind, status: "closed", already_closed}` (`kind`: `waiting`, `delegation` or `routine_run`) |
| 400 | `bad_kind`, `bad_body` | unknown kind, or a body that isn't JSON |
| 403 | `person_only` | a bot's token |
| 404 | `not_found` | nothing open or closed with that id |
| 409 | `use_question_answer`, `use_approval_decide`, `use_step_decline`, `use_watch_decide` | it has its own answer, which tells the bot |

### SSE `waiting_updated` (routed to the item's chat)

Sent when an item opens and every time one closes, whatever closed it.

```json
{ "type": "waiting_updated", "data": { "item": {
  "id": "…", "kind": "stopped|reply|question|delegation|routine_run",
  "status": "open|closed",
  "reason": null | "later_reply|person_wrote|answered|replaced|resumed|place_gone|dismissed",
  "kwant_id": "…", "channel_id": null, "direct_kwant_id": "…", "thread_id": null } } }
```
