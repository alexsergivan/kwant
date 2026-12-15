#!/usr/bin/env bash
# Dev-only: does a BMad ticket tree written by kwant's BMad Framework pass BMad's own tickets.py?
#
#   scripts/bmad_tree_check.sh <project-root> _bmad-output/epic-<slug>
#
# Runs `tickets.py status` at v7.2.1 (the pack's pin) and at v7.1.0 (an older BMad a project may still have),
# then v7.2.1's `tickets.py trace` (v7.1.0 has none) and `spec_lint.py --fail-on-findings` on the container.
# Ends with RESULT PASS or RESULT FAIL, and exits 0 or 1.
# On first use it downloads tickets.py, frontmatter.py and (v7.2.1) spec_lint.py from github.com at the pinned
# commits into ${XDG_CACHE_HOME:-~/.cache}/kwant/bmad-check/ and refuses any file whose sha256 differs. Not run in CI.
# Needs python3 >= 3.11 with PyYAML. v7.1.0 loads frontmatter.py from <project-root>/_bmad/scripts/, so
# when that file is missing the script puts it there for the run and removes it again. A project with no _bmad/
# at all (a fresh Dev-mode run, before the person merges the repo-files PR) gets the pack's repo/_bmad/config.toml
# the same way.
set -u

if [ $# -ne 2 ]; then
  echo "usage: $0 <project-root> _bmad-output/epic-<slug>" >&2
  exit 2
fi
ROOT=$(cd "$1" 2>/dev/null && pwd) || { echo "no such folder: $1" >&2; exit 2; }
CONTAINER=$2
case "$CONTAINER" in
  /* | *..*) echo "give the container relative to the project root, e.g. _bmad-output/epic-<slug>" >&2; exit 2 ;;
esac
[ -d "$ROOT/$CONTAINER" ] || { echo "no such folder: $ROOT/$CONTAINER" >&2; exit 2; }
python3 -c 'import sys, yaml; sys.exit(sys.version_info < (3, 11))' 2>/dev/null \
  || { echo "needs python3 >= 3.11 with PyYAML (pip install pyyaml)" >&2; exit 2; }

CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/kwant/bmad-check
RAW=https://raw.githubusercontent.com/bmad-code-org/BMAD-METHOD
# version commit tickets.py-sha256 frontmatter.py-sha256; the pack's pin first
PINS="v7.2.1 5b9138e610fb5f9d16e302b4be3f5f031f440864 d3cee30d72a44a3f82516cd7ac2ac0b7a8ef314fe51896201171bc527acc933d 8fde5bcdae46eb172a06face521b23b8cc883db1a56e71533efa5572154620ec
v7.1.0 d3861524fe06d70d3acfe28e993b6671f50ee022 da5e4f2273970086a772298321e0c1353aea53a22c50f9cdac1d07bc1db3e678 8fde5bcdae46eb172a06face521b23b8cc883db1a56e71533efa5572154620ec"
SPEC_LINT_SHA=09b89ef6cd5e51ae918cca81533bcc079d64014b1f964b9f11a9ef87a1aceac4

fetch() { # dest url sha256
  if [ ! -s "$1" ]; then
    curl -fsSL "$2" -o "$1.part" || { echo "download failed: $2" >&2; rm -f "$1.part"; return 1; }
    mv "$1.part" "$1"
  fi
  if [ "$(sha256sum "$1" | cut -d' ' -f1)" != "$3" ]; then
    echo "sha256 mismatch, removed: $1" >&2
    rm -f "$1"
    return 1
  fi
}

while read -r tag commit tsha fsha; do
  mkdir -p "$CACHE/$tag"
  fetch "$CACHE/$tag/tickets.py" "$RAW/$commit/skills/method/bmod-method/scripts/tickets.py" "$tsha" || exit 2
  fetch "$CACHE/$tag/frontmatter.py" "$RAW/$commit/skills/core-tools/bmad/scripts/frontmatter.py" "$fsha" || exit 2
done <<<"$PINS"
# spec_lint.py imports frontmatter.py from its own folder, so it sits beside v7.2.1's copy
fetch "$CACHE/v7.2.1/spec_lint.py" "$RAW/5b9138e610fb5f9d16e302b4be3f5f031f440864/skills/method/bmod-method/scripts/spec_lint.py" "$SPEC_LINT_SHA" || exit 2

PUT_FM=
PUT_DIR=
PUT_BMAD=
cleanup() {
  [ -n "$PUT_FM" ] && rm -f "$PUT_FM"
  [ -n "$PUT_DIR" ] && rmdir "$PUT_DIR" 2>/dev/null
  [ -n "$PUT_BMAD" ] && rm -rf "$PUT_BMAD"
  [ -n "${OUT:-}" ] && rm -f "$OUT"
}
trap cleanup EXIT
if [ ! -d "$ROOT/_bmad" ]; then
  # The BMad Framework writes only _bmad-output/. _bmad/ comes from `bmad setup` or the repo-files pull request
  # Dev mode offers, so a fresh run's repo has none: stand the pack's own repo/_bmad/config.toml in for this check.
  SRC=$(cd "$(dirname "$0")/.." && pwd)/packs/methods/bmad/repo/_bmad/config.toml
  [ -s "$SRC" ] || { echo "no _bmad/ in $ROOT, and no $SRC to stand in for it" >&2; exit 2; }
  mkdir "$ROOT/_bmad" || exit 2
  PUT_BMAD=$ROOT/_bmad
  cp "$SRC" "$ROOT/_bmad/config.toml" || exit 2
  echo "(no _bmad/ in the project: using packs/methods/bmad/repo/_bmad/config.toml for this check, removed after)"
fi
if [ ! -s "$ROOT/_bmad/scripts/frontmatter.py" ]; then
  [ -d "$ROOT/_bmad/scripts" ] || { mkdir "$ROOT/_bmad/scripts" && PUT_DIR=$ROOT/_bmad/scripts; }
  cp "$CACHE/v7.1.0/frontmatter.py" "$ROOT/_bmad/scripts/frontmatter.py" && PUT_FM=$ROOT/_bmad/scripts/frontmatter.py
fi

OUT=$(mktemp)
rc=0
for tag in v7.2.1 v7.1.0; do
  echo "== $tag status"
  (cd "$ROOT" && DO_NOT_TRACK=1 python3 -I -B "$CACHE/$tag/tickets.py" status "$CONTAINER") >"$OUT" 2>&1
  r=$?
  head -c 600 "$OUT"; echo
  echo "exit $r"
  [ $r = 0 ] || rc=1
done

echo "== v7.2.1 trace"
(cd "$ROOT" && DO_NOT_TRACK=1 python3 -I -B "$CACHE/v7.2.1/tickets.py" trace "$CONTAINER") >"$OUT" 2>&1
python3 -I - "$OUT" <<'PY' || rc=1
import json, sys
text = open(sys.argv[1]).read()
try:
    d = json.loads(text)
except ValueError:
    print(text[:600])
    sys.exit(1)
keys = ("uncovered_ids", "dangling_covers", "covers_drift", "dangling_invariants", "missing_context", "plan_coverage")
print("clean", d.get("clean"), {k: d[k] for k in keys if k in d})
sys.exit(0 if d.get("clean") is True else 1)
PY

echo "== v7.2.1 spec_lint"
(cd "$ROOT" && DO_NOT_TRACK=1 python3 -I -B "$CACHE/v7.2.1/spec_lint.py" --fail-on-findings "$CONTAINER") >"$OUT" 2>&1
r=$?
python3 -I - "$OUT" <<'PY'
import json, sys
text = open(sys.argv[1]).read()
try:
    d = json.loads(text)
except ValueError:
    print(text[:600])
    sys.exit(0)
print("files_checked", d.get("files_checked"), "skipped", len(d.get("files_skipped", [])), "findings", len(d.get("findings", [])))
for f in d.get("findings", [])[:20]:
    print(f"  {f['file']}:{f['line']} {f['rule']}: {f['message']}")
PY
echo "exit $r"
[ $r = 0 ] || rc=1

echo "RESULT $([ $rc = 0 ] && echo PASS || echo FAIL)"
exit $rc
