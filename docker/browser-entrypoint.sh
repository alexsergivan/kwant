#!/bin/sh
# Keep Chromium and its private network proxy in the same supervised container.
set -eu
# Chromium keeps its own user agent: a --user-agent flag empties the client hints a real Chrome
# fills, and Google refuses sign-in on that. kwant takes the headless token out over DevTools
# with the browser's own client hints (src/sandbox/identity.rs). AutomationControlled off keeps
# navigator.webdriver false while the debugging port is open.
set -- --headless=new --no-sandbox --disable-dev-shm-usage \
  --disable-blink-features=AutomationControlled \
  --remote-debugging-port=9223 --remote-allow-origins='*' \
  --window-size=1280,800 --user-data-dir=/tmp/kwnt-chromium
# Optional proxy for the browser's traffic (KWNT_BROWSER_PROXY=socks5://host:port or http://host:port).
# Kwant's own services and private ranges skip it; KWNT_BROWSER_PROXY_BYPASS adds hosts.
# Never print the value: only whether it was taken.
if [ -n "${KWNT_BROWSER_PROXY:-}" ]; then
  case "$KWNT_BROWSER_PROXY" in
    socks5://*|socks5h://*|http://*|https://*) ;;
    *) echo "KWNT_BROWSER_PROXY: expected socks5://host:port or http://host:port" >&2; exit 2 ;;
  esac
  case "$KWNT_BROWSER_PROXY" in
    *@*|*' '*|*';'*|*'"'*) echo "KWNT_BROWSER_PROXY: credentials and spaces are not supported" >&2; exit 2 ;;
  esac
  bypass="laya;kwnt;browser;localhost;127.0.0.0/8;10.0.0.0/8;172.16.0.0/12;192.168.0.0/16;169.254.0.0/16"
  extra=$(printf '%s' "${KWNT_BROWSER_PROXY_BYPASS:-}" | tr ',' ';')
  [ -z "$extra" ] || bypass="$bypass;$extra"
  set -- "$@" "--proxy-server=$KWNT_BROWSER_PROXY" "--proxy-bypass-list=$bypass"
  echo "browser proxy: on (${KWNT_BROWSER_PROXY%%://*})"
fi
chromium "$@" about:blank &
chrome_pid=$!
# max-children caps forked copies so a connection leak runs out of room loudly (ECONNREFUSED) well
# before it exhausts the container's processes/threads and takes Chromium down with it (#753). No
# timeout: a site guard or download connection sitting idle is normal, not stuck.
socat TCP-LISTEN:9222,fork,reuseaddr,max-children=64 TCP:127.0.0.1:9223 &
proxy_pid=$!

# POSIX sh has no `wait -n`: poll until either dies. If socat alone dies (its own fork limit, say)
# the container must not stay "Up" with nothing answering on 9222 while Chromium runs on: that
# left `docker restart: unless-stopped` with nothing to restart, and kwant's own "Restart browser"
# can only reset its connection, not bring the bridge back.
shutting_down=0
on_signal() { shutting_down=1; kill "$chrome_pid" "$proxy_pid" 2>/dev/null || true; }
trap on_signal INT TERM

while kill -0 "$chrome_pid" 2>/dev/null && kill -0 "$proxy_pid" 2>/dev/null; do
  sleep 1
done
kill "$chrome_pid" "$proxy_pid" 2>/dev/null || true

[ "$shutting_down" -eq 1 ] && exit 0
if kill -0 "$chrome_pid" 2>/dev/null; then
  echo "browser-entrypoint: the 9222 bridge (socat) died; exiting so Docker restarts the container" >&2
else
  echo "browser-entrypoint: chromium died; exiting so Docker restarts the container" >&2
fi
exit 1
