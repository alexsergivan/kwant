#!/usr/bin/env bash
# A mail server on this runner only, one message in it, and Mail set up to read it.
set -euo pipefail
OUT="$1"; mkdir -p "$OUT"
# shellcheck source=spike/common.sh
source spike/common.sh
FX="$HOME/spike-fixtures"
python3 spike/fixtures.py "$FX"
curl -fsSL --proto '=https' --retry 3 -o /tmp/greenmail.jar \
  https://repo1.maven.org/maven2/com/icegreen/greenmail-standalone/2.1.3/greenmail-standalone-2.1.3.jar
echo "$GREENMAIL_SHA  /tmp/greenmail.jar" | shasum -a 256 -c -
sudo nohup "$(command -v java)" -Dgreenmail.setup.all -Dgreenmail.hostname=127.0.0.1 \
  -Dgreenmail.users=sam:spikepw@mail.test,ana:spikepw@mail.test -jar /tmp/greenmail.jar > "$OUT/greenmail.log" 2>&1 &
for _ in $(seq 1 30); do nc -z 127.0.0.1 25 && nc -z 127.0.0.1 993 && break; sleep 1; done
python3 - "$FX/mail.eml" <<'PY'
import smtplib, sys
with smtplib.SMTP("127.0.0.1", 25) as s:
    s.sendmail("ana@mail.test", ["sam@mail.test"], open(sys.argv[1], "rb").read())
PY
# trust the server's own certificate, so Mail doesn't stop at it
echo | openssl s_client -connect 127.0.0.1:993 2>/dev/null | openssl x509 > /tmp/greenmail.pem || true
[ -s /tmp/greenmail.pem ] && sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain /tmp/greenmail.pem || echo "certificate not trusted"
build_checks
checks mailsetup "$OUT" "$FX" 330
pkill -x Mail || true
