#!/usr/bin/env bash
set -euo pipefail
OUT="$1/hotkey"; mkdir -p "$OUT/load"
# shellcheck source=spike/common.sh
source spike/common.sh
build_harness
( cd spike/hotkey && cargo build --release )
grep -A1 -E 'name = "(global-hotkey|tauri-plugin-global-shortcut|tauri)"' spike/hotkey/Cargo.lock | tee "$OUT/versions.txt"
H="$HOME/Applications/hotkey-spike.app"
mkdir -p "$H/Contents/MacOS"
cp spike/hotkey/target/release/hotkey-spike "$H/Contents/MacOS/"
cat > "$H/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>si.kwant.spike.hotkey</string>
  <key>CFBundleExecutable</key><string>hotkey-spike</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force -s - "$H"

trial_set() { # <out dir>
  : > "$1/app.log"
  open -g -n --stdout "$1/app.log" --stderr "$1/app.log" "$H"
  for _ in $(seq 1 30); do grep -q ready "$1/app.log" && break; sleep 1; done
  open -a TextEdit; sleep 2
  harness keys "$1" "-" 300
  sleep 1
  pkill -x hotkey-spike || true
}
trial_set "$OUT"
# the same with every core busy
pids=()
for _ in $(seq 1 "$(sysctl -n hw.ncpu)"); do yes > /dev/null & pids+=($!); done
trial_set "$OUT/load"
kill "${pids[@]}" || true
python3 spike/hotkey_report.py "$OUT" | tee "$OUT/report.txt"
python3 spike/hotkey_report.py "$OUT/load" | sed 's/^/[loaded] /' | tee "$OUT/load/report.txt"
