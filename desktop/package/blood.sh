#!/bin/sh
# Downloads the pinned Blood Browser program for one platform, checks it, and puts it in a folder
# as `blood-browser`, together with its licences.
#   blood.sh linux-x64|linux-arm64|macos-arm64 <folder>
set -eu
version=v0.1.10
case $1 in
  linux-x64) sum=ca9978631a81d82d1b215e20eb1fd1a107f9c2c6b62b557aa9a5fa0f0bb3935f ;;
  linux-arm64) sum=3e0bc0e6de89835a481aade9590164dd2eca7d0588b5fc16350fa3e549a45c92 ;;
  macos-arm64) sum=7ecca510968035dc7af325599f9804355d610cca325acb6c4e7e5211bdd0c181 ;;
  *) echo "Unknown platform: $1" >&2; exit 1 ;;
esac
notices=2ef435368d05f715096a22e47b72403b9463c4f77eb0a943deffbf5bb77ee3f6
from=https://github.com/context-dot-dev/blood-browser/releases/download/$version
mkdir -p "$2"
cd "$2"
curl -fsSL --retry 3 -o blood-browser.gz "$from/blood-browser-$1.gz"
curl -fsSL --retry 3 -o BLOOD-NOTICES.txt "$from/NOTICES.txt"
if command -v shasum >/dev/null; then check="shasum -a 256 -c"; else check="sha256sum -c"; fi
printf '%s  blood-browser.gz\n%s  BLOOD-NOTICES.txt\n' "$sum" "$notices" | $check
gunzip -f blood-browser.gz
chmod 755 blood-browser
