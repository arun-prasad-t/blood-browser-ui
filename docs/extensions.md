# Making extensions for Bloodkite

Extensions here use the WebExtensions format, the one of Firefox and Chrome. If you have made one for them, you know how this works, and it may run here as it is. Manifest versions 2 and 3 both work, with `browser.*` or `chrome.*`.

## A first extension

Make a folder with two files.

`manifest.json`:

```json
{
  "manifest_version": 3,
  "name": "Bigger text",
  "version": "1.0",
  "browser_specific_settings": { "gecko": { "id": "bigger-text@example.com" } },
  "content_scripts": [{ "matches": ["<all_urls>"], "js": ["content.js"] }]
}
```

`content.js`:

```js
document.documentElement.style.fontSize = '120%';
```

In the PC app, open **Extensions** (Ctrl+Shift+A), type the path of the folder and press **Add**, or drop the folder on that page. After a change, press **Load again** next to it, then reload the page you test with. Give your extension an id, as above. Without one, two extensions of the same name count as one.

In the Android app, choose **Extensions** in the menu, then **All extensions** if it is listed, and **Add from a file**. It takes packed files only, so zip the folder first.

To share it, zip the *contents* of the folder, so that `manifest.json` is at the top, and name it `.zip` or `.xpi`. People add the file in the same place. `.crx` files work too.

To see what your extension says, start the app from a terminal with `ADDON_LOG=1`. It prints every call and answer, and on Linux the console too.

## Extensions from Mozilla's collection

The Extensions page can also search [addons.mozilla.org](https://addons.mozilla.org) and add what it finds, straight from there. It asks Mozilla nothing until someone searches or adds an extension. After that it looks for new releases once a day, which tells Mozilla the ids of the ones that came from there. A new release that asks for more rights waits for a yes.

The short list in [`crates/extensions/src/catalogue.rs`](../crates/extensions/src/catalogue.rs) holds only extensions that we tried and saw at work on a page. This browser isn't made or endorsed by Mozilla, so call the collection by its name, but don't use Mozilla's logos.

## Where scripts run

The browser has two engines. In **full mode** pages use the web engine of the system: WebKit on Linux and macOS, WebView2 on Windows, WebView on Android. In **fast mode** they use Blood. Extensions run in both without knowing which. Background pages, pop-ups and option pages always use the system's engine.

What to watch for on Blood pages:

- There is no video or sound.
- JavaScript is much slower there. Do little on each page, and use CSS or blocking rules where they are enough.
- Between frames, use `runtime.sendMessage`. `top.postMessage` can be missing in extension scripts.
- To add a style sheet, use `document.adoptedStyleSheets.push(sheet)`. Copying the list with `[...document.adoptedStyleSheets]` can fail.

On Android:

- Scripts in full mode need a version of Android System WebView from 2026 or later. With an older one only blocking rules work, and the app says so.
- Extensions may be stopped while the app is out of sight.
- A pop-up opens at the bottom of the screen. It is as wide as its page asks for, up to the width of the phone.
- `tabs.setZoom` does nothing yet, and icons made as SVG aren't shown in the app's own lists.

## What works

| API | Notes |
| --- | --- |
| Content scripts and styles | In a world of their own or in the page's (`"world": "MAIN"`), in frames too |
| `action`, `browserAction`, `pageAction` | Button, badge, icon and pop-up |
| Background scripts, service workers, event pages | Pages that aren't persistent end after 30 seconds without work, and wake for events |
| `runtime`, `tabs`, `windows`, `scripting`, `contentScripts` | There is one window. `tabs.executeScript` and `scripting` reach other frames on Blood pages and on Windows, and only the main frame elsewhere |
| `webRequest` | See below |
| `storage` | `local`, `sync` (kept on this computer) and `session` |
| `declarativeNetRequest` | `block`, `allow` and `allowAllRequests`. See below |
| `i18n`, `alarms`, `menus`, `notifications`, `permissions`, `webNavigation` | Menu entries show in the Extensions list |
| `history`, `bookmarks`, `downloads` | The usual functions, few events |
| `fetch` and `XMLHttpRequest` in extension pages | Reach every site in `host_permissions` |

Not there yet: `cookies`, `identity`, `nativeMessaging`, `proxy`, `sidebarAction`, `devtools`, `commands` shortcuts, containers, themes. When someone adds an extension that needs one of these, the browser says so.

## Blocking rules

`declarativeNetRequest` rules can come from files in the manifest, or from `updateDynamicRules` and `updateSessionRules`. Conditions can use `urlFilter`, `requestDomains`, `initiatorDomains`, `excludedInitiatorDomains`, `resourceTypes`, `excludedResourceTypes` and `domainType`.

- Rules in files that this browser can't follow are left out. The functions that add rules refuse them with a reason.
- `redirect`, `modifyHeaders`, `regexFilter` and `excludedRequestDomains` aren't supported.
- On Windows, on Android and on Blood pages, the engine only sees addresses. Rules with `resourceTypes` or `excludedResourceTypes` do nothing there, and neither do `urlFilter` rules with `domainType`, except on Android in full mode. An `allow` rule counts there if it has `requestDomains` or only `initiatorDomains`.
- A page that someone opens on purpose isn't blocked by `requestDomains`, only what other pages load from there.

## Watching requests

`webRequest` works with `blocking` listeners, promises included, in manifest versions 2 and 3. How far depends on what the engine of a page allows:

| Page | Stop | Redirect | Change headers |
| --- | --- | --- | --- |
| Fast mode, everywhere | Yes | Yes | Yes |
| Full mode on Windows | Yes | Yes | Yes |
| Full mode on Android | Yes | Only `GET` | No |
| Full mode on Linux and macOS | No | No | No |

- A request waits for an answer for 10 seconds at most, and then goes on.
- In full mode on Android the `type` of a request is a guess from its address and headers, and there are no events about responses.
- `onAuthRequired` never happens, and `filterResponseData` is missing.
- An extension that listens keeps its background page all the time. Prefer `declarativeNetRequest` if its rules are enough: it costs less memory and works in every mode.

## Extensions made by us

The ones that come with the browser are in the folder [`extensions`](../extensions), and use nothing that yours can't. They are good examples, and changes to them are welcome as pull requests. To propose a new one for everybody, add a folder there and a line in [`crates/extensions/src/ours.rs`](../crates/extensions/src/ours.rs). It should:

- be useful to many people, and stay off until someone turns it on;
- have no background page unless it can't do without, since each one costs memory all the time;
- send nothing about people or their pages anywhere;
- contain only your own work, without names, logos or code of other products.

`cargo test -p extensions` checks that all files are there. `cargo run -p desktop -- --smoke` tries them in both engines.
