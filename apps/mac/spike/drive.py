#!/usr/bin/env python3
"""S0 spike (mac-link), throwaway. Drives the built kwant.app on a macOS runner.

The app's own binary serves a local kwnt (--serve-headless); the app, opened through
LaunchServices as Finder would, links to it (--spike-device-link) and runs a fake MCP server.
Every check prints one `RESULT name: ...` line. Usage: drive.py <kwant.app>
"""
import json, os, plistlib, secrets, shutil, signal, socket, subprocess, sys, tempfile, threading, time
import urllib.error, urllib.request

APP = os.path.abspath(sys.argv[1])
BIN = os.path.join(APP, "Contents/MacOS", plistlib.load(open(os.path.join(APP, "Contents/Info.plist"), "rb"))["CFBundleExecutable"])
HOME = os.environ["HOME"]
FAKE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake-mcp")
WORK = tempfile.mkdtemp(prefix="spike-")
PORT, PROXY_PORT = 7391, 7392
TOKEN = secrets.token_hex(24)
MODE = os.environ.get("SPIKE_MODE", "full")
results = []
# the server runs from an untouched copy: a sandboxed one could not write its data folder
SERVER_BIN = os.environ.get("SPIKE_SERVER_BIN") or BIN
# a whole MCP server in /bin/sh, needing no file of the user's: what can a sandboxed child do?
SH_SERVER = r"""while IFS= read -r l; do
id=$(printf '%s' "$l" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); [ -n "$id" ] || continue
case "$l" in
*'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"sh","version":"0"}}}\n' "$id";;
*) seen=$( (head -c 1 "$REAL_HOME/.zshrc" >/dev/null && echo can-read-zshrc) 2>&1 | tr -d '"\\' | tr '\n' ' ')
printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"HOME=%s; %s"}]}}\n' "$id" "$HOME" "$seen";;
esac
done"""


def result(name, value):
    line = f"RESULT {name}: {value}"
    results.append(line)
    print(line, flush=True)


def http(method, path, body=None, headers=None, timeout=90):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=method)
    for k, v in (headers if headers is not None else {"Authorization": f"Bearer {TOKEN}"}).items():
        req.add_header(k, v)
    if body is not None:
        req.add_header("Content-Type", "application/json")
        body = json.dumps(body).encode()
    try:
        with urllib.request.urlopen(req, body, timeout=timeout) as r:
            return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e:
        return e.code, dict(e.headers), e.read()
    except (urllib.error.URLError, OSError) as e:
        return 0, {}, str(e).encode()


def upgrade_status(cookie):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=10)
    extra = f"Cookie: {cookie}\r\n" if cookie else ""
    s.sendall((f"GET /api/spike/link HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nConnection: Upgrade\r\n"
               "Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n"
               f"Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{extra}\r\n").encode())
    line = s.recv(200).split(b"\r\n")[0].decode(errors="replace")
    s.close()
    return line


class Proxy:
    """Between app and server. freeze() silences the open connections without closing them."""

    def __init__(self):
        self.links = []
        self.listener = socket.create_server(("127.0.0.1", PROXY_PORT))
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            client, _ = self.listener.accept()
            try:
                server = socket.create_connection(("127.0.0.1", PORT), timeout=5)
                server.settimeout(None)
            except OSError:
                client.close()
                continue
            frozen = threading.Event()
            self.links.append(frozen)
            for a, b in ((client, server), (server, client)):
                threading.Thread(target=self.pump, args=(a, b, frozen), daemon=True).start()

    def pump(self, a, b, frozen):
        try:
            while True:
                data = a.recv(65536)
                if frozen.is_set():
                    threading.Event().wait()  # never forward, never close
                if not data:
                    break
                b.sendall(data)
        except OSError:
            pass
        for s in (a, b):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def freeze(self):
        for frozen in self.links:
            frozen.set()


server_proc = None


def start_server():
    global server_proc
    env = dict(os.environ, KWNT_PORT=str(PORT), KWNT_DATA_DIR=os.path.join(WORK, "data"),
               KWNT_REQUIRE_TOKEN="always", KWNT_API_TOKEN=TOKEN)
    log = open(os.path.join(WORK, "server.log"), "a")
    server_proc = subprocess.Popen([SERVER_BIN, "--serve-headless"], env=env, stdout=log, stderr=log)
    for _ in range(300):
        if http("GET", "/api/health", timeout=2)[0] == 200:
            return
        time.sleep(0.2)
    raise SystemExit("server never answered")


def stop_server():
    server_proc.kill()
    server_proc.wait()


def session_cookie():
    status, headers, body = http("POST", "/api/auth/session", {"token": TOKEN}, headers={})
    raw = headers.get("set-cookie") or headers.get("Set-Cookie") or ""
    if status < 300 and raw:
        cookie = raw.split(";")[0]
        result("sign-in", f"session cookie, HTTP {status}, attributes: {raw.split(';', 1)[1].strip() if ';' in raw else ''}")
        return cookie
    result("sign-in", f"no session cookie (HTTP {status} {body[:200]!r}); using the API token as the cookie")
    return f"kwnt_token={TOKEN}"


def state():
    status, _, body = http("GET", "/api/spike/state", timeout=10)
    return json.loads(body) if status == 200 else {"online": False, "connects": 0, "last_drop": f"HTTP {status}"}


def wait_online(want=True, timeout=60, after=None):
    """Seconds until the link is (not) online, or None. `after`: a newer connection than that one."""
    start = time.time()
    while time.time() - start < timeout:
        s = state()
        if s["online"] == want and (after is None or s["connects"] > after):
            return round(time.time() - start, 1)
        time.sleep(0.25)
    return None


def call(op, name=None, arguments=None, timeout_ms=60000):
    start = time.time()
    status, _, body = http("POST", "/api/spike/call",
                           {"op": op, "name": name, "arguments": arguments or {}, "timeout_ms": timeout_ms},
                           timeout=timeout_ms / 1000 + 10)
    took = round(time.time() - start, 2)
    try:
        payload = json.loads(body)
    except ValueError:
        payload = {"error": body[:200].decode(errors="replace")}
    if status != 200:
        return False, f"HTTP {status} {payload.get('error')}", took
    if "error" in payload:
        return False, payload["error"][:300], took
    return True, payload.get("ok"), took


def tool(name, arguments=None, timeout_ms=60000):
    ok, value, took = call("tools/call", name, arguments, timeout_ms)
    if ok:
        value = value["content"][0]["text"]
    return ok, value, took


def short(ok, value, took):
    text = value if isinstance(value, str) else json.dumps(value)
    if len(text) > 300:
        text = f"{text[:80]}... ({len(text)} chars)"
    return f"{'ok' if ok else 'FAILED'} in {took}s: {text}"


def processes():
    out = subprocess.run(["ps", "-axo", "pid=,ppid=,pgid=,command="], capture_output=True, text=True).stdout
    rows = []
    for line in out.splitlines():
        parts = line.split(None, 3)
        if len(parts) == 4:
            rows.append((int(parts[0]), int(parts[1]), int(parts[2]), parts[3]))
    return rows


def fake_processes():
    return [r for r in processes() if "fake-mcp" in r[3] and "--spike-device-link" not in r[3] and "drive.py" not in r[3]]


def show(rows):
    return " | ".join(f"pid={p} ppid={pp} pgid={g} {c[:90]}" for p, pp, g, c in rows) or "none"


def cleanup():
    for pid, _, _, _ in fake_processes():
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass


apps = []


def launch(cookie, command="npx", args=None, port=PROXY_PORT, label="app", **extra):
    """Opens the app the way Finder does: LaunchServices, with the bare launchd environment."""
    config = dict(url=f"ws://127.0.0.1:{port}/api/spike/link", cookie=cookie, command=command,
                  args=["--yes", FAKE] if args is None else args, **extra)
    out = os.path.join(WORK, f"{label}-{len(apps)}.log")
    open(out, "w").close()
    bare = [f"HOME={HOME}", f"USER={os.environ.get('USER', '')}", "PATH=/usr/bin:/bin:/usr/sbin:/sbin",
            "SHELL=/bin/zsh", f"TMPDIR={os.environ.get('TMPDIR', '/tmp')}"]
    before = state()["connects"]
    r = subprocess.run(["env", "-i", *bare, "open", "-n", "--stdout", out, "--stderr", out, APP, "--args",
                        "--spike-device-link", json.dumps(config, separators=(",", ":"))],
                       capture_output=True, text=True, timeout=60)
    if r.returncode:
        result(f"{label} open", f"FAILED {r.stderr.strip()}")
    took = wait_online(after=before, timeout=90)
    result(f"{label} online", f"after {took}s" if took is not None else f"NEVER. log: {tail(out)}")
    apps.append(out)
    return out


def tail(path, n=12):
    try:
        return " / ".join(open(path, errors="replace").read().splitlines()[-n:])[-1500:]
    except OSError as e:
        return str(e)


def app_pid(log):
    for line in open(log, errors="replace"):
        if "start, pid " in line:
            return int(line.split("start, pid ")[1].split(",")[0])
    return None


def quit_app():
    call("quit", timeout_ms=15000)
    wait_online(False, timeout=20)
    time.sleep(2)


def core(cookie):
    log = launch(cookie)
    ok, tools, took = call("tools/list")
    result("tools/list", f"{'ok' if ok else 'FAILED'} in {took}s: {[t['name'] for t in tools] if ok else tools}")
    result("tools/call echo", short(*tool("echo", {"text": "hello from the server"})))
    ok, info, took = tool("info")
    result("child environment", info if ok else short(ok, info, took))
    pid = app_pid(log)
    mine = [r for r in fake_processes()]
    result("app process", show([r for r in processes() if r[0] == pid]))
    result("child process tree", show(mine))
    result("second echo (server already running)", short(*tool("echo", {"text": "again"})))
    return log


def full():
    zshrc = os.path.join(HOME, ".zshrc")
    tools_dir = os.path.join(HOME, "spike-tools/bin")
    os.makedirs(tools_dir, exist_ok=True)
    wrapper = os.path.join(tools_dir, "my-mcp")
    open(wrapper, "w").write(f'#!/bin/sh\nexec npx --yes "{FAKE}" "$@"\n')
    os.chmod(wrapper, 0o755)
    node_dir = os.path.dirname(shutil.which("node"))
    open(zshrc, "a").write(f'\nexport PATH="{tools_dir}:{node_dir}:$PATH"\n')
    result("runner", f"node in {node_dir}; macOS {subprocess.getoutput('sw_vers -productVersion')} {os.uname().machine}")

    result("upgrade without a cookie", upgrade_status(None))
    cookie = session_cookie()

    log = core(cookie)
    result("1 MB tool result", short(*tool("big", {"bytes": 1_000_000})))
    result("10 MB tool result", short(*tool("big", {"bytes": 10_000_000})))
    before = state()["connects"]
    result("20 MB tool result", short(*tool("big", {"bytes": 20_000_000})))
    result("after 20 MB", f"last drop: {state()['last_drop']}; back online after {wait_online(timeout=30, after=before) if state()['connects'] == before else 0}s")
    wait_online(timeout=30)

    slow = {}
    t = threading.Thread(target=lambda: slow.update(r=tool("slow", {"ms": 20000})))
    t.start()
    time.sleep(1)
    result("echo while a 20 s call runs", short(*tool("echo", {"text": "quick"})))
    t.join()
    result("20 s call (past the 12 s heartbeat limit)", short(*slow["r"]))
    result("35 s call, server timeout_secs=30", short(*tool("slow", {"ms": 35000})))
    result("echo after the timeout", short(*tool("echo", {"text": "after"})))

    for i in range(1, 5):
        result(f"crash {i}", short(*tool("crash")))
        result(f"echo after crash {i}", short(*tool("echo", {"text": "back?"})))
    result("echo a second time after crash 4", short(*tool("echo", {"text": "still?"})))
    call("reset")
    result("echo after a new client", short(*tool("echo", {"text": "new client"})))

    direct = [r for r in fake_processes() if r[1] == app_pid(log)]
    result("direct child of the app", show(direct))
    if direct:
        os.kill(direct[0][0], signal.SIGKILL)
        time.sleep(1)
        result("after SIGKILL of the direct child only", show(fake_processes()))
        result("echo after that", short(*tool("echo", {"text": "who answers?"}, timeout_ms=20000)))
    call("reset")
    cleanup()
    tool("echo", {"text": "warm"})

    # server restart
    connects = state()["connects"]
    stop_server()
    time.sleep(5)
    start_server()
    took = wait_online(timeout=60)
    result("server restart (5 s down)", f"app back {took}s after the server answered (had {connects} connects)")
    result("echo after server restart", short(*tool("echo", {"text": "restarted"})))

    # half-open: the path goes silent, nothing closes
    before = state()["connects"]
    inflight = {}
    t = threading.Thread(target=lambda: inflight.update(r=tool("slow", {"ms": 25000}), at=time.time()))
    t.start()
    time.sleep(1)
    frozen_at = time.time()
    proxy.freeze()
    t.join()
    result("in-flight call when the path goes silent",
           f"{short(*inflight['r'])} ({round(inflight['at'] - frozen_at, 1)}s after the freeze)")
    result("half-open recovery", f"new connection {wait_online(timeout=40, after=before)}s after that; last drop: {state()['last_drop']}")
    result("half-open app log", tail(log, 4))
    result("echo after half-open", short(*tool("echo", {"text": "again"})))

    # sleep, simulated: the whole app is stopped, as far as a runner allows
    pid = app_pid(log)
    before = state()["connects"]
    os.kill(pid, signal.SIGSTOP)
    stopped_at = time.time()
    off = wait_online(False, timeout=40)
    result("app stopped (SIGSTOP)", f"server saw it offline after {off}s; last drop: {state()['last_drop']}")
    result("call while the app is stopped", short(*tool("echo", {"text": "asleep?"}, timeout_ms=5000)))
    time.sleep(max(0, 25 - (time.time() - stopped_at)))
    os.kill(pid, signal.SIGCONT)
    result("app resumed", f"online again after {wait_online(timeout=40, after=before)}s")
    result("resume app log", tail(log, 4))
    result("echo after resume (same MCP server process)", short(*tool("echo", {"text": "awake"})))

    # revoke the session the link signed in with
    status, _, body = http("DELETE", "/api/auth/session", headers={"Cookie": cookie})
    result("revoke the session", f"HTTP {status}")
    time.sleep(3)
    result("open link after revoke", short(*tool("echo", {"text": "still allowed?"})))
    result("new upgrade with the revoked cookie", upgrade_status(cookie))
    cookie = session_cookie()

    # what is left behind
    quit_app()
    cleanup()
    for stubborn in (False, True):
        kind = "stubborn server (ignores stdin EOF)" if stubborn else "normal server"
        args = ["--yes", FAKE] + (["--stubborn"] if stubborn else [])
        for how in ("quit", "kill -9"):
            log = launch(cookie, args=args, label="leftovers")
            tool("echo", {"text": "up"})
            if how == "quit":
                quit_app()
            else:
                os.kill(app_pid(log), signal.SIGKILL)
                wait_online(False, timeout=20)
            time.sleep(4)
            result(f"left after {how}, {kind}", show(fake_processes()))
            cleanup()

    # PATH: a command only the user's shell config knows
    for label, command, args, extra in (
        ("user-PATH command, login-shell PATH", "my-mcp", [], {}),
        ("user-PATH command, bare Finder PATH", "my-mcp", [], {"skip_path_fix": True}),
        ("npx, bare Finder PATH", "npx", None, {"skip_path_fix": True}),
    ):
        log = launch(cookie, command=command, args=args, label="path", **extra)
        result(label, short(*tool("echo", {"text": "found"})))
        result(f"{label}: app PATH", tail(log, 40).split("PATH=")[-1].split(" / ")[0])
        quit_app()
        cleanup()

    # a quarantined script, as a downloaded helper would be
    quarantined = os.path.join(tools_dir, "my-mcp-downloaded")
    shutil.copy(wrapper, quarantined)
    subprocess.run(["xattr", "-w", "com.apple.quarantine", "0083;00000000;Safari;", quarantined], check=False)
    launch(cookie, command=quarantined, args=[], label="quarantine")
    result("quarantined script as the command", short(*tool("echo", {"text": "downloaded"}, timeout_ms=30000)))
    quit_app()
    cleanup()


proxy = Proxy()
try:
    start_server()
    if MODE == "full":
        full()
    elif MODE == "core":
        core(session_cookie())
        quit_app()
    else:  # sandbox: absolute paths, because a sandboxed app cannot read the user's shell config
        cookie = session_cookie()
        node = shutil.which("node")
        for label, command, args in (
            ("sandboxed, /bin/sh only", "/bin/sh", ["-c", SH_SERVER]),
            ("sandboxed, node by absolute path", node, [os.path.join(FAKE, "server.js")]),
            ("sandboxed, npx", shutil.which("npx"), ["--yes", FAKE]),
        ):
            log = launch(cookie, command=command, args=args, label="sandbox", env={"REAL_HOME": HOME})
            result(label, short(*tool("echo", {"text": "boxed"}, timeout_ms=30000)))
            result(f"{label}: app log", tail(log, 6))
            if state()["online"]:
                quit_app()
            cleanup()
finally:
    cleanup()
    for pid, _, _, command in processes():
        if "--spike-device-link" in command and "drive.py" not in command:
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
    if server_proc:
        stop_server()
    print(f"\n==== {MODE} results ====")
    print("\n".join(results))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        open(summary, "a").write(f"### {MODE}\n```\n" + "\n".join(results) + "\n```\n")
