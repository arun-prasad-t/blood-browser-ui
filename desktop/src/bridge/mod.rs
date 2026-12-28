//! Puts extension scripts into pages, in worlds of their own, and carries what they say.
//! Every system engine has this, each in its own way. Fast mode has it through [`devtools`].

use extensions::{Kind, Script};
use std::{borrow::Cow, rc::Rc};
use wry::WebView;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod engine;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod engine;
#[cfg(windows)]
#[path = "windows.rs"]
mod engine;

pub use engine::{door, run, Blocker};
pub use extensions::devtools;

/// JavaScript for a function that hands text to the app. It works in every engine that this
/// computer has: only those behind DevTools give a page the function that this looks for.
pub fn send() -> Cow<'static, str> {
    match engine::SEND {
        None => devtools::SEND.into(),
        Some(send) => devtools::send_or(send).into(),
    }
}

/// Gives a script its answer.
pub type Respond = Box<dyn FnOnce(&str)>;

/// Something a script said. `respond` has to be called once, now or later.
pub struct Said {
    pub addon: String,
    pub kind: Kind,
    pub tab: Option<u64>,
    pub text: String,
    /// Where it runs, if its engine has a number for that.
    pub context: Option<i64>,
    pub respond: Respond,
}

pub type Hear = Rc<dyn Fn(Said)>;

/// Everything a new view needs before it loads its first page.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Plan {
    pub tab: Option<u64>,
    /// The add-on whose own page this is, and which part of it.
    pub own: Option<(String, Kind)>,
    /// Add-ons that may run in this view's web pages, with the names of their worlds.
    pub worlds: Vec<(String, String)>,
    pub scripts: Vec<Script>,
    pub hear: Hear,
    /// DevTools commands that are sent before anything loads, and who hears what comes of them.
    pub commands: Vec<(String, serde_json::Value)>,
    pub devtools: Option<Rc<dyn Fn(&str, serde_json::Value)>>,
}

impl Plan {
    /// Prepares the view and then loads `url`.
    pub fn start(self, view: &WebView, url: &str) {
        engine::start(self, view, url);
    }
}
