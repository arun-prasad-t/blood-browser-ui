use crate::{process, Cookie, DialogKind, Download, Event, Frame, Modifiers, MouseButton, Need, PageId};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Child,
    sync::{mpsc, Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

/// See [`Engine::stuck`].
const WATCHED_FOR: Duration = Duration::from_secs(20);
const WORLD: &str = "app";
const PAGE_SCRIPT: &str = include_str!("page.js");
const NEEDS_SCRIPT: &str = include_str!("../shared/needs.js");
const GRAPHICS_SCRIPT: &str = include_str!("../shared/graphics.js");

pub struct Options {
    pub program: PathBuf,
    /// Cookies and local storage of normal pages are kept here.
    pub profile: PathBuf,
    pub downloads: PathBuf,
}

/// What a page starts with.
#[derive(Clone, Default)]
pub struct Setup {
    pub url: String,
    pub private: bool,
    /// Size in CSS pixels, and device pixels for each of them.
    pub size: (u32, u32, f64),
    /// URL patterns that are never requested, such as `*://*.ads.example/*`.
    pub blocked: Vec<String>,
    /// Functions that hand text to the app, each with the name of the isolated world that has it.
    /// What they get arrives as [`Event::Said`].
    pub bindings: Vec<(String, String)>,
    /// Scripts for every frame, with the isolated world they run in, or `None` for the page's own.
    pub scripts: Vec<(Option<String>, String)>,
    /// DevTools commands that are sent before anything loads.
    pub commands: Vec<(String, Value)>,
}

/// Runs scripts in pages from anywhere, for as long as the program lives.
#[derive(Clone)]
pub struct Remote(Arc<Mutex<Shared>>);

impl Remote {
    /// Runs a script in the context that an [`Event::Said`] came from.
    pub fn run_in(&self, page: PageId, context: i64, script: &str) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.page_send(page, "Runtime.evaluate", json!({ "expression": script, "contextId": context }), None);
        s.capture(page);
    }
}

impl Remote {
    /// Sends any DevTools command to a page. What the page says back about its frames, contexts and
    /// held requests arrives as [`Event::DevTools`].
    pub fn command(&self, page: PageId, method: &str, params: Value) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).page_send(page, method, params, None);
    }
}

/// Handle to the running program. Dropping it ends the program and all its pages.
pub struct Engine {
    shared: Arc<Mutex<Shared>>,
    child: Child,
}

/// What an answer is for.
enum Pending {
    PrivateContext,
    Target(PageId),
    Attach(PageId),
    Navigate(PageId, String),
    History(PageId, i64),
    Picture(PageId),
    Pointer(PageId, f64, f64),
    Find(PageId),
    Copy,
    Pulse(PageId),
    Cookies(mpsc::Sender<Vec<Cookie>>),
    /// A world for a script, if the page has none with that name yet.
    World(PageId, String),
}

#[derive(Default)]
struct Page {
    private: bool,
    target: String,
    session: String,
    /// The isolated world of the top frame, where `page.js` lives.
    world: Option<i64>,
    /// Other isolated worlds of the top frame, by name.
    worlds: HashMap<String, i64>,
    main_frame: String,
    /// Sent once the page is attached.
    waiting: Vec<(String, Value, Option<Pending>)>,
    visible: bool,
    /// When a picture was asked for that hasn't come.
    capturing: Option<Instant>,
    /// When the page was asked whether it still answers, and hasn't.
    pulse: Option<Instant>,
    /// When it last loaded something or was pressed, which is when it may get stuck.
    active: Option<Instant>,
    /// A dialog is open, which stops the page.
    dialog: bool,
    /// The page holds its requests, so the app needs to hear how they end.
    holds: bool,
    /// Something changed since that picture was asked for.
    stale: bool,
    wheel: Option<(f64, f64, f64, f64)>,
    pointer_busy: bool,
    pointer_next: Option<(f64, f64)>,
    url: String,
    title: String,
}

struct Shared {
    commands: Option<File>,
    next_id: u64,
    next_page: PageId,
    pending: HashMap<u64, Pending>,
    pages: HashMap<PageId, Page>,
    /// Pages opened by other pages, already handed over and about to close.
    handed_over: HashSet<String>,
    /// `None`: not asked for. `Some("")`: on its way.
    private_context: Option<String>,
    downloads: HashMap<String, Download>,
    download_dir: PathBuf,
    events: mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Engine {
    pub fn start(options: Options, wake: impl Fn() + Send + Sync + 'static) -> io::Result<(Self, mpsc::Receiver<Event>)> {
        fs::create_dir_all(&options.profile)?;
        let args = [
            "--remote-debugging-pipe".to_string(),
            "--no-startup-window".into(),
            "--process-per-page".into(),
            format!("--user-data-dir={}", options.profile.display()),
        ];
        let started = process::start(&options.program, &args)?;
        let (events, receiver) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared {
            commands: Some(started.commands),
            next_id: 0,
            next_page: 0,
            pending: HashMap::new(),
            pages: HashMap::new(),
            handed_over: HashSet::new(),
            private_context: None,
            downloads: HashMap::new(),
            download_dir: options.downloads,
            events,
            wake: Arc::new(wake),
        }));
        {
            let mut s = shared.lock().unwrap();
            s.send("Target.setDiscoverTargets", json!({ "discover": true }), None, None);
            s.allow_downloads(None);
        }
        let reader = shared.clone();
        thread::Builder::new().name("blood-reader".into()).spawn(move || read(started.answers, &reader))?;
        Ok((Self { shared, child: started.child }, receiver))
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn process_id(&self) -> u32 {
        self.child.id()
    }

    /// Opens a page that starts visible. Private pages share one store, which is dropped with the last of them.
    pub fn open(&self, setup: Setup) -> PageId {
        let Setup { url, private, size: (width, height, scale), blocked, bindings, scripts, commands } = setup;
        let mut s = self.lock();
        s.next_page += 1;
        let id = s.next_page;
        let mut page = Page { private, visible: true, ..Page::default() };
        page.waiting = [
            ("Page.enable", json!({}), None),
            ("Runtime.enable", json!({}), None),
            ("Network.enable", json!({}), None),
            ("Inspector.enable", json!({}), None),
            ("Runtime.addBinding", json!({ "name": "appTell", "executionContextName": WORLD }), None),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": PAGE_SCRIPT, "worldName": WORLD }), None),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": NEEDS_SCRIPT, "worldName": WORLD }), None),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": GRAPHICS_SCRIPT }), None),
            ("Network.setBlockedURLs", json!({ "urls": blocked }), None),
            ("Emulation.setDeviceMetricsOverride", metrics(width, height, scale), None),
        ]
        .map(|(method, params, pending)| (method.to_string(), params, pending))
        .into();
        for (name, world) in bindings {
            page.waiting.push(("Runtime.addBinding".into(), json!({ "name": name, "executionContextName": world }), None));
        }
        for (world, source) in scripts {
            let mut params = json!({ "source": source });
            if let Some(world) = world {
                params["worldName"] = world.into();
            }
            page.waiting.push(("Page.addScriptToEvaluateOnNewDocument".into(), params, None));
        }
        page.holds = commands.iter().any(|(method, _)| method == "Fetch.enable");
        page.waiting.extend(commands.into_iter().map(|(method, params)| (method, params, None)));
        page.waiting.push(("Page.navigate".into(), json!({ "url": url }), Some(Pending::Navigate(id, url.clone()))));
        page.waiting.push(("Page.startScreencast".into(), json!({ "format": "png" }), None));
        page.url = url;
        s.pages.insert(id, page);
        if !private {
            s.create_target(id, None);
        } else {
            match s.private_context.clone() {
                None => {
                    s.private_context = Some(String::new());
                    s.send("Target.createBrowserContext", json!({}), None, Some(Pending::PrivateContext));
                }
                Some(context) if context.is_empty() => {}
                Some(context) => s.create_target(id, Some(context)),
            }
        }
        id
    }

    pub fn close(&self, page: PageId) {
        let mut s = self.lock();
        let Some(gone) = s.pages.remove(&page) else { return };
        if !gone.target.is_empty() {
            s.send("Target.closeTarget", json!({ "targetId": gone.target }), None, None);
        }
        if gone.private && !s.pages.values().any(|p| p.private) {
            if let Some(context) = s.private_context.take_if(|c| !c.is_empty()) {
                s.send("Target.disposeBrowserContext", json!({ "browserContextId": context }), None, None);
            }
        }
    }

    pub fn navigate(&self, page: PageId, url: &str) {
        self.lock().page_send(page, "Page.navigate", json!({ "url": url }), Some(Pending::Navigate(page, url.into())));
    }

    pub fn remote(&self) -> Remote {
        Remote(Arc::clone(&self.shared))
    }

    /// Replaces the URL patterns that the page never requests.
    pub fn block(&self, page: PageId, patterns: &[String]) {
        self.lock().page_send(page, "Network.setBlockedURLs", json!({ "urls": patterns }), None);
    }

    /// Runs a script in the top frame, in an isolated world or in the page's own.
    pub fn run(&self, page: PageId, world: Option<&str>, script: &str) {
        let mut s = self.lock();
        let Some(p) = s.pages.get(&page) else { return };
        let mut params = json!({ "expression": script });
        if let Some(world) = world {
            let Some(context) = p.worlds.get(world) else {
                let make = json!({ "frameId": p.main_frame, "worldName": world });
                return s.page_send(page, "Page.createIsolatedWorld", make, Some(Pending::World(page, script.into())));
            };
            params["contextId"] = (*context).into();
        }
        s.page_send(page, "Runtime.evaluate", params, None);
        s.capture(page);
    }

    pub fn reload(&self, page: PageId) {
        self.lock().page_send(page, "Page.reload", json!({}), None);
    }

    pub fn stop(&self, page: PageId) {
        self.lock().page_send(page, "Page.stopLoading", json!({}), None);
    }

    /// Moves through the page's history: -1 is back, 1 is forward.
    pub fn go(&self, page: PageId, steps: i64) {
        self.lock().page_send(page, "Page.getNavigationHistory", json!({}), Some(Pending::History(page, steps)));
    }

    /// Hidden pages send no pictures.
    pub fn set_visible(&self, page: PageId, visible: bool) {
        let mut s = self.lock();
        let Some(p) = s.pages.get_mut(&page) else { return };
        if p.visible == visible {
            return;
        }
        p.visible = visible;
        if visible {
            s.page_send(page, "Page.startScreencast", json!({ "format": "png" }), None);
            s.capture(page);
        } else {
            s.page_send(page, "Page.stopScreencast", json!({}), None);
        }
    }

    /// Size in CSS pixels, and device pixels for each of them.
    pub fn resize(&self, page: PageId, width: u32, height: u32, scale: f64) {
        let mut s = self.lock();
        s.page_send(page, "Emulation.setDeviceMetricsOverride", metrics(width, height, scale), None);
        s.capture(page);
    }

    pub fn mouse_move(&self, page: PageId, x: f64, y: f64, held: Option<MouseButton>, modifiers: Modifiers) {
        let mut s = self.lock();
        let params = json!({ "type": "mouseMoved", "x": x, "y": y, "button": button_name(held),
            "buttons": held.map_or(0, button_bit), "modifiers": modifiers.bits() });
        s.page_send(page, "Input.dispatchMouseEvent", params, None);
        s.look_at(page, x, y);
        if held.is_some() {
            s.capture(page);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mouse_button(&self, page: PageId, x: f64, y: f64, button: MouseButton, down: bool, clicks: u32, modifiers: Modifiers) {
        let mut s = self.lock();
        let params = json!({ "type": if down { "mousePressed" } else { "mouseReleased" }, "x": x, "y": y,
            "button": button_name(Some(button)), "buttons": if down { button_bit(button) } else { 0 },
            "clickCount": clicks, "modifiers": modifiers.bits() });
        s.page_send(page, "Input.dispatchMouseEvent", params, None);
        s.pressed(page);
        s.capture(page);
    }

    /// Scrolls by CSS pixels; positive `dy` goes down. Steps that come faster than pictures are added up.
    pub fn wheel(&self, page: PageId, x: f64, y: f64, dx: f64, dy: f64) {
        let mut s = self.lock();
        let Some(p) = s.pages.get_mut(&page) else { return };
        let (_, _, old_dx, old_dy) = p.wheel.unwrap_or_default();
        p.wheel = Some((x, y, old_dx + dx, old_dy + dy));
        s.capture(page);
    }

    /// Presses and releases a key. `text` is what it types, if anything.
    pub fn key(&self, page: PageId, key: &str, code: &str, number: u32, text: Option<&str>, modifiers: Modifiers) {
        let mut s = self.lock();
        let mut params = json!({ "type": if text.is_some() { "keyDown" } else { "rawKeyDown" }, "key": key, "code": code,
            "windowsVirtualKeyCode": number, "modifiers": modifiers.bits() });
        if let Some(text) = text {
            params["text"] = text.into();
        }
        s.page_send(page, "Input.dispatchKeyEvent", params, None);
        let up = json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": number, "modifiers": modifiers.bits() });
        s.page_send(page, "Input.dispatchKeyEvent", up, None);
        s.pressed(page);
        s.capture(page);
    }

    /// Types or pastes text at the caret.
    pub fn insert_text(&self, page: PageId, text: &str) {
        let mut s = self.lock();
        s.page_send(page, "Input.insertText", json!({ "text": text }), None);
        s.capture(page);
    }

    /// Asks for the selected text, which arrives as [`Event::Copied`].
    pub fn copy(&self, page: PageId, cut: bool) {
        let expression = format!(
            "(() => {{ const e = document.activeElement; let t = ''; \
             if (e && 'selectionStart' in e && e.selectionStart !== null) t = e.value.slice(e.selectionStart, e.selectionEnd); \
             t ||= getSelection().toString(); if ({cut} && t) document.execCommand('delete'); return t; }})()"
        );
        let mut s = self.lock();
        s.page_send(page, "Runtime.evaluate", json!({ "expression": expression, "returnByValue": true }), Some(Pending::Copy));
        if cut {
            s.capture(page);
        }
    }

    /// Selects the next match, or the first one if `restart` is set. Empty text clears the selection.
    pub fn find(&self, page: PageId, text: &str, backwards: bool, restart: bool) {
        let mut s = self.lock();
        s.call_world(page, &format!("appFind({}, {backwards}, {restart})", json!(text)), Some(Pending::Find(page)));
        s.capture(page);
    }

    pub fn choose_option(&self, page: PageId, index: usize) {
        let mut s = self.lock();
        s.call_world(page, &format!("appChoose({index})"), None);
        s.capture(page);
    }

    pub fn scroll_to(&self, page: PageId, y: f64) {
        let mut s = self.lock();
        s.page_send(page, "Runtime.evaluate", json!({ "expression": format!("scrollTo(0, {y})") }), None);
        s.capture(page);
    }

    pub fn answer_dialog(&self, page: PageId, accept: bool, text: &str) {
        let mut s = self.lock();
        if let Some(p) = s.pages.get_mut(&page) {
            p.dialog = false;
            (p.capturing, p.pulse) = (p.capturing.map(|_| Instant::now()), p.pulse.map(|_| Instant::now()));
        }
        s.page_send(page, "Page.handleJavaScriptDialog", json!({ "accept": accept, "promptText": text }), None);
        s.capture(page);
    }

    pub fn cancel_download(&self, id: &str) {
        self.lock().send("Browser.cancelDownload", json!({ "guid": id }), None, None);
    }

    /// Visible pages that haven't answered for `limit`, and whether it's worth asking again in a second.
    /// Pages are only watched for a while after they loaded something or were pressed.
    pub fn stuck(&self, limit: Duration) -> (Vec<PageId>, bool) {
        let mut s = self.lock();
        let watched = |p: &Page| p.active.is_some_and(|at| at.elapsed() < WATCHED_FOR);
        let ready: Vec<_> = s.pages.iter().filter(|(_, p)| p.visible && !p.dialog && !p.session.is_empty()).map(|(id, _)| *id).collect();
        let (mut stuck, mut again) = (Vec::new(), false);
        for id in ready {
            let page = &s.pages[&id];
            let since = page.capturing.into_iter().chain(page.pulse).min();
            if since.is_some_and(|at| at.elapsed() >= limit) {
                stuck.push(id);
            } else if page.pulse.is_none() && watched(page) {
                s.page_send(id, "Runtime.evaluate", json!({ "expression": "0" }), Some(Pending::Pulse(id)));
                s.pages.get_mut(&id).expect("just seen").pulse = Some(Instant::now());
                again = true;
            } else {
                again |= since.is_some();
            }
        }
        (stuck, again)
    }

    /// The cookies that `host` gets, of private pages or of normal ones. Waits a moment for the answer, which
    /// doesn't come from the page, so it may even hang.
    pub fn cookies(&self, host: &str, private: bool) -> Vec<Cookie> {
        let (sender, answer) = mpsc::channel();
        {
            let mut s = self.lock();
            let mut params = json!({});
            if private {
                let Some(context) = s.private_context.clone().filter(|c| !c.is_empty()) else { return Vec::new() };
                params["browserContextId"] = context.into();
            }
            s.send("Storage.getCookies", params, None, Some(Pending::Cookies(sender)));
        }
        let all = answer.recv_timeout(Duration::from_millis(500)).unwrap_or_default();
        all.into_iter().filter(|c| is_for(&c.domain, host)).collect()
    }

    /// Forgets the cookies of normal pages.
    pub fn clear_cookies(&self) {
        self.lock().send("Storage.clearCookies", json!({}), None, None);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The program saves its cookies and ends when its command pipe closes.
        self.lock().commands = None;
        for _ in 0..100 {
            if matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn metrics(width: u32, height: u32, scale: f64) -> Value {
    json!({ "width": width.max(1), "height": height.max(1), "deviceScaleFactor": scale, "mobile": false })
}

fn is_for(domain: &str, host: &str) -> bool {
    match domain.strip_prefix('.') {
        Some(domain) => host == domain || host.strip_suffix(domain).is_some_and(|sub| sub.ends_with('.')),
        None => host == domain,
    }
}

fn cookie(c: &Value) -> Cookie {
    Cookie {
        name: text(&c["name"]),
        value: text(&c["value"]),
        domain: text(&c["domain"]),
        path: text(&c["path"]),
        expires: c["expires"].as_f64().filter(|e| *e > 0.0).map(|e| e as i64),
        http_only: c["httpOnly"] == true,
        secure: c["secure"] == true,
        same_site: c["sameSite"].as_str().map(String::from),
    }
}

fn button_name(button: Option<MouseButton>) -> &'static str {
    match button {
        None => "none",
        Some(MouseButton::Left) => "left",
        Some(MouseButton::Middle) => "middle",
        Some(MouseButton::Right) => "right",
    }
}

fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
    }
}

impl Shared {
    fn send(&mut self, method: &str, params: Value, session: Option<&str>, pending: Option<Pending>) {
        self.next_id += 1;
        let mut message = json!({ "id": self.next_id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        if let Some(pending) = pending {
            self.pending.insert(self.next_id, pending);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        // If the program is gone, the reader notices and reports it.
        if let Some(commands) = &mut self.commands {
            let _ = commands.write_all(&bytes);
        }
    }

    fn page_send(&mut self, id: PageId, method: &str, params: Value, pending: Option<Pending>) {
        let Some(page) = self.pages.get_mut(&id) else { return };
        match method {
            "Fetch.enable" => page.holds = true,
            "Fetch.disable" => page.holds = false,
            _ => {}
        }
        if page.session.is_empty() {
            page.waiting.push((method.into(), params, pending));
        } else {
            let session = page.session.clone();
            self.send(method, params, Some(&session), pending);
        }
    }

    fn pressed(&mut self, id: PageId) {
        if let Some(page) = self.pages.get_mut(&id) {
            page.active = Some(Instant::now());
        }
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
        (self.wake)();
    }

    fn create_target(&mut self, id: PageId, context: Option<String>) {
        let mut params = json!({ "url": "about:blank" });
        if let Some(context) = context {
            params["browserContextId"] = context.into();
        }
        self.send("Target.createTarget", params, None, Some(Pending::Target(id)));
    }

    fn allow_downloads(&mut self, context: Option<&str>) {
        let mut params = json!({ "behavior": "allowAndName", "downloadPath": self.download_dir, "eventsEnabled": true });
        if let Some(context) = context {
            params["browserContextId"] = context.into();
        }
        self.send("Browser.setDownloadBehavior", params, None, None);
    }

    fn call_world(&mut self, id: PageId, expression: &str, pending: Option<Pending>) {
        let Some(world) = self.pages.get(&id).and_then(|p| p.world) else { return };
        let params = json!({ "expression": expression, "contextId": world, "returnByValue": true });
        self.page_send(id, "Runtime.evaluate", params, pending);
    }

    /// Asks for a picture, unless one is on its way. Then another follows it.
    fn capture(&mut self, id: PageId) {
        let Some(page) = self.pages.get_mut(&id) else { return };
        if page.capturing.is_some() || !page.visible || page.session.is_empty() {
            page.stale = true;
            return;
        }
        page.capturing = Some(Instant::now());
        page.stale = false;
        if let Some((x, y, dx, dy)) = page.wheel.take() {
            let params = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy });
            self.page_send(id, "Input.dispatchMouseEvent", params, None);
        }
        self.page_send(id, "Page.captureScreenshot", json!({ "format": "png", "optimizeForSpeed": true }), Some(Pending::Picture(id)));
    }

    fn look_at(&mut self, id: PageId, x: f64, y: f64) {
        let Some(page) = self.pages.get_mut(&id) else { return };
        if page.world.is_none() {
            return;
        }
        if page.pointer_busy {
            page.pointer_next = Some((x, y));
            return;
        }
        page.pointer_busy = true;
        self.call_world(id, &format!("appPointer({x}, {y})"), Some(Pending::Pointer(id, x, y)));
    }

    fn page_of(&self, session: &str) -> Option<PageId> {
        self.pages.iter().find(|(_, p)| p.session == session && !session.is_empty()).map(|(id, _)| *id)
    }

    fn page_of_target(&self, target: &str) -> Option<PageId> {
        self.pages.iter().find(|(_, p)| p.target == target && !target.is_empty()).map(|(id, _)| *id)
    }

    /// Handles an answer. A picture comes back undecoded, so that it can be decoded without the lock.
    fn answer(&mut self, pending: Pending, message: &Value) -> Option<(PageId, String)> {
        let result = &message["result"];
        let failed = message.get("error").is_some();
        match pending {
            Pending::PrivateContext => {
                let context = text(&result["browserContextId"]);
                self.allow_downloads(Some(&context));
                self.private_context = Some(context.clone());
                let waiting: Vec<_> = self.pages.iter().filter(|(_, p)| p.private && p.target.is_empty()).map(|(id, _)| *id).collect();
                for id in waiting {
                    self.create_target(id, Some(context.clone()));
                }
            }
            Pending::Target(id) => {
                let target = text(&result["targetId"]);
                if failed || target.is_empty() {
                    self.emit(Event::Crashed { page: id });
                } else if let Some(page) = self.pages.get_mut(&id) {
                    page.target = target.clone();
                    page.main_frame = target.clone();
                    self.send("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), None, Some(Pending::Attach(id)));
                } else {
                    self.send("Target.closeTarget", json!({ "targetId": target }), None, None);
                }
            }
            Pending::Attach(id) => {
                let session = text(&result["sessionId"]);
                let Some(page) = self.pages.get_mut(&id) else { return None };
                if session.is_empty() {
                    self.emit(Event::Crashed { page: id });
                    return None;
                }
                page.session = session;
                for (method, params, pending) in std::mem::take(&mut page.waiting) {
                    self.page_send(id, &method, params, pending);
                }
                self.emit(Event::Opened { page: id });
                self.capture(id);
            }
            Pending::Navigate(id, url) => {
                let error = text(&result["errorText"]);
                // A download, or a load that a newer one replaced, is no failure.
                if !error.is_empty() && error != "net::ERR_ABORTED" {
                    self.emit(Event::LoadFailed { page: id, url, error });
                }
            }
            Pending::History(id, steps) => {
                let entry = result["currentIndex"].as_i64().and_then(|i| usize::try_from(i + steps).ok());
                let entry = entry.and_then(|i| result["entries"].get(i)).filter(|e| e["url"] != "about:blank");
                if let Some(entry) = entry {
                    self.page_send(id, "Page.navigateToHistoryEntry", json!({ "entryId": entry["id"] }), None);
                }
            }
            Pending::Picture(id) => {
                let page = self.pages.get_mut(&id)?;
                page.capturing = None;
                if page.stale {
                    self.capture(id);
                }
                return result["data"].as_str().map(|d| (id, d.to_string()));
            }
            Pending::Pointer(id, at_x, at_y) => {
                let page = self.pages.get_mut(&id)?;
                page.pointer_busy = false;
                if let Some((x, y)) = page.pointer_next.take() {
                    self.look_at(id, x, y);
                }
                let value = &result["result"]["value"];
                if let Some(cursor) = value["cursor"].as_str() {
                    let link = value["link"].as_str().map(String::from);
                    self.emit(Event::Pointer { page: id, x: at_x, y: at_y, cursor: cursor.into(), link });
                }
            }
            Pending::Find(page) => {
                let value = &result["result"]["value"];
                let number = |name: &str| value[name].as_u64().unwrap_or(0) as u32;
                self.emit(Event::Found { page, current: number("current"), total: number("total") });
            }
            Pending::World(id, script) => {
                if let Some(context) = result["executionContextId"].as_i64() {
                    self.page_send(id, "Runtime.evaluate", json!({ "expression": script, "contextId": context }), None);
                    self.capture(id);
                }
            }
            Pending::Pulse(id) => self.pages.get_mut(&id)?.pulse = None,
            Pending::Cookies(to) => {
                let _ = to.send(result["cookies"].as_array().map_or_else(Vec::new, |all| all.iter().map(cookie).collect()));
            }
            Pending::Copy => {
                let copied = text(&result["result"]["value"]);
                if !copied.is_empty() {
                    self.emit(Event::Copied { text: copied });
                }
            }
        }
        None
    }

    fn event(&mut self, method: &str, params: &Value, session: &str) -> Option<(PageId, String)> {
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => self.target_info(&params["targetInfo"]),
            "Target.targetCrashed" => {
                if let Some(page) = self.page_of_target(&text(&params["targetId"])) {
                    self.emit(Event::Crashed { page });
                }
            }
            "Browser.downloadWillBegin" | "Browser.downloadProgress" => self.download(params),
            _ => {
                let id = self.page_of(session)?;
                return self.page_event(id, method, params);
            }
        }
        None
    }

    fn page_event(&mut self, id: PageId, method: &str, params: &Value) -> Option<(PageId, String)> {
        let page = self.pages.get_mut(&id)?;
        if matches!(method, "Page.frameStartedLoading" | "Page.frameNavigated" | "Page.frameStoppedLoading") {
            page.active = Some(Instant::now());
        }
        let told = match method {
            "Page.frameAttached" | "Page.frameNavigated" | "Page.frameDetached" => true,
            "Runtime.executionContextCreated" | "Runtime.executionContextDestroyed" | "Runtime.executionContextsCleared" => true,
            "Fetch.requestPaused" | "Network.requestServedFromCache" | "Network.responseReceived" | "Network.loadingFinished" | "Network.loadingFailed" => page.holds,
            _ => false,
        };
        if told {
            let _ = self.events.send(Event::DevTools { page: id, method: method.into(), params: params.clone() });
            (self.wake)();
        }
        match method {
            "Page.frameStartedLoading" if params["frameId"] == *page.main_frame => self.emit(Event::Loading { page: id, on: true }),
            "Page.frameStoppedLoading" if params["frameId"] == *page.main_frame => {
                self.emit(Event::Loading { page: id, on: false });
                self.capture(id);
            }
            "Page.frameNavigated" if params["frame"].get("parentId").is_none() => {
                let frame = &params["frame"];
                page.main_frame = text(&frame["id"]);
                let url = text(&frame["url"]) + frame["urlFragment"].as_str().unwrap_or("");
                self.new_url(id, url);
            }
            "Page.navigatedWithinDocument" if params["frameId"] == *page.main_frame => {
                let url = text(&params["url"]);
                self.new_url(id, url);
            }
            "Runtime.executionContextCreated" => {
                let context = &params["context"];
                if context["auxData"]["frameId"] == *page.main_frame {
                    if context["name"] == WORLD {
                        page.world = context["id"].as_i64();
                    } else if let (Some(name), Some(id), false) = (context["name"].as_str(), context["id"].as_i64(), context["auxData"]["isDefault"] == true) {
                        page.worlds.insert(name.into(), id);
                    }
                }
            }
            "Runtime.executionContextDestroyed" => {
                let gone = params["executionContextId"].as_i64();
                if gone == page.world {
                    page.world = None;
                }
                page.worlds.retain(|_, id| Some(*id) != gone);
            }
            "Runtime.executionContextsCleared" => page.worlds.clear(),
            "Runtime.bindingCalled" if params["name"] == "appTell" => {
                let payload = params["payload"].as_str().and_then(|p| serde_json::from_str::<Value>(p).ok())?;
                self.told(id, &payload);
            }
            "Runtime.bindingCalled" => {
                if let Some(context) = params["executionContextId"].as_i64() {
                    self.emit(Event::Said { page: id, binding: text(&params["name"]), context, text: text(&params["payload"]) });
                }
            }
            "Page.screencastFrame" => {
                let skip = page.capturing.is_some() || !page.visible;
                self.page_send(id, "Page.screencastFrameAck", json!({ "sessionId": params["sessionId"] }), None);
                if !skip {
                    return params["data"].as_str().map(|d| (id, d.to_string()));
                }
            }
            "Page.javascriptDialogOpening" => {
                let kind = match params["type"].as_str() {
                    Some("confirm") => DialogKind::Confirm,
                    Some("prompt") => DialogKind::Prompt,
                    Some("beforeunload") => DialogKind::LeavePage,
                    _ => DialogKind::Alert,
                };
                page.dialog = true;
                self.emit(Event::Dialog { page: id, kind, message: text(&params["message"]), input: text(&params["defaultPrompt"]) });
            }
            "Network.loadingFailed" => {
                if params["blockedReason"] == "inspector" {
                    self.emit(Event::Blocked { page: id });
                }
            }
            "Inspector.targetCrashed" => self.emit(Event::Crashed { page: id }),
            _ => {}
        }
        None
    }

    fn new_url(&mut self, id: PageId, url: String) {
        let Some(page) = self.pages.get_mut(&id) else { return };
        if url != "about:blank" && page.url != url {
            page.url = url.clone();
        }
        if url != "about:blank" {
            self.emit(Event::Url { page: id, url });
        }
    }

    fn target_info(&mut self, info: &Value) {
        let target = text(&info["targetId"]);
        if let Some(id) = self.page_of_target(&target) {
            let title = text(&info["title"]);
            let page = self.pages.get_mut(&id).expect("just found");
            if page.title != title {
                page.title = title.clone();
                self.emit(Event::Title { page: id, title });
            }
            return;
        }
        // A page opened another one. Hand its address over and drop it, once the address is known.
        let url = text(&info["url"]);
        if info["type"] == "page" && !url.is_empty() && url != "about:blank" {
            if let Some(opener) = info["openerId"].as_str().and_then(|o| self.page_of_target(o)) {
                if !self.handed_over.insert(target.clone()) {
                    return;
                }
                self.send("Target.closeTarget", json!({ "targetId": target }), None, None);
                self.emit(Event::NewPage { page: opener, url });
            }
        }
    }

    fn told(&mut self, page: PageId, payload: &Value) {
        let number = |name: &str| payload[name].as_f64().unwrap_or(0.0);
        match payload["kind"].as_str() {
            Some("needs") => {
                let need = match payload["need"].as_str() {
                    Some("password") => Need::Password,
                    Some("media") => Need::Media,
                    Some("graphics") => Need::Graphics,
                    Some("check") => Need::Check,
                    Some("blank") => Need::Blank,
                    _ => return,
                };
                self.emit(Event::Needs { page, need });
            }
            Some("scroll") => self.emit(Event::Scrolled { page, y: number("y") }),
            Some("select") => {
                let options = payload["options"].as_array().into_iter().flatten().map(text).collect();
                let selected = payload["selected"].as_i64().unwrap_or(-1);
                self.emit(Event::Select { page, x: number("x"), y: number("y"), width: number("width"), options, selected });
            }
            _ => {}
        }
    }

    fn download(&mut self, params: &Value) {
        let id = text(&params["guid"]);
        // The id names a file, so take nothing that could name another folder.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return;
        }
        if let Some(name) = params["suggestedFilename"].as_str() {
            let path = self.download_dir.join(safe_name(name));
            let download = Download { id: id.clone(), url: text(&params["url"]), path, received: 0, total: 0, finished: None };
            self.downloads.insert(id.clone(), download);
        }
        let Some(d) = self.downloads.get_mut(&id) else { return };
        d.received = params["receivedBytes"].as_f64().map_or(d.received, |n| n as u64);
        d.total = params["totalBytes"].as_f64().map_or(d.total, |n| n as u64);
        match params["state"].as_str() {
            Some("completed") => {
                let path = free_path(&d.path);
                d.finished = Some(fs::rename(self.download_dir.join(&id), &path).is_ok());
                d.path = path;
            }
            Some("canceled") => d.finished = Some(false),
            _ => {}
        }
        let d = d.clone();
        if d.finished.is_some() {
            self.downloads.remove(&id);
        }
        self.emit(Event::Download(d));
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// A file name without folders, control characters or a leading dot.
pub fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control() && !r#"<>:"|?*"#.contains(*c)).take(200).collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "download".into() } else { name.into() }
}

/// `path`, or `name (1).ext` and so on if it is taken.
pub fn free_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    let mut free = path.to_path_buf();
    let mut n = 0;
    while free.exists() {
        n += 1;
        free = path.with_file_name(format!("{stem} ({n}){extension}"));
    }
    free
}

fn read(answers: File, shared: &Mutex<Shared>) {
    let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
    let mut answers = BufReader::with_capacity(1 << 16, answers);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match answers.read_until(0, &mut bytes) {
            Ok(n) if n > 0 && bytes.pop() == Some(0) => {}
            _ => break,
        }
        let Ok(message) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let picture = {
            let mut s = lock();
            match message["id"].as_u64() {
                Some(id) => s.pending.remove(&id).and_then(|p| s.answer(p, &message)),
                None => s.event(message["method"].as_str().unwrap_or(""), &message["params"], message["sessionId"].as_str().unwrap_or("")),
            }
        };
        if let Some((page, data)) = picture {
            if let Some(frame) = decode(&data) {
                lock().emit(Event::Frame { page, frame });
            }
        }
        // One huge message shouldn't hold its memory for good.
        bytes.shrink_to(1 << 20);
    }
    lock().emit(Event::Exited);
}

fn decode(data: &str) -> Option<Frame> {
    let bytes = STANDARD.decode(data).ok()?;
    let mut decoder = png::Decoder::new(io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(info.buffer_size());
    let rgb = match info.color_type {
        png::ColorType::Rgb => pixels,
        png::ColorType::Rgba => pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png::ColorType::Grayscale => pixels.iter().flat_map(|&p| [p; 3]).collect(),
        png::ColorType::GrayscaleAlpha => pixels.chunks_exact(2).flat_map(|p| [p[0]; 3]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Frame { width: info.width as usize, height: info.height as usize, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_go_to_their_own_hosts() {
        assert!(is_for("shop.example", "shop.example") && is_for(".shop.example", "shop.example") && is_for(".shop.example", "www.shop.example"));
        assert!(!is_for("shop.example", "www.shop.example") && !is_for(".shop.example", "workshop.example"));
    }

    #[test]
    fn download_names_stay_in_the_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name(r"C:\x\report.pdf"), "report.pdf");
        assert_eq!(safe_name("..."), "download");
        assert_eq!(safe_name(".bashrc"), "bashrc");
    }
}
