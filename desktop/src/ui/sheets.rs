//! Tabs and memory, bookmarks, history, downloads and settings.

use super::{badge, button, focus_ring, icon_button, icon_button_at, line, megabytes, RADIUS};
use crate::{
    app::{file_name, App, Do, Sheet},
    theme::{bold, icon, Palette},
};
use bloodkite_core::{now, site_of, DownloadState, EngineKind, SwitchReason, SearchEngine, Theme};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo, Role};
use std::path::Path;

impl App {
    pub(super) fn draw_sheet(&mut self, ui: &mut Ui, area: Rect) {
        let c = self.colors;
        let Some(sheet) = self.sheet else { return };
        egui::ScrollArea::vertical().id_salt(sheet as u8).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(32, 24)).show(ui, |ui| {
                ui.set_width((area.width() - 64.0).min(980.0));
                ui.horizontal(|ui| {
                    let title = match sheet {
                        Sheet::Tabs => format!("The browser is using {}", megabytes(self.sample.total())),
                        Sheet::Bookmarks => "Bookmarks".into(),
                        Sheet::History => "History".into(),
                        Sheet::Downloads => "Downloads".into(),
                        Sheet::Settings => "Settings".into(),
                        Sheet::Addons => "Extensions".into(),
                    };
                    ui.label(RichText::new(title).font(bold(34.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, icon::close(), 40.0, "Close", c.text, true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.todo.push(Do::HideSheet);
                        }
                    });
                });
                match sheet {
                    Sheet::Tabs => self.draw_tabs(ui),
                    Sheet::Bookmarks => self.draw_bookmarks(ui),
                    Sheet::History => self.draw_history(ui),
                    Sheet::Downloads => self.draw_downloads(ui),
                    Sheet::Settings => self.draw_settings(ui),
                    Sheet::Addons => self.draw_addons(ui),
                }
            });
        });
    }

    fn draw_tabs(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let mut awake: Vec<(usize, u64, bool)> = (0..self.tabs.len())
            .filter(|i| self.tabs[*i].is_awake())
            .map(|i| self.memory_of(&self.tabs[i]).map_or((i, 0, true), |(b, about)| (i, b, about)))
            .collect();
        awake.sort_by_key(|(_, bytes, _)| std::cmp::Reverse(*bytes));
        ui.label(RichText::new("The wider the tab, the more memory it uses.").size(16.0).color(c.quiet));
        let guessed = awake.iter().filter(|(_, b, about)| *about && *b > 0).count();
        if guessed > 1 {
            ui.label(RichText::new("Tabs in full mode share their memory, so each shows an equal part.").size(14.0).color(c.quiet));
        } else if cfg!(target_os = "macos") && self.tabs.iter().any(|t| t.full().is_some()) {
            ui.label(RichText::new("macOS doesn't tell apps what pages in full mode use, so they aren't counted.").size(14.0).color(c.quiet));
        }
        ui.add_space(12.0);
        if awake.len() > 1 && button(ui, "Sleep all but this one", false, &c).clicked() {
            self.todo.push(Do::SleepOthers);
        }
        ui.add_space(12.0);
        let widest = awake.first().map_or(1, |a| a.1).max(1) as f32;
        let full = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (n, (i, bytes, about)) in awake.iter().enumerate() {
                let tab = &self.tabs[*i];
                let width = (full * 0.62 * *bytes as f32 / widest).clamp(170.0, full);
                let (rect, response) = ui.allocate_exact_size(vec2(width, 200.0), Sense::click());
                let fill = c.segment(n.min(3));
                let ink = ink_on(fill, &c);
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, tab.name()));
                ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
                focus_ring(ui, rect, &response, c.text);
                let size = if *bytes == 0 { "Awake".into() } else { format!("{}{}", if *about { "about " } else { "" }, megabytes(*bytes)) };
                line(ui.painter(), rect.min + vec2(16.0, 30.0), width - 24.0, &size, bold(26.0), ink);
                line(ui.painter(), pos2(rect.left() + 16.0, rect.bottom() - 48.0), width - 24.0, &tab.name(), FontId::proportional(16.0), ink);
                let mode = if tab.engine == EngineKind::Fast { "Fast mode" } else { "Full mode" };
                line(ui.painter(), pos2(rect.left() + 16.0, rect.bottom() - 24.0), width - 24.0, mode, FontId::proportional(14.0), ink);
                let close = Rect::from_min_size(pos2(rect.right() - 46.0, rect.top() + 56.0), Vec2::splat(40.0));
                if icon_button_at(ui, close, response.id.with("close"), icon::close(), "Close tab", ink).clicked() {
                    self.todo.push(Do::Close(tab.id));
                }
                if *i != self.current {
                    let sleep = close.translate(vec2(-44.0, 0.0));
                    if icon_button_at(ui, sleep, response.id.with("sleep"), icon::moon(), "Put to sleep", ink).clicked() {
                        self.todo.push(Do::Sleep(tab.id));
                    }
                }
                if response.clicked() {
                    self.todo.push(Do::Select(tab.id));
                }
            }
        });
        let others = self.sample.total().saturating_sub(awake.iter().map(|a| a.1).sum());
        ui.add_space(8.0);
        ui.label(RichText::new(format!("The browser itself uses {}.", megabytes(others))).size(14.0).color(c.quiet));
        let asleep: Vec<usize> = (0..self.tabs.len()).filter(|i| self.tabs[*i].is_asleep()).collect();
        if asleep.is_empty() {
            return;
        }
        heading(ui, "Asleep, using almost no memory");
        for i in asleep {
            let tab = &self.tabs[i];
            let (id, name) = (tab.id, tab.name());
            let row = row(ui, &c, 52.0);
            badge(ui, Rect::from_center_size(pos2(row.left() + 14.0, row.center().y), Vec2::splat(28.0)), tab, false, &c);
            line(ui.painter(), pos2(row.left() + 42.0, row.center().y), row.width() - 200.0, &name, FontId::proportional(15.0), c.text);
            ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
                if icon_button(ui, icon::close(), 36.0, "Close tab", c.text, true).clicked() {
                    self.todo.push(Do::Close(id));
                }
                if button(ui, "Wake", false, &c).clicked() {
                    self.todo.push(Do::Select(id));
                }
            });
        }
    }

    fn draw_filter(&mut self, ui: &mut Ui, hint: &str) -> String {
        ui.add_space(12.0);
        let c = self.colors;
        egui::Frame::new().fill(c.frame).corner_radius(RADIUS).inner_margin(egui::Margin::symmetric(12, 4)).show(ui, |ui| {
            let edit = egui::TextEdit::singleline(&mut self.filter).frame(egui::Frame::NONE).hint_text(hint).desired_width(360.0);
            ui.add(edit.min_size(vec2(0.0, 32.0)).align(egui::Align2::LEFT_CENTER));
        });
        ui.add_space(8.0);
        self.filter.to_lowercase()
    }

    /// A row that opens a page. Returns whether its remove button was pressed.
    fn draw_link(&mut self, ui: &mut Ui, title: &str, url: &str, when: &str, remove: &str) -> bool {
        let c = self.colors;
        let row = row(ui, &c, 48.0);
        let response = ui.interact(row, ui.scope_id().with((url, when)), Sense::click());
        let name = if title.is_empty() { url } else { title };
        response.widget_info(|| WidgetInfo::labeled(Role::Link, true, name));
        if response.hovered() {
            ui.painter().rect_filled(row, RADIUS, c.frame);
        }
        focus_ring(ui, row, &response, c.accent);
        let y = row.center().y;
        let mut left = row.left() + 10.0;
        if !when.is_empty() {
            line(ui.painter(), pos2(left, y), 90.0, when, FontId::proportional(14.0), c.quiet);
            left += 104.0;
        }
        let right = row.right() - 52.0;
        let used = line(ui.painter(), pos2(left, y), (right - left) * 0.6, name, FontId::proportional(15.0), c.text);
        let site = site_of(url).unwrap_or_default();
        line(ui.painter(), pos2(left + used + 14.0, y), right - left - used - 14.0, &site, FontId::proportional(14.0), c.quiet);
        let close = Rect::from_center_size(pos2(row.right() - 24.0, y), Vec2::splat(36.0));
        let removed = icon_button_at(ui, close, response.id.with("remove"), icon::close(), remove, c.text).clicked();
        if response.middle_clicked() || (response.clicked() && ui.input(|i| i.modifiers.command)) {
            self.todo.push(Do::Open { url: url.into(), private: self.tab().private, behind: true });
        } else if response.clicked() {
            self.todo.push(if self.tab().url.is_empty() { Do::Go(url.into()) } else { Do::Open { url: url.into(), private: self.tab().private, behind: false } });
        }
        removed
    }

    fn draw_bookmarks(&mut self, ui: &mut Ui) {
        let c = self.colors;
        if self.store.bookmarks.is_empty() {
            return empty(ui, "Press the bookmark button next to the address bar to keep a page here.", &c);
        }
        let filter = self.draw_filter(ui, "Search bookmarks");
        let list: Vec<_> =
            self.store.bookmarks.iter().rev().filter(|b| b.title.to_lowercase().contains(&filter) || b.url.contains(&filter)).cloned().collect();
        for b in list {
            if self.draw_link(ui, &b.title, &b.url, "", "Remove bookmark") {
                if let Err(e) = self.store.toggle_bookmark(&b.url, &b.title) {
                    self.say(format!("Couldn't save: {e}"));
                }
            }
        }
    }

    fn draw_history(&mut self, ui: &mut Ui) {
        let c = self.colors;
        if self.store.history().next().is_none() {
            return empty(ui, "Pages you visit show up here. Private tabs never do.", &c);
        }
        let filter = self.draw_filter(ui, "Search history");
        let list: Vec<_> = self
            .store
            .history()
            .filter(|v| v.title.to_lowercase().contains(&filter) || v.url.to_lowercase().contains(&filter))
            .take(300)
            .cloned()
            .collect();
        for v in list {
            if self.draw_link(ui, &v.title, &v.url, &ago(v.at), "Remove from history") {
                self.store.remove_visit(&v.url);
            }
        }
        ui.add_space(16.0);
        if button(ui, "Clear all history", false, &c).clicked() {
            self.todo.push(Do::ClearHistory);
        }
    }

    fn draw_downloads(&mut self, ui: &mut Ui) {
        let c = self.colors;
        if self.store.downloads.is_empty() {
            return empty(ui, "Files you download show up here.", &c);
        }
        ui.add_space(12.0);
        let list: Vec<_> = self.store.downloads.iter().rev().cloned().collect();
        let mut remove = None;
        for d in &list {
            let row = row(ui, &c, 64.0);
            let left = row.left() + 10.0;
            let name = file_name(&d.path);
            line(ui.painter(), pos2(left, row.top() + 22.0), row.width() - 330.0, &name, bold(15.0), c.text);
            let site = site_of(&d.url).unwrap_or_default();
            let gone = d.state == DownloadState::Done && !d.path.exists();
            let state = match d.state {
                DownloadState::Running if d.total > 0 => format!("{} of {}", size(d.received), size(d.total)),
                DownloadState::Running => "Downloading".into(),
                DownloadState::Done if gone => "Moved or deleted".into(),
                DownloadState::Done => size(d.received),
                DownloadState::Failed => "Didn't finish".into(),
            };
            let text = format!("{state}, from {site}, {}", ago(d.at));
            line(ui.painter(), pos2(left, row.top() + 44.0), row.width() - 330.0, &text, FontId::proportional(14.0), c.quiet);
            if d.state == DownloadState::Running && d.total > 0 {
                let bar = Rect::from_min_size(pos2(left, row.bottom() - 5.0), vec2(row.width() - 340.0, 4.0));
                ui.painter().rect_filled(bar, 2.0, c.line);
                let done = bar.width() * (d.received as f32 / d.total as f32).min(1.0);
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(done, 4.0)), 2.0, c.accent);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
                ui.push_id(&d.id, |ui| match d.state {
                    DownloadState::Running => {
                        if self.fast.is_some() && !d.id.starts_with("full-") && button(ui, "Cancel", false, &c).clicked() {
                            self.fast.as_ref().expect("checked").engine.cancel_download(&d.id);
                        }
                    }
                    _ => {
                        if icon_button(ui, icon::close(), 36.0, "Remove from this list", c.text, true).clicked() {
                            remove = Some(d.id.clone());
                        }
                        if !gone && d.state == DownloadState::Done {
                            if button(ui, "Show in folder", false, &c).clicked() {
                                self.launch(&d.path, true);
                            }
                            if button(ui, "Open", false, &c).clicked() {
                                self.launch(&d.path, false);
                            }
                        }
                    }
                });
            });
        }
        if let Some(id) = remove {
            self.store.downloads.retain(|d| d.id != id);
            if let Err(e) = self.store.save_downloads() {
                self.say(format!("Couldn't save: {e}"));
            }
        }
    }

    /// Opens a file in the app the system has for it, or shows it in its folder.
    fn launch(&mut self, path: &Path, folder: bool) {
        use std::process::Command;
        let parent = path.parent().unwrap_or(path);
        let mut command;
        if cfg!(target_os = "macos") {
            command = Command::new("open");
            if folder {
                command.arg("-R");
            }
            command.arg(path);
        } else if cfg!(windows) {
            command = Command::new("explorer");
            command.arg(if folder { parent } else { path });
        } else {
            command = Command::new("xdg-open");
            command.arg(if folder { parent } else { path });
        }
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => self.say(format!("Couldn't open {}: {e}", file_name(path))),
        }
    }

    fn draw_settings(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let before = self.store.settings.clone();
        ui.set_max_width(720.0);

        heading(ui, "General");
        let s = &mut self.store.settings;
        setting(ui, &c, "Open the tabs from last time", "They stay asleep until you pick one.", |ui| toggle(ui, &mut s.restore_tabs, "Open the tabs from last time", &c));
        setting(ui, &c, "Search with", "Used when you type words into the address bar.", |ui| {
            egui::ComboBox::from_id_salt("search").selected_text(s.search.name()).show_ui(ui, |ui| {
                for engine in SearchEngine::ALL {
                    ui.selectable_value(&mut s.search, engine, engine.name());
                }
            });
        });

        heading(ui, "Appearance");
        setting(ui, &c, "Theme", "Private tabs are always blue.", |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (theme, name) in [(Theme::Dark, "Dark"), (Theme::Light, "Light"), (Theme::System, "Same as system")] {
                ui.selectable_value(&mut s.theme, theme, name);
            }
        });

        heading(ui, "Memory and speed");
        setting(ui, &c, "Put unused tabs to sleep", "A sleeping tab reloads when you come back to it.", |ui| {
            let name = |m: u32| if m == 0 { "Never".to_string() } else { format!("After {m} minutes") };
            egui::ComboBox::from_id_salt("sleep").selected_text(name(s.sleep_after_minutes)).show_ui(ui, |ui| {
                for minutes in [5, 10, 30, 60, 0] {
                    ui.selectable_value(&mut s.sleep_after_minutes, minutes, name(minutes));
                }
            });
        });
        setting(ui, &c, "Memory limit", "Past this, the tab you used longest ago goes to sleep.", |ui| {
            let name = |m: u32| if m == 0 { "No limit".to_string() } else { format!("{m} MB") };
            egui::ComboBox::from_id_salt("limit").selected_text(name(s.memory_limit_mb)).show_ui(ui, |ui| {
                for limit in [500, 1000, 2000, 4000, 0] {
                    ui.selectable_value(&mut s.memory_limit_mb, limit, name(limit));
                }
            });
        });

        heading(ui, "Privacy");
        setting(ui, &c, "Keep history", "Turn this off to stop adding pages.", |ui| toggle(ui, &mut s.keep_history, "Keep history", &c));
        let mut ask = [false; 2];
        setting(ui, &c, "Clear history", "Removes every page from history and suggestions.", |ui| ask[0] = button(ui, "Clear", false, &c).clicked());
        setting(ui, &c, "Clear cookies and site data", "Signs you out of sites, in both modes.", |ui| ask[1] = button(ui, "Clear cookies", false, &c).clicked());

        if let Some(blocker) = self.addons.list.iter().find(|a| a.id == crate::addons::AD_BLOCKER) {
            let (uuid, mut on) = (blocker.uuid.clone(), blocker.enabled);
            setting(ui, &c, "Block ads and trackers", "This is our Ad blocker extension. Its button turns it off for single sites.", |ui| {
                toggle(ui, &mut on, "Block ads and trackers", &c);
            });
            if on != blocker.enabled {
                self.addons.with(|h| h.enable(&uuid, on));
            }
        }

        heading(ui, "Fast and full mode");
        let available = self.program.is_some();
        let s = &mut self.store.settings;
        if available {
            ui.label(
                RichText::new(
                    "Pages open in fast mode, with the small and new Blood engine. A page that asks for a password, plays \
                     video or is too demanding moves to full mode by itself, which uses the web engine of your system.",
                )
                .size(14.0)
                .color(c.quiet),
            );
            setting(ui, &c, "Open sites in fast mode", "You can change it per site with the button next to the address bar.", |ui| {
                let mut on = s.default_engine == EngineKind::Fast;
                toggle(ui, &mut on, "Open sites in fast mode", &c);
                s.default_engine = if on { EngineKind::Fast } else { EngineKind::Full };
            });
            let chosen = |e| if e == EngineKind::Fast { "Always opens in fast mode" } else { "Always opens in full mode" };
            let mut sites: Vec<_> = self.store.sites().iter().map(|(s, e)| (s.clone(), chosen(*e))).collect();
            let learned = |r| if r == SwitchReason::Password { "Opens in full mode, because you may be signed in there" } else { "Opens in full mode for now, because fast mode couldn't handle it" };
            sites.extend(self.store.learned().map(|(s, r)| (s.clone(), learned(r))));
            for (site, mode) in sites {
                let mut forget = false;
                setting(ui, &c, &site, mode, |ui| forget = icon_button(ui, icon::close(), 36.0, "Forget this", c.text, true).clicked());
                if forget {
                    if let Err(e) = self.store.forget_engine(&site) {
                        self.say(format!("Couldn't save: {e}"));
                    }
                }
            }
        } else {
            let text = if cfg!(windows) {
                "Fast mode isn't available on Windows yet. Every page uses the system's web engine."
            } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
                "Fast mode needs a Mac with Apple silicon. Every page uses the system's web engine."
            } else {
                "The fast engine isn't next to this app, so every page uses the system's web engine."
            };
            ui.label(RichText::new(text).size(14.0).color(c.quiet));
        }

        heading(ui, "About");
        ui.label(format!("Bloodkite {}, a prototype. Fast mode is Blood Browser by Context.dev.", env!("CARGO_PKG_VERSION")));
        ui.add_space(24.0);

        if ask[0] {
            self.todo.push(Do::ClearHistory);
        }
        if ask[1] {
            self.todo.push(Do::ClearSiteData);
        }
        if self.store.settings != before {
            self.todo.push(Do::SaveSettings);
        }
    }
}

fn ink_on(fill: Color32, c: &Palette) -> Color32 {
    let light = |x: Color32| 0.3 * x.r() as f32 + 0.59 * x.g() as f32 + 0.11 * x.b() as f32;
    let (a, b) = (c.text, c.on_accent);
    if (light(a) - light(fill)).abs() > (light(b) - light(fill)).abs() { a } else { b }
}

pub(super) fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(24.0);
    ui.label(RichText::new(text).font(bold(17.0)));
    ui.add_space(4.0);
}

pub(super) fn empty(ui: &mut Ui, text: &str, c: &Palette) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).size(16.0).color(c.quiet));
}

/// Space for a list row, with a line above it.
pub(super) fn row(ui: &mut Ui, c: &Palette, height: f32) -> Rect {
    ui.spacing_mut().item_spacing.y = 0.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.line));
    rect
}

pub(super) fn setting(ui: &mut Ui, c: &Palette, name: &str, more: &str, control: impl FnOnce(&mut Ui)) {
    let row = row(ui, c, 64.0);
    line(ui.painter(), pos2(row.left(), row.top() + 22.0), row.width() - 300.0, name, FontId::proportional(16.0), c.text);
    line(ui.painter(), pos2(row.left(), row.top() + 44.0), row.width() - 230.0, more, FontId::proportional(14.0), c.quiet);
    ui.scope_builder(egui::UiBuilder::new().id_salt(name).max_rect(row).layout(Layout::right_to_left(Align::Center)), control);
}

pub(super) fn toggle(ui: &mut Ui, on: &mut bool, name: &str, c: &Palette) {
    let (rect, response) = ui.allocate_exact_size(vec2(52.0, 30.0), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, name));
    let round = CornerRadius::same(15);
    let (fill, edge, knob) = if *on { (c.accent, c.accent, c.on_accent) } else { (Color32::TRANSPARENT, c.quiet, c.quiet) };
    ui.painter().rect(rect, round, fill, Stroke::new(2.0, edge), egui::StrokeKind::Inside);
    let x = if *on { rect.right() - 15.0 } else { rect.left() + 15.0 };
    ui.painter().circle_filled(pos2(x, rect.center().y), 10.0, knob);
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), CornerRadius::same(18), Stroke::new(2.0, c.accent), egui::StrokeKind::Outside);
    }
}

fn ago(at: u64) -> String {
    let seconds = now().saturating_sub(at);
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        86400..172800 => "yesterday".into(),
        _ => format!("{} days ago", seconds / 86400),
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{} kB", bytes / 1000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}
