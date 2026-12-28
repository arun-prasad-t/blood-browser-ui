//! One tab: where it is, what it shows, and which engine holds it.

use crate::full::TabId;
use blood_engine::{Cookie, DialogKind, PageId};
use bloodkite_core::{site_of, EngineKind, SavedTab, SwitchReason};
use eframe::egui::{CursorIcon, TextureHandle};
use std::time::Instant;
use wry::WebView;

/// The live page. A tab without one is asleep and costs almost nothing.
pub enum View {
    None,
    /// `scripts_age` tells whether the view has the add-ons' current scripts.
    Full { view: WebView, shown: bool, bounds: wry::Rect, own: Option<String>, scripts_age: u64 },
    Fast { page: PageId, visible: bool, size: (u32, u32, f64), scripts_age: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// The page moved to full mode by itself.
    Moved(SwitchReason),
    /// The person changed the mode. Holds whether the site keeps it.
    Changed { remembered: bool },
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub focus: bool,
    pub text: String,
    pub current: u32,
    pub total: u32,
}

pub struct Dialog {
    pub kind: DialogKind,
    pub message: String,
    pub input: String,
}

pub struct DropDown {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub options: Vec<String>,
    pub selected: i64,
}

pub struct Tab {
    pub id: TabId,
    /// Empty on the new tab page.
    pub url: String,
    pub title: String,
    pub private: bool,
    pub engine: EngineKind,
    /// A mode for one site that lasts as long as this tab.
    pub only_here: Option<(String, EngineKind)>,
    /// Someone may be signing in, which can lead over several sites. The tab stays in full mode until
    /// the person asks for an address.
    pub signing_in: bool,
    /// Cookies from the fast page, for the full one that takes its place.
    pub carried: Vec<Cookie>,
    pub view: View,
    pub loading: bool,
    pub error: Option<String>,
    /// The address a full-mode view still reports until the asked-for one arrives.
    pub leaving: Option<String>,
    pub scroll: f64,
    pub zoom: f64,
    pub last_used: Instant,
    pub trail: Trail,
    pub notice: Option<Notice>,
    pub noticed: Instant,
    pub find: Find,
    /// Text typed into the page since it loaded. Sleeping would lose it.
    pub typed: bool,
    pub playing: bool,
    /// Reader view covers the page.
    pub reader: bool,
    pub blocked: u32,
    /// The age of the blocking rules that the page has, and the site they were made for.
    pub rules: Option<(u64, String)>,
    // Fast mode only.
    pub picture: Option<TextureHandle>,
    pub process: Option<u32>,
    pub cursor: CursorIcon,
    pub link: Option<String>,
    /// Where a link was pressed that should open in a new tab, once the page says which it is.
    pub open_behind: Option<(f64, f64)>,
    pub dialog: Option<Dialog>,
    pub drop_down: Option<DropDown>,
}

impl Tab {
    pub fn new(id: TabId, private: bool) -> Self {
        Self {
            id,
            url: String::new(),
            title: String::new(),
            private,
            engine: EngineKind::Full,
            only_here: None,
            signing_in: false,
            carried: Vec::new(),
            view: View::None,
            loading: false,
            error: None,
            leaving: None,
            scroll: 0.0,
            zoom: 1.0,
            last_used: Instant::now(),
            trail: Trail::default(),
            notice: None,
            noticed: Instant::now(),
            find: Find::default(),
            typed: false,
            playing: false,
            reader: false,
            blocked: 0,
            rules: None,
            picture: None,
            process: None,
            cursor: CursorIcon::Default,
            link: None,
            open_behind: None,
            dialog: None,
            drop_down: None,
        }
    }

    pub fn restored(id: TabId, saved: SavedTab) -> Self {
        let mut tab = Self::new(id, false);
        tab.trail.load(&saved.url);
        tab.url = saved.url;
        tab.title = saved.title;
        tab.engine = saved.engine;
        tab.scroll = saved.scroll;
        tab
    }

    pub fn saved(&self) -> SavedTab {
        SavedTab { url: self.url.clone(), title: self.title.clone(), engine: self.engine, scroll: self.scroll }
    }

    pub fn is_awake(&self) -> bool {
        !matches!(self.view, View::None)
    }

    pub fn is_asleep(&self) -> bool {
        !self.url.is_empty() && !self.is_awake()
    }

    pub fn page(&self) -> Option<PageId> {
        match self.view {
            View::Fast { page, .. } => Some(page),
            _ => None,
        }
    }

    pub fn full(&self) -> Option<&WebView> {
        match &self.view {
            View::Full { view, .. } => Some(view),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            self.title.clone()
        } else if self.url.is_empty() {
            "New tab".into()
        } else {
            site_of(&self.url).unwrap_or_else(|| self.url.clone())
        }
    }

    /// The letter shown in place of a site icon.
    pub fn letter(&self) -> String {
        let from = site_of(&self.url).unwrap_or_else(|| self.name());
        from.chars().find(|c| c.is_alphanumeric()).map_or("·".into(), |c| c.to_uppercase().to_string())
    }
}

/// Addresses this tab has been to. Each engine keeps its own list, but only while the page is
/// awake and in that engine, so this one fills the gap after sleep or a change of mode.
#[derive(Default, Debug)]
pub struct Trail {
    urls: Vec<String>,
    at: usize,
    /// The part of `urls` that the live page can step through by itself.
    from: usize,
    to: usize,
    /// The next address change belongs to a load already counted here.
    settling: bool,
    stepping: bool,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// Ask the engine to go one step.
    Engine,
    /// Load this address anew.
    Load(String),
}

impl Trail {
    pub fn can(&self, by: i64) -> bool {
        let to = self.at as i64 + by;
        to >= 0 && to < self.urls.len() as i64
    }

    pub fn has_been_to(&self, site: &str) -> bool {
        self.urls.iter().any(|u| site_of(u).as_deref() == Some(site))
    }

    /// The person asked for an address.
    pub fn load(&mut self, url: &str) {
        if self.urls.get(self.at).is_none_or(|u| u != url) {
            self.push(url);
        }
        self.settling = true;
        self.stepping = false;
    }

    fn push(&mut self, url: &str) {
        self.urls.truncate(self.at + 1);
        self.urls.push(url.into());
        self.at = self.urls.len() - 1;
        self.to = self.at;
        self.from = self.from.min(self.at);
    }

    /// The page starts over in a new view, which knows only the current address.
    pub fn fresh_view(&mut self) {
        (self.from, self.to) = (self.at, self.at);
        self.settling = true;
        self.stepping = false;
    }

    pub fn step(&mut self, by: i64, live: bool) -> Option<Step> {
        if !self.can(by) {
            return None;
        }
        let to = (self.at as i64 + by) as usize;
        if live && (self.from..=self.to).contains(&to) {
            self.stepping = true;
            return Some(Step::Engine);
        }
        self.at = to;
        self.fresh_view();
        Some(Step::Load(self.urls[to].clone()))
    }

    /// The live page is now at `url`.
    pub fn changed(&mut self, url: &str) {
        if self.urls.is_empty() {
            return self.push(url);
        }
        if self.urls[self.at] == url {
            self.stepping = false;
            return;
        }
        if self.stepping || !self.settling {
            // The page can also go back by itself, through a gesture or a script.
            let near = [self.at.wrapping_sub(1), self.at + 1].into_iter().find(|i| self.urls.get(*i).is_some_and(|u| u == url));
            let far = || (self.from..=self.to).find(|i| self.urls[*i] == url);
            if let Some(i) = near.or_else(|| self.stepping.then(far).flatten()) {
                self.at = i;
                self.stepping = false;
                return;
            }
        }
        self.stepping = false;
        if self.settling {
            self.urls[self.at] = url.into();
        } else {
            self.push(url);
        }
    }

    pub fn finished(&mut self) {
        self.settling = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(t: &mut Trail, url: &str) {
        t.changed(url);
        t.finished();
    }

    #[test]
    fn redirects_replace_and_links_add() {
        let mut t = Trail::default();
        t.load("a");
        visit(&mut t, "a/");
        visit(&mut t, "b");
        assert_eq!(t.urls, ["a/", "b"]);
        assert_eq!(t.step(-1, true), Some(Step::Engine));
        visit(&mut t, "a/");
        assert!(!t.can(-1) && t.can(1));
        visit(&mut t, "c");
        assert_eq!(t.urls, ["a/", "c"]);
    }

    #[test]
    fn steps_past_a_new_view_load_the_address() {
        let mut t = Trail::default();
        t.load("a");
        visit(&mut t, "a");
        visit(&mut t, "b");
        t.fresh_view();
        visit(&mut t, "b");
        visit(&mut t, "c");
        assert_eq!(t.step(-1, true), Some(Step::Engine));
        visit(&mut t, "b");
        assert_eq!(t.step(-1, true), Some(Step::Load("a".into())));
        visit(&mut t, "a");
        assert_eq!(t.step(1, true), Some(Step::Load("b".into())));
        assert_eq!(t.step(1, false), Some(Step::Load("c".into())));
        assert_eq!(t.step(1, false), None);
    }
}
