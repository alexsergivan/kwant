"""ln6 probe (never merge): link time vs the whole test build, from scripts/ln6/cc's log."""
import os, sys
log, t0, t1 = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
rows = []
for line in open(log):
    s, e, rc, out = (line.rstrip("\n").split(" ", 3) + [""])[:4]
    rows.append((int(s), int(e), int(rc), out))
deps = [r for r in rows if "/deps/" in r[3] and not r[3].endswith((".o", ".so"))]
other = [r for r in rows if r not in deps]
def union(rs):
    tot, cur = 0, None
    for s, e, *_ in sorted(rs):
        if cur is None or s > cur[1]:
            if cur: tot += cur[1] - cur[0]
            cur = [s, e]
        else:
            cur[1] = max(cur[1], e)
    return tot + (cur[1] - cur[0] if cur else 0)
wall = max(t1 - t0, 1)
lines = [
    f"test build wall: {wall:.0f} s",
    f"links into target/debug/deps: {len(deps)}, summed {sum(e - s for s, e, *_ in deps) / 1e9:.0f} s, "
    f"wall with >=1 link running {union(deps) / 1e9:.0f} s ({union(deps) / 1e9 / wall:.0%} of the build)",
    f"other cc calls: {len(other)}, summed {sum(e - s for s, e, *_ in other) / 1e9:.0f} s",
    f"first link at +{(min(s for s, *_ in deps) / 1e9 - t0) if deps else 0:.0f} s",
]
print("\n".join(lines))
if os.environ.get("GITHUB_STEP_SUMMARY"):
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
        f.write("### ln6 link probe\n\n" + "\n".join(f"- {l}" for l in lines) + "\n")
