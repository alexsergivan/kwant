#!/bin/sh
# Builds the ffmpeg and ffprobe kwant ships in the Docker image and inside the Mac app, so bots can
# look inside videos wherever kwant runs (src/server/video.rs). One build for both, from the pinned
# release tarball (./pin), checked by sha256 before anything in it runs.
#
# LGPL-2.1-or-later: no --enable-gpl, no --enable-nonfree, no external libraries (--disable-autodetect).
# Only what video reads need, which also keeps the untrusted-media surface small:
#   in:  mov/mp4 and matroska/webm (video.rs forces the demuxer), wav; H.264, HEVC, VP8, VP9, MPEG-4,
#        ProRes, MJPEG; AAC, MP3, Opus, Vorbis, FLAC, ALAC, AC-3/E-AC-3, PCM. No AV1 (FFmpeg's own
#        AV1 decoder needs a hardware one; dav1d would be an external library). No PNG: it needs zlib.
#   out: JPEG frames (image2), 16 kHz audio as WAV, FLAC or AAC (m4a), and the null muxer.
#   filters: all of FFmpeg's built-in ones (scale, tile, select, silencedetect, transpose...).
#   protocols: file and pipe only, no network.
#
# KWANT_FFMPEG_VIDEO=1 (make-video trial) also builds what `make_video` needs to write a clip, still LGPL:
#   in:  PNG frames (image2/image2pipe, zlib);  out: VP9 in WebM (libvpx, BSD, built from its pinned
#   tag tarball), plus H.264 in MP4 through VideoToolbox on macOS (the OS's own encoder). No x264.
#   KWANT_FFMPEG_DEPS=<dir> holds libvpx-<v>.tar.gz and zlib-<v>.tar.gz already downloaded.
#
# Usage: build.sh <target> <out-dir> [<tarball>]
#   target: linux-amd64 | linux-arm64 | macos-arm64 | macos-x86_64
#   tarball: an already downloaded ffmpeg-<version>.tar.xz (checked the same way); else downloaded.
# Writes <out-dir>/ffmpeg, <out-dir>/ffprobe and <out-dir>/LICENSE-ffmpeg.txt.
# Linux targets cross-compile with <triple>-gcc when the build machine is the other architecture
# (the Dockerfile runs this stage on the build platform, so arm64 images don't compile under QEMU).
# x86_64 targets need nasm.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
target=${1:?usage: build.sh <target> <out-dir> [<tarball>]}
out=${2:?usage: build.sh <target> <out-dir> [<tarball>]}
tarball=${3:-}
# shellcheck source=packaging/ffmpeg/pin
. "$here/pin"

jobs=${KWANT_FFMPEG_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)}
work=$(mktemp -d "${TMPDIR:-/tmp}/kwant-ffmpeg.XXXXXX")
trap 'rm -rf "$work"' EXIT

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

if [ -z "$tarball" ]; then
  tarball="$work/ffmpeg-$FFMPEG_VERSION.tar.xz"
  curl -fsSL --retry 3 -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
fi
got=$(sha256 "$tarball")
if [ "$got" != "$FFMPEG_SHA256" ]; then
  echo "build.sh: $tarball has sha256 $got, the pin says $FFMPEG_SHA256" >&2
  exit 1
fi
tar -xJf "$tarball" -C "$work"
src="$work/ffmpeg-$FFMPEG_VERSION"

set --
case "$target" in
  linux-amd64|linux-arm64)
    arch=${target#linux-}
    triple=$( [ "$arch" = amd64 ] && echo x86_64-linux-gnu || echo aarch64-linux-gnu )
    case "$(uname -m)" in x86_64) host=amd64 ;; aarch64|arm64) host=arm64 ;; *) host=other ;; esac
    set -- --target-os=linux --arch="${triple%%-*}"
    if [ "$host" != "$arch" ]; then
      set -- "$@" --enable-cross-compile --cross-prefix="$triple-"
      strip_tool="$triple-strip"
    else
      strip_tool=strip
    fi
    strip_flags=--strip-unneeded
    ;;
  macos-arm64|macos-x86_64)
    arch=${target#macos-}
    # Apple's strip (cctools) has no GNU long options; -x is its --strip-unneeded equivalent
    # (drops local/debugging symbols, keeps what's needed to link against the binary).
    strip_tool=strip
    strip_flags=-x
    # The app's floor (tauri.conf.json minimumSystemVersion)
    set -- --target-os=darwin --arch="$arch" --enable-cross-compile --cc="clang -arch $arch" \
      --extra-cflags=-mmacosx-version-min=11.0 --extra-ldflags=-mmacosx-version-min=11.0
    ;;
  *)
    echo "build.sh: unknown target $target (linux-amd64, linux-arm64, macos-arm64, macos-x86_64)" >&2
    exit 2
    ;;
esac
case "$target" in
  *-amd64|*-x86_64) command -v nasm >/dev/null || { echo "build.sh: $target needs nasm" >&2; exit 1; } ;;
esac

video=${KWANT_FFMPEG_VIDEO:-0}
deps=${KWANT_FFMPEG_DEPS:-}
# fetch <name> <url> <sha256>: a pinned tarball from $deps or the network, refused unless it matches.
fetch() {
  f="$work/$1"
  if [ -n "$deps" ] && [ -f "$deps/$1" ]; then cp "$deps/$1" "$f"; else curl -fsSL --retry 3 -o "$f" "$2"; fi
  got=$(sha256 "$f")
  [ "$got" = "$3" ] || { echo "build.sh: $1 has sha256 $got, the pin says $3" >&2; exit 1; }
  tar -xzf "$f" -C "$work"
}
if [ "$video" = 1 ]; then
  prefix="$work/prefix"
  mkdir -p "$prefix"
  case "$target" in
    linux-arm64) vpx_target=arm64-linux-gcc ;;
    linux-amd64) vpx_target=x86_64-linux-gcc ;;
    macos-arm64) vpx_target=arm64-darwin20-gcc ;;
    macos-x86_64) vpx_target=x86_64-darwin20-gcc ;;
  esac
  cross=
  case "$target" in linux-*) [ "$host" != "$arch" ] && cross="$triple-" ;; esac
  fetch "zlib-$ZLIB_VERSION.tar.gz" "https://github.com/madler/zlib/releases/download/v$ZLIB_VERSION/zlib-$ZLIB_VERSION.tar.gz" "$ZLIB_SHA256"
  (cd "$work/zlib-$ZLIB_VERSION" && CC="${cross}${CC:-cc}" CFLAGS="-O2 -fPIC" ./configure --static --prefix="$prefix" > "$work/zlib.log" 2>&1 \
    && make -j"$jobs" install >> "$work/zlib.log" 2>&1) || { tail -n 40 "$work/zlib.log" >&2; exit 1; }
  fetch "libvpx-$LIBVPX_VERSION.tar.gz" "https://github.com/webmproject/libvpx/archive/refs/tags/v$LIBVPX_VERSION.tar.gz" "$LIBVPX_SHA256"
  # VP9 only; no tools, examples, docs or tests. --size-limit refuses absurd frame sizes.
  (cd "$work/libvpx-$LIBVPX_VERSION" && CROSS="$cross" ./configure --target="$vpx_target" --prefix="$prefix" \
    --enable-static --disable-shared --enable-pic --disable-vp8 --enable-vp9 \
    --disable-examples --disable-tools --disable-docs --disable-unit-tests --size-limit=8192x8192 > "$work/vpx.log" 2>&1 \
    && make -j"$jobs" install >> "$work/vpx.log" 2>&1) || { tail -n 40 "$work/vpx.log" >&2; exit 1; }
  export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
  set -- "$@" --pkg-config-flags=--static --extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib" \
    --enable-zlib --enable-libvpx \
    --enable-decoder=png --enable-parser=png --enable-demuxer=image2pipe --enable-encoder=libvpx_vp9 --enable-muxer=webm
  case "$target" in macos-*) set -- "$@" --enable-videotoolbox --enable-encoder=h264_videotoolbox ;; esac
fi

mkdir -p "$work/build"
cd "$work/build"
# image2 is muxer and demuxer: video.rs writes the frames as f01.jpg… and reads them back
# (`-f image2 -i c%02d.jpg`) to tile the contact sheet; scripts/ffmpeg_watch_smoke.sh runs both passes.
# "$@" (target, then the KWANT_FFMPEG_VIDEO parts) goes last: an --enable before --disable-everything is undone.
"$src/configure" \
  --prefix=/nonexistent \
  --enable-static --disable-shared \
  --disable-everything --disable-autodetect --disable-network --disable-doc --disable-debug \
  --disable-ffplay --disable-avdevice \
  --enable-protocol=file,pipe \
  --enable-demuxer=mov,matroska,wav,image2 \
  --enable-decoder=h264,hevc,vp8,vp9,mpeg4,prores,mjpeg \
  --enable-decoder=aac,aac_latm,mp3,mp3float,opus,vorbis,flac,alac,ac3,eac3 \
  --enable-decoder=pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f32be \
  --enable-parser=h264,hevc,vp8,vp9,mpeg4video,mjpeg,aac,aac_latm,mpegaudio,opus,vorbis,flac,ac3 \
  --enable-encoder=mjpeg,pcm_s16le,flac,aac \
  --enable-muxer=image2,image2pipe,wav,flac,ipod,mp4,null \
  --enable-filters \
  "$@" \
  > configure.log 2>&1 || { tail -n 40 configure.log >&2; tail -n 60 ffbuild/config.log >&2 || true; exit 1; }
grep -q 'License: LGPL version 2.1 or later' configure.log \
  || { echo "build.sh: configure didn't settle on LGPL 2.1+" >&2; grep -i license configure.log >&2; exit 1; }
make -j"$jobs" ffmpeg ffprobe > make.log 2>&1 || { tail -n 60 make.log >&2; exit 1; }
# `make ffmpeg ffprobe` links the binaries but never runs `make install`, so FFmpeg's own
# --enable-stripping (the default) never fires; strip them ourselves or they ship full of symbols.
"$strip_tool" $strip_flags ffmpeg ffprobe

mkdir -p "$out"
cp ffmpeg ffprobe "$out/"
chmod 755 "$out/ffmpeg" "$out/ffprobe"
{
  echo "ffmpeg and ffprobe in kwant are FFmpeg $FFMPEG_VERSION (https://ffmpeg.org), unmodified, built"
  echo "by packaging/ffmpeg/build.sh in kwant's repository (https://github.com/alexsergivan/kwant) from"
  echo "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz (sha256 $FFMPEG_SHA256),"
  echo "under the GNU Lesser General Public License version 2.1 or later, which follows."
  echo "That tarball is the complete corresponding source; the configure line was:"
  echo
  grep -o '#define FFMPEG_CONFIGURATION ".*"' config.h | sed 's/^#define FFMPEG_CONFIGURATION //' || true
  echo
  echo "-------------------------------------------------------------------------------"
  echo
  cat "$src/COPYING.LGPLv2.1"
  if [ "$video" = 1 ]; then
    echo
    echo "-------------------------------------------------------------------------------"
    echo "It contains libvpx $LIBVPX_VERSION (https://chromium.googlesource.com/webm/libvpx), sha256 $LIBVPX_SHA256:"
    echo
    cat "$work/libvpx-$LIBVPX_VERSION/LICENSE" "$work/libvpx-$LIBVPX_VERSION/PATENTS"
    echo
    echo "-------------------------------------------------------------------------------"
    echo "and zlib $ZLIB_VERSION (https://zlib.net), sha256 $ZLIB_SHA256:"
    echo
    cat "$work/zlib-$ZLIB_VERSION/LICENSE"
  fi
} > "$out/LICENSE-ffmpeg.txt"
chmod 644 "$out/LICENSE-ffmpeg.txt"
ls -l "$out"
