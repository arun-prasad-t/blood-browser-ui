adb root; sleep 3; adb wait-for-device
adb install -r --abi arm64-v8a "$1/debug/app-debug.apk"
adb push android/engine/on-device.sh /data/local/tmp/
timeout 120 adb shell sh /data/local/tmp/on-device.sh </dev/null | tr '\0' '\n' | cut -c1-500
adb logcat -d | grep -iE 'seccomp|SIGSYS|avc.*bloodui|DEBUG  ' | tail -30
