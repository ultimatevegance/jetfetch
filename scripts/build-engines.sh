#!/bin/bash
# Reproducible inputs for three standalone tools. No libraries are linked to JetFetch.
# Run macos on macOS. Run linux and windows on Ubuntu with the packages in engines.yml.
set -euo pipefail
platform=${1:?Specify macos, linux or windows}
case "$platform" in macos|linux|windows) ;; *) exit 2 ;; esac
here=$(cd "$(dirname "$0")" && pwd)
output="${2:-$PWD/target/engines}"
mkdir -p "$output"
output=$(cd "$output" && pwd)
archives="${JETFETCH_ARCHIVES:-$output/../sources}"
mkdir -p "$archives" "$output/licenses"
archives=$(cd "$archives" && pwd)
jobs=${JOBS:-4}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() {
    local hash=$1 url=$2 name=${2##*/}
    if [[ ! -f "$archives/$name" ]]; then
        curl --connect-timeout 20 --retry 4 --proto '=https' --proto-redir '=https' -fLsS "$url" -o "$archives/$name"
    fi
    (cd "$archives" && printf '%s  %s\n' "$hash" "$name" | shasum -a 256 -c -)
    tar xf "$archives/$name" -C "$work"
}
run() {
    local log
    log=$(mktemp "$work/build.XXXXXX")
    "$@" >"$log" 2>&1 || { tail -100 "$log"; [[ ! -f ffbuild/config.log ]] || tail -20 ffbuild/config.log; exit 1; }
}

fetch 60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0.tar.xz
fetch 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433 https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
fetch 9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11 https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz
cd "$work"
cp aria2-1.37.0/COPYING "$output/licenses/aria2-GPL-2.0.txt"
cp aria2-1.37.0/AUTHORS "$output/licenses/aria2-authors.txt"
cp ffmpeg-9.1/COPYING.LGPLv2.1 "$output/licenses/FFmpeg-LGPL-2.1.txt"
cp ffmpeg-9.1/LICENSE.md "$output/licenses/FFmpeg.md"
cp lame-4.1/COPYING "$output/licenses/LAME-LGPL-2.0.txt"
cp lame-4.1/LICENSE "$output/licenses/LAME.txt"
cp "$here/engines-notice.txt" "$output/licenses/README.txt"
prefix="$work/deps"
mkdir -p "$prefix/include" "$prefix/lib"
cross=x86_64-w64-mingw32
suffix=
if [[ $platform == windows ]]; then
    suffix=.exe
    fetch 61e7614b602201c28a189dafee78f5bceaee192bbde46a930752ff09cf5542fa https://github.com/libexpat/libexpat/releases/download/R_2_11_0/expat-2.11.0.tar.xz
    fetch 02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584 https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.gz
    cp zlib-1.4/LICENSE "$output/licenses/zlib.txt"
    cp expat-2.11.0/COPYING "$output/licenses/Expat.txt"
    run make -C zlib-1.4 -j"$jobs" -fwin32/Makefile.gcc PREFIX="$cross-" libz.a
    cp zlib-1.4/libz.a "$prefix/lib/"
    cp zlib-1.4/{zlib.h,zconf.h} "$prefix/include/"
    run cmake -S expat-2.11.0 -B expat-build -DCMAKE_SYSTEM_NAME=Windows \
        -DCMAKE_C_COMPILER="$cross-gcc" -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_BUILD_TYPE=Release \
        -DEXPAT_SHARED_LIBS=OFF -DEXPAT_BUILD_DOCS=OFF -DEXPAT_BUILD_EXAMPLES=OFF \
        -DEXPAT_BUILD_TOOLS=OFF -DEXPAT_BUILD_TESTS=OFF
    run cmake --build expat-build --parallel "$jobs" --target install
    lib=$(find "$prefix" -name 'libexpat*.a' -print -quit)
    test -f "$lib"
    if [[ "$lib" != "$prefix/lib/libexpat.a" ]]; then cp "$lib" "$prefix/lib/libexpat.a"; fi
fi
if [[ $platform == macos ]]; then
    export MACOSX_DEPLOYMENT_TARGET=12.0
fi
if [[ $platform != linux ]]; then
    export PKG_CONFIG_PATH= PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"
fi

echo "Building aria2 1.37.0 for $platform"
(
    mkdir aria-build && cd aria-build
    opts=(--without-libcares --without-libssh2 --without-openssl --without-sqlite3
          --without-libxml2 --with-libexpat --without-libgcrypt --disable-nls)
    case "$platform" in
        macos)
            export CFLAGS="-O2 -arch arm64 -arch x86_64"
            export CXXFLAGS="$CFLAGS -std=c++14 -Wno-deprecated-declarations"
            export LDFLAGS="-arch arm64 -arch x86_64"
            export ZLIB_CFLAGS="-I$(xcrun --show-sdk-path)/usr/include" ZLIB_LIBS="-lz"
            export EXPAT_CFLAGS="$ZLIB_CFLAGS" EXPAT_LIBS="-lexpat"
            opts+=(--with-appletls --without-gnutls --without-libgmp --without-libnettle)
            ;;
        windows)
            export CFLAGS=-O2 CXXFLAGS="-O2 -std=c++14" CPPFLAGS="-I$prefix/include -DXML_STATIC"
            export LDFLAGS="-L$prefix/lib -static -static-libgcc -static-libstdc++" ARIA2_STATIC=yes
            export ZLIB_CFLAGS="-I$prefix/include" ZLIB_LIBS="-lz"
            export EXPAT_CFLAGS="-I$prefix/include -DXML_STATIC" EXPAT_LIBS="-lexpat"
            opts+=(--host="$cross" --with-wintls --without-gnutls --without-libgmp --without-libnettle)
            ;;
        linux)
            export CFLAGS=-O2 CXXFLAGS="-O2 -std=c++14"
            opts+=(--with-gnutls --with-libnettle --with-libgmp --with-ca-bundle=/etc/ssl/certs/ca-certificates.crt)
            ;;
    esac
    run "$work/aria2-1.37.0/configure" "${opts[@]}"
    for dir in deps lib src; do run make -j"$jobs" -C "$dir"; done
    cp "src/aria2c$suffix" "$output/"
)
build_media() (
    local arch="$1" out="$work/$1" lame ccopts ldopts
    local -a ffopts lameopts
    echo "Building LAME 4.1 and FFmpeg 9.1 for $platform $arch"
    lame="$out/prefix"
    mkdir -p "$out"/{lame,ffmpeg,prefix}
    cd "$out/lame"
    lameopts=(--prefix="$lame" --disable-decoder --disable-frontend --enable-static --disable-shared)
    ffopts=(--enable-libmp3lame --enable-zlib)
    ccopts="-O2 -I$lame/include"
    ldopts="-L$lame/lib"
    export CFLAGS="-O2 -std=gnu17 -Wno-implicit-function-declaration" ac_cv_prog_cc_c23=no
    case "$platform" in
        macos)
            export CC="clang -arch $arch"
            ccopts+=" -arch $arch"
            ldopts+=" -arch $arch"
            ffopts+=(--cc=clang --arch="$arch" --target-os=darwin --enable-securetransport)
            if [[ $(uname -m) != "$arch" ]]; then
                local host="$arch" build
                build=$(uname -m)
                if [[ $build == arm64 ]]; then build=aarch64; fi
                if [[ $arch == arm64 ]]; then host=aarch64; fi
                lameopts+=(--build="$build-apple-darwin" --host="$host-apple-darwin")
                ffopts+=(--enable-cross-compile)
            fi
            if [[ $arch == x86_64 ]]; then ffopts+=(--disable-x86asm); fi
            ;;
        windows)
            export CC="$cross-gcc"
            ccopts+=" -I$prefix/include"
            ldopts+=" -L$prefix/lib -static -static-libgcc"
            lameopts+=(--host="$cross")
            ffopts+=(--enable-cross-compile --arch=x86_64 --target-os=mingw32 --cross-prefix="$cross-" --enable-schannel)
            ;;
        linux)
            ffopts+=(--enable-gnutls)
            ;;
    esac
    run "$work/lame-4.1/configure" "${lameopts[@]}"
    run make -j"$jobs" install
    cd "$out/ffmpeg"
    unset CC CFLAGS
    run "$work/ffmpeg-9.1/configure" "${ffopts[@]}" --extra-cflags="$ccopts" --extra-ldflags="$ldopts" \
        --disable-autodetect --disable-doc --disable-debug --disable-ffplay --disable-devices --disable-hwaccels \
        --disable-encoders --enable-encoder=aac,flac,libmp3lame,pcm_s16le,alac,webvtt,movtext,srt,subrip,ass,ttml,mjpeg,png \
        --disable-decoders --enable-decoder=aac,aac_latm,ac3,eac3,alac,dca,flac,opus,mp3,mp3float,mp2,mp2float,vorbis,wavpack,wmav1,wmav2,pcm_s16le,pcm_s24le,pcm_f32le,amrnb,amrwb \
        --enable-decoder=webvtt,movtext,srt,subrip,ass,ssa,ttml,hdmv_pgs_subtitle,bintext,mjpeg,png,gif,bmp,webp,h264,hevc,vp8,vp9,av1,mpeg2video,mpeg4,flv \
        --disable-filters --enable-filter=aresample,aformat,anull,null,scale,format,trim,atrim,setpts,asetpts,copy,apad,fps,transpose,concat \
        --disable-muxers --enable-muxer=mp4,mov,ipod,matroska,mp3,flac,webvtt,srt,ass,ttml,adts,ogg,opus,webm,wav,mpegts,image2,null
    run make -j"$jobs" "ffmpeg$suffix" "ffprobe$suffix"
)
if [[ $platform == macos ]]; then
    build_media x86_64
    build_media arm64
    for tool in ffmpeg ffprobe; do
        lipo -create "x86_64/ffmpeg/$tool" "arm64/ffmpeg/$tool" -output "$output/$tool"
    done
    for tool in ffmpeg ffprobe aria2c; do
        strip -x "$output/$tool"
        lipo -archs "$output/$tool" | grep -w arm64
        lipo -archs "$output/$tool" | grep -w x86_64
        codesign -fs - "$output/$tool"
        if otool -L "$output/$tool" | grep -E '/opt/|/usr/local/'; then exit 1; fi
    done
else
    build_media x86_64
    for tool in ffmpeg ffprobe; do cp "x86_64/ffmpeg/$tool$suffix" "$output/"; done
    if [[ $platform == windows ]]; then
        "$cross-strip" "$output"/*.exe
        "$cross-objdump" -p "$output"/*.exe | grep 'DLL Name'
    else
        strip "$output"/{aria2c,ffmpeg,ffprobe}
        ldd "$output/aria2c"
    fi
fi
if [[ $platform != windows ]]; then
    "$output/aria2c" -v | grep -E 'BitTorrent.*HTTPS'
    "$output/ffmpeg" -version | grep '^ffmpeg version'
    "$output/ffprobe" -version | grep '^ffprobe version'
fi
