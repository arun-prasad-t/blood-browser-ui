//! The extensions that come with the browser. Their files are in the folder `extensions`.

use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};

pub struct Ours {
    pub name: &'static str,
    /// Runs without being turned on first.
    pub on: bool,
    /// Runs in private tabs too.
    pub private: bool,
    pub files: &'static [(&'static str, &'static [u8])],
}

macro_rules! ours {
    ($name:literal, on: $on:literal, private: $private:literal, $($file:literal),* $(,)?) => {
        Ours {
            name: $name,
            on: $on,
            private: $private,
            files: &[$(($file, include_bytes!(concat!("../../../extensions/", $name, "/", $file)))),*],
        }
    };
}

// None of them keeps notes on the pages that people visit, so they may run in private tabs.
pub const OURS: &[Ours] = &[
    ours!("ad-blocker", on: true, private: true, "manifest.json", "icon.svg", "rules.json", "hide.css", "show.js", "popup.html", "popup.js"),
    ours!("dark-pages", on: false, private: true, "manifest.json", "icon.svg", "content.js", "popup.html", "popup.js"),
    ours!("cookie-notices", on: false, private: true, "manifest.json", "icon.svg", "content.js", "hide.css"),
    ours!("clean-links", on: false, private: true, "manifest.json", "icon.svg", "content.js"),
    ours!("video-speed", on: false, private: true, "manifest.json", "icon.svg", "content.js", "popup.html", "popup.js"),
];

impl Ours {
    pub fn id(&self) -> String {
        let manifest = self.files.iter().find(|(n, _)| *n == "manifest.json").map(|(_, b)| *b).unwrap_or_default();
        let v: Value = serde_json::from_slice(manifest).unwrap_or_default();
        v["browser_specific_settings"]["gecko"]["id"].as_str().unwrap_or(self.name).into()
    }

    /// Changes whenever a file does.
    pub fn print(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.files.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Host, Platform};

    #[test]
    fn ours_are_whole_and_need_nothing_missing() {
        let dir = std::env::temp_dir().join(format!("extensions-ours-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let platform = || Platform { language: "en-US".into(), origin: "moz-extension://".into(), ..Default::default() };
        let mut host = Host::open(&dir, platform()).unwrap();
        host.provide(OURS, |o| o.on).unwrap();
        let list = host.list();
        assert_eq!(list.len(), OURS.len());
        for a in &list {
            assert!(a.ours && a.missing.is_empty() && a.id.ends_with("@bloodkite"), "{a:?}");
            assert!(a.icon.as_ref().is_some_and(|i| a.root.join(i).is_file()), "{}", a.name);
        }
        assert_eq!(list.iter().filter(|a| a.enabled).map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Ad blocker"]);
        // A choice of the person stays.
        host.enable(&list[0].uuid, false);
        let mut host = Host::open(&dir, platform()).unwrap();
        host.provide(OURS, |o| o.on).unwrap();
        assert!(!host.list()[0].enabled && host.list().len() == OURS.len());
        host.remove(&host.list()[0].uuid.clone());
        assert_eq!(host.list().len(), OURS.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Android app reads the plain list.
    #[test]
    fn both_lists_of_ad_hosts_are_the_same() {
        let rules: Value = serde_json::from_str(include_str!("../../../extensions/ad-blocker/rules.json")).unwrap();
        let plain: Vec<_> = include_str!("../../core/data/blocklist.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        assert_eq!(rules[0]["condition"]["requestDomains"], serde_json::json!(plain));
    }
}
