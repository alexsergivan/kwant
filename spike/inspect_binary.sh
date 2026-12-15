#!/usr/bin/env bash
# inspect_binary.sh LABEL PATH : size, arch, signature, notarization, Gatekeeper verdict.
LABEL="$1"; P="$2"
echo "## $LABEL: $P"
echo "size_bytes(du -sk *1024): $(( $(du -sk "$P" | cut -f1) * 1024 ))"
[ -f "$P" ] && { echo "file: $(file -b "$P")"; lipo -archs "$P" 2>/dev/null | sed 's/^/archs: /'; }
codesign -dvv "$P" 2>&1 | grep -E '^(Identifier|Format|Authority|TeamIdentifier|Signature|Timestamp|Runtime|Notarization)' || true
echo "codesign --verify --deep --strict: $(codesign --verify --deep --strict "$P" 2>&1 && echo ok)"
echo "designated: $(codesign -d -r- "$P" 2>&1 | grep designated)"
echo "spctl exec: $(spctl -a -vv -t exec "$P" 2>&1 | tr '\n' ' ')"
echo "stapler: $(xcrun stapler validate "$P" 2>&1 | tail -1)"
echo
