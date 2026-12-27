#!/usr/bin/env bash
# Runs the engine inside Termux's container, which has Android's own C library and linker. Needs 64-bit Arm and docker:
#   engine/test.sh libblood.so
set -euo pipefail
program=$(realpath "$1")
docker run --rm --privileged -v "$program:/engine:ro" termux/termux-docker:aarch64 bash -c '
    cp /engine "$HOME/engine" && chmod 700 "$HOME/engine"
    "$HOME/engine" version
    "$HOME/engine" text "data:text/html,<h1>Hello from Android</h1><script>document.body.append([3,1,2].sort().join())</script>"'
