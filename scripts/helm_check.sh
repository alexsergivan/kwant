#!/usr/bin/env bash
# Lint and render deploy/helm/kwant the ways people install it, and check what matters in each
# render. Runs on Helm 3 and 4. CI runs it on pull requests that touch the chart (.github/workflows/deploy.yml).
set -euo pipefail
cd "$(dirname "$0")/.."
chart=deploy/helm/kwant
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }
has() { grep -qF -- "$2" "$1" || fail "$3: no '$2' in the render"; }
hasnt() { if grep -qF -- "$2" "$1"; then fail "$3: '$2' is in the render"; fi; }
ingress=(--set ingress.enabled=true --set "ingress.hosts[0].host=kwant.example.com"
  --set "ingress.hosts[0].paths[0].path=/" --set "ingress.hosts[0].paths[0].pathType=Prefix")
tls=(--set "ingress.tls[0].hosts[0]=kwant.example.com" --set "ingress.tls[0].secretName=kwant-tls")

echo "== helm lint"
helm lint "$chart"
helm lint "$chart" "${ingress[@]}" "${tls[@]}"

echo "== default"
helm template kwant "$chart" > "$tmp/default.yaml"
has "$tmp/default.yaml" 'image: "ghcr.io/alexsergivan/kwnt:latest"' default
has "$tmp/default.yaml" 'kind: Secret' default
has "$tmp/default.yaml" 'automountServiceAccountToken: false' default
hasnt "$tmp/default.yaml" 'kind: Ingress' default
hasnt "$tmp/default.yaml" 'KWNT_ALLOWED_ORIGINS' default
# /data must be a folder kwnt owns, or it cannot make it private and saved passwords stay off
has "$tmp/default.yaml" 'command: ["mkdir", "-p", "/volume/kwnt"]' default
has "$tmp/default.yaml" 'subPath: kwnt' default

echo "== ingress with TLS"
helm template kwant "$chart" "${ingress[@]}" "${tls[@]}" > "$tmp/tls.yaml"
has "$tmp/tls.yaml" 'kind: Ingress' tls
has "$tmp/tls.yaml" 'value: "https://kwant.example.com"' tls

echo "== ingress without TLS"
helm template kwant "$chart" "${ingress[@]}" > "$tmp/plain.yaml"
has "$tmp/plain.yaml" 'value: "http://kwant.example.com"' 'no tls'

echo "== own KWNT_ALLOWED_ORIGINS replaces the chart's"
helm template kwant "$chart" "${ingress[@]}" --set "extraEnv[0].name=KWNT_ALLOWED_ORIGINS" \
  --set "extraEnv[0].value=https://other.example.com" > "$tmp/own.yaml"
[ "$(grep -c 'name: KWNT_ALLOWED_ORIGINS' "$tmp/own.yaml")" = 1 ] || fail "own origins: not set exactly once"
hasnt "$tmp/own.yaml" 'http://kwant.example.com' 'own origins'

echo "== your own Secret"
helm template kwant "$chart" --set auth.existingSecret=mine > "$tmp/existing.yaml"
hasnt "$tmp/existing.yaml" 'kind: Secret' existingSecret

echo "== a token kwnt would ignore is refused"
if helm template kwant "$chart" --set auth.token=short > /dev/null 2> "$tmp/short.err"; then
  fail "a 5-character auth.token rendered"
fi
grep -F '16 characters or more' "$tmp/short.err"

echo "== packaged as a release does it"
helm package "$chart" --version 1.2.3 --app-version 1.2.3 --destination "$tmp" > /dev/null
helm template kwant "$tmp/kwant-1.2.3.tgz" > "$tmp/release.yaml"
has "$tmp/release.yaml" 'image: "ghcr.io/alexsergivan/kwnt:1.2.3"' release
has "$tmp/release.yaml" 'helm.sh/chart: kwant-1.2.3' release
echo "chart OK"
