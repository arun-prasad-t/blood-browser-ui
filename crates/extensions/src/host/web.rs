//! `webRequest`: extensions look at what pages load, and may stop, redirect or change it.
//!
//! Engines behind DevTools hand over whole requests and answers: the app passes on what they say
//! to [`Host::devtools`] and does what [`Action::DevTools`] says. Engines that only ask before
//! they load something go through [`Host::view_request`], and learn less.
//!
//! A request waits until all extensions that block have answered. One that takes too long, stops
//! or crashes loses its say, so that pages never hang.

use super::*;

/// How long an extension may think about one request. This includes its own start.
const LIMIT: Duration = Duration::from_secs(10);
/// Events of requests, in the order they happen.
const BEFORE: &str = "onBeforeRequest";
const HEADERS: &str = "onBeforeSendHeaders";
const RECEIVED: &str = "onHeadersReceived";

type Headers = Vec<(String, String)>;

/// A listener that a background page added.
pub(super) struct Listener {
    key: u64,
    event: String,
    urls: Option<Patterns>,
    types: Vec<String>,
    tab: Option<i64>,
    private: Option<bool>,
    blocking: bool,
    extra: Vec<String>,
}

#[derive(Clone, Default)]
struct Request {
    /// The same for all steps of a request, also after a redirect.
    id: String,
    tab: u64,
    private: bool,
    frame: u64,
    parent: i64,
    url: String,
    method: String,
    /// What it is for, in Firefox's words, such as `script`.
    kind: String,
    /// The page or frame that asked. Empty for a page that a person opened.
    document: String,
    headers: Headers,
    body: Option<Vec<u8>>,
    status: u16,
    line: String,
    answer: Headers,
    cached: bool,
}

/// Who waits for the verdict on a request.
#[derive(Clone)]
enum Back {
    DevTools { paused: String },
    View { reply: u64 },
}

pub(super) struct Held {
    event: &'static str,
    request: Request,
    back: Back,
    /// Extensions that haven't answered.
    left: HashSet<String>,
    said: Vec<Value>,
    /// The headers as they were, if an extension changed them in an earlier step.
    changed: bool,
    since: Instant,
}

/// What becomes of a request in an engine that isn't behind DevTools.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Verdict {
    /// Goes on. `headers` are only there if an extension changed them.
    Go { headers: Option<Headers> },
    Cancel,
    Redirect { url: String },
    /// Gets this instead, in base64.
    Instead { mime: String, body: String },
}

/// A page behind DevTools.
#[derive(Default)]
pub(super) struct Net {
    private: bool,
    /// Holds requests, and answers too.
    holds: (bool, bool),
    main: String,
    /// The parent and address of each frame, by the engine's name for it.
    frames: HashMap<String, (String, String)>,
    /// Where scripts can run, by the frame's number and the name of the world.
    worlds: HashMap<(u64, String), i64>,
    /// Requests that go on, by the engine's name.
    open: HashMap<String, Request>,
}

/// A number for a frame that every part of the app comes to by itself.
fn frame_number(name: &str, main: &str) -> u64 {
    if name == main || name.is_empty() {
        return 0;
    }
    // JavaScript's numbers are exact up to 53 bits.
    name.bytes().fold(7u64, |n, b| (n.wrapping_mul(131).wrapping_add(b.into())) & 0xffff_ffff_ffff).max(1)
}

fn kind_of(devtools: &str, main: bool) -> &'static str {
    match devtools {
        "Document" if main => "main_frame",
        "Document" => "sub_frame",
        "Stylesheet" => "stylesheet",
        "Image" => "image",
        "Media" => "media",
        "Font" => "font",
        "Script" => "script",
        "XHR" | "Fetch" | "EventSource" => "xmlhttprequest",
        "WebSocket" => "websocket",
        "Manifest" => "web_manifest",
        "Ping" => "beacon",
        "CSPViolationReport" => "csp_report",
        _ => "other",
    }
}

/// Guesses what a request is for, where the engine doesn't say.
fn guess(url: &str, main: bool, headers: &Headers) -> &'static str {
    let header = |name: &str| headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.as_str());
    let path = url.split(['?', '#']).next().unwrap_or("").to_lowercase();
    let ends = |list: &[&str]| list.iter().any(|e| path.ends_with(e));
    let accept = header("accept");
    if main {
        "main_frame"
    } else if accept.starts_with("text/html") {
        "sub_frame"
    } else if accept.starts_with("text/css") || ends(&[".css"]) {
        "stylesheet"
    } else if ends(&[".js", ".mjs"]) {
        "script"
    } else if accept.starts_with("image/") || ends(&[".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico"]) {
        "image"
    } else if ends(&[".woff", ".woff2", ".ttf", ".otf"]) {
        "font"
    } else if ends(&[".mp4", ".webm", ".mp3", ".m4a", ".m4s", ".ts", ".ogg"]) || !header("range").is_empty() {
        "media"
    } else if !header("origin").is_empty() || !header("x-requested-with").is_empty() || !header("content-type").is_empty() || ends(&[".json", ".m3u8", ".mpd"]) || accept.starts_with("application/json") {
        "xmlhttprequest"
    } else {
        // Without a word on who may read the answer, this is how pages ask for scripts.
        "script"
    }
}

fn pairs(v: &Value) -> Headers {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), String::from))).collect(),
        _ => v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| {
                let bytes = || h["binaryValue"].as_array().map(|b| String::from_utf8_lossy(&b.iter().filter_map(|n| n.as_u64().map(|n| n as u8)).collect::<Vec<_>>()).into_owned());
                Some((h["name"].as_str()?.to_string(), h["value"].as_str().map(String::from).or_else(bytes).unwrap_or_default()))
            })
            .collect(),
    }
}

fn listed(headers: &Headers) -> Value {
    headers.iter().map(|(name, value)| json!({ "name": name, "value": value })).collect()
}

/// Puts the changes that one extension made to `from` into `into`, so that several can change
/// different headers.
fn merge(into: &mut Headers, from: &Headers, new: &Headers) {
    let of = |list: &Headers, name: &str| list.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    let mut seen = HashSet::new();
    for (name, _) in from.iter().chain(new) {
        if !seen.insert(name.to_lowercase()) {
            continue;
        }
        let values = of(new, name);
        if values != of(from, name) {
            into.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            into.extend(values.into_iter().map(|v| (name.clone(), v)));
        }
    }
}

fn is_web(url: &str) -> bool {
    ["http://", "https://", "ws://", "wss://"].iter().any(|s| url.starts_with(s))
}

/// The registrable part isn't known without a big list, so the last two labels stand for it.
fn site(url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    let labels: Vec<_> = host.rsplit('.').take(2).collect();
    labels.join(".")
}

fn details(r: &Request, event: &str, extra: &[String]) -> Value {
    let wants = |what: &str| extra.iter().any(|e| e == what);
    let mut d = json!({
        "requestId": r.id, "url": r.url, "method": r.method, "type": r.kind, "tabId": r.tab, "frameId": r.frame, "parentFrameId": r.parent,
        "timeStamp": millis(), "incognito": r.private, "cookieStoreId": if r.private { "firefox-private" } else { "firefox-default" },
        "thirdParty": !r.document.is_empty() && site(&r.document) != site(&r.url), "frameAncestors": [], "proxyInfo": null,
        "urlClassification": { "firstParty": [], "thirdParty": [] },
    });
    if !r.document.is_empty() {
        d["originUrl"] = r.document.clone().into();
        d["documentUrl"] = r.document.clone().into();
    }
    if wants("requestBody") && event == BEFORE {
        d["requestBody"] = r.body.as_ref().map_or(Value::Null, |b| body_value(b, &r.headers));
    }
    if wants("requestHeaders") {
        d["requestHeaders"] = listed(&r.headers);
    }
    if r.status > 0 {
        d["statusCode"] = r.status.into();
        d["statusLine"] = r.line.clone().into();
        d["fromCache"] = r.cached.into();
        if wants("responseHeaders") {
            d["responseHeaders"] = listed(&r.answer);
        }
    }
    d
}

/// The script turns `base64` into the bytes that extensions expect.
fn body_value(body: &[u8], headers: &Headers) -> Value {
    let form = headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("content-type") && v.starts_with("application/x-www-form-urlencoded"));
    if !form {
        return json!({ "raw": [{ "base64": BASE64_STANDARD.encode(body) }] });
    }
    let mut data: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(body) {
        data.entry(k.into_owned()).or_default().push(v.into_owned());
    }
    json!({ "formData": data })
}

/// What a `data:` address holds.
fn data_of(url: &str) -> Option<(String, Vec<u8>)> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    let bytes: Vec<u8> = percent(data);
    let (mime, bytes) = match head.strip_suffix(";base64") {
        Some(mime) => (mime, BASE64_STANDARD.decode(bytes).ok()?),
        None => (head, bytes),
    };
    Some((if mime.is_empty() { "text/plain".into() } else { mime.into() }, bytes))
}

fn percent(text: &str) -> Vec<u8> {
    let (mut out, bytes) = (Vec::with_capacity(text.len()), text.as_bytes());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    out
}

impl Listener {
    fn hits(&self, event: &str, r: &Request) -> bool {
        self.event == event
            && self.urls.as_ref().is_none_or(|u| u.matches(&r.url.replacen("ws", "http", usize::from(r.url.starts_with("ws")))))
            && (self.types.is_empty() || self.types.contains(&r.kind))
            && self.tab.is_none_or(|t| t == r.tab as i64)
            && self.private.is_none_or(|p| p == r.private)
    }
}

impl Host {
    // What extensions say

    pub(super) fn web_request(&mut self, i: usize, end: &str, what: &str, args: &[Value]) -> Answer {
        let arg = |n: usize| args.get(n).cloned().unwrap_or(Value::Null);
        if !self.has(i, "webRequest") {
            return Err("This add-on needs the permission webRequest".into());
        }
        match what {
            "listen" => {
                let (event, filter, extra) = (arg(0).as_str().unwrap_or("").to_string(), arg(2), texts(&arg(3)));
                let blocking = extra.iter().any(|e| e == "blocking" || e == "asyncBlocking");
                if blocking && !self.has(i, "webRequestBlocking") {
                    return Err("This add-on needs the permission webRequestBlocking".into());
                }
                let urls = texts(&filter["urls"]);
                // A socket's address is checked as if it was a page's.
                let urls: Vec<_> = urls.iter().map(|u| if u.starts_with("ws") { u.replacen("ws", "http", 1) } else { u.clone() }).collect();
                let listener = Listener {
                    key: arg(1).as_u64().unwrap_or(0),
                    urls: (!urls.is_empty()).then(|| Patterns::new(urls.iter().map(String::as_str))),
                    types: texts(&filter["types"]),
                    tab: filter["tabId"].as_i64(),
                    private: filter["incognito"].as_bool(),
                    blocking,
                    extra,
                    event,
                };
                if self.addons[i].saved.listens.insert(format!("webRequest.{}", listener.event)) {
                    self.save();
                }
                self.addons[i].web.push(listener);
                self.watch();
            }
            "unlisten" => {
                let (event, key) = (arg(0), arg(1));
                let a = &mut self.addons[i];
                a.web.retain(|l| event != *l.event || key != l.key);
                if !a.web.iter().any(|l| event == *l.event) && a.saved.listens.remove(&format!("webRequest.{}", event.as_str().unwrap_or(""))) {
                    self.save();
                }
                self.watch();
            }
            "answer" => {
                let uuid = self.addons[i].saved.uuid.clone();
                debug_assert!(self.ends.contains_key(end));
                self.said(arg(0).as_u64().unwrap_or(0), &uuid, arg(1));
            }
            _ => return Err(format!("webRequest.{what} isn't available in this browser")),
        }
        Ok(Value::Null.into())
    }

    /// Events that extensions want to hear of, for pages that are private or not.
    fn wanted(&self, private: bool) -> HashSet<&str> {
        let on = self.addons.iter().filter(|a| a.saved.enabled && (a.saved.private || !private));
        on.flat_map(|a| {
            let now = a.web.iter().map(|l| l.event.as_str());
            // Those that still start say soon what they want. Until then, last time counts.
            let before = a.saved.listens.iter().filter(|_| !matches!(a.page, Page::On(_))).filter_map(|l| l.strip_prefix("webRequest."));
            now.chain(before)
        })
        .collect()
    }

    fn holds(&self, private: bool) -> (bool, bool) {
        let wanted = self.wanted(private);
        (!wanted.is_empty(), wanted.contains(RECEIVED))
    }

    /// Whether pages have to ask with [`Host::view_request`] before they load something.
    pub fn watches(&self, private: bool) -> bool {
        self.holds(private).0
    }

    fn hold_command(holds: (bool, bool)) -> (&'static str, Value) {
        if !holds.0 {
            return ("Fetch.disable", json!({}));
        }
        let mut patterns = vec![json!({ "urlPattern": "*", "requestStage": "Request" })];
        if holds.1 {
            patterns.push(json!({ "urlPattern": "*", "requestStage": "Response" }));
        }
        ("Fetch.enable", json!({ "patterns": patterns }))
    }

    /// Makes open pages hold as much as is needed now, and no more.
    pub(super) fn watch(&mut self) {
        let holds = [self.holds(false), self.holds(true)];
        let mut commands = Vec::new();
        for (tab, net) in &mut self.nets {
            let new = holds[usize::from(net.private)];
            if net.holds != new {
                net.holds = new;
                let (method, params) = Self::hold_command(new);
                commands.push(Action::DevTools { tab: *tab, method: method.into(), params });
            }
        }
        self.actions.append(&mut commands);
        let any = holds[0].0 || holds[1].0;
        if self.watching != any {
            self.watching = any;
            self.actions.push(Action::Watch { on: any });
        }
    }

    // What engines say

    /// A page behind DevTools opens. Returns commands to send to it before it loads anything.
    pub fn devtools_open(&mut self, tab: u64, private: bool) -> Vec<(String, Value)> {
        self.devtools_gone(tab);
        let holds = self.holds(private);
        self.nets.insert(tab, Net { private, holds, ..Default::default() });
        let (method, params) = Self::hold_command(holds);
        if holds.0 { vec![(method.into(), params)] } else { Vec::new() }
    }

    pub fn devtools_gone(&mut self, tab: u64) {
        self.nets.remove(&tab);
        self.held.retain(|_, h| h.request.tab != tab || !matches!(h.back, Back::DevTools { .. }));
    }

    /// The number that extensions know a frame by. `context` is where a script in it runs.
    pub fn frame_of(&self, tab: u64, context: i64) -> Option<u64> {
        self.nets.get(&tab)?.worlds.iter().find(|(_, id)| **id == context).map(|((frame, _), _)| *frame)
    }

    /// Something happened in a page behind DevTools.
    pub fn devtools(&mut self, tab: u64, method: &str, p: &Value) {
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let Some(net) = self.nets.get_mut(&tab) else { return };
        match method {
            "Page.frameAttached" => {
                net.frames.insert(text(&p["frameId"]), (text(&p["parentFrameId"]), String::new()));
            }
            "Page.frameDetached" if p["reason"] != "swap" => {
                net.frames.remove(p["frameId"].as_str().unwrap_or(""));
            }
            "Page.frameNavigated" => {
                let f = &p["frame"];
                let (name, mut parent) = (text(&f["id"]), text(&f["parentId"]));
                // A frame in a process of its own may not know where it is.
                if parent == "?" {
                    parent = net.frames.get(&name).map_or_else(|| net.main.clone(), |f| f.0.clone());
                }
                if parent.is_empty() {
                    net.main = name.clone();
                    net.frames.clear();
                }
                net.frames.insert(name.clone(), (parent.clone(), text(&f["url"])));
                if !parent.is_empty() {
                    let step = json!([{ "tabId": tab, "frameId": frame_number(&name, &net.main), "parentFrameId": frame_number(&parent, &net.main), "url": f["url"], "timeStamp": millis(), "transitionType": "auto_subframe", "transitionQualifiers": [] }]);
                    let private = net.private;
                    for i in 0..self.addons.len() {
                        if self.addons[i].saved.private || !private {
                            self.emit(i, "webNavigation.onCommitted", step.clone());
                        }
                    }
                }
            }
            "Runtime.executionContextCreated" => {
                let c = &p["context"];
                let name = if c["auxData"]["isDefault"] == true { String::new() } else { text(&c["name"]) };
                let frame = c["auxData"]["frameId"].as_str().unwrap_or("");
                // Before the first page is there, the only frame is the top one.
                if net.main.is_empty() {
                    net.main = frame.into();
                }
                let frame = frame_number(frame, &net.main);
                if let Some(id) = c["id"].as_i64() {
                    net.worlds.insert((frame, name), id);
                }
            }
            "Runtime.executionContextDestroyed" => net.worlds.retain(|_, id| p["executionContextId"] != *id),
            "Runtime.executionContextsCleared" => net.worlds.clear(),
            "Fetch.requestPaused" => self.paused(tab, p),
            "Network.requestServedFromCache" => {
                if let Some(r) = net.open.get_mut(p["requestId"].as_str().unwrap_or("")) {
                    r.cached = true;
                }
            }
            "Network.responseReceived" => {
                let a = &p["response"];
                let Some(r) = net.open.get_mut(p["requestId"].as_str().unwrap_or("")) else { return };
                r.status = a["status"].as_u64().unwrap_or(0) as u16;
                r.line = format!("HTTP/1.1 {} {}", r.status, a["statusText"].as_str().unwrap_or(""));
                // Joined lines are all that this has, so what came with a held answer is better.
                if r.answer.is_empty() {
                    r.answer = pairs(&a["headers"]);
                }
                r.cached |= a["fromDiskCache"] == true;
                let r = r.clone();
                self.tell("onResponseStarted", &r, Value::Null);
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let Some(r) = net.open.remove(p["requestId"].as_str().unwrap_or("")) else { return };
                if method.ends_with("Failed") {
                    let error = if p["blockedReason"] == "inspector" { "NS_ERROR_ABORT".into() } else { text(&p["errorText"]) };
                    self.tell("onErrorOccurred", &r, json!({ "error": error, "fromCache": false }));
                } else {
                    self.tell("onCompleted", &r, Value::Null);
                }
            }
            _ => {}
        }
    }

    fn paused(&mut self, tab: u64, p: &Value) {
        let net = self.nets.get_mut(&tab).expect("checked");
        let paused = p["requestId"].as_str().unwrap_or("").to_string();
        let id = p["networkId"].as_str().unwrap_or(&paused).to_string();
        let asked = &p["request"];
        let url = asked["url"].as_str().unwrap_or("").to_string();
        let back = Back::DevTools { paused: paused.clone() };
        let status = p["responseStatusCode"].as_u64().unwrap_or(0) as u16;
        if !is_web(&url) || p["responseErrorReason"].is_string() {
            return self.command(tab, "Fetch.continueRequest", json!({ "requestId": paused }));
        }
        if status > 0 {
            let mut r = net.open.get(&id).cloned().unwrap_or_default();
            r.answer = pairs(&p["responseHeaders"]);
            r.status = status;
            r.line = format!("HTTP/1.1 {status} {}", p["responseStatusText"].as_str().unwrap_or(""));
            net.open.insert(id, r.clone());
            return self.ask(RECEIVED, r, back, false);
        }
        let frame = p["frameId"].as_str().unwrap_or("");
        let parent = net.frames.get(frame).map_or("", |f| f.0.as_str());
        let kind = p["resourceType"].as_str().unwrap_or("");
        // The first page of a tab loads before its frame has a name.
        let main = kind == "Document" && (net.main.is_empty() || frame == net.main || !net.frames.contains_key(frame));
        let from = if kind == "Document" { parent } else { frame };
        let document = if main { "" } else { net.frames.get(from).or_else(|| net.frames.get(&net.main)).map_or("", |f| f.1.as_str()) };
        let r = Request {
            tab,
            private: net.private,
            frame: if main { 0 } else { frame_number(frame, &net.main) },
            parent: if main || frame == net.main { -1 } else { frame_number(parent, &net.main) as i64 },
            method: asked["method"].as_str().unwrap_or("GET").into(),
            kind: kind_of(kind, main).into(),
            document: document.into(),
            headers: pairs(&asked["headers"]),
            body: asked["postDataEntries"]
                .as_array()
                .map(|l| l.iter().filter_map(|e| BASE64_STANDARD.decode(e["bytes"].as_str()?).ok()).flatten().collect())
                .or_else(|| asked["postData"].as_str().map(|t| t.as_bytes().to_vec())),
            id: id.clone(),
            url,
            ..Default::default()
        };
        // The same request again means that a server sent it elsewhere.
        if let Some(old) = net.open.insert(id, r.clone()).filter(|o| o.status >= 300 && o.url != r.url) {
            self.tell("onBeforeRedirect", &old, json!({ "redirectUrl": r.url }));
        }
        self.ask(BEFORE, r, back, false);
    }

    /// An engine asks before it loads something for a tab, and gets an [`Action::Verdict`].
    /// `page` is the page's address.
    #[allow(clippy::too_many_arguments)]
    pub fn view_request(&mut self, tab: u64, private: bool, page: &str, url: &str, method: &str, headers: Headers, main: bool, reply: u64) {
        if !is_web(url) || !self.watches(private) {
            return self.actions.push(Action::Verdict { reply, verdict: Verdict::Go { headers: None } });
        }
        let kind = guess(url, main, &headers);
        // Frames have no names here, so each address is one.
        let frame = if kind == "sub_frame" { frame_number(url, "") } else { 0 };
        let r = Request {
            id: format!("view-{reply}"),
            tab,
            private,
            frame,
            parent: if frame == 0 { -1 } else { 0 },
            url: url.into(),
            method: method.into(),
            kind: kind.into(),
            document: if main { String::new() } else { page.into() },
            headers,
            ..Default::default()
        };
        self.ask(BEFORE, r, Back::View { reply }, false);
    }

    // The steps

    /// Whether an extension may see a request: it needs a right to the address, and to the page that asks.
    fn may_see(&self, i: usize, r: &Request) -> bool {
        let a = &self.addons[i];
        let open = |url: &str| a.hosts.matches(&if url.starts_with("ws") { url.replacen("ws", "http", 1) } else { url.into() });
        a.saved.enabled && (a.saved.private || !r.private) && open(&r.url) && (r.document.is_empty() || !r.document.starts_with("http") || open(&r.document))
    }

    /// Tells extensions of something that they can't change.
    fn tell(&mut self, event: &str, r: &Request, more: Value) {
        for i in 0..self.addons.len() {
            if self.may_see(i, r) {
                self.give(i, event, r, None, &more);
            }
        }
    }

    /// Hands a request to an extension's listeners. Returns whether one of them has a say.
    fn give(&mut self, i: usize, event: &str, r: &Request, ask: Option<u64>, more: &Value) -> bool {
        let a = &self.addons[i];
        let hit: Vec<_> = a.web.iter().filter(|l| l.hits(event, r)).collect();
        if hit.is_empty() {
            return false;
        }
        let blocks = ask.is_some() && hit.iter().any(|l| l.blocking);
        let extra: Vec<_> = hit.iter().flat_map(|l| l.extra.iter().cloned()).collect();
        let mut d = details(r, event, &extra);
        for (k, v) in more.as_object().into_iter().flatten() {
            d[k.as_str()] = v.clone();
        }
        let listeners: Vec<_> = hit.iter().map(|l| json!([l.key, ask.is_some() && l.blocking])).collect();
        let what = json!({ "k": "request", "ask": if blocks { ask } else { None }, "name": event, "listeners": listeners, "details": d });
        let uuid = a.saved.uuid.clone();
        self.push_where(&what, |e| e.addon == uuid && e.kind == Kind::Background);
        blocks
    }

    /// Asks all extensions about one step of a request.
    fn ask(&mut self, event: &'static str, request: Request, back: Back, changed: bool) {
        let id = self.number();
        let mut left = HashSet::new();
        for i in 0..self.addons.len() {
            if !self.may_see(i, &request) {
                continue;
            }
            let waits = match self.addons[i].page {
                Page::On(_) => self.give(i, event, &request, Some(id), &Value::Null),
                // It listened the last time, so it gets to see this when it is ready.
                _ => self.addons[i].saved.listens.contains(&format!("webRequest.{event}")) && self.wake(i, vec![Late::Request(id)]).is_empty(),
            };
            if waits {
                left.insert(self.addons[i].saved.uuid.clone());
            }
        }
        let done = left.is_empty();
        self.held.insert(id, Held { event, request, back, left, said: Vec::new(), changed, since: Instant::now() });
        if done {
            self.decide(id);
        }
    }

    /// An extension that was still starting is ready for a request.
    pub(super) fn late_request(&mut self, i: usize, id: u64) {
        let Some((event, request)) = self.held.get(&id).map(|h| (h.event, h.request.clone())) else { return };
        if !self.give(i, event, &request, Some(id), &Value::Null) {
            let uuid = self.addons[i].saved.uuid.clone();
            self.said(id, &uuid, Value::Null);
        }
    }

    fn said(&mut self, id: u64, uuid: &str, results: Value) {
        let Some(h) = self.held.get_mut(&id) else { return };
        if !h.left.remove(uuid) {
            return;
        }
        if let Value::Array(list) = results {
            h.said.extend(list);
        }
        if h.left.is_empty() {
            self.decide(id);
        }
    }

    /// Nobody waits for an extension that stopped.
    pub(super) fn forget_requests(&mut self, uuid: &str) {
        let ids: Vec<_> = self.held.iter().filter(|(_, h)| h.left.contains(uuid)).map(|(id, _)| *id).collect();
        for id in ids {
            self.said(id, uuid, Value::Null);
        }
    }

    /// Lets requests go that waited too long. Returns when to look again.
    pub(super) fn tick_requests(&mut self) -> Option<Duration> {
        let late: Vec<_> = self.held.iter().filter(|(_, h)| h.since.elapsed() >= LIMIT).map(|(id, _)| *id).collect();
        for id in late {
            self.decide(id);
        }
        self.held.values().map(|h| LIMIT.saturating_sub(h.since.elapsed())).min()
    }

    fn command(&mut self, tab: u64, method: &str, params: Value) {
        self.actions.push(Action::DevTools { tab, method: method.into(), params });
    }

    /// All have answered. Cancelling wins, then the first redirect, then all changes to headers.
    fn decide(&mut self, id: u64) {
        let Some(Held { event, mut request, back, said, changed, .. }) = self.held.remove(&id) else { return };
        if said.iter().any(|s| s["cancel"] == true) {
            return self.cancel(&request, &back);
        }
        let to = said.iter().find_map(|s| s["redirectUrl"].as_str().map(String::from)).or_else(|| {
            let secure = said.iter().any(|s| s["upgradeToSecure"] == true) && request.url.starts_with("http:");
            secure.then(|| request.url.replacen("http:", "https:", 1))
        });
        if let Some(to) = to.filter(|t| *t != request.url) {
            return self.redirect(&request, &back, to);
        }
        let key = if event == RECEIVED { "responseHeaders" } else { "requestHeaders" };
        let list = if event == RECEIVED { &mut request.answer } else { &mut request.headers };
        let before = list.clone();
        if event != BEFORE {
            for s in said.iter().filter(|s| s[key].is_array()) {
                merge(list, &before, &pairs(&s[key]));
            }
        }
        let changed = changed || *list != before;
        match event {
            BEFORE => self.ask(HEADERS, request, back, false),
            HEADERS => {
                self.tell("onSendHeaders", &request, Value::Null);
                match back {
                    Back::DevTools { paused } => {
                        let mut go = json!({ "requestId": paused });
                        if changed {
                            go["headers"] = listed(&request.headers);
                        }
                        self.remember(&request);
                        self.command(request.tab, "Fetch.continueRequest", go);
                    }
                    Back::View { reply } => self.actions.push(Action::Verdict { reply, verdict: Verdict::Go { headers: changed.then_some(request.headers) } }),
                }
            }
            _ => {
                let Back::DevTools { paused } = back else { return };
                self.remember(&request);
                if changed {
                    self.command(request.tab, "Fetch.continueResponse", json!({ "requestId": paused, "responseCode": request.status, "responseHeaders": listed(&request.answer) }));
                } else {
                    self.command(request.tab, "Fetch.continueRequest", json!({ "requestId": paused }));
                }
            }
        }
    }

    fn remember(&mut self, r: &Request) {
        if let Some(open) = self.nets.get_mut(&r.tab).and_then(|n| n.open.get_mut(&r.id)) {
            *open = r.clone();
        }
    }

    fn cancel(&mut self, r: &Request, back: &Back) {
        match back {
            Back::DevTools { paused } => {
                self.actions.push(Action::Blocked { tab: r.tab });
                self.command(r.tab, "Fetch.failRequest", json!({ "requestId": paused, "errorReason": "BlockedByClient" }));
            }
            Back::View { reply } => self.actions.push(Action::Verdict { reply: *reply, verdict: Verdict::Cancel }),
        }
    }

    fn redirect(&mut self, r: &Request, back: &Back, to: String) {
        // Files of extensions and `data:` take the request's place, since not every engine can
        // load them by their address from here.
        let own = self.owner(&to).map(String::from);
        if own.is_some() && r.kind == "main_frame" {
            self.actions.push(Action::LoadTab { tab: r.tab, url: to });
            return self.cancel(r, back);
        }
        let file = own.map(|uuid| {
            let path = to.strip_prefix(&self.platform.origin).and_then(|p| p.split_once('/')).map_or("", |p| p.1);
            let found = self.resource(&uuid, path, None);
            (found.mime.to_string(), found.body)
        });
        let file = file.or_else(|| data_of(&to));
        let origin = r.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("origin")).map_or("*", |(_, v)| v.as_str());
        let mut headers = vec![("Access-Control-Allow-Origin".to_string(), origin.to_string())];
        if origin != "*" {
            headers.push(("Access-Control-Allow-Credentials".into(), "true".into()));
        }
        match (back, file) {
            (Back::DevTools { paused }, Some((mime, body))) => {
                headers.push(("Content-Type".into(), mime));
                self.command(r.tab, "Fetch.fulfillRequest", json!({ "requestId": paused, "responseCode": 200, "responseHeaders": listed(&headers), "body": BASE64_STANDARD.encode(body) }));
            }
            (Back::DevTools { paused }, None) => {
                self.tell("onBeforeRedirect", r, json!({ "redirectUrl": to }));
                headers.push(("Location".into(), to));
                self.command(r.tab, "Fetch.fulfillRequest", json!({ "requestId": paused, "responseCode": 307, "responseHeaders": listed(&headers) }));
            }
            (Back::View { reply }, Some((mime, body))) => self.actions.push(Action::Verdict { reply: *reply, verdict: Verdict::Instead { mime, body: BASE64_STANDARD.encode(body) } }),
            (Back::View { reply }, None) => self.actions.push(Action::Verdict { reply: *reply, verdict: Verdict::Redirect { url: to } }),
        }
    }

    /// Runs a script in the frames that `details` names, or in the top one.
    pub(super) fn run_in(&mut self, addon: &str, tab: u64, details: &Value, world: Option<String>, script: &str) -> Result<(), String> {
        let target = if details["target"].is_object() { &details["target"] } else { details };
        let all = target["allFrames"] == true;
        let mut frames: Vec<u64> = target["frameIds"].as_array().into_iter().flatten().filter_map(Value::as_u64).chain(target["frameId"].as_u64()).collect();
        if frames.is_empty() {
            frames.push(0);
        }
        let mut ran = false;
        if all || frames.contains(&0) {
            self.actions.push(Action::Run { tab, addon: addon.into(), world: world.clone(), script: script.into() });
            ran = true;
        }
        let name = world.unwrap_or_default();
        let worlds = self.nets.get(&tab).into_iter().flat_map(|n| &n.worlds);
        let ids: Vec<_> = worlds.filter(|((f, w), _)| *f != 0 && *w == name && (all || frames.contains(f))).map(|(_, id)| *id).collect();
        for id in &ids {
            self.command(tab, "Runtime.evaluate", json!({ "expression": script, "contextId": id }));
        }
        if ran || !ids.is_empty() { Ok(()) } else { Err("Invalid frame ID".into()) }
    }

    /// The frames of a tab, for `webNavigation`.
    pub(super) fn frames(&self, t: &Tab) -> Vec<Value> {
        let mut all = vec![json!({ "tabId": t.id, "frameId": 0, "parentFrameId": -1, "url": t.url, "errorOccurred": false })];
        if let Some(net) = self.nets.get(&t.id) {
            let more = net.frames.iter().filter(|(name, _)| **name != net.main);
            all.extend(more.map(|(name, (parent, url))| json!({ "tabId": t.id, "frameId": frame_number(name, &net.main), "parentFrameId": frame_number(parent, &net.main), "url": url, "errorOccurred": false })));
        }
        all
    }
}
