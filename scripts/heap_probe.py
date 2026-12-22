#!/usr/bin/env python3
"""THROWAWAY (probe draft "[probe, never merge] heap-growth-find", never merged): where main's debug heap grew.

For one debug kwnt it does what fresh-machine's memory runs do (perf_budget.one_run: empty HOME and data folder, fake
claude, a bare PATH, one bot, one "hi", registry sync off) and reads memory "30 s after start":
- 3 plain runs: RssAnon, threads, SQLite connections (open fds on kwnt.db), anon mappings from smaps.
- 1 run under heaptrack, SIGKILLed at the reading so heaptrack's "leaked" list is the heap live at that moment.
It also counts the schema objects SQLite holds per connection (sqlite_master by type).
Usage: heap_probe.py KWNT OUT_DIR
"""
import json
import os
import signal
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import perf_budget as pb  # noqa: E402

IDLE = 30


def descendant_kwnt(parent):
    """The kwnt process under heaptrack's launcher script (a descendant whose comm is kwnt)."""
    todo, seen = [parent], set()
    while todo:
        pid = todo.pop()
        seen.add(pid)
        for entry in os.listdir("/proc"):
            if not entry.isdigit() or int(entry) in seen:
                continue
            try:
                stat = Path(f"/proc/{entry}/stat").read_text()
            except OSError:
                continue
            comm, rest = stat[stat.index("(") + 1:stat.rindex(")")], stat[stat.rindex(")") + 2:].split()
            if int(rest[1]) == pid:
                if comm == "kwnt":
                    return int(entry)
                todo.append(int(entry))
    return None


def smaps_anon(pid):
    """Anon mappings by kind: [heap], [stack], unnamed (thread stacks and glibc arenas), in MB of Anonymous."""
    # kwnt makes itself non-dumpable (harden_process), so its smaps and fds belong to root: read them with sudo
    out, cur = {}, None
    text = subprocess.run(["sudo", "-n", "cat", f"/proc/{pid}/smaps"], capture_output=True, text=True).stdout
    for line in text.splitlines():
        parts = line.split()
        if "-" in parts[0] and len(parts) >= 5 and not parts[0].endswith(":"):
            name = parts[5] if len(parts) > 5 else ""
            cur = name if name in ("[heap]", "[stack]") else ("" if not name else None)
            if cur == "":
                cur = "unnamed"
        elif cur and parts[0] == "Anonymous:":
            kb = int(parts[1])
            d = out.setdefault(cur, {"mb": 0.0, "maps": 0, "over_1mb": 0})
            d["mb"] += kb / 1024
            d["maps"] += 1
            d["over_1mb"] += kb > 1024
    return {k: {**v, "mb": round(v["mb"], 2)} for k, v in out.items()}


def db_fds(pid, data):
    links = subprocess.run(["sudo", "-n", "find", f"/proc/{pid}/fd", "-type", "l", "-printf", "%l\\n"],
                           capture_output=True, text=True).stdout.splitlines()
    return sum(1 for t in links if t.startswith(str(data)) and t.endswith(".db"))


def schema_counts(data):
    counts = {}
    for db in sorted(Path(data).rglob("*.db")):
        try:
            con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
            rows = con.execute("SELECT type, count(*), sum(length(sql)) FROM sqlite_master GROUP BY type").fetchall()
            con.close()
        except sqlite3.Error as e:
            rows = [("error", str(e), 0)]
        counts[str(db.relative_to(data))] = {t: {"n": n, "sql_bytes": b} for t, n, b in rows}
    return counts


def one(kwnt, out, under_heaptrack, tag):
    root = Path(tempfile.mkdtemp(prefix="heap-probe-"))
    home, binp, data = pb.make_machine(root)
    port = pb.free_port()
    # the same env as perf_budget.one_run's memory runs (registry: a dead port, so no sync happens)
    env = {"HOME": str(home), "PATH": str(binp), "KWNT_DATA_DIR": str(data), "KWNT_HOST": "127.0.0.1",
           "KWNT_PORT": str(port), "KWNT_MCP_REGISTRY_URL": "http://127.0.0.1:9"}
    cmd = [str(kwnt), "serve", "--no-laya"]
    if under_heaptrack:
        # heaptrack's launcher is a shell script that needs more than the bare PATH
        env["PATH"] = f"{binp}:/usr/bin:/bin"
        cmd = ["heaptrack", "-o", str(out / "kwnt-idle")] + cmd
    proc = subprocess.Popen(cmd, env=env, stdout=open(out / f"kwnt-{tag}.log", "w"), stderr=subprocess.STDOUT,
                            cwd=str(root), start_new_session=True)
    events = None
    try:
        t_up = pb.wait_health(port, 300)
        if t_up is None:
            raise RuntimeError("kwnt never answered /api/health")
        code, bot = pb.request(port, "POST", "/api/kwants", {"name": "Clio", "title": "Tester", "persona_prompt": "Test persona",
                                                             "avatar_sprite": "s", "driver_type": "api", "preferred_model": "claude"})
        events = pb.Events(port)
        events.kwant = bot["id"]
        events.ready.wait(10)
        pb.request(port, "POST", "/api/chat/send", {"kwant_id": bot["id"], "prompt": "hi", "sender_id": "user"})
        events.seen.wait(120)
        time.sleep(max(0.0, t_up + IDLE - time.perf_counter()))
        pid = descendant_kwnt(proc.pid) if under_heaptrack else proc.pid
        status = Path(f"/proc/{pid}/status").read_text()
        reading = {"tag": tag, "replied": events.first_text is not None, "split": pb.rss_split(status),
                   "threads": int(next(l.split()[1] for l in status.splitlines() if l.startswith("Threads:")))}
        for key, fn in (("db_fds", lambda: db_fds(pid, data)), ("smaps_anon", lambda: smaps_anon(pid))):
            try:
                reading[key] = fn()
            except Exception as e:  # noqa: BLE001  (a probe: keep the heap reading whatever happens)
                reading[key] = f"error: {e!r}"
        if under_heaptrack:
            os.kill(pid, signal.SIGKILL)
            proc.wait(600)
        reading["schema"] = schema_counts(data)
        print(json.dumps(reading), flush=True)
        return reading
    finally:
        try:
            os.killpg(proc.pid, signal.SIGTERM if not under_heaptrack else signal.SIGKILL)
            proc.wait(10)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            pass
        if events:
            events.close()


def main():
    kwnt, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    plain = [one(kwnt, out, False, f"plain{i}") for i in (1, 2, 3)]
    traced = one(kwnt, out, True, "heaptrack")
    summary = {"anon_median_mb": statistics.median(r["split"]["anon_mb"] for r in plain), "plain": plain, "heaptrack": traced}
    (out / "reading.json").write_text(json.dumps(summary, indent=2))
    print("anon median", summary["anon_median_mb"], "threads", [r["threads"] for r in plain],
          "db_fds", [r["db_fds"] for r in plain], flush=True)


if __name__ == "__main__":
    main()
