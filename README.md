# Light browser (prototype)

A browser for Android, macOS, Linux and Windows with two engines:

- **Fast mode** runs [Blood Browser](https://github.com/context-dot-dev/blood-browser), a small engine that uses little memory. It is young: no audio or video, and no security audit.
- **Full mode** runs the web engine that ships with the system, so every site works.

Pages open in full mode unless you turn on fast mode for a tab or a site.

| Folder | What |
| --- | --- |
| `crates/core` | Shared rules and storage: addresses, engine choice, history, bookmarks, settings, blocklist |
| `crates/blood-engine` | Starts the Blood program and drives it |
| `desktop` | The macOS, Linux and Windows app |
| `android` | The Android app |

## Desktop app

The [Desktop workflow](.github/workflows/desktop.yml) builds a `.deb` and `.tar.gz` for Linux, an app for macOS and a `.zip` for Windows, and starts each one to check both modes. To build it yourself, install Rust, and on Linux also `libwebkit2gtk-4.1-dev` and `libgtk-3-dev`. Then:

```sh
sh desktop/package/blood.sh linux-x64 target/blood   # or macos-arm64
BLOOD_BROWSER_BIN=$PWD/target/blood/blood-browser cargo run --release -p desktop
```

What to know about this version:

- Windows has full mode only. Blood can't yet give each page its own process there.
- Fast mode on macOS needs Apple silicon and macOS 15. On Linux it needs a processor from about 2013 or later (AVX2).
- Ads and trackers are blocked in fast mode only.
- Pages with a password field always open in full mode.
- The two modes keep separate cookies, so changing the mode can sign you out of a site.
- The builds aren't signed, so macOS and Windows warn before the first start.
