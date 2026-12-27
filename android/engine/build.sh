#!/usr/bin/env bash
# Builds the Blood engine for 64-bit Arm Android:
#   ANDROID_NDK_HOME=... engine/build.sh OUT_DIR
# Leaves OUT_DIR/arm64-v8a/libblood.so, a program despite its name, and an empty library for every other
# processor so that the app still installs there. Needs Linux x64, git, curl, xargs and 20 GB of memory and swap.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$(realpath -m "${1:?output folder}")
: "${ANDROID_NDK_HOME:?}"
# shellcheck source=version.env
source "$here/version.env"
api=28
bin=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
work=${WORK:-$(mktemp -d)}

CC=$bin/aarch64-linux-android$api-clang
obj=$work/obj
mkdir -p "$obj"

# Compiling the engine takes minutes and most of the memory, so a finished $WORK/obj is used again.
if [ ! -f "$obj/done" ]; then
    if ! "$HOME/.blood/bin/blood" --version 2>/dev/null | grep -qF "blood $BLOOD_VERSION "; then
        curl -fsSL --retry 3 -o "$work/install.sh" "https://raw.githubusercontent.com/anomalyco/blood/v$BLOOD_VERSION/tools/install/install.sh"
        echo "$BLOOD_INSTALLER_SHA256  $work/install.sh" | sha256sum -c -
        sh "$work/install.sh" --version "$BLOOD_VERSION"
    fi
    export PATH="$HOME/.blood/bin:$PATH"

    src=$work/blood-browser
    if [ ! -d "$src" ]; then
        git init -q "$src"
        git -C "$src" fetch -q --depth 1 https://github.com/context-dot-dev/blood-browser "$BLOOD_BROWSER_COMMIT"
        git -C "$src" checkout -q FETCH_HEAD
    fi

    # Blood turns the source into LLVM's language for this target; the NDK's Clang turns that into a program.
    ir=$work/ir
    if [ ! -f "$ir/MANIFEST.txt" ]; then
        mkdir -p "$ir"
        (cd "$src" && blood pkg fetch && BLOOD_QUERY_V2_COLD=1 blood build app.main --emit-ir --target "aarch64-unknown-linux-android$api" -o "$ir")
    fi
    CFLAGS=$(sed -n 's/^cflags: //p' "$ir/MANIFEST.txt")
    export CC CFLAGS obj ir
    sed -n 's/^\([0-9][0-9][0-9][0-9]-[^ ]*\.ll\) [0-9].*/\1/p' "$ir/MANIFEST.txt" |
        xargs -P "$(nproc)" -I {} sh -c 'exec "$CC" -c $CFLAGS "$ir/$1" -o "$obj/$1.o"' _ {}
    touch "$obj/done"
fi

"$CC" -O2 -c "$here/shim.c" -o "$obj/shim.o"

mkdir -p "$out"/{arm64-v8a,armeabi-v7a,x86,x86_64}
# Phones with 16 KB memory pages need the larger alignment.
"$CC" -pie -Wl,--gc-sections -Wl,--icf=safe -Wl,-z,max-page-size=16384 -Wl,--strip-all -o "$out/arm64-v8a/libblood.so" "$obj"/*.o -lm -ldl
for target in armeabi-v7a:armv7a-linux-androideabi x86:i686-linux-android x86_64:x86_64-linux-android; do
    "$bin/${target#*:}$api-clang" -shared -nostdlib -Wl,-z,max-page-size=16384 -Wl,-soname,libnone.so -Wl,--strip-all \
        -x c /dev/null -o "$out/${target%%:*}/libnone.so"
done
"$bin/llvm-readelf" -hld "$out/arm64-v8a/libblood.so" | grep -E 'Type:|LOAD|NEEDED|interpreter' || true
ls -l "$out"/*/*
