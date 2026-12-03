#!/usr/bin/env python3
"""cold-start-ratio-red throwaway (Juno): on one runner, interleave kwnt cold starts of two release builds (A = main
right after the ratio gate landed, B = main now), each with and without the bot browser, rotating the order every round.
Each sample records whether Chrome processes of an earlier sample were still alive when it started. Writes exp.json."""
import json, os, statistics, subprocess, sys, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import perf_budget as pb

def lingering():
    r = subprocess.run(["pgrep", "-f", "--", "perf-budget-"], capture_output=True, text=True)
    return len([l for l in r.stdout.split() if l.strip() and int(l) != os.getpid()])

def main():
    bins = {"A": str(Path(sys.argv[1]).resolve()), "B": str(Path(sys.argv[2]).resolve())}
    browser = pb.find_browser(None)
    out = {"cpu_model": next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "?"),
           "nproc": os.cpu_count(), "browser": browser, "samples": []}
    for b in bins.values():
        subprocess.run([b, "--version"], check=True, capture_output=True)
    variants = [("A", False), ("B", False), ("A", True), ("B", True)]
    prev_browser = None
    for rnd in range(9):
        order = variants[rnd % 4:] + variants[:rnd % 4]
        for name, with_browser in order:
            alive = lingering()
            r = pb.one_run(bins[name], browser if with_browser else None, 30, False, print)
            s = {"round": rnd, "bin": name, "browser": with_browser, "prev_browser": prev_browser, "alive_before": alive,
                 **{k: v for k, v in r.items() if isinstance(v, float)}}
            out["samples"].append(s)
            prev_browser = with_browser
            print(json.dumps({k: (round(v, 4) if isinstance(v, float) else v) for k, v in s.items()}), flush=True)
    def med(sel, key):
        v = [s[key] for s in out["samples"] if sel(s) and key in s]
        return round(statistics.median(v), 4) if v else None
    out["summary"] = {f"{n}{'+br' if br else ''}": {k: med(lambda s: s["bin"] == n and s["browser"] == br, k)
                      for k in ("cold_start_s", "yardstick_s", "cold_start_ratio", "first_reply_ratio")}
                      for n, br in variants}
    out["summary"]["after_browser"] = med(lambda s: s["prev_browser"] is True and not s["browser"], "cold_start_ratio")
    out["summary"]["after_no_browser"] = med(lambda s: s["prev_browser"] is False and not s["browser"], "cold_start_ratio")
    print("CPU", out["cpu_model"], "SUMMARY", json.dumps(out["summary"]))
    Path("exp.json").write_text(json.dumps(out, indent=2))

main()
