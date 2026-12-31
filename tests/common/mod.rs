//! Shared harness for the batch 2 B/C/D tests: a real kwnt server on a loopback port and a fake
//! claude CLI on PATH. The fake records every invocation (all arguments) and can call the agent's
//! own tools (`kwnt_tools`) over HTTP the way the real CLI does, so a test drives a whole turn:
//!
//! - `CALLTOOL:<tool>:<base64 json args>` in the prompt: call that tool and reply with its text
//!   (the last marker counts, and each marker runs once per kwant instance, so per test: later
//!   turns see it again in history, while another test sending the same marker gets its call).
//!   It calls kwnt's own tools straight away; with `ASKFIRST` in the prompt too it first asks
//!   kwnt's permission prompt (`--permission-prompt-tool`), as claude does, and on a deny replies
//!   `TOOLDENIED[<what kwnt said>]` without calling. `ASKAS:<tool>` too (say `ASKAS:Bash`): the
//!   prompt is asked for that tool, with the marker's arguments as its input, and the call shows
//!   as claude's own `stream-json` tool_use and, on a deny, its error tool_result (kwant's
//!   own tools never get a card in a person's turn; Bash always asks).
//! - `REPLYTAG:<tag>`: reply "answer <tag>" (after any tool call).
//! - `REPLYTEXT:<base64 text>`: reply exactly that text (say, a markdown table), and nothing else.
//! - `REPLYONCE:<base64 text>`: the same, once per marker, so a text with markers of its own drives
//!   the turn that quotes it (a held reply's second go) and isn't repeated from the history.
//! - `REPLYSEQ:<tag>`: reply the test's planned answers in turn: the files `seq-<tag>-1`, `seq-<tag>-2`, …
//!   next to the prompts folder ([`plan_replies`]); the last one repeats.
//! - `QUOTAONCE:<tag>` / `QUOTAALWAYS`: fail with Claude's usage-limit error, once / every time;
//!   it resets in 2 s, or in `QUOTARESET:<secs>`.
//! - `LIMIT5H:<tag>:<hour>`: once per tag, reply with nothing but Claude Code's own wording
//!   "You've hit your 5-hour limit · resets 9pm (UTC)" (for hour 21), unflagged and exit 0, as the
//!   real CLI did on Dec 16 (limit-5-hour-wording).
//! - A no-tools turn (`--tools ""`) first prints claude's init line with no tools; with `TOOLSON`
//!   the line still lists Bash (a CLI that can't turn its own tools off: no-tools-unblocks).
//!   So does an account whose home (`CLAUDE_CONFIG_DIR`) holds a `tools-on` file, for one
//!   account of several only (team-draft-tries-next-account).
//!   With `TOOLCALL` it then calls Bash anyway, even with its tools held down (L4), so no rung
//!   of the no-tools ladder can run the turn ("couldn't run anywhere").
//! - `CAPPED:<tag>` / `CAPALWAYS:<tag>`: end at the model-call cap; the continuation doesn't / does too.
//!   `CAPFAILS:<tag>` / `CAPDIES:<tag>` / `CAPHANGS:<tag>`: the continuation ends with claude's error
//!   result / dies with no result / hangs for 20 s and then dies.
//! - `SLEEPONCE:<tag>:<ms>`: wait that long, printing nothing, before answering; once per tag (a
//!   slow reply, or a stall when it waits past the stall limit).
//! - `HOLDFILE:<path>`: wait until that file exists before answering (30 s at most).
//! - `FAILTURN`: die with no output. `APIERROR:<tag>` / `APIERRORPLAIN:<tag>`: end with "API Error:
//!   500 test stub" as claude's error result / as plain text, once per tag.
//! - `ERRRESULT:<tag>`: end like a provider's 400 mid-turn: claude's result flagged `is_error`
//!   after a model call (`num_turns` 2, so it is no refusal), "API Error: 400 …", exit 0; once per tag.
//! - `FAILSTEP:<tag>` / `BLOCKSTEP:<tag>` / `WAITSTEP:<tag>` in the current request (not the
//!   history): run a Bash tool step that fails, then end on a plan ("I'll retry the render…") / on a
//!   `Blocked:` line / waiting on the person in prose ("If you approve the command, …").
//! - `MCPHOOK:<base64 json>` (`{"server", "tool", "response"}`, [`mcp_hook_marker`]): as claude
//!   does after the bot's MCP tool ran, run each `PostToolUse` hook in `--settings` whose matcher
//!   fits `mcp__<server>__<tool>`, with claude's payload (`tool_response` = `response`) on stdin,
//!   and reply `HOOKS[<n run>] MODELSAW[<what the model reads: the hook's updatedMCPToolOutput, or
//!   the response>]`; once per marker.
//! - `COSTUSD:<dollars>`: the reply's result line reports usage and that `total_cost_usd`.
//! - An account whose home holds a `keeps-sessions` file: write the session files claude leaves
//!   there, and with `blob` (base64) in an `MCPHOOK`, a connected tool's PDF among them.
//! - `STREAMLINES:<base64 text>`: print that text (claude `stream-json` lines: an init line, tool
//!   calls and their results) before the reply; once per marker.
//! - `HANGONCE:<tag>:<ms>`: after any `STREAMLINES`, wait that long before answering; once per tag
//!   (a turn stopped mid-step).
//! - `LATELINES:<base64 text>`: `STREAMLINES`, but after any `HANGONCE` ([`late_lines_marker`]).
//! - `HOLDTURN:<tag>` in the current request (not the history): the turn goes on until the test ends it
//!   ([`end_held`]), as a reply or as a CLI that dies.
//! - `HOLDAFTER:<tag>`: the same, but after any `CALLTOOL`: the bot goes on once it has the tool's answer.
//! - `LATEERROR:<base64 text>`: after any `STREAMLINES` and `HANGONCE`, end with that text as claude's
//!   error result ([`late_error_marker`]); an empty text dies with no result at all.
//!   `LATEERRONCE:<base64 text>`: once per marker ([`late_error_once_marker`]), so a later turn that has it
//!   in its history answers.
//! - `ENDERROR:<base64 text>`: `LATEERROR`, but after any `CALLTOOL`, in place of the reply
//!   ([`end_error_marker`]).
//!
//! Each "once" above is once per kwant instance (the test's own `setup()`), never shared with
//! another test in the binary. `REPLYSEQ`'s planned answers stay one set per binary: the test
//! writes them before its kwant starts, so give each test its own tag.
//!
//! It changes PATH for the whole test binary: once, and the same for every test in it, so the files
//! in `tests/it/` share it.
#![allow(dead_code)]

mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker, config::Config, db::Database, router::LayaRouter, server::create_router,
    server::AppState, tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import base64, json, os, re, sys, time, urllib.request
args = sys.argv[1:]
if args and args[0] == "auth":
    print('{"loggedIn":true}'); sys.exit(0)
prompt = args[-1] if args else ""
out_dir = os.environ["KWNT_TEST_PROMPTS"]
with open(os.path.join(out_dir, "%d-%d" % (os.getpid(), time.time_ns())), "w") as f:
    f.write("\n".join(args))
# The once-flags below (called-, hooked-, …) are kept per kwant instance, so two tests that send
# the same marker don't race: in a folder named for the instance's data folder (the one holding
# kwnt.db, which every turn's working folder sits in). A turn run anywhere else keeps them next to
# the prompts folder, one per test binary, as before.
def once_dir():
    import hashlib
    d = os.getcwd()
    while not os.path.exists(os.path.join(d, "kwnt.db")):
        if os.path.dirname(d) == d:
            return os.path.dirname(out_dir)
        d = os.path.dirname(d)
    f = os.path.join(os.path.dirname(out_dir), "once-" + hashlib.sha1(os.path.realpath(d).encode()).hexdigest()[:16])
    os.makedirs(f, exist_ok=True)
    return f
flags = once_dir()
# A home (CLAUDE_CONFIG_DIR) that holds a keeps-sessions file: leave what claude leaves there, the
# chat, the tool output folder and the plan, all named after the session, and note the id in
# `sessions-written`. With --no-session-persistence claude 2.1.358 writes no chat and puts tool
# output under an id it tells nobody.
sess_home = os.environ.get("CLAUDE_CONFIG_DIR")
sess = None
if sess_home and os.path.exists(os.path.join(sess_home, "keeps-sessions")):
    import uuid
    sid = args[args.index("--session-id") + 1] if "--session-id" in args else str(uuid.uuid4())
    project = os.path.join(sess_home, "projects", re.sub("[^A-Za-z0-9]", "-", os.getcwd()))
    unkept = "--no-session-persistence" in args
    sess = {"id": sid, "transcript": os.path.join(project, sid + ".jsonl"),
        "results": os.path.join(project, str(uuid.uuid4()) if unkept else sid, "tool-results")}
    plan = os.path.join(sess_home, "tasks", sid)
    os.makedirs(sess["results"]); os.makedirs(plan)
    for path in [os.path.join(sess["results"], "long.txt"), os.path.join(plan, "1.json")] + ([] if unkept else [sess["transcript"]]):
        with open(path, "w") as f:
            f.write(prompt)
    with open(os.path.join(sess_home, "sessions-written"), "a") as f:
        f.write(sid + "\n")
# FAILTURN: the CLI dies with no output (exit 3), so the turn fails
if "FAILTURN" in prompt:
    sys.exit(3)
# APIERROR:<tag>: the API call fails, and claude ends with the error as its result (exit 1);
# APIERRORPLAIN:<tag>: the same error as plain text, not JSON. Once per tag (later turns see it
# in history).
ae = re.findall(r"APIERROR(PLAIN)?:([A-Za-z0-9_]+)", prompt)
ae_flag = ae and os.path.join(flags, "apierror-" + ae[-1][1])
if ae and not os.path.exists(ae_flag):
    open(ae_flag, "w").close()
    if ae[-1][0]:
        print("API Error: 500 test stub"); sys.exit(1)
    print(json.dumps({"type": "result", "subtype": "success", "is_error": True, "num_turns": 1,
        "result": "API Error: 500 test stub"}))
    sys.exit(1)
# ERRRESULT:<tag>: a provider's 400 after a model call: claude flags its result is_error and
# exits 0 (num_turns 2, so kwnt reads it as the turn's error, not a refusal). Once per tag.
er = re.findall(r"ERRRESULT:([A-Za-z0-9_]+)", prompt)
er_flag = er and os.path.join(flags, "errresult-" + er[-1])
if er and not os.path.exists(er_flag):
    open(er_flag, "w").close()
    print(json.dumps({"type": "result", "subtype": "success", "is_error": True, "num_turns": 2,
        "result": "API Error: 400 invalid_request_error: messages.1: tool_use ids must be unique"}))
    sys.exit(0)
# SLEEPONCE:<tag>:<ms>: wait silently that long first, once per tag
so = re.findall(r"SLEEPONCE:([A-Za-z0-9_]+):([0-9]+)", prompt)
so_flag = so and os.path.join(flags, "slept-" + so[-1][0])
if so and not os.path.exists(so_flag):
    open(so_flag, "w").close()
    time.sleep(int(so[-1][1]) / 1000.0)
# HOLDFILE:<path>: wait until the test makes that file
for path in re.findall(r"HOLDFILE:(\S+)", prompt):
    for _ in range(300):
        if os.path.exists(path):
            break
        time.sleep(0.1)
# A no-tools turn (--tools ""): say so first, like claude's init line, or kwnt stops the run.
# TOOLSON: the init line still lists Bash, like a CLI that can't turn its own tools off; so does
# an account whose home holds a tools-on file (that account only)
if "--tools" in args:
    home = os.environ.get("CLAUDE_CONFIG_DIR")
    tools_on = "TOOLSON" in prompt or bool(home and os.path.exists(os.path.join(home, "tools-on")))
    print(json.dumps({"type": "system", "subtype": "init", "tools": ["Bash"] if tools_on else [],
        "mcp_servers": [], "skills": [], "slash_commands": []}))
    # TOOLCALL: it calls a tool anyway, held run (L4) or not, so kwnt stops every rung
    if "TOOLCALL" in prompt:
        print(json.dumps({"type": "assistant", "message": {"id": "msg_toolcall", "content": [
            {"type": "tool_use", "id": "toolu_toolcall", "name": "Bash", "input": {"command": "ls"}}]}}))
        print(json.dumps({"type": "result", "is_error": False, "num_turns": 2, "result": "done"}))
        sys.exit(0)
# QUOTAONCE:<tag>: the first call answers with Claude's usage-limit error (resets in 2 s);
# QUOTAALWAYS: every call does. QUOTARESET:<secs> sets a later reset.
reset = int((re.findall(r"QUOTARESET:([0-9]+)", prompt) or ["2"])[-1])
q = re.findall(r"QUOTAONCE:([A-Za-z0-9_]+)", prompt)
flag = q and os.path.join(flags, "quota-" + q[-1])
if "QUOTAALWAYS" in prompt or (flag and not os.path.exists(flag)):
    if flag:
        open(flag, "w").close()
    print(json.dumps({"type": "result", "is_error": True, "num_turns": 1,
        "result": "Claude AI usage limit reached|%d" % (int(time.time()) + reset)}))
    sys.exit(1)
# LIMIT5H:<tag>:<hour>: once per tag, the whole reply is Claude Code's 5-hour limit line, not
# flagged as an error (exit 0), resetting at <hour>:00 UTC
l5 = re.findall(r"LIMIT5H:([A-Za-z0-9_]+):([0-9]+)", prompt)
l5_flag = l5 and os.path.join(flags, "limit5h-" + l5[-1][0])
if l5 and not os.path.exists(l5_flag):
    open(l5_flag, "w").close()
    h = int(l5[-1][1]) % 24
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "num_turns": 1,
        "result": "You've hit your 5-hour limit \u00b7 resets %d%s (UTC)" % (h % 12 or 12, "am" if h < 12 else "pm")}))
    sys.exit(0)
# CAPPED:<tag>: end like an API turn that ran out of model calls; the automatic continuation
# answers "continued <tag>" (CAPALWAYS: and runs out again; CAPFAILS: ends with claude's error result;
# CAPDIES: just dies; CAPHANGS: hangs, then dies)
cap = re.findall(r"CAP(?:PED|ALWAYS|FAILS|DIES|HANGS):([A-Za-z0-9_]+)", prompt)
if cap and "CAPFAILS" in prompt and "[kwnt: your last turn stopped at the limit" in prompt:
    print(json.dumps({"type": "result", "is_error": True, "num_turns": 1, "result": "API Error: the model stopped early"}))
    sys.exit(1)
if cap and ("CAPDIES" in prompt or "CAPHANGS" in prompt) and "[kwnt: your last turn stopped at the limit" in prompt:
    time.sleep(20 if "CAPHANGS" in prompt else 0)
    sys.exit(1)
if cap:
    note = "\n\n(Stopped: reached the limit of 25 model calls for MCP tools this turn.)"
    if "[kwnt: your last turn stopped at the limit" in prompt:
        text = "continued " + cap[-1] + (note if "CAPALWAYS" in prompt else "")
    else:
        text = "partial " + cap[-1] + note
    print(json.dumps({"type": "result", "is_error": False, "num_turns": 1, "result": text}))
    sys.exit(0)
# FAILSTEP:<tag> / BLOCKSTEP:<tag> / WAITSTEP:<tag> in the current request: a Bash step that fails,
# then a reply that ends on a plan / on a Blocked: line / waiting on the person in prose
req = prompt.rsplit("Current User Request:\n", 1)[-1]
fs = re.findall(r"(FAIL|BLOCK|WAIT)STEP:([A-Za-z0-9_]+)", req)
if fs:
    kind, tag = fs[-1]
    tid = "toolu_" + tag
    print(json.dumps({"type": "assistant", "message": {"id": "msg_" + tag, "content": [
        {"type": "tool_use", "id": tid, "name": "Bash", "input": {"command": "render.sh", "description": "render the intro"}}]}}))
    print(json.dumps({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": tid, "is_error": True, "content": "Permission to use Bash has been denied."}]}}))
    end = {"FAIL": "I'll retry the render with a smaller size next.",
        "BLOCK": "Blocked: terminal commands are off for this bot. Allow Terminal for this team, then say continue.",
        "WAIT": "If you approve the command, I'll run the render right away."}[kind]
    print(json.dumps({"type": "result", "is_error": False, "num_turns": 2,
        "result": "The render command was refused (" + tag + ").\n\n" + end}))
    sys.exit(0)
# STREAMLINES:<base64>: print those stream-json lines first (tool calls and results), once per marker
sl = re.findall(r"STREAMLINES:([A-Za-z0-9+/=]+)", prompt)
if sl:
    import hashlib
    sl_flag = os.path.join(flags, "streamed-" + hashlib.sha1(sl[-1].encode()).hexdigest())
    if not os.path.exists(sl_flag):
        open(sl_flag, "w").close()
        sys.stdout.write(base64.b64decode(sl[-1]).decode())
        sys.stdout.flush()
# HANGONCE:<tag>:<ms>: after any stream lines, wait that long before answering, once per tag (a
# turn stopped mid-step: its steps are already out, the reply isn't)
ho = re.findall(r"HANGONCE:([A-Za-z0-9_]+):([0-9]+)", prompt)
ho_flag = ho and os.path.join(flags, "hung-" + ho[-1][0])
if ho and not os.path.exists(ho_flag):
    open(ho_flag, "w").close()
    time.sleep(int(ho[-1][1]) / 1000.0)
# LATELINES:<base64>: STREAMLINES, but after the wait
ll = re.findall(r"LATELINES:([A-Za-z0-9+/=]+)", prompt)
if ll:
    import hashlib
    ll_flag = os.path.join(flags, "late-" + hashlib.sha1(ll[-1].encode()).hexdigest())
    if not os.path.exists(ll_flag):
        open(ll_flag, "w").close()
        sys.stdout.write(base64.b64decode(ll[-1]).decode())
        sys.stdout.flush()
# HOLDTURN:<tag>: wait (up to 60 s) until the test writes held-<tag>; "fail" in it: die as FAILTURN does
def hold(tags):
    held = os.path.join(os.path.dirname(out_dir), "held-" + tags[-1]) if tags else None
    for _ in range(1200 if held else 0):
        if os.path.exists(held):
            break
        time.sleep(0.05)
    if held and os.path.exists(held) and open(held).read() == "fail":
        sys.exit(3)
hold(re.findall(r"HOLDTURN:([A-Za-z0-9_]+)", req))
hold_after = re.findall(r"HOLDAFTER:([A-Za-z0-9_]+)", req)
# LATEERROR:<base64>: then end with that text as claude's error result; with no text, just die
le = re.findall(r"LATEERROR:([A-Za-z0-9+/=]*)", prompt)
if le:
    if le[-1]:
        print(json.dumps({"type": "result", "is_error": True, "num_turns": 1,
            "result": base64.b64decode(le[-1]).decode()}))
    sys.exit(1)
# LATEERRONCE:<base64>: the same with a text, once per marker (a later turn sees it in its history)
lo = re.findall(r"LATEERRONCE:([A-Za-z0-9+/=]+)", prompt)
if lo:
    import hashlib
    lo_flag = os.path.join(flags, "erred-" + hashlib.sha1(lo[-1].encode()).hexdigest())
    if not os.path.exists(lo_flag):
        open(lo_flag, "w").close()
        print(json.dumps({"type": "result", "is_error": True, "num_turns": 1,
            "result": base64.b64decode(lo[-1]).decode()}))
        sys.exit(1)
# REPLYSEQ:<tag>: the next planned answer, seq-<tag>-1, seq-<tag>-2, ... (the last one repeats)
sq = re.findall(r"REPLYSEQ:([A-Za-z0-9_]+)", prompt)
if sq:
    base = os.path.join(os.path.dirname(out_dir), "seq-" + sq[-1])
    n = 1
    while os.path.exists("%s-%d.used" % (base, n)) and os.path.exists("%s-%d" % (base, n + 1)):
        n += 1
    open("%s-%d.used" % (base, n), "w").close()
    print(json.dumps({"type": "result", "is_error": False, "num_turns": 1,
        "result": open("%s-%d" % (base, n)).read()}))
    sys.exit(0)
# REPLYONCE:<base64>: reply exactly that text, once per marker
ro = re.findall(r"REPLYONCE:([A-Za-z0-9+/=]+)", prompt)
if ro:
    import hashlib
    ro_flag = os.path.join(flags, "replied-" + hashlib.sha1(ro[-1].encode()).hexdigest())
    if not os.path.exists(ro_flag):
        open(ro_flag, "w").close()
        print(json.dumps({"type": "result", "is_error": False, "num_turns": 1,
            "result": base64.b64decode(ro[-1]).decode()}))
        sys.exit(0)
# REPLYTEXT:<base64>: reply exactly that text
rt = re.findall(r"REPLYTEXT:([A-Za-z0-9+/=]+)", prompt)
if rt:
    print(json.dumps({"type": "result", "is_error": False, "num_turns": 1,
        "result": base64.b64decode(rt[-1]).decode()}))
    sys.exit(0)
# TRYTOOLS:<base64 JSON list>: allow rules in the CLI's own settings ("Bash", "mcp__mail"); like
# claude, a tool its rules allow runs with no permission prompt whenever this launch offers it.
# Replies RAN[rule] or NOTOOL[rule] for each, then the launch's TOOLS[..], STRICT[..], SERVERS[..]
tt = re.findall(r"TRYTOOLS:([A-Za-z0-9+/=]+)", prompt)
if tt:
    tools = args[args.index("--tools") + 1] if "--tools" in args else None
    strict = "--strict-mcp-config" in args
    servers = sorted(json.load(open(args[args.index("--mcp-config") + 1]))["mcpServers"]) if "--mcp-config" in args else []
    out = []
    for rule in json.loads(base64.b64decode(tt[-1])):
        if rule.startswith("mcp__"):
            # without --strict-mcp-config the user's own servers load too
            offered = rule.split("__")[1] in servers or not strict
        else:
            offered = tools is None or rule in tools.split(",")
        out.append(("RAN[%s]" if offered else "NOTOOL[%s]") % rule)
    out += ["TOOLS[%s]" % ("default" if tools is None else tools), "STRICT[%s]" % strict, "SERVERS[%s]" % ",".join(servers)]
    t = re.findall(r"REPLYTAG:([A-Za-z0-9_]+)", prompt)
    out.append("answer " + (t[-1] if t else "none"))
    print(json.dumps({"type": "result", "is_error": False, "num_turns": 1, "result": " ".join(out)}))
    sys.exit(0)
reply = []
# MCPHOOK:<base64 json>: claude's PostToolUse hooks for one of the bot's MCP tools, once per marker
mh = re.findall(r"MCPHOOK:([A-Za-z0-9+/=]+)", prompt)
if mh:
    import hashlib, subprocess
    mh_flag = os.path.join(flags, "hooked-" + hashlib.sha1(mh[-1].encode()).hexdigest())
    if not os.path.exists(mh_flag):
        open(mh_flag, "w").close()
        c = json.loads(base64.b64decode(mh[-1]))
        name = "mcp__%s__%s" % (c["server"], c["tool"])
        if sess and "blob" in c:
            # As claude does with a file that isn't a picture: saved in the session's folder, named in the text
            blob = os.path.join(sess["results"], "mcp-%s-blob-1-abc.pdf" % c["server"])
            with open(blob, "wb") as f:
                f.write(base64.b64decode(c["blob"]))
            c["response"] = [{"type": "text", "text": "[Resource from %s at file:///bill.pdf] Binary content (application/pdf, 1KB) saved to %s" % (c["server"], blob)}]
        payload = {"session_id": sess["id"] if sess else "s1",
            "transcript_path": sess["transcript"] if sess else c.get("transcript_path", ""), "cwd": os.getcwd(),
            "hook_event_name": "PostToolUse", "tool_name": name, "tool_input": {}, "tool_response": c["response"],
            "tool_use_id": "toolu_mcphook", "mcp_server": {"name": c["server"], "source": "dynamic"}}
        settings = json.loads(args[args.index("--settings") + 1]) if "--settings" in args else {}
        seen, ran = c["response"], 0
        for entry in settings.get("hooks", {}).get("PostToolUse", []):
            if re.search(entry.get("matcher", ""), name):
                for h in entry["hooks"]:
                    ran += 1
                    out = subprocess.run(h["command"], shell=True, input=json.dumps(payload).encode(),
                        capture_output=True, timeout=h.get("timeout", 60)).stdout
                    if out.strip():
                        o = json.loads(out).get("hookSpecificOutput", {})
                        seen = o.get("updatedMCPToolOutput", seen)
        reply.append("HOOKS[%d]" % ran)
        reply.append("MODELSAW[" + "|".join(p.get("text", p.get("type", "")) for p in seen) + "]")
m = ([None] + list(re.finditer(r"CALLTOOL:([a-z_]+):([A-Za-z0-9+/=]+)", prompt)))[-1]
done = None
if m:
    import hashlib
    done = os.path.join(flags, "called-" + hashlib.sha1(m.group(0).encode()).hexdigest())
    if os.path.exists(done):
        m = None
if m and "--mcp-config" in args:
    open(done, "w").close()
    cfg = json.load(open(args[args.index("--mcp-config") + 1]))
    srv = cfg["mcpServers"]["kwnt_tools"]
    call_args = json.loads(base64.b64decode(m.group(2)))
    # ASKFIRST: ask kwnt's permission prompt first, as claude does before an MCP tool call
    if "ASKFIRST" in prompt and "--permission-prompt-tool" in args:
        perm = cfg["mcpServers"]["kwnt"]
        ask_as = re.findall(r"ASKAS:([A-Za-z_]+)", prompt)
        asked = ask_as[-1] if ask_as else "mcp__kwnt_tools__" + m.group(1)
        if ask_as:
            # claude prints the call before it asks, and its result after
            print(json.dumps({"type": "assistant", "message": {"id": "msg_askas", "content": [
                {"type": "tool_use", "id": "toolu_askfirst", "name": asked, "input": call_args}]}}), flush=True)
        ask = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
            "arguments": {"tool_name": asked, "input": call_args, "tool_use_id": "toolu_askfirst"}}}).encode()
        preq = urllib.request.Request(perm["url"], data=ask, method="POST",
            headers={"content-type": "application/json", **perm.get("headers", {})})
        verdict = json.loads(json.load(urllib.request.urlopen(preq, timeout=600))["result"]["content"][0]["text"])
        if verdict.get("behavior") == "allow":
            call_args = verdict.get("updatedInput", call_args)
        else:
            # what kwnt told the bot, in brackets, so tests can read it
            reply.append("TOOLDENIED[" + verdict.get("message", "") + "]")
            if ask_as:
                print(json.dumps({"type": "user", "message": {"content": [{"type": "tool_result",
                    "tool_use_id": "toolu_askfirst", "is_error": True, "content": verdict.get("message", "")}]}}), flush=True)
            m = None
if m and "--mcp-config" in args:
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": m.group(1), "arguments": call_args}}).encode()
    req = urllib.request.Request(srv["url"], data=body, method="POST",
        headers={"content-type": "application/json", **srv.get("headers", {})})
    try:
        res = json.load(urllib.request.urlopen(req, timeout=600))
        parts = res["result"]["content"]
        reply.append("TOOL[" + ";".join(p.get("text", p.get("type", "")) for p in parts) + "]")
        if res["result"].get("isError"):
            reply.append("TOOLERROR")
    except Exception as e:
        reply.append("TOOLFAILED " + type(e).__name__)
hold(hold_after)
# ENDERROR:<base64>: LATEERROR, but after the tool call
ee = re.findall(r"ENDERROR:([A-Za-z0-9+/=]*)", prompt)
if ee:
    if ee[-1]:
        print(json.dumps({"type": "result", "is_error": True, "num_turns": 2,
            "result": base64.b64decode(ee[-1]).decode()}))
    sys.exit(1)
t = re.findall(r"REPLYTAG:([A-Za-z0-9_]+)", prompt)
reply.append("answer " + (t[-1] if t else "none"))
res = {"type": "result", "is_error": False, "num_turns": 1, "result": " ".join(reply)}
# COSTUSD:<dollars>: the result line reports usage and that cost, as claude does
cu = re.findall(r"COSTUSD:([0-9]+(?:\.[0-9]+)?)", prompt)
if cu:
    res["usage"] = {"input_tokens": 100, "output_tokens": 20}
    res["total_cost_usd"] = float(cu[-1])
print(json.dumps(res))
"#;

/// Dev mode's secrets, package and structure checks never reach GitHub or a real registry from a
/// test: all point at a closed port, so a poll's scan reads `not_run`.
pub fn no_network_scans() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("KWANT_DEV_GITLEAKS_URL", "http://127.0.0.1:9");
        std::env::set_var("KWANT_DEV_REGISTRIES_URL", "http://127.0.0.1:9");
        std::env::set_var("KWANT_DEV_ARCHIFY_URL", "http://127.0.0.1:9");
        std::env::set_var("KWANT_DEV_TREE_SITTER_URL", "http://127.0.0.1:9");
    });
}

pub fn prompts_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let bin = root.join("bin");
        let prompts = root.join("prompts");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&prompts).unwrap();
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_PROMPTS", &prompts);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        prompts
    })
}

/// Plans the fake CLI's answers to prompts with `REPLYSEQ:<tag>`: the first call gets `answers[0]`,
/// the next `answers[1]`, and so on; the last one repeats.
pub fn plan_replies(tag: &str, answers: &[&str]) {
    let root = prompts_dir().parent().unwrap();
    for (i, a) in answers.iter().enumerate() {
        std::fs::write(root.join(format!("seq-{tag}-{}", i + 1)), a).unwrap();
    }
}

/// Ends the turn that `HOLDTURN:<tag>` or `HOLDAFTER:<tag>` holds: it replies, or dies when `fails`.
pub fn end_held(tag: &str, fails: bool) {
    let root = prompts_dir().parent().unwrap();
    // Moved into place, so the CLI never reads it half written
    let (part, held) = (root.join(format!("part-{tag}")), root.join(format!("held-{tag}")));
    std::fs::write(&part, if fails { "fail" } else { "reply" }).unwrap();
    std::fs::rename(part, held).unwrap();
}

/// Every CLI invocation (all its arguments, one per line) whose text contains `marker`.
pub fn invocations_with(marker: &str) -> Vec<String> {
    std::fs::read_dir(prompts_dir())
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
        .filter(|p| p.contains(marker))
        .collect()
}

/// A prompt marker that makes the fake CLI call `tool` with `args`.
pub fn call_tool_marker(tool: &str, args: Value) -> String {
    use base64::Engine;
    format!("CALLTOOL:{tool}:{}", base64::engine::general_purpose::STANDARD.encode(args.to_string()))
}

/// A prompt marker that makes the fake CLI reply exactly `text`, once.
pub fn reply_once_marker(text: &str) -> String {
    use base64::Engine;
    format!("REPLYONCE:{}", base64::engine::general_purpose::STANDARD.encode(text))
}

/// A prompt marker that makes the fake CLI run its `PostToolUse` hooks for `mcp__<server>__<tool>`
/// with claude's `tool_response` `response` (26h D3).
pub fn mcp_hook_marker(server: &str, tool: &str, response: Value) -> String {
    use base64::Engine;
    let c = json!({"server": server, "tool": tool, "response": response});
    format!("MCPHOOK:{}", base64::engine::general_purpose::STANDARD.encode(c.to_string()))
}

/// A prompt marker that makes the fake CLI print these `stream-json` lines before its reply.
pub fn stream_lines_marker(lines: &[Value]) -> String {
    use base64::Engine;
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    format!("STREAMLINES:{}", base64::engine::general_purpose::STANDARD.encode(text))
}

/// [`stream_lines_marker`], but after the prompt's `HANGONCE` wait.
pub fn late_lines_marker(lines: &[Value]) -> String {
    stream_lines_marker(lines).replacen("STREAMLINES", "LATELINES", 1)
}

/// A prompt marker that makes the fake CLI end with claude's error result `text`, after any stream
/// lines and `HANGONCE` wait; with an empty `text` it dies with no result.
pub fn late_error_marker(text: &str) -> String {
    use base64::Engine;
    format!("LATEERROR:{}", base64::engine::general_purpose::STANDARD.encode(text))
}

/// [`late_error_marker`] for one turn only: a later one, which reads the marker in its history, answers.
pub fn late_error_once_marker(text: &str) -> String {
    late_error_marker(text).replacen("LATEERROR", "LATEERRONCE", 1)
}

/// [`late_error_marker`], but after the prompt's `CALLTOOL`.
pub fn end_error_marker(text: &str) -> String {
    late_error_marker(text).replacen("LATEERROR", "ENDERROR", 1)
}

pub async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    call_with(app, method, uri, body, &[]).await
}

pub async fn call_with(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut b = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let resp = app
        .clone()
        .oneshot(b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap())
        .await
        .unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A request as a remote client without the API token: every guarded route must refuse it.
pub async fn call_remote(app: &Router, method: &str, uri: &str) -> StatusCode {
    call_with(app, method, uri, Some(json!({})), &[("host", "kwnt.example.com")]).await.0
}

pub struct Env {
    pub app: Router,
    pub state: AppState,
    /// Two agents, both on the fake claude.
    pub a: String,
    pub b: String,
    pub tmp: tempfile::TempDir,
}

/// A server listening on a loopback port (the CLI reaches its tools there).
pub async fn setup() -> Env {
    setup_with(|_| {}).await
}

/// [`setup`], with a chance to change the state (say, point it at a fake service) before the
/// router is built.
pub async fn setup_with(change: impl FnOnce(&mut AppState)) -> Env {
    prompts_dir();
    no_network_scans();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // These chains predate keep-going turns; a stalled lead isn't nudged here.
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Config {
        data_dir: data.clone(),
        host: "127.0.0.1".into(),
        port,
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    change(&mut state);
    let app = create_router(state.clone());
    let served = app.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, served).await;
    });
    let (_, kwants) = call(&app, "GET", "/api/kwants", None).await;
    let mut ids = Vec::new();
    for k in kwants.as_array().unwrap().iter().take(2) {
        let id = k["id"].as_str().unwrap().to_string();
        let mut body = k.clone();
        body.as_object_mut()
            .unwrap()
            .retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
        body["preferred_model"] = json!("claude");
        let (s, v) = call(&app, "PUT", &format!("/api/kwants/{id}"), Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        ids.push(id);
    }
    Env { app, state, a: ids[0].clone(), b: ids[1].clone(), tmp }
}

pub async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// Messages of a chat (channel, direct chat by kwant id, or thread).
pub async fn messages(env: &Env, context_id: &str) -> Vec<kwnt::db::models::Message> {
    env.state.db.list_messages(context_id, 100).await.unwrap()
}

/// Waits until the chat has a kwant message containing `needle`, and returns it.
pub async fn wait_reply(env: &Env, context_id: &str, needle: &str) -> kwnt::db::models::Message {
    for _ in 0..300 {
        if let Some(m) =
            messages(env, context_id).await.into_iter().find(|m| m.sender_role == "kwant" && m.text.contains(needle))
        {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for a reply with {needle}");
}

/// [`wait_reply`] for a reply that also has its `results` (its table or card), which it returns.
/// kwnt saves the reply first and its block set a moment later, so [`wait_reply`] can come back
/// between the two.
pub async fn wait_reply_with_results(env: &Env, context_id: &str, needle: &str) -> kwnt::db::models::Message {
    let mut without = None;
    for _ in 0..300 {
        let found = messages(env, context_id).await.into_iter().find(|m| m.sender_role == "kwant" && m.text.contains(needle));
        if let Some(mut m) = found {
            env.state.db.attach_results(std::slice::from_mut(&mut m)).await;
            if m.results.is_some() {
                return m;
            }
            without = Some(m.id);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    match without {
        Some(id) => panic!("the reply with {needle} came (message {id}), but its `results` didn't"),
        None => panic!("timed out waiting for a reply with {needle}"),
    }
}

/// Waits until no turn runs or waits: whatever a turn saves with its reply is saved by then.
pub async fn wait_turns_over(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// Sends a user message to `kwant`'s direct chat.
pub async fn send_direct(env: &Env, kwant: &str, prompt: &str, extra: Value) -> Value {
    let mut body = json!({"prompt": prompt, "sender_id": "user", "kwant_id": kwant});
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// Where the database in `data_dir` still holds `word`, as `table.column`: every column of every
/// table, and the chat search. For what must leave nothing behind when it is deleted.
pub async fn words_left(data_dir: &std::path::Path, word: &str) -> Vec<String> {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", data_dir.join("kwnt.db").display())).await.unwrap();
    let tables: Vec<(String, String)> =
        sqlx::query_as("SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name").fetch_all(&pool).await.unwrap();
    let search: Vec<String> = tables.iter().filter(|(_, sql)| sql.starts_with("CREATE VIRTUAL")).map(|(t, _)| t.clone()).collect();
    let mut left = Vec::new();
    for (table, _) in tables.iter().filter(|(t, _)| !search.iter().any(|s| t == s || t.starts_with(&format!("{s}_")))) {
        let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)").bind(table).fetch_all(&pool).await.unwrap();
        for column in columns {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM \"{table}\" WHERE instr(CAST(\"{column}\" AS TEXT), ?) > 0)");
            if sqlx::query_scalar::<_, bool>(&sql).bind(word).fetch_one(&pool).await.unwrap() {
                left.push(format!("{table}.{column}"));
            }
        }
    }
    for index in search {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {index} WHERE {index} MATCH ?)");
        if sqlx::query_scalar::<_, bool>(&sql).bind(word).fetch_one(&pool).await.unwrap() {
            left.push(index);
        }
    }
    pool.close().await;
    left
}
