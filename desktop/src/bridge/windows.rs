//! WebView2 has no worlds in its own interface, but its DevTools protocol does.
//!
//! Frames of other sites run in processes of their own. DevTools reaches each through a session,
//! and numbers of contexts and requests only count within one. Outside of this file there is one
//! page with one set of numbers, so the session's place is part of them.

use super::{devtools::{self, BINDING}, Hear, Plan, Said};
use extensions::{Kind, Rules};
use serde_json::{json, Value};
use std::{cell::RefCell, collections::HashMap, path::Path, rc::Rc};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2DevToolsProtocolEventReceivedEventArgs2, ICoreWebView2_11},
};
use windows_core::{Interface, HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

/// DevTools is the only way here.
pub const SEND: Option<&str> = None;

/// Contexts of the session at place `n` have numbers from `n * SESSION`.
const SESSION: i64 = 1 << 40;

/// What a page needs in every process it uses.
#[derive(Default)]
struct State {
    /// Names of sessions. The first is the page's own, which has no name.
    sessions: Vec<String>,
    /// For each new process, before anything loads in it.
    start: Vec<(String, Value)>,
    /// The latest of each of these.
    fetch: Option<(String, Value)>,
    blocked: Option<Value>,
}

type Shared = Rc<RefCell<State>>;

thread_local! {
    /// By the view's address.
    static STATES: RefCell<HashMap<usize, Shared>> = RefCell::default();
}

fn state_of(view: &ICoreWebView2) -> Shared {
    STATES.with_borrow_mut(|all| Rc::clone(all.entry(view.as_raw() as usize).or_default()))
}

fn call(view: &ICoreWebView2, method: &str, params: Value, then: Option<Box<dyn FnOnce(&str)>>) {
    call_in(view, "", method, params, then);
}

fn call_in(view: &ICoreWebView2, session: &str, method: &str, params: Value, then: Option<Box<dyn FnOnce(&str)>>) {
    let what = method.to_string();
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        if let Err(e) = result {
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("DevTools {what}: {e} {answer}");
            }
        }
        if let Some(then) = then {
            then(&answer);
        }
        Ok(())
    }));
    let (method, params) = (HSTRING::from(method), HSTRING::from(params.to_string()));
    // SAFETY: called on the view's own thread.
    let _ = unsafe {
        match view.cast::<ICoreWebView2_11>() {
            Ok(view) if !session.is_empty() => view.CallDevToolsProtocolMethodForSession(&HSTRING::from(session), &method, &params, &done),
            _ => view.CallDevToolsProtocolMethod(&method, &params, &done),
        }
    };
}

fn on(view: &ICoreWebView2, event: &str, run: impl Fn(&str, Value) + 'static) {
    let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let (mut text, mut session) = (PWSTR::null(), PWSTR::null());
        // SAFETY: the engine hands over strings that `take_pwstr` frees.
        let (text, session) = unsafe {
            args.ParameterObjectAsJson(&mut text)?;
            if let Ok(args) = args.cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>() {
                args.SessionId(&mut session)?;
            }
            (webview2_com::take_pwstr(text), webview2_com::take_pwstr(session))
        };
        run(&session, serde_json::from_str(&text).unwrap_or_default());
        Ok(())
    }));
    let mut token = Default::default();
    // SAFETY: called on the view's own thread.
    unsafe {
        if let Ok(receiver) = view.GetDevToolsProtocolEventReceiver(&HSTRING::from(event)) {
            let _ = receiver.add_DevToolsProtocolEventReceived(&handler, &mut token);
        }
    }
}

fn place_of(state: &Shared, session: &str) -> Option<i64> {
    state.borrow().sessions.iter().position(|s| s == session).map(|n| n as i64)
}

fn hear_from(view: &ICoreWebView2, state: &Shared, kinds: HashMap<String, Kind>, tab: Option<u64>, hear: Hear) {
    let (speaker, state) = (view.clone(), Rc::clone(state));
    on(view, "Runtime.bindingCalled", move |session, v| {
        let Some((addon, number, text)) = devtools::read(v["name"].as_str().unwrap_or(""), v["payload"].as_str().unwrap_or("")) else { return };
        let (Some(kind), Some(place)) = (kinds.get(addon), place_of(&state, session)) else { return };
        let (view, context, number, session) = (speaker.clone(), v["executionContextId"].clone(), number.to_string(), session.to_string());
        let respond = Box::new(move |text: &str| {
            call_in(&view, &session, "Runtime.evaluate", json!({ "expression": devtools::answer(&number, text), "contextId": context }), None);
        });
        let context = v["executionContextId"].as_i64().map(|c| c + place * SESSION);
        hear(Said { addon: addon.into(), kind: *kind, tab, text: text.into(), context, respond });
    });
}

/// Passes on what happens in all of a page's processes, as if they were one.
fn follow(view: &ICoreWebView2, state: &Shared, tell: Rc<dyn Fn(&str, Value)>) {
    let events = [
        "Page.frameAttached", "Page.frameNavigated", "Page.frameDetached",
        "Runtime.executionContextCreated", "Runtime.executionContextDestroyed", "Runtime.executionContextsCleared",
        "Fetch.requestPaused", "Network.requestServedFromCache", "Network.responseReceived", "Network.loadingFinished", "Network.loadingFailed",
    ];
    for event in events {
        let (state, tell) = (Rc::clone(state), Rc::clone(&tell));
        on(view, event, move |session, mut v| {
            let Some(place) = place_of(&state, session) else { return };
            if event.starts_with("Network.") && !state.borrow().fetch.as_ref().is_some_and(|f| f.0 == "Fetch.enable") {
                return;
            }
            let shift = |v: &mut Value| {
                if let Some(n) = v.as_i64() {
                    *v = (n + place * SESSION).into();
                }
            };
            match event {
                "Fetch.requestPaused" => v["requestId"] = format!("{place}|{}", v["requestId"].as_str().unwrap_or("")).into(),
                "Runtime.executionContextCreated" => shift(&mut v["context"]["id"]),
                "Runtime.executionContextDestroyed" => shift(&mut v["executionContextId"]),
                // Only this process's own, which the next events say anyway.
                "Runtime.executionContextsCleared" if place > 0 => return,
                // The top frame of a session isn't the page's.
                "Page.frameNavigated" if place > 0 && !v["frame"]["parentId"].is_string() => v["frame"]["parentId"] = "?".into(),
                _ => {}
            }
            tell(event, v);
        });
    }
}

/// Prepares the processes that frames of other sites get, and lets them run.
fn join(view: &ICoreWebView2, state: &Shared) {
    let (target, state) = (view.clone(), Rc::clone(state));
    on(view, "Target.attachedToTarget", move |_, v| {
        let session = v["sessionId"].as_str().unwrap_or("").to_string();
        if v["targetInfo"]["type"] == "iframe" {
            let commands: Vec<_> = {
                let mut s = state.borrow_mut();
                s.sessions.push(session.clone());
                let blocked = s.blocked.clone().map(|b| ("Network.setBlockedURLs".to_string(), b));
                s.start.iter().cloned().chain(blocked).chain(s.fetch.clone()).collect()
            };
            for (method, params) in commands {
                call_in(&target, &session, &method, params, None);
            }
        }
        call_in(&target, &session, "Runtime.runIfWaitingForDebugger", json!({}), None);
    });
}

/// Sends commands that extensions cause to the process they are meant for.
pub fn door(view: &WebView) -> Option<Box<dyn Fn(&str, Value)>> {
    let engine = view.webview();
    Some(Box::new(move |method, mut params| {
        let state = state_of(&engine);
        if method == "Fetch.enable" || method == "Fetch.disable" {
            state.borrow_mut().fetch = Some((method.into(), params.clone()));
            let sessions = state.borrow().sessions.clone();
            for s in sessions {
                call_in(&engine, &s, method, params.clone(), None);
            }
            return;
        }
        let mut place = 0;
        if let Some((n, id)) = params["requestId"].as_str().and_then(|r| r.split_once('|')).map(|(n, id)| (n.parse().unwrap_or(0), id.to_string())) {
            place = n;
            params["requestId"] = id.into();
        } else if let Some(context) = params["contextId"].as_i64() {
            place = (context / SESSION) as usize;
            params["contextId"] = (context % SESSION).into();
        }
        let session = state.borrow().sessions.get(place).cloned().unwrap_or_default();
        call_in(&engine, &session, method, params, None);
    }))
}

pub fn start(plan: Plan, view: &WebView, url: &str) {
    let Plan { tab, own, worlds, scripts, hear, commands, devtools } = plan;
    let engine = view.webview();
    // Another view may have had this address before.
    let blocked = state_of(&engine).borrow().blocked.clone();
    let state = Rc::new(RefCell::new(State { sessions: vec![String::new()], blocked, ..Default::default() }));
    STATES.with_borrow_mut(|all| all.insert(engine.as_raw() as usize, Rc::clone(&state)));

    let mut kinds: HashMap<String, Kind> = worlds.iter().map(|(a, _)| (a.clone(), Kind::Content)).collect();
    if let Some((addon, kind)) = &own {
        kinds.insert(addon.clone(), *kind);
    }
    let scripted = own.is_some() || !worlds.is_empty();
    hear_from(&engine, &state, kinds, tab, hear);
    if let Some(tell) = devtools {
        follow(&engine, &state, tell);
    }
    let mut start: Vec<(String, Value)> = vec![("Page.enable".into(), json!({})), ("Network.enable".into(), json!({}))];
    if scripted {
        start.push(("Runtime.enable".into(), json!({})));
    }
    if engine.cast::<ICoreWebView2_11>().is_ok() {
        join(&engine, &state);
        start.push(("Target.setAutoAttach".into(), json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true })));
    }
    if let Some((addon, _)) = &own {
        start.push(("Runtime.addBinding".into(), json!({ "name": format!("{BINDING}{addon}") })));
    }
    for (addon, world) in &worlds {
        start.push(("Runtime.addBinding".into(), json!({ "name": format!("{BINDING}{addon}"), "executionContextName": world })));
    }
    for s in &scripts {
        let mut params = json!({ "source": s.source });
        if let Some(world) = &s.world {
            params["worldName"] = world.clone().into();
        }
        start.push(("Page.addScriptToEvaluateOnNewDocument".into(), params));
    }
    for (method, params) in &start {
        call(&engine, method, params.clone(), None);
    }
    for (method, params) in commands {
        call(&engine, &method, params.clone(), None);
        if method.starts_with("Fetch.") {
            state.borrow_mut().fetch = Some((method, params));
        }
    }
    state.borrow_mut().start = start;
    // Calls are answered in order, so everything above is in place when this one is.
    let (target, url) = (engine.clone(), HSTRING::from(url));
    let load = move |_: &str| {
        // SAFETY: called on the view's own thread.
        let _ = unsafe { target.Navigate(&url) };
    };
    call(&engine, "Page.getFrameTree", json!({}), Some(Box::new(load)));
}

/// Runs a script in the main frame of the current page.
pub fn run(view: &WebView, world: Option<&str>, script: &str) {
    let engine = view.webview();
    let Some(world) = world.map(String::from) else {
        let _ = view.evaluate_script(script);
        return;
    };
    let script = script.to_string();
    let target = engine.clone();
    let find = move |tree: &str| {
        let tree: Value = serde_json::from_str(tree).unwrap_or_default();
        let frame = tree["frameTree"]["frame"]["id"].clone();
        let again = target.clone();
        // Gives back the world if the frame already has one with this name.
        let run = move |made: &str| {
            let made: Value = serde_json::from_str(made).unwrap_or_default();
            call(&again, "Runtime.evaluate", json!({ "expression": script, "contextId": made["executionContextId"] }), None);
        };
        call(&target, "Page.createIsolatedWorld", json!({ "frameId": frame, "worldName": world }), Some(Box::new(run)));
    };
    call(&engine, "Page.getFrameTree", json!({}), Some(Box::new(find)));
}

/// Rules for what pages must not load. This engine takes a list of addresses for each page.
#[derive(Default)]
pub struct Blocker(Vec<Rules>);

impl Blocker {
    pub fn new(_: &Path) -> Self {
        Self::default()
    }

    /// Takes new rules. Open views keep the old ones until [`Blocker::apply`].
    pub fn set(&mut self, rules: &[Rules]) {
        self.0 = rules.to_vec();
    }

    /// Makes a view follow the rules for a page of `host`.
    pub fn apply(&self, view: &WebView, private: bool, host: &str) {
        let engine = view.webview();
        let state = state_of(&engine);
        let urls = json!({ "urls": devtools::blocked(&self.0, private, host) });
        state.borrow_mut().blocked = Some(urls.clone());
        let mut sessions = state.borrow().sessions.clone();
        if sessions.is_empty() {
            sessions.push(String::new());
        }
        for s in sessions {
            call_in(&engine, &s, "Network.enable", json!({}), None);
            call_in(&engine, &s, "Network.setBlockedURLs", urls.clone(), None);
        }
    }
}
