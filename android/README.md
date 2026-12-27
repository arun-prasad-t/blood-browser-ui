# Bloodkite for Android

A browser with two engines. **Full mode** is Android's own WebView. **Fast mode** is
[Blood Browser](https://github.com/context-dot-dev/blood-browser), built for Android here.

| Folder | What |
| --- | --- |
| `app/src/main/java/.../core` | Address rules, engine choice, blocklist and storage. Same rules as `crates/core` |
| `app/src/main/java/.../blood` | Starts the engine and talks to it; the filtering proxy it reaches the network through |
| `app/src/main/java/.../page` | One page in either engine, behind one interface |
| `app/src/main/java/.../reader` | Reader view and its voice. `assets/reader/Readability.js` is Mozilla's, unchanged |
| `app/src/main/java/.../ui`, `MainActivity`, `Tabs` | The screens |
| `engine` | Builds Blood for 64-bit Arm Android |

## Build

    ANDROID_NDK_HOME=... engine/build.sh app/src/main/jniLibs   # about 15 minutes, once
    ./gradlew assembleRelease

Without the first step the app still builds, and opens everything in full mode. The *Android* workflow does both and
tests the result on an emulator. `prototype.keystore` is public and only for test builds.

## How fast mode works

The engine is a program inside the APK, `libblood.so`. The app starts it and drives it over the DevTools protocol
through a pipe, so it opens no port. The page is drawn in tiles 512 CSS pixels tall, and scrolling moves those
pictures. Names are looked up, and ads blocked, by a small proxy in the app: Android gives programs no resolver file.

Known limits: no video or audio, no pinch zoom, bars fixed to the screen scroll away with the page, screen readers
can't read fast pages, and cookies are forgotten when the app closes. The engine's security is unaudited, so pages with
a password field always move to full mode.
