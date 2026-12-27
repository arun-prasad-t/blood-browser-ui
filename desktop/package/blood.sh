#!/bin/sh
# Downloads the pinned Blood Browser program for one platform, checks it, and puts it in a folder
# as `blood-browser`, together with its licences.
#   blood.sh linux-x64|linux-arm64|macos-arm64 <folder>
set -eu
version=v0.1.7
case $1 in
  linux-x64) sum=9b4f425b56801e6cf6234fe4f994e86ba3ef34db5d5bcaafad609bacd8451a92 ;;
  linux-arm64) sum=9c9751bedce233304ae591d06f2c14b8f20b29e76fce7d68342c128dcd52dc37 ;;
  macos-arm64) sum=3f3c688a82b9e5d8a9ccac3527bd3e7efe093ec60612c343b53726ec07afa96e ;;
  *) echo "Unknown platform: $1" >&2; exit 1 ;;
esac
notices=2ef435368d05f715096a22e47b72403b9463c4f77eb0a943deffbf5bb77ee3f6
from=https://github.com/context-dot-dev/blood-browser/releases/download/$version
mkdir -p "$2"
cd "$2"
curl -fsSL --retry 3 -o blood-browser.gz "$from/blood-browser-$1.gz"
curl -fsSL --retry 3 -o BLOOD-NOTICES.txt "$from/NOTICES.txt"
if command -v sha256sum >/dev/null; then check="sha256sum -c"; else check="shasum -a 256 -c"; fi
printf '%s  blood-browser.gz\n%s  BLOOD-NOTICES.txt\n' "$sum" "$notices" | $check
gunzip -f blood-browser.gz
chmod 755 blood-browser
