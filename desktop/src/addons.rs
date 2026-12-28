//! Extensions in the desktop app: their background pages, pop-ups, messages and blocking rules.

use crate::{
    bridge::{self, devtools, Blocker, Hear, Plan, Respond, Said},
    full::TabId,
    http,
};
use blood_engine::{PageId, Remote, Setup};
use bloodkite_core::Store;
use eframe::egui;
use extensions::{catalogue::{self, Entry}, Action, Host, Info, Kind, Offer, Platform, Requests, Rules, OURS, SCHEME};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashMap, HashSet},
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

/// Our own ad blocker, which the settings know too.
pub const AD_BLOCKER: &str = "ad-blocker@bloodkite";

type Door = Box<dyn Fn(&str, Value)>;

/// Answers from other threads.
enum News {
    /// To a request of an add-on.
    Fetched { addon: String, reply: u64, result: Result<Value, String> },
    Found(Result<Vec<u8>, String>),
    /// What Mozilla's collection says about the add-on with this id.
    About(String, Result<Vec<u8>, String>),
    File { entry: Entry, asked: bool, result: Result<Vec<u8>, String> },
    Updates(Vec<u8>),
}

/// A search in Mozilla's collection.
#[derive(Default)]
pub struct Search {
    pub text: String,
    pub busy: bool,
    pub found: Option<Result<Vec<Entry>, String>>,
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
    /// Its page has said a size.
    pub sized: bool,
}

/// Reachable from the engines' callbacks, which all run on the main thread.
struct Shared {
    replies: RefCell<(u64, HashMap<u64, Respond>)>,
    /// Actions for the app, which it takes in its next frame.
    rest: RefCell<Vec<Action>>,
    /// Ways to send DevTools commands to tabs. Requests wait for them, so they are used at once.
    doors: RefCell<HashMap<TabId, Door>>,
    ctx: egui::Context,
}

pub struct Addons {
    host: Arc<Mutex<Host>>,
    shared: Rc<Shared>,
    news: (mpsc::Sender<News>, mpsc::Receiver<News>),
    pub search: Search,
    /// Ids of what is on its way from Mozilla's collection.
    pub coming: HashSet<String>,
    /// When we last asked the host whether updates are due.
    looked: Option<Instant>,
    backgrounds: HashMap<String, WebView>,
    pub popup: Option<Popup>,
    pub questions: Vec<Question>,
    pub list: Vec<Info>,
    /// Grows whenever pages that are open now have old scripts.
    pub scripts_age: u64,
    blocker: Blocker,
    /// The same for the rules on what pages load.
    pub rules_age: u64,
    rules: Vec<Rules>,
}

impl Addons {
    /// `block_ads` is what the person chose before the ad blocker was an extension.
    pub fn new(ctx: &egui::Context, folder: &Path, block_ads: bool) -> std::io::Result<Self> {
        let os = if cfg!(windows) { "win" } else if cfg!(target_os = "macos") { "mac" } else { "linux" };
        let platform = Platform {
            os: os.into(),
            arch: if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86-64" }.into(),
            name: crate::NAME.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            language: sys_locale::get_locale().filter(|l| l.len() >= 2 && l != "C").map_or("en-US".into(), |l| l.split('.').next().unwrap_or("en-US").replace('_', "-")),
            send: bridge::send().into(),
            origin: ORIGIN.into(),
            requests: if cfg!(windows) { Requests::All } else { Requests::None },
        };
        let mut host = Host::open(folder, platform)?;
        host.provide(OURS, |o| o.on && (o.id() != AD_BLOCKER || block_ads))?;
        let shared = Shared { replies: RefCell::default(), rest: RefCell::default(), doors: RefCell::default(), ctx: ctx.clone() };
        let mut addons = Self {
            list: host.list(),
            host: Arc::new(Mutex::new(host)),
            shared: Rc::new(shared),
            news: mpsc::channel(),
            search: Search::default(),
            coming: HashSet::new(),
            looked: None,
            backgrounds: HashMap::new(),
            popup: None,
            questions: Vec::new(),
            scripts_age: 0,
            blocker: Blocker::new(&folder.join("rules")),
            rules_age: 0,
            rules: Vec::new(),
        };
        addons.after();
        addons.take_rules();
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
                eprintln!("{:?} {:?} {reply}: {}", said.kind, said.tab, said.text.chars().take(900).collect::<String>());
            }
            let mut host = host.lock().unwrap();
            let frame = said.tab.and_then(|t| host.frame_of(t, said.context?));
            host.message_in(&said.addon, said.kind, said.tab, frame, &said.text, reply);
            pass_on(&mut host, &shared);
        })
    }

    /// A script on a page in fast mode called us.
    pub fn hear_fast(&self, tab: TabId, engine: Remote, page: PageId, context: i64, binding: &str, payload: &str) {
        let Some((addon, number, text)) = devtools::read(binding, payload) else { return };
        let number = number.to_string();
        let respond = Box::new(move |text: &str| engine.run_in(page, context, &devtools::answer(&number, text)));
        self.hear()(Said { addon: addon.into(), kind: Kind::Content, tab: Some(tab), text: text.into(), context: Some(context), respond });
    }

    /// What a page in fast mode needs so that add-ons work in it.
    pub fn setup(&self, tab: TabId, url: &str, private: bool, size: (u32, u32, f64)) -> Setup {
        let mut host = self.host.lock().unwrap();
        Setup {
            url: url.into(),
            private,
            size,
            commands: host.devtools_open(tab, private),
            blocked: self.blocked(private, &host_of(url)),
            bindings: host.worlds(private).into_iter().map(|(addon, world)| (format!("{}{addon}", devtools::BINDING), world)).collect(),
            scripts: host.scripts(private).into_iter().map(|s| (s.world, s.source)).collect(),
        }
    }

    /// Lets add-ons reach a page in fast mode that was just opened.
    pub fn opened_fast(&self, tab: TabId, engine: Remote, page: PageId) {
        self.shared.doors.borrow_mut().insert(tab, Box::new(move |method, params| engine.command(page, method, params)));
    }

    /// The same for a page in full mode, if its engine can do this.
    fn opened_full(&self, tab: TabId, view: &WebView, private: bool) -> Vec<(String, Value)> {
        let Some(door) = bridge::door(view) else { return Vec::new() };
        self.shared.doors.borrow_mut().insert(tab, door);
        self.host.lock().unwrap().devtools_open(tab, private)
    }

    /// Something that add-ons may want to know happened in a tab's page.
    pub fn devtools(&mut self, tab: TabId, method: &str, params: &Value) {
        self.with(|h| h.devtools(tab, method, params));
    }

    pub fn tab_gone(&mut self, tab: TabId) {
        self.shared.doors.borrow_mut().remove(&tab);
        self.with(|h| {
            h.tab_gone(tab);
            h.devtools_gone(tab);
        });
    }

    /// Reads the add-ons' rules anew. Open pages follow with [`Addons::block`].
    pub fn take_rules(&mut self) {
        self.rules = self.host.lock().unwrap().rules();
        self.blocker.set(&self.rules);
        self.rules_age += 1;
    }

    /// Makes a page in full mode follow the rules.
    pub fn block(&self, view: &WebView, private: bool, url: &str) {
        self.blocker.apply(view, private, &host_of(url));
    }

    /// Addresses that a page of `host` in fast mode must not load.
    pub fn blocked(&self, private: bool, host: &str) -> Vec<String> {
        devtools::blocked(&self.rules, private, host)
    }

    /// What a tab's view needs so that add-ons work in it.
    pub fn plan(&self, view: &WebView, tab: TabId, own: Option<String>, private: bool) -> Plan {
        let page = own.is_some();
        let commands = if page { Vec::new() } else { self.opened_full(tab, view, private) };
        let host = self.host.lock().unwrap();
        let (to, shared) = (Arc::clone(&self.host), Rc::downgrade(&self.shared));
        let devtools = Rc::new(move |method: &str, params: Value| {
            let Some(shared) = shared.upgrade() else { return };
            let mut host = to.lock().unwrap();
            host.devtools(tab, method, &params);
            pass_on(&mut host, &shared);
        });
        Plan {
            commands,
            devtools: Some(devtools),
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
        let plan = Plan { commands: Vec::new(), devtools: None, tab: None, own: Some((addon.into(), kind)), worlds: Vec::new(), scripts: Vec::new(), hear: self.hear() };
        plan.start(&view, url);
        Ok(view)
    }

    pub fn open_popup(&mut self, addon: String, url: String) {
        self.close_popup();
        self.popup = Some(Popup { addon, url, view: None, bounds: None, size: egui::vec2(360.0, 400.0), sized: false });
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
        while let Ok(news) = self.news.1.try_recv() {
            self.hear_news(news);
        }
        self.update();
        if let Some(wait) = self.with(Host::tick) {
            self.shared.ctx.request_repaint_after(wait);
        }
        std::mem::take(&mut self.shared.rest.borrow_mut())
    }

    pub fn fetch(&self, addon: String, reply: u64, request: http::Ask) {
        self.later(move || Some(News::Fetched { addon, reply, result: http::load(request).map(http::Answer::to_json) }));
    }

    fn later(&self, work: impl FnOnce() -> Option<News> + Send + 'static) {
        let (sender, ctx) = (self.news.0.clone(), self.shared.ctx.clone());
        std::thread::spawn(move || {
            if let Some(news) = work() {
                let _ = sender.send(news);
                ctx.request_repaint();
            }
        });
    }

    fn hear_news(&mut self, news: News) {
        match news {
            News::Fetched { addon, reply, result } => self.with(|h| h.fetched(&addon, reply, result)),
            News::Found(answer) => {
                self.search.busy = false;
                self.search.found = Some(answer.and_then(|a| self.host.lock().unwrap().entries(&a)));
            }
            News::About(id, answer) => {
                let entries = answer.and_then(|a| self.host.lock().unwrap().entries(&a));
                match entries.map(|all| all.into_iter().find(|e| e.id == id)) {
                    Ok(Some(entry)) => self.download(entry, true),
                    Ok(None) => self.not_added(&id, "Mozilla's collection doesn't have it any more."),
                    Err(e) => self.not_added(&id, &e),
                }
            }
            News::File { entry, asked, result } => {
                let offer = result.and_then(|bytes| self.with(|h| h.offer_entry(&entry, &bytes)));
                self.coming.remove(&entry.id);
                match offer {
                    // An update that wants nothing new goes in without a question.
                    Ok(offer) if !asked && !offer.wants_more => {
                        if let Err(e) = self.with(|h| h.accept(offer)) {
                            eprintln!("{} didn't update: {e}", entry.name);
                        }
                    }
                    Ok(offer) => self.questions.push(Question::Add(offer)),
                    Err(e) if asked => self.not_added(&entry.id, &e),
                    Err(e) => eprintln!("{} didn't update: {e}", entry.name),
                }
            }
            News::Updates(answer) => {
                let newer = self.host.lock().unwrap().updates(&answer);
                newer.into_iter().for_each(|e| self.download(e, false));
            }
        }
    }

    // Mozilla's collection

    /// Looks for what the person typed.
    pub fn find(&mut self) {
        self.search.busy = true;
        let url = self.host.lock().unwrap().search_url(&self.search.text);
        self.later(move || Some(News::Found(load(url, 8_000_000))));
    }

    /// Loads an add-on, and then asks about it.
    pub fn get(&mut self, id: &str) {
        if !self.coming.insert(id.into()) {
            return;
        }
        let known = self.search.found.iter().flatten().flatten().find(|e| e.id == id).cloned();
        if let Some(entry) = known {
            return self.download(entry, true);
        }
        let (id, url) = (id.to_string(), self.host.lock().unwrap().entry_url(id));
        self.later(move || Some(News::About(id, load(url, 8_000_000))));
    }

    fn download(&self, entry: Entry, asked: bool) {
        self.later(move || Some(News::File { result: load(entry.file.clone(), catalogue::BIGGEST), entry, asked }));
    }

    fn not_added(&mut self, id: &str, why: &str) {
        self.coming.remove(id);
        self.notify("This extension can't be added", why);
    }

    /// Looks for newer releases of what came from there, once a day.
    fn update(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(60 * 60)) {
            return;
        }
        self.looked = Some(Instant::now());
        if let Some(url) = self.host.lock().unwrap().updates_url() {
            self.later(move || load(url, 8_000_000).ok().map(News::Updates));
        }
    }

    // Adding

    fn notify(&self, title: &str, message: &str) {
        self.shared.rest.borrow_mut().push(Action::Notify { title: title.into(), message: message.into() });
        self.shared.ctx.request_repaint();
    }

    /// Reads an add-on and asks the person about it. `path` is a packed one or a developer's folder.
    pub fn offer_file(&mut self, path: &Path) {
        if path.is_dir() {
            let offer = self.with(|h| h.offer_folder(path));
            return self.ask(offer);
        }
        match std::fs::read(path) {
            Ok(bytes) => self.offer(&bytes),
            Err(e) => self.notify("This file can't be read", &e.to_string()),
        }
    }

    pub fn offer(&mut self, bytes: &[u8]) {
        let offer = self.with(|h| h.offer(bytes));
        self.ask(offer);
    }

    fn ask(&mut self, offer: Result<Offer, String>) {
        match offer {
            // A developer who tries a change needs no question, unless it wants more than before.
            Ok(offer) if offer.updates && !offer.wants_more && offer.source.is_some() => {
                self.questions.insert(0, Question::Add(offer));
                self.answer(true);
            }
            Ok(offer) => self.questions.push(Question::Add(offer)),
            Err(e) => self.notify("This extension can't be added", &e),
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
                    eprintln!("answer {reply}: {}", text.chars().take(900).collect::<String>());
                }
                r(&text);
            }
        } else if let Action::DevTools { tab, method, params } = action {
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("to {tab}: {method} {}", params.to_string().chars().take(200).collect::<String>());
            }
            if let Some(door) = shared.doors.borrow().get(&tab) {
                door(&method, params);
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

fn load(url: String, limit: u64) -> Result<Vec<u8>, String> {
    let answer = http::load(http::Ask { url, limit, ..Default::default() })?;
    match answer.status {
        200 => Ok(answer.body),
        429 => Err("Mozilla's collection is busy. Try again in a minute.".into()),
        status => Err(format!("Mozilla's collection answered with error {status}.")),
    }
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or("", |(_, r)| r);
    let place = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = place.rsplit('@').next().unwrap_or("");
    host.split(':').next().unwrap_or("").to_lowercase()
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
