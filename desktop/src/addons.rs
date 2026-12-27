//! Firefox add-ons in the desktop app: their background pages, pop-ups and messages, and the
//! catalogue at addons.mozilla.org.

use crate::{
    bridge::{self, Hear, Plan, Responder, Said},
    full::TabId,
    http,
};
use bloodkite_core::Store;
use eframe::egui;
use extensions::{Action, Host, Info, Kind, Offer, Platform, SCHEME};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use wry::{
    http::{Request, Response},
    raw_window_handle::HasWindowHandle,
    WebContext, WebView, WebViewBuilder,
};

/// What add-on pages get as their address: engines on Windows only know `https`.
pub const ORIGIN: &str = if cfg!(windows) { "https://moz-extension." } else { "moz-extension://" };

const CATALOGUE: &str = "https://addons.mozilla.org/api/v5/addons";
const BIGGEST: u64 = 100_000_000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// An entry of the catalogue.
#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub users: u64,
    pub release: String,
    file: String,
    hash: String,
}

/// Answers from other threads.
enum News {
    Fetched { addon: String, reply: u64, result: Result<Value, String> },
    Found(Result<Vec<Found>, String>),
    Package { result: Result<Vec<u8>, String>, from_store: bool, ask: bool },
}

/// A question about an add-on that waits for the person.
pub enum Question {
    Add(Offer),
    Permission { addon: String, name: String, reply: u64, lines: Vec<String>, permissions: Vec<String> },
}

pub struct Popup {
    pub addon: String,
    pub url: String,
    pub view: Option<WebView>,
    pub bounds: Option<wry::Rect>,
    /// What its page would like to have, in CSS pixels.
    pub size: egui::Vec2,
}

#[derive(Default)]
pub struct Search {
    pub text: String,
    pub busy: bool,
    pub found: Option<Result<Vec<Found>, String>>,
}

/// Reachable from the engines' callbacks, which all run on the main thread.
struct Shared {
    replies: RefCell<(u64, HashMap<u64, Responder>)>,
    /// Actions for the app, which it takes in its next frame.
    rest: RefCell<Vec<Action>>,
    ctx: egui::Context,
}

pub struct Addons {
    host: Arc<Mutex<Host>>,
    shared: Rc<Shared>,
    news: (mpsc::Sender<News>, mpsc::Receiver<News>),
    backgrounds: HashMap<String, WebView>,
    pub popup: Option<Popup>,
    pub questions: Vec<Question>,
    pub search: Search,
    pub busy: bool,
    pub list: Vec<Info>,
    /// Grows whenever pages that are open now have old scripts.
    pub scripts_age: u64,
    checked: Option<Instant>,
}

impl Addons {
    pub fn new(ctx: &egui::Context, folder: &Path) -> std::io::Result<Self> {
        let os = if cfg!(windows) { "win" } else if cfg!(target_os = "macos") { "mac" } else { "linux" };
        let platform = Platform {
            os: os.into(),
            arch: if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86-64" }.into(),
            name: crate::NAME.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            language: sys_locale::get_locale().filter(|l| l.len() >= 2 && l != "C").map_or("en-US".into(), |l| l.split('.').next().unwrap_or("en-US").replace('_', "-")),
            send: bridge::SEND.into(),
            origin: ORIGIN.into(),
        };
        let host = Host::open(folder, platform)?;
        let shared = Shared { replies: RefCell::default(), rest: RefCell::default(), ctx: ctx.clone() };
        let mut addons = Self {
            list: host.list(),
            host: Arc::new(Mutex::new(host)),
            shared: Rc::new(shared),
            news: mpsc::channel(),
            backgrounds: HashMap::new(),
            popup: None,
            questions: Vec::new(),
            search: Search::default(),
            busy: false,
            scripts_age: 0,
            checked: None,
        };
        addons.after();
        Ok(addons)
    }

    /// Uses the host, then deals with what comes out.
    pub fn with<T>(&mut self, use_host: impl FnOnce(&mut Host) -> T) -> T {
        let out = use_host(&mut self.host.lock().unwrap());
        self.after();
        out
    }

    fn after(&mut self) {
        let mut host = self.host.lock().unwrap();
        pass_on(&mut host, &self.shared);
        self.list = host.list();
    }

    pub fn owner(&self, url: &str) -> Option<String> {
        url.starts_with(ORIGIN).then(|| self.host.lock().unwrap().owner(url).map(String::from)).flatten()
    }

    fn hear(&self) -> Hear {
        let (host, shared) = (Arc::clone(&self.host), Rc::downgrade(&self.shared));
        Rc::new(move |said: Said| {
            let Some(shared) = shared.upgrade() else { return };
            let reply = {
                let mut replies = shared.replies.borrow_mut();
                replies.0 += 1;
                let id = replies.0;
                replies.1.insert(id, said.respond);
                id
            };
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("{:?} {:?} {reply}: {}", said.kind, said.tab, said.text.chars().take(300).collect::<String>());
            }
            let mut host = host.lock().unwrap();
            host.message(&said.addon, said.kind, said.tab, &said.text, reply);
            pass_on(&mut host, &shared);
        })
    }

    /// What a tab's view needs so that add-ons work in it.
    pub fn plan(&self, tab: TabId, own: Option<String>, private: bool) -> Plan {
        let host = self.host.lock().unwrap();
        let page = own.is_some();
        Plan {
            tab: Some(tab),
            own: own.map(|a| (a, Kind::Page)),
            worlds: if page { Vec::new() } else { host.worlds(private) },
            scripts: if page { Vec::new() } else { host.scripts(private) },
            hear: self.hear(),
        }
    }

    /// Serves add-on files to a view. Its id says whose pages it shows.
    pub fn serve<'a>(&self, builder: WebViewBuilder<'a>) -> WebViewBuilder<'a> {
        let host = Arc::clone(&self.host);
        let serve = move |id: &str, request: Request<Vec<u8>>| {
            let uri = request.uri();
            let addon = uri.host().unwrap_or("");
            let kind = match id.split_once(' ') {
                Some((kind, own)) if own == addon => match kind {
                    "background" => Some(Kind::Background),
                    "popup" => Some(Kind::Popup),
                    "page" => Some(Kind::Page),
                    _ => None,
                },
                _ => None,
            };
            let found = host.lock().unwrap().resource(addon, uri.path(), kind);
            let mut response = Response::builder().status(found.status).header("content-type", found.mime);
            if kind.is_none() {
                // Fonts and modules that a web page may load need this too.
                response = response.header("access-control-allow-origin", "*");
            }
            if let Some(csp) = found.csp {
                response = response.header("content-security-policy", csp);
            }
            response.body(Cow::from(found.body)).unwrap_or_default()
        };
        #[cfg(windows)]
        let builder = wry::WebViewBuilderExtWindows::with_https_scheme(builder, true);
        builder.with_custom_protocol(SCHEME.into(), serve)
    }

    fn open_view(&self, window: &impl HasWindowHandle, context: &mut WebContext, addon: &str, kind: Kind, url: &str, bounds: wry::Rect) -> wry::Result<WebView> {
        let name = if kind == Kind::Popup { "popup" } else { "background" };
        let id = format!("{name} {addon}");
        let registered = cfg!(target_os = "linux") && context.is_custom_protocol_registered(SCHEME);
        let mut builder = WebViewBuilder::new_with_web_context(context).with_id(&id).with_bounds(bounds).with_focused(kind == Kind::Popup);
        if !registered {
            builder = self.serve(builder);
        }
        let base = format!("{ORIGIN}{addon}/");
        // A web page in this view would get the add-on's rights.
        let builder = builder.with_navigation_handler(move |url| url.starts_with(&base) || url == "about:blank");
        let view = builder.build_as_child(window)?;
        let plan = Plan { tab: None, own: Some((addon.into(), kind)), worlds: Vec::new(), scripts: Vec::new(), hear: self.hear() };
        plan.start(&view, url);
        Ok(view)
    }

    pub fn open_popup(&mut self, addon: String, url: String) {
        self.close_popup();
        self.popup = Some(Popup { addon, url, view: None, bounds: None, size: egui::vec2(360.0, 400.0) });
    }

    pub fn close_popup(&mut self) {
        if let Some(p) = self.popup.take() {
            self.with(|h| h.popup_gone(&p.addon));
        }
    }

    /// Creates and moves the views that show or run add-on pages.
    pub fn place(&mut self, window: &impl HasWindowHandle, context: &mut WebContext, area: Option<egui::Rect>, scale: f32) {
        let Some(area) = area else { return };
        if let Some(mut popup) = self.popup.take() {
            let bounds = crate::full::rect(area, scale);
            match &popup.view {
                None => match self.open_view(window, context, &popup.addon, Kind::Popup, &popup.url, bounds) {
                    Ok(view) => {
                        let _ = view.focus();
                        (popup.view, popup.bounds) = (Some(view), Some(bounds));
                    }
                    Err(e) => eprintln!("An add-on's pop-up didn't open: {e}"),
                },
                Some(view) if popup.bounds != Some(bounds) => {
                    let _ = view.set_bounds(bounds);
                    popup.bounds = Some(bounds);
                }
                Some(_) => {}
            }
            self.popup = Some(popup);
        }
    }

    pub fn start_background(&mut self, window: &impl HasWindowHandle, context: &mut WebContext, addon: String, url: &str) {
        // Out of sight, but not hidden: engines slow hidden pages down.
        let spot = egui::Rect::from_min_size(egui::pos2(-4000.0, -4000.0), egui::vec2(4.0, 4.0));
        match self.open_view(window, context, &addon, Kind::Background, url, crate::full::rect(spot, 1.0)) {
            Ok(view) => {
                self.backgrounds.insert(addon, view);
            }
            Err(e) => {
                eprintln!("An add-on didn't start: {e}");
                self.with(|h| h.background_gone(&addon));
            }
        }
    }

    pub fn stop_background(&mut self, addon: &str) {
        self.backgrounds.remove(addon);
    }

    pub fn views(&self) -> usize {
        self.backgrounds.len() + self.popup.iter().filter(|p| p.view.is_some()).count()
    }

    /// The actions that are left for the app.
    pub fn take_actions(&mut self) -> Vec<Action> {
        self.take_news();
        if let Some(wait) = self.with(Host::tick) {
            self.shared.ctx.request_repaint_after(wait);
        }
        std::mem::take(&mut self.shared.rest.borrow_mut())
    }

    pub fn fetch(&self, addon: String, reply: u64, request: http::Ask) {
        let (sender, ctx) = (self.news.0.clone(), self.shared.ctx.clone());
        std::thread::spawn(move || {
            let result = http::load(request).map(http::Answer::to_json);
            let _ = sender.send(News::Fetched { addon, reply, result });
            ctx.request_repaint();
        });
    }

    // Adding

    fn take_news(&mut self) {
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Fetched { addon, reply, result } => self.with(|h| h.fetched(&addon, reply, result)),
                News::Found(found) => {
                    self.search.busy = false;
                    self.search.found = Some(found);
                }
                News::Package { result, from_store, ask } => {
                    self.busy = false;
                    match result {
                        Ok(bytes) => self.offer(&bytes, from_store, ask),
                        Err(e) => self.notify("The add-on didn't download", &e),
                    }
                }
            }
        }
    }

    fn notify(&self, title: &str, message: &str) {
        self.shared.rest.borrow_mut().push(Action::Notify { title: title.into(), message: message.into() });
        self.shared.ctx.request_repaint();
    }

    /// Reads an add-on and asks the person about it. An update that wants nothing new goes in unasked.
    pub fn offer(&mut self, bytes: &[u8], from_store: bool, ask: bool) {
        match self.with(|h| h.offer(bytes, from_store)) {
            Ok(offer) if offer.updates && !offer.wants_more && !ask => {
                if let Err(e) = self.with(|h| h.accept(offer)) {
                    self.notify("An add-on didn't update", &e);
                }
            }
            Ok(offer) => self.questions.push(Question::Add(offer)),
            Err(e) => self.notify("This add-on can't be added", &e),
        }
    }

    pub fn offer_file(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(bytes) => self.offer(&bytes, false, true),
            Err(e) => self.notify("The add-on's file can't be read", &e.to_string()),
        }
    }

    pub fn answer(&mut self, yes: bool) {
        if self.questions.is_empty() {
            return;
        }
        match self.questions.remove(0) {
            Question::Add(offer) if yes => {
                let name = offer.name.clone();
                match self.with(|h| h.accept(offer)) {
                    Ok(()) => self.notify(&name, "Added. Open pages get it when they reload."),
                    Err(e) => self.notify("The add-on wasn't added", &e),
                }
            }
            Question::Add(offer) => self.with(|h| h.refuse(&offer)),
            Question::Permission { addon, reply, permissions, .. } => self.with(|h| h.permit(&addon, reply, &permissions, yes)),
        }
    }

    pub fn find(&mut self) {
        let text = self.search.text.trim().to_string();
        self.search.busy = true;
        let sort = if text.is_empty() { "&promoted=recommended&sort=users".to_string() } else { format!("&q={}", http::escape(&text)) };
        let url = format!("{CATALOGUE}/search/?app=firefox&type=extension&page_size=20{sort}");
        let (sender, ctx) = (self.news.0.clone(), self.shared.ctx.clone());
        std::thread::spawn(move || {
            let found = http::json(&url).map(|v| v["results"].as_array().into_iter().flatten().filter_map(Found::read).collect());
            let _ = sender.send(News::Found(found));
            ctx.request_repaint();
        });
    }

    pub fn get(&mut self, found: &Found) {
        self.busy = true;
        self.download(found.clone(), true);
    }

    fn download(&self, found: Found, ask: bool) {
        let (sender, ctx) = (self.news.0.clone(), self.shared.ctx.clone());
        std::thread::spawn(move || {
            let result = found.load();
            let _ = sender.send(News::Package { result, from_store: true, ask });
            ctx.request_repaint();
        });
    }

    /// Looks for newer releases of add-ons from the catalogue, once a day.
    pub fn update(&mut self) {
        if self.checked.is_some_and(|t| t.elapsed() < DAY) {
            return;
        }
        self.checked = Some(Instant::now());
        for info in self.list.iter().filter(|i| i.from_store && i.enabled) {
            let (id, release) = (info.id.clone(), info.release.clone());
            let (sender, ctx) = (self.news.0.clone(), self.shared.ctx.clone());
            std::thread::spawn(move || {
                let Ok(v) = http::json(&format!("{CATALOGUE}/addon/{}/", http::escape(&id))) else { return };
                let Some(found) = Found::read(&v).filter(|f| f.id == id && f.release != release) else { return };
                let _ = sender.send(News::Package { result: found.load(), from_store: true, ask: false });
                ctx.request_repaint();
            });
        }
    }

    pub fn quit(&mut self) {
        self.popup = None;
        self.backgrounds.clear();
    }
}

/// Answers scripts at once, and keeps everything else for the app.
fn pass_on(host: &mut Host, shared: &Shared) {
    for action in host.take_actions() {
        if let Action::Reply { reply, text } = action {
            let responder = shared.replies.borrow_mut().1.remove(&reply);
            if let Some(r) = responder {
                if std::env::var_os("ADDON_LOG").is_some() {
                    eprintln!("answer {reply}: {}", text.chars().take(300).collect::<String>());
                }
                r.respond(&text);
            }
        } else {
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("{}", format!("{action:?}").chars().take(200).collect::<String>());
            }
            shared.rest.borrow_mut().push(action);
            shared.ctx.request_repaint();
        }
    }
}

impl Found {
    fn read(v: &Value) -> Option<Self> {
        // Texts come in several languages, by code.
        let text = |v: &Value| match v {
            Value::Object(all) => all.get("en-US").or(all.values().find(|v| v.is_string())).and_then(Value::as_str).unwrap_or("").to_string(),
            v => v.as_str().unwrap_or("").to_string(),
        };
        let file = &v["current_version"]["file"];
        Some(Self {
            id: v["guid"].as_str()?.into(),
            name: text(&v["name"]),
            summary: text(&v["summary"]).replace(['\n', '\r'], " "),
            users: v["average_daily_users"].as_u64().unwrap_or(0),
            release: v["current_version"]["version"].as_str().unwrap_or("").into(),
            file: file["url"].as_str().filter(|u| u.starts_with("https://addons.mozilla.org/"))?.into(),
            hash: file["hash"].as_str()?.strip_prefix("sha256:")?.to_lowercase(),
        })
    }

    fn load(&self) -> Result<Vec<u8>, String> {
        use sha2::{Digest, Sha256};
        let answer = http::load(http::Ask { url: self.file.clone(), limit: BIGGEST, ..Default::default() })?;
        if answer.status != 200 {
            return Err(format!("addons.mozilla.org answered with error {}", answer.status));
        }
        let hash: String = Sha256::digest(&answer.body).iter().map(|b| format!("{b:02x}")).collect();
        if hash != self.hash {
            return Err("The file isn't the one that addons.mozilla.org promised.".into());
        }
        Ok(answer.body)
    }
}

/// Bookmarks, history and downloads for add-ons with a permission for them.
pub fn ask(store: &mut Store, method: &str, args: &[Value]) -> Result<Value, String> {
    let arg = args.first().cloned().unwrap_or_default();
    let mark = |b: &bloodkite_core::Bookmark| json!({ "id": b.url, "parentId": "unfiled_____", "title": b.title, "url": b.url, "type": "bookmark", "dateAdded": 0 });
    let hit = |text: &str, title: &str, url: &str| {
        let hay = format!("{title} {url}").to_lowercase();
        text.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    };
    let saved = |r: std::io::Result<bool>| r.map(|_| Value::Null).map_err(|e| e.to_string());
    match method {
        "history.search" => {
            let limit = arg["maxResults"].as_u64().unwrap_or(100) as usize;
            // Without a start, Firefox means the last day.
            let since = arg["startTime"].as_f64().map_or(bloodkite_core::now().saturating_sub(86_400), |ms| (ms / 1000.0) as u64);
            let text = arg["text"].as_str().unwrap_or("");
            let found = store.history().filter(|v| v.at >= since && hit(text, &v.title, &v.url)).take(limit);
            Ok(found.map(|v| json!({ "id": v.url, "url": v.url, "title": v.title, "lastVisitTime": v.at * 1000, "visitCount": v.count })).collect())
        }
        "history.getVisits" => Ok(store.history().filter(|v| arg["url"] == v.url).map(|v| json!({ "id": v.url, "visitId": "1", "visitTime": v.at * 1000 })).collect()),
        "history.addUrl" => {
            store.visit(arg["url"].as_str().unwrap_or(""), arg["title"].as_str().unwrap_or(""));
            Ok(Value::Null)
        }
        "history.deleteUrl" => {
            store.remove_visit(arg["url"].as_str().unwrap_or(""));
            Ok(Value::Null)
        }
        "bookmarks.search" => {
            let text = arg.as_str().or(arg["query"].as_str()).unwrap_or("");
            let fits = |b: &&bloodkite_core::Bookmark| hit(text, &b.title, &b.url) && arg["url"].as_str().is_none_or(|u| u == b.url);
            Ok(store.bookmarks.iter().filter(fits).map(mark).collect())
        }
        "bookmarks.getTree" => {
            let all: Vec<_> = store.bookmarks.iter().map(mark).collect();
            Ok(json!([{ "id": "root________", "title": "", "type": "folder", "children": [{ "id": "unfiled_____", "parentId": "root________", "title": "Bookmarks", "type": "folder", "children": all }] }]))
        }
        "bookmarks.getChildren" => Ok(store.bookmarks.iter().map(mark).collect()),
        "bookmarks.getRecent" => Ok(store.bookmarks.iter().rev().take(arg.as_u64().unwrap_or(10) as usize).map(mark).collect()),
        "bookmarks.get" => Ok(store.bookmarks.iter().filter(|b| arg == b.url || arg.as_array().is_some_and(|l| l.iter().any(|i| *i == b.url))).map(mark).collect()),
        "bookmarks.create" => {
            let (url, title) = (arg["url"].as_str().ok_or("Folders aren't supported")?, arg["title"].as_str().unwrap_or(""));
            if !store.is_bookmarked(url) {
                saved(store.toggle_bookmark(url, title))?;
            }
            Ok(mark(&bloodkite_core::Bookmark { url: url.into(), title: title.into() }))
        }
        "bookmarks.remove" => {
            let url = arg.as_str().unwrap_or("");
            if store.is_bookmarked(url) {
                saved(store.toggle_bookmark(url, ""))?;
            }
            Ok(Value::Null)
        }
        _ => Err(format!("{method} isn't available in this browser")),
    }
}
