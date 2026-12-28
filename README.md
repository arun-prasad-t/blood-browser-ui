# Bloodkite (prototype)

A browser for Android, macOS, Linux and Windows with two engines:

- **Fast mode** runs [Blood Browser](https://github.com/context-dot-dev/blood-browser), a small engine that uses little memory. It is young: no audio or video, and no security audit.
- **Full mode** runs the web engine that ships with the system, so every site works.

Pages open in fast mode. One that asks for a password, plays video, checks for bots, or is too demanding moves to full
mode by itself, and a small message says so. The next site opens in fast mode again. You can choose for each site.

| Folder | What |
| --- | --- |
| `crates/core` | Shared rules and storage: addresses, engine choice, history, bookmarks, settings |
| `crates/blood-engine` | Starts the Blood program and drives it |
| `crates/extensions` | Runs extensions: reads them, writes the scripts for pages, answers their calls |
| `crates/android` | Lets the Android app, which is written in Kotlin, use `crates/extensions` |
| `extensions` | The extensions that come with the browser |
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
- Extensions run in both modes. Ours are an ad blocker, which starts switched on, and dark pages, no cookie notices, clean links and video speed, which start switched off. Anyone can make more: see [Making extensions](docs/extensions.md). The Android app runs them too.
- Reader view (Ctrl+Alt+R) shows only the article of a page. It needs full mode, and uses Firefox's Readability.
- Pages with a password field always move to full mode, and their site opens there from then on.
- The two modes keep separate cookies, so changing the mode can sign you out of a site.
- The builds aren't signed, so macOS and Windows warn before the first start.
