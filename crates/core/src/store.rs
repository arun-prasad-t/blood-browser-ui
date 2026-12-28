//! Everything kept between runs, as JSON files in one folder.

use crate::{address::is_media, site_of, EngineKind, SearchEngine, SwitchReason};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const HISTORY_LIMIT: usize = 5000;
const DOWNLOAD_LIMIT: usize = 200;
/// How long a site stays in full mode by what was learned about it, in seconds.
const LEARNED_FOR: u64 = 30 * 24 * 60 * 60;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub search: SearchEngine,
    pub theme: Theme,
    /// Engine for sites without a choice of their own. The name on disk is new, because before Blood
    /// became the default every settings file said `Full`.
    #[serde(rename = "first_engine")]
    pub default_engine: EngineKind,
    /// From before the ad blocker was an extension: whether that one starts switched on.
    pub block_ads: bool,
    /// Background tabs sleep after this many minutes; 0 turns it off.
    pub sleep_after_minutes: u32,
    /// Past this much memory, the background tab used longest ago sleeps; 0 turns it off.
    pub memory_limit_mb: u32,
    pub restore_tabs: bool,
    pub keep_history: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search: SearchEngine::default(),
            theme: Theme::default(),
            default_engine: EngineKind::default(),
            block_ads: true,
            sleep_after_minutes: 10,
            memory_limit_mb: 1000,
            restore_tabs: true,
            keep_history: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Last visit, in seconds since 1970.
    pub at: u64,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: String,
    pub url: String,
    pub path: PathBuf,
    pub received: u64,
    pub total: u64,
    pub state: DownloadState,
    pub at: u64,
    /// Started in a private tab, so it's never written to disk.
    #[serde(skip)]
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub engine: EngineKind,
    #[serde(default)]
    pub scroll: f64,
}

/// A site that fast pages had to leave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    pub reason: SwitchReason,
    pub times: u32,
    /// The last time, in seconds since 1970.
    pub at: u64,
}

impl Learned {
    fn holds(&self) -> bool {
        self.reason.learned_after().is_some_and(|n| self.times >= n)
            && !(self.reason.is_forgotten() && now().saturating_sub(self.at) > LEARNED_FOR)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub url: String,
    pub title: String,
    pub bookmarked: bool,
}

pub struct Store {
    dir: PathBuf,
    pub settings: Settings,
    pub bookmarks: Vec<Bookmark>,
    pub downloads: Vec<Download>,
    /// Oldest first.
    history: Vec<Visit>,
    sites: BTreeMap<String, EngineKind>,
    learned: BTreeMap<String, Learned>,
    history_dirty: bool,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let mut downloads: Vec<Download> = load(&dir, "downloads");
        for d in downloads.iter_mut().filter(|d| d.state == DownloadState::Running) {
            d.state = DownloadState::Failed;
        }
        Ok(Self {
            settings: load(&dir, "settings"),
            bookmarks: load(&dir, "bookmarks"),
            history: load(&dir, "history"),
            sites: load(&dir, "sites"),
            learned: load(&dir, "learned"),
            downloads,
            history_dirty: false,
            dir,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // Engine choice

    pub fn engine_for(&self, url: &str) -> EngineKind {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return EngineKind::Full;
        }
        // Fast mode would only download it.
        if is_media(url) {
            return EngineKind::Full;
        }
        let Some(site) = site_of(url) else { return self.settings.default_engine };
        match self.sites.get(&site) {
            Some(choice) => *choice,
            None if self.learned.get(&site).is_some_and(Learned::holds) => EngineKind::Full,
            None => self.settings.default_engine,
        }
    }

    pub fn site_choice(&self, url: &str) -> Option<EngineKind> {
        self.sites.get(&site_of(url)?).copied()
    }

    /// A choice that is the same as the default isn't kept.
    pub fn remember_engine(&mut self, url: &str, engine: EngineKind) -> io::Result<()> {
        let Some(site) = site_of(url) else { return Ok(()) };
        self.forget_engine(&site)?;
        if engine != self.settings.default_engine {
            self.sites.insert(site, engine);
            save(&self.dir, "sites", &self.sites)?;
        }
        Ok(())
    }

    /// Forgets what the person chose for the site, and what was learned about it.
    pub fn forget_engine(&mut self, site: &str) -> io::Result<()> {
        if self.sites.remove(site).is_some() {
            save(&self.dir, "sites", &self.sites)?;
        }
        if self.learned.remove(site).is_some() {
            save(&self.dir, "learned", &self.learned)?;
        }
        Ok(())
    }

    /// A fast page of this site had to move to full mode. Never call it for private tabs.
    pub fn learn(&mut self, url: &str, reason: SwitchReason) -> io::Result<()> {
        let Some(site) = site_of(url).filter(|_| reason.learned_after().is_some()) else { return Ok(()) };
        let old = self.learned.get(&site);
        if old.is_some_and(|l| l.reason == SwitchReason::Password) {
            return Ok(());
        }
        let times = old.map_or(0, |l| l.times).saturating_add(1);
        self.learned.insert(site, Learned { reason, times, at: now() });
        save(&self.dir, "learned", &self.learned)
    }

    /// Whether people sign in there, so far as we know.
    pub fn asks_password(&self, url: &str) -> bool {
        site_of(url).and_then(|s| self.learned.get(&s)).is_some_and(|l| l.reason == SwitchReason::Password)
    }

    /// Sites that open in full mode because fast pages had to leave them.
    pub fn learned(&self) -> impl Iterator<Item = (&String, SwitchReason)> {
        self.learned.iter().filter(|(site, l)| l.holds() && !self.sites.contains_key(*site)).map(|(site, l)| (site, l.reason))
    }

    pub fn sites(&self) -> &BTreeMap<String, EngineKind> {
        &self.sites
    }

    // History

    pub fn visit(&mut self, url: &str, title: &str) {
        if !self.settings.keep_history || !url.starts_with("http") {
            return;
        }
        let mut visit = Visit { url: url.into(), title: title.into(), at: now(), count: 1 };
        if let Some(i) = self.history.iter().position(|v| v.url == url) {
            let old = self.history.remove(i);
            visit.count = old.count.saturating_add(1);
            if visit.title.is_empty() {
                visit.title = old.title;
            }
        }
        self.history.push(visit);
        let extra = self.history.len().saturating_sub(HISTORY_LIMIT);
        self.history.drain(..extra);
        self.history_dirty = true;
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(v) = self.history.iter_mut().rev().find(|v| v.url == url) {
            if v.title != title {
                v.title = title.into();
                self.history_dirty = true;
            }
        }
    }

    /// Newest first.
    pub fn history(&self) -> impl Iterator<Item = &Visit> {
        self.history.iter().rev()
    }

    pub fn remove_visit(&mut self, url: &str) {
        self.history.retain(|v| v.url != url);
        self.history_dirty = true;
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.history_dirty = true;
    }

    /// Writes history if it changed. Call now and then, and before exit.
    pub fn flush(&mut self) -> io::Result<()> {
        if self.history_dirty {
            save(&self.dir, "history", &self.history)?;
            self.history_dirty = false;
        }
        Ok(())
    }

    pub fn suggest(&self, text: &str, limit: usize) -> Vec<Suggestion> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let matches = |url: &str, title: &str| {
            let hay = format!("{url} {title}").to_lowercase();
            words.iter().all(|w| hay.contains(w))
        };
        let host_match = |url: &str| site_of(url).is_some_and(|s| s.starts_with(&words[0]));
        let mut found: Vec<(u32, Suggestion)> = Vec::new();
        for b in self.bookmarks.iter().filter(|b| matches(&b.url, &b.title)) {
            let score = 50 + if host_match(&b.url) { 1000 } else { 0 };
            found.push((score, Suggestion { url: b.url.clone(), title: b.title.clone(), bookmarked: true }));
        }
        for v in self.history().filter(|v| matches(&v.url, &v.title)) {
            if found.iter().any(|(_, s)| s.url == v.url) {
                continue;
            }
            let score = v.count.min(40) + if host_match(&v.url) { 1000 } else { 0 };
            found.push((score, Suggestion { url: v.url.clone(), title: v.title.clone(), bookmarked: false }));
        }
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.truncate(limit);
        found.into_iter().map(|(_, s)| s).collect()
    }

    // Bookmarks, downloads, settings, tabs

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> io::Result<bool> {
        let had = self.is_bookmarked(url);
        if had {
            self.bookmarks.retain(|b| b.url != url);
        } else {
            self.bookmarks.push(Bookmark { url: url.into(), title: title.into() });
        }
        save(&self.dir, "bookmarks", &self.bookmarks)?;
        Ok(!had)
    }

    /// Adds a download, or updates the one with the same id.
    pub fn put_download(&mut self, download: Download) -> io::Result<()> {
        match self.downloads.iter_mut().find(|d| d.id == download.id) {
            Some(d) => *d = download,
            None => self.downloads.push(download),
        }
        let extra = self.downloads.len().saturating_sub(DOWNLOAD_LIMIT);
        self.downloads.drain(..extra);
        self.save_downloads()
    }

    pub fn save_downloads(&self) -> io::Result<()> {
        save(&self.dir, "downloads", &self.downloads.iter().filter(|d| !d.private).collect::<Vec<_>>())
    }

    pub fn save_settings(&self) -> io::Result<()> {
        save(&self.dir, "settings", &self.settings)
    }

    pub fn save_tabs(&self, tabs: &[SavedTab], active: usize) -> io::Result<()> {
        save(&self.dir, "tabs", &(tabs, active))
    }

    pub fn load_tabs(&self) -> (Vec<SavedTab>, usize) {
        load(&self.dir, "tabs")
    }
}

fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    let path = dir.join(format!("{name}.json"));
    let Ok(bytes) = fs::read(&path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        // Keep an unreadable file for rescue instead of overwriting it.
        let _ = fs::rename(&path, dir.join(format!("{name}.broken.json")));
        T::default()
    })
}

/// Writes to a second file and renames it, so a crash never leaves half a file.
fn save<T: Serialize + ?Sized>(dir: &Path, name: &str, value: &T) -> io::Result<()> {
    let path = dir.join(format!("{name}.json"));
    let temp = dir.join(format!("{name}.json.new"));
    fs::write(&temp, serde_json::to_vec(value)?)?;
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bloodkite-core-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn private_downloads_never_reach_the_disk() {
        let dir = temp("private");
        let mut s = Store::open(&dir).unwrap();
        let file = |id: &str, private| Download {
            id: id.into(),
            url: format!("https://{id}.example/"),
            path: id.into(),
            received: 1,
            total: 1,
            state: DownloadState::Done,
            at: 1,
            private,
        };
        s.put_download(file("secret", true)).unwrap();
        s.put_download(file("open", false)).unwrap();
        assert_eq!(s.downloads.len(), 2);
        assert!(!fs::read_to_string(dir.join("downloads.json")).unwrap().contains("secret"));
        assert_eq!(Store::open(&dir).unwrap().downloads, [file("open", false)]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn everything_survives_a_restart() {
        let dir = temp("restart");
        let mut s = Store::open(&dir).unwrap();
        s.visit("https://a.example/", "A");
        s.visit("https://b.example/", "B");
        s.visit("https://a.example/", "");
        s.toggle_bookmark("https://b.example/", "B").unwrap();
        s.remember_engine("https://www.a.example/x", EngineKind::Full).unwrap();
        s.flush().unwrap();

        let s = Store::open(&dir).unwrap();
        let history: Vec<_> = s.history().map(|v| (v.title.as_str(), v.count)).collect();
        assert_eq!(history, [("A", 2), ("B", 1)]);
        assert!(s.is_bookmarked("https://b.example/"));
        assert_eq!(s.engine_for("https://a.example/other"), EngineKind::Full);
        assert_eq!(s.engine_for("https://c.example/"), EngineKind::Fast);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_from_before_blood_was_the_default_get_the_new_one() {
        let dir = temp("older");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("settings.json"), r#"{"default_engine":"Full","keep_history":false}"#).unwrap();
        let mut s = Store::open(&dir).unwrap();
        assert_eq!((s.settings.default_engine, s.settings.keep_history), (EngineKind::Fast, false));
        s.settings.default_engine = EngineKind::Full;
        s.save_settings().unwrap();
        assert_eq!(Store::open(&dir).unwrap().settings.default_engine, EngineKind::Full);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sites_that_fast_pages_had_to_leave_are_learned() {
        let dir = temp("learned");
        let mut s = Store::open(&dir).unwrap();
        let (bank, film) = ("https://bank.example/login", "https://film.example/");
        assert_eq!(s.engine_for("https://film.example/clip.MP4?from=mail#t=5"), EngineKind::Full);
        assert_eq!(s.engine_for("https://film.example/clip.mp4/about"), EngineKind::Fast);
        assert_eq!(s.engine_for("https://film.example/?file=clip.mp4"), EngineKind::Fast);
        s.learn(bank, SwitchReason::Password).unwrap();
        s.learn(film, SwitchReason::Media).unwrap();
        s.learn("https://down.example/", SwitchReason::Failed).unwrap();
        assert_eq!(s.engine_for("https://bank.example/"), EngineKind::Full);
        assert_eq!(s.engine_for(film), EngineKind::Fast);
        s.learn(film, SwitchReason::Media).unwrap();

        let mut s = Store::open(&dir).unwrap();
        assert_eq!(s.engine_for(film), EngineKind::Full);
        assert!(s.asks_password(bank) && !s.asks_password(film));
        assert_eq!(s.learned().count(), 2);
        // A month later only the site with the password is still known.
        for l in s.learned.values_mut() {
            l.at -= LEARNED_FOR + 1;
        }
        assert_eq!((s.engine_for(film), s.engine_for(bank)), (EngineKind::Fast, EngineKind::Full));
        // The person's word counts more.
        s.remember_engine(bank, EngineKind::Fast).unwrap();
        assert_eq!(s.engine_for(bank), EngineKind::Fast);
        assert!(s.sites().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let dir = temp("broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bookmarks.json"), "{oops").unwrap();
        assert!(Store::open(&dir).unwrap().bookmarks.is_empty());
        assert!(dir.join("bookmarks.broken.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn suggestions_prefer_hosts_and_need_every_word() {
        let dir = temp("suggest");
        let mut s = Store::open(&dir).unwrap();
        s.visit("https://news.example/rust", "Rust news");
        s.visit("https://rust-lang.org/", "Rust");
        let urls = |t: &str| s.suggest(t, 5).into_iter().map(|x| x.url).collect::<Vec<_>>();
        assert_eq!(urls("rust"), ["https://rust-lang.org/", "https://news.example/rust"]);
        assert_eq!(urls("rust news"), ["https://news.example/rust"]);
        assert!(urls("zzz").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_can_be_off() {
        let dir = temp("off");
        let mut s = Store::open(&dir).unwrap();
        s.settings.keep_history = false;
        s.visit("https://a.example/", "A");
        assert_eq!(s.history().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
