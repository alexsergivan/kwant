import json, pathlib, sys, collections

out = pathlib.Path(sys.argv[1])

def s(d):
    return f"{d.get('p50')}/{d.get('p95')}" if d and d.get("n") else "-"

def grades(points, k):
    c = collections.Counter(p.get(k) for p in points if p.get(k))
    return " ".join(f"{g}:{n}" for g, n in sorted(c.items())) or "-"

def match(points, k):
    have = [p for p in points if p.get("key")]
    return f"{sum(1 for p in have if p.get(k))}/{len(have)}"

for f in sorted(out.glob("*.json")):
    r = json.loads(f.read_text())
    if not isinstance(r, dict) or "mode" not in r or r["mode"] == "keys":
        continue
    if f.name.endswith("-driver-state.json"):
        continue
    if r["mode"] not in ("textedit", "safari", "chrome", "notes", "mail", "vscode", "slack"):
        print(f"\n=== {r['mode']}\n" + json.dumps(r, indent=1, ensure_ascii=False))
        continue
    pts = r.get("points", [])
    print(f"\n=== {r['mode']} {r.get('app_version', '')} ax={r.get('axTrusted')} screen={r.get('screenAccess')} lines={r.get('fixture_lines_visible')} scale={r.get('scale')} {r.get('error', '')}{' TIMEOUT' if r.get('timeout') else ''}")
    for k in ("cold_first", "cold_after_4s"):
        c = r.get(k, [])
        print(f"  {k}: element text {match(c, 'text_match')} deep {match(c, 'deep_text_match')} roles {dict(collections.Counter(p.get('role') for p in c))}")
    print(f"  opt_in {r.get('opt_in')}")
    print(f"  hit ms {s(r.get('hit_ms'))}  top-window {s(r.get('top_window_lookup_ms'))}  deepen {s(r.get('deepen_extra_ms'))}")
    print(f"  match hit {match(pts, 'text_match')} deep {match(pts, 'deep_text_match')} line {match(pts, 'line_text_match')}")
    print(f"  marks: hit [{grades(pts, 'grade')}] deep [{grades(pts, 'deep_grade')}] line [{grades(pts, 'line_grade')}]")
    print(f"  roles {dict(collections.Counter(p.get('deep_role') for p in pts))}")
    print(f"  overlay {r.get('overlay')}")
    rd = r.get("read", {})
    print(f"  read ms {s(r.get('read_ms'))} has-line {rd.get('has_pointed_line')}/{rd.get('reads')} truncated {rd.get('truncated')} tables-not-listed {rd.get('tables_not_listed')} nodes {s(rd.get('nodes'))} chars {s(rd.get('chars'))} fixture-lines {s(rd.get('fixture_lines_in_text'))} pw-leaks {rd.get('password_leaks')} secure-skipped {rd.get('secure_fields_skipped')}")
    for k in ("capture_ocr_1x", "capture_ocr_2x"):
        c = r.get(k)
        if c:
            print(f"  {k}: capture {s(c['capture_ms'])} ocr {s(c['ocr_ms'])} total {s(c['total_ms'])} recognised {c['lines_recognised']}/{c['lines_in_region']} mem {c['memory_mb']}")
    a = r.get("ocr_accurate_1x")
    if a:
        print(f"  accurate 1x: {s(a['ocr_ms'])} recognised {a['lines_recognised']}/{a['lines_in_region']}; first capture {r.get('first_capture_with_content_list_ms')}")
    d = r.get("driver", {})
    print(f"  driver start {d.get('start_to_initialized_ms')} first read {d.get('start_first_read_ms')} {d.get('error', '')}")
    for k in ("read_200", "read_2000"):
        x = d.get(k)
        if x:
            print(f"    {k}: ms {s(x['ms'])} bytes {s(x['bytes'])} rows {x['rows']} truncated {x['truncated']} lines {x['fixture_lines_in_rows']} pw {x['password_leak']} hit {x['hit_in_memory']}")
    print(f"    screenshot only {s(d.get('screenshot_only_ms'))} written {d.get('screenshot_written')}")
    pv = r.get("private")
    if pv:
        print(f"  private: focused title {pv.get('focused_title')!r} id {pv.get('focused_identifier')!r}")
        for k in ("normal_ax", "both_ax"):
            for w in pv.get(k, []):
                print(f"    {k}: " + json.dumps({a: b for a, b in w.items() if a != 'subtree'}))
                for m in w.get("subtree", [])[:60]:
                    print(f"        {m}")
        print(f"    cg normal {pv.get('normal_cg')}\n    cg both {pv.get('both_cg')}")
