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

which strace simpleperf gdbserver debuggerd
pipe >/data/local/tmp/out.txt 2>/data/local/tmp/err.txt &
sleep 4
for pid in $(pgrep -f "$program"); do
    echo "-- $pid $(tr '\0' ' ' </proc/$pid/cmdline | cut -c1-300)"
    ls -l /proc/$pid/fd /proc/$pid/exe
    for t in /proc/$pid/task/*; do echo "$(cat $t/comm) $(cut -d' ' -f3,14,15 $t/stat) $(cat $t/wchan) $(cat $t/syscall)"; done
    timeout 3 strace -f -tt -p $pid 2>&1 | head -60
    debuggerd -b $pid 2>&1 | head -60
done
sleep 8
echo; echo "== out"; cat /data/local/tmp/out.txt; echo; echo "== err"; cat /data/local/tmp/err.txt
