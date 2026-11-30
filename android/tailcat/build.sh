#!/bin/sh
set -eu
ndk=$1
output=$2
shift 2
host_tag=linux-x86_64
case "$(uname -s)" in Darwin) host_tag=darwin-x86_64 ;; esac
ccdir="$ndk/toolchains/llvm/prebuilt/$host_tag/bin"
for abi in "$@"; do
    case "$abi" in
        arm64-v8a) arch=arm64; cc=aarch64-linux-android29-clang ;;
        x86_64) arch=amd64; cc=x86_64-linux-android29-clang ;;
        armeabi-v7a) arch=arm; cc=armv7a-linux-androideabi29-clang ;;
        x86) arch=386; cc=i686-linux-android29-clang ;;
        *) echo "unsupported Android ABI: $abi" >&2; exit 1 ;;
    esac
    mkdir -p "$output/$abi"
    CGO_ENABLED=1 GOOS=android GOARCH="$arch" CC="$ccdir/$cc" \
        go build -trimpath -buildmode=c-shared -o "$output/$abi/libtailcat.so" .
    rm -f "$output/$abi/libtailcat.h"
done
