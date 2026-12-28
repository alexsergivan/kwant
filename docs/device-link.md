# Servers shared from a Mac

The Mac app can share MCP servers that run on that Mac with the kwant server it is signed in to. The
Mac connects out to the server, so nothing on the Mac has to be reachable from outside.

This is the contract between the two: the link, the list of shared servers, the calls and the person's routes.
Both sides are built from the same definitions, `src/device_link/proto.rs`.

The Mac app's side is described under [On the Mac](#on-the-mac).

## Linking

`GET /api/device-link/ws`, upgraded to a WebSocket, subprotocol `kwant-device-link.1`. The Mac sends the
cookie of its own sign-in. Checked in this order, before the upgrade:

| Answer | `code` | When |
|---|---|---|
| `403` | `origin` | The request has an `Origin` header. Every web page sends one; the Mac app doesn't. |
| `401` | `session_required` | No cookie of a live sign-in. The API token isn't enough, as a header or in the cookie, and neither is being on the same computer: there would be no sign-in to end later. |
| `403` | `https_required` | Plain HTTP, unless it comes from the server's own computer. `X-Forwarded-Proto` counts, as for the sign-in cookie. |
| `429` | `too_many_tries` | More than 30 tries in a minute with one sign-in. |
| `429` | `too_many_links` | 20 Macs are linked already. |

A bot's token gets `403` on every route here, like on the other person-only routes.

The device id is a random id the Mac makes once for each server. It says which Mac this is and proves
nothing; the sign-in does that. After `hello` the server checks the sign-in once more, so a sign-out at
that very moment leaves no link behind.

## Messages

One JSON object per text message, its type in `t`. Unknown types and fields are ignored, so either side can
be newer. No message carries a shared server's command, arguments, environment, URL or path. A Mac that sent
them anyway would leave no trace: only the fields below are kept.

Order: `hello`, `welcome`, `shares`, `shares_ok`, then anything.

### Mac to server

| `t` | Fields | Meaning |
|---|---|---|
| `hello` | `v`, `device_id`, `label`, `app_version?`, `features?` | The first message, within 10 seconds. `label` is the Mac's name. |
| `shares` | `rev`, `shares`, `more?` | The whole list, at the start and after any change. What is missing is no longer shared. Above 256 KiB it goes one share per message, with the same `rev` and `more: true` on all but the last. |
| `working` | `id` | Every 10 seconds for each running call. |
| `result` | `id`, `result` or `error: {code, message}` | `result` is the MCP `tools/call` result. |
| `part` | `id`, `seq`, `last`, `data` | A result above 256 KiB: pieces of its JSON text, 128 KiB each, in order. |

A share:

| Field | |
|---|---|
| `share_id` | A random id made when the person first shares the server. The same across restarts. |
| `name` | The name on the Mac. |
| `space_id?` | The space that gets it; without it, the server's first. Only read for a new share. |
| `state` | `ready`, `starting` or `failed`. |
| `problem?` | One plain sentence, without a command line or a program's output. |
| `fingerprint` | An HMAC over how the server is started, with a key that stays on the Mac. It tells that the program changed, not what it is. |
| `server_info` | `name`, `version` and `title` from the MCP `initialize` answer. |
| `tools` | `tools/list` entries; `name`, `description`, `inputSchema` and `annotations` are kept. |

### Server to Mac

| `t` | Fields | Meaning |
|---|---|---|
| `welcome` | `v`, `link_id`, `server_version`, `known`, `spaces: [{id, name}]`, `limits`, `features` | The answer to `hello`. |
| `shares_ok` | `rev`, `shares: [{share_id, server_id?, name?, space_id?, refused?}]` | What became of each share, with its name here. |
| `unshare` | `share_id` | The person removed it here: switch it off on the Mac too. |
| `call` | `id`, `share_id`, `tool`, `arguments`, `timeout_secs`, `bot`, `avatar?` | Run this tool. `bot` is the bot's name. |
| `cancel` | `id`, `reason` | Stop waiting for this call. |

- `known: false` to a Mac that was linked before means it was signed out or removed while it was away. It
  switches everything off for this server and sends an empty list.
- `refused` is why a share wasn't taken: `removed` (the person deleted it here; sharing it again needs a new
  `share_id`), `too_many`, `too_many_tools`, `tools_too_big`, `space` (no such space) or `invalid`.
- `error.code` of a call: `not_shared`, `not_running`, `timeout`, `busy`, `too_large`, `cancelled`, `failed`.

### Close codes

| Code | Why | The Mac |
|---|---|---|
| `4400` | It broke the protocol: a binary message, a wrong shape, a message that is too long, no `hello` | stops |
| `4401` | Signed out, or the sign-in ran out | stops and switches everything off for this server |
| `4409` | A newer link of the same Mac took over | stops |
| `4410` | The person removed this Mac | stops and switches everything off for this server; stays signed in |
| `4426` | Its version is too old | stops |
| other | The server restarts, the network broke, or something failed (`1011`) | tries again |

### Limits

| | |
|---|---|
| One message | 1 MiB |
| Shared servers per Mac | 32 |
| Tools per server, and their JSON | 256, 512 KiB |
| Ping, from both sides | every 20 seconds |
| Nothing heard | after 45 seconds the link is closed and the Mac is offline |
| The sign-in behind a link | checked again every minute |

`welcome.limits` has the numbers the Mac keeps to.

### Limits for calls

| | |
|---|---|
| Calls at once, per Mac and per shared server | 8, 4; one more waits up to 10 seconds for a place, then fails |
| Arguments | 900 KiB |
| One result | 32 MiB |
| Unfinished results in parts, per Mac and in all | 64 MiB, 128 MiB; over that the newest one is stopped |

## How a call runs

1. A bot of the server's space gets the tools the Mac last sent, also while the Mac is offline, so a call can
   say so. Customers' chats don't get them, a dry run doesn't call them, and a bot can have the server off.
2. If the Mac isn't there, or the server isn't running on it, the call fails at once and nobody is asked. A Mac
   that left less than a minute ago gets 5 seconds to come back first.
3. The person is asked, unless the server follows the bot's own setting. "Allow once" is for this one call, and
   an answer is for the program its card was about. See [approvals.md](approvals.md).
4. `call` is sent once, and only to the program the answer was about. The Mac keeps the clock for the tool,
   `timeout_secs` (60 unless the person changes it), and answers `timeout` when it runs out. While it works it
   sends `working`.
5. The call ends with its result, or when the link ends, when nothing was heard of it for 45 seconds, after 30
   minutes, when the bot's turn ends or is stopped, or when the server is given to another space. From the 45
   seconds on, the Mac gets `cancel`.

A call is never sent a second time and never kept for later. After a call was sent and the link ended, nobody knows
how far it got, and the bot is told so.

What the bot reads when there is no result, for the server "notes" on "Studio Mac":

| `outcome` | Text |
|---|---|
| `offline` | Studio Mac is offline, so notes can't be used right now. It didn't run. Ask them to open kwant on that Mac. |
| `off` | notes is no longer shared from Studio Mac. It didn't run. |
| `not_running` | notes isn't running on Studio Mac. It didn't run. |
| `busy` | Studio Mac is busy with other steps. It didn't run. Try again in a moment. |
| `input_too_large` | This step's input is too large to send to Studio Mac (over 900 KB). It didn't run. |
| `lost` | The connection to Studio Mac was lost during this step. It may or may not have finished. Check before trying again. |
| `timeout` | notes on Studio Mac didn't answer within 60 seconds. It may still have done it. |
| `stopped` | This step was stopped on Studio Mac. It may have done part of its work. |
| `too_large` | notes on Studio Mac finished this step, but its result is too large to send. Ask for less at once. |
| `failed` | notes on Studio Mac couldn't finish this step: *what the Mac said* |

The person gets one line per Mac and turn in the chat for `offline`, `off`, `not_running`, `lost` and `timeout`
(`meta.kind: "tool_failure"`, `meta.device: {id, server_id, why, line_back}`). When the server can be used again, the
line says so, except for `timeout`. No chat carries on by itself.

## What is saved

A shared server is a row in `mcp_servers` with transport `device`. It has a name, a switch and a time limit;
how it starts stays on the Mac. Its tools and the Mac it comes from are in tables of their own.

- **Name:** made to fit the rules for server names. If the space has that name already, `_mac`, `_mac2` and
  so on is added.
- **Its space.** A share stays in the space it was given to. If that space is archived or gone, the share is
  refused with `space` and doesn't move to other bots; once the space is gone, switching the share off and on
  again on the Mac makes it a new choice.
- **Asks first.** A new share is there for every bot of its space and starts with `approval: "ask"`. Switching
  it off on the Mac, another program behind it or another space puts it back to `ask` and takes back every
  "Always allow" for its tools. Which bots it is switched off for is kept.
- **Signing the Mac out** closes the link at once and deletes the Mac, its shared servers and what was allowed
  for them. That holds for signing out on the Mac, signing it out from another device and a sign-in that runs
  out, and also when the Mac is offline.
- Whether a Mac is connected is only known in memory. After a restart every Mac is offline until it links again.
- Moving a space to another kwant leaves shared servers behind.

## Routes

All of them are for the person only.

### `GET /api/device-link/devices`
`200` with every linked Mac:

```json
[{ "id": "0b5e…", "label": "Studio Mac", "online": true, "last_seen": "2026-12-27T10:00:00Z",
   "shares": [{ "server_id": "6f1c…", "name": "notes", "state": "ready", "problem": null,
                "shared": true, "approval": "ask", "tool_count": 12 }] }]
```

`state` is what the Mac says (`ready`, `starting`, `failed`), `stopped` when it is switched off there, or
`offline` when the Mac isn't connected. `label` is empty when the Mac sent no readable name.

### `DELETE /api/device-link/devices/:id`
Forgets a Mac and everything it shared, and closes its link. It stays signed in. `200` →
`{"status": "removed"}`, `404`.

### `PUT /api/device-link/shares/:server_id`
`{"approval": "ask" | "bot", "space_id": "…"}`, one or both. `bot` means the bot's own approval setting
decides. Another space sets the server back to `ask` first and stops its running calls. `200` →
`{server_id, name, space_id, approval}`, `400`, `404`.

### `GET /api/device-link/calls?server_id=`
The last 100 calls of a shared server, or of all of them: `{id, at, device_id, server_name, tool, kwant_id,
turn_id, outcome, ms, bytes}`. `outcome` is `ok`, `error` (the tool's own) or one of the words above. Never arguments or results, and the
server's log has none either.

### Changes
`device_link_changed` `{device_id}` on `GET /api/events` when a Mac comes, goes or shares something else.
Fetch the list again.

The ordinary MCP routes also work on a shared server, within limits: see [mcp-api.md](mcp-api.md).

## On the Mac

The code is in `apps/mac/src/share/`. Sharing is offered by the Mac app only: a row per signed-in server in
the menu bar menu, "Share with <host>…".

- **Nothing is shared** until a switch in that window is turned on. The window lists the stdio servers in the
  settings of Claude Code, Claude Desktop, Cursor and Codex, and those added by command.
- **Only the app's own two pages** (the window and the strip) can turn anything on, off or back on. A server's
  pages have no command for it, and which server a window is about comes from the window, not from its page.
- **The command is copied** each time it is switched on in that window, as the window shows it. While it is on,
  a later change in a config file is shown, and used only after "Use the new one". The values of its environment
  variables are copied too, into a file only the person can read. None of this is ever sent.
- **Shared programs** run with the person's `PATH`, in their home folder, without the app's own environment or
  sign-in, each in its own process group. They end when the app quits. After a crash the next start ends what
  was left, and only a process whose pid, start time and command all match what was written down.
- **Every call is checked on the Mac**: a share that is off, stopped or unknown answers `not_shared`.
- **While a call runs** a strip under the menu bar names the server and what it uses. Stop takes it out of the
  list and cancels its calls.
- **Signing out or removing a server** ends its sharing at once, also without a network.
- **The Mac's own log** (`mac-share.log`) has one line per call: time, server, bot, the shared server's name,
  tool, outcome, duration and the call's id. Never arguments, results or command lines.
