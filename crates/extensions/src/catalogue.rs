//! Mozilla's collection of extensions at addons.mozilla.org. This says what to ask there and reads
//! the answers; the app does the loading. Files always come straight from Mozilla, and only for
//! something that the person chose to add.

use crate::package::{missing_in, Requests};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

const HOME: &str = "https://addons.mozilla.org/";

/// The largest file that is worth loading, in bytes.
pub const BIGGEST: u64 = 100_000_000;

/// An extension that we tried in this browser and that did its work on a page.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Tried {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
}

pub const TRIED: &[Tried] = &[
    Tried { id: "uBlock0@raymondhill.net", name: "uBlock Origin", does: "Blocks ads, trackers and annoyances with long lists of rules" },
    Tried { id: "addon@darkreader.org", name: "Dark Reader", does: "Turns bright sites dark, with settings for each site" },
    Tried { id: "jid1-MnnxcxisBPnSXQ@jetpack", name: "Privacy Badger", does: "Learns which trackers follow you, and stops them" },
    Tried { id: "idcac-pub@guus.ninja", name: "I still don't care about cookies", does: "Hides or answers cookie notices" },
    Tried { id: "jid1-BoFifL9Vbdl2zQ@jetpack", name: "Decentraleyes", does: "Keeps common files of sites on your device, so fewer servers see you" },
    Tried { id: "{73a6fe31-595d-460b-a920-fcc0f8843232}", name: "NoScript", does: "Only lets sites you trust run scripts" },
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub users: u64,
    pub release: String,
    /// Its page at Mozilla.
    pub page: String,
    pub file: String,
    /// SHA-256 of the file, in small letters.
    pub hash: String,
    /// What this browser can't do for it, as far as its rights tell.
    pub missing: Vec<String>,
}

fn escape(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// The most used ones if `text` is empty.
pub(crate) fn search(text: &str, os: &str) -> String {
    let app = if os == "android" { "android" } else { "firefox" };
    let how = if text.trim().is_empty() { "sort=users".into() } else { format!("q={}", escape(text.trim())) };
    format!("{HOME}api/v5/addons/search/?app={app}&type=extension&page_size=25&{how}")
}

pub(crate) fn by_id<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    let ids: Vec<_> = ids.into_iter().map(escape).collect();
    format!("{HOME}api/v5/addons/search/?page_size=50&guid={}", ids.join(","))
}

pub(crate) fn read(answer: &[u8], can: Requests) -> Result<Vec<Entry>, String> {
    let v: Value = serde_json::from_slice(answer).map_err(|_| "Mozilla's collection gave an answer that this version can't read.")?;
    let list = v["results"].as_array().ok_or_else(|| v["detail"].as_str().unwrap_or("Mozilla's collection gave no list.").to_string())?;
    Ok(list.iter().filter_map(|v| entry(v, can)).collect())
}

fn entry(v: &Value, can: Requests) -> Option<Entry> {
    // Texts come in one or more languages, by code.
    let text = |v: &Value| match v {
        Value::Object(all) => all.get("en-US").filter(|v| v.is_string()).or(all.values().find(|v| v.is_string())).and_then(Value::as_str).unwrap_or("").to_string(),
        v => v.as_str().unwrap_or("").to_string(),
    };
    let release = &v["current_version"];
    let file = &release["file"];
    let ours = |v: &Value| v.as_str().filter(|u| u.starts_with(HOME)).map(String::from);
    let rights: Vec<String> = file["permissions"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
    Some(Entry {
        id: v["guid"].as_str()?.into(),
        name: text(&v["name"]),
        summary: text(&v["summary"]).split_whitespace().collect::<Vec<_>>().join(" "),
        users: v["average_daily_users"].as_u64().unwrap_or(0),
        release: release["version"].as_str().unwrap_or("").into(),
        page: ours(&v["url"]).unwrap_or_default(),
        file: ours(&file["url"])?,
        hash: file["hash"].as_str()?.strip_prefix("sha256:")?.to_lowercase(),
        missing: missing_in(&rights, can),
    })
}

/// Whether `bytes` are the file that the entry promised.
pub(crate) fn check(hash: &str, bytes: &[u8]) -> Result<(), String> {
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got == hash { Ok(()) } else { Err("The file isn't the one that Mozilla's collection promised.".into()) }
}

#[cfg(test)]
mod tests {
    use crate::{pack, Host, Platform, Requests};
    use serde_json::{json, Value};

    fn answer(id: &str, release: &str, hash: &str, permissions: Value) -> Vec<u8> {
        let file = json!({ "url": "https://addons.mozilla.org/firefox/downloads/file/1/a.xpi", "hash": format!("sha256:{hash}"), "permissions": permissions });
        let good = json!({ "guid": id, "name": { "de": "Eins" }, "summary": { "en-US": "Does\nthings", "de": "Tut was" }, "average_daily_users": 5,
            "url": "https://addons.mozilla.org/en-US/firefox/addon/one/", "current_version": { "version": release, "file": file } });
        let mut elsewhere = good.clone();
        elsewhere["current_version"]["file"]["url"] = json!("https://elsewhere.test/a.xpi");
        json!({ "results": [good, elsewhere, { "guid": "broken" }] }).to_string().into_bytes()
    }

    #[test]
    fn adds_and_updates_from_the_collection() {
        let dir = std::env::temp_dir().join(format!("extensions-catalogue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let platform = Platform { os: "linux".into(), language: "en-US".into(), origin: "moz-extension://".into(), requests: Requests::None, ..Default::default() };
        let mut host = Host::open(&dir, platform).unwrap();
        assert!(host.search_url("dark & co").ends_with("app=firefox&type=extension&page_size=25&q=dark+%26+co"));
        assert!(host.search_url(" ").ends_with("sort=users"));
        assert!(host.entry_url("{a-b}").ends_with("guid=%7Ba-b%7D"));

        let manifest = r#"{"manifest_version": 2, "name": "One", "version": "1.0", "browser_specific_settings": {"gecko": {"id": "one@test"}}}"#;
        let file = pack(&[("manifest.json", manifest)]);
        let hash: String = sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(&file)).iter().map(|b| format!("{b:02x}")).collect();
        let found = host.entries(&answer("one@test", "1.0", &hash, json!(["webRequest", "cookies"]))).unwrap();
        assert_eq!(found.len(), 1);
        let one = &found[0];
        assert_eq!((one.name.as_str(), one.summary.as_str(), one.users), ("Eins", "Does things", 5));
        assert_eq!(one.missing, ["see or block what pages load in full mode", "manage cookies"]);

        assert!(host.offer_entry(one, b"something else").is_err());
        let mut other = one.clone();
        other.id = "two@test".into();
        assert!(host.offer_entry(&other, &file).unwrap_err().contains("another extension"));
        assert_eq!(host.updates_url(), None);
        let offer = host.offer_entry(one, &file).unwrap();
        assert!(offer.collection && !offer.updates);
        host.accept(offer).unwrap();
        assert!(host.list()[0].collection);

        assert!(host.updates_url().unwrap().ends_with("guid=one%40test"));
        assert_eq!(host.updates_url(), None);
        assert!(host.updates(&answer("one@test", "1.0", &hash, json!([]))).is_empty());
        assert_eq!(host.updates(&answer("one@test", "1.1", &hash, json!([]))).len(), 1);
        assert!(host.updates(b"nonsense").is_empty());
        assert!(host.entries(br#"{"detail": "Slow down"}"#).unwrap_err().contains("Slow down"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
