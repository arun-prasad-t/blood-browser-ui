# Changes

The newest version comes first. The text of a version is also shown with its release.

## 0.1.15 (28 December 2026)

**Blood comes first**

- Pages open in fast mode, with the Blood engine, on Android, Linux and Macs with Apple silicon. You no longer have to turn it on.
- A page that asks for a password, plays video, checks for bots, draws in 3D, freezes or stays blank moves to full mode by itself. A small message says why.
- The next site opens in fast mode again. Sites where you may be signed in stay in full mode, and Settings lists them.
- Your basket and other cookies go along when a site moves to full mode for the first time.
- Blood 0.1.10. On Android it now keeps its cookies when you close the app.
- On Android, pages open in full mode when a screen reader is on.
- Extensions no longer lose what a page tells them while they are still starting.

## 0.1.14

**Extensions from Mozilla's collection**

- The Extensions page finds and adds extensions from addons.mozilla.org, and keeps them up to date. A short list has the ones that we tried: uBlock Origin, Dark Reader, Privacy Badger, I still don't care about cookies, Decentraleyes and NoScript.
- Before you add one, the question says which parts of it won't work here.
- Extensions can see, stop and redirect what pages load (`webRequest`), so blockers made for Firefox work. This holds for fast mode, for Windows, and for most of it on Android. In full mode on Linux and macOS the system's engine doesn't allow it.

## 0.1.12 (28 December 2026)

The first release for every system, with one version number for all of them. It is an early test version.

**In every app**

- Two engines: full mode for every site, and fast mode with the Blood engine to save memory. Windows has full mode only.
- Tabs that go to sleep when you haven't used them for a while.
- An ad blocker, which starts switched on, and four more extensions: dark pages, no cookie notices, clean links and video speed.
- Extensions made by others, added from a file, in the format of Firefox and Chrome. Some don't work yet.
- Reader view, private tabs, bookmarks, history, downloads and search in the page.

**On Android**

- Video on the whole screen, also when the phone is turned, and media controls in the notifications.
- Articles read aloud, closed tabs you can bring back, https only, desktop sites and pages saved as PDF.

**Installing**

- The builds aren't signed by a developer account, so your system warns about the first start. The README says what to do.
- On Android it installs over the earlier test builds and keeps your tabs and bookmarks.
