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
  killall "System Settings" 2>/dev/null
  harness "$mode" "$OUT" "$FX" 480
  screencapture -x "$OUT/$mode-screen.png" || true
  case "$mode" in
    textedit) pkill -x TextEdit ;;
    safari) pkill -x Safari ;;
    chrome) pkill -f "Google Chrome.app" ;;
    notes) pkill -x Notes ;;
    mail) pkill -x Mail ;;
    vscode) pkill -9 -f "Visual Studio Code.app" ;; # all at once, or it shows a crash dialog
    slack) pkill -f "Slack.app" ;;
  esac
  sleep 2
  echo "::endgroup::"
done
# VS Code once more with its own screen reader support switched on, to see whether the text shows
sed -i '' 's/}$/,"editor.accessibilitySupport":"on"}/' "$code/settings.json"
mkdir -p "$OUT/vscode-a11y"
echo "::group::vscode-a11y"
harness vscode "$OUT/vscode-a11y" "$FX" 480
screencapture -x "$OUT/vscode-a11y/vscode-screen.png" || true
pkill -9 -f "Visual Studio Code.app"
sed -i '' 's/,"editor.accessibilitySupport":"on"}$/}/' "$code/settings.json"
echo "::endgroup::"
python3 spike/report.py "$OUT" | tee "$OUT/report.txt"
