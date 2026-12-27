# Runs on the phone or emulator, with the app installed as a debug build: starts the engine as the app would,
# and if it gets stuck shows what each of its threads waits for.
app=com.bloodui.browser
program=$(pm path $app | sed 's/^package://;s/base.apk$//')lib/arm64/libblood.so
ls -l "$program"

watch() {
    name=$1
    shift
    echo "== $name"
    "$@" &
    sleep 8
    for pid in $(pidof libblood.so) $(pgrep -f "$program"); do
        [ -d "/proc/$pid" ] || continue
        echo "-- still running after 8 s: $pid $(run-as $app cat /proc/$pid/cmdline | tr '\0' ' ')"
        run-as $app sh -c "for t in /proc/$pid/task/*; do echo \$(cat \$t/comm) \$(cut -d' ' -f3,14,15 \$t/stat) \$(cat \$t/wchan) \$(cat \$t/syscall); done"
    done
    run-as $app pkill -9 -f "$program"
}

messages() {
    printf '{"id":1,"method":"Browser.getVersion"}\0'
    sleep 1
    printf '{"id":2,"method":"Target.createTarget","params":{"url":"data:text/html,hello"}}\0'
    sleep 3
    printf '{"id":3,"method":"Target.getTargets"}\0'
    sleep 5
}
pipe() {
    messages | run-as $app sh -c "BLOOD_PROGRAM=$program exec $program --remote-debugging-pipe --no-startup-window --process-per-page 3<&0 4>&1 </dev/null"
}

watch version run-as $app "$program" version
watch text run-as $app "$program" text 'data:text/html,<h1>Hello from Android</h1>'
watch pipe pipe
