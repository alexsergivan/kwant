#!/usr/bin/env python3
"""cold-start-ratio-red throwaway (Juno): on one runner, interleave cold starts of several release builds of main, each
spawn timed to its first /api/health 200 with a 1 ms poll (perf_budget's own poll is 10 ms), and the CPU yardstick just
before each. Same fresh machine and environment as perf_budget.one_run without a browser. Writes bisect.json.
usage: bisect.py <dir with one sub-folder per build: kwnt + REF>"""
import json, os, signal, statistics, subprocess, sys, tempfile, time, shutil
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import perf_budget as pb

ROUNDS = 15

def cold(kwnt):
    root = Path(tempfile.mkdtemp(prefix="perf-budget-"))
    home, binp, data = pb.make_machine(root)
    port = pb.free_port()
    env = {"HOME": str(home), "PATH": str(binp), "KWNT_DATA_DIR": str(data), "KWNT_HOST": "127.0.0.1", "KWNT_PORT": str(port)}
    yard = pb.yardstick()
    t0 = time.perf_counter()
    proc = subprocess.Popen([kwnt, "serve", "--no-laya"], env=env, stdout=open(root / "kwnt.log", "w"), stderr=subprocess.STDOUT,
                            cwd=str(root), start_new_session=True)
    try:
        end = t0 + 60
        while True:
            try:
                if pb.request(port, "GET", "/api/health", timeout=2)[0] == 200:
                    t = time.perf_counter() - t0
                    break
            except OSError:
                pass
            if time.perf_counter() > end:
                raise TimeoutError("no health in 60 s")
            time.sleep(0.001)
    finally:
        os.killpg(proc.pid, signal.SIGTERM)
        try:
            proc.wait(10)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
        shutil.rmtree(root, ignore_errors=True)
    return t, yard

def main():
    builds = sorted(p for p in Path(sys.argv[1]).iterdir() if (p / "kwnt").exists())
    names = {p.name: (str((p / "kwnt").resolve()), (p / "REF").read_text().strip()) for p in builds}
    out = {"cpu_model": next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "?"),
           "refs": {n: r for n, (_, r) in names.items()}, "samples": []}
    for k, _ in names.values():
        os.chmod(k, 0o755)
        subprocess.run([k, "--version"], check=True, capture_output=True)
        cold(k)  # one warm-up start per build, not recorded
    order = list(names)
    for rnd in range(ROUNDS):
        o = order[rnd % len(order):] + order[:rnd % len(order)]
        for n in o:
            t, y = cold(names[n][0])
            out["samples"].append({"round": rnd, "build": n, "cold_s": t, "yard_s": y, "ratio": t / y})
        print(rnd, flush=True)
    out["summary"] = {n: {"cold_s": round(statistics.median(s["cold_s"] for s in out["samples"] if s["build"] == n), 4),
                          "ratio": round(statistics.median(s["ratio"] for s in out["samples"] if s["build"] == n), 4)} for n in order}
    print("CPU", out["cpu_model"])
    for n in order:
        print(n, names[n][1][:8], out["summary"][n])
    Path("bisect.json").write_text(json.dumps(out, indent=2))

main()
