//! The browser itself: tabs, navigation, modes, sleep. The `ui` modules draw it.

use crate::{
    addons::{self, Addons},
    fast::{self, Fast},
    full::{self, Events, FullEvent, TabId},
    memory::{Meter, Sample},
    shortcuts::{self, Action},
    tab::{Dialog, DropDown, Notice, Step, Tab, Trail, View},
    theme::{self, Palette},
};
use blood_engine::{Event, Need, PageId};
use bloodkite_core::{now, resolve, site_of, Download, DownloadState, EngineKind, SavedTab, Store, Suggestion, SwitchReason, Theme};
use eframe::egui::{self, ColorImage, Rect, TextureOptions, ViewportCommand};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use wry::WebContext;

/// How long a page may keep us waiting for an answer. Blood ends a script after about five seconds and
/// leaves the page half done, so this has to be a good deal shorter.
const PATIENCE: Duration = Duration::from_secs(3);

/// Lists and settings, shown in place of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Tabs,
    Bookmarks,
    History,
    Downloads,
    Settings,
    Addons,
}

/// What the person asked for while a frame was drawn. Runs after it.
pub enum Do {
    Shortcut(Action),
    Select(TabId),
    Close(TabId),
    Sleep(TabId),
    SleepOthers,
    Go(String),
    Open { url: String, private: bool, behind: bool },
    Show(Sheet),
    HideSheet,
    /// Changes the mode of the current site, for good or only in this tab.
    Mode { engine: EngineKind, remember: bool, notice: Notice },
    /// Back to fast mode, forgetting what was remembered.
    UndoMode,
    Retry,
    StopLoading,
    ClearHistory,
    ClearSiteData,
    SaveSettings,
    PressAddon(String),
    PressAddonMenu(String, serde_json::Value),
    AnswerAddon(bool),
}

#[derive(Default)]
pub struct Address {
    /// The text while the person types; `None` shows where the page is.
    pub editing: Option<String>,
    pub focus: bool,
    pub choices: Vec<Choice>,
    pub picked: Option<usize>,
}

pub enum Choice {
    Tab(TabId, String),
    Page(Suggestion),
    Search(String),
}

pub struct App {
    pub store: Store,
    pub colors: Palette,
    pub tabs: Vec<Tab>,
    pub current: usize,
    pub address: Address,
    pub sheet: Option<Sheet>,
    pub filter: String,
    pub menu: bool,
    pub rail: bool,
    pub toast: Option<(String, Instant)>,
    pub todo: Vec<Do>,
    pub program: Option<PathBuf>,
    pub fast: Option<Fast>,
    pub sample: Sample,
    /// Where the page goes, and how far the suggestions push it down.
    pub area: Rect,
    pub push: f32,
    /// Where the suggestions are drawn.
    pub choices_at: Rect,
    downloads: PathBuf,
    next_id: TabId,
    closed: Vec<SavedTab>,
    context: WebContext,
    pub addons: Addons,
    /// The list of add-ons next to the page.
    pub addon_menu: bool,
    /// Typed into the field for adding one.
    pub addon_path: String,
    pub popup_area: Option<Rect>,
    events: Events,
    inbox: mpsc::Receiver<FullEvent>,
    unknown_sites: (mpsc::Sender<(TabId, String)>, mpsc::Receiver<(TabId, String)>),
    meter: Meter,
    last_limit_sleep: Instant,
    saved_at: Instant,
    unsaved: bool,
    /// Pages whose process isn't known yet, oldest first.
    unmatched: Vec<PageId>,
    clear_data: bool,
    take_keyboard: bool,
    window_title: String,
    /// The file through which a second start of the app hands over an address.
    pub hand_over: PathBuf,
}

impl App {
    pub fn new(ctx: &egui::Context, store: Store, downloads: PathBuf, open: Vec<String>) -> std::io::Result<Self> {
        theme::install_fonts(ctx);
        egui_extras::install_image_loaders(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (sender, inbox) = mpsc::channel();
        let hand_over = store.dir().join("open");
        let (wake, file) = (ctx.clone(), hand_over.clone());
        let meter = Meter::start(move |changed| {
            if changed || file.exists() {
                wake.request_repaint();
            }
        });
        let mut app = Self {
            colors: theme::LIGHT,
            tabs: Vec::new(),
            current: 0,
            address: Address::default(),
            sheet: None,
            filter: String::new(),
            menu: false,
            rail: true,
            toast: None,
            todo: Vec::new(),
            program: fast::program(),
            fast: None,
            sample: Sample::default(),
            area: Rect::ZERO,
            push: 0.0,
            choices_at: Rect::NOTHING,
            downloads,
            next_id: 0,
            closed: Vec::new(),
            context: WebContext::new(Some(store.dir().join("full"))),
            addons: Addons::new(ctx, &store.dir().join("addons"), store.settings.block_ads)?,
            addon_menu: false,
            addon_path: String::new(),
            popup_area: None,
            events: Events { sender, ctx: ctx.clone() },
            inbox,
            unknown_sites: mpsc::channel(),
            meter,
            last_limit_sleep: Instant::now(),
            saved_at: Instant::now(),
            unsaved: false,
            unmatched: Vec::new(),
            clear_data: false,
            take_keyboard: false,
            window_title: String::new(),
            hand_over,
            store,
        };
        if app.store.settings.restore_tabs {
            let (saved, current) = app.store.load_tabs();
            for tab in saved {
                let id = app.id();
                app.tabs.push(Tab::restored(id, tab));
            }
            app.current = current.min(app.tabs.len().saturating_sub(1));
            for i in 0..app.tabs.len() {
                app.tabs[i].engine = app.wanted_engine(i, &app.tabs[i].url);
            }
        }
        for text in open {
            app.open_text(&text);
        }
        if app.tabs.is_empty() {
            app.new_tab(false);
        }
        app.pick_colors(ctx);
        Ok(app)
    }

    fn id(&mut self) -> TabId {
        self.next_id += 1;
        self.next_id
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }

    /// Whether the new tab page shows, whose field then does the work of the address bar.
    pub fn at_home(&self) -> bool {
        self.tab().url.is_empty() && self.sheet.is_none()
    }

    pub fn fast_available(&self) -> bool {
        self.program.is_some()
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn by_page(&mut self, page: PageId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.page() == Some(page))
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    fn keep(&mut self, result: std::io::Result<()>) {
        if let Err(e) = result {
            self.say(format!("Couldn't save: {e}"));
        }
    }

    // Tabs

    pub fn new_tab(&mut self, private: bool) {
        let id = self.id();
        self.tabs.push(Tab::new(id, private));
        self.select(self.tabs.len() - 1);
        self.address.editing = None;
    }

    /// Opens an address given on the command line.
    fn open_text(&mut self, text: &str) {
        let file = std::path::Path::new(text);
        if is_addon(file) && file.is_file() {
            return self.addons.offer_file(file);
        }
        let url = match file.canonicalize() {
            Ok(path) if path.is_file() => Some(format!("file://{}", path.display())),
            _ => resolve(text, self.store.settings.search),
        };
        if let Some(url) = url {
            self.open(&url, false, false);
        }
    }

    fn open(&mut self, url: &str, private: bool, behind: bool) {
        let id = self.id();
        self.tabs.push(Tab::new(id, private));
        let new = self.tabs.len() - 1;
        self.go(new, url);
        if !behind {
            self.select(new);
        }
    }

    fn select(&mut self, index: usize) {
        self.tab_mut().last_used = Instant::now();
        self.current = index;
        self.tab_mut().last_used = Instant::now();
        self.sheet = None;
        self.menu = false;
        self.addon_menu = false;
        self.addons.close_popup();
        self.address = Address::default();
        self.address.focus = self.tab().url.is_empty();
        self.unsaved = true;
    }

    fn close(&mut self, index: usize) {
        self.sleep(index);
        let tab = self.tabs.remove(index);
        if !tab.private && !tab.url.is_empty() {
            self.closed.push(tab.saved());
            if self.closed.len() > 25 {
                self.closed.remove(0);
            }
        }
        self.unsaved = true;
        if self.tabs.is_empty() {
            self.current = 0;
            let id = self.id();
            self.tabs.push(Tab::new(id, false));
            self.address = Address { focus: true, ..Default::default() };
        } else if index < self.current || self.current == self.tabs.len() {
            self.current -= 1;
            if index > self.current {
                self.address = Address::default();
            }
        } else if index == self.current {
            self.address = Address::default();
        }
        self.tab_mut().last_used = Instant::now();
    }

    /// Lets go of the live page. Its address and scroll position stay.
    fn sleep(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        if let Some(page) = tab.page() {
            if let Some(fast) = &self.fast {
                fast.engine.close(page);
            }
            self.unmatched.retain(|p| *p != page);
        }
        self.addons.tab_gone(self.tabs[index].id);
        let tab = &mut self.tabs[index];
        tab.view = View::None;
        tab.leaving = None;
        tab.trail.fresh_view();
        tab.loading = false;
        tab.playing = false;
        tab.reader = false;
        tab.typed = false;
        tab.picture = None;
        tab.process = None;
        tab.link = None;
        tab.dialog = None;
        tab.drop_down = None;
        tab.find = Default::default();
        if !self.tabs.iter().any(|t| t.page().is_some()) {
            self.stop_fast();
        }
    }

    fn stop_fast(&mut self) {
        self.fast = None;
        self.unmatched.clear();
        self.meter.blood.store(0, Ordering::Relaxed);
    }

    /// Bytes a tab uses, and whether that is an estimate.
    pub fn memory_of(&self, tab: &Tab) -> Option<(u64, bool)> {
        match &tab.view {
            View::None => None,
            View::Fast { .. } => self.sample.pages.get(&tab.process?).map(|b| (*b, false)),
            View::Full { .. } => {
                let count = self.tabs.iter().filter(|t| t.full().is_some()).count() as u64;
                (self.sample.full > 0).then(|| (self.sample.full / count.max(1), true))
            }
        }
    }

    // Navigation

    fn wanted_engine(&self, index: usize, url: &str) -> EngineKind {
        if !self.fast_available() || self.addons.owner(url).is_some() {
            return EngineKind::Full;
        }
        match &self.tabs[index].only_here {
            Some((site, engine)) if site_of(url).as_ref() == Some(site) => *engine,
            _ => self.store.engine_for(url),
        }
    }

    fn go(&mut self, index: usize, url: &str) {
        self.tabs[index].signing_in = false;
        let engine = self.wanted_engine(index, url);
        self.tabs[index].trail.load(url);
        self.load(index, url, engine);
    }

    fn load(&mut self, index: usize, url: &str, engine: EngineKind) {
        if self.tabs[index].engine != engine || !self.view_fits(index, url) {
            self.sleep(index);
        }
        let tab = &mut self.tabs[index];
        tab.engine = engine;
        tab.leaving = tab.full().is_some().then(|| tab.url.clone()).filter(|old| old != url);
        tab.url = url.into();
        tab.title.clear();
        tab.error = None;
        tab.notice = None;
        tab.scroll = 0.0;
        tab.typed = false;
        tab.blocked = 0;
        tab.loading = true;
        let id = tab.id;
        self.follow_rules(index);
        match &self.tabs[index].view {
            View::Full { view, .. } => {
                let _ = view.load_url(url);
            }
            View::Fast { page, .. } => {
                if let Some(fast) = &self.fast {
                    fast.engine.navigate(*page, url);
                }
            }
            View::None => {}
        }
        if engine == EngineKind::Full {
            self.check_site(id, url);
        }
        self.unsaved = true;
    }

    /// Whether the tab's view can show `url`: add-on pages need one of their own, and pages opened
    /// before an add-on came or went have old scripts.
    fn view_fits(&self, index: usize, url: &str) -> bool {
        match &self.tabs[index].view {
            View::Full { own, scripts_age, .. } => *scripts_age == self.addons.scripts_age && *own == self.addons.owner(url),
            View::Fast { scripts_age, .. } => *scripts_age == self.addons.scripts_age,
            View::None => true,
        }
    }

    /// Gives a page the blocking rules for its site, if it has older ones or those of another site.
    fn follow_rules(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let site = site_of(&tab.url).unwrap_or_default();
        if !tab.is_awake() || tab.rules.as_ref().is_some_and(|(age, s)| *age == self.addons.rules_age && *s == site) {
            return;
        }
        match &tab.view {
            View::Full { view, .. } => self.addons.block(view, tab.private, &tab.url),
            View::Fast { page, .. } => {
                if let Some(fast) = &self.fast {
                    fast.engine.block(*page, &self.addons.blocked(tab.private, &addons::host_of(&tab.url)));
                }
            }
            View::None => {}
        }
        tab.rules = Some((self.addons.rules_age, site));
    }

    /// System engines disagree on what to show for a site that doesn't exist, some show nothing,
    /// so the app looks the name up as well.
    fn check_site(&self, id: TabId, url: &str) {
        let Some(host) = url.split_once("://").filter(|(s, _)| s.starts_with("http")).and_then(|_| site_of(url)) else { return };
        let (sender, ctx, url) = (self.unknown_sites.0.clone(), self.events.ctx.clone(), url.to_string());
        std::thread::spawn(move || {
            use std::net::ToSocketAddrs;
            let host = host.trim_matches(['[', ']']).to_string();
            let missing = |h: &str| (h, 443).to_socket_addrs().is_err();
            if missing(&host) && missing(&format!("www.{host}")) {
                let _ = sender.send((id, url));
                ctx.request_repaint();
            }
        });
    }

    fn step(&mut self, by: i64) {
        let index = self.current;
        let tab = &mut self.tabs[index];
        let live = tab.is_awake() && tab.error.is_none();
        match tab.trail.step(by, live) {
            Some(Step::Engine) => match &tab.view {
                View::Full { view, .. } => {
                    let _ = if by < 0 { view.go_back() } else { view.go_forward() };
                }
                View::Fast { page, .. } => {
                    if let Some(fast) = &self.fast {
                        fast.engine.go(*page, by);
                    }
                }
                View::None => {}
            },
            Some(Step::Load(url)) => {
                let engine = self.wanted_engine(index, &url);
                self.load(index, &url, engine);
            }
            None => {}
        }
    }

    fn reload(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        if tab.url.is_empty() {
            return;
        }
        if tab.error.is_some() {
            let url = tab.url.clone();
            tab.trail.fresh_view();
            let engine = tab.engine;
            return self.load(index, &url, engine);
        }
        let url = tab.url.clone();
        if !self.view_fits(index, &url) {
            return self.sleep(index);
        }
        self.follow_rules(index);
        let tab = &mut self.tabs[index];
        tab.typed = false;
        match &tab.view {
            View::Full { view, .. } => {
                let _ = view.reload();
            }
            View::Fast { page, .. } => {
                let page = *page;
                if let Some(fast) = &self.fast {
                    fast.engine.reload(page);
                }
            }
            View::None => {}
        }
    }

    /// Opens the same address in the other engine.
    fn use_mode(&mut self, index: usize, engine: EngineKind, notice: Option<Notice>) {
        self.tabs[index].error = None;
        if self.tabs[index].engine != engine {
            let tab = &self.tabs[index];
            let host = addons::host_of(&tab.url);
            // Only this way round: what full mode knows must not reach the unaudited engine.
            let carried = match (&self.fast, tab.page()) {
                (Some(fast), Some(_)) if engine == EngineKind::Full && !host.is_empty() => fast.engine.cookies(&host, tab.private),
                _ => Vec::new(),
            };
            // The new page scrolls to where the old one was.
            self.sleep(index);
            let tab = &mut self.tabs[index];
            tab.engine = engine;
            tab.carried = carried;
            tab.loading = true;
            tab.blocked = 0;
        }
        self.tabs[index].notice = notice;
        self.tabs[index].noticed = Instant::now();
        self.unsaved = true;
    }

    /// Moves a fast page to full mode, unless the person asked for fast mode here in spite of the reason.
    fn switch_to_full(&mut self, index: usize, reason: SwitchReason) {
        let tab = &mut self.tabs[index];
        if tab.engine == EngineKind::Full {
            return;
        }
        let site = site_of(&tab.url);
        let insisted = matches!((&tab.only_here, &site), (Some((s, EngineKind::Fast)), Some(site)) if s == site);
        if insisted && reason != SwitchReason::Crash {
            return;
        }
        tab.only_here = site.map(|s| (s, EngineKind::Full));
        tab.signing_in |= reason == SwitchReason::Password;
        if !tab.private {
            let kept = self.store.learn(&self.tabs[index].url, reason);
            self.keep(kept);
        }
        self.use_mode(index, EngineKind::Full, Some(Notice::Moved(reason)));
    }

    /// Moves the page in front to full mode if it has been busy for so long that it seems frozen.
    fn leave_stuck_pages(&mut self, ctx: &egui::Context) {
        let Some(fast) = &self.fast else { return };
        let (stuck, again) = fast.engine.stuck(PATIENCE);
        if again {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        for page in stuck {
            if let Some(index) = self.tabs.iter().position(|t| t.page() == Some(page)) {
                self.switch_to_full(index, SwitchReason::Slow);
            }
        }
    }

    // Events

    fn address_changed(&mut self, id: TabId, url: String) {
        let Some(index) = self.index(id) else { return };
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let tab = &mut self.tabs[index];
        if tab.leaving.as_ref() == Some(&url) {
            return;
        }
        tab.leaving = None;
        if tab.url == url {
            return;
        }
        let site = site_of(&url);
        let moved_site = site_of(&tab.url) != site;
        let known = site.as_ref().is_some_and(|s| tab.trail.has_been_to(s));
        let from = tab.url.clone();
        tab.trail.changed(&url);
        tab.url = url.clone();
        self.unsaved = true;
        if !moved_site {
            return;
        }
        let wanted = self.wanted_engine(index, &url);
        let tab = &mut self.tabs[index];
        if tab.engine == EngineKind::Full && wanted == EngineKind::Fast {
            if tab.signing_in || self.store.asks_password(&from) {
                tab.signing_in = true;
                if known && !tab.private {
                    // Back from another site's sign-in page, so here the person has an account as well.
                    let kept = self.store.learn(&url, SwitchReason::Password);
                    self.keep(kept);
                }
                return;
            }
            // The page moved here a moment ago and full mode was sent on to another address of the site.
            if matches!(tab.notice, Some(Notice::Moved(_))) && tab.noticed.elapsed() < Duration::from_secs(10) {
                tab.only_here = site.map(|s| (s, EngineKind::Full));
                return;
            }
        }
        tab.notice = None;
        if wanted != tab.engine {
            tab.scroll = 0.0;
            self.use_mode(index, wanted, None);
        }
    }

    fn title_changed(&mut self, id: TabId, title: String) {
        let Some(index) = self.index(id) else { return };
        let tab = &mut self.tabs[index];
        if title.is_empty() || tab.title == title {
            return;
        }
        tab.title = title.clone();
        let (url, private) = (tab.url.clone(), tab.private);
        if !private {
            self.store.set_title(&url, &title);
        }
        self.unsaved = true;
    }

    fn loading_changed(&mut self, id: TabId, on: bool) {
        let Some(index) = self.index(id) else { return };
        if let Some(url) = self.tabs[index].full().and_then(|v| v.url().ok()) {
            self.address_changed(id, url);
        }
        let Some(tab) = self.tabs.get_mut(index) else { return };
        if !on && tab.leaving.take().is_some() {
            // The view went back to where it was: nothing loaded.
            tab.error.get_or_insert_with(|| "no answer".into());
        }
        tab.loading = on;
        if on {
            tab.typed = false;
            tab.playing = false;
            tab.reader = false;
            return;
        }
        tab.trail.finished();
        if !tab.private && tab.error.is_none() && self.addons.owner(&tab.url).is_none() {
            let (url, title) = (tab.url.clone(), tab.title.clone());
            self.store.visit(&url, &title);
        }
    }

    fn take_full_events(&mut self) {
        while let Ok(event) = self.inbox.try_recv() {
            match event {
                FullEvent::Loading { tab, on } => self.loading_changed(tab, on),
                FullEvent::Title { tab, title } => self.title_changed(tab, title),
                FullEvent::Moved { tab } => {
                    if let Some(url) = self.index(tab).and_then(|i| self.tabs[i].full()?.url().ok()) {
                        self.address_changed(tab, url.clone());
                        if let Some(t) = self.index(tab).map(|i| &self.tabs[i]).filter(|t| !t.private) {
                            let title = t.title.clone();
                            self.store.visit(&url, &title);
                        }
                    }
                }
                FullEvent::NewTab { tab, url } => {
                    let private = self.index(tab).is_some_and(|i| self.tabs[i].private);
                    self.open(&url, private, false);
                }
                FullEvent::Reader { tab, on } => match (self.index(tab), on) {
                    (Some(i), Some(on)) => self.tabs[i].reader = on,
                    (_, None) => self.say("There is no article on this page"),
                    _ => {}
                },
                FullEvent::Shortcut(action) => self.todo.push(Do::Shortcut(action)),
                FullEvent::Scrolled { tab, y } => {
                    if let Some(i) = self.index(tab) {
                        self.tabs[i].scroll = y;
                    }
                }
                FullEvent::Pressed => {
                    self.menu = false;
                    self.address = Address::default();
                    self.addon_menu = false;
                    self.addons.close_popup();
                }
                FullEvent::Typed { tab } => {
                    if let Some(i) = self.index(tab) {
                        self.tabs[i].typed = true;
                    }
                }
                FullEvent::Playing { tab, on } => {
                    if let Some(i) = self.index(tab) {
                        self.tabs[i].playing = on;
                    }
                }
                FullEvent::Found { tab, current, total } => {
                    if let Some(i) = self.index(tab) {
                        (self.tabs[i].find.current, self.tabs[i].find.total) = (current, total);
                    }
                }
                FullEvent::DownloadStarted { tab, url, path, private } => {
                    // An address that turns out to be a file leaves the page as it was.
                    if let Some(tab) = self.index(tab).map(|i| &mut self.tabs[i]) {
                        if let Some(old) = tab.leaving.take() {
                            tab.url = old;
                        }
                        tab.loading = false;
                    }
                    self.say(format!("Downloading {}", file_name(&path)));
                    let id = format!("full-{}-{}", now(), path.display());
                    let download = Download { id, url, path, received: 0, total: 0, state: DownloadState::Running, at: now(), private };
                    let kept = self.store.put_download(download);
                    self.keep(kept);
                }
                FullEvent::DownloadDone { url, ok } => {
                    let found = self.store.downloads.iter_mut().rev().find(|d| d.url == url && d.state == DownloadState::Running);
                    let Some(d) = found else { continue };
                    d.received = std::fs::metadata(&d.path).map_or(0, |m| m.len());
                    d.total = d.received;
                    d.state = if ok { DownloadState::Done } else { DownloadState::Failed };
                    if ok && is_addon(&d.path) {
                        self.addons.offer_file(&d.path);
                    }
                    let text = if ok { format!("Downloaded {}", file_name(&d.path)) } else { format!("{} didn't download", file_name(&d.path)) };
                    self.say(text);
                    let kept = self.store.save_downloads();
                    self.keep(kept);
                }
            }
        }
        while let Ok((id, url)) = self.unknown_sites.1.try_recv() {
            // Behind a proxy the lookup can fail for sites that load well, and those have a title.
            if let Some(tab) = self.index(id).map(|i| &mut self.tabs[i]).filter(|t| t.url == url && t.title.is_empty()) {
                tab.error = Some("not found".into());
                tab.loading = false;
            }
        }
    }

    fn take_fast_events(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.fast.as_ref().and_then(|f| f.events.try_recv().ok()) {
            match event {
                Event::Opened { page } => self.unmatched.push(page),
                Event::Loading { page, on } => {
                    if let Some(id) = self.by_page(page).map(|t| t.id) {
                        self.loading_changed(id, on);
                    }
                    if !on {
                        self.restore_scroll(page);
                    }
                }
                Event::LoadFailed { page, url, error } => {
                    // Full mode reaches some sites that Blood can't, and says better what is wrong with the others.
                    // It has no more to offer offline, or when an extension stopped the page.
                    let hopeless = ["NAME_NOT_RESOLVED", "INTERNET_DISCONNECTED", "BLOCKED_BY_CLIENT"].iter().any(|e| error.contains(e));
                    if let Some(index) = self.tabs.iter().position(|t| t.page() == Some(page)).filter(|_| !hopeless) {
                        self.tabs[index].url = url.clone();
                        self.switch_to_full(index, SwitchReason::Failed);
                    }
                    if let Some(tab) = self.by_page(page) {
                        tab.loading = false;
                        tab.url = url;
                        tab.error = Some(error);
                    }
                }
                Event::Url { page, url } => {
                    if let Some(id) = self.by_page(page).map(|t| t.id) {
                        self.address_changed(id, url);
                    }
                }
                Event::Title { page, title } => {
                    if let Some(id) = self.by_page(page).map(|t| t.id) {
                        self.title_changed(id, title);
                    }
                }
                Event::Frame { page, frame } => {
                    let Some(tab) = self.by_page(page) else { continue };
                    let image = ColorImage::from_rgb([frame.width, frame.height], &frame.rgb);
                    match &mut tab.picture {
                        Some(picture) => picture.set(image, TextureOptions::LINEAR),
                        None => tab.picture = Some(ctx.load_texture("page", image, TextureOptions::LINEAR)),
                    }
                }
                Event::Pointer { page, x, y, cursor, link } => {
                    let Some(tab) = self.by_page(page) else { continue };
                    tab.cursor = fast::cursor(&cursor);
                    tab.link = link.clone();
                    if tab.open_behind == Some((x, y)) {
                        tab.open_behind = None;
                        let private = tab.private;
                        if let Some(url) = link {
                            self.open(&url, private, true);
                        }
                    }
                }
                Event::Needs { page, need } => {
                    let Some(index) = self.tabs.iter().position(|t| t.page() == Some(page)) else { continue };
                    let reason = match need {
                        Need::Password => SwitchReason::Password,
                        Need::Media => SwitchReason::Media,
                        Need::Graphics => SwitchReason::Graphics,
                        Need::Check => SwitchReason::Check,
                        Need::Blank => SwitchReason::Blank,
                    };
                    self.switch_to_full(index, reason);
                }
                Event::NewPage { page, url } => {
                    let private = self.by_page(page).is_some_and(|t| t.private);
                    self.open(&url, private, false);
                }
                Event::Dialog { page, kind, message, input } => {
                    if let Some(tab) = self.by_page(page) {
                        tab.dialog = Some(Dialog { kind, message, input });
                    }
                }
                Event::Select { page, x, y, width, options, selected } => {
                    if let Some(tab) = self.by_page(page) {
                        tab.drop_down = Some(DropDown { x: x as f32, y: y as f32, width: width as f32, options, selected });
                    }
                }
                Event::Found { page, current, total } => {
                    if let Some(tab) = self.by_page(page) {
                        (tab.find.current, tab.find.total) = (current, total);
                    }
                }
                Event::Copied { text } => ctx.copy_text(text),
                Event::Scrolled { page, y } => {
                    if let Some(tab) = self.by_page(page).filter(|t| !t.loading) {
                        tab.scroll = y;
                    }
                }
                Event::Said { page, binding, context, text } => {
                    if let (Some(id), Some(fast)) = (self.by_page(page).map(|t| t.id), &self.fast) {
                        self.addons.hear_fast(id, fast.engine.remote(), page, context, &binding, &text);
                    }
                }
                Event::DevTools { page, method, params } => {
                    if let Some(id) = self.by_page(page).map(|t| t.id) {
                        self.addons.devtools(id, &method, &params);
                    }
                }
                Event::Blocked { page } => {
                    if let Some(tab) = self.by_page(page) {
                        tab.blocked += 1;
                    }
                }
                Event::Download(d) => {
                    let state = match d.finished {
                        None => DownloadState::Running,
                        Some(true) => DownloadState::Done,
                        Some(false) => DownloadState::Failed,
                    };
                    let old = self.store.downloads.iter().find(|o| o.id == d.id).map(|o| (o.at, o.private));
                    let name = file_name(&d.path);
                    match (old, state) {
                        (None, DownloadState::Running) => self.say(format!("Downloading {name}")),
                        (_, DownloadState::Done) => self.say(format!("Downloaded {name}")),
                        (_, DownloadState::Failed) => self.say(format!("{name} didn't download")),
                        _ => {}
                    }
                    let (at, private) = old.unwrap_or_else(|| (now(), self.tab().private));
                    let download = Download { id: d.id, url: d.url, path: d.path, received: d.received, total: d.total, state, at, private };
                    if state == DownloadState::Running && old.is_some() {
                        // Progress comes many times a second and isn't worth a write.
                        if let Some(d) = self.store.downloads.iter_mut().find(|o| o.id == download.id) {
                            *d = download;
                        }
                    } else {
                        let kept = self.store.put_download(download);
                        self.keep(kept);
                    }
                }
                Event::Crashed { page } => {
                    if let Some(index) = self.tabs.iter().position(|t| t.page() == Some(page)) {
                        self.switch_to_full(index, SwitchReason::Crash);
                    }
                }
                Event::Exited => {
                    let lost: Vec<_> = (0..self.tabs.len()).filter(|i| self.tabs[*i].page().is_some()).collect();
                    self.stop_fast();
                    for index in lost {
                        if index == self.current {
                            self.switch_to_full(index, SwitchReason::Crash);
                        } else {
                            self.sleep(index);
                        }
                    }
                }
            }
        }
    }

    fn restore_scroll(&mut self, page: PageId) {
        let Some(y) = self.by_page(page).map(|t| t.scroll).filter(|y| *y > 0.0) else { return };
        if let Some(fast) = &self.fast {
            fast.engine.scroll_to(page, y);
        }
    }

    // Actions

    fn act(&mut self, action: Action, ctx: &egui::Context) {
        let count = self.tabs.len();
        match action {
            Action::NewTab => self.new_tab(self.tab().private),
            Action::NewPrivateTab => self.new_tab(true),
            Action::CloseTab if self.sheet.is_some() => self.sheet = None,
            Action::CloseTab if count == 1 && self.tab().url.is_empty() => ctx.send_viewport_cmd(ViewportCommand::Close),
            Action::CloseTab => self.close(self.current),
            Action::ReopenTab => {
                if let Some(saved) = self.closed.pop() {
                    let id = self.id();
                    self.tabs.push(Tab::restored(id, saved));
                    self.select(count);
                }
            }
            Action::NextTab => self.select((self.current + 1) % count),
            Action::PreviousTab => self.select((self.current + count - 1) % count),
            Action::Tab(i) if i < count => self.select(i),
            Action::Tab(_) => {}
            Action::LastTab => self.select(count - 1),
            Action::Address => {
                self.sheet = None;
                self.address.focus = true;
            }
            Action::Reload => self.reload(self.current),
            Action::Back => self.step(-1),
            Action::Forward => self.step(1),
            Action::Find => {
                if !self.tab().url.is_empty() && self.sheet.is_none() {
                    let find = &mut self.tab_mut().find;
                    (find.open, find.focus) = (true, true);
                }
            }
            Action::Reader => {
                let tab = self.tab();
                if let Some(view) = tab.full().filter(|_| tab.url.starts_with("http")) {
                    full::reader(view, tab.id, &self.events, &self.colors);
                }
            }
            Action::Bookmark => {
                let (url, title) = (self.tab().url.clone(), self.tab().name());
                if !url.is_empty() {
                    match self.store.toggle_bookmark(&url, &title) {
                        Ok(true) => self.say("Bookmarked"),
                        Ok(false) => self.say("Bookmark removed"),
                        Err(e) => self.keep(Err(e)),
                    }
                }
            }
            Action::Bookmarks => self.show(Sheet::Bookmarks),
            Action::History => self.show(Sheet::History),
            Action::Downloads => self.show(Sheet::Downloads),
            Action::Settings => self.show(Sheet::Settings),
            Action::Addons => self.show(Sheet::Addons),
            Action::ZoomIn => self.zoom(1.1),
            Action::ZoomOut => self.zoom(1.0 / 1.1),
            Action::ZoomReset => self.zoom(0.0),
            Action::ToggleMode => {
                let tab = self.tab();
                if self.fast_available() && !tab.url.is_empty() {
                    let engine = if tab.engine == EngineKind::Fast { EngineKind::Full } else { EngineKind::Fast };
                    let remember = !tab.private;
                    self.todo.push(Do::Mode { engine, remember, notice: Notice::Changed { remembered: remember } });
                }
            }
        }
    }

    fn show(&mut self, sheet: Sheet) {
        self.sheet = (self.sheet != Some(sheet)).then_some(sheet);
        self.filter.clear();
        self.menu = false;
        self.address = Address::default();
    }

    /// 0 goes back to normal size.
    fn zoom(&mut self, by: f64) {
        let tab = self.tab_mut();
        let zoom = if by == 0.0 { 1.0 } else { (tab.zoom * by).clamp(0.3, 4.0) };
        tab.zoom = if (zoom - 1.0).abs() < 0.03 { 1.0 } else { zoom };
        if let Some(view) = tab.full() {
            let _ = view.zoom(tab.zoom);
        }
        let text = format!("Zoom {:.0}%", self.tab().zoom * 100.0);
        self.say(text);
    }

    pub fn find(&mut self, backwards: bool, restart: bool) {
        let tab = self.tab();
        let text = &tab.find.text;
        match &tab.view {
            View::Full { view, .. } => full::find(view, text, backwards, restart),
            View::Fast { page, .. } => {
                if let Some(fast) = &self.fast {
                    fast.engine.find(*page, text, backwards, restart);
                }
            }
            View::None => {}
        }
    }

    pub fn close_find(&mut self) {
        self.tab_mut().find.text.clear();
        self.find(false, true);
        self.tab_mut().find = Default::default();
        self.focus_page();
    }

    pub fn focus_page(&self) {
        if let Some(view) = self.tab().full() {
            let _ = view.focus();
        }
    }

    /// Takes the keyboard back from a full-mode page, for a field of our own.
    pub fn focus_window(&mut self) {
        self.take_keyboard = true;
    }

    fn run(&mut self, what: Do, ctx: &egui::Context) {
        match what {
            Do::Shortcut(action) => self.act(action, ctx),
            Do::Select(id) => {
                if let Some(i) = self.index(id) {
                    self.select(i);
                }
            }
            Do::Close(id) => {
                if let Some(i) = self.index(id) {
                    self.close(i);
                }
            }
            Do::Sleep(id) => {
                if let Some(i) = self.index(id).filter(|i| *i != self.current) {
                    self.sleep(i);
                }
            }
            Do::SleepOthers => {
                for i in (0..self.tabs.len()).filter(|i| *i != self.current).collect::<Vec<_>>() {
                    self.sleep(i);
                }
            }
            Do::Go(url) => {
                self.sheet = None;
                self.address = Address::default();
                self.go(self.current, &url);
                self.focus_page();
            }
            Do::Open { url, private, behind } => self.open(&url, private, behind),
            Do::Show(sheet) => self.show(sheet),
            Do::HideSheet => self.sheet = None,
            Do::Mode { engine, remember, notice } => {
                let url = self.tab().url.clone();
                if remember {
                    let kept = self.store.remember_engine(&url, engine);
                    self.keep(kept);
                }
                self.tab_mut().only_here = site_of(&url).map(|site| (site, engine));
                self.use_mode(self.current, engine, Some(notice));
            }
            Do::UndoMode => {
                let url = self.tab().url.clone();
                let Some(site) = site_of(&url) else { return };
                if !self.tab().private {
                    let kept = self.store.forget_engine(&site);
                    self.keep(kept);
                }
                self.tab_mut().signing_in = false;
                self.tab_mut().only_here = Some((site, EngineKind::Fast));
                self.use_mode(self.current, EngineKind::Fast, None);
            }
            Do::Retry => self.reload(self.current),
            Do::StopLoading => {
                let tab = self.tab_mut();
                tab.loading = false;
                match &tab.view {
                    View::Full { view, .. } => {
                        let _ = view.evaluate_script("window.stop()");
                    }
                    View::Fast { page, .. } => {
                        let page = *page;
                        if let Some(fast) = &self.fast {
                            fast.engine.stop(page);
                        }
                    }
                    View::None => {}
                }
            }
            Do::ClearHistory => {
                self.store.clear_history();
                let kept = self.store.flush();
                self.keep(kept);
                self.say("History cleared");
            }
            Do::ClearSiteData => {
                if let Some(fast) = &self.fast {
                    fast.engine.clear_cookies();
                } else {
                    let _ = std::fs::remove_dir_all(self.fast_profile());
                }
                self.clear_data = true;
                self.say("Cookies and site data cleared");
            }
            Do::PressAddon(uuid) => {
                let open = self.addons.popup.as_ref().is_some_and(|p| p.addon == uuid);
                self.addons.close_popup();
                self.addon_menu = false;
                self.menu = false;
                if !open {
                    self.addons.with(|h| h.press(&uuid));
                }
            }
            Do::PressAddonMenu(uuid, item) => {
                self.addon_menu = false;
                self.addons.with(|h| h.press_menu(&uuid, &item));
            }
            Do::AnswerAddon(yes) => self.addons.answer(yes),
            Do::SaveSettings => {
                let kept = self.store.save_settings();
                self.keep(kept);
            }
        }
    }

    // Add-ons

    fn run_addon(&mut self, action: extensions::Action, frame: &eframe::Frame) {
        use extensions::Action as Act;
        match action {
            // Those that can't wait were dealt with when they came up.
            Act::Reply { .. } | Act::DevTools { .. } | Act::Verdict { .. } | Act::Watch { .. } => {}
            Act::Blocked { tab } => {
                // Fast mode counts by itself.
                if let Some(t) = self.index(tab).map(|i| &mut self.tabs[i]).filter(|t| t.full().is_some()) {
                    t.blocked += 1;
                }
            }
            Act::StartBackground { addon, url } => self.addons.start_background(frame, &mut self.context, addon, &url),
            Act::StopBackground { addon } => self.addons.stop_background(&addon),
            Act::ScriptsChanged => {
                self.addons.scripts_age += 1;
                // Those out of sight can start anew without anyone noticing.
                for i in 0..self.tabs.len() {
                    let t = &self.tabs[i];
                    if i != self.current && t.is_awake() && !t.private && !t.typed && !t.playing {
                        self.sleep(i);
                    }
                }
            }
            Act::RulesChanged => self.addons.take_rules(),
            Act::OpenPopup { addon, url } => {
                self.sheet = None;
                self.menu = false;
                self.addon_menu = false;
                self.addons.open_popup(addon, url);
            }
            Act::ClosePopup { addon } => {
                if self.addons.popup.as_ref().is_some_and(|p| p.addon == addon) {
                    self.addons.close_popup();
                }
            }
            Act::PopupSize { addon, width, height } => {
                if let Some(p) = self.addons.popup.as_mut().filter(|p| p.addon == addon) {
                    let asked = egui::vec2(width as f32, height as f32).clamp(egui::vec2(200.0, 60.0), egui::vec2(800.0, 600.0));
                    // From then on it only grows, since a page can follow its window and shrink with it.
                    p.size = if p.sized { p.size.max(asked) } else { asked };
                    p.sized = true;
                }
            }
            Act::OpenTab { url, active, reply } => {
                let private = self.tab().private && self.addons.owner(&url).is_none();
                if url.is_empty() {
                    self.new_tab(private);
                } else {
                    self.open(&url, private, !active);
                }
                if let Some(reply) = reply {
                    let tab = self.addon_tabs().pop().expect("just opened");
                    self.addons.with(|h| h.opened(reply, tab));
                }
            }
            Act::LoadTab { tab, url } => {
                if let Some(i) = self.index(tab) {
                    self.go(i, &url);
                }
            }
            Act::SelectTab { tab } => self.todo.push(Do::Select(tab)),
            Act::CloseTab { tab } => self.todo.push(Do::Close(tab)),
            Act::SleepTab { tab } => self.todo.push(Do::Sleep(tab)),
            Act::ReloadTab { tab } => {
                if let Some(i) = self.index(tab) {
                    self.reload(i);
                }
            }
            Act::StepTab { tab, by } => {
                if self.tab().id == tab {
                    self.step(by);
                }
            }
            Act::ZoomTab { tab, zoom } => {
                if let Some(i) = self.index(tab) {
                    self.tabs[i].zoom = if zoom == 0.0 { 1.0 } else { zoom.clamp(0.3, 4.0) };
                    if let Some(view) = self.tabs[i].full() {
                        let _ = view.zoom(self.tabs[i].zoom);
                    }
                }
            }
            Act::Run { tab, world, script, .. } => {
                match (self.index(tab).map(|i| &self.tabs[i].view), &self.fast) {
                    (Some(View::Full { view, .. }), _) => crate::bridge::run(view, world.as_deref(), &script),
                    (Some(View::Fast { page, .. }), Some(fast)) => fast.engine.run(*page, world.as_deref(), &script),
                    _ => {}
                }
            }
            Act::Fetch { reply, addon, url, method, headers, body } => {
                use base64::prelude::*;
                let body = body.and_then(|b| BASE64_STANDARD.decode(b).ok());
                self.addons.fetch(addon, reply, crate::http::Ask { url, method, headers, body, ..Default::default() });
            }
            Act::Ask { reply, method, args } => {
                let result = if method == "downloads.download" {
                    // The page's engine downloads what it can't show.
                    let url = args.first().and_then(|a| a["url"].as_str()).unwrap_or("").to_string();
                    if url.starts_with("http") {
                        self.open(&url, false, true);
                        Ok(1.into())
                    } else {
                        Err("Only web addresses can be downloaded".into())
                    }
                } else {
                    addons::ask(&mut self.store, &method, &args)
                };
                self.addons.with(|h| h.answer(reply, result));
            }
            Act::AskPermission { reply, addon, name, lines, permissions } => {
                self.addons.questions.push(addons::Question::Permission { addon, name, reply, lines, permissions });
            }
            Act::Notify { title, message } => self.say(if message.is_empty() { title } else { format!("{title}: {message}") }),
        }
    }

    fn addon_tabs(&self) -> Vec<extensions::Tab> {
        let one = |(i, t): (usize, &Tab)| extensions::Tab {
            id: t.id,
            url: t.url.clone(),
            title: t.title.clone(),
            active: i == self.current,
            private: t.private,
            loading: t.loading,
            asleep: t.is_asleep(),
            playing: t.playing,
            zoom: t.zoom,
        };
        self.tabs.iter().enumerate().map(one).collect()
    }

    fn fast_profile(&self) -> PathBuf {
        self.store.dir().join("fast")
    }

    // Every frame

    fn pick_colors(&mut self, ctx: &egui::Context) {
        let dark = match self.store.settings.theme {
            Theme::System => ctx.system_theme() == Some(egui::Theme::Dark),
            Theme::Light => false,
            Theme::Dark => true,
        };
        let colors = if self.tabs.get(self.current).is_some_and(|t| t.private) {
            theme::PRIVATE
        } else if dark {
            theme::DARK
        } else {
            theme::LIGHT
        };
        if self.window_title.is_empty() || colors != self.colors {
            self.colors = colors;
            colors.apply(ctx);
        }
    }

    pub fn logic(&mut self, ctx: &egui::Context) {
        self.take_full_events();
        self.take_fast_events(ctx);
        self.leave_stuck_pages(ctx);
        let tabs = self.addon_tabs();
        self.addons.with(|h| h.set_tabs(tabs));
        self.sample = self.meter.get();
        self.match_processes();
        self.sleep_idle(ctx);
        if let Ok(text) = std::fs::read_to_string(&self.hand_over) {
            let _ = std::fs::remove_file(&self.hand_over);
            for line in text.lines() {
                self.open_text(line);
            }
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        let shortcuts = shortcuts::all();
        ctx.input_mut(|input| {
            // By the modifiers of each event, since a quick press can end before this frame does.
            input.events.retain(|event| {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return true };
                let hit = shortcuts.iter().find(|s| s.matches(*key, *modifiers));
                if let Some(s) = hit {
                    self.todo.push(Do::Shortcut(s.action));
                }
                hit.is_none()
            });
        });
        self.pick_colors(ctx);
        let title = format!("{} - Bloodkite", self.tab().name());
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        if self.unsaved && self.saved_at.elapsed() > Duration::from_secs(2) {
            self.save();
        } else if self.unsaved {
            ctx.request_repaint_after(Duration::from_secs(2));
        }
        if self.tab().notice.is_some() {
            let left = Duration::from_secs(10).saturating_sub(self.tab().noticed.elapsed());
            if left.is_zero() {
                self.tab_mut().notice = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if let Some((_, since)) = &self.toast {
            let left = Duration::from_secs(4).saturating_sub(since.elapsed());
            if left.is_zero() {
                self.toast = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    /// Pages start one at a time, so new processes belong to the pages opened first.
    fn match_processes(&mut self) {
        let mut free: Vec<u32> =
            self.sample.pages.keys().copied().filter(|id| !self.tabs.iter().any(|t| t.process == Some(*id))).collect();
        free.sort();
        while !free.is_empty() && !self.unmatched.is_empty() {
            let page = self.unmatched.remove(0);
            let process = free.remove(0);
            if let Some(tab) = self.by_page(page) {
                tab.process = Some(process);
            }
        }
    }

    fn sleep_idle(&mut self, ctx: &egui::Context) {
        let current = self.current;
        // A private tab would lose its sign-ins.
        let can_sleep = |i: usize, t: &Tab| i != current && !t.private && t.is_awake() && !t.playing && !t.typed && !t.loading;
        let minutes = self.store.settings.sleep_after_minutes;
        if minutes > 0 {
            let limit = Duration::from_secs(minutes as u64 * 60);
            let due: Vec<_> =
                (0..self.tabs.len()).filter(|i| can_sleep(*i, &self.tabs[*i]) && self.tabs[*i].last_used.elapsed() >= limit).collect();
            for i in due {
                self.sleep(i);
            }
            if self.tabs.iter().enumerate().any(|(i, t)| can_sleep(i, t)) {
                ctx.request_repaint_after(Duration::from_secs(30));
            }
        }
        let limit = self.store.settings.memory_limit_mb as u64 * 1_000_000;
        // Wait for a measurement that reflects the last tab put to sleep.
        if limit > 0 && self.sample.total() > limit && self.last_limit_sleep.elapsed() > Duration::from_secs(6) {
            let oldest = (0..self.tabs.len()).filter(|i| can_sleep(*i, &self.tabs[*i])).min_by_key(|i| self.tabs[*i].last_used);
            if let Some(i) = oldest {
                self.sleep(i);
                self.last_limit_sleep = Instant::now();
            }
        }
    }

    pub fn save(&mut self) {
        let mut current = 0;
        let mut saved = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            if !tab.private && !tab.url.is_empty() {
                if i <= self.current {
                    current = saved.len();
                }
                saved.push(tab.saved());
            }
        }
        let kept = self.store.save_tabs(&saved, current).and_then(|_| self.store.flush());
        self.keep(kept);
        self.unsaved = false;
        self.saved_at = Instant::now();
    }

    /// Runs what the person asked for, then makes the live pages match.
    pub fn settle(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        for what in std::mem::take(&mut self.todo) {
            self.run(what, ctx);
            ctx.request_repaint();
        }
        if self.clear_data {
            self.clear_data = false;
            self.clear_full_data(frame);
        }
        if self.area.width() < 1.0 {
            return;
        }
        for action in self.addons.take_actions() {
            self.run_addon(action, frame);
            ctx.request_repaint();
        }
        self.addons.place(frame, &mut self.context, self.popup_area.take(), ctx.pixels_per_point());
        if std::mem::take(&mut self.take_keyboard) {
            if let Some(view) = self.tab().full() {
                full::focus_window(frame, view);
            }
        }
        let scale = ctx.pixels_per_point();
        let covered = self.sheet.is_some();
        for i in 0..self.tabs.len() {
            let front = i == self.current && !covered && self.tabs[i].error.is_none();
            if front && !self.tabs[i].is_awake() && !self.tabs[i].url.is_empty() {
                self.wake(i, scale, ctx, frame);
            }
            self.follow_rules(i);
            let area = self.area;
            let tab = &mut self.tabs[i];
            match &mut tab.view {
                View::Full { view, shown, bounds, .. } => {
                    let place = full::rect(area.translate(egui::vec2(0.0, self.push)), scale);
                    if front && place != *bounds {
                        let _ = view.set_bounds(place);
                        *bounds = place;
                    }
                    if front != *shown {
                        let _ = view.set_visible(front);
                        *shown = front;
                        if front && self.address.editing.is_none() && !self.address.focus {
                            let _ = view.focus();
                        } else if !front {
                            full::focus_window(frame, view);
                        }
                    }
                }
                View::Fast { page, visible, size, .. } => {
                    let Some(fast) = &self.fast else { continue };
                    let wanted = fast_size(area, scale, tab.zoom);
                    if front && *size != wanted {
                        fast.engine.resize(*page, wanted.0, wanted.1, wanted.2);
                        *size = wanted;
                    }
                    if front != *visible {
                        fast.engine.set_visible(*page, front);
                        *visible = front;
                        if !front {
                            tab.picture = None;
                        }
                    }
                }
                View::None => {}
            }
        }
        let count = self.tabs.iter().filter(|t| t.full().is_some()).count();
        full::OPEN_VIEWS.store(count + self.addons.views(), Ordering::Relaxed);
    }

    fn wake(&mut self, index: usize, scale: f32, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.tabs[index].engine == EngineKind::Fast && !self.start_fast(ctx) {
            self.tabs[index].engine = EngineKind::Full;
        }
        let tab = &mut self.tabs[index];
        tab.loading = true;
        if tab.trail.can(0) {
            tab.trail.fresh_view();
        } else {
            tab.trail = Trail::default();
            tab.trail.load(&tab.url);
        }
        if tab.engine == EngineKind::Fast {
            let fast = self.fast.as_ref().expect("started");
            let size = fast_size(self.area, scale, tab.zoom);
            let page = fast.engine.open(self.addons.setup(tab.id, &tab.url, tab.private, size));
            self.addons.opened_fast(tab.id, fast.engine.remote(), page);
            tab.view = View::Fast { page, visible: true, size, scripts_age: self.addons.scripts_age };
            tab.rules = Some((self.addons.rules_age, site_of(&tab.url).unwrap_or_default()));
            return;
        }
        let bounds = full::rect(self.area, scale);
        let carried = std::mem::take(&mut tab.carried);
        let own = self.addons.owner(&tab.url);
        let setup = full::Setup {
            tab: tab.id,
            url: &tab.url,
            private: tab.private,
            bounds,
            scroll: tab.scroll,
            downloads: &self.downloads,
            addons: &self.addons,
            own: own.clone(),
            cookies: &carried,
        };
        match full::open(frame, &mut self.context, &self.events, setup) {
            Ok(view) => {
                if tab.zoom != 1.0 {
                    let _ = view.zoom(tab.zoom);
                }
                let _ = view.focus();
                tab.view = View::Full { view, shown: true, bounds, own, scripts_age: self.addons.scripts_age };
                tab.rules = Some((self.addons.rules_age, site_of(&tab.url).unwrap_or_default()));
            }
            Err(e) => {
                tab.loading = false;
                tab.error = Some(format!("The system's web engine didn't start: {e}"));
            }
        }
    }

    fn start_fast(&mut self, ctx: &egui::Context) -> bool {
        if self.fast.is_some() {
            return true;
        }
        let Some(program) = &self.program else { return false };
        match Fast::start(program, self.fast_profile(), self.downloads.clone(), &self.meter, ctx) {
            Ok(fast) => self.fast = Some(fast),
            Err(e) => {
                self.program = None;
                self.say(format!("Fast mode didn't start: {e}"));
            }
        }
        self.fast.is_some()
    }

    fn clear_full_data(&mut self, frame: &eframe::Frame) {
        if let Some(view) = self.tabs.iter().filter(|t| !t.private).find_map(Tab::full) {
            let _ = view.clear_all_browsing_data();
            return;
        }
        let bounds = full::rect(Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(1.0)), 1.0);
        let setup = full::Setup { tab: 0, url: "about:blank", private: false, bounds, scroll: 0.0, downloads: &self.downloads, addons: &self.addons, own: None, cookies: &[] };
        if let Ok(view) = full::open(frame, &mut self.context, &self.events, setup) {
            let _ = view.set_visible(false);
            let _ = view.clear_all_browsing_data();
        }
    }

    /// Lets go of every page before the window goes away.
    pub fn quit(&mut self) {
        self.save();
        for tab in &mut self.tabs {
            tab.view = View::None;
        }
        self.addons.quit();
        self.stop_fast();
    }
}

/// Viewport in CSS pixels, and device pixels for each of them.
fn fast_size(area: Rect, scale: f32, zoom: f64) -> (u32, u32, f64) {
    let css = |v: f32| ((v as f64 / zoom).round() as u32).max(1);
    (css(area.width()), css(area.height()), scale as f64 * zoom)
}

fn is_addon(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xpi") || e.eq_ignore_ascii_case("crx"))
}

pub fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
}
