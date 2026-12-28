# Bloodkite

A light web browser for Android, Windows, macOS and Linux, with two engines inside.

- **Fast mode** uses [Blood Browser](https://github.com/context-dot-dev/blood-browser), a small engine that needs much less memory. Pages open this way.
- **Full mode** uses the web engine that comes with your system, so every site works. A page that asks for a password, plays video, checks for bots or is too demanding moves here by itself, and a small message says so.

The next site opens in fast mode again. You can also choose the mode for a site yourself.

> [!NOTE]
> This is an early test version. The builds aren't signed by a developer account, and the Blood engine has had no security audit.

![Bloodkite on a computer, with tabs at the left and the memory they use](docs/images/desktop.png)

| Reader view | Tabs, awake and asleep | Private tab |
| --- | --- | --- |
| ![Reader view on Android](docs/images/android-reader.png) | ![The tab list on Android](docs/images/android-tabs.png) | ![A private tab on Android](docs/images/android-private.png) |

## Download

| System | File | Needs |
| --- | --- | --- |
| Android | [bloodkite-android.apk](https://github.com/arun-prasad-t/blood-browser-ui/releases/latest/download/bloodkite-android.apk) | Android 9 or later. Fast mode needs a 64-bit Arm phone |
| Windows | [bloodkite-windows-x64.zip](https://github.com/arun-prasad-t/blood-browser-ui/releases/latest/download/bloodkite-windows-x64.zip) | The WebView2 Runtime, which Windows 11 has. Full mode only |
| macOS | [bloodkite-macos.zip](https://github.com/arun-prasad-t/blood-browser-ui/releases/latest/download/bloodkite-macos.zip) | macOS 12 or later. Fast mode needs Apple silicon and macOS 15 |
| Debian, Ubuntu | [bloodkite-linux-x64.deb](https://github.com/arun-prasad-t/blood-browser-ui/releases/latest/download/bloodkite-linux-x64.deb) | Ubuntu 22.04 or later. Fast mode needs a processor with AVX2 |
| Other Linux | [bloodkite-linux-x64.tar.gz](https://github.com/arun-prasad-t/blood-browser-ui/releases/latest/download/bloodkite-linux-x64.tar.gz) | WebKitGTK 4.1 |

Your system warns about the first start, because the builds aren't signed:

- **Android:** allow your browser or file manager to install apps when it asks. A new version installs over the old one and keeps your tabs.
- **Windows:** choose **More info**, then **Run anyway**.
- **macOS:** try to open the app once, then choose **Open Anyway** in System Settings under Privacy & Security.
- **Linux:** `sudo apt install ./bloodkite-linux-x64.deb`

All versions, with checksums, are on the [releases page](https://github.com/arun-prasad-t/blood-browser-ui/releases). What changed is in the [change list](CHANGELOG.md).

## What it does

- **Uses little memory.** Tabs you haven't used for a while go to sleep, and the browser shows how much memory it uses.
- **Blocks ads and trackers** from the start, with an extension of our own.
- **Runs extensions** in both modes, in the format of Firefox and Chrome. Dark pages, no cookie notices, clean links and video speed come with it, switched off. [Not every extension works yet](docs/extensions.md#what-works).
- **Finds more extensions** in Mozilla's collection, with a short list that we tried here. Bloodkite isn't made or endorsed by Mozilla.
- **Reader view** shows only the article, and on Android reads it aloud.
- **Private tabs** forget their history and cookies when you close the last one.
- **On Android:** video on the whole screen, media controls in the notifications, https only, closed tabs you can bring back, desktop sites and saving pages as PDF.

![The Extensions page on a computer](docs/images/desktop-extensions.png)

## What to know

- Fast mode plays no video or sound, and some pages look wrong in it. The button next to the address, or the menu on Android, changes the mode.
- A site that asked for a password opens in full mode from then on. Settings lists these sites.
- The two modes keep separate cookies. Those from fast mode go along the first time a site moves to full mode.
- On Android, extensions need a recent Android System WebView to change pages. With an older one they can only block.
- Blockers that watch each request, such as uBlock Origin, work fully in fast mode and on Windows, nearly fully on Android, and only in part in full mode on Linux and macOS.

## Build it yourself

For a computer, install [Rust](https://rustup.rs), and on Linux also `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and `libxdo-dev`. Then:

```sh
sh desktop/package/blood.sh linux-x64 target/blood   # or macos-arm64
BLOOD_BROWSER_BIN=$PWD/target/blood/blood-browser cargo run --release -p desktop
```

On Windows, `cargo run --release -p desktop` is enough. For Android, see [android/README.md](android/README.md).

| Folder | What |
| --- | --- |
| [`desktop`](desktop) | The Windows, macOS and Linux app, in Rust |
| [`android`](android) | The Android app, in Kotlin |
| [`extensions`](extensions) | The extensions that come with the browser |
| [`crates/core`](crates/core) | Shared rules and storage of the desktop app: addresses, engine choice, history, bookmarks, settings |
| [`crates/blood-engine`](crates/blood-engine) | Starts the Blood program and drives it |
| [`crates/extensions`](crates/extensions) | Runs extensions, for every app |
| [`crates/android`](crates/android) | Lets the Android app use `crates/extensions` |

To help, read [CONTRIBUTING.md](CONTRIBUTING.md). To make an extension, read [Making extensions](docs/extensions.md).

## Licence

Bloodkite is under the [MIT licence](LICENSE). It is made with parts that keep their own: [Blood Browser](https://github.com/context-dot-dev/blood-browser) by Context.dev (MIT), [Readability](https://github.com/mozilla/readability) by Mozilla (Apache 2.0) and the typeface Atkinson Hyperlegible Next (SIL Open Font License).
