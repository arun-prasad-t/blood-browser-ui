//! Keeps the extensions, which the code also calls add-ons, and answers what their scripts ask for.

use crate::{
    catalogue::{self, Entry},
    ours::Ours,
    package::{self, best_icon, explain, file_in, missing, texts, Background, ContentScript, Manifest, Requests},
    pattern::{is_pattern, Patterns},
    rules::{self, Rule},
    scripts::{self, Script},
};
use base64::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod web;
pub use web::Verdict;

/// Add-ons ask for their own files at addresses with this scheme, as in Firefox.
pub const SCHEME: &str = "moz-extension";
/// A background page that has nothing to do goes away after this long, as in Firefox.
const IDLE: Duration = Duration::from_secs(30);
const START_LIMIT: Duration = Duration::from_secs(15);
const WINDOW: i64 = 1;
const MOST_RULES: usize = 5000;

/// Which part of an add-on is speaking. The app knows this from where the message came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A script in a web page. It may do less than the others.
    Content,
    Background,
    Popup,
    /// One of the add-on's own pages in a tab.
    Page,
}

/// What the app has to do. `reply` numbers belong to a message that came in through [`Host::message`].
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Action {
    Reply { reply: u64, text: String },
    /// Run this in the main frame of a tab. `world` is `None` for the page's own.
    Run { tab: u64, addon: String, world: Option<String>, script: String },
    StartBackground { addon: String, url: String },
    StopBackground { addon: String },
    ClosePopup { addon: String },
    PopupSize { addon: String, width: f64, height: f64 },
    OpenPopup { addon: String, url: String },
    OpenTab { url: String, active: bool, reply: Option<u64> },
    LoadTab { tab: u64, url: String },
    SelectTab { tab: u64 },
    CloseTab { tab: u64 },
    ReloadTab { tab: u64 },
    StepTab { tab: u64, by: i64 },
    ZoomTab { tab: u64, zoom: f64 },
    SleepTab { tab: u64 },
    /// Load an address for the add-on, and answer with [`Host::fetched`].
    Fetch { reply: u64, addon: String, url: String, method: String, headers: Vec<(String, String)>, body: Option<String> },
    /// Bookmarks, history and downloads belong to the app. Answer with [`Host::answer`].
    Ask { reply: u64, method: String, args: Vec<Value> },
    /// Ask the person, and answer with [`Host::permit`].
    AskPermission { reply: u64, addon: String, name: String, lines: Vec<String>, permissions: Vec<String> },
    Notify { title: String, message: String },
    /// Scripts in pages changed: pages that load from now on need the new ones.
    ScriptsChanged,
    /// What pages must not load changed, for open pages too. See [`Host::rules`].
    RulesChanged,
    /// Send this to a tab's page behind DevTools at once: a request waits for it.
    DevTools { tab: u64, method: String, params: Value },
    /// The answer to [`Host::view_request`].
    Verdict { reply: u64, verdict: Verdict },
    /// An extension stopped something that a tab's page wanted to load.
    Blocked { tab: u64 },
    /// Whether any page has to ask before it loads something. See [`Host::watches`].
    Watch { on: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Tab {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub active: bool,
    pub private: bool,
    pub loading: bool,
    pub asleep: bool,
    pub playing: bool,
    pub zoom: f64,
}

/// What differs between the apps.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Platform {
    /// `linux`, `mac`, `win` or `android`.
    pub os: String,
    pub arch: String,
    pub name: String,
    pub version: String,
    /// Such as `en-GB`.
    pub language: String,
    /// JavaScript for a function that sends text to the app and returns a promise for the answer.
    pub send: String,
    /// What comes before an add-on's name in addresses, such as `moz-extension://`.
    pub origin: String,
    /// What the system's own engine lets add-ons do with requests.
    #[serde(default)]
    pub requests: Requests,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    uuid: String,
    id: String,
    enabled: bool,
    #[serde(default)]
    private: bool,
    /// Optional permissions the person allowed later.
    #[serde(default)]
    granted: BTreeSet<String>,
    /// Events its background page listens to, so that they can wake it.
    #[serde(default)]
    listens: BTreeSet<String>,
    /// Made by us and part of the app. It can be turned off, but not removed.
    #[serde(default)]
    ours: bool,
    /// The folder a developer loads it from.
    #[serde(default)]
    source: Option<PathBuf>,
    /// It came from Mozilla's collection, where newer releases are looked for.
    #[serde(default)]
    collection: bool,
    /// Rules it added by itself, and which of its rule files it uses if not the usual ones.
    #[serde(default)]
    rules: Vec<Value>,
    /// Scripts it registered to stay.
    #[serde(default)]
    scripts: BTreeMap<String, Value>,
    #[serde(default)]
    rulesets: Option<BTreeSet<String>>,
    /// The folder with its files, which changes with every update.
    folder: String,
}

#[derive(Default)]
struct Button {
    title: Option<String>,
    badge: String,
    badge_color: Option<Value>,
    popup: Option<String>,
    icon: Option<String>,
    disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MenuItem {
    pub id: Value,
    pub title: String,
    pub enabled: bool,
}

struct Menu {
    id: Value,
    details: Value,
}

struct Alarm {
    due: f64,
    every: Option<f64>,
}

enum Page {
    Off,
    /// Waiting for its scripts to run. Holds what they missed.
    Starting(Instant, Vec<Late>),
    On(Instant),
}

enum Late {
    Event(Value),
    Message { from: String, sender: Value, data: Value, reply: u64 },
    /// `early` is what was sent through it so far, and `over` says that it was closed again.
    Connect { from: String, port: String, name: String, sender: Value, early: Vec<Value>, over: bool },
    /// A network request that waits for this extension.
    Request(u64),
}

struct Addon {
    saved: Saved,
    root: PathBuf,
    manifest: Manifest,
    hosts: Patterns,
    storage: HashMap<&'static str, Map<String, Value>>,
    button: Button,
    tab_button: HashMap<u64, Button>,
    menus: Vec<Menu>,
    alarms: BTreeMap<String, Alarm>,
    page: Page,
    /// Scripts it registered while running.
    registered: BTreeMap<String, (Value, ContentScript)>,
    /// Tabs it may act on because the person used its button there, until they go elsewhere.
    active_tabs: HashMap<u64, String>,
    waiting: usize,
    rulesets: Vec<Ruleset>,
    session_rules: Vec<Value>,
    /// What it wants to know about requests.
    web: Vec<web::Listener>,
}

/// A file with rules that the manifest names.
struct Ruleset {
    id: String,
    enabled: bool,
    rules: Vec<Rule>,
}

/// What one extension keeps pages from loading.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub addon: String,
    /// Holds in private tabs too.
    pub private: bool,
    pub list: Vec<Rule>,
}

struct Endpoint {
    addon: String,
    kind: Kind,
    tab: Option<u64>,
    url: String,
    frame: u64,
    queue: Vec<Value>,
    poll: Option<u64>,
}

struct Pending {
    reply: u64,
    left: HashSet<String>,
}

struct Port {
    addon: String,
    from: String,
    others: HashSet<String>,
    asked: HashSet<String>,
}

enum Job {
    /// Answers `scripting.executeScript`, or `tabs.executeScript` if `plain`.
    Execute { reply: u64, plain: bool },
}

/// An add-on that waits for the person's decision.
#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    pub name: String,
    pub release: String,
    pub description: String,
    pub can: Vec<String>,
    /// Things it wants to do that this browser doesn't offer.
    pub missing: Vec<String>,
    pub icon: Option<PathBuf>,
    pub updates: bool,
    /// Whether it wants more than the release before it.
    pub wants_more: bool,
    pub source: Option<PathBuf>,
    /// It comes from Mozilla's collection.
    pub collection: bool,
    folder: String,
    id: String,
}

/// An add-on, for the app's own lists.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Info {
    pub uuid: String,
    pub id: String,
    pub name: String,
    pub description: String,
    pub release: String,
    pub enabled: bool,
    pub private: bool,
    /// Made by us. It can't be removed, only turned off.
    pub ours: bool,
    pub source: Option<PathBuf>,
    /// It came from Mozilla's collection.
    pub collection: bool,
    pub can: Vec<String>,
    pub missing: Vec<String>,
    /// Has a button, and what it looks like for the current tab.
    pub button: bool,
    pub button_enabled: bool,
    pub title: String,
    pub badge: String,
    pub badge_color: Option<[u8; 4]>,
    /// A path in [`Info::root`], or a `data:` address.
    pub icon: Option<String>,
    pub root: PathBuf,
    pub options: Option<String>,
    pub menu: Vec<MenuItem>,
    pub awake: bool,
}

pub struct Resource {
    pub status: u16,
    pub mime: &'static str,
    pub csp: Option<String>,
    pub body: Vec<u8>,
}

pub struct Host {
    dir: PathBuf,
    platform: Platform,
    addons: Vec<Addon>,
    ends: HashMap<String, Endpoint>,
    pending: HashMap<u64, Pending>,
    ports: HashMap<String, Port>,
    jobs: HashMap<u64, Job>,
    /// Requests to sites the add-on has no right to, which must agree to be read by it.
    strict: HashSet<u64>,
    tabs: Vec<Tab>,
    actions: Vec<Action>,
    next: u64,
    /// Requests that wait for extensions.
    held: HashMap<u64, web::Held>,
    /// Pages behind DevTools, by tab.
    nets: HashMap<u64, web::Net>,
    watching: bool,
}

type Answer = Result<Now, String>;

/// Whether a call has its answer at once.
enum Now {
    Value(Value),
    Later,
}

impl From<Value> for Now {
    fn from(v: Value) -> Self {
        Now::Value(v)
    }
}

const NO_RECEIVER: &str = "Could not establish connection. Receiving end does not exist.";

impl Host {
    pub fn open(dir: impl Into<PathBuf>, platform: Platform) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let saved: Vec<Saved> = fs::read(dir.join("addons.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut host = Self {
            dir,
            platform,
            addons: Vec::new(),
            ends: HashMap::new(),
            pending: HashMap::new(),
            ports: HashMap::new(),
            jobs: HashMap::new(),
            strict: HashSet::new(),
            tabs: Vec::new(),
            actions: Vec::new(),
            next: 0,
            held: HashMap::new(),
            nets: HashMap::new(),
            watching: false,
        };
        for s in saved {
            // One whose files are gone is left out, so that the others still work.
            if let Ok(addon) = host.load(s) {
                host.addons.push(addon);
            }
        }
        host.drop_old_files();
        for i in 0..host.addons.len() {
            host.wake_at_start(i);
        }
        host.watch();
        Ok(host)
    }

    fn load(&self, saved: Saved) -> Result<Addon, String> {
        let root = self.dir.join(&saved.folder);
        let manifest = Manifest::read(&root, &self.platform.language)?;
        let local = fs::read(self.dir.join(format!("{}.storage.json", saved.uuid))).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let sync = fs::read(self.dir.join(format!("{}.sync.json", saved.uuid))).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let resources = manifest.raw["declarative_net_request"]["rule_resources"].as_array().into_iter().flatten();
        let rulesets = resources
            .filter_map(|r| {
                let text = file_in(&root, r["path"].as_str()?).and_then(|f| fs::read(f).ok())?;
                let rules = rules::read_all(&serde_json::from_slice(&text).ok()?);
                Some(Ruleset { id: r["id"].as_str()?.into(), enabled: r["enabled"].as_bool().unwrap_or(true), rules })
            })
            .collect();
        let hosts = Patterns::new(manifest.hosts.iter().chain(saved.granted.iter().filter(|p| is_pattern(p))).map(String::as_str));
        Ok(Addon {
            root,
            hosts,
            storage: HashMap::from([("local", local), ("sync", sync), ("session", Map::new())]),
            button: Button::default(),
            tab_button: HashMap::new(),
            menus: Vec::new(),
            alarms: BTreeMap::new(),
            page: Page::Off,
            registered: saved.scripts.iter().map(|(id, v)| (id.clone(), (v.clone(), ContentScript::read(v)))).collect(),
            active_tabs: HashMap::new(),
            waiting: 0,
            rulesets,
            session_rules: Vec::new(),
            web: Vec::new(),
            manifest,
            saved,
        })
    }

    fn wake_at_start(&mut self, i: usize) {
        let a = &self.addons[i];
        if a.saved.enabled && a.manifest.background.is_some() && (a.manifest.persistent || a.saved.listens.contains("runtime.onStartup")) {
            self.start_page(i, vec![event("runtime.onStartup", json!([]))]);
        }
    }

    /// Folders of removed or replaced add-ons, which may have been in use when they went.
    fn drop_old_files(&self) {
        let used: HashSet<_> = self.addons.iter().map(|a| a.saved.folder.as_str()).collect();
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("files-") && !used.contains(name.as_str()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    fn save(&self) {
        let list: Vec<_> = self.addons.iter().map(|a| &a.saved).collect();
        let _ = write(&self.dir.join("addons.json"), &list);
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn find(&self, uuid: &str) -> Option<usize> {
        self.addons.iter().position(|a| a.saved.uuid == uuid)
    }

    // Adding and removing

    /// Puts our own add-ons in place, or their new release. `on` says which run from the start.
    pub fn provide(&mut self, all: &[Ours], on: impl Fn(&Ours) -> bool) -> io::Result<()> {
        for (place, o) in all.iter().enumerate() {
            let id = o.id();
            let folder = format!("files-{}", o.print());
            let old = self.find_id(&id);
            if old.is_some_and(|i| self.addons[i].saved.folder == folder) {
                continue;
            }
            for (name, bytes) in o.files {
                let path = self.dir.join(&folder).join(name);
                fs::create_dir_all(path.parent().expect("in a folder"))?;
                fs::write(path, bytes)?;
            }
            let mut saved = old.map_or_else(|| Saved { uuid: uuid(), id, enabled: on(o), private: o.private, ours: true, ..Default::default() }, |i| self.addons[i].saved.clone());
            saved.folder = folder;
            let mut addon = self.load(saved).map_err(io::Error::other)?;
            match old {
                Some(i) => {
                    self.stop(i);
                    addon.storage = std::mem::take(&mut self.addons[i].storage);
                    self.addons[i] = addon;
                    self.wake_at_start(i);
                }
                None => self.addons.insert(place.min(self.addons.len()), addon),
            }
            self.save();
        }
        // One that isn't part of the app any more.
        let known: Vec<_> = all.iter().map(Ours::id).collect();
        self.addons.retain(|a| !a.saved.ours || known.contains(&a.saved.id));
        self.drop_old_files();
        Ok(())
    }

    fn find_id(&self, id: &str) -> Option<usize> {
        self.addons.iter().position(|a| a.saved.id == id)
    }

    /// Unpacks an add-on and says what it wants. Nothing runs before [`Host::accept`].
    pub fn offer(&mut self, bytes: &[u8]) -> Result<Offer, String> {
        self.offer_from(None, None, |to| package::unpack(bytes, to))
    }

    /// The same for a file from Mozilla's collection.
    pub fn offer_entry(&mut self, entry: &Entry, bytes: &[u8]) -> Result<Offer, String> {
        catalogue::check(&entry.hash, bytes)?;
        self.offer_from(None, Some(&entry.id), |to| package::unpack(bytes, to))
    }

    /// The same for a folder that a developer works in.
    pub fn offer_folder(&mut self, folder: &Path) -> Result<Offer, String> {
        self.offer_from(Some(folder.into()), None, |to| package::copy(folder, to))
    }

    fn offer_from(&mut self, source: Option<PathBuf>, from: Option<&str>, unpack: impl FnOnce(&Path) -> Result<(), String>) -> Result<Offer, String> {
        let folder = format!("files-{}", uuid());
        let root = self.dir.join(&folder);
        let manifest = unpack(&root).and_then(|()| Manifest::read(&root, &self.platform.language)).inspect_err(|_| {
            let _ = fs::remove_dir_all(&root);
        })?;
        // One without an id of its own is only ever the same as itself.
        let id = manifest.id.clone().or(from.map(String::from)).unwrap_or_else(|| format!("{}@local", manifest.name));
        if from.is_some_and(|f| f != id) {
            let _ = fs::remove_dir_all(&root);
            return Err("The file holds another extension than the one you chose.".into());
        }
        let old = self.addons.iter().find(|a| a.saved.id == id);
        if old.is_some_and(|a| a.saved.ours) {
            let _ = fs::remove_dir_all(&root);
            return Err("Its id belongs to an extension that is part of this browser.".into());
        }
        let wants = |m: &Manifest| m.permissions.iter().chain(&m.hosts).chain(&script_hosts(m)).cloned().collect::<BTreeSet<_>>();
        let can = explain(&wants(&manifest));
        let wants_more = old.is_none_or(|a| {
            let had = explain(&wants(&a.manifest));
            can.iter().any(|c| !had.contains(c))
        });
        Ok(Offer {
            name: manifest.name.clone(),
            release: manifest.release.clone(),
            description: manifest.description.clone(),
            can,
            missing: missing(&manifest, self.platform.requests),
            icon: manifest.icon(64).and_then(|i| file_in(&root, &i)),
            updates: old.is_some(),
            wants_more,
            source,
            collection: from.is_some(),
            folder,
            id,
        })
    }

    // Mozilla's collection. The app loads the addresses that come from here.

    /// Where to look for `text`, or for the most used ones if it is empty.
    pub fn search_url(&self, text: &str) -> String {
        catalogue::search(text, &self.platform.os)
    }

    /// Where to learn about a single one.
    pub fn entry_url(&self, id: &str) -> String {
        catalogue::by_id([id])
    }

    pub fn entries(&self, answer: &[u8]) -> Result<Vec<Entry>, String> {
        catalogue::read(answer, self.platform.requests)
    }

    /// Where to look for newer releases, at most once a day and only if something came from there.
    pub fn updates_url(&mut self) -> Option<String> {
        let ids: Vec<_> = self.addons.iter().filter(|a| a.saved.collection && a.saved.enabled).map(|a| a.saved.id.as_str()).collect();
        let mark = self.dir.join("looked-for-updates");
        let last = fs::metadata(&mark).and_then(|m| m.modified()).ok();
        // A clock that was set back must not stop this for good.
        if ids.is_empty() || last.is_some_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(24 * 60 * 60))) {
            return None;
        }
        fs::write(mark, "").ok()?;
        Some(catalogue::by_id(ids))
    }

    /// The ones in the answer that are another release than what is here.
    pub fn updates(&self, answer: &[u8]) -> Vec<Entry> {
        let mut found = self.entries(answer).unwrap_or_default();
        found.retain(|e| self.addons.iter().any(|a| a.saved.collection && a.saved.id == e.id && a.manifest.release != e.release));
        found
    }

    pub fn refuse(&mut self, offer: &Offer) {
        let _ = fs::remove_dir_all(self.dir.join(&offer.folder));
    }

    pub fn accept(&mut self, offer: Offer) -> Result<(), String> {
        let old = self.addons.iter().position(|a| a.saved.id == offer.id);
        let mut saved = match old {
            Some(i) => self.addons[i].saved.clone(),
            None => Saved {
                uuid: uuid(),
                id: offer.id,
                enabled: true,
                ..Default::default()
            },
        };
        saved.source = offer.source;
        saved.collection = offer.collection;
        saved.folder = offer.folder;
        let enabled = saved.enabled;
        let mut addon = self.load(saved)?;
        let mut details = json!({ "reason": "install", "temporary": false });
        let i = match old {
            Some(i) => {
                self.stop(i);
                details = json!({ "reason": "update", "previousVersion": self.addons[i].manifest.release, "temporary": false });
                addon.storage = std::mem::take(&mut self.addons[i].storage);
                self.addons[i] = addon;
                i
            }
            None => {
                self.addons.push(addon);
                self.addons.len() - 1
            }
        };
        self.save();
        self.drop_old_files();
        if enabled {
            self.start_page(i, vec![event("runtime.onInstalled", json!([details]))]);
        }
        self.changed();
        Ok(())
    }

    pub fn remove(&mut self, uuid: &str) {
        let Some(i) = self.find(uuid).filter(|i| !self.addons[*i].saved.ours) else { return };
        self.stop(i);
        self.addons.remove(i);
        self.save();
        self.drop_old_files();
        for kind in ["storage", "sync"] {
            let _ = fs::remove_file(self.dir.join(format!("{uuid}.{kind}.json")));
        }
        self.changed();
    }

    pub fn enable(&mut self, uuid: &str, on: bool) {
        let Some(i) = self.find(uuid).filter(|i| self.addons[*i].saved.enabled != on) else { return };
        self.addons[i].saved.enabled = on;
        if on {
            self.start_page(i, vec![event("runtime.onStartup", json!([]))]);
        } else {
            self.stop(i);
        }
        self.save();
        self.changed();
    }

    pub fn allow_private(&mut self, uuid: &str, on: bool) {
        let Some(i) = self.find(uuid) else { return };
        self.addons[i].saved.private = on;
        self.save();
        self.changed();
    }

    fn changed(&mut self) {
        self.actions.extend([Action::ScriptsChanged, Action::RulesChanged]);
        self.watch();
    }

    /// Ends everything of an add-on that runs.
    fn stop(&mut self, i: usize) {
        let uuid = self.addons[i].saved.uuid.clone();
        self.stop_page(i);
        self.actions.push(Action::ClosePopup { addon: uuid.clone() });
        let ends: Vec<_> = self.ends.iter().filter(|(_, e)| e.addon == uuid).map(|(k, _)| k.clone()).collect();
        for e in ends {
            self.end(&e);
        }
        let a = &mut self.addons[i];
        a.button = Button::default();
        a.tab_button.clear();
        a.menus.clear();
        a.alarms.clear();
        a.registered.retain(|id, _| a.saved.scripts.contains_key(id));
        a.active_tabs.clear();
    }

    pub fn list(&self) -> Vec<Info> {
        let tab = self.tabs.iter().find(|t| t.active).map(|t| t.id);
        self.addons.iter().map(|a| self.info(a, tab)).collect()
    }

    fn info(&self, a: &Addon, tab: Option<u64>) -> Info {
        let m = &a.manifest;
        let here = tab.and_then(|t| a.tab_button.get(&t));
        let icon = here.and_then(|b| b.icon.clone()).or_else(|| a.button.icon.clone()).or_else(|| m.icon(32));
        let title = here.and_then(|b| b.title.clone()).or_else(|| a.button.title.clone());
        let badge = here.map(|b| b.badge.clone()).filter(|b| !b.is_empty()).unwrap_or_else(|| a.button.badge.clone());
        let shown = |menu: &&Menu| {
            let d = &menu.details;
            let contexts = texts(&d["contexts"]);
            let fits = contexts.is_empty() || contexts.iter().any(|c| ["all", "page", "action", "browser_action", "page_action"].contains(&c.as_str()));
            fits && d["visible"].as_bool().unwrap_or(true) && d["type"] != "separator" && d["title"].is_string()
                // Those with others below them only open a list.
                && !a.menus.iter().any(|m| m.details["parentId"] == menu.id)
        };
        Info {
            uuid: a.saved.uuid.clone(),
            id: a.saved.id.clone(),
            name: m.name.clone(),
            description: m.description.clone(),
            release: m.release.clone(),
            enabled: a.saved.enabled,
            private: a.saved.private,
            ours: a.saved.ours,
            source: a.saved.source.clone(),
            collection: a.saved.collection,
            can: explain(m.permissions.iter().chain(&m.hosts).chain(&script_hosts(m)).chain(&a.saved.granted)),
            missing: missing(m, self.platform.requests),
            button: m.action.is_some(),
            button_enabled: !here.is_some_and(|b| b.disabled) && !a.button.disabled,
            title: title.or_else(|| m.action.as_ref()?["default_title"].as_str().map(String::from)).unwrap_or_else(|| m.name.clone()),
            badge,
            badge_color: here.and_then(|b| b.badge_color.as_ref()).or(a.button.badge_color.as_ref()).and_then(color),
            icon,
            root: a.root.clone(),
            options: m.options_page.as_ref().map(|p| self.address(a, p)),
            menu: a
                .menus
                .iter()
                .filter(shown)
                .map(|m| MenuItem {
                    id: m.id.clone(),
                    title: m.details["title"].as_str().unwrap_or("").replace("&&", "\0").replace('&', "").replace('\0', "&"),
                    enabled: m.details["enabled"].as_bool().unwrap_or(true),
                })
                .collect(),
            awake: !matches!(a.page, Page::Off),
        }
    }

    // Addresses and files

    fn base(&self, a: &Addon) -> String {
        format!("{}{}", self.platform.origin, a.saved.uuid)
    }

    fn address(&self, a: &Addon, path: &str) -> String {
        if path.contains("://") {
            return path.into();
        }
        format!("{}/{}", self.base(a), path.trim_start_matches('/'))
    }

    /// The add-on whose page `url` is.
    pub fn owner(&self, url: &str) -> Option<&str> {
        let rest = url.strip_prefix(&self.platform.origin)?;
        let uuid = rest.split(['/', '?', '#']).next()?;
        self.addons.iter().find(|a| a.saved.uuid == uuid && a.saved.enabled).map(|a| a.saved.uuid.as_str())
    }

    pub fn name_of(&self, uuid: &str) -> Option<&str> {
        self.find(uuid).map(|i| self.addons[i].manifest.name.as_str())
    }

    /// A file of an add-on. `kind` is `None` when a web page asks, which gets only what the
    /// add-on opened to pages.
    pub fn resource(&self, uuid: &str, path: &str, kind: Option<Kind>) -> Resource {
        let none = Resource { status: 404, mime: "text/plain", csp: None, body: Vec::new() };
        let Some(a) = self.find(uuid).map(|i| &self.addons[i]).filter(|a| a.saved.enabled) else { return none };
        let path = decode(path.split(['?', '#']).next().unwrap_or("").trim_start_matches('/'));
        let own = kind.is_some_and(|k| k != Kind::Content);
        let csp = Some(a.manifest.csp.clone());
        if own && path == "_api.js" {
            let kind = kind.expect("own");
            let script = scripts::page(&self.base(a), &self.config(a, kind, false), &self.platform.send);
            return Resource { status: 200, mime: "text/javascript", csp: None, body: script.into_bytes() };
        }
        if own && path == "_background.html" {
            let mut html = String::from("<!doctype html><meta charset=utf-8><script src=/_api.js></script>");
            if let Some(Background::Scripts { files, module }) = &a.manifest.background {
                for f in files {
                    let kind = if *module { " type=module" } else { "" };
                    html += &format!("<script{kind} src=\"/{}\"></script>", escape_html(f.trim_start_matches('/')));
                }
            }
            return Resource { status: 200, mime: "text/html", csp, body: html.into_bytes() };
        }
        if !own && !a.manifest.web_accessible.iter().any(|g| glob_hit(g.trim_start_matches('/'), &path)) {
            return none;
        }
        let Some(mut body) = file_in(&a.root, &path).and_then(|f| fs::read(f).ok()) else { return none };
        let mime = mime(&path);
        if mime == "text/css" {
            if let Ok(text) = std::str::from_utf8(&body) {
                if text.contains("__MSG_") {
                    let text = text.replace("__MSG_@@extension_id__", &a.saved.uuid).replace("__MSG_@@bidi_dir__", "ltr");
                    body = package::translate_text(&text, &a.manifest.messages).into_bytes();
                }
            }
        }
        let html = mime == "text/html";
        if html && own {
            body = with_api(body);
        }
        Resource { status: 200, mime, csp: csp.filter(|_| html), body }
    }

    fn config(&self, a: &Addon, kind: Kind, private: bool) -> Value {
        json!({
            "id": a.saved.id,
            "uuid": a.saved.uuid,
            "base": self.base(a),
            "kind": kind,
            "manifest": a.manifest.raw,
            "messages": a.manifest.messages,
            "language": self.platform.language,
            "private": private,
            "privateAllowed": a.saved.private,
            "platform": { "os": self.platform.os, "arch": self.platform.arch, "nacl_arch": self.platform.arch },
            "browser": { "name": self.platform.name, "vendor": "", "version": self.platform.version, "buildID": "0" },
        })
    }

    /// Scripts for every web page in a new view.
    pub fn scripts(&self, private: bool) -> Vec<Script> {
        let on = self.addons.iter().filter(|a| a.saved.enabled && (!private || a.saved.private));
        on.flat_map(|a| {
            let entries: Vec<_> = a.manifest.content_scripts.iter().chain(a.registered.values().map(|(_, s)| s)).cloned().collect();
            let config = self.config(a, Kind::Content, private);
            scripts::content(&a.saved.uuid, &a.root, &self.base(a), &entries, &config, &self.platform.send)
        })
        .collect()
    }

    /// Worlds that scripts may be put into later, by add-on.
    pub fn worlds(&self, private: bool) -> Vec<(String, String)> {
        let on = self.addons.iter().filter(|a| a.saved.enabled && (!private || a.saved.private));
        on.map(|a| (a.saved.uuid.clone(), scripts::world_of(&a.saved.uuid))).collect()
    }

    fn keep_scripts(&mut self, i: usize) {
        let a = &mut self.addons[i];
        // Those of `contentScripts.register` have no id of their own, and go with the background page.
        let lasting = a.registered.iter().filter(|(_, (v, _))| v["id"].is_string() && v["persistAcrossSessions"] != false);
        a.saved.scripts = lasting.map(|(id, (v, _))| (id.clone(), v.clone())).collect();
        self.save();
    }

    /// What pages must not load, by add-on.
    pub fn rules(&self) -> Vec<Rules> {
        let one = |a: &Addon| {
            let used = a.rulesets.iter().filter(|r| a.saved.rulesets.as_ref().map_or(r.enabled, |on| on.contains(&r.id)));
            let own = a.saved.rules.iter().chain(&a.session_rules).filter_map(|r| Rule::read(r).ok());
            Rules { addon: a.saved.uuid.clone(), private: a.saved.private, list: used.flat_map(|r| r.rules.iter().cloned()).chain(own).collect() }
        };
        self.addons.iter().filter(|a| a.saved.enabled).map(one).filter(|r| !r.list.is_empty()).collect()
    }

    fn net_request(&mut self, i: usize, what: &str, arg: &Value) -> Answer {
        if !self.has(i, "declarativeNetRequest") && !self.has(i, "declarativeNetRequestWithHostAccess") {
            return Err("This add-on needs the permission declarativeNetRequest".into());
        }
        let a = &mut self.addons[i];
        let session = what.contains("Session");
        match what {
            "getDynamicRules" | "getSessionRules" => {
                let ids = arg["ruleIds"].as_array();
                let list = if session { &a.session_rules } else { &a.saved.rules };
                return Ok(Value::Array(list.iter().filter(|r| ids.is_none_or(|l| l.contains(&r["id"]))).cloned().collect()).into());
            }
            "updateDynamicRules" | "updateSessionRules" => {
                let gone = arg["removeRuleIds"].as_array().cloned().unwrap_or_default();
                let list = if session { &a.session_rules } else { &a.saved.rules };
                let mut list: Vec<_> = list.iter().filter(|r| !gone.contains(&r["id"])).cloned().collect();
                // All or nothing, as in other browsers.
                for r in arg["addRules"].as_array().into_iter().flatten() {
                    let rule = Rule::read(r)?;
                    if list.iter().any(|o| o["id"] == rule.id) {
                        return Err(format!("There already is a rule {}", rule.id));
                    }
                    list.push(r.clone());
                }
                if list.len() > MOST_RULES {
                    return Err(format!("An extension can't have more than {MOST_RULES} such rules"));
                }
                *(if session { &mut a.session_rules } else { &mut a.saved.rules }) = list;
            }
            "getEnabledRulesets" => {
                let on = a.rulesets.iter().filter(|r| a.saved.rulesets.as_ref().map_or(r.enabled, |on| on.contains(&r.id)));
                return Ok(on.map(|r| Value::from(r.id.clone())).collect::<Value>().into());
            }
            "updateEnabledRulesets" => {
                let (on, off) = (texts(&arg["enableRulesetIds"]), texts(&arg["disableRulesetIds"]));
                if let Some(id) = on.iter().chain(&off).find(|id| !a.rulesets.iter().any(|r| r.id == **id)) {
                    return Err(format!("There is no ruleset {id}"));
                }
                let mut now = a.saved.rulesets.take().unwrap_or_else(|| a.rulesets.iter().filter(|r| r.enabled).map(|r| r.id.clone()).collect());
                now.retain(|id| !off.contains(id));
                now.extend(on);
                a.saved.rulesets = Some(now);
            }
            "isRegexSupported" => return Ok(json!({ "isSupported": false, "reason": "syntaxError" }).into()),
            _ => return Err(format!("declarativeNetRequest.{what} isn't available in this browser")),
        }
        self.save();
        self.actions.push(Action::RulesChanged);
        Ok(Value::Null.into())
    }

    // The background page

    fn start_page(&mut self, i: usize, first: Vec<Value>) {
        let late = first.into_iter().map(Late::Event).collect();
        self.wake(i, late);
    }

    /// Starts the background page if needed, and hands `late` over once it is ready.
    /// Gives `late` back if the page is ready now.
    fn wake(&mut self, i: usize, mut late: Vec<Late>) -> Vec<Late> {
        let a = &mut self.addons[i];
        let Some(background) = a.manifest.background.clone().filter(|_| a.saved.enabled) else { return late };
        match &mut a.page {
            Page::On(used) => {
                *used = Instant::now();
                late
            }
            Page::Starting(_, waiting) => {
                waiting.append(&mut late);
                late
            }
            Page::Off => {
                a.page = Page::Starting(Instant::now(), late);
                let path = match background {
                    Background::Page(p) => p,
                    Background::Scripts { .. } => "_background.html".into(),
                };
                let (addon, url) = (a.saved.uuid.clone(), self.address(&self.addons[i], &path));
                self.actions.push(Action::StartBackground { addon, url });
                Vec::new()
            }
        }
    }

    fn stop_page(&mut self, i: usize) {
        if matches!(self.addons[i].page, Page::Off) {
            return;
        }
        let uuid = self.addons[i].saved.uuid.clone();
        let old = std::mem::replace(&mut self.addons[i].page, Page::Off);
        self.actions.push(Action::StopBackground { addon: uuid.clone() });
        let ends: Vec<_> = self.ends.iter().filter(|(_, e)| e.addon == uuid && e.kind == Kind::Background).map(|(k, _)| k.clone()).collect();
        for e in ends {
            self.end(&e);
        }
        if let Page::Starting(_, late) = old {
            for l in late {
                if let Late::Message { reply, .. } = l {
                    self.reply(reply, Err(NO_RECEIVER.into()));
                }
            }
        }
        self.addons[i].waiting = 0;
        self.addons[i].web.clear();
        self.forget_requests(&uuid);
    }

    fn page_ready(&mut self, i: usize) {
        let Page::Starting(_, late) = std::mem::replace(&mut self.addons[i].page, Page::On(Instant::now())) else { return };
        let uuid = self.addons[i].saved.uuid.clone();
        for l in late {
            match l {
                Late::Event(e) => self.push_where(&e, |end| end.addon == uuid && end.kind == Kind::Background),
                Late::Message { from, sender, data, reply } => self.send_message(&uuid, &from, sender, data, reply, None),
                Late::Connect { from, port, name, sender, early, over } => {
                    self.open_port(&uuid, &from, port.clone(), name, sender, None);
                    for data in early {
                        self.send_port(&port, &from, data);
                    }
                    if over {
                        self.leave_port(&port, &from);
                    }
                }
                Late::Request(id) => self.late_request(i, id),
            }
        }
        self.watch();
    }

    /// The background page's process ended by itself.
    pub fn background_gone(&mut self, uuid: &str) {
        if let Some(i) = self.find(uuid) {
            self.stop_page(i);
        }
    }

    /// Lets time pass: alarms, and background pages with nothing to do. Returns how long until
    /// this has to run again.
    pub fn tick(&mut self) -> Option<Duration> {
        let now = millis();
        let mut next: Option<Duration> = None;
        let mut sooner = |d: Duration| next = Some(next.map_or(d, |n| n.min(d)));
        if let Some(d) = self.tick_requests() {
            sooner(d);
        }
        for i in 0..self.addons.len() {
            let mut fired = Vec::new();
            let a = &mut self.addons[i];
            a.alarms.retain(|name, alarm| {
                if alarm.due > now {
                    return true;
                }
                fired.push(json!({ "name": name, "scheduledTime": alarm.due, "periodInMinutes": alarm.every.map(|e| e / 60_000.0) }));
                if let Some(every) = alarm.every {
                    alarm.due = now + every;
                }
                alarm.every.is_some()
            });
            for alarm in fired {
                self.emit(i, "alarms.onAlarm", json!([alarm]));
            }
            let a = &self.addons[i];
            for alarm in a.alarms.values() {
                sooner(Duration::from_millis((alarm.due - millis()).max(50.0) as u64));
            }
            match &a.page {
                Page::Starting(since, _) if since.elapsed() > START_LIMIT => self.page_ready(i),
                Page::Starting(since, _) => sooner(START_LIMIT.saturating_sub(since.elapsed())),
                // One that watches requests would be started again by the next.
                Page::On(used) if !a.manifest.persistent && a.web.is_empty() => {
                    let uuid = &a.saved.uuid;
                    let mine = |k: &String| self.ends.get(k).is_some_and(|e| e.kind == Kind::Background && &e.addon == uuid);
                    let busy = a.waiting > 0
                        || self.ports.values().any(|p| &p.addon == uuid && !p.others.is_empty())
                        || self.pending.values().any(|p| p.left.iter().any(mine));
                    if !busy && used.elapsed() >= IDLE {
                        self.stop_page(i);
                    } else {
                        sooner(IDLE.saturating_sub(used.elapsed()).max(Duration::from_secs(1)));
                    }
                }
                _ => {}
            }
        }
        next
    }

    // Messages from scripts

    /// [`Host::message`] from a frame whose number is known. See [`Host::frame_of`].
    #[allow(clippy::too_many_arguments)]
    pub fn message_in(&mut self, uuid: &str, kind: Kind, tab: Option<u64>, frame: Option<u64>, text: &str, reply: u64) {
        self.message(uuid, kind, tab, text, reply);
        let end = frame.filter(|_| text.contains("\"hello\"")).and_then(|_| serde_json::from_str::<Value>(text).ok());
        if let Some(e) = end.and_then(|v| self.ends.get_mut(v["e"].as_str()?)) {
            e.frame = frame.expect("checked");
        }
    }

    /// A script sent `text`. `tab` is where it runs, for a content script or a page in a tab.
    pub fn message(&mut self, uuid: &str, kind: Kind, tab: Option<u64>, text: &str, reply: u64) {
        #[derive(Deserialize)]
        struct Call {
            e: String,
            m: String,
            #[serde(default)]
            a: Vec<Value>,
        }
        let Ok(Call { e, m, a }) = serde_json::from_str(text) else {
            return self.reply(reply, Err("Unreadable message".into()));
        };
        let Some(i) = self.find(uuid).filter(|i| self.addons[*i].saved.enabled) else {
            return self.reply(reply, Err("Extension context invalidated.".into()));
        };
        // Frames can't speak for one another.
        if self.ends.get(&e).is_some_and(|end| end.addon != uuid || end.kind != kind || end.tab != tab) {
            return self.reply(reply, Err("Wrong sender".into()));
        }
        if m != "poll" && kind == Kind::Background {
            if let Page::On(used) = &mut self.addons[i].page {
                *used = Instant::now();
            }
        }
        match self.call(i, &e, kind, tab, &m, a, reply) {
            Ok(Now::Later) => {}
            Ok(Now::Value(v)) => self.reply(reply, Ok(v)),
            Err(x) => self.reply(reply, Err(x)),
        }
    }

    fn reply(&mut self, reply: u64, result: Result<Value, String>) {
        let text = match result {
            Ok(Value::Null) => "{\"v\":null}".to_string(),
            Ok(v) => json!({ "v": v }).to_string(),
            Err(x) => json!({ "x": x }).to_string(),
        };
        self.actions.push(Action::Reply { reply, text });
    }

    fn push(&mut self, end: &str, what: Value) {
        let Some(e) = self.ends.get_mut(end) else { return };
        e.queue.push(what);
        if let Some(reply) = e.poll.take() {
            let all = Value::Array(std::mem::take(&mut e.queue));
            self.reply(reply, Ok(all));
        }
    }

    fn push_where(&mut self, what: &Value, to: impl Fn(&Endpoint) -> bool) {
        let ends: Vec<_> = self.ends.iter().filter(|(_, e)| to(e)).map(|(k, _)| k.clone()).collect();
        for e in ends {
            self.push(&e, what.clone());
        }
    }

    /// Tells an add-on's own pages about something, and wakes the background page if it listens.
    fn emit(&mut self, i: usize, name: &str, args: Value) {
        if !self.addons[i].saved.enabled {
            return;
        }
        let what = event(name, args);
        let uuid = self.addons[i].saved.uuid.clone();
        self.push_where(&what, |e| e.addon == uuid && matches!(e.kind, Kind::Popup | Kind::Page));
        if self.addons[i].saved.listens.contains(name) && self.wake(i, vec![Late::Event(what.clone())]).pop().is_some() {
            self.push_where(&what, |e| e.addon == uuid && e.kind == Kind::Background);
        }
    }

    /// A frame went away.
    fn end(&mut self, end: &str) {
        let Some(e) = self.ends.remove(end) else { return };
        if let Some(poll) = e.poll {
            self.reply(poll, Err("gone".into()));
        }
        let waiting: Vec<_> = self.pending.iter().filter(|(_, p)| p.left.contains(end)).map(|(k, _)| *k).collect();
        for id in waiting {
            self.no_answer(id, end);
        }
        let ports: Vec<_> = self.ports.iter().filter(|(_, p)| p.from == end || p.others.contains(end) || p.asked.contains(end)).map(|(k, _)| k.clone()).collect();
        for p in ports {
            self.leave_port(&p, end);
        }
    }

    /// The page in a tab is gone, with all its frames.
    pub fn tab_gone(&mut self, tab: u64) {
        let ends: Vec<_> = self.ends.iter().filter(|(_, e)| e.tab == Some(tab)).map(|(k, _)| k.clone()).collect();
        for e in ends {
            self.end(&e);
        }
    }

    pub fn popup_gone(&mut self, uuid: &str) {
        let ends: Vec<_> = self.ends.iter().filter(|(_, e)| e.addon == uuid && e.kind == Kind::Popup).map(|(k, _)| k.clone()).collect();
        for e in ends {
            self.end(&e);
        }
    }

    fn sender(&self, i: usize, end: &str, kind: Kind, tab: Option<u64>) -> Value {
        let a = &self.addons[i];
        let e = self.ends.get(end);
        let url = e.map_or("", |e| e.url.as_str());
        let mut sender = json!({ "id": a.saved.id, "url": url, "envType": if kind == Kind::Content { "content_child" } else { "addon_child" } });
        if url.starts_with(&self.base(a)) {
            sender["origin"] = self.base(a).into();
        } else if let Ok(u) = url::Url::parse(url) {
            sender["origin"] = u.origin().ascii_serialization().into();
        }
        if let Some(t) = tab.and_then(|t| self.tabs.iter().find(|x| x.id == t)) {
            // The add-on runs in this page, so its address is no news to it.
            sender["tab"] = self.tab_value(t, true);
            sender["frameId"] = e.map_or(0, |e| e.frame).into();
        }
        sender
    }

    fn send_message(&mut self, uuid: &str, from: &str, sender: Value, data: Value, reply: u64, to: Option<(u64, Option<u64>)>) {
        let hit = |e: &Endpoint| match to {
            Some((tab, frame)) => e.kind == Kind::Content && e.tab == Some(tab) && frame.is_none_or(|f| f == e.frame),
            None => e.kind != Kind::Content,
        };
        let left: HashSet<String> = self.ends.iter().filter(|(k, e)| e.addon == uuid && k.as_str() != from && hit(e)).map(|(k, _)| k.clone()).collect();
        if left.is_empty() {
            return self.reply(reply, Err(NO_RECEIVER.into()));
        }
        let id = self.number();
        self.pending.insert(id, Pending { reply, left: left.clone() });
        for e in left {
            self.push(&e, json!({ "k": "message", "id": id, "data": data, "sender": sender }));
        }
    }

    fn no_answer(&mut self, id: u64, end: &str) {
        let Some(p) = self.pending.get_mut(&id) else { return };
        p.left.remove(end);
        if p.left.is_empty() {
            let reply = self.pending.remove(&id).expect("there").reply;
            self.reply(reply, Ok(Value::Null));
        }
    }

    fn open_port(&mut self, uuid: &str, from: &str, port: String, name: String, sender: Value, to: Option<(u64, Option<u64>)>) {
        let hit = |e: &Endpoint| match to {
            Some((tab, frame)) => e.kind == Kind::Content && e.tab == Some(tab) && frame.is_none_or(|f| f == e.frame),
            None => e.kind != Kind::Content,
        };
        let asked: HashSet<String> = self.ends.iter().filter(|(k, e)| e.addon == uuid && k.as_str() != from && hit(e)).map(|(k, _)| k.clone()).collect();
        if asked.is_empty() {
            return self.push(from, json!({ "k": "portEnd", "port": port, "error": NO_RECEIVER }));
        }
        self.ports.insert(port.clone(), Port { addon: uuid.into(), from: from.into(), others: HashSet::new(), asked: asked.clone() });
        for e in asked {
            self.push(&e, json!({ "k": "connect", "port": port, "name": name, "sender": sender }));
        }
    }

    fn send_port(&mut self, port: &str, end: &str, data: Value) {
        let Some(p) = self.ports.get(port) else { return };
        // Those who were asked but didn't accept yet may still do so.
        let to: Vec<_> = if p.from == end { p.others.iter().chain(&p.asked).cloned().collect() } else if p.others.contains(end) { vec![p.from.clone()] } else { Vec::new() };
        for e in to {
            self.push(&e, json!({ "k": "port", "port": port, "data": data }));
        }
    }

    /// A port that `end` opened while the background page was still starting.
    fn waiting_port(&mut self, i: usize, id: &str, end: &str) -> Option<(&mut Vec<Value>, &mut bool)> {
        let Page::Starting(_, waiting) = &mut self.addons[i].page else { return None };
        waiting.iter_mut().find_map(|l| match l {
            Late::Connect { from, port, early, over, .. } if port == id && from == end => Some((early, over)),
            _ => None,
        })
    }

    fn leave_port(&mut self, port: &str, end: &str) {
        let Some(p) = self.ports.get_mut(port) else { return };
        p.others.remove(end);
        p.asked.remove(end);
        let over = p.from == end || (p.others.is_empty() && p.asked.is_empty());
        if !over {
            return;
        }
        let p = self.ports.remove(port).expect("there");
        for e in p.others.iter().chain(&p.asked).chain([&p.from]).filter(|e| *e != end) {
            self.push(e, json!({ "k": "portEnd", "port": port }));
        }
    }

    // What the app tells

    /// The tabs as they are now. Differences become events.
    pub fn set_tabs(&mut self, tabs: Vec<Tab>) {
        if tabs == self.tabs {
            return;
        }
        let old = std::mem::replace(&mut self.tabs, tabs);
        let gone: Vec<_> = old.iter().filter(|o| !self.tabs.iter().any(|t| t.id == o.id)).map(|t| (t.id, t.private)).collect();
        for (id, _) in &gone {
            self.tab_gone(*id);
            self.devtools_gone(*id);
        }
        for a in &mut self.addons {
            a.active_tabs.retain(|id, origin| self.tabs.iter().any(|t| t.id == *id && origin_of(&t.url) == *origin));
            // What was set for one tab only lasts until it goes to another page.
            a.tab_button.retain(|id, _| {
                let url = |list: &[Tab]| list.iter().find(|t| t.id == *id).map(|t| t.url.split('#').next().unwrap_or("").to_string());
                url(&self.tabs).is_some_and(|u| url(&old) == Some(u))
            });
        }
        let tabs = self.tabs.clone();
        for i in 0..self.addons.len() {
            if !self.addons[i].saved.enabled {
                continue;
            }
            let private = self.addons[i].saved.private;
            for (id, _) in gone.iter().filter(|(_, p)| private || !p) {
                self.emit(i, "tabs.onRemoved", json!([id, { "windowId": WINDOW, "isWindowClosing": false }]));
            }
            for t in tabs.iter().filter(|t| private || !t.private) {
                let seen = self.sees(i, t);
                let value = self.tab_value(t, seen);
                let Some(o) = old.iter().find(|o| o.id == t.id) else {
                    self.emit(i, "tabs.onCreated", json!([value]));
                    if t.active {
                        self.emit(i, "tabs.onActivated", json!([{ "tabId": t.id, "windowId": WINDOW }]));
                    }
                    continue;
                };
                if t.active && !o.active {
                    let before = old.iter().find(|t| t.active).map(|t| t.id);
                    self.emit(i, "tabs.onActivated", json!([{ "tabId": t.id, "previousTabId": before, "windowId": WINDOW }]));
                }
                let mut change = Map::new();
                if t.loading != o.loading {
                    change.insert("status".into(), if t.loading { "loading" } else { "complete" }.into());
                }
                if seen && t.url != o.url {
                    change.insert("url".into(), t.url.clone().into());
                }
                if seen && t.title != o.title {
                    change.insert("title".into(), t.title.clone().into());
                }
                if t.playing != o.playing {
                    change.insert("audible".into(), t.playing.into());
                }
                if t.asleep != o.asleep {
                    change.insert("discarded".into(), t.asleep.into());
                }
                if !change.is_empty() {
                    self.emit(i, "tabs.onUpdated", json!([t.id, change, value]));
                }
                let step = json!([{ "tabId": t.id, "frameId": 0, "parentFrameId": -1, "url": t.url, "timeStamp": millis() }]);
                let names: &[&str] = match (o.loading, t.loading) {
                    (false, true) => &["onBeforeNavigate"],
                    (true, false) => &["onDOMContentLoaded", "onCompleted"],
                    (true, true) if t.url != o.url => &["onCommitted"],
                    (false, false) if t.url != o.url => &["onHistoryStateUpdated"],
                    _ => &[],
                };
                for name in names {
                    self.emit(i, &format!("webNavigation.{name}"), step.clone());
                }
            }
        }
    }

    /// Whether an add-on may know a tab's address.
    fn sees(&self, i: usize, t: &Tab) -> bool {
        let a = &self.addons[i];
        self.has(i, "tabs") || a.active_tabs.contains_key(&t.id) || a.hosts.matches(&t.url) || t.url.starts_with(&self.base(a))
    }

    fn has(&self, i: usize, permission: &str) -> bool {
        let a = &self.addons[i];
        a.manifest.permissions.iter().any(|p| p == permission) || a.saved.granted.contains(permission)
    }

    /// Whether an add-on may change a tab's page.
    fn may_change(&self, i: usize, t: &Tab) -> bool {
        let a = &self.addons[i];
        (a.active_tabs.contains_key(&t.id) || a.hosts.matches(&t.url)) && (a.saved.private || !t.private) && t.url.starts_with("http")
    }

    fn tab_value(&self, t: &Tab, seen: bool) -> Value {
        let index = self.tabs.iter().position(|x| x.id == t.id);
        let mut v = json!({
            "id": t.id, "index": index, "windowId": WINDOW, "active": t.active, "highlighted": t.active, "selected": t.active, "pinned": false,
            "incognito": t.private, "discarded": t.asleep, "audible": t.playing, "hidden": false, "attention": false, "isArticle": false,
            "status": if t.loading { "loading" } else { "complete" }, "mutedInfo": { "muted": false }, "cookieStoreId": "firefox-default",
        });
        if seen {
            v["url"] = if t.url.is_empty() { "about:newtab" } else { &t.url }.into();
            v["title"] = t.title.clone().into();
        }
        v
    }

    /// The person pressed the add-on's button.
    pub fn press(&mut self, uuid: &str) {
        let Some(i) = self.find(uuid).filter(|i| self.addons[*i].saved.enabled) else { return };
        let Some(t) = self.tabs.iter().find(|t| t.active).cloned() else { return };
        let (private, url) = (t.private, t.url.clone());
        if private && !self.addons[i].saved.private {
            return self.actions.push(Action::Notify { title: self.addons[i].manifest.name.clone(), message: "Isn't allowed in private tabs. You can change that under Extensions.".into() });
        }
        self.addons[i].active_tabs.insert(t.id, origin_of(&url));
        match self.popup_of(i, Some(t.id)) {
            Some(url) => self.actions.push(Action::OpenPopup { addon: uuid.into(), url }),
            None => {
                let value = self.tab_value(&t, true);
                self.emit(i, "action.onClicked", json!([value, { "button": 0, "modifiers": [] }]));
            }
        }
    }

    fn popup_of(&self, i: usize, tab: Option<u64>) -> Option<String> {
        let a = &self.addons[i];
        let set = tab.and_then(|t| a.tab_button.get(&t)?.popup.clone()).or_else(|| a.button.popup.clone());
        let path = set.or_else(|| a.manifest.action.as_ref()?["default_popup"].as_str().map(String::from)).filter(|p| !p.is_empty())?;
        Some(self.address(a, &path))
    }

    pub fn press_menu(&mut self, uuid: &str, id: &Value) {
        let Some(i) = self.find(uuid) else { return };
        let Some(t) = self.tabs.iter().find(|t| t.active).cloned() else { return };
        self.addons[i].active_tabs.insert(t.id, origin_of(&t.url));
        let Some(m) = self.addons[i].menus.iter_mut().find(|m| &m.id == id) else { return };
        let mut info = json!({ "menuItemId": m.id, "editable": false, "pageUrl": t.url, "modifiers": [], "button": 0 });
        if let Some(parent) = m.details.get("parentId") {
            info["parentMenuItemId"] = parent.clone();
        }
        if m.details["type"] == "checkbox" || m.details["type"] == "radio" {
            let was = m.details["checked"].as_bool().unwrap_or(false);
            m.details["checked"] = (!was || m.details["type"] == "radio").into();
            info["wasChecked"] = was.into();
            info["checked"] = m.details["checked"].clone();
        }
        let value = self.tab_value(&t, true);
        self.emit(i, "menus.onClicked", json!([info, value]));
    }

    /// The answer to [`Action::Fetch`]: status, reason, final address, headers and the body as Base64.
    pub fn fetched(&mut self, uuid: &str, reply: u64, mut result: Result<Value, String>) {
        self.finished(uuid);
        if self.strict.remove(&reply) {
            let own = self.find(uuid).map(|i| self.base(&self.addons[i]));
            let open = result.as_ref().is_ok_and(|r| {
                let allowed = r["headers"].as_array().into_iter().flatten().find(|h| h[0].as_str().is_some_and(|n| n.eq_ignore_ascii_case("access-control-allow-origin")));
                allowed.and_then(|h| h[1].as_str()).is_some_and(|v| v == "*" || Some(v) == own.as_deref())
            });
            if !open {
                result = Err("NetworkError when attempting to fetch resource.".into());
            }
        }
        self.reply(reply, result);
    }

    pub fn answer(&mut self, reply: u64, result: Result<Value, String>) {
        self.reply(reply, result);
    }

    /// The new tab for [`Action::OpenTab`].
    pub fn opened(&mut self, reply: u64, tab: Tab) {
        let value = self.tab_value(&tab, true);
        self.reply(reply, Ok(value));
    }

    pub fn permit(&mut self, uuid: &str, reply: u64, permissions: &[String], yes: bool) {
        if let Some(i) = self.find(uuid).filter(|_| yes) {
            self.addons[i].saved.granted.extend(permissions.iter().cloned());
            self.refresh_hosts(i);
            self.save();
            let (origins, names): (Vec<_>, Vec<_>) = permissions.iter().partition(|p| is_pattern(p));
            self.emit(i, "permissions.onAdded", json!([{ "origins": origins, "permissions": names }]));
        }
        self.reply(reply, Ok(yes.into()));
    }

    fn refresh_hosts(&mut self, i: usize) {
        let a = &mut self.addons[i];
        a.hosts = Patterns::new(a.manifest.hosts.iter().chain(a.saved.granted.iter().filter(|p| is_pattern(p))).map(String::as_str));
    }

    fn finished(&mut self, uuid: &str) {
        if let Some(i) = self.find(uuid) {
            let a = &mut self.addons[i];
            a.waiting = a.waiting.saturating_sub(1);
            if let Page::On(used) = &mut a.page {
                *used = Instant::now();
            }
        }
    }

    // What scripts can ask for

    #[allow(clippy::too_many_arguments)]
    fn call(&mut self, i: usize, end: &str, kind: Kind, tab: Option<u64>, method: &str, args: Vec<Value>, reply: u64) -> Answer {
        let uuid = self.addons[i].saved.uuid.clone();
        let arg = |n: usize| args.get(n).cloned().unwrap_or(Value::Null);
        let null = || Ok(Now::Value(Value::Null));
        // These are open to scripts in web pages too.
        match method {
            "hello" => {
                let top = arg(1).as_bool().unwrap_or(false);
                // The first frame of a new page comes before all others.
                if top {
                    let old: Vec<_> = self.ends.iter().filter(|(k, e)| e.addon == uuid && e.kind == kind && e.tab == tab && k.as_str() != end).map(|(k, _)| k.clone()).collect();
                    for e in old {
                        self.end(&e);
                    }
                }
                let frame = if top { 0 } else { self.number() };
                let url = arg(0).as_str().unwrap_or("").to_string();
                let e = self.ends.entry(end.into()).or_insert(Endpoint { addon: uuid, kind, tab, url: String::new(), frame, queue: Vec::new(), poll: None });
                e.url = url;
                return null();
            }
            "poll" => {
                let Some(e) = self.ends.get_mut(end) else { return Err("gone".into()) };
                if e.queue.is_empty() {
                    if let Some(old) = e.poll.replace(reply) {
                        self.reply(old, Ok(json!([])));
                    }
                    return Ok(Now::Later);
                }
                return Ok(Value::Array(std::mem::take(&mut e.queue)).into());
            }
            "bye" => {
                self.end(end);
                return null();
            }
            "runtime.sendMessage" => {
                let sender = self.sender(i, end, kind, tab);
                let late = Late::Message { from: end.into(), sender, data: arg(0), reply };
                // The background page can't wake itself, and doesn't hear itself.
                let now = if kind == Kind::Background { Some(late) } else { self.wake(i, vec![late]).pop() };
                if let Some(Late::Message { sender, data, .. }) = now {
                    self.send_message(&uuid, end, sender, data, reply, None);
                }
                return Ok(Now::Later);
            }
            "answer" => {
                let id = arg(0).as_u64().unwrap_or(0);
                match arg(1).as_str() {
                    _ if !self.pending.get(&id).is_some_and(|p| p.left.contains(end)) => {}
                    Some("none") => self.no_answer(id, end),
                    how => {
                        let p = self.pending.remove(&id).expect("checked");
                        let result = if how == Some("error") { Err(arg(2).as_str().unwrap_or("").into()) } else { Ok(arg(2)) };
                        self.reply(p.reply, result);
                    }
                }
                return null();
            }
            "port.open" => {
                let (port, name) = (arg(0).as_str().unwrap_or("").to_string(), arg(1).as_str().unwrap_or("").to_string());
                if self.ports.contains_key(&port) || !port.starts_with(&format!("{end}/")) {
                    return Err("Wrong port".into());
                }
                let sender = self.sender(i, end, kind, tab);
                if let Some(to) = arg(2)["tab"].as_u64() {
                    if kind == Kind::Content {
                        return Err("Not allowed here".into());
                    }
                    self.open_port(&uuid, end, port, name, sender, Some((to, arg(2)["frame"].as_u64())));
                    return null();
                }
                let late = Late::Connect { from: end.into(), port, name, sender, early: Vec::new(), over: false };
                let now = if kind == Kind::Background { Some(late) } else { self.wake(i, vec![late]).pop() };
                if let Some(Late::Connect { port, name, sender, .. }) = now {
                    self.open_port(&uuid, end, port, name, sender, None);
                }
                return null();
            }
            "port.accept" => {
                if let Some(p) = arg(0).as_str().and_then(|p| self.ports.get_mut(p)) {
                    if p.asked.remove(end) {
                        p.others.insert(end.into());
                    }
                }
                return null();
            }
            "port.send" => {
                let port = arg(0).as_str().unwrap_or("").to_string();
                match self.waiting_port(i, &port, end) {
                    Some((early, _)) => early.push(arg(1)),
                    None => self.send_port(&port, end, arg(1)),
                }
                return null();
            }
            "port.close" => {
                let port = arg(0).as_str().unwrap_or("").to_string();
                match self.waiting_port(i, &port, end) {
                    Some((_, over)) => *over = true,
                    None => self.leave_port(&port, end),
                }
                return null();
            }
            "resource" => {
                let url = arg(0).as_str().unwrap_or("").to_string();
                let path = url.strip_prefix(&self.base(&self.addons[i])).ok_or("Not a file of this add-on")?;
                let found = self.resource(&uuid, path, Some(kind));
                if found.status != 200 {
                    return Err("NetworkError when attempting to fetch resource.".into());
                }
                return Ok(json!({ "type": found.mime, "body": BASE64_STANDARD.encode(&found.body) }).into());
            }
            "executed" => {
                let id = arg(0).as_u64().unwrap_or(0);
                let Some(Job::Execute { reply, plain }) = self.jobs.remove(&id) else { return null() };
                let result = match (arg(1).as_bool(), plain) {
                    (Some(true), true) => Ok(json!([arg(2)])),
                    (Some(true), false) => Ok(json!([{ "frameId": 0, "result": arg(2) }])),
                    (_, true) => Err(arg(2).as_str().unwrap_or("").into()),
                    (_, false) => Ok(json!([{ "frameId": 0, "error": { "message": arg(2) } }])),
                };
                self.reply(reply, result);
                return null();
            }
            _ => {}
        }
        if let Some(what) = method.strip_prefix("storage.") {
            return self.storage(i, what, &arg(0), arg(1)).map(Now::Value);
        }
        if kind == Kind::Content {
            return Err(format!("{method} isn't available to scripts in web pages"));
        }
        let find_tab = |v: &Value| -> Result<Tab, String> {
            let private = self.addons[i].saved.private;
            let found = match v.as_u64() {
                Some(id) => self.tabs.iter().find(|t| t.id == id && (private || !t.private)),
                None => self.tabs.iter().find(|t| t.active && (private || !t.private)),
            };
            found.cloned().ok_or_else(|| format!("Invalid tab ID: {v}"))
        };
        // Many calls take an optional tab first.
        let (first, second) = if arg(0).is_object() { (Value::Null, arg(0)) } else { (arg(0), arg(1)) };
        match method {
            "listen" => {
                let name = arg(0).as_str().unwrap_or("").to_string();
                if self.addons[i].saved.listens.insert(name) {
                    self.save();
                }
            }
            "ready" => self.page_ready(i),
            "closeSelf" => match (kind, tab) {
                (Kind::Popup, _) => self.actions.push(Action::ClosePopup { addon: uuid }),
                (Kind::Page, Some(tab)) => self.actions.push(Action::CloseTab { tab }),
                _ => {}
            },
            "popupSize" => self.actions.push(Action::PopupSize { addon: uuid, width: arg(0).as_f64().unwrap_or(0.0), height: arg(1).as_f64().unwrap_or(0.0) }),
            "runtime.openOptionsPage" => {
                let a = &self.addons[i];
                let page = a.manifest.options_page.as_ref().ok_or("This add-on has no options page")?;
                let url = self.address(a, page);
                self.actions.push(Action::OpenTab { url, active: true, reply: None });
            }
            "runtime.setUninstallURL" => {}
            "runtime.reload" => {
                self.stop(i);
                self.start_page(i, Vec::new());
                self.actions.push(Action::ScriptsChanged);
            }

            "tabs.query" => {
                let q = arg(0);
                let private = self.addons[i].saved.private;
                let urls = texts(&q["url"]);
                let patterns = Patterns::new(urls.iter().map(String::as_str));
                let is = |k: &str, v: bool| q[k].as_bool().is_none_or(|w| w == v);
                let found = self.tabs.iter().enumerate().filter(|(n, t)| {
                    let seen = self.sees(i, t);
                    (private || !t.private)
                        && is("active", t.active)
                        && is("highlighted", t.active)
                        && is("discarded", t.asleep)
                        && is("audible", t.playing)
                        && is("pinned", false)
                        && is("currentWindow", true)
                        && is("lastFocusedWindow", true)
                        && q["windowId"].as_i64().is_none_or(|w| w == WINDOW || w == -2)
                        && q["index"].as_u64().is_none_or(|w| w == *n as u64)
                        && q["status"].as_str().is_none_or(|s| (s == "loading") == t.loading)
                        && (urls.is_empty() || (seen && (patterns.matches(&t.url) || urls.iter().any(|u| *u == t.url))))
                        && q["title"].as_str().is_none_or(|w| seen && glob_hit(w, &t.title))
                });
                return Ok(Value::Array(found.map(|(_, t)| self.tab_value(t, self.sees(i, t))).collect()).into());
            }
            "tabs.get" => {
                let t = find_tab(&arg(0))?;
                return Ok(self.tab_value(&t, self.sees(i, &t)).into());
            }
            "tabs.getCurrent" => return Ok(self.tabs.iter().find(|t| Some(t.id) == tab).map_or(Value::Null, |t| self.tab_value(t, true)).into()),
            "tabs.create" | "windows.create" => {
                let list = texts(&arg(0)["url"]);
                let active = method == "windows.create" || arg(0)["active"].as_bool().unwrap_or(true);
                let url = list.first().map(|u| self.resolve(i, end, u)).transpose()?.unwrap_or_default();
                // The first answers the call. A window here is a tab.
                self.actions.push(Action::OpenTab { url, active, reply: (method == "tabs.create").then_some(reply) });
                for u in list.iter().skip(1) {
                    let url = self.resolve(i, end, u)?;
                    self.actions.push(Action::OpenTab { url, active: false, reply: None });
                }
                if method == "tabs.create" {
                    return Ok(Now::Later);
                }
                return Ok(self.window(i, false).into());
            }
            "tabs.update" => {
                let t = find_tab(&first)?;
                if let Some(url) = second["url"].as_str() {
                    let url = self.resolve(i, end, url)?;
                    self.actions.push(Action::LoadTab { tab: t.id, url });
                }
                if second["active"] == true || second["highlighted"] == true {
                    self.actions.push(Action::SelectTab { tab: t.id });
                }
                return Ok(self.tab_value(&t, self.sees(i, &t)).into());
            }
            "tabs.remove" => {
                let list = if arg(0).is_array() { arg(0).as_array().cloned().unwrap_or_default() } else { vec![arg(0)] };
                for v in list.iter().filter(|v| v.is_u64()) {
                    let tab = find_tab(v)?.id;
                    self.actions.push(Action::CloseTab { tab });
                }
            }
            "tabs.reload" => {
                let tab = find_tab(&first)?.id;
                self.actions.push(Action::ReloadTab { tab });
            }
            "tabs.duplicate" => {
                let t = find_tab(&arg(0))?;
                self.actions.push(Action::OpenTab { url: t.url, active: true, reply: Some(reply) });
                return Ok(Now::Later);
            }
            "tabs.goBack" | "tabs.goForward" => {
                let tab = find_tab(&arg(0))?.id;
                self.actions.push(Action::StepTab { tab, by: if method == "tabs.goBack" { -1 } else { 1 } });
            }
            "tabs.getZoom" => return Ok(json!(find_tab(&arg(0))?.zoom).into()),
            "tabs.setZoom" => {
                let (v, zoom) = if args.len() > 1 { (arg(0), arg(1)) } else { (Value::Null, arg(0)) };
                let tab = find_tab(&v)?.id;
                self.actions.push(Action::ZoomTab { tab, zoom: zoom.as_f64().unwrap_or(1.0) });
            }
            "tabs.discard" => {
                let list = arg(0).as_array().cloned().unwrap_or_else(|| vec![arg(0)]);
                for v in list.iter().filter(|v| v.is_u64()) {
                    let tab = find_tab(v)?.id;
                    self.actions.push(Action::SleepTab { tab });
                }
            }
            "tabs.detectLanguage" => return Ok(Value::from("und").into()),
            "tabs.sendMessage" => {
                let t = find_tab(&arg(0))?;
                let sender = self.sender(i, end, kind, tab);
                self.send_message(&uuid, end, sender, arg(1), reply, Some((t.id, arg(2)["frameId"].as_u64())));
                return Ok(Now::Later);
            }
            "tabs.executeScript" | "scripting.executeScript" => {
                let plain = method.starts_with("tabs");
                let details = if plain { second } else { arg(0) };
                let t = find_tab(if plain { &first } else { &details["target"]["tabId"] })?;
                if !self.may_change(i, &t) {
                    return Err("Missing host permission for the tab".into());
                }
                if t.asleep {
                    return Err("The tab is asleep".into());
                }
                let a = &self.addons[i];
                let files = if plain { texts(&details["file"]) } else { texts(&details["files"]) };
                let main = details["world"] == "MAIN";
                let code = match details["code"].as_str() {
                    // Code from `tabs.executeScript` can be any statements, and its last value counts.
                    Some(code) if plain => format!("(0, eval)({})", json!(code)),
                    Some(code) => code.to_string(),
                    None => scripts::statements(&files, &a.root),
                };
                if main {
                    // The page's own world has no way back to the app.
                    let script = scripts::as_block(&code);
                    self.run_in(&uuid, t.id, &details, None, &script)?;
                    return Ok(json!([{ "frameId": 0, "result": null }]).into());
                }
                let config = self.config(a, Kind::Content, t.private);
                let id = self.number();
                let script = scripts::execute(&config, &self.platform.send, id, &code);
                self.run_in(&uuid, t.id, &details, Some(scripts::world_of(&uuid)), &script)?;
                self.jobs.insert(id, Job::Execute { reply, plain });
                return Ok(Now::Later);
            }
            "tabs.insertCSS" | "scripting.insertCSS" | "tabs.removeCSS" | "scripting.removeCSS" => {
                let plain = method.starts_with("tabs");
                let details = if plain { second } else { arg(0) };
                let t = find_tab(if plain { &first } else { &details["target"]["tabId"] })?;
                if !self.may_change(i, &t) {
                    return Err("Missing host permission for the tab".into());
                }
                let a = &self.addons[i];
                let files = if plain { texts(&details["file"]) } else { texts(&details["files"]) };
                let css = details["code"].as_str().or(details["css"].as_str()).map_or_else(|| scripts::styles(&files, &a.root), String::from);
                let code = if method.ends_with("insertCSS") { scripts::add_style(&css) } else { scripts::remove_style(&css) };
                let script = scripts::execute(&self.config(a, Kind::Content, t.private), &self.platform.send, 0, &code);
                self.run_in(&uuid, t.id, &details, Some(scripts::world_of(&uuid)), &script)?;
            }
            "scripting.registerContentScripts" | "scripting.updateContentScripts" => {
                for s in arg(0).as_array().into_iter().flatten() {
                    let id = s["id"].as_str().ok_or("A script needs an id")?.to_string();
                    let old = self.addons[i].registered.get(&id).map(|(v, _)| v.clone());
                    let whole = match (method.ends_with("registerContentScripts"), old) {
                        (true, Some(_)) => return Err(format!("Duplicate script id: {id}")),
                        (true, None) => s.clone(),
                        (false, None) => return Err(format!("Nonexistent script id: {id}")),
                        (false, Some(mut old)) => {
                            for (k, v) in s.as_object().into_iter().flatten() {
                                old[k.as_str()] = v.clone();
                            }
                            old
                        }
                    };
                    self.addons[i].registered.insert(id, (whole.clone(), ContentScript::read(&whole)));
                }
                self.keep_scripts(i);
                self.actions.push(Action::ScriptsChanged);
            }
            "scripting.getRegisteredContentScripts" => {
                let ids = texts(&arg(0)["ids"]);
                let list = self.addons[i].registered.iter().filter(|(id, _)| ids.is_empty() || ids.contains(id)).map(|(_, (v, _))| v.clone());
                return Ok(Value::Array(list.collect()).into());
            }
            "scripting.unregisterContentScripts" => {
                let ids = arg(0)["ids"].is_array().then(|| texts(&arg(0)["ids"]));
                self.addons[i].registered.retain(|id, _| ids.as_ref().is_some_and(|l| !l.contains(id)));
                self.keep_scripts(i);
                self.actions.push(Action::ScriptsChanged);
            }
            "contentScripts.register" => {
                let details = arg(0);
                let file = |k: &str| texts(&Value::Array(details[k].as_array().into_iter().flatten().map(|f| f["file"].clone()).collect()));
                let mut script = ContentScript::read(&details);
                (script.js, script.css) = (file("js"), file("css"));
                let id = format!("registered-{}", self.number());
                self.addons[i].registered.insert(id.clone(), (details, script));
                self.actions.push(Action::ScriptsChanged);
                return Ok(Value::from(id).into());
            }
            "contentScripts.unregister" => {
                self.addons[i].registered.remove(arg(0).as_str().unwrap_or(""));
                self.actions.push(Action::ScriptsChanged);
            }

            "windows.get" | "windows.getCurrent" | "windows.getLastFocused" => return Ok(self.window(i, arg(args.len().saturating_sub(1))["populate"] == true).into()),
            "windows.getAll" => return Ok(json!([self.window(i, arg(0)["populate"] == true)]).into()),
            "windows.update" => return Ok(self.window(i, false).into()),
            "windows.remove" => {}

            "webNavigation.getFrame" | "webNavigation.getAllFrames" => {
                let t = find_tab(&arg(0)["tabId"])?;
                let mut all = self.frames(&t);
                if method.ends_with("getFrame") {
                    all.retain(|f| f["frameId"].as_u64() == Some(arg(0)["frameId"].as_u64().unwrap_or(0)));
                    return Ok(all.pop().unwrap_or(Value::Null).into());
                }
                return Ok(Value::Array(all).into());
            }

            "permissions.contains" | "permissions.request" | "permissions.remove" => {
                let list: Vec<String> = ["permissions", "origins"].iter().flat_map(|k| texts(&arg(0)[*k])).collect();
                let a = &self.addons[i];
                let held = |p: &String| a.manifest.permissions.contains(p) || a.manifest.hosts.contains(p) || a.saved.granted.contains(p) || (is_pattern(p) && covers(a, p));
                if method == "permissions.contains" {
                    return Ok(Value::from(list.iter().all(held)).into());
                }
                if method == "permissions.remove" {
                    let a = &mut self.addons[i];
                    let before = a.saved.granted.len();
                    a.saved.granted.retain(|p| !list.contains(p));
                    let changed = a.saved.granted.len() != before;
                    self.refresh_hosts(i);
                    self.save();
                    return Ok(Value::from(changed).into());
                }
                let new: Vec<String> = list.iter().filter(|p| !held(p)).cloned().collect();
                if new.is_empty() {
                    return Ok(Value::from(true).into());
                }
                let open = Patterns::new(a.manifest.optional.iter().map(String::as_str));
                let declared = |p: &String| a.manifest.optional.contains(p) || (is_pattern(p) && open.matches(&p.replacen("*://", "https://", 1).replace('*', "x")));
                if let Some(p) = new.iter().find(|p| !declared(p)) {
                    return Err(format!("Cannot request permission {p} since it was not declared in the manifest"));
                }
                let lines = explain(&new);
                self.actions.push(Action::AskPermission { reply, addon: uuid, name: a.manifest.name.clone(), lines, permissions: new });
                return Ok(Now::Later);
            }
            "permissions.getAll" => {
                let a = &self.addons[i];
                let (origins, names): (Vec<_>, Vec<_>) = a.manifest.permissions.iter().chain(&a.manifest.hosts).chain(&a.saved.granted).partition(|p| is_pattern(p));
                return Ok(json!({ "permissions": names, "origins": origins }).into());
            }

            "alarms.create" => {
                let (name, info) = (arg(0).as_str().unwrap_or("").to_string(), arg(1));
                let every = info["periodInMinutes"].as_f64().map(|m| (m * 60_000.0).max(1000.0));
                let due = info["when"].as_f64().or(info["delayInMinutes"].as_f64().map(|m| millis() + m * 60_000.0)).or(every.map(|e| millis() + e)).unwrap_or_else(millis);
                self.addons[i].alarms.insert(name, Alarm { due, every });
            }
            "alarms.get" | "alarms.getAll" => {
                let one = |(name, a): (&String, &Alarm)| json!({ "name": name, "scheduledTime": a.due, "periodInMinutes": a.every.map(|e| e / 60_000.0) });
                let all = &self.addons[i].alarms;
                if method == "alarms.getAll" {
                    return Ok(Value::Array(all.iter().map(one).collect()).into());
                }
                return Ok(all.get_key_value(arg(0).as_str().unwrap_or("")).map_or(Value::Null, one).into());
            }
            "alarms.clear" => return Ok(Value::from(self.addons[i].alarms.remove(arg(0).as_str().unwrap_or("")).is_some()).into()),
            "alarms.clearAll" => {
                let had = !self.addons[i].alarms.is_empty();
                self.addons[i].alarms.clear();
                return Ok(Value::from(had).into());
            }

            "notifications.create" => {
                if self.has(i, "notifications") {
                    let text = |k: &str| arg(1)[k].as_str().unwrap_or("").to_string();
                    self.actions.push(Action::Notify { title: text("title"), message: text("message") });
                }
                let id = arg(0).as_str().map_or_else(|| format!("notice-{}", self.next + 1), String::from);
                self.number();
                return Ok(Value::from(id).into());
            }
            "notifications.clear" => return Ok(Value::from(true).into()),
            "notifications.getAll" => return Ok(json!({}).into()),

            "menus.create" => {
                let details = arg(0);
                let id = details["id"].clone();
                self.addons[i].menus.retain(|m| m.id != id);
                self.addons[i].menus.push(Menu { id, details });
            }
            "menus.update" => {
                if let Some(m) = self.addons[i].menus.iter_mut().find(|m| m.id == arg(0)) {
                    for (k, v) in arg(1).as_object().into_iter().flatten() {
                        m.details[k.as_str()] = v.clone();
                    }
                }
            }
            "menus.remove" => self.addons[i].menus.retain(|m| m.id != arg(0) && m.details["parentId"] != arg(0)),
            "menus.removeAll" => self.addons[i].menus.clear(),
            "menus.refresh" => {}

            "fetch" => {
                let request = arg(0);
                let url = request["url"].as_str().unwrap_or("").to_string();
                let mut headers: Vec<(String, String)> =
                    request["headers"].as_array().into_iter().flatten().filter_map(|h| Some((h[0].as_str()?.into(), h[1].as_str()?.into()))).collect();
                if !url.starts_with("http") {
                    return Err("NetworkError when attempting to fetch resource.".into());
                }
                if !self.addons[i].hosts.matches(&url) {
                    headers.push(("origin".into(), self.base(&self.addons[i])));
                    self.strict.insert(reply);
                }
                self.addons[i].waiting += 1;
                self.actions.push(Action::Fetch {
                    reply,
                    addon: uuid,
                    url,
                    method: request["method"].as_str().unwrap_or("GET").into(),
                    headers,
                    body: request["body"].as_str().map(String::from),
                });
                return Ok(Now::Later);
            }

            _ => {
                if let Some(what) = method.strip_prefix("declarativeNetRequest.") {
                    return self.net_request(i, what, &arg(0));
                }
                if let Some(what) = method.strip_prefix("webRequest.") {
                    return self.web_request(i, end, what, &args);
                }
                if let Some(what) = method.strip_prefix("action.") {
                    return self.button(i, what, arg(0)).map(Now::Value);
                }
                let space = method.split('.').next().unwrap_or("");
                if !["history", "bookmarks", "downloads"].contains(&space) {
                    return Err(format!("{method} isn't available in this browser"));
                }
                if !self.has(i, space) {
                    return Err(format!("This add-on needs the permission {space}"));
                }
                self.actions.push(Action::Ask { reply, method: method.into(), args });
                return Ok(Now::Later);
            }
        }
        null()
    }

    /// An address an add-on opens, which may be relative to its own pages.
    fn resolve(&self, i: usize, end: &str, url: &str) -> Result<String, String> {
        let a = &self.addons[i];
        let here = self.ends.get(end).map(|e| e.url.as_str()).filter(|u| u.starts_with(&self.base(a))).map_or_else(|| self.address(a, "/"), String::from);
        if url.starts_with("about:newtab") || url.starts_with("about:home") || url == "about:blank" {
            return Ok(String::new());
        }
        let full = url::Url::parse(&here).and_then(|u| u.join(url)).map_err(|_| format!("Invalid url: {url}"))?.to_string();
        if full.starts_with("http") || full.starts_with(&self.base(a)) {
            return Ok(full);
        }
        Err(format!("Illegal URL: {url}"))
    }

    fn window(&self, i: usize, populate: bool) -> Value {
        let private = self.addons[i].saved.private;
        let mut w = json!({
            "id": WINDOW, "focused": true, "type": "normal", "state": "normal", "alwaysOnTop": false, "top": 0, "left": 0, "width": 1280, "height": 800,
            "incognito": self.tabs.iter().any(|t| t.active && t.private),
        });
        if populate {
            w["tabs"] = self.tabs.iter().filter(|t| private || !t.private).map(|t| self.tab_value(t, self.sees(i, t))).collect();
        }
        w
    }

    fn storage(&mut self, i: usize, what: &str, area: &Value, arg: Value) -> Result<Value, String> {
        let area = match area.as_str() {
            Some("local") => "local",
            Some("sync") => "sync",
            Some("session") => "session",
            _ => return Err("Unknown storage area".into()),
        };
        let store = self.addons[i].storage.get_mut(area).expect("made at the start");
        let mut changes = Map::new();
        match what {
            "get" => {
                let one = |k: &String| store.get(k).map(|v| (k.clone(), v.clone()));
                return Ok(match &arg {
                    Value::Null => store.clone(),
                    Value::Object(defaults) => defaults.iter().map(|(k, d)| one(k).unwrap_or((k.clone(), d.clone()))).collect(),
                    keys => texts(keys).iter().filter_map(one).collect(),
                }
                .into());
            }
            "getBytesInUse" => {
                let keys = (!arg.is_null()).then(|| texts(&arg));
                let size = store.iter().filter(|(k, _)| keys.as_ref().is_none_or(|l| l.contains(k))).map(|(k, v)| k.len() + v.to_string().len());
                return Ok(size.sum::<usize>().into());
            }
            "set" => {
                for (k, v) in arg.as_object().ok_or("storage.set needs an object")? {
                    let old = store.insert(k.clone(), v.clone());
                    if old.as_ref() != Some(v) {
                        let mut change = json!({ "newValue": v });
                        if let Some(old) = old {
                            change["oldValue"] = old;
                        }
                        changes.insert(k.clone(), change);
                    }
                }
            }
            "remove" => {
                for k in texts(&arg) {
                    if let Some(old) = store.remove(&k) {
                        changes.insert(k, json!({ "oldValue": old }));
                    }
                }
            }
            "clear" => changes = std::mem::take(store).into_iter().map(|(k, old)| (k, json!({ "oldValue": old }))).collect(),
            _ => return Err(format!("storage.{what} isn't available")),
        }
        if changes.is_empty() {
            return Ok(Value::Null);
        }
        let uuid = self.addons[i].saved.uuid.clone();
        let file = match area {
            "local" => Some("storage"),
            "sync" => Some("sync"),
            _ => None,
        };
        if let Some(file) = file {
            write(&self.dir.join(format!("{uuid}.{file}.json")), &self.addons[i].storage[area]).map_err(|e| format!("Couldn't save: {e}"))?;
        }
        let args = json!([changes, area]);
        let what = event("storage.onChanged", args.clone());
        self.push_where(&what, |e| e.addon == uuid && e.kind == Kind::Content);
        self.emit(i, "storage.onChanged", args);
        Ok(Value::Null)
    }

    fn button(&mut self, i: usize, what: &str, details: Value) -> Result<Value, String> {
        let on = details["tabId"].as_u64().or(details.as_u64());
        match what {
            "getTitle" | "getBadgeText" | "getPopup" | "getBadgeBackgroundColor" | "isEnabled" => {
                let info = self.info(&self.addons[i], on);
                return Ok(match what {
                    "getTitle" => info.title.into(),
                    "getBadgeText" => info.badge.into(),
                    "getPopup" => self.popup_of(i, on).unwrap_or_default().into(),
                    "isEnabled" => info.button_enabled.into(),
                    _ => json!(info.badge_color.unwrap_or([0, 0, 0, 0])),
                });
            }
            "getUserSettings" => return Ok(json!({ "isOnToolbar": true })),
            "openPopup" => {
                let tab = self.tabs.iter().find(|t| t.active).map(|t| t.id);
                let url = self.popup_of(i, tab).ok_or("This add-on has no popup")?;
                let addon = self.addons[i].saved.uuid.clone();
                self.actions.push(Action::OpenPopup { addon, url });
                return Ok(Value::Null);
            }
            _ => {}
        }
        let a = &mut self.addons[i];
        let button = match on {
            Some(tab) => a.tab_button.entry(tab).or_default(),
            None => &mut a.button,
        };
        let text = |k: &str| details[k].as_str().map(String::from);
        match what {
            "setTitle" => button.title = text("title"),
            "setBadgeText" => button.badge = text("text").or(details["text"].as_i64().map(|n| n.to_string())).unwrap_or_default(),
            "setBadgeBackgroundColor" => button.badge_color = Some(details["color"].clone()),
            "setBadgeTextColor" => {}
            "setPopup" => button.popup = text("popup"),
            "setIcon" => button.icon = best_icon(&details["icon"], 32),
            "enable" => button.disabled = false,
            "disable" => button.disabled = true,
            _ => return Err(format!("action.{what} isn't available")),
        }
        Ok(Value::Null)
    }
}

fn event(name: &str, args: Value) -> Value {
    json!({ "k": "event", "name": name, "args": args })
}

/// Sites its content scripts run on count as permissions too.
fn script_hosts(m: &Manifest) -> Vec<String> {
    m.raw["content_scripts"].as_array().into_iter().flatten().flat_map(|s| texts(&s["matches"])).collect()
}

/// Whether the add-on's sites include every site of `pattern`, judged by an example.
fn covers(a: &Addon, pattern: &str) -> bool {
    if pattern == "<all_urls>" || pattern.starts_with("*://*/") {
        return a.manifest.hosts.iter().chain(&a.saved.granted).any(|p| p == "<all_urls>" || p == "*://*/*");
    }
    a.hosts.matches(&pattern.replacen("*://", "https://", 1).replace('*', "x"))
}

fn origin_of(url: &str) -> String {
    url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default()
}

fn glob_hit(glob: &str, text: &str) -> bool {
    regex_lite::Regex::new(&crate::pattern::glob_to_regex(glob)).is_ok_and(|r| r.is_match(text))
}

fn millis() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// Pages could recognise a person by an add-on's address, so it is random for every install.
fn uuid() -> String {
    use std::hash::{BuildHasher, RandomState};
    let (a, b) = (RandomState::new().hash_one(1), RandomState::new().hash_one(2));
    format!("{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0xfff, b & 0xffff_ffff_ffff)
}

fn write<T: Serialize + ?Sized>(path: &Path, value: &T) -> io::Result<()> {
    let temp = path.with_extension("new");
    fs::write(&temp, serde_json::to_vec(value)?)?;
    fs::rename(temp, path)
}

fn color(v: &Value) -> Option<[u8; 4]> {
    if let Some(list) = v.as_array() {
        let n = |i: usize| list.get(i).and_then(Value::as_u64).map(|n| n.min(255) as u8);
        return Some([n(0)?, n(1)?, n(2)?, n(3).unwrap_or(255)]);
    }
    let text = v.as_str()?;
    let Some(hex) = text.strip_prefix('#') else {
        return Some(match text {
            "red" => [255, 0, 0, 255],
            "green" => [0, 128, 0, 255],
            "blue" => [0, 0, 255, 255],
            "gray" | "grey" => [128, 128, 128, 255],
            "black" => [0, 0, 0, 255],
            _ => return None,
        });
    };
    let digits: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    match digits.len() {
        3 | 4 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17, digits.get(3).map_or(255, |a| a * 17)]),
        6 | 8 => {
            let n = |i: usize| digits.get(i * 2).map(|d| d * 16 + digits[i * 2 + 1]);
            Some([n(0)?, n(1)?, n(2)?, n(3).unwrap_or(255)])
        }
        _ => None,
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "html" | "htm" | "xhtml" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "txt" | "md" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Puts our script before every other one of the page.
fn with_api(body: Vec<u8>) -> Vec<u8> {
    const TAG: &str = "<script src=\"/_api.js\"></script>";
    let text = String::from_utf8_lossy(&body);
    let lower = text.to_ascii_lowercase();
    // After the doctype, which only counts at the very start.
    let find = |tag: &str| {
        let at = lower.find(tag)?;
        lower[at..].find('>').map(|end| at + end + 1)
    };
    let at = find("<head>").or_else(|| find("<head ")).or_else(|| find("<html")).or_else(|| find("<!doctype")).unwrap_or(0);
    format!("{}{TAG}{}", &text[..at], &text[at..]).into_bytes()
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| bytes.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        host: Host,
        replies: HashMap<u64, Value>,
        others: Vec<Action>,
        next: u64,
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("extensions-host-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn platform() -> Platform {
        Platform { os: "linux".into(), language: "en-GB".into(), origin: "moz-extension://".into(), send: "send".into(), ..Default::default() }
    }

    const MANIFEST: &str = r#"{"manifest_version": 3, "name": "Test", "version": "1", "browser_specific_settings": {"gecko": {"id": "t@test"}},
        "permissions": ["storage", "activeTab", "scripting"], "host_permissions": ["*://*.site.test/*"], "optional_permissions": ["history"],
        "background": {"scripts": ["b.js"]}, "action": {"default_popup": "p.html"},
        "web_accessible_resources": [{"resources": ["open/*"], "matches": ["<all_urls>"]}],
        "content_scripts": [{"matches": ["*://*.site.test/*"], "js": ["c.js"]}]}"#;

    impl Rig {
        fn new(name: &str) -> (Self, String) {
            let mut host = Host::open(dir(name), platform()).unwrap();
            let files = [("manifest.json", MANIFEST), ("b.js", ""), ("c.js", "hi"), ("p.html", "<!doctype html><html><head><title>x"), ("open/a.txt", "a")];
            let offer = host.offer(&package::pack(&files)).unwrap();
            assert_eq!(offer.can, ["Read and change everything on site.test"]);
            host.accept(offer).unwrap();
            let uuid = host.list()[0].uuid.clone();
            (Self { host, replies: HashMap::new(), others: Vec::new(), next: 0 }, uuid)
        }

        fn call(&mut self, uuid: &str, kind: Kind, tab: Option<u64>, end: &str, m: &str, a: Value) -> u64 {
            self.next += 1;
            self.host.message(uuid, kind, tab, &json!({ "e": end, "m": m, "a": a }).to_string(), self.next);
            self.collect();
            self.next
        }

        fn collect(&mut self) {
            for a in self.host.take_actions() {
                match a {
                    Action::Reply { reply, text } => {
                        assert!(self.replies.insert(reply, serde_json::from_str(&text).unwrap()).is_none(), "answered twice");
                    }
                    a => self.others.push(a),
                }
            }
        }

        fn ready(&mut self, uuid: &str) {
            self.call(uuid, Kind::Background, None, "bg", "hello", json!(["moz-extension://x/_background.html", true]));
            self.call(uuid, Kind::Background, None, "bg", "ready", json!([]));
        }
    }

    fn tab(id: u64, url: &str) -> Tab {
        Tab { id, url: url.into(), active: true, ..Default::default() }
    }

    #[test]
    fn a_message_wakes_the_background_page_and_gets_its_answer() {
        let (mut r, u) = Rig::new("message");
        assert!(r.host.take_actions().iter().any(|a| matches!(a, Action::StartBackground { .. })));
        r.host.set_tabs(vec![tab(7, "https://a.site.test/")]);
        r.call(&u, Kind::Content, Some(7), "c", "hello", json!(["https://a.site.test/", true]));
        let asked = r.call(&u, Kind::Content, Some(7), "c", "runtime.sendMessage", json!([{ "n": 1 }]));
        assert!(!r.replies.contains_key(&asked));
        r.ready(&u);
        let poll = r.call(&u, Kind::Background, None, "bg", "poll", json!([]));
        let got = r.replies[&poll]["v"].clone();
        assert_eq!(got[0]["name"], "runtime.onInstalled");
        assert_eq!((&got[1]["data"], &got[1]["sender"]["tab"]["id"], &got[1]["sender"]["tab"]["url"]), (&json!({ "n": 1 }), &json!(7), &json!("https://a.site.test/")));
        r.call(&u, Kind::Background, None, "bg", "answer", json!([got[1]["id"], "value", "yes"]));
        assert_eq!(r.replies[&asked], json!({ "v": "yes" }));

        // A listener that goes away without an answer must not leave the sender waiting.
        let asked = r.call(&u, Kind::Content, Some(7), "c", "runtime.sendMessage", json!([1]));
        r.host.background_gone(&u);
        r.collect();
        assert_eq!(r.replies[&asked], json!({ "v": null }));
    }

    #[test]
    fn ports_connect_talk_and_close() {
        let (mut r, u) = Rig::new("ports");
        r.ready(&u);
        r.call(&u, Kind::Content, Some(1), "c", "hello", json!(["https://a.site.test/", true]));
        r.call(&u, Kind::Content, Some(1), "c", "port.open", json!(["c/1", "chat", null]));
        r.call(&u, Kind::Background, None, "bg", "port.accept", json!(["c/1"]));
        r.call(&u, Kind::Background, None, "bg", "port.send", json!(["c/1", "hello"]));
        let poll = r.call(&u, Kind::Content, Some(1), "c", "poll", json!([]));
        assert_eq!(r.replies[&poll]["v"], json!([{ "k": "port", "port": "c/1", "data": "hello" }]));
        let poll = r.call(&u, Kind::Content, Some(1), "c", "poll", json!([]));
        assert!(!r.replies.contains_key(&poll));
        r.call(&u, Kind::Background, None, "bg", "port.close", json!(["c/1"]));
        assert_eq!(r.replies[&poll]["v"][0]["k"], "portEnd");
    }

    #[test]
    fn what_goes_through_a_port_waits_for_the_background_page() {
        let (mut r, u) = Rig::new("early");
        r.call(&u, Kind::Content, Some(1), "c", "hello", json!(["https://a.site.test/", true]));
        r.call(&u, Kind::Content, Some(1), "c", "port.open", json!(["c/1", "chat", null]));
        r.call(&u, Kind::Content, Some(1), "c", "port.send", json!(["c/1", "one"]));
        r.call(&u, Kind::Content, Some(1), "c", "port.send", json!(["c/1", "two"]));
        r.call(&u, Kind::Content, Some(1), "c", "port.close", json!(["c/1"]));
        r.ready(&u);
        let poll = r.call(&u, Kind::Background, None, "bg", "poll", json!([]));
        let got: Vec<_> = r.replies[&poll]["v"].as_array().unwrap().iter().filter(|p| p["port"] == "c/1").map(|p| (p["k"].clone(), p["data"].clone())).collect();
        assert_eq!(json!(got), json!([["connect", null], ["port", "one"], ["port", "two"], ["portEnd", null]]));
    }

    #[test]
    fn web_pages_and_scripts_in_them_get_less() {
        let (mut r, u) = Rig::new("rights");
        r.ready(&u);
        r.host.set_tabs(vec![tab(1, "https://other.test/")]);
        let refused = r.call(&u, Kind::Content, Some(1), "c", "tabs.query", json!([{}]));
        assert!(r.replies[&refused]["x"].is_string());
        let forged = r.call(&u, Kind::Content, Some(1), "bg", "poll", json!([]));
        assert_eq!(r.replies[&forged]["x"], "Wrong sender");
        let seen = r.call(&u, Kind::Background, None, "bg", "tabs.query", json!([{ "active": true }]));
        assert_eq!(r.replies[&seen]["v"][0].get("url"), None);
        let run = json!([{ "target": { "tabId": 1 }, "code": "1" }]);
        let refused = r.call(&u, Kind::Background, None, "bg", "scripting.executeScript", run.clone());
        assert!(r.replies[&refused]["x"].is_string());
        // Pressing the button lets it into this tab, until the tab goes elsewhere.
        r.host.press(&u);
        r.others.clear();
        r.call(&u, Kind::Background, None, "bg", "scripting.executeScript", run.clone());
        assert!(matches!(r.others.last(), Some(Action::Run { tab: 1, .. })), "{:?}", r.others);
        r.host.set_tabs(vec![tab(1, "https://third.test/")]);
        let refused = r.call(&u, Kind::Background, None, "bg", "scripting.executeScript", run);
        assert!(r.replies[&refused]["x"].is_string());

        assert_eq!(r.host.resource(&u, "/c.js", None).status, 404);
        assert_eq!(r.host.resource(&u, "/_api.js", None).status, 404);
        assert_eq!(r.host.resource(&u, "/open/a.txt", None).status, 200);
        assert_eq!(r.host.resource(&u, "/open/%2e%2e/c.js", None).status, 404);
        let page = String::from_utf8(r.host.resource(&u, "/p.html?x", Some(Kind::Popup)).body).unwrap();
        assert!(page.starts_with("<!doctype html><html><head><script src=\"/_api.js\"></script><title>"), "{page}");
        let history = r.call(&u, Kind::Background, None, "bg", "history.search", json!([{}]));
        assert!(r.replies[&history]["x"].is_string());
    }

    #[test]
    fn requests_need_a_permission_or_the_sites_consent() {
        let (mut r, u) = Rig::new("fetch");
        r.ready(&u);
        for (url, headers, open) in [
            ("https://a.site.test/x", json!([]), true),
            ("https://other.test/x", json!([]), false),
            ("https://other.test/x", json!([["Access-Control-Allow-Origin", "*"]]), true),
        ] {
            let asked = r.call(&u, Kind::Background, None, "bg", "fetch", json!([{ "url": url, "method": "GET", "headers": [] }]));
            assert!(matches!(r.others.last(), Some(Action::Fetch { .. })));
            r.host.fetched(&u, asked, Ok(json!({ "status": 200, "headers": headers })));
            r.collect();
            assert_eq!(r.replies[&asked].get("v").is_some(), open, "{url} {headers}");
        }
    }

    #[test]
    fn storage_tells_scripts_and_survives_a_restart_and_an_update() {
        let (mut r, u) = Rig::new("storage");
        r.ready(&u);
        r.call(&u, Kind::Content, Some(1), "c", "hello", json!(["https://a.site.test/", true]));
        let poll = r.call(&u, Kind::Content, Some(1), "c", "poll", json!([]));
        r.call(&u, Kind::Background, None, "bg", "storage.set", json!(["local", { "a": 1 }]));
        assert_eq!(r.replies[&poll]["v"][0]["args"], json!([{ "a": { "newValue": 1 } }, "local"]));
        let offer = r.host.offer(&package::pack(&[("manifest.json", &MANIFEST.replace("\"1\"", "\"2\""))])).unwrap();
        assert!(offer.updates && !offer.wants_more);
        r.host.accept(offer).unwrap();
        let folder = r.host.dir.clone();
        let mut host = Host::open(&folder, platform()).unwrap();
        assert_eq!((host.list().len(), host.list()[0].release.as_str()), (1, "2"));
        host.message(&u, Kind::Popup, None, &json!({ "e": "p", "m": "storage.get", "a": ["local", { "a": 0, "b": 5 }] }).to_string(), 1);
        assert!(host.take_actions().contains(&Action::Reply { reply: 1, text: json!({ "v": { "a": 1, "b": 5 } }).to_string() }));
        host.remove(&u);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "only the empty list stays");
        fs::remove_dir_all(folder).unwrap();
    }


    #[test]
    fn rules_and_lasting_scripts_survive_a_restart() {
        let place = dir("rules");
        let work = place.join("work");
        fs::create_dir_all(work.join(".git")).unwrap();
        fs::write(work.join(".git/x"), "").unwrap();
        fs::write(work.join("r.json"), r#"[{"id": 1, "action": {"type": "block"}, "condition": {"requestDomains": ["ads.test"]}}]"#).unwrap();
        fs::write(
            work.join("manifest.json"),
            r#"{"manifest_version": 3, "name": "R", "version": "1", "permissions": ["declarativeNetRequest", "scripting"], "action": {},
                "declarative_net_request": {"rule_resources": [{"id": "a", "enabled": true, "path": "r.json"}]}}"#,
        )
        .unwrap();
        let mut host = Host::open(place.join("kept"), platform()).unwrap();
        let offer = host.offer_folder(&work).unwrap();
        assert!(offer.can == ["Block what pages load"] && offer.missing.is_empty());
        host.accept(offer).unwrap();
        let info = host.list()[0].clone();
        assert!(!info.root.join(".git").exists() && info.source == Some(work));
        let mut r = Rig { host, replies: HashMap::new(), others: Vec::new(), next: 0 };
        let blocked = |h: &Host, host: &str| h.rules().first().map_or(Vec::new(), |r| rules::patterns(&r.list, host));
        assert_eq!(blocked(&r.host, "a.test").len(), 2);

        let allow = json!([{ "addRules": [{ "id": 1, "action": { "type": "allowAllRequests" }, "condition": { "requestDomains": ["a.test"] } }] }]);
        r.others.clear();
        let n = r.call(&info.uuid, Kind::Popup, None, "p", "declarativeNetRequest.updateDynamicRules", allow.clone());
        assert!(r.replies[&n].get("x").is_none() && r.others.contains(&Action::RulesChanged));
        let n = r.call(&info.uuid, Kind::Popup, None, "p", "declarativeNetRequest.updateDynamicRules", allow);
        assert!(r.replies[&n]["x"].as_str().unwrap().contains("already"));
        r.call(&info.uuid, Kind::Popup, None, "p", "scripting.registerContentScripts", json!([[{ "id": "s", "js": ["s.js"], "matches": ["<all_urls>"] }]]));

        let mut host = Host::open(place.join("kept"), platform()).unwrap();
        assert!(blocked(&host, "a.test").is_empty() && blocked(&host, "b.test").len() == 2);
        assert_eq!(host.scripts(false).len(), 1);
        host.enable(&info.uuid, false);
        assert!(host.rules().is_empty());
        fs::remove_dir_all(place).unwrap();
    }

    /// An extension that watches requests, with one listener for each `(event, blocking)`.
    fn watcher(name: &str, listeners: &[(&str, bool)]) -> (Rig, String) {
        let mut host = Host::open(dir(name), platform()).unwrap();
        let manifest = r#"{"manifest_version": 2, "name": "W", "version": "1", "permissions": ["webRequest", "webRequestBlocking", "*://*.site.test/*", "*://*.ads.test/*"],
            "background": {"scripts": ["b.js"]}, "web_accessible_resources": ["/empty.js"]}"#;
        let offer = host.offer(&package::pack(&[("manifest.json", manifest), ("b.js", ""), ("empty.js", "0")])).unwrap();
        host.accept(offer).unwrap();
        let u = host.list()[0].uuid.clone();
        let mut r = Rig { host, replies: HashMap::new(), others: Vec::new(), next: 0 };
        r.call(&u, Kind::Background, None, "bg", "hello", json!(["moz-extension://x/_background.html", true]));
        for (n, (event, blocks)) in listeners.iter().enumerate() {
            let extra = if *blocks { json!(["blocking", "requestHeaders", "responseHeaders", "requestBody"]) } else { json!([]) };
            r.call(&u, Kind::Background, None, "bg", "webRequest.listen", json!([event, n, { "urls": ["<all_urls>"] }, extra]));
        }
        r.call(&u, Kind::Background, None, "bg", "ready", json!([]));
        // The first takes what waits already, the second stays open.
        r.request(&u);
        r.request(&u);
        (r, u)
    }

    impl Rig {
        /// The newest request that the background page was told of.
        fn request(&mut self, u: &str) -> Value {
            let told = self.replies.drain().filter_map(|(n, v)| Some((n, v["v"].as_array()?.iter().rfind(|p| p["k"] == "request")?.clone())));
            let last = told.max_by_key(|(n, _)| *n).map_or(Value::Null, |(_, v)| v);
            self.call(u, Kind::Background, None, "bg", "poll", json!([]));
            last
        }

        fn devtools(&mut self, method: &str, p: Value) {
            self.host.devtools(3, method, &p);
            self.collect();
        }

        fn sent(&mut self) -> Vec<(String, Value)> {
            std::mem::take(&mut self.others).into_iter().filter_map(|a| if let Action::DevTools { method, params, .. } = a { Some((method, params)) } else { None }).collect()
        }
    }

    fn paused(id: &str, net: &str, url: &str, kind: &str) -> Value {
        json!({ "requestId": id, "networkId": net, "frameId": "F", "resourceType": kind, "request": { "url": url, "method": "GET", "headers": { "Accept": "*/*", "User-Agent": "x" } } })
    }

    #[test]
    fn requests_wait_for_extensions() {
        let (mut r, u) = watcher("web", &[("onBeforeRequest", true), ("onBeforeSendHeaders", true), ("onHeadersReceived", true), ("onCompleted", false)]);
        let start = r.host.devtools_open(3, false);
        assert_eq!((start[0].0.as_str(), start[0].1["patterns"].as_array().unwrap().len()), ("Fetch.enable", 2));
        r.devtools("Page.frameNavigated", json!({ "frame": { "id": "F", "url": "https://site.test/" } }));
        let ask = |r: &mut Rig| r.request(&u);

        r.devtools("Fetch.requestPaused", paused("1", "n1", "https://x.ads.test/a.js", "Script"));
        let first = ask(&mut r);
        assert_eq!((&first["details"]["type"], &first["details"]["documentUrl"], &first["details"]["thirdParty"]), (&json!("script"), &json!("https://site.test/"), &json!(true)));
        assert!(r.sent().is_empty());
        r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([first["ask"], [{ "cancel": true }]]));
        assert_eq!(r.sent(), [("Fetch.failRequest".to_string(), json!({ "requestId": "1", "errorReason": "BlockedByClient" }))]);

        // A file of the extension takes the place of what was asked for.
        r.devtools("Fetch.requestPaused", paused("2", "n2", "https://ads.test/b.js", "Script"));
        let q = ask(&mut r);
        r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([q["ask"], [{ "redirectUrl": format!("moz-extension://{u}/empty.js?x") }]]));
        let sent = r.sent().pop().unwrap();
        assert_eq!((sent.0.as_str(), &sent.1["body"], &sent.1["responseCode"]), ("Fetch.fulfillRequest", &json!("MA=="), &json!(200)));

        // Headers change in both directions.
        r.devtools("Fetch.requestPaused", paused("3", "n3", "https://site.test/c", "XHR"));
        let q = ask(&mut r);
        r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([q["ask"], []]));
        let q = ask(&mut r);
        assert_eq!((&q["name"], &q["details"]["requestHeaders"][0]["name"]), (&json!("onBeforeSendHeaders"), &json!("Accept")));
        r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([q["ask"], [{ "requestHeaders": [{ "name": "accept", "value": "*/*" }, { "name": "DNT", "value": "1" }] }]]));
        assert_eq!(r.sent(), [("Fetch.continueRequest".to_string(), json!({ "requestId": "3", "headers": [{ "name": "Accept", "value": "*/*" }, { "name": "DNT", "value": "1" }] }))]);
        let mut back = paused("4", "n3", "https://site.test/c", "XHR");
        back["responseStatusCode"] = 200.into();
        back["responseHeaders"] = json!([{ "name": "Set-Cookie", "value": "a" }, { "name": "Set-Cookie", "value": "b" }]);
        r.devtools("Fetch.requestPaused", back);
        let q = ask(&mut r);
        r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([q["ask"], [{ "responseHeaders": [{ "name": "set-cookie", "value": "b" }] }]]));
        assert_eq!(r.sent(), [("Fetch.continueResponse".to_string(), json!({ "requestId": "4", "responseCode": 200, "responseHeaders": [{ "name": "Set-Cookie", "value": "b" }] }))]);
        r.devtools("Network.loadingFinished", json!({ "requestId": "n3" }));
        assert_eq!((&ask(&mut r)["name"], r.sent().len()), (&json!("onCompleted"), 0));

        // Sites it has no right to are none of its business.
        r.devtools("Fetch.requestPaused", paused("5", "n5", "https://other.test/", "Image"));
        assert_eq!(r.sent().len(), 1);

        // If it breaks, it starts again and gets another chance.
        r.devtools("Fetch.requestPaused", paused("6", "n6", "https://site.test/d", "Image"));
        r.others.clear();
        r.host.background_gone(&u);
        r.collect();
        assert!(r.others.iter().any(|a| matches!(a, Action::StartBackground { .. })));
        assert!(r.sent().is_empty());
        // Nothing waits for one that is off.
        r.host.enable(&u, false);
        r.collect();
        assert_eq!(r.sent().iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Fetch.continueRequest", "Fetch.disable"]);
    }

    #[test]
    fn engines_that_only_ask_first_get_a_verdict() {
        let (mut r, u) = watcher("view", &[("onBeforeRequest", true)]);
        let mut verdict = |url: &str, says: Value| {
            r.next += 1;
            let reply = r.next;
            r.host.view_request(3, false, "https://site.test/", url, "GET", Vec::new(), false, reply);
            r.collect();
            let id = r.host.held.keys().next().copied();
            if let Some(id) = id {
                r.call(&u, Kind::Background, None, "bg", "webRequest.answer", json!([id, [says]]));
            }
            r.others.drain(..).find_map(|a| if let Action::Verdict { verdict, .. } = a { Some(verdict) } else { None }).unwrap()
        };
        assert_eq!(verdict("https://site.test/a.png", json!({})), Verdict::Go { headers: None });
        assert_eq!(verdict("https://ads.test/a.png", json!({ "cancel": true })), Verdict::Cancel);
        assert_eq!(verdict("https://ads.test/?utm=1", json!({ "redirectUrl": "https://ads.test/" })), Verdict::Redirect { url: "https://ads.test/".into() });
        assert_eq!(verdict("https://ads.test/x", json!({ "redirectUrl": "data:text/plain,a%20b" })), Verdict::Instead { mime: "text/plain".into(), body: "YSBi".into() });
        assert_eq!(verdict("https://other.test/x", json!({ "cancel": true })), Verdict::Go { headers: None });
    }
}
