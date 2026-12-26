#!/usr/bin/env python3
"""PROOF ONLY, never merge. Runs the two tests that failed in CI many times, half with main's comparison and half with the
fixed one, four at a time as nextest does, and checks what each too-early read saw."""
import collections, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

exe, runs = sys.argv[1], int(sys.argv[2])
TESTS = ["a_waiting_routine_the_person_no_longer_wants_never_runs", "a_waiting_routine_still_waits_after_a_restart_and_runs_once"]


def one(i):
    rule, test = ("old", "new")[i % 2], TESTS[i // 2 % 2]
    p = subprocess.run([exe, "--exact", test, "--nocapture"], env={**os.environ, "PASS_RULE": rule}, text=True,
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=300)
    if "1 passed" not in p.stdout and "1 failed" not in p.stdout:
        sys.exit("the test did not run:\n" + p.stdout)
    seen = re.findall(r"ACCEPTED same_ms=(\w+) step=(\w+).*", p.stdout)
    return rule, test, p.returncode, seen, p.stdout


n = collections.Counter()
bad = []
with ThreadPoolExecutor(4) as pool:
    for rule, test, code, seen, out in pool.map(one, range(runs)):
        n[rule, "runs"] += 1
        n[rule, "passes accepted"] += len(seen)
        n[rule, "accepted with start = end"] += sum(s == "true" for s, _ in seen)
        if code == 0:
            continue
        n[rule, "failed"] += 1
        empty = "failed: []" in out
        same = bool(seen) and seen[-1][0] == "true"
        n[rule, "failed: History empty, last pass start = end" if empty and same else "failed: ANOTHER WAY"] += 1
        bad.append((rule, test, out))
for rule, test, out in bad[:12] + [b for b in bad[12:] if b[0] == "new"][:10]:
    lines = [l for l in out.splitlines() if re.search("ACCEPTED|panicked|left|right", l)]
    print(f"--- {rule} {test}\n" + "\n".join(l[:300] for l in lines[-6:]))
print("\nSUMMARY")
for k in sorted(n):
    print(f"{k[0]}: {k[1]}: {n[k]}")
ok = n["old", "failed"] > 0 and n["new", "failed"] == 0 and n["old", "failed: ANOTHER WAY"] == 0
print("PROVED" if ok else "NOT PROVED")
sys.exit(0 if ok else 1)
