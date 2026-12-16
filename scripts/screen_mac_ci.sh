#!/usr/bin/env bash
# screen-control on a real Mac (.github/workflows/screen-mac.yml): runs tests/screen_mac_test.rs as an
# app, with the real pinned cua-driver beside it, before and after macOS lets that app in.
#
#   scripts/screen_mac_ci.sh <test binary> <output folder>
#
# Why an app: macOS gives Accessibility and Screen Recording to the app that started a program, and a
# CI step's own shell already has both. Started through LaunchServices (`open`), the test binary is
# that app, as kwant is in kwant.app, and the helper it starts asks in its name.
#
# It writes to the Mac's own privacy database (TCC.db), which needs SIP off, so it runs only on a
# GitHub runner that is thrown away afterwards.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] && [ "$(uname -s)" = Darwin ] \
  || { echo "only for a GitHub-hosted Mac runner: it changes the Mac's privacy database" >&2; exit 1; }

BIN="$1"; OUT="$2"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ID=si.kwant.screentest
APP="$HOME/Applications/kwant-screen-test.app"
TCC="/Library/Application Support/com.apple.TCC/TCC.db"
mkdir -p "$OUT"

# The helper: the pinned release, checked before anything is unpacked. Never Cua's install.sh.
# shellcheck source=packaging/cua-driver/pin
source "$HERE/packaging/cua-driver/pin"
work="$(mktemp -d)"
curl -fsSL --proto '=https' --retry 3 -o "$work/cua.tgz" \
  "https://github.com/trycua/cua/releases/download/cua-driver-rs-v$CUA_DRIVER_VERSION/$CUA_DRIVER_ASSET"
echo "$CUA_DRIVER_SHA256  $work/cua.tgz" | shasum -a 256 -c -
tar -xzf "$work/cua.tgz" -C "$work" "${CUA_DRIVER_ASSET%.tar.gz}/cua-driver"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN" "$APP/Contents/MacOS/screen-test"
cp "$work/${CUA_DRIVER_ASSET%.tar.gz}/cua-driver" "$APP/Contents/MacOS/cua-driver"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$ID</string>
  <key>CFBundleName</key><string>Screen test</string>
  <key>CFBundleExecutable</key><string>screen-test</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force -s - "$APP"
codesign --verify --strict "$APP"

# One empty plain-text TextEdit window in the background, Finder in front
defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false
defaults write com.apple.TextEdit RichText -int 0
open -g -a TextEdit; sleep 4; open -a Finder; sleep 2

# Runs one test as the app. `open` doesn't hand on its exit code, so the log says whether it passed.
phase() {
  local name="$1" log="$OUT/$1.log"
  echo "::group::$name"
  : > "$log"
  perl -e 'alarm shift; exec @ARGV' 420 \
    open -g -W -n --stdout "$log" --stderr "$log" --env RUST_BACKTRACE=1 "$APP" \
    --args --ignored --exact "$name" --nocapture --test-threads=1 || echo "open: exit $?"
  screencapture -x "$OUT/$name.png" || true
  cat "$log"
  echo "::endgroup::"
  pkill -f "$APP/Contents/MacOS/" || true
  grep -q "^test result: ok. 1 passed; 0 failed" "$log" || { echo "::error::$name didn't pass"; return 1; }
}

failed=0
phase without_the_persons_permission_nothing_happens || failed=1

# What a person does in System Settings: Accessibility and Screen Recording for this app, nothing
# else. Bound to its signature, as macOS binds a real grant. The rows are the ones the S3a proof
# (run 49615577756 attempt 4) wrote and took a real picture with: Accessibility's event-posting
# row (PostEvent) too, and macOS 15's screen-capture approval. Without that approval run
# 49679478816 read the window's controls but got no picture.
codesign -d -r- "$APP" 2>&1 | sed -n 's/^\(# \)\{0,1\}designated => //p' > "$work/req.txt"
test -s "$work/req.txt"
csreq -r "$work/req.txt" -b "$work/req.bin"
hex="$(xxd -p "$work/req.bin" | tr -d '\n')"
for service in kTCCServiceAccessibility kTCCServiceScreenCapture kTCCServicePostEvent; do
  sudo sqlite3 -cmd ".timeout 30000" "$TCC" "INSERT OR REPLACE INTO access
    (service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags,indirect_object_identifier_type,indirect_object_identifier,last_modified)
    VALUES('$service','$ID',0,2,4,1,X'$hex',0,0,'UNUSED',strftime('%s','now'));"
done
sudo sqlite3 "$TCC" "SELECT service,client,auth_value FROM access WHERE client='$ID';" | tee "$OUT/tcc.txt"
# macOS 15 asks again about screen capture per app, apart from TCC: this is the person's "Allow"
approvals="$HOME/Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
mkdir -p "$(dirname "$approvals")"
defaults write "$approvals" "$ID" -dict kScreenCaptureApprovalLastAlerted -date "3024-01-01 00:00:00 +0000" \
  kScreenCaptureApprovalLastUsed -date "3024-01-01 00:00:00 +0000"
killall -HUP replayd 2>/dev/null || true
sudo killall tccd || true
killall tccd || true
sleep 2

phase with_both_permissions_a_bot_works_in_textedit_and_stop_ends_it || failed=1
# What macOS said about this app's access, for a run that fails on it
log show --last 10m --style compact \
  --predicate "subsystem == \"com.apple.TCC\" OR process == \"replayd\" OR eventMessage CONTAINS \"$ID\"" \
  2>/dev/null | grep -i -E "screentest|ScreenCapture|PostEvent|replayd" | tail -300 > "$OUT/macos-access.log" || true
exit "$failed"
