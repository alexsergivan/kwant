#!/usr/bin/env bash
set -uo pipefail
OUT="$1"; mkdir -p "$OUT"
# shellcheck source=spike/common.sh
source spike/common.sh
FX="$HOME/spike-fixtures"
[ -f "$FX/doc.txt" ] || python3 spike/fixtures.py "$FX"
build_checks || exit 1
dev="$(xcode-select -p)"; echo "${dev%/Contents/Developer}" > "$FX/xcode-path"
one() { killall "System Settings" 2>/dev/null; echo "::group::$1"; checks "$1" "$OUT" "$FX" 320; screencapture -x "$OUT/$1-screen.png" || true; echo "::endgroup::"; }
one share
one saved; pkill -x TextEdit || true
one mailsender
one mailsent; pkill -x Mail || true
# what the server got: a send that looked done but never arrived would show here
python3 - <<'PY' | tee "$OUT/mail-server.txt" || true
import imaplib
for who in ("ana", "sam"):
    m = imaplib.IMAP4("127.0.0.1", 143)
    m.login(who, "spikepw")
    print(who, "inbox messages:", m.select("INBOX", readonly=True)[1][0].decode())
    m.logout()
PY
one bigtable
one finder
one ide-vscode
one ide-xcode
# a second display, if the runner will make one
if clang -fobjc-arc -framework Cocoa spike/vdisplay.m -o /tmp/vdisplay; then
  nohup /tmp/vdisplay > "$OUT/vdisplay.log" 2>&1 &
  vd=$!
  sleep 8
  cat "$OUT/vdisplay.log"
  one displays
  kill "$vd" 2>/dev/null || true
fi
pkill -x TextEdit || true
python3 spike/report.py "$OUT" | tee "$OUT/report.txt"
