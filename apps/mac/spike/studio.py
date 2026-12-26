#!/usr/bin/env python3
"""S0 spike (mac-link), throwaway: what Roblox Studio's own MCP helper is, and whether it starts
on a Mac where Studio is not running. Downloads the official installer on a runner with no secrets."""
import json, os, subprocess, tempfile, threading, urllib.request

work = tempfile.mkdtemp(prefix="studio-")
unpacked = os.path.join(work, "unpacked")
os.mkdir(unpacked)


def fetch(url, path):
    with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "ci"}), timeout=600) as r, open(path, "wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)


def run(*cmd):
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    print(f"$ {' '.join(cmd)}\n{r.stdout}{r.stderr}(exit {r.returncode})", flush=True)


info = os.path.join(work, "version.json")
fetch("https://clientsettingscdn.roblox.com/v2/client-version/MacStudio", info)
version = json.load(open(info))["clientVersionUpload"]
if not all(c.isalnum() or c == "-" for c in version):
    raise SystemExit("unexpected version string")
print("studio", version)
archive = os.path.join(work, "studio.zip")
fetch(f"https://setup.rbxcdn.com/mac/arm64/{version}-RobloxStudioApp.zip", archive)
run("ditto", "-x", "-k", archive, unpacked)
helper = None
for root, _, files in os.walk(unpacked):
    if "StudioMCP" in files and root.endswith("Contents/MacOS"):
        helper = os.path.join(root, "StudioMCP")
if not helper:
    raise SystemExit("no StudioMCP in the download")
app = helper.split("/Contents/MacOS/")[0]
print("helper:", helper[len(unpacked):], os.path.getsize(helper), "bytes")
run("file", helper)
run("codesign", "-dvvv", "--entitlements", "-", helper)
run("codesign", "-dvv", "--entitlements", "-", app)
run("spctl", "-a", "-vv", app)


def probe(env, label):
    p = subprocess.Popen([helper], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, cwd=env["HOME"])
    out, err = [], []
    for stream, into in ((p.stdout, out), (p.stderr, err)):
        threading.Thread(target=lambda s=stream, i=into: [i.append(line) for line in iter(s.readline, b"")], daemon=True).start()
    messages = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "spike", "version": "0"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
        {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "list_roblox_studios", "arguments": {}}},
    ]
    import time
    for m in messages:
        try:
            p.stdin.write((json.dumps(m) + "\n").encode())
            p.stdin.flush()
        except OSError as e:
            print("write failed:", e)
            break
        time.sleep(8)
    print(f"--- {label}: running={p.poll() is None} exit={p.poll()}")
    for line in out:
        print("out:", line[:1500].decode(errors="replace").rstrip())
    for line in err[-40:]:
        print("err:", line[:600].decode(errors="replace").rstrip())
    subprocess.run(["lsof", "-nP", "-a", "-p", str(p.pid), "-i", "-U"], timeout=60)
    p.stdin.close()
    try:
        p.wait(10)
        print("exits on stdin EOF:", p.returncode)
    except subprocess.TimeoutExpired:
        print("still running 10 s after stdin closed")
        p.kill()


# only what kwnt passes a stdio server (mcp/client.rs INHERITED_ENV)
probe({k: os.environ[k] for k in ("PATH", "HOME", "USER", "LANG", "TMPDIR") if k in os.environ}, "kwnt's environment")
