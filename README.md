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
