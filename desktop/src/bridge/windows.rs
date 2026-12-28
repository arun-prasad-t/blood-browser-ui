//! WebView2 has no worlds in its own interface, but its DevTools protocol does.

use super::{devtools::{self, BINDING}, Hear, Plan, Said};
use extensions::{Kind, Rules};
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows_core::{HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

/// DevTools is the only way here.
pub const SEND: Option<&str> = None;

fn call(view: &ICoreWebView2, method: &str, params: Value, then: Option<Box<dyn FnOnce(&str)>>) {
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, answer| {
        if let Err(e) = result {
            if std::env::var_os("ADDON_LOG").is_some() {
                eprintln!("DevTools: {e} {answer}");
            }
        }
        if let Some(then) = then {
            then(&answer);
        }
        Ok(())
    }));
    // SAFETY: called on the view's own thread.
    let _ = unsafe { view.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params.to_string()), &done) };
}

fn on(view: &ICoreWebView2, event: &str, run: impl Fn(Value) + 'static) {
    let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut text = PWSTR::null();
        // SAFETY: the engine hands over a string that `take_pwstr` frees.
        let text = unsafe {
            args.ParameterObjectAsJson(&mut text)?;
            webview2_com::take_pwstr(text)
        };
        run(serde_json::from_str(&text).unwrap_or_default());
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

fn hear_from(view: &ICoreWebView2, kinds: HashMap<String, Kind>, tab: Option<u64>, hear: Hear) {
    let speaker = view.clone();
    on(view, "Runtime.bindingCalled", move |v| {
        let Some((addon, number, text)) = devtools::read(v["name"].as_str().unwrap_or(""), v["payload"].as_str().unwrap_or("")) else { return };
        let Some(kind) = kinds.get(addon) else { return };
        let (view, context, number) = (speaker.clone(), v["executionContextId"].clone(), number.to_string());
        let respond = Box::new(move |text: &str| {
            call(&view, "Runtime.evaluate", json!({ "expression": devtools::answer(&number, text), "contextId": context }), None);
        });
        hear(Said { addon: addon.into(), kind: *kind, tab, text: text.into(), respond });
    });
}

pub fn start(plan: Plan, view: &WebView, url: &str) {
    let Plan { tab, own, worlds, scripts, hear } = plan;
    if own.is_none() && worlds.is_empty() {
        let _ = view.load_url(url);
        return;
    }
    let engine = view.webview();
    let mut kinds: HashMap<String, Kind> = worlds.iter().map(|(a, _)| (a.clone(), Kind::Content)).collect();
    if let Some((addon, kind)) = &own {
        kinds.insert(addon.clone(), *kind);
    }
    hear_from(&engine, kinds, tab, hear);
    call(&engine, "Runtime.enable", json!({}), None);
    call(&engine, "Page.enable", json!({}), None);
    if let Some((addon, _)) = &own {
        call(&engine, "Runtime.addBinding", json!({ "name": format!("{BINDING}{addon}") }), None);
    }
    for (addon, world) in &worlds {
        call(&engine, "Runtime.addBinding", json!({ "name": format!("{BINDING}{addon}"), "executionContextName": world }), None);
    }
    for s in &scripts {
        let mut params = json!({ "source": s.source });
        if let Some(world) = &s.world {
            params["worldName"] = world.clone().into();
        }
        call(&engine, "Page.addScriptToEvaluateOnNewDocument", params, None);
    }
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
        call(&engine, "Network.enable", json!({}), None);
        call(&engine, "Network.setBlockedURLs", json!({ "urls": devtools::blocked(&self.0, private, host) }), None);
    }
}
