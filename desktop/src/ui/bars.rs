//! The rail with the tabs, the toolbar with the address bar, and the menu.

use super::{badge, focus_ring, icon_button, icon_button_at, line, megabytes, RADIUS};
use crate::{
    app::{App, Choice, Do, Sheet},
    shortcuts::Action,
    theme::{self, bold, icon},
};
use bloodkite_core::{display_host, resolve, EngineKind};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, FontId, Key, Layout, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role,
};

impl App {
    pub(super) fn draw_rail(&mut self, ui: &mut Ui) {
        let c = self.colors;
        ui.horizontal(|ui| {
            if icon_button(ui, icon::rail(), 40.0, "Hide the tab list", c.text, true).clicked() {
                self.rail = false;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::plus(), 40.0, "New tab", c.text, true).clicked() {
                    self.todo.push(Do::Shortcut(Action::NewTab));
                }
                if icon_button(ui, icon::private(), 40.0, "New private tab", c.text, true).clicked() {
                    self.todo.push(Do::Shortcut(Action::NewPrivateTab));
                }
            });
        });
        ui.add_space(4.0);
        let list = ui.available_height() - 64.0;
        egui::ScrollArea::vertical().max_height(list).min_scrolled_height(list).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in 0..self.tabs.len() {
                self.draw_tab_row(ui, i);
            }
        });
        self.draw_memory_bar(ui);
    }

    fn draw_tab_row(&mut self, ui: &mut Ui, i: usize) {
        let c = self.colors;
        let tab = &self.tabs[i];
        let current = i == self.current;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
        let name = tab.name();
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, current, &name));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let over = response.hovered() || ui.rect_contains_pointer(rect);
        if current {
            ui.painter().rect_filled(rect, RADIUS, c.surface);
        } else if over {
            ui.painter().rect_filled(rect, RADIUS, c.line.gamma_multiply(0.5));
        }
        focus_ring(ui, rect, &response, c.accent);
        let mark = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(24.0));
        if tab.loading && current {
            egui::Spinner::new().size(20.0).color(c.accent).paint_at(ui, mark.shrink(2.0));
        } else {
            badge(ui, mark, tab, current, &c);
        }
        let left = mark.right() + 10.0;
        let mut right = rect.right() - 10.0;
        if over {
            let close = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), Vec2::splat(32.0));
            if icon_button_at(ui, close, response.id.with("close"), icon::close(), "Close tab", c.text).clicked() {
                self.todo.push(Do::Close(tab.id));
            }
            right = close.left() - 4.0;
        } else if tab.is_asleep() {
            let moon = Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
            theme::image(icon::moon(), 16.0, c.quiet).paint_at(ui, moon);
            right = moon.left() - 6.0;
        } else if let Some((bytes, _)) = self.memory_of(tab) {
            let size = ui.painter().text(
                pos2(right, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                format!("{:.0}", bytes as f64 / 1e6),
                FontId::proportional(14.0),
                c.quiet,
            );
            right = size.left() - 8.0;
        }
        let font = if current { bold(15.0) } else { FontId::proportional(15.0) };
        let ink = if tab.is_asleep() { c.quiet } else { c.text };
        line(ui.painter(), pos2(left, rect.center().y), right - left, &name, font, ink);
        if response.clicked() {
            self.todo.push(Do::Select(tab.id));
        }
        if response.middle_clicked() {
            self.todo.push(Do::Close(tab.id));
        }
    }

    fn draw_memory_bar(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        let asleep = self.tabs.iter().filter(|t| t.is_asleep()).count();
        let awake = self.tabs.iter().filter(|t| t.is_awake()).count();
        let text = format!("{awake} awake, {asleep} asleep");
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Tabs and memory. {text}")));
        if response.hovered() {
            ui.painter().rect_filled(rect, RADIUS, c.line.gamma_multiply(0.5));
        }
        focus_ring(ui, rect, &response, c.accent);
        let inner = rect.shrink2(vec2(10.0, 8.0));
        let bar = Rect::from_min_size(inner.min + vec2(0.0, 2.0), vec2(inner.width(), 12.0));
        let round = CornerRadius::same(6);
        ui.painter().rect_filled(bar, round, c.line);
        let total = self.sample.total().max(1);
        // The bar's full length is the limit, or the total when there is none.
        let limit = (self.store.settings.memory_limit_mb as u64 * 1_000_000).max(total);
        let mut x = bar.left();
        let mut parts: Vec<u64> = self.tabs.iter().filter_map(|t| self.memory_of(t)).map(|(b, _)| b).collect();
        parts.sort_by(|a, b| b.cmp(a));
        let rest = total.saturating_sub(parts.iter().sum());
        parts.push(rest);
        let last = parts.len() - 1;
        for (i, bytes) in parts.into_iter().enumerate() {
            let width = bar.width() * bytes as f32 / limit as f32;
            let color = if i == last { c.quiet } else { c.segment(i.min(3)) };
            let part = Rect::from_min_size(pos2(x, bar.top()), vec2((width - 1.5).max(1.0), bar.height()));
            ui.painter().with_clip_rect(bar).rect_filled(part, CornerRadius::same(2), color);
            x += width;
        }
        let y = inner.bottom() - 8.0;
        line(ui.painter(), pos2(inner.left(), y), inner.width() - 60.0, &text, FontId::proportional(14.0), c.quiet);
        ui.painter().text(pos2(inner.right(), y), egui::Align2::RIGHT_CENTER, megabytes(total), bold(14.0), c.text);
        if response.on_hover_text("Tabs and memory").clicked() {
            self.todo.push(Do::Show(Sheet::Tabs));
        }
    }

    pub(super) fn draw_toolbar(&mut self, ui: &mut Ui) {
        let c = self.colors;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !self.rail {
                if icon_button(ui, icon::rail(), 40.0, "Show the tab list", c.text, true).clicked() {
                    self.rail = true;
                }
                if icon_button(ui, icon::plus(), 40.0, "New tab", c.text, true).clicked() {
                    self.todo.push(Do::Shortcut(Action::NewTab));
                }
            }
            let (back, forward, page, loading) = {
                let t = self.tab();
                (t.trail.can(-1), t.trail.can(1), !t.url.is_empty(), t.loading)
            };
            if icon_button(ui, icon::back(), 40.0, "Back", c.text, back).clicked() {
                self.todo.push(Do::Shortcut(Action::Back));
            }
            if icon_button(ui, icon::forward(), 40.0, "Forward", c.text, forward).clicked() {
                self.todo.push(Do::Shortcut(Action::Forward));
            }
            if loading {
                if icon_button(ui, icon::close(), 40.0, "Stop loading", c.text, true).clicked() {
                    self.todo.push(Do::StopLoading);
                }
            } else if icon_button(ui, icon::reload(), 40.0, "Reload", c.text, page).clicked() {
                self.todo.push(Do::Shortcut(Action::Reload));
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(ui, icon::more(), 40.0, "Menu", c.text, true).clicked() {
                    self.menu = !self.menu;
                    self.addon_menu = false;
                    self.addons.close_popup();
                }
                if icon_button(ui, icon::download(), 40.0, "Downloads", c.text, true).clicked() {
                    self.todo.push(Do::Show(Sheet::Downloads));
                }
                self.draw_addon_buttons(ui);
                let (reads, reading) = (self.tab().full().is_some() && self.tab().url.starts_with("http"), self.tab().reader);
                let name = if reading { "Leave reader view" } else { "Reader view" };
                if icon_button(ui, icon::reader(), 40.0, name, if reading { c.accent } else { c.text }, reads).clicked() {
                    self.todo.push(Do::Shortcut(Action::Reader));
                }
                let marked = page && self.store.is_bookmarked(&self.tab().url);
                let (source, name) = if marked { (icon::bookmarked(), "Remove bookmark") } else { (icon::bookmark(), "Bookmark this page") };
                if icon_button(ui, source, 40.0, name, if marked { c.accent } else { c.text }, page).clicked() {
                    self.todo.push(Do::Shortcut(Action::Bookmark));
                }
                ui.add_space(4.0);
                self.draw_mode_button(ui);
                ui.add_space(4.0);
                self.draw_address(ui);
            });
        });
    }

    fn draw_mode_button(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let tab = self.tab();
        let full = tab.engine == EngineKind::Full;
        let page = !tab.url.is_empty();
        let can = self.fast_available() && page;
        let (rect, response) = ui.allocate_exact_size(vec2(84.0, 40.0), if can { Sense::click() } else { Sense::hover() });
        let word = if full { "Full" } else { "Fast" };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, can, format!("{word} mode")));
        let ink = if can { c.text } else { c.quiet };
        if !page {
            return;
        }
        let (fill, edge) = if full { (Color32::TRANSPARENT, c.line) } else { (c.selected, c.accent) };
        let fill = if can && response.hovered() { c.line } else { fill };
        ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
        focus_ring(ui, rect, &response, c.accent);
        let mark = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(18.0));
        theme::image(if full { icon::globe() } else { icon::gauge() }, 18.0, ink).paint_at(ui, mark);
        line(ui.painter(), pos2(mark.right() + 7.0, rect.center().y), 44.0, word, bold(15.0), ink);
        let blocked = tab.blocked;
        let hint = if !self.fast_available() {
            "This page uses the system's web engine. Fast mode isn't available on this computer yet.".to_string()
        } else if full {
            "This page uses the system's web engine. Click to use fast mode on this site: less memory, no video.".to_string()
        } else {
            format!("Fast mode: less memory, no video. {blocked} ads and trackers blocked here. Click to use full mode on this site.")
        };
        if response.on_hover_text(hint).clicked() {
            self.todo.push(Do::Shortcut(Action::ToggleMode));
        }
    }

    fn draw_address(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
        let home = self.at_home();
        if home && response.clicked() {
            self.address.focus = true;
        }
        let start = !home && (response.clicked() || self.address.focus);
        if self.address.editing.is_none() && start {
            self.address.editing = Some(self.tab().url.clone());
            self.address.focus = true;
            self.address.choices.clear();
            self.address.picked = None;
        }
        let editing = self.address.editing.is_some() && !home;
        ui.painter().rect_filled(rect, RADIUS, c.surface);
        if editing {
            ui.painter().rect_stroke(rect, RADIUS, Stroke::new(2.0, c.accent), StrokeKind::Inside);
        }
        let url = self.tab().url.clone();
        let mark = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0));
        let host = display_host(&url).0;
        let local = host == "localhost" || host.starts_with("localhost:") || host.starts_with("127.0.0.1");
        let insecure = url.starts_with("http://") && !local;
        let source = match () {
            _ if editing || url.is_empty() => icon::search(),
            _ if insecure => icon::unlocked(),
            _ if url.starts_with("https://") => icon::lock(),
            _ => icon::info(),
        };
        theme::image(source, 16.0, if insecure && !editing { c.accent } else { c.quiet }).paint_at(ui, mark);
        let mut left = mark.right() + 10.0;
        if editing {
            let field = Rect::from_min_max(pos2(left, rect.top()), rect.right_bottom() - vec2(12.0, 0.0));
            self.edit_address(ui, field);
            return;
        }
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("Address bar. {url}")));
        focus_ring(ui, rect, &response, c.accent);
        let y = rect.center().y;
        let room = |left: f32| rect.right() - 12.0 - left;
        if url.is_empty() {
            line(ui.painter(), pos2(left, y), room(left), "Search or type an address", FontId::proportional(16.0), c.quiet);
        } else {
            if insecure {
                left += line(ui.painter(), pos2(left, y), room(left), "Not secure", FontId::proportional(14.0), c.accent) + 10.0;
            }
            let (host, rest) = display_host(&url);
            left += line(ui.painter(), pos2(left, y), room(left), &host, bold(16.0), c.text);
            line(ui.painter(), pos2(left, y), room(left), &rest, FontId::proportional(16.0), c.quiet);
        }
        response.on_hover_cursor(egui::CursorIcon::Text);
    }

    pub(super) fn edit_address(&mut self, ui: &mut Ui, field: Rect) {
        let c = self.colors;
        let mut text = self.address.editing.clone().unwrap_or_default();
        let id = egui::Id::unique("address");
        // Taken before the field sees them.
        let (down, up, escape) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        let edit = egui::TextEdit::singleline(&mut text)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(16.0))
            .text_color(c.text)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text("Search or type an address")
            .margin(egui::Margin::ZERO);
        let response = ui.put(field, edit);
        if self.address.focus {
            self.address.focus = false;
            self.focus_window();
            response.request_focus();
            select_all(ui, id, &text);
        }
        if response.changed() {
            self.address.picked = None;
            self.address.choices = self.choices(&text);
        }
        let count = self.address.choices.len();
        if count > 0 && (down || up) {
            let at = self.address.picked;
            self.address.picked = match (at, down) {
                (None, true) => Some(0),
                (None, false) => Some(count - 1),
                (Some(i), true) => Some((i + 1) % count),
                (Some(i), false) => i.checked_sub(1),
            };
        }
        self.address.editing = Some(text.clone());
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if enter {
            let new_tab = ui.input(|i| i.modifiers.shift || i.modifiers.alt);
            let picked = self.address.picked.filter(|i| *i < count);
            match picked {
                Some(i) => self.choose(i, new_tab),
                None => {
                    if let Some(url) = resolve(&text, self.store.settings.search) {
                        self.visit(url, new_tab);
                    }
                }
            }
        } else if escape {
            self.address = Default::default();
            self.focus_page();
        } else if response.lost_focus() && !self.pointer_over_choices(ui) {
            if self.at_home() {
                self.address.choices.clear();
            } else {
                self.address = Default::default();
            }
        }
    }

    pub(super) fn visit(&mut self, url: String, new_tab: bool) {
        self.address = Default::default();
        self.todo.push(if new_tab { Do::Open { url, private: self.tab().private, behind: false } } else { Do::Go(url) });
    }

    pub(super) fn choices(&self, text: &str) -> Vec<Choice> {
        let text = text.trim();
        if text.is_empty() {
            return Vec::new();
        }
        let lower = text.to_lowercase();
        let mut list: Vec<Choice> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != self.current && !t.url.is_empty() && !t.private)
            .filter(|(_, t)| t.title.to_lowercase().contains(&lower) || t.url.to_lowercase().contains(&lower))
            .take(2)
            .map(|(_, t)| Choice::Tab(t.id, t.name()))
            .collect();
        list.extend(self.store.suggest(text, 5).into_iter().map(Choice::Page));
        list.push(Choice::Search(text.into()));
        list
    }

    pub(super) fn choose(&mut self, i: usize, new_tab: bool) {
        match &self.address.choices[i] {
            Choice::Tab(id, _) => {
                let id = *id;
                self.address = Default::default();
                self.todo.push(Do::Select(id));
            }
            Choice::Page(page) => self.visit(page.url.clone(), new_tab),
            Choice::Search(text) => self.visit(self.store.settings.search.search_url(text), new_tab),
        }
    }

    fn pointer_over_choices(&self, ui: &Ui) -> bool {
        !self.address.choices.is_empty() && ui.input(|i| i.pointer.interact_pos().is_some_and(|p| self.choices_at.contains(p)))
    }

    pub(super) fn draw_menu(&mut self, ui: &mut Ui) {
        let c = self.colors;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Menu").font(bold(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::close(), 40.0, "Close menu", c.text, true).clicked() {
                    self.menu = false;
                }
            });
        });
        let command = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        let page = !self.tab().url.is_empty();
        let rows = [
            (icon::private(), "New private tab", "Shift+N", Action::NewPrivateTab, true),
            (icon::history(), "Reopen closed tab", "Shift+T", Action::ReopenTab, true),
            (icon::search(), "Find in page", "F", Action::Find, page),
            (icon::bookmark(), "Bookmarks", "Shift+O", Action::Bookmarks, true),
            (icon::history(), "History", if cfg!(target_os = "macos") { "Y" } else { "H" }, Action::History, true),
            (icon::download(), "Downloads", if cfg!(target_os = "macos") { "Shift+J" } else { "J" }, Action::Downloads, true),
            (icon::addon(), "Extensions", "Shift+A", Action::Addons, true),
            (icon::settings(), "Settings", ",", Action::Settings, true),
        ];
        for (source, name, keys, action, enabled) in rows {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), if enabled { Sense::click() } else { Sense::hover() });
            response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
            let ink = if enabled { c.text } else { c.quiet.gamma_multiply(0.6) };
            if enabled && response.hovered() {
                ui.painter().rect_filled(rect, RADIUS, c.line.gamma_multiply(0.5));
            }
            focus_ring(ui, rect, &response, c.accent);
            let mark = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(20.0));
            theme::image(source, 20.0, ink).paint_at(ui, mark);
            line(ui.painter(), pos2(rect.left() + 46.0, rect.center().y), 140.0, name, FontId::proportional(15.0), ink);
            let keys = format!("{}{keys}", command.replace('⌘', "Cmd+"));
            ui.painter().text(pos2(rect.right() - 12.0, rect.center().y), egui::Align2::RIGHT_CENTER, keys, FontId::proportional(13.0), c.quiet);
            if response.clicked() {
                self.menu = false;
                self.todo.push(Do::Shortcut(action));
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label("Zoom");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui.add_enabled(page, egui::Button::new("+")).clicked() {
                    self.todo.push(Do::Shortcut(Action::ZoomIn));
                }
                if ui.add_enabled(page, egui::Button::new(format!("{:.0}%", self.tab().zoom * 100.0))).clicked() {
                    self.todo.push(Do::Shortcut(Action::ZoomReset));
                }
                if ui.add_enabled(page, egui::Button::new("-")).clicked() {
                    self.todo.push(Do::Shortcut(Action::ZoomOut));
                }
            });
        });
    }
}

fn select_all(ui: &Ui, id: egui::Id, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
    state.store(ui.ctx(), id);
}
