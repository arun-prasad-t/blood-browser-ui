#!/usr/bin/env bash
# Builds the part of the app that runs extensions, which is written in Rust, for every processor:
#   ANDROID_NDK_HOME=... native.sh OUT_DIR
set -euo pipefail
cd "$(dirname "$0")/.."
out=$(realpath -m "${1:?output folder}")
bin=${ANDROID_NDK_HOME:?}/toolchains/llvm/prebuilt/linux-x86_64/bin
api=28
while read -r abi target clang; do
    rustup target add "$target" </dev/null
    name=$(tr a-z- A-Z_ <<<"$target")
    # Phones with 16 KB memory pages need the larger alignment.
    env "CARGO_TARGET_${name}_LINKER=$bin/$clang$api-clang" "CARGO_TARGET_${name}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384" \
        cargo build --locked -p bloodkite-android --profile android --target "$target" </dev/null
    install -D "target/$target/android/libbloodkite.so" "$out/$abi/libbloodkite.so"
done <<'END'
arm64-v8a aarch64-linux-android aarch64-linux-android
armeabi-v7a armv7-linux-androideabi armv7a-linux-androideabi
x86_64 x86_64-linux-android x86_64-linux-android
x86 i686-linux-android i686-linux-android
END
ls -l "$out"/*/libbloodkite.so
