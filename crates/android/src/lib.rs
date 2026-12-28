//! Extensions for the Android app, which is written in Kotlin. Calls and answers are JSON, so that
//! few functions have to cross the border.

use extensions::{catalogue, devtools, Filter, Host, Kind, Offer, Platform, Requests, Resource, OURS};
use serde_json::{from_value, json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, RwLock},
};

mod jvm;

/// Our own ad blocker, which older releases of the app had as a setting.
const AD_BLOCKER: &str = "ad-blocker@bloodkite";

/// How scripts in Android's own engine reach the app, through an object that the app adds.
const SEND: &str = "(text) => new Promise((done) => {
    const w = (globalThis.__addonWaits ??= (() => {
        const w = { n: 0, all: new Map() };
        bloodkiteChannel.addEventListener('message', ({ data }) => {
            const at = data.indexOf(':'), number = Number(data.slice(0, at)), done = w.all.get(number);
            w.all.delete(number);
            done?.(data.slice(at + 1));
        });
        return w;
    })());
    w.all.set(++w.n, done);
    bloodkiteChannel.postMessage(w.n + ':' + text);
})";

pub struct Bridge {
    host: Mutex<Inner>,
    /// What pages must not load, for ordinary tabs and for private ones. Read for every request of
    /// every page, while the host may be busy.
    filters: RwLock<[Vec<Filter>; 2]>,
}

struct Inner {
    host: Host,
    offers: HashMap<u64, Offer>,
    last: u64,
}

impl Bridge {
    pub fn open(folder: &str, platform: &str, block_ads: bool) -> Result<Self, String> {
        let mut platform: Platform = serde_json::from_str(platform).map_err(|e| e.to_string())?;
        platform.send = devtools::send_or(SEND);
        platform.requests = Requests::NoHeaders;
        let mut host = Host::open(folder, platform).map_err(|e| e.to_string())?;
        host.provide(OURS, |o| o.on && (o.id() != AD_BLOCKER || block_ads)).map_err(|e| e.to_string())?;
        let bridge = Self { host: Mutex::new(Inner { host, offers: HashMap::new(), last: 0 }), filters: RwLock::default() };
        bridge.take_rules(&bridge.host.lock().unwrap().host);
        Ok(bridge)
    }

    fn take_rules(&self, host: &Host) {
        let rules = host.rules();
        let of = |private: bool| rules.iter().filter(|r| r.private || !private).map(|r| Filter::new(r.list.clone())).collect();
        *self.filters.write().unwrap() = [of(false), of(true)];
    }

    /// Does `what` and answers `{"v": value}` or `{"x": reason}`, both with the `actions` that the
    /// app has to do.
    pub fn call(&self, what: &str, args: &str) -> String {
        let mut inner = self.host.lock().unwrap();
        let result = serde_json::from_str(args).map_err(|e| e.to_string()).and_then(|args: Value| inner.call(what, &args));
        let actions: Vec<Value> = inner.host.take_actions().into_iter().filter_map(|a| serde_json::to_value(a).ok()).collect();
        if actions.iter().any(|a| a["do"] == "rulesChanged") {
            self.take_rules(&inner.host);
        }
        match result {
            Ok(v) => json!({ "v": v, "actions": actions }),
            Err(x) => json!({ "x": x, "actions": actions }),
        }
        .to_string()
    }

    /// A file of an extension. `kind` is empty when a web page asks.
    pub fn resource(&self, uuid: &str, path: &str, kind: &str) -> Resource {
        self.host.lock().unwrap().host.resource(uuid, path, kind_of(kind))
    }

    pub fn blocks(&self, url: &str, page: &str, private: bool) -> bool {
        self.filters.read().unwrap()[private as usize].iter().any(|f| f.blocks(url, page))
    }

}

fn kind_of(name: &str) -> Option<Kind> {
    from_value(name.into()).ok()
}

impl Inner {
    fn call(&mut self, what: &str, a: &Value) -> Result<Value, String> {
        let text = |name: &str| a[name].as_str().unwrap_or("");
        let on = |name: &str| a[name].as_bool().unwrap_or(false);
        let reply = a["reply"].as_u64().unwrap_or(0);
        let addon = text("addon");
        let tab = a["tab"].as_u64().unwrap_or(0);
        let host = &mut self.host;
        // How the answer to something that failed looks on this side.
        let result = || if a["error"].is_null() { Ok(a["value"].clone()) } else { Err(text("error").to_string()) };
        match what {
            "list" => return Ok(json!(host.list())),
            "enable" => host.enable(addon, on("on")),
            "allowPrivate" => host.allow_private(addon, on("on")),
            "remove" => host.remove(addon),
            "offer" => {
                let bytes = std::fs::read(text("path")).map_err(|e| e.to_string())?;
                let offer = if a["entry"].is_null() { host.offer(&bytes)? } else { host.offer_entry(&from_value(a["entry"].clone()).map_err(|e| e.to_string())?, &bytes)? };
                self.last += 1;
                let value = json!({ "number": self.last, "offer": offer });
                self.offers.insert(self.last, offer);
                return Ok(value);
            }
            // Mozilla's collection. The app loads what these addresses hold.
            "tried" => return Ok(json!(catalogue::TRIED)),
            "searchUrl" => return Ok(json!(host.search_url(text("text")))),
            "entryUrl" => return Ok(json!(host.entry_url(text("id")))),
            "entries" => return Ok(json!(host.entries(text("text").as_bytes())?)),
            "updatesUrl" => return Ok(json!(host.updates_url())),
            "updates" => return Ok(json!(host.updates(text("text").as_bytes()))),
            "decide" => {
                let offer = self.offers.remove(&a["number"].as_u64().unwrap_or(0)).ok_or("This offer is over")?;
                if on("yes") { host.accept(offer)? } else { host.refuse(&offer) }
            }
            "owner" => return Ok(json!(host.owner(text("url")))),
            "page" => return Ok(json!({ "worlds": host.worlds(on("private")), "scripts": host.scripts(on("private")) })),
            "patterns" => return Ok(json!(devtools::blocked(&host.rules(), on("private"), text("page")))),
            "message" => {
                let kind = kind_of(text("kind")).ok_or("Unknown sender")?;
                let tab = a["tab"].as_u64();
                let frame = tab.and_then(|t| host.frame_of(t, a["context"].as_i64()?));
                host.message_in(addon, kind, tab, frame, text("text"), reply);
            }
            "tabs" => host.set_tabs(from_value(a["tabs"].clone()).map_err(|e| e.to_string())?),
            "tabGone" => {
                host.tab_gone(tab);
                host.devtools_gone(tab);
            }
            // Pages in the Blood engine: commands to send before anything loads, and then what the engine says.
            "devtoolsOpen" => return Ok(json!(host.devtools_open(tab, on("private")))),
            "devtools" => host.devtools(tab, text("method"), &a["params"]),
            // Pages in Android's own engine ask before they load something.
            "request" => {
                let headers = from_value(a["headers"].clone()).unwrap_or_default();
                host.view_request(tab, on("private"), text("page"), text("url"), text("method"), headers, on("main"), reply);
            }
            "popupGone" => host.popup_gone(addon),
            "backgroundGone" => host.background_gone(addon),
            "press" => host.press(addon),
            "pressMenu" => host.press_menu(addon, &a["id"]),
            "opened" => host.opened(reply, from_value(a["tab"].clone()).map_err(|e| e.to_string())?),
            "answer" => host.answer(reply, result()),
            "fetched" => host.fetched(addon, reply, result()),
            "permit" => host.permit(addon, reply, &from_value::<Vec<String>>(a["permissions"].clone()).unwrap_or_default(), on("yes")),
            // Says after how many milliseconds it wants to be called again.
            "tick" => return Ok(json!(host.tick().map(|d| d.as_millis() as u64))),
            _ => return Err(format!("There is no call {what}")),
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(b: &Bridge, what: &str, args: Value) -> Value {
        let v: Value = serde_json::from_str(&b.call(what, &args.to_string())).unwrap();
        assert!(v["x"].is_null(), "{what}: {}", v["x"]);
        v
    }

    #[test]
    fn the_app_can_use_all_of_it() {
        let dir = std::env::temp_dir().join(format!("bloodkite-android-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let platform = json!({ "os": "android", "arch": "aarch64", "name": "Bloodkite", "version": "1", "language": "en-US", "send": "", "origin": "https://moz-extension." }).to_string();
        let b = Bridge::open(dir.to_str().unwrap(), &platform, true).unwrap();
        let list = ask(&b, "list", json!({}))["v"].clone();
        let ads = list[0]["uuid"].as_str().unwrap().to_string();
        assert!(list[0]["enabled"] == true && list[1]["enabled"] == false);

        assert!(b.blocks("https://doubleclick.net/ad.js", "news.test", false) && b.blocks("https://doubleclick.net/ad.js", "news.test", true));
        assert!(!b.blocks("https://news.test/ad.js", "news.test", false));
        assert!(ask(&b, "patterns", json!({ "page": "news.test" }))["v"].as_array().unwrap().contains(&json!("*://doubleclick.net/*")));

        // The pop-up allows ads on a site.
        ask(&b, "tabs", json!({ "tabs": [{ "id": 7, "url": "https://news.test/", "active": true, "zoom": 1 }] }));
        let pressed = ask(&b, "press", json!({ "addon": ads }));
        assert!(pressed["actions"][0]["do"] == "openPopup" && pressed["actions"][0]["url"].as_str().unwrap().ends_with("/popup.html"), "{pressed}");
        assert!(String::from_utf8(b.resource(&ads, "/popup.html", "popup").body).unwrap().contains("_api.js"));
        assert_eq!(b.resource(&ads, "/popup.html", "").status, 404);
        let rule = json!({ "id": 1, "priority": 10, "action": { "type": "allowAllRequests" }, "condition": { "requestDomains": ["news.test"], "resourceTypes": ["main_frame"] } });
        let text = json!({ "e": "a", "m": "declarativeNetRequest.updateDynamicRules", "a": [{ "addRules": [rule] }] }).to_string();
        let said = ask(&b, "message", json!({ "addon": ads, "kind": "popup", "text": text, "reply": 3 }));
        assert!(said["actions"].as_array().unwrap().iter().any(|a| a["do"] == "reply" && a["reply"] == 3 && a["text"] == "{\"v\":null}"), "{said}");
        assert!(!b.blocks("https://doubleclick.net/ad.js", "news.test", false) && b.blocks("https://doubleclick.net/ad.js", "other.test", false));

        // Nobody looks at requests, so pages in both engines go on by themselves.
        assert_eq!(ask(&b, "devtoolsOpen", json!({ "tab": 7, "private": false }))["v"], json!([]));
        let said = ask(&b, "request", json!({ "tab": 7, "page": "https://news.test/", "url": "https://news.test/a", "method": "GET", "headers": [["Accept", "*/*"]], "main": false, "reply": 4 }));
        assert_eq!(said["actions"], json!([{ "do": "verdict", "reply": 4, "verdict": { "is": "go", "headers": null } }]));

        // Mozilla's collection.
        assert!(ask(&b, "tried", json!({}))["v"][0]["does"].is_string() && ask(&b, "updatesUrl", json!({}))["v"].is_null());
        assert!(ask(&b, "searchUrl", json!({ "text": "dark" }))["v"].as_str().unwrap().contains("app=android"));
        assert_eq!(ask(&b, "entries", json!({ "text": "{\"results\":[]}" }))["v"], json!([]));

        ask(&b, "enable", json!({ "addon": ads, "on": false }));
        assert!(!b.blocks("https://doubleclick.net/ad.js", "other.test", false));
        assert!(b.call("nothing", "{}").contains("There is no call"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
