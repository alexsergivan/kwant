#!/bin/sh
# The Mac app's own copy of the screen helper (cua-driver): the pinned release archive, checked against
# the sha256 in ./pin before anything is unpacked, then only three files taken from it:
#   <out>/cua-driver                             universal, byte for byte the release's (Contents/MacOS/)
#   <out>/LICENSE-cua-driver.txt                 MIT, Cua AI, Inc. (Contents/Resources/)
#   <out>/THIRD_PARTY_NOTICES-cua-driver.md      what it is built from (Contents/Resources/)
# apps/mac/tauri.macos.conf.json copies them in with bundle.macOS.files, not externalBin: Tauri signs
# every externalBin again, which would drop Cua's Developer ID signature and its entitlements.
# The release's install.sh is never fetched or run.
# Usage: mac.sh <out-dir>    macOS. From apps/mac: ../../packaging/cua-driver/mac.sh binaries-cua
set -eu

here=$(cd "$(dirname "$0")" && pwd)
out=${1:?usage: mac.sh <out-dir>}
# shellcheck source=packaging/cua-driver/pin
. "$here/pin"
work=$(mktemp -d "${TMPDIR:-/tmp}/kwant-cua-driver.XXXXXX")
trap 'rm -rf "$work"' EXIT

archive="$work/$CUA_DRIVER_ASSET"
curl -fsSL --retry 3 --connect-timeout 20 --max-time 600 -o "$archive" \
  "https://github.com/trycua/cua/releases/download/cua-driver-rs-v$CUA_DRIVER_VERSION/$CUA_DRIVER_ASSET"
got=$(shasum -a 256 "$archive" | awk '{print $1}')
if [ "$got" != "$CUA_DRIVER_SHA256" ]; then
  echo "mac.sh: $CUA_DRIVER_ASSET has sha256 $got, not the pinned $CUA_DRIVER_SHA256; nothing was unpacked" >&2
  exit 1
fi

dir=${CUA_DRIVER_ASSET%.tar.gz}
mkdir "$work/x"
tar -xzf "$archive" -C "$work/x" "$dir/cua-driver" "$dir/LICENSE" "$dir/THIRD_PARTY_NOTICES.md"
for f in cua-driver LICENSE THIRD_PARTY_NOTICES.md; do
  if [ -L "$work/x/$dir/$f" ] || [ ! -f "$work/x/$dir/$f" ]; then echo "mac.sh: $f isn't a plain file" >&2; exit 1; fi
done
# the licences kept in this folder are the ones this release carries (a version bump updates both)
cmp "$work/x/$dir/LICENSE" "$here/LICENSE"
cmp "$work/x/$dir/THIRD_PARTY_NOTICES.md" "$here/THIRD_PARTY_NOTICES.md"
archs=$(lipo -archs "$work/x/$dir/cua-driver")
case "$archs" in *arm64*x86_64*|*x86_64*arm64*) ;; *) echo "mac.sh: cua-driver is $archs, not universal" >&2; exit 1 ;; esac

mkdir -p "$out"
cp "$work/x/$dir/cua-driver" "$out/cua-driver"
cp "$work/x/$dir/LICENSE" "$out/LICENSE-cua-driver.txt"
cp "$work/x/$dir/THIRD_PARTY_NOTICES.md" "$out/THIRD_PARTY_NOTICES-cua-driver.md"
chmod 755 "$out/cua-driver"
chmod 644 "$out/LICENSE-cua-driver.txt" "$out/THIRD_PARTY_NOTICES-cua-driver.md"
echo "cua-driver $CUA_DRIVER_VERSION ($archs), sha256 of the archive $got"
ls -l "$out"
