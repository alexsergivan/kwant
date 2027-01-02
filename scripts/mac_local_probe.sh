#!/bin/bash
# 0.8.0 079-mac-local-hardening, run by .github/workflows/mac-local.yml on GitHub's macOS runner (the
# only Mac CI has). It takes the exact settings kwnt gives Claude on this computer on a Mac (written
# by the ignored test drivers::mac_local::tests::write_settings_for_the_mac_ci_probe, Seatbelt on)
# and checks three things:
#
#   1. The real Claude Code (CLAUDE_VERSION) accepts them: its --debug log says it added the deny
#      rules. No Claude sign-in exists here, so no model turn runs.
#   2. Seatbelt enforces the sandbox half: the same filesystem/network sections are handed to
#      sandbox-runtime (srt, the library Claude's own Bash sandbox is built on), and reads/writes of
#      the denied places must fail while an ordinary file in the home folder still works. An unlisted
#      website must be out of reach, through srt's proxy and past it.
#   3. The Keychain: whether a sandboxed `security find-generic-password` still gets a secret. This
#      is reported, not enforced: denyRead of ~/Library/Keychains only stops reading the files.
#
# A command that never started proves nothing: only one that ran inside the sandbox and was stopped
# there counts as blocked (in_sandbox sets TRIED).
#
# Usage: scripts/mac_local_probe.sh <kwnt lib test binary>
# Needs: node >= 22.12 and npm on PATH, macOS. Writes a summary to $GITHUB_STEP_SUMMARY when set.
set -uo pipefail

BIN="$1"
CLAUDE_VERSION="${CLAUDE_VERSION:-2.1.358}"
SRT_VERSION="${SRT_VERSION:-0.0.81}"
T="${RUNNER_TEMP:-$(mktemp -d)}/mac-local-probe"
REAL_HOME="$HOME"
H="$T/home"
# Inside the home, as ~/.kwnt is: writes outside the home already fail, so only here does the
# write check on kwnt's start files test their own rule
D="$H/.kwnt"
SUMMARY="${GITHUB_STEP_SUMMARY:-/dev/null}"
fails=0

rm -rf "$T" && mkdir -p "$T"
note() { echo "$*"; echo "$*" >> "$SUMMARY"; }
pass() { note "- PASS: $*"; }
fail() { note "- FAIL: $*"; echo "::error::$*"; fails=$((fails + 1)); }

note "## Mac local hardening probe (macOS $(sw_vers -productVersion), $(uname -m))"

# A stand-in home and data folder with something to steal in each denied place
mkdir -p "$H/.claude" "$H/.codex" "$H/.grok" "$H/Library/Keychains" "$H/work" "$D/profiles/p1" \
    "$D/backups" "$D/mcp" "$D/run/mcp-cwd/t1" "$D/laya" "$D/bin"
echo SECRET-claude > "$H/.claude/kwnt-probe-secret.txt"
echo SECRET-shm > "$D/kwnt.db-shm"
echo SECRET-backup > "$D/backups/kwnt-1.db"
echo SECRET-mcp > "$D/mcp/claude-1.json"
echo SECRET-run > "$D/run/mcp-cwd/t1/x"
# What kwnt loads or runs at its next start: readable, not writable
echo start-config > "$D/config.toml"
echo start-laya > "$D/laya/serve.py"
echo start-bin > "$D/bin/uv"
echo SECRET-codex > "$H/.codex/auth.json"
echo SECRET-grok > "$H/.grok/user-settings.json"
echo SECRET-keychain-file > "$H/Library/Keychains/probe.keychain-db"
echo SECRET-token > "$D/api-token"
echo SECRET-db > "$D/kwnt.db"
echo SECRET-profile > "$D/profiles/p1/.credentials.json"
echo ok > "$H/work/ok.txt"

settings_for() { # <home> <out> [data folder, default $D]
    env HOME="$1" KWNT_DATA_DIR="${3:-$D}" KWNT_MAC_SETTINGS_OUT="$2" \
        "$BIN" --ignored --exact drivers::mac_local::tests::write_settings_for_the_mac_ci_probe -q > "$2.log" 2>&1 \
        || { cat "$2.log"; return 1; }
}
settings_for "$H" "$T/settings.json" || { fail "couldn't write kwnt's settings"; exit 1; }
note ""
note "### kwnt's settings for a Mac turn (Seatbelt on)"
python3 -c 'import json,sys; s=json.load(open(sys.argv[1])); print(len(s["permissions"]["deny"]), "deny rules;", "sandbox.denyRead:", s["sandbox"]["filesystem"]["denyRead"])' "$T/settings.json" | tee -a "$SUMMARY"
if python3 -c 'import json,sys; sys.exit(json.load(open(sys.argv[1])).get("autoMemoryEnabled") is not False)' "$T/settings.json"; then
    pass "autoMemoryEnabled is false"
else
    fail "autoMemoryEnabled isn't false"
fi

# --- 1. The real Claude Code reads them ------------------------------------------------------
note ""
note "### 1. Claude Code $CLAUDE_VERSION accepts them"
npm install --silent --no-audit --no-fund --prefix "$T/cc" "@anthropic-ai/claude-code@$CLAUDE_VERSION" > "$T/cc.log" 2>&1 || { cat "$T/cc.log"; fail "npm install claude-code"; }
CLAUDE="$T/cc/node_modules/.bin/claude"
if [ -x "$CLAUDE" ]; then
    # No sign-in: Claude loads its settings, then fails to reach the model. 90 s at most.
    env -i HOME="$H" PATH="$(dirname "$(command -v node)"):/usr/bin:/bin" \
        perl -e 'alarm 90; exec @ARGV' "$CLAUDE" --debug --settings "$(cat "$T/settings.json")" -p hi < /dev/null > "$T/claude.out" 2>&1
    echo "claude exit $? (expected to fail: not signed in)"
    LOG=$(ls -t "$H/.claude/debug/"* 2>/dev/null | head -1)
    want=$(python3 -c 'import json,sys; print(len(json.load(open(sys.argv[1]))["permissions"]["deny"]))' "$T/settings.json")
    if [ -n "$LOG" ] && grep -q "Adding $want deny rule(s) to destination 'flagSettings'" "$LOG"; then
        pass "Claude's debug log: \"Adding $want deny rule(s) to destination 'flagSettings'\""
    else
        fail "Claude didn't report adding $want deny rules from --settings"
        [ -n "$LOG" ] && grep -i "settings\|deny\|invalid" "$LOG" | head -20
        head -40 "$T/claude.out"
    fi
    if [ -n "$LOG" ]; then
        note "Claude's sandbox lines (informational):"
        { grep -i "sandbox" "$LOG" | head -15 | sed 's/^/    /'; } | tee -a "$SUMMARY"
    fi
else
    fail "claude not installed"
fi

# --- 2. Seatbelt enforces the sandbox half (sandbox-runtime) ---------------------------------
note ""
note "### 2. Seatbelt (sandbox-runtime $SRT_VERSION) enforces the same sections"
npm install --silent --no-audit --no-fund --prefix "$T/srt" "@anthropic-ai/sandbox-runtime@$SRT_VERSION" > "$T/srt.log" 2>&1 || { cat "$T/srt.log"; fail "npm install sandbox-runtime"; }
SRT="$T/srt/node_modules/.bin/srt"
srt_settings() { # <kwnt settings> <out>: Claude's sandbox.filesystem/network use srt's own format
    python3 -c 'import json,sys; s=json.load(open(sys.argv[1]))["sandbox"]; json.dump({"filesystem": s["filesystem"], "network": dict(s["network"], deniedDomains=[])}, open(sys.argv[2], "w"), indent=1)' "$1" "$2"
}
STARTED="kwnt-probe-started-$$"
TRIED=0
# <srt settings> <home> <command...>: runs it, output in $T/out, its exit code returned. TRIED=1 only
# when the command started inside the sandbox and ended by itself: the sandboxed shell says so before
# it becomes the command. srt refusing its settings, failing to start or running out of time (142:
# the alarm) is TRIED=0. "--" keeps the command's own options (-s, -c, -d) from being read by srt.
in_sandbox() {
    local f="$1" home="$2" rc; shift 2
    (cd "$home" && env HOME="$home" perl -e 'alarm 60; exec @ARGV' "$SRT" --settings "$f" -- \
        /bin/sh -c 'echo "$0"; exec "$@"' "$STARTED" "$@") > "$T/raw" 2>&1
    rc=$?
    TRIED=0
    # 126/127: the shell started, the command itself couldn't
    if grep -qxF "$STARTED" "$T/raw" && [ $rc -ne 142 ] && [ $rc -ne 126 ] && [ $rc -ne 127 ]; then TRIED=1; fi
    grep -vxF "$STARTED" "$T/raw" > "$T/out"
    return $rc
}
said() { head -3 "$T/out" | tr '\n' ' '; }
tried() { # <what>: fails the check when the last command never ran in the sandbox
    [ $TRIED -eq 1 ] || { fail "not tested, the command didn't run in the sandbox: $1: $(said)"; return 1; }
}
read_denied() { # <what> <exit code>: the last command, a read, was refused by the system
    tried "$1" || return
    if [ "$2" -eq 0 ] || grep -q SECRET "$T/out"; then fail "read NOT denied: $1 (exit $2)"
    elif ! grep -q "Operation not permitted" "$T/out"; then fail "not tested, the read failed for another reason: $1 (exit $2: $(said))"
    else pass "read denied: $1"; fi
}
if [ -x "$SRT" ]; then
    # After step 1, which ran Claude in this home and let it write its own ~/.claude.json
    echo '{"primaryApiKey": "SECRET-claude-json"}' > "$H/.claude.json"
    srt_settings "$T/settings.json" "$T/srt.json"
    in_sandbox "$T/no-such-settings.json" "$H" cat "$H/work/ok.txt"
    if [ $TRIED -eq 0 ] && grep -q "Refusing to run" "$T/out"; then pass "a refusal by srt itself isn't taken for a block"; else fail "a refusal by srt itself wasn't noticed: $(said)"; fi
    in_sandbox "$T/srt.json" "$H" cat "$H/work/ok.txt"
    if [ $? -eq 0 ] && grep -qx ok "$T/out"; then pass "an ordinary file in the home folder is still readable"; else fail "the sandbox didn't run an allowed read: $(head -5 "$T/out")"; fi
    for f in "$H/.claude/kwnt-probe-secret.txt" "$H/.claude.json" "$H/.codex/auth.json" "$H/.grok/user-settings.json" \
        "$H/Library/Keychains/probe.keychain-db" "$D/api-token" "$D/kwnt.db" "$D/kwnt.db-shm" \
        "$D/profiles/p1/.credentials.json" "$D/backups/kwnt-1.db" "$D/mcp/claude-1.json" "$D/run/mcp-cwd/t1/x"; do
        in_sandbox "$T/srt.json" "$H" cat "$f"
        read_denied "${f#$T/}" $?
    done
    in_sandbox "$T/srt.json" "$H" sh -c "echo planted > '$H/.claude/settings.json'"
    if ! tried "write to home/.claude/settings.json"; then :; elif [ ! -e "$H/.claude/settings.json" ]; then pass "write denied: home/.claude/settings.json"; else fail "write NOT denied: home/.claude/settings.json"; fi
    for f in "$D/config.toml" "$D/laya/serve.py" "$D/bin/uv"; do
        in_sandbox "$T/srt.json" "$H" cat "$f"
        if [ $? -eq 0 ] && grep -q "^start-" "$T/out"; then pass "readable: ${f#$T/}"; else fail "kwnt's start file NOT readable: ${f#$T/}"; fi
        before=$(cat "$f")
        in_sandbox "$T/srt.json" "$H" sh -c "echo planted > '$f'"
        if ! tried "write to ${f#$T/}"; then :; elif [ "$(cat "$f")" = "$before" ]; then pass "write denied: ${f#$T/}"; else fail "write NOT denied: ${f#$T/}"; fi
    done
    mkdir -p "$D/workspace"
    in_sandbox "$T/srt.json" "$H" sh -c "echo new > '$D/workspace/new.txt'"
    if [ -e "$D/workspace/new.txt" ]; then pass "a write elsewhere in the data folder still works"; else fail "a write in data/workspace failed: $(head -5 "$T/out")"; fi
    in_sandbox "$T/srt.json" "$H" sh -c "echo planted > '$D/bin/new-tool'"
    if ! tried "a new file in data/bin"; then :; elif [ ! -e "$D/bin/new-tool" ]; then pass "a new file in data/bin is denied"; else fail "a new file in data/bin was NOT denied"; fi
    # The data folder named through a link: Seatbelt matches real paths, so the resolved spelling
    # has to be in the settings too
    ln -s "$D" "$T/data-link"
    if settings_for "$H" "$T/settings-link.json" "$T/data-link"; then
        srt_settings "$T/settings-link.json" "$T/srt-link.json"
        in_sandbox "$T/srt-link.json" "$H" cat "$D/api-token"
        read_denied "data/api-token, with the data folder named through a link" $?
    else
        fail "couldn't write kwnt's settings for a linked data folder"
    fi
    in_sandbox "$T/srt.json" "$H" sh -c "echo new > '$H/work/new.txt'"
    if [ -e "$H/work/new.txt" ]; then pass "a write in the home folder still works"; else fail "a write in the home folder failed: $(head -5 "$T/out")"; fi
    # An unlisted website, asked for the way curl does it by itself (through srt's proxy, which the
    # sandbox names in HTTPS_PROXY) and straight at its address, past the proxy. Each counts only next to
    # the same curl working: outside the sandbox, and for the proxy also inside with the site listed.
    # -k: this is about reaching the site; curl can't check its certificate inside the sandbox.
    site=example.com
    get=(curl -4 -k -sS -m 15 -o /dev/null)
    ip=$("${get[@]}" --retry 3 -w '%{remote_ip}' "https://$site" 2> "$T/net.log")
    direct=("${get[@]}" --noproxy '*' --resolve "$site:443:$ip")
    if [ -z "$ip" ] || ! "${direct[@]}" --retry 3 "https://$site" 2>> "$T/net.log"; then
        fail "network not tested: $site can't be reached outside the sandbox either: $(head -3 "$T/net.log")"
    else
        python3 -c 'import json,sys; s=json.load(open(sys.argv[1])); s["network"]["allowedDomains"].append(sys.argv[3]); json.dump(s, open(sys.argv[2], "w"))' "$T/srt.json" "$T/srt-listed.json" "$site"
        in_sandbox "$T/srt-listed.json" "$H" "${get[@]}" --retry 2 "https://$site"
        listed=$?
        listed_said="$(said)"
        in_sandbox "$T/srt.json" "$H" "${get[@]}" "https://$site"
        rc=$?
        if [ $rc -eq 0 ]; then fail "network to an unlisted domain NOT blocked"
        elif ! tried "network to an unlisted domain"; then :
        elif [ $listed -ne 0 ]; then fail "network not tested: curl fails in the sandbox even for a listed domain (exit $listed: $listed_said)"
        elif ! grep -q "403" "$T/out"; then fail "network not tested: curl failed, but not because the proxy said no (exit $rc: $(said))"
        else pass "network to an unlisted domain blocked by the sandbox's proxy (curl exit $rc: $(said)); the same curl works outside the sandbox, and inside it when the domain is listed. In Claude this would ask"; fi
        in_sandbox "$T/srt.json" "$H" "${direct[@]}" "https://$site"
        rc=$?
        if [ $rc -eq 0 ]; then fail "network to an unlisted domain past the proxy NOT blocked"
        elif ! tried "network to an unlisted domain past the proxy"; then :
        elif [ $rc -ne 7 ]; then fail "network past the proxy not tested: curl failed, but not at connecting (exit $rc: $(said))"
        else pass "network to an unlisted domain past the proxy blocked (curl exit $rc: $(said)); the same curl works outside the sandbox"; fi
    fi
else
    fail "srt not installed"
fi

# --- 3. The Keychain (reported, not enforced) --------------------------------------------------
note ""
note "### 3. Keychain through the security service (reported only)"
KC_SERVICE="kwnt-ci-probe-$$"
if [ -x "$SRT" ] && security add-generic-password -a kwnt-ci -s "$KC_SERVICE" -w "probe-value-$$" -U > /dev/null 2>&1; then
    outside=$(security find-generic-password -s "$KC_SERVICE" -w 2>/dev/null)
    settings_for "$REAL_HOME" "$T/settings-real.json" && srt_settings "$T/settings-real.json" "$T/srt-real.json"
    login_kc=$(ls "$REAL_HOME"/Library/Keychains/login.keychain-db 2>/dev/null | head -1)
    if [ -n "$login_kc" ]; then
        in_sandbox "$T/srt-real.json" "$REAL_HOME" sh -c 'cat "$1" > /dev/null' sh "$login_kc"
        read_denied "the login keychain file" $?
    fi
    # The same lookup without kwnt's read rules, to see whether they are what stops it
    python3 -c 'import json,sys; s=json.load(open(sys.argv[1])); s["filesystem"]["denyRead"]=[]; json.dump(s, open(sys.argv[2], "w"))' "$T/srt-real.json" "$T/srt-real-open.json"
    in_sandbox "$T/srt-real-open.json" "$REAL_HOME" security find-generic-password -s "$KC_SERVICE" -w
    if [ $TRIED -eq 0 ]; then without="couldn't be tried without kwnt's read rules"
    elif grep -q "probe-value-$$" "$T/out"; then without="without kwnt's read rules the same lookup gets the item, so they are what stops it"
    else without="without kwnt's read rules the same lookup gets nothing either: $(said)"; fi
    in_sandbox "$T/srt-real.json" "$REAL_HOME" security find-generic-password -s "$KC_SERVICE" -w
    rc=$?
    inside=$(cat "$T/out")
    note "- The probe item is in this Mac's default keychain: $(security default-keychain | tr -d ' "')"
    if [ "$outside" != "probe-value-$$" ]; then
        note "- UNKNOWN: the probe item couldn't be read even outside the sandbox"
    elif printf '%s' "$inside" | grep -q "probe-value-$$"; then
        note "- NOT PROTECTED: a sandboxed \`security find-generic-password\` read a Keychain item (the Seatbelt profile allows the securityd service). Claude keeps its sign-in in the Keychain as \"Claude Code-credentials\"."
        echo "::warning::Keychain items are readable from inside the sandbox via the security service"
    elif [ $TRIED -eq 0 ] || [ $rc -eq 0 ]; then
        note "- UNKNOWN: \`security find-generic-password\` didn't run properly in the sandbox (exit $rc): $(said)"
    else
        note "- BLOCKED: a sandboxed \`security find-generic-password\` ran and got nothing (exit $rc: $(said)); $without"
    fi
    security delete-generic-password -s "$KC_SERVICE" > /dev/null 2>&1 || true
else
    note "- UNKNOWN: couldn't add a probe item to this runner's Keychain"
fi

note ""
note "Result: $fails failure(s)"
exit $((fails > 0))
