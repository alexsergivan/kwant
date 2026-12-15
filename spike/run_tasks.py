#!/usr/bin/env python3
"""kwant S1 screen-control spike: run the same 3 TextEdit tasks on one engine over MCP stdio.

No AI model: a fixed script. Usage: run_tasks.py ENGINE OUTDIR -- COMMAND...
ENGINE is cua-driver or peekaboo. Writes OUTDIR/<engine>-results.json, a JSON-RPC transcript
(images elided), tools/list, and the engine's stderr. Exit code is always 0; pass/fail is data.
"""
import json, os, queue, re, subprocess, sys, threading, time

ENGINE, OUT = sys.argv[1], sys.argv[2]
CMD = sys.argv[sys.argv.index("--") + 1:]
HERE = os.path.dirname(os.path.abspath(__file__))
LINE = "kwant S1 spike 42: hello from %s" % ENGINE
os.makedirs(OUT, exist_ok=True)
TRANSCRIPT = open(os.path.join(OUT, f"{ENGINE}-transcript.jsonl"), "w")


def elide(v):
    if isinstance(v, dict):
        if v.get("type") == "image" and "data" in v:
            return {**v, "data": f"<{len(v['data'])} b64 chars>"}
        return {k: elide(x) for k, x in v.items()}
    if isinstance(v, list):
        return [elide(x) for x in v]
    if isinstance(v, str) and len(v) > 20000:
        return v[:20000] + f"...<{len(v)} chars>"
    return v


def oracle():
    try:
        out = subprocess.run(["osascript", "-l", "JavaScript", os.path.join(HERE, "oracle.js")],
                             capture_output=True, text=True, timeout=20)
        return json.loads(out.stdout.strip())
    except Exception as e:  # noqa: BLE001
        return {"error": repr(e)}


class MCP:
    def __init__(self, cmd):
        env = dict(os.environ, CUA_TELEMETRY="0", DO_NOT_TRACK="1")
        self.err = open(os.path.join(OUT, f"{ENGINE}-stderr.log"), "w")
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=self.err, env=env, text=True, bufsize=1)
        self.q, self.n = queue.Queue(), 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            line = line.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except ValueError:
                TRANSCRIPT.write(json.dumps({"nonjson_stdout": line[:2000]}) + "\n")
                continue
            TRANSCRIPT.write(json.dumps({"in": elide(msg)}) + "\n"); TRANSCRIPT.flush()
            if "method" in msg and "id" in msg:  # server->client request: we support none
                self._send({"jsonrpc": "2.0", "id": msg["id"],
                            "error": {"code": -32601, "message": "not supported by spike client"}})
            elif "id" in msg:
                self.q.put(msg)

    def _send(self, msg):
        TRANSCRIPT.write(json.dumps({"out": msg}) + "\n"); TRANSCRIPT.flush()
        self.p.stdin.write(json.dumps(msg) + "\n"); self.p.stdin.flush()

    def request(self, method, params, timeout=90):
        self.n += 1
        rid = self.n
        self._send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        end = time.time() + timeout
        while time.time() < end:
            try:
                msg = self.q.get(timeout=max(0.1, end - time.time()))
            except queue.Empty:
                break
            if msg.get("id") == rid:
                return msg
        raise TimeoutError(f"{method} got no reply in {timeout}s")

    def notify(self, method, params=None):
        self._send({"jsonrpc": "2.0", "method": method, **({"params": params} if params else {})})

    def call(self, name, args, timeout=90):
        """Returns (ok, text, result). ok = JSON-RPC success and not isError."""
        try:
            msg = self.request("tools/call", {"name": name, "arguments": args}, timeout)
        except Exception as e:  # noqa: BLE001
            return False, f"EXC {e!r}", {}
        if "error" in msg:
            return False, json.dumps(msg["error"]), {}
        res = msg.get("result", {})
        text = "\n".join(c.get("text", "") for c in res.get("content", []) if c.get("type") == "text")
        if res.get("structuredContent") is not None:
            text += "\n" + json.dumps(res["structuredContent"])
        return not res.get("isError", False), text, res

    def close(self):
        try:
            self.p.stdin.close(); self.p.wait(timeout=10)
        except Exception:  # noqa: BLE001
            self.p.kill()


def walk(v):
    if isinstance(v, dict):
        yield v
        for x in v.values():
            yield from walk(x)
    elif isinstance(v, list):
        for x in v:
            yield from walk(x)


def jsons_in(text, res):
    """Every JSON object reachable from structuredContent and from text blocks that parse as JSON."""
    objs = []
    if res.get("structuredContent") is not None:
        objs.append(res["structuredContent"])
    for c in res.get("content", []):
        if c.get("type") == "text":
            try:
                objs.append(json.loads(c["text"]))
            except (ValueError, KeyError):
                pass
    return [d for o in objs for d in walk(o)]


def textedit_windows_cua(m):
    ok, text, res = m.call("list_windows", {"app": "TextEdit"})
    wins = [d for d in jsons_in(text, res) if "window_id" in d and "pid" in d]
    return ok, wins, text


def textedit_windows_pb(m):
    ok, text, res = m.call("window", {"action": "list", "app": "TextEdit"})
    ids = set()
    for d in jsons_in(text, res):
        for k in ("window_id", "windowID", "windowId"):
            if isinstance(d.get(k), int) and d[k] > 0:
                ids.add(d[k])
    # Text form: 5. "Untitled" [ID: 41, ON-SCREEN, Bounds: ..., Observation: combined_eligible]
    # Only windows Peekaboo marks combined_eligible have an AX tree (the others are menu-bar strips etc.).
    combined = {int(x) for x in re.findall(r"\[ID: (\d+),[^\]]*combined_eligible", text)}
    return ok, sorted(combined or ids), text


def run_task(name, fn, results):
    before = oracle()
    t0 = time.time()
    try:
        ok, detail = fn()
    except Exception as e:  # noqa: BLE001
        ok, detail = False, f"EXC {e!r}"
    secs = round(time.time() - t0, 2)
    after = oracle()
    moved = None
    if "mouse" in before and "mouse" in after:
        moved = abs(before["mouse"]["x"] - after["mouse"]["x"]) > 1 or abs(before["mouse"]["y"] - after["mouse"]["y"]) > 1
    front_changed = before.get("frontmost_bundle") != after.get("frontmost_bundle")
    results.append({"task": name, "pass": bool(ok), "seconds": secs, "pointer_moved": moved,
                    "frontmost_changed": front_changed, "before": before, "after": after,
                    "detail": (detail or "")[:4000]})
    print(f"[{ENGINE}] {name}: {'PASS' if ok else 'FAIL'} {secs}s pointer_moved={moved} "
          f"frontmost {before.get('frontmost')}->{after.get('frontmost')} :: {(detail or '')[:300]}", flush=True)


def wait_count_above(n, secs=8):
    end = time.time() + secs
    while time.time() < end:
        o = oracle()
        if o.get("textedit_windows", 0) > n:
            return o
        time.sleep(0.4)
    return oracle()


def cua_tasks(m, results):
    st = {}

    def t1():
        ok, wins, text = textedit_windows_cua(m)
        if not wins:
            return False, "list_windows found no TextEdit window: " + text[:1500]
        st["pid"] = wins[0]["pid"]
        st["ids"] = {w["window_id"] for w in wins}
        st["wid"] = max(wins, key=lambda w: (w.get("z_index") or 0))["window_id"]
        ok, text, res = m.call("get_window_state", {
            "pid": st["pid"], "window_id": st["wid"], "tree_format": "elements",
            "screenshot_out_file": os.path.join(OUT, "cua-driver-t1-window.png")})
        n = sum(1 for d in jsons_in(text, res) if "element_token" in d)
        return ok and n > 0, f"pid={st['pid']} window={st['wid']} elements_with_token={n} :: {text[:1500]}"

    def t2():
        n0 = oracle().get("textedit_windows", 0)
        ok, text, _ = m.call("invoke_menu", {"pid": st["pid"], "window_id": st["wid"], "path": ["File", "New"]})
        o = wait_count_above(n0)
        _, wins, _ = textedit_windows_cua(m)
        new = [w["window_id"] for w in wins if w["window_id"] not in st["ids"]]
        st["new"] = new[0] if new else None
        grew = o.get("textedit_windows", 0) > n0
        return ok and grew and bool(new), f"call_ok={ok} oracle_windows {n0}->{o.get('textedit_windows')} new_window={new} :: {text[:1500]}"

    def t3():
        wid = st.get("new") or st["wid"]
        ok, text, res = m.call("get_window_state", {"pid": st["pid"], "window_id": wid,
                                                    "tree_format": "elements", "include_screenshot": False})
        token = None
        for d in jsons_in(text, res):
            if "element_token" in d and re.search(r"text ?area|textview", str(d.get("role", "")), re.I):
                token = d["element_token"]; break
        args = {"pid": st["pid"], "window_id": wid, "text": LINE}
        if token:
            args["element_token"] = token
        ok1, t_type, _ = m.call("type_text", args)
        time.sleep(0.5)
        ok2, t_read, res2 = m.call("get_window_state", {"pid": st["pid"], "window_id": wid,
                                                        "tree_format": "elements", "include_screenshot": False})
        seen = LINE in t_read
        return seen, f"tool_verdict_ok={ok1} token={token} type_ok={ok1} readback_contains_line={seen} :: type: {t_type[:800]} :: read: {t_read[:1200]}"

    for name, fn in (("1 read window state", t1), ("2 File > New", t2), ("3 type + read back", t3)):
        run_task(name, fn, results)


def pb_tasks(m, results):
    st = {}

    def find_snapshot(text):
        mm = re.search(r"ps1_[0-9a-f]{32}", text)
        return mm.group(0) if mm else None

    def find_textarea(text, res):
        for d in jsons_in(text, res):
            role = str(d.get("role", "")) + " " + str(d.get("role_description", d.get("roleDescription", "")))
            if re.search(r"text ?area|textview", role, re.I) and isinstance(d.get("id"), str):
                return d["id"]
        lines = text.splitlines()
        for i, ln in enumerate(lines):
            if re.search(r"text ?area|textview", ln, re.I) and i + 1 < len(lines) and re.search(r"\d+ found", ln):
                return lines[i + 1].split()[0]
        return None

    def t1():
        ok, ids, text = textedit_windows_pb(m)
        st["ids"] = set(ids)
        st["wid"] = ids[0] if ids else None
        args = {"app_target": "TextEdit", "path": os.path.join(OUT, "peekaboo-t1-window.png")}
        if st["wid"]:
            args["window_id"] = st["wid"]
        ok, text, res = m.call("see", args, timeout=120)
        snap = find_snapshot(text)
        return ok and bool(snap), f"windows={ids} snapshot={snap} :: {text[:1500]}"

    def t2():
        n0 = oracle().get("textedit_windows", 0)
        ok, text, _ = m.call("menu", {"action": "click", "app": "com.apple.TextEdit", "path": "File > New"})
        if not ok:  # exact selector may be the shown name
            ok, text2, _ = m.call("menu", {"action": "click", "app": "TextEdit", "path": "File > New"})
            text += "\n--retry with app=TextEdit--\n" + text2
        o = wait_count_above(n0)
        _, ids, _ = textedit_windows_pb(m)
        new = [i for i in ids if i not in st["ids"]]
        st["new"] = new[0] if new else None
        grew = o.get("textedit_windows", 0) > n0
        return ok and grew, f"call_ok={ok} oracle_windows {n0}->{o.get('textedit_windows')} new_window={new} :: {text[:1500]}"

    def t3():
        args = {"app_target": "TextEdit", "fresh": True}
        if st.get("new"):
            args["window_id"] = st["new"]
        ok, text, res = m.call("see", args, timeout=120)
        snap, elem = find_snapshot(text), find_textarea(text, res)
        targs = {"text": LINE}
        if snap:
            targs["snapshot"] = snap
        if elem:
            targs["on"] = elem
        ok1, t_type, _ = m.call("type", targs)
        time.sleep(0.5)
        rargs = {"app_target": "TextEdit", "fresh": True}
        if st.get("new"):
            rargs["window_id"] = st["new"]
        ok2, t_read, _ = m.call("inspect_ui", rargs, timeout=120)
        seen = LINE in t_read
        if not seen:
            ok3, t_read2, _ = m.call("see", rargs, timeout=120)
            seen = LINE in t_read2
            t_read += "\n--see--\n" + t_read2
        return seen, f"tool_verdict_ok={ok1} snapshot={snap} element={elem} type_ok={ok1} readback_contains_line={seen} :: type: {t_type[:800]} :: read: {t_read[:1200]}"

    for name, fn in (("1 read window state", t1), ("2 File > New", t2), ("3 type + read back", t3)):
        run_task(name, fn, results)


def main():
    results, meta = [], {"engine": ENGINE, "command": CMD, "line": LINE}
    t0 = time.time()
    m = MCP(CMD)
    try:
        init = m.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                        "clientInfo": {"name": "kwant-s1-spike", "version": "0"}}, timeout=180)
        meta["startup_seconds"] = round(time.time() - t0, 2)
        meta["server_info"] = init.get("result", {}).get("serverInfo")
        m.notify("notifications/initialized")
        tl = m.request("tools/list", {}, timeout=60)
        tools = tl.get("result", {}).get("tools", [])
        json.dump(tools, open(os.path.join(OUT, f"{ENGINE}-tools.json"), "w"), indent=1)
        meta["tools"] = sorted(t["name"] for t in tools)
        print(f"[{ENGINE}] startup {meta['startup_seconds']}s, {len(tools)} tools: {meta['tools']}", flush=True)
        if ENGINE == "cua-driver":
            ok, text, _ = m.call("check_permissions", {})
            meta["check_permissions"] = text[:3000]
            print(f"[{ENGINE}] check_permissions ok={ok}: {text[:600]}", flush=True)
            cua_tasks(m, results)
        else:
            ok, text, _ = m.call("permissions", {}) if "permissions" in meta["tools"] else (None, "", {})
            meta["permissions"] = text[:3000]
            print(f"[{ENGINE}] permissions ok={ok}: {text[:600]}", flush=True)
            pb_tasks(m, results)
    except Exception as e:  # noqa: BLE001
        meta["fatal"] = repr(e)
        print(f"[{ENGINE}] FATAL {e!r}", flush=True)
    finally:
        m.close()
    # Engine-independent read-back through Apple Events (informational; may be denied by TCC).
    try:
        ae = subprocess.run(["osascript", "-e", 'tell application "TextEdit" to get text of every document'],
                            capture_output=True, text=True, timeout=15)
        meta["applescript_documents"] = (ae.stdout + ae.stderr).strip()[:1000]
    except Exception as e:  # noqa: BLE001
        meta["applescript_documents"] = repr(e)
    meta["results"] = results
    json.dump(meta, open(os.path.join(OUT, f"{ENGINE}-results.json"), "w"), indent=1)


main()
