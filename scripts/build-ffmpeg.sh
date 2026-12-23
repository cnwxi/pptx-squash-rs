#!/bin/bash
# Build only the standalone LGPL tools required to extract JPEG posters.
set -euo pipefail
platform=${1:?expected platform}
args=()
case "$platform" in
  macos-arm64|macos-x64)
    export MACOSX_DEPLOYMENT_TARGET=12.0
    jobs=$(sysctl -n hw.ncpu)
    if [[ $platform = macos-x64 ]]; then args+=(--disable-x86asm); fi
    args+=(--enable-zlib)
    ;;
  linux-x64)
    jobs=$(nproc)
    args+=(--enable-zlib)
    ;;
  windows-x64)
    jobs=$(nproc)
    args+=(--enable-cross-compile --cross-prefix=x86_64-w64-mingw32- --target-os=mingw32 --arch=x86_64 --extra-ldflags=-static)
    ;;
  *) exit 1 ;;
esac
version=8.1.4
archive=ffmpeg-$version.tar.xz
mkdir -p target/tools
cd target/tools
if [[ ! -f $archive ]]; then
  curl -fSL --retry 3 "https://ffmpeg.org/releases/$archive" -o "$archive"
fi
echo "8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac  $archive" | shasum -a 256 -c -
tar -xf "$archive"
cd "ffmpeg-$version"
if [[ -f ffbuild/config.mak ]]; then make distclean; fi
./configure --disable-everything --disable-autodetect --disable-network --disable-doc \
  --disable-debug --disable-ffplay --disable-ffprobe --disable-avdevice --disable-gpl \
  --disable-nonfree --enable-small --enable-ffmpeg --enable-protocol=file \
  --enable-demuxer=mov,matroska,avi,asf,mpegps,mpegts,flv,ogg,rm,h264,hevc \
  --enable-decoder=h264,hevc,mpeg4,msmpeg4v2,msmpeg4v3,wmv1,wmv2,wmv3,vc1,vp8,vp9,mjpeg,mpeg1video,mpeg2video,flv,theora,h263 \
  --enable-parser=h264,hevc,mpeg4video,mpegvideo,vc1,vp8,vp9,mjpeg,h263 \
  --enable-filter=scale,format,transpose,hflip,vflip,rotate --enable-muxer=image2 \
  --enable-encoder=mjpeg "${args[@]}"
suffix=""
if [[ $platform = windows-x64 ]]; then suffix=".exe"; fi
make -j"$jobs" "ffmpeg$suffix"
cp "ffmpeg$suffix" "../ffmpeg-$version-$platform$suffix"
