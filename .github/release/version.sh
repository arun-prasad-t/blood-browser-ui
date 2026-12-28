#!/bin/sh
# Prints the version of the apps, which stands in Cargo.toml.
set -eu
cd "$(dirname "$0")/../.."
sed -n 's/^version = "\([0-9.]*\)"$/\1/p' Cargo.toml | head -1 | grep .
