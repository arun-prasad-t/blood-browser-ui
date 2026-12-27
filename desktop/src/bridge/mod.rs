//! Puts add-on scripts into full-mode pages, in worlds of their own, and carries what they say.
//! Every system engine has this, each in its own way.

use extensions::{Kind, Script};
use std::rc::Rc;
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

pub use engine::{block, run, Blocker, Responder, SEND};

/// Something a script said. `respond` has to be called once, now or later.
pub struct Said {
    pub addon: String,
    pub kind: Kind,
    pub tab: Option<u64>,
    pub text: String,
    pub respond: Responder,
}

pub type Hear = Rc<dyn Fn(Said)>;

/// Everything a new view needs before it loads its first page.
pub struct Plan {
    pub tab: Option<u64>,
    /// The add-on whose own page this is, and which part of it.
    pub own: Option<(String, Kind)>,
    /// Add-ons that may run in this view's web pages, with the names of their worlds.
    pub worlds: Vec<(String, String)>,
    pub scripts: Vec<Script>,
    pub hear: Hear,
}

impl Plan {
    /// Prepares the view and then loads `url`.
    pub fn start(self, view: &WebView, url: &str) {
        engine::start(self, view, url);
    }
}
