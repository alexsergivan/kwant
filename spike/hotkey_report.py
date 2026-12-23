import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
trials = json.loads((out / "keys.json").read_text()).get("trials", [])
events = []
for line in (out / "app.log").read_text().splitlines():
    a = line.split()
    if len(a) == 2 and a[0] in ("P", "R", "H", "T") and a[1].isdigit():
        events.append((a[0], int(a[1])))
THRESHOLD = 275
groups = {}
for i, t in enumerate(trials):
    start = t["down_ns"] - 5_000_000
    end = trials[i + 1]["down_ns"] - 5_000_000 if i + 1 < len(trials) else 1 << 63
    ev = [e for e in events if start <= e[1] < end]
    g = groups.setdefault((t["kind"], t["hold_ms"]), [])
    pr = [n for k, n in ev if k == "P"]
    rl = [n for k, n in ev if k == "R"]
    g.append({"sent": (t["up_ns"] - t["down_ns"]) / 1e6, "P": len(pr), "R": len(rl),
              "lat": (pr[0] - t["down_ns"]) / 1e6 if pr else None,
              "measured": (rl[0] - pr[0]) / 1e6 if pr and rl else None,
              "rlat": (rl[0] - t["up_ns"]) / 1e6 if rl else None,
              "H": any(k == "H" for k, _ in ev), "T": any(k == "T" for k, _ in ev)})

def q(xs, p):
    xs = sorted(x for x in xs if x is not None)
    return round(xs[min(len(xs) - 1, int(p * len(xs)))], 1) if xs else None

print(f"events {len(events)} trials {len(trials)} threshold {THRESHOLD} ms")
for (kind, ms), g in groups.items():
    print(f"{kind:>26} {ms:>5} ms n={len(g)} pressed={sum(x['P'] for x in g)} released={sum(x['R'] for x in g)} "
          f"hold={sum(x['H'] for x in g)} tap={sum(x['T'] for x in g)} "
          f"sent p50 {q([x['sent'] for x in g], .5)} measured p50 {q([x['measured'] for x in g], .5)} "
          f"[{q([x['measured'] for x in g], 0)}..{q([x['measured'] for x in g], 1)}] "
          f"press-latency p50/p95 {q([x['lat'] for x in g], .5)}/{q([x['lat'] for x in g], .95)} "
          f"release-latency p50 {q([x['rlat'] for x in g], .5)}")
