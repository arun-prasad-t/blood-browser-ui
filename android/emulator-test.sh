#!/usr/bin/env bash
# Installs the test build on a running emulator, uses it, and saves pictures and logs in OUT_DIR:
#   emulator-test.sh APK_DIR OUT_DIR
set -uo pipefail
apks=$1 out=$2
mkdir -p "$out"
adb logcat -c
adb shell mkdir -p /data/local/tmp/shots
# As a 64-bit Arm app, so that the emulator translates the Blood engine.
adb install -r --abi arm64-v8a "$(find "$apks" -name app-debug.apk)" || adb install -r "$(find "$apks" -name app-debug.apk)" || exit 1
adb install -r "$(find "$apks" -name app-debug-androidTest.apk)" || exit 1
# The engine by itself, inside the app's sandbox, so that a fault there is told apart from one in the app.
adb push "$(dirname "$0")/engine/on-device.sh" /data/local/tmp/ >/dev/null
timeout 150 adb shell sh /data/local/tmp/on-device.sh </dev/null >"$out/engine.txt" 2>&1
tr '\0' '\n' <"$out/engine.txt" | cut -c1-600
adb shell am instrument -w com.bloodui.browser.test/androidx.test.runner.AndroidJUnitRunner | tee "$out/tests.txt"
adb pull /data/local/tmp/shots "$out" >/dev/null
adb logcat -d >"$out/logcat.txt"
grep -E ' (Blood|AndroidRuntime|DEBUG|Browser) *:' "$out/logcat.txt" | tail -150
grep -q '^OK (' "$out/tests.txt"
