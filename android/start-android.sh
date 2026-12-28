#!/usr/bin/env bash
# Starts Android in a container on a 64-bit Arm machine and waits until it can be used:
#   ANDROID_SERIAL=localhost:5555 start-android.sh VERSION [WEBVIEW_APK]
# The ones in the images are years old. A phone gets new ones from the Play Store.
# Now and then it stops or hangs while it boots, so it gets three tries.
set -uo pipefail
sudo modprobe binder_linux
lscpu | grep -E "Model name|op-mode"
image=$1.0.0_64only-latest
if [ "$1" -lt 12 ]; then
    # Older ones only come with 32-bit programs too. Some of GitHub's machines can't run those by themselves.
    image=$1.0.0-latest
    lscpu | grep -q 32-bit || docker run --rm --privileged tonistiigi/binfmt --install arm
fi
# Docker's servers sometimes refuse a download that they allow a moment later.
for wait in 10 30 60 0; do
    docker pull -q "redroid/redroid:$image" && break
    [ "$wait" = 0 ] && exit 1
    sleep "$wait"
done
webview=()
if [ -n "${2:-}" ]; then
    place=$(docker export "$(docker create "redroid/redroid:$image")" | tar t | grep '/webview\.apk$' | head -1)
    folder=$(mktemp -d)
    cp "$2" "$folder/webview.apk"
    chmod -R a+rX "$folder"
    echo "The new WebView goes to /$(dirname "$place")"
    webview=(-v "$folder:/$(dirname "$place")")
fi
for try in 1 2 3; do
    docker rm -f android >/dev/null 2>&1
    adb disconnect >/dev/null 2>&1
    docker run -itd --privileged --name android -p 5555:5555 "${webview[@]}" "redroid/redroid:$image" \
        androidboot.redroid_gpu_mode=guest androidboot.redroid_width=1080 androidboot.redroid_height=2400 androidboot.redroid_dpi=420 || exit 1
    for _ in $(seq 45); do
        adb connect "$ANDROID_SERIAL" >/dev/null
        if [ "$(timeout 5 adb shell getprop sys.boot_completed 2>/dev/null)" = 1 ] && timeout 5 adb shell pm path android >/dev/null; then
            adb shell 'dumpsys webviewupdate | grep Current'
            exit 0
        fi
        sleep 2
    done
    echo "Try $try: Android did not start"
    docker ps -a
    docker logs --tail 20 android
    adb devices
    timeout 10 docker exec android logcat -d -b crash 2>&1 | tail -30
    sudo dmesg | tail -15
done
exit 1
