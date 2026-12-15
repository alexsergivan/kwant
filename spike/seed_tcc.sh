#!/usr/bin/env bash
# seed_tcc.sh CLIENT CLIENT_TYPE SIGN_TARGET
# Throwaway-runner only: grants Accessibility, Screen Recording and Event Synthesizing (PostEvent)
# in the system TCC.db for one client (client_type 0 = bundle id, 1 = absolute path), bound to the
# client's own designated requirement (csreq), then restarts tccd. Needs SIP off (GitHub macOS images).
set -euo pipefail
CLIENT="$1"; CTYPE="$2"; TARGET="$3"
DB="/Library/Application Support/com.apple.TCC/TCC.db"
csrutil status
REQ="$(codesign -d -r- "$TARGET" 2>&1 | awk -F 'designated => ' '/designated =>/ {print $2; exit}')"
echo "designated requirement: $REQ"
TMP="$(mktemp -d)"; printf '%s\n' "$REQ" > "$TMP/r.txt"
csreq -r "$TMP/r.txt" -b "$TMP/r.bin"
HEX="$(od -An -tx1 -v "$TMP/r.bin" | tr -d ' \n')"
for svc in kTCCServiceAccessibility kTCCServiceScreenCapture kTCCServicePostEvent; do
  sudo sqlite3 -cmd ".timeout 30000" "$DB" "INSERT OR REPLACE INTO access(service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags,indirect_object_identifier_type,indirect_object_identifier,indirect_object_code_identity,last_modified) VALUES('$svc','$CLIENT',$CTYPE,2,4,1,X'$HEX',0,0,'UNUSED',NULL,strftime('%s','now'));"
done
sudo sqlite3 "$DB" "SELECT service,client,client_type,auth_value FROM access WHERE client='$CLIENT';"
# macOS 15 per-app screen-capture reminder: mark it as already shown/used for this client.
PL="$HOME/Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
mkdir -p "$(dirname "$PL")"
defaults write "$PL" "$CLIENT" -dict kScreenCaptureApprovalLastAlerted -date "3024-01-01 00:00:00 +0000" kScreenCaptureApprovalLastUsed -date "3024-01-01 00:00:00 +0000" || true
killall -HUP replayd 2>/dev/null || true
sudo killall tccd 2>/dev/null || true; killall tccd 2>/dev/null || true
sleep 2
