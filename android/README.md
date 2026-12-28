# Bloodkite for Android

A browser with two engines. **Full mode** is Android's own WebView. **Fast mode** is
[Blood Browser](https://github.com/context-dot-dev/blood-browser), built for Android here.

| Folder | What |
| --- | --- |
| `app/src/main/java/.../core` | Address rules, engine choice and storage. Same rules as `crates/core` |
| `app/src/main/java/.../blood` | Starts the engine and talks to it; the proxy it reaches the network through |
| `app/src/main/java/.../addons` | Extensions. What they may do is decided in `crates/android`, which is built into `libbloodkite.so` |
| `app/src/main/java/.../page` | One page in either engine, behind one interface |
| `app/src/main/java/.../reader` | Reader view and its voice. `assets/reader/Readability.js` is Mozilla's, unchanged |
| `app/src/main/java/.../ui`, `MainActivity`, `Tabs` | The screens |
| `engine` | Builds Blood for 64-bit Arm Android |

## Build

    ANDROID_NDK_HOME=... engine/build.sh app/src/main/jniLibs   # about 15 minutes, once
    ANDROID_NDK_HOME=... ./native.sh app/src/main/jniLibs         # extensions, needs Rust
    ./gradlew assembleRelease

Without the first step the app still builds, and opens everything in full mode. Without the second it has no
extensions and no ad blocker. The *Android* workflow does both and
tests the result on an emulator. `prototype.keystore` is public and only for test builds.

## How fast mode works

The engine is a program inside the APK, `libblood.so`. The app starts it and drives it over the DevTools protocol
through a pipe, so it opens no port. The page is drawn in tiles 512 CSS pixels tall, and scrolling moves those
pictures. Names are looked up by a small proxy in the app: Android gives programs no resolver file.

## How extensions work

`crates/extensions`, shared with the desktop app, reads them and answers their calls. The app puts their scripts into
pages and carries messages. In full mode that needs a WebView with isolated worlds for scripts, so that pages can't reach
them. With an older one only blocking works, and the Extensions screen says so. Extensions get pages of their own at
`https://moz-extension.<number>`, which the app answers itself, so nothing is sent.

Known limits: no video or audio, no pinch zoom, bars fixed to the screen scroll away with the page, and screen
readers can't read fast pages, so with one switched on pages open in full mode. The engine's security is unaudited, so
pages with a password field always move to full mode.

Pages open in fast mode first. `crates/blood-engine/shared/needs.js`, which the desktop app has too, notices what fast mode
can't handle, and `core/SwitchReason.kt` says what follows. The cookies of a fast page go along to full mode if that has
none for the site yet, never the other way.
