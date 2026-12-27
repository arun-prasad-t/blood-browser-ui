#!/usr/bin/env bash
# Installs the test build on a running emulator, uses it, and saves pictures and logs in OUT_DIR:
#   emulator-test.sh APK_DIR OUT_DIR
set -uo pipefail
apks=$1 out=$2
mkdir -p "$out"
adb logcat -c
# A name for the phone itself, for the test of HTTPS-only mode, which leaves numeric addresses alone. The web view
# reads this file on test phones only.
adb shell "echo '_ --host-resolver-rules=\"MAP insecure.test 127.0.0.1\"' >/data/local/tmp/webview-command-line"
adb shell mkdir -p /data/local/tmp/shots
adb install -r -g "$(find "$apks" -name app-debug.apk)" || exit 1
adb install -r -g "$(find "$apks" -name app-debug-androidTest.apk)" || exit 1
adb shell am instrument -w com.bloodui.browser.test/androidx.test.runner.AndroidJUnitRunner | tee "$out/tests.txt"
adb pull /data/local/tmp/shots "$out" >/dev/null
adb logcat -d >"$out/logcat.txt"
grep -E ' (Blood|AndroidRuntime|DEBUG|Browser) *:' "$out/logcat.txt" | tail -150
grep -q '^OK (' "$out/tests.txt"
