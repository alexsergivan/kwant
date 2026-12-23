# Shared by the run scripts: build the harness as an app and let macOS in, the way a person would.
# Writes to the Mac's privacy database, so only a thrown-away GitHub runner.
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] && [ "$(uname -s)" = Darwin ] \
  || { echo "only for a GitHub-hosted Mac runner" >&2; exit 1; }

ID=si.kwant.spike
APP="$HOME/Applications/kwant-spike.app"
TCC="/Library/Application Support/com.apple.TCC/TCC.db"
DRIVER_V=0.73.7
DRIVER_SHA=fddbfc2f633e6d9309bc75ef7fd4211368f4ca732cf0dcaccd5c4d5e49b0551c

build_harness() {
  [ -x "$APP/Contents/MacOS/spike" ] && return 0
  local work a
  work="$(mktemp -d)"
  a="cua-driver-rs-$DRIVER_V-darwin-universal.tar.gz"
  curl -fsSL --proto '=https' --retry 3 -o "$work/cua.tgz" \
    "https://github.com/trycua/cua/releases/download/cua-driver-rs-v$DRIVER_V/$a"
  echo "$DRIVER_SHA  $work/cua.tgz" | shasum -a 256 -c -
  tar -xzf "$work/cua.tgz" -C "$work" "${a%.tar.gz}/cua-driver"
  mkdir -p "$APP/Contents/MacOS"
  swiftc -O -swift-version 5 -target arm64-apple-macos14.0 spike/Harness.swift -o "$APP/Contents/MacOS/spike"
  cp "$work/${a%.tar.gz}/cua-driver" "$APP/Contents/MacOS/cua-driver"
  cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$ID</string>
  <key>CFBundleName</key><string>kwant spike</string>
  <key>CFBundleExecutable</key><string>spike</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSUIElement</key><true/>
</dict></plist>
PLIST
  codesign --force -s - "$APP"
  codesign -d -r- "$APP" 2>&1 | sed -n 's/^\(# \)\{0,1\}designated => //p' > "$work/req.txt"
  test -s "$work/req.txt"
  csreq -r "$work/req.txt" -b "$work/req.bin"
  local hex service approvals
  hex="$(xxd -p "$work/req.bin" | tr -d '\n')"
  for service in kTCCServiceAccessibility kTCCServiceScreenCapture kTCCServicePostEvent; do
    sudo sqlite3 -cmd ".timeout 30000" "$TCC" "INSERT OR REPLACE INTO access
      (service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags,indirect_object_identifier_type,indirect_object_identifier,last_modified)
      VALUES('$service','$ID',0,2,4,1,X'$hex',0,0,'UNUSED',strftime('%s','now'));"
  done
  approvals="$HOME/Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
  mkdir -p "$(dirname "$approvals")"
  defaults write "$approvals" "$ID" -dict kScreenCaptureApprovalLastAlerted -date "3024-01-01 00:00:00 +0000" \
    kScreenCaptureApprovalLastUsed -date "3024-01-01 00:00:00 +0000"
  killall -HUP replayd 2>/dev/null || true
  sudo killall tccd || true
  killall tccd || true
  sleep 2
}

# harness <mode> <out dir> <fixtures dir> <seconds>
harness() {
  local mode="$1" out="$2" fx="$3" log="$2/$1.log"
  : > "$log"
  perl -e 'alarm shift; exec @ARGV' "$4" \
    open -g -W -n --stdout "$log" --stderr "$log" "$APP" \
    --args "$mode" "$out" "$APP/Contents/MacOS/cua-driver" "$fx" || echo "open: exit $?"
  cat "$log"
  pkill -f "$APP/Contents/MacOS/" || true
}
