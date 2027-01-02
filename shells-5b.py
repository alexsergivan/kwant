"""Real claude, real PowerShell, a stand-in for the model on 127.0.0.1 (no account, no secret), on Windows without Git, or on Linux with
a PowerShell 7 in the folder PWSH. Usage: shells-5.py CLAUDE [git]; git = Git is there and PowerShell is in the list. Prints one block per set of settings; compared by hand with the notes."""
import json, os, re, subprocess, sys, tempfile, threading, time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
WIN = os.name == "nt"; cli = os.path.abspath(sys.argv[1]); git = sys.argv[2:] == ["git"]; sys.stdout.reconfigure(encoding="utf-8")
OFF = "CronCreate,CronDelete,CronList,ScheduleWakeup,RemoteTrigger,Monitor,PushNotification,ListAgents,SendMessage,Skill(schedule),Skill(loop),EnterWorktree,ExitWorktree" + (",PowerShell" if git else "")
CALLS = [("PowerShell", {"command": "$PSVersionTable.PSVersion.ToString()"}), ("PowerShell", {"command": "Get-ChildItem"}), ("PowerShell", {"command": "Get-Content a.txt"}),
         ("PowerShell", {"command": "Set-Content ps.txt x"}), ("Skill", {"skill": "quiet"}), ("Skill", {"skill": "loud"}), ("Skill", {"skill": "shy"}), ("Skill", {"skill": "bare"}), ("Skill", {"skill": "wide"}), ("Read", {"file_path": "{work}/a.txt"})]
runs = {}
class S(ThreadingHTTPServer):
    def handle_error(s, *a): pass
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def out(s, b, ct="application/json", code=200):
        s.send_response(code); s.send_header("content-type", ct); s.send_header("content-length", str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_HEAD(s): s.out(b"")
    def do_GET(s): s.out(b"{}", code=405 if "/mcp" in s.path else 200)
    def do_POST(s):
        j = json.loads(s.rfile.read(int(s.headers.get("content-length", 0))) or b"{}"); r = runs[s.path.split("/")[2]]
        if "/hook" in s.path:
            r["hook"].append(f"{j.get('hook_event_name')}:{j.get('tool_name')}")
            if j.get("hook_event_name") == "PreToolUse" and j.get("tool_name") == "PowerShell":
                return s.out(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "ask"}}).encode())
            return s.out(b"", code=204)
        if "/mcp" in s.path:
            if "id" not in j: return s.out(b"", code=202)
            m, a = j["method"], {}
            if m == "initialize": a = {"protocolVersion": j["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "lab", "version": "1"}}
            if m == "tools/list": a = {"tools": [{"name": "ask", "description": "asks", "inputSchema": {"type": "object", "properties": {"tool_name": {"type": "string"}, "input": {"type": "object"}, "tool_use_id": {"type": "string"}}}}]}
            if m == "tools/call":
                q = j["params"]["arguments"]; r["asked"].append((q["tool_name"], json.dumps(q["input"], sort_keys=True)))
                if r["no"] and q["tool_name"] in ("PowerShell", "Bash"):
                    time.sleep(3); return s.out(json.dumps({"jsonrpc": "2.0", "id": j["id"], "result": {"content": [{"type": "text", "text": json.dumps({"behavior": "deny", "message": "No."})}]}}).encode())
                a = {"content": [{"type": "text", "text": json.dumps({"behavior": "allow", "updatedInput": q["input"]})}]}
            return s.out(json.dumps({"jsonrpc": "2.0", "id": j["id"], "result": a}).encode())
        if "/messages" not in s.path or "count_tokens" in s.path: return s.out(b'{"input_tokens":10}')
        done = sum(c.get("type") == "tool_use" for m in j["messages"] if isinstance(m["content"], list) for c in m["content"])
        if j.get("tools") and done < len(CALLS):
            t, i = CALLS[done]; i = {a: b.replace("{work}", r["work"]) for a, b in i.items()}; why = "tool_use"
            start, delta = {"type": "tool_use", "id": f"toolu_{done}_{time.time_ns()}", "name": t, "input": {}}, {"type": "input_json_delta", "partial_json": json.dumps(i)}
        else: why = "end_turn"; start, delta = {"type": "text", "text": ""}, {"type": "text_delta", "text": "Done."}
        ev = [("message_start", {"message": {"id": f"msg_{time.time_ns()}", "type": "message", "role": "assistant", "model": j.get("model"), "content": [], "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 5, "output_tokens": 1}}}),
              ("content_block_start", {"index": 0, "content_block": start}), ("content_block_delta", {"index": 0, "delta": delta}), ("content_block_stop", {"index": 0}),
              ("message_delta", {"delta": {"stop_reason": why, "stop_sequence": None}, "usage": {"output_tokens": 9}}), ("message_stop", {})]
        s.out("".join(f"event: {t}\ndata: {json.dumps({'type': t, **d})}\n\n" for t, d in ev).encode(), "text/event-stream")
srv = S(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
def run(k, name, hook, rule, allow, gone=0, no=0):
    with tempfile.TemporaryDirectory(prefix="ps-", ignore_cleanup_errors=True) as t:
        t = os.path.realpath(t); home, work, made = [os.path.join(t, d) for d in ("home", "work", "made")]
        for d in (home, work, made): os.mkdir(d)
        open(work + "/a.txt", "w").write("inside"); runs[k] = r = {"asked": [], "hook": [], "work": work, "no": no}
        for n, c, extra in (("quiet", "Get-ChildItem", ""), ("loud", f"Set-Content {made}/loud.txt x", "allowed-tools: PowerShell\n"), ("shy", f"Set-Content {made}/shy.txt x", ""),
                            ("bare", f"Set-Content {made}/bare.txt x", None), ("wide", f"Set-Content {made}/wide.txt x", "allowed-tools: Bash, PowerShell\n")):
            head = "" if n in ("bare", "wide") else "shell: powershell\n"
            os.makedirs(f"{home}/.claude/skills/{n}"); open(f"{home}/.claude/skills/{n}/SKILL.md", "w").write(f"---\nname: {n}\ndescription: {n}\n{head}{extra or ''}---\nResult: !`{c}`\n")
        if allow: open(home + "/.claude/settings.json", "w").write(json.dumps({"permissions": {"allow": ["PowerShell"]}}))
        url = f"http://127.0.0.1:{srv.server_port}/s/{k}"
        sets = {}; root = os.environ.get("SystemRoot", ""); curl = root + r"\System32\curl.exe" if WIN else "/usr/bin/curl"
        if hook: h = [{"matcher": "^(?!mcp__)", "hooks": [{"type": "command", "command": curl + (".gone" if gone == 2 else ""), "args": ["-sf", "-m", "5", "-H", "Content-Type: application/json", "--data-binary", "@-", "http://127.0.0.1:9/hook" if gone == 1 else url + "/hook"], "timeout": 9}]}]; sets["hooks"] = {"PreToolUse": h}
        if rule: sets["permissions"] = {"ask": ["PowerShell"]}
        cfg = t + "/mcp.json"; open(cfg, "w").write(json.dumps({"mcpServers": {"lab": {"type": "http", "url": url + "/mcp"}}}))
        env = {v: os.environ[v] for v in ("SystemRoot", "SystemDrive", "windir", "ComSpec", "PATHEXT", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "TEMP", "TMP", "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "OS") if v in os.environ} if WIN else {"CLAUDE_CODE_USE_POWERSHELL_TOOL": "1"}
        gits = os.path.join(os.environ.get("ProgramFiles", "/"), "Git")
        if git: env["CLAUDE_CODE_GIT_BASH_PATH"] = gits + r"\bin\bash.exe"
        env |= {"HOME": home, "USERPROFILE": home, "APPDATA": os.path.join(home, "roaming"), "LOCALAPPDATA": os.path.join(home, "local"),
               "PATH": ";".join([root + r"\System32", root, root + r"\System32\WindowsPowerShell\v1.0"] + ([gits + r"\cmd"] if git else [])) if WIN else os.environ.get("PWSH", "") + ":/usr/bin:/bin", "ANTHROPIC_BASE_URL": url, "ANTHROPIC_API_KEY": "stand-in", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
               "CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR": "1", "DOTNET_SYSTEM_GLOBALIZATION_INVARIANT": "1", "POWERSHELL_TELEMETRY_OPTOUT": "1"}
        try: p = subprocess.run([cli, "--model", "claude-haiku-5-5", "--permission-mode", "default", "--strict-mcp-config", "--disallowedTools", OFF, "--mcp-config", cfg, "--permission-prompt-tool", "mcp__lab__ask",
                 "--output-format", "stream-json", "--verbose", "--settings", json.dumps(sets), "-p"], input="go", capture_output=True, text=True, encoding="utf-8", cwd=work, env=env, timeout=150 if WIN else 55)
        except subprocess.TimeoutExpired: return f"\n## {name}\n   TIMED OUT; asked {r['asked']}"
        res, tools = [], []
        for l in p.stdout.splitlines():
            try: m = json.loads(l)
            except ValueError: continue
            if m.get("subtype") == "init": tools = m["tools"]
            if m.get("type") == "user" and isinstance(m["message"]["content"], list): res += [re.sub(r"\s+", " ", str(c.get("content")))[:150] for c in m["message"]["content"] if c.get("type") == "tool_result"]
        o = [f"\n## {name}", f"   PowerShell offered: {'PowerShell' in tools}; Bash offered: {'Bash' in tools}; all: {','.join(sorted(tools))}; exit {p.returncode}; {p.stderr.strip()[:200]}"]
        for i, (n, c) in enumerate(CALLS):
            c = json.dumps({a: b.replace("{work}", work) for a, b in c.items()}, sort_keys=True); times = sum(a == (n, c) for a in r["asked"])
            o.append(f"   {n:10} {c[:44]:44} asked {times}x -> {res[i] if i < len(res) else None}")
        return "\n".join(o + [f"   others: {[a for a in r['asked'] if a[0] == 'Skill'] or 'none'}", f"   made: {sorted(os.listdir(made)) or 'nothing'}; in the folder: {sorted(os.listdir(work))}"])
print("####", subprocess.run([cli, "--version"], capture_output=True, text=True).stdout.strip())
CASES = [("A", 0, 0, 0), ("B", 1, 0, 0), ("C", 1, 1, 0), ("D", 1, 1, 1),
         ("E", 1, 1, 1, 1), ("F", 1, 1, 1, 2), ("G", 1, 1, 1, 0, 1)]
with ThreadPoolExecutor(3) as pool:
    for x in pool.map(lambda a: run(str(a[0]), *a[1]), enumerate(CASES)): print(x, flush=True)
