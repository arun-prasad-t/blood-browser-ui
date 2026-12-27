#!/usr/bin/env bash
# Runs the engine inside Termux's container, which has Android's own C library and linker. Needs 64-bit Arm and docker:
#   engine/test.sh libblood.so
set -euo pipefail
program=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
docker run --rm --privileged -v "$program:/engine:ro" -v "$here/pipe.py:/pipe.py:ro" termux/termux-docker:aarch64 bash -c '
    cp /engine "$HOME/engine" && chmod 700 "$HOME/engine"
    "$HOME/engine" version
    "$HOME/engine" text "data:text/html,<h1>Hello from Android</h1><script>document.body.append([3,1,2].sort().join())</script>"
    (pkg install -y python >/dev/null 2>&1) && python /pipe.py "$HOME/engine"'
