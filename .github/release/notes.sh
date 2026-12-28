#!/bin/sh
# Prints the part of CHANGELOG.md about one version, and fails if there is none:
#   notes.sh 0.1.12
set -eu
cd "$(dirname "$0")/../.."
notes=$(awk -v version="$1" '/^## / { on = $2 == version; next } on' CHANGELOG.md | sed '/./,$!d')
[ -n "$notes" ] || { echo "CHANGELOG.md says nothing about $1" >&2; exit 1; }
printf '%s\n' "$notes"
