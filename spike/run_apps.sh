#!/usr/bin/env bash
set -uo pipefail
OUT="$1"; mkdir -p "$OUT"
# shellcheck source=spike/common.sh
source spike/common.sh
build_harness || exit 1
FX="$HOME/spike-fixtures"
[ -f "$FX/doc.txt" ] || python3 spike/fixtures.py "$FX"
code="$HOME/Library/Application Support/Code/User"
mkdir -p "$code"
echo '{"security.workspace.trust.enabled":false,"workbench.startupEditor":"none","telemetry.telemetryLevel":"off","update.mode":"none","workbench.tips.enabled":false,"chat.disableAIFeatures":true}' > "$code/settings.json"
defaults write com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false
defaults write com.apple.TextEdit RichText -int 0

for mode in textedit safari chrome notes mail vscode slack; do
  echo "::group::$mode"
  harness "$mode" "$OUT" "$FX" 480
  screencapture -x "$OUT/$mode-screen.png" || true
  case "$mode" in
    textedit) pkill -x TextEdit ;;
    safari) pkill -x Safari ;;
    chrome) pkill -f "Google Chrome.app" ;;
    notes) pkill -x Notes ;;
    mail) pkill -x Mail ;;
    vscode) pkill -f "Visual Studio Code.app" ;;
    slack) pkill -f "Slack.app" ;;
  esac
  sleep 2
  echo "::endgroup::"
done
python3 spike/report.py "$OUT" | tee "$OUT/report.txt"
