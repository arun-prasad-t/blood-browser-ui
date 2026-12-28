//! Runs the Blood Browser program and shows its pages.
//!
//! The program is a separate process, driven over its DevTools protocol through a pair of pipes,
//! so it opens no port that other programs could use. Every call returns at once. Answers,
//! pictures and page changes arrive as [`Event`]s, after a call to the `wake` function.

mod process;
mod protocol;

pub use protocol::{free_path, safe_name, Engine, Options, Remote, Setup};

pub type PageId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page has its process and is about to load.
    Opened { page: PageId },
    Loading { page: PageId, on: bool },
    LoadFailed { page: PageId, url: String, error: String },
    Url { page: PageId, url: String },
    Title { page: PageId, title: String },
    Frame { page: PageId, frame: Frame },
    /// What is at a point the pointer was moved to: a CSS cursor name, and the link if there is one.
    Pointer { page: PageId, x: f64, y: f64, cursor: String, link: Option<String> },
    /// The page shows something fast mode can't or shouldn't handle.
    Needs { page: PageId, need: Need },
    NewPage { page: PageId, url: String },
    Dialog { page: PageId, kind: DialogKind, message: String, input: String },
    /// The person pressed a drop-down list. Answer with [`Engine::choose_option`].
    Select { page: PageId, x: f64, y: f64, width: f64, options: Vec<String>, selected: i64 },
    Found { page: PageId, current: u32, total: u32 },
    Copied { text: String },
    Scrolled { page: PageId, y: f64 },
    Blocked { page: PageId },
    /// A script called one of the functions in [`Setup::bindings`].
    Said { page: PageId, binding: String, context: i64, text: String },
    /// Something for those who sent [`Setup::commands`].
    DevTools { page: PageId, method: String, params: serde_json::Value },
    Download(Download),
    /// This page's process died.
    Crashed { page: PageId },
    /// The whole program ended. Every page is gone.
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Password,
    Media,
    Graphics,
    Check,
    Blank,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Starts with a dot if subdomains get it too.
    pub domain: String,
    pub path: String,
    /// In seconds since 1970. `None` lasts until the browser closes.
    pub expires: Option<i64>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    LeavePage,
}

/// A picture of the viewport in device pixels.
#[derive(Clone, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Three bytes a pixel, no padding.
    pub rgb: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub id: String,
    pub url: String,
    pub path: std::path::PathBuf,
    pub received: u64,
    pub total: u64,
    /// `None` while running, then whether it succeeded.
    pub finished: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
}

impl Modifiers {
    fn bits(self) -> u8 {
        self.alt as u8 | (self.ctrl as u8) << 1 | (self.meta as u8) << 2 | (self.shift as u8) << 3
    }
}
