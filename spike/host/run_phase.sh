#!/usr/bin/env bash
# run_phase.sh PHASE: run the 3 TextEdit tasks with `cua-driver mcp --direct` spawned by the host app.
# The host is launched by LaunchServices (open), so it is the responsible process for TCC.
set -uo pipefail
PHASE="$1"; D="$OUT/$PHASE"; mkdir -p "$D" /tmp/kproof; rm -f /tmp/kproof/exit
PY="$(command -v python3)"; REPO="$(pwd -P)"
cat > /tmp/kproof/run.sh <<RUN
export PATH=/usr/bin:/bin:/usr/sbin:/sbin CUA_TELEMETRY=0 DO_NOT_TRACK=1
{ echo "pid=\$\$ ppid=\$PPID"; ps -o pid,ppid,comm -p \$\$ -p \$PPID; sudo -n launchctl procinfo \$\$ 2>&1 | grep -i -E 'responsible|^program|path' ; } > "$D/process.txt" 2>&1
"$PY" "$REPO/spike/run_tasks.py" cua-driver "$D" -- "$APP/Contents/Helpers/cua-driver" mcp --direct > "$D/run.log" 2>&1
echo "run_tasks exit=\$?" >> "$D/run.log"
RUN
open -g -W -n "$APP"
cat /tmp/kproof/exit 2>/dev/null | tee "$D/host-exit.txt"
cat "$D/process.txt" "$D/run.log" | tail -60
{ echo "CuaDriver processes after phase:"; pgrep -lf -i cuadriver || echo none; pgrep -lf cua-driver || echo "no cua-driver left"; } | tee "$D/procs-after.txt"
"$APP/Contents/Helpers/cua-driver" stop >/dev/null 2>&1 || true
osascript -e 'tell application "TextEdit" to quit saving no' || killall TextEdit || true
sleep 2; open -g -a TextEdit; sleep 4; open -a Finder; sleep 2
