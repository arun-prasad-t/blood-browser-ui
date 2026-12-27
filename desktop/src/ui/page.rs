//! The page area: fast-mode pictures, the space full-mode views cover, and everything around them.

use super::{button, focus_ring, icon_button, line, RADIUS};
use crate::{
    app::{App, Choice, Do},
    fast,
    tab::{Notice, View},
    theme::{self, bold, icon},
};
use blood_engine::DialogKind;
use browser_core::{resolve, site_of, EngineKind};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Event, EventFilter, FontId, Frame, Key, Layout, Margin, Panel, PointerButton, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role,
};

const CHOICE_HEIGHT: f32 = 44.0;

impl App {
    pub(super) fn draw_center(&mut self, ui: &mut Ui) {
        let c = self.colors;
        if self.menu {
            let frame = Frame::new().fill(c.frame).inner_margin(Margin { left: 8, right: 0, top: 0, bottom: 0 });
            Panel::right("menu").exact_size(290.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| self.draw_menu(ui));
        }
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, RADIUS, c.surface);
        if self.sheet.is_none() {
            self.draw_notices(ui);
            if self.tab().find.open {
                let frame = Frame::new().fill(c.surface).corner_radius(RADIUS).inner_margin(Margin::symmetric(12, 4));
                Panel::top("find").exact_size(52.0).show_separator_line(true).frame(frame).show(ui, |ui| self.draw_find(ui));
            }
        }
        let area = ui.available_rect_before_wrap();
        self.area = area;
        self.push = if self.address.editing.is_some() { self.address.choices.len() as f32 * CHOICE_HEIGHT } else { 0.0 };
        if self.push > 0.0 {
            self.push += 16.0;
        }
        if self.sheet.is_some() {
            self.draw_sheet(ui, area);
        } else if self.tab().error.is_some() {
            self.draw_error(ui, area);
        } else if self.tab().url.is_empty() {
            self.draw_home(ui, area);
        } else if matches!(self.tab().view, View::Fast { .. }) {
            self.draw_fast(ui, area);
        }
        if self.push > 0.0 {
            self.draw_choices(ui, area);
        }
    }

    // Suggestions

    fn draw_choices(&mut self, ui: &mut Ui, area: Rect) {
        let c = self.colors;
        // In its own layer, over the page's picture. Full-mode views are moved down instead.
        egui::Area::new(egui::Id::unique("choices")).fixed_pos(area.min).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
            let rect = Rect::from_min_size(area.min, vec2(area.width(), self.push));
            ui.set_min_size(rect.size());
            ui.painter().rect_filled(rect, RADIUS, c.surface);
            ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, c.line));
            let mut chosen = None;
            for (i, choice) in self.address.choices.iter().enumerate() {
                let row = Rect::from_min_size(rect.min + vec2(8.0, 8.0 + i as f32 * CHOICE_HEIGHT), vec2(rect.width() - 16.0, CHOICE_HEIGHT));
                let response = ui.interact(row, ui.scope_id().with(i), Sense::click());
                let (source, main, side) = match choice {
                    Choice::Tab(_, name) => (icon::tabs(), name.clone(), "Switch to tab".to_string()),
                    Choice::Page(p) => {
                        let name = if p.title.is_empty() { p.url.clone() } else { p.title.clone() };
                        (if p.bookmarked { icon::bookmarked() } else { icon::history() }, name, p.url.clone())
                    }
                    Choice::Search(text) => (icon::search(), text.clone(), format!("Search {}", self.store.settings.search.name())),
                };
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{main}, {side}")));
                if self.address.picked == Some(i) {
                    ui.painter().rect_filled(row, RADIUS, c.selected);
                } else if response.hovered() {
                    ui.painter().rect_filled(row, RADIUS, c.frame);
                }
                let y = row.center().y;
                let mark = Rect::from_center_size(pos2(row.left() + 22.0, y), Vec2::splat(18.0));
                theme::image(source, 18.0, c.quiet).paint_at(ui, mark);
                let left = mark.right() + 12.0;
                let used = line(ui.painter(), pos2(left, y), (row.right() - left) * 0.6, &main, FontId::proportional(16.0), c.text);
                let left = left + used + 14.0;
                line(ui.painter(), pos2(left, y), row.right() - 12.0 - left, &side, FontId::proportional(14.0), c.quiet);
                // On press, since the address bar closes when it loses the keyboard.
                if response.is_pointer_button_down_on() || response.clicked() {
                    chosen = Some(i);
                }
            }
            if let Some(i) = chosen {
                self.choose(i, ui.input(|i| i.modifiers.command));
            }
        });
    }

    // New tab

    fn draw_home(&mut self, ui: &mut Ui, area: Rect) {
        let c = self.colors;
        let private = self.tab().private;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = (area.width() - 48.0).clamp(200.0, 720.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(width);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add_space((area.height() * 0.12).min(110.0));
                    let title = if private { "This tab forgets everything when you close it" } else { "Where to?" };
                    ui.label(RichText::new(title).font(bold(if private { 30.0 } else { 40.0 })));
                    ui.add_space(12.0);
                    self.draw_home_field(ui, width);
                    if private {
                        ui.add_space(24.0);
                        for text in [
                            "Pages you visit here aren't kept in history or suggestions.",
                            "Cookies and sign-ins are gone once your private tabs are closed.",
                            "Files you download stay on this computer, and sites and your network can still see you.",
                        ] {
                            ui.add_space(8.0);
                            ui.label(RichText::new(text).size(16.0).color(c.quiet));
                        }
                        return;
                    }
                    self.draw_pins(ui, width);
                    self.draw_sleeping(ui);
                    ui.add_space(24.0);
                });
            });
        });
    }

    fn draw_home_field(&mut self, ui: &mut Ui, width: f32) {
        let c = self.colors;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 60.0), Sense::hover());
        ui.painter().rect(rect, CornerRadius::same(14), c.frame, Stroke::new(1.0, c.line), StrokeKind::Inside);
        let mark = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), Vec2::splat(20.0));
        theme::image(icon::search(), 20.0, c.quiet).paint_at(ui, mark);
        let field = Rect::from_min_max(pos2(mark.right() + 14.0, rect.top()), rect.right_bottom() - vec2(16.0, 0.0));
        let edit = egui::TextEdit::singleline(&mut self.home_text)
            .id(egui::Id::unique("home"))
            .frame(Frame::NONE)
            .font(FontId::proportional(18.0))
            .align(egui::Align2::LEFT_CENTER)
            .hint_text("Search or type an address");
        let response = ui.put(field, edit);
        if self.address.focus && self.address.editing.is_none() {
            self.address.focus = false;
            response.request_focus();
        }
        if response.has_focus() {
            ui.painter().rect_stroke(rect, CornerRadius::same(14), Stroke::new(2.0, c.accent), StrokeKind::Inside);
        }
        if response.changed() && !self.home_text.is_empty() {
            // Suggestions live under the address bar, so typing moves there.
            let text = std::mem::take(&mut self.home_text);
            self.address.choices = self.choices(&text);
            self.address.editing = Some(text);
            self.address.focus_at_end = true;
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            if let Some(url) = resolve(&self.home_text, self.store.settings.search) {
                self.visit(url, false);
            }
        }
    }

    fn draw_pins(&mut self, ui: &mut Ui, width: f32) {
        let c = self.colors;
        if self.store.bookmarks.is_empty() {
            return;
        }
        ui.add_space(32.0);
        ui.label(RichText::new("Bookmarks").font(bold(17.0)));
        ui.add_space(6.0);
        let across = if width > 560.0 { 5 } else { 3 };
        let gap = 12.0;
        let side = (width - gap * (across - 1) as f32) / across as f32;
        let pins: Vec<_> = self.store.bookmarks.iter().rev().take(across * 2).cloned().collect();
        for row in pins.chunks(across) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for pin in row {
                    let (rect, response) = ui.allocate_exact_size(vec2(side, 104.0), Sense::click());
                    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &pin.title));
                    ui.painter().rect_filled(rect, CornerRadius::same(12), if response.hovered() { c.line } else { c.frame });
                    focus_ring(ui, rect, &response, c.accent);
                    let mark = Rect::from_min_size(rect.min + vec2(14.0, 14.0), Vec2::splat(36.0));
                    ui.painter().rect_filled(mark, CornerRadius::same(6), c.accent);
                    let letter = site_of(&pin.url).unwrap_or_else(|| pin.title.clone());
                    let letter = letter.chars().find(|c| c.is_alphanumeric()).map_or("·".into(), |c| c.to_uppercase().to_string());
                    ui.painter().text(mark.center(), egui::Align2::CENTER_CENTER, letter, bold(19.0), c.on_accent);
                    line(ui.painter(), pos2(rect.left() + 14.0, rect.bottom() - 26.0), side - 24.0, &pin.title, FontId::proportional(15.0), c.text);
                    if response.on_hover_text(&pin.url).clicked() {
                        self.todo.push(Do::Go(pin.url.clone()));
                    }
                }
            });
            ui.add_space(gap - 4.0);
        }
    }

    fn draw_sleeping(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let mut asleep: Vec<_> = self.tabs.iter().filter(|t| t.is_asleep() && !t.private).collect();
        if asleep.is_empty() {
            return;
        }
        asleep.sort_by_key(|t| std::cmp::Reverse(t.last_used));
        ui.add_space(24.0);
        ui.label(RichText::new("Pick up where you left off").font(bold(17.0)));
        ui.add_space(6.0);
        for tab in asleep.into_iter().take(4) {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let name = tab.name();
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.line));
            if response.hovered() {
                ui.painter().rect_filled(rect, RADIUS, c.frame);
            }
            focus_ring(ui, rect, &response, c.accent);
            super::badge(ui, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(28.0)), tab, false, &c);
            let site = site_of(&tab.url).unwrap_or_default();
            let left = rect.left() + 50.0;
            let used = line(ui.painter(), pos2(left, rect.center().y), rect.width() * 0.6, &name, FontId::proportional(15.0), c.text);
            let left = left + used + 14.0;
            line(ui.painter(), pos2(left, rect.center().y), rect.right() - left, &site, FontId::proportional(14.0), c.quiet);
            if response.clicked() {
                self.todo.push(Do::Select(tab.id));
            }
        }
    }

    // Errors

    fn draw_error(&mut self, ui: &mut Ui, area: Rect) {
        let c = self.colors;
        let tab = self.tab();
        let error = tab.error.clone().unwrap_or_default();
        let site = site_of(&tab.url).unwrap_or_else(|| tab.url.clone());
        let unknown = error == "not found" || error.contains("NAME_NOT_RESOLVED");
        let fast = tab.engine == EngineKind::Fast;
        ui.vertical_centered(|ui| {
            ui.set_max_width((area.width() - 48.0).clamp(200.0, 640.0));
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.add_space(area.height() * 0.2);
                let title = if unknown { format!("No site at {site}") } else { format!("Couldn't open {site}") };
                ui.label(RichText::new(title).font(bold(34.0)));
                ui.add_space(8.0);
                let text = if unknown {
                    "Check the spelling, or check that you're online.".to_string()
                } else {
                    format!("The site didn't answer, or the connection broke. ({error})")
                };
                ui.label(RichText::new(text).size(16.0).color(c.quiet));
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    if button(ui, "Try again", true, &c).clicked() {
                        self.todo.push(Do::Retry);
                    }
                    if fast && button(ui, "Open in full mode", false, &c).clicked() {
                        self.todo.push(Do::Mode { engine: EngineKind::Full, remember: false, notice: Notice::Changed { remembered: false } });
                    }
                    if button(ui, "Search the web for it", false, &c).clicked() {
                        let query = site.trim_end_matches(".com").to_string();
                        self.todo.push(Do::Go(self.store.settings.search.search_url(&query)));
                    }
                });
            });
        });
    }

    // Around the page

    fn draw_notices(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let strip = |fill| Frame::new().fill(fill).corner_radius(RADIUS).inner_margin(Margin::symmetric(16, 8));
        if let Some((text, _)) = self.toast.clone() {
            Panel::bottom("toast").show_separator_line(false).frame(strip(c.frame)).show(ui, |ui| ui.label(RichText::new(text).size(15.0)));
        }
        let Some(notice) = self.tab().notice.clone() else { return };
        let site = site_of(&self.tab().url).unwrap_or_default();
        Panel::bottom("notice").show_separator_line(false).frame(strip(c.selected)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(40.0);
                let source = if notice == Notice::Video { icon::play() } else { icon::info() };
                ui.add(theme::image(source, 22.0, c.text));
                let signed = "If you were signed in here, you may need to sign in again.";
                let (title, more) = match &notice {
                    Notice::Video => ("Fast mode can't play video".to_string(), "Full mode uses more memory and plays everything.".to_string()),
                    Notice::Password => ("Switched to full mode to sign in".into(), "Fast mode is too new to trust with passwords.".into()),
                    Notice::Broke => ("Switched to full mode".into(), format!("Fast mode couldn't show this page. {signed}")),
                    Notice::Changed { remembered } => {
                        let mode = if self.tab().engine == EngineKind::Full { "full" } else { "fast" };
                        let how = if *remembered { format!("{site} always opens in {mode} mode") } else { format!("This tab is in {mode} mode") };
                        (how, signed.into())
                    }
                };
                ui.label(RichText::new(title).font(bold(15.0)));
                ui.label(RichText::new(more).size(14.0));
                let full = |remember| Do::Mode { engine: EngineKind::Full, remember, notice: Notice::Changed { remembered: remember } };
                match notice {
                    Notice::Video => {
                        if button(ui, "Play in full mode", true, &c).clicked() {
                            self.todo.push(full(false));
                        }
                        if !self.tab().private && button(ui, "Always for this site", false, &c).clicked() {
                            self.todo.push(full(true));
                        }
                    }
                    _ if self.tab().engine == EngineKind::Full && self.fast_available() => {
                        if button(ui, "Back to fast mode", false, &c).clicked() {
                            self.todo.push(Do::UndoMode);
                        }
                    }
                    _ => {}
                }
                if icon_button(ui, icon::close(), 36.0, "Dismiss", c.text, true).clicked() {
                    self.tab_mut().notice = None;
                }
            });
        });
    }

    fn draw_find(&mut self, ui: &mut Ui) {
        let c = self.colors;
        ui.horizontal_centered(|ui| {
            ui.add(theme::image(icon::search(), 18.0, c.quiet));
            let find = &mut self.tab_mut().find;
            let edit = egui::TextEdit::singleline(&mut find.text)
                .id(egui::Id::unique("find"))
                .frame(Frame::NONE)
                .desired_width(260.0)
                .min_size(vec2(0.0, 32.0))
                .align(egui::Align2::LEFT_CENTER)
                .hint_text("Find in page")
                .return_key(None);
            let response = ui.add(edit);
            if find.focus {
                find.focus = false;
                self.focus_window();
                response.request_focus();
            }
            let (enter, shift, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
            if response.changed() {
                self.find(false, true);
            } else if response.has_focus() && enter {
                self.find(shift, false);
            }
            let find = &self.tab().find;
            let count = match (find.text.is_empty(), find.total) {
                (true, _) => String::new(),
                (_, 0) => "Not on this page".into(),
                (_, total) => format!("{} of {total}", find.current),
            };
            ui.label(RichText::new(count).size(14.0).color(c.quiet));
            if icon_button(ui, icon::back(), 36.0, "Previous", c.text, true).clicked() {
                self.find(true, false);
            }
            if icon_button(ui, icon::forward(), 36.0, "Next", c.text, true).clicked() {
                self.find(false, false);
            }
            if icon_button(ui, icon::close(), 36.0, "Close", c.text, true).clicked() || escape {
                self.close_find();
            }
        });
    }

    // Fast mode

    fn draw_fast(&mut self, ui: &mut Ui, area: Rect) {
        let c = self.colors;
        let index = self.current;
        let Some(page) = self.tabs[index].page() else { return };
        let zoom = self.tabs[index].zoom as f32;
        let id = egui::Id::unique("fast page");
        let response = ui.interact(area, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Document, true, self.tabs[index].name()));
        match &self.tabs[index].picture {
            Some(picture) => {
                ui.painter().rect_filled(area, RADIUS, Color32::WHITE);
                let size = picture.resolution_vec2() / ui.pixels_per_point();
                // An old picture keeps its scale until the page has answered the new size.
                let part = vec2((area.width() / size.x).min(1.0), (area.height() / size.y).min(1.0));
                let shown = Rect::from_min_size(area.min, size * part);
                ui.painter().add(
                    egui::epaint::RectShape::filled(shown, RADIUS, Color32::WHITE)
                        .with_texture(picture.id(), Rect::from_min_size(egui::Pos2::ZERO, part)),
                );
            }
            None => {
                egui::Spinner::new().size(28.0).color(c.accent).paint_at(ui, Rect::from_center_size(area.center(), Vec2::splat(28.0)));
            }
        }
        let busy = self.tabs[index].dialog.is_some() || self.tabs[index].drop_down.is_some();
        let nothing_focused = ui.memory(|m| m.focused().is_none());
        if response.is_pointer_button_down_on() || (nothing_focused && !busy && self.address.editing.is_none()) {
            response.request_focus();
        }
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
        });
        let css = |p: egui::Pos2| (((p.x - area.left()) / zoom) as f64, ((p.y - area.top()) / zoom) as f64);
        let Some(fast) = &self.fast else { return };
        let engine = &fast.engine;
        let link = self.tabs[index].link.clone();
        if response.hovered() {
            ui.ctx().set_cursor_icon(self.tabs[index].cursor);
        }
        let mut open_behind = None;
        if !busy {
            let over = response.hovered() || response.is_pointer_button_down_on();
            let focused = response.has_focus();
            let (events, held) = ui.input(|i| (i.events.clone(), i.pointer.primary_down()));
            let mut typed = false;
            for event in events {
                match event {
                    Event::PointerMoved(p) if over => {
                        let (x, y) = css(p);
                        let held = held.then_some(blood_engine::MouseButton::Left);
                        engine.mouse_move(page, x, y, held, fast::modifiers(ui.input(|i| i.modifiers)));
                    }
                    Event::PointerButton { pos, button, pressed, modifiers } if over || !pressed => {
                        let Some(b) = fast::button(button) else { continue };
                        if let Some(url) = link.clone().filter(|_| button == PointerButton::Middle || modifiers.command) {
                            if pressed {
                                open_behind = Some(url);
                            }
                            continue;
                        }
                        let (x, y) = css(pos);
                        let clicks = ui.input(|i| {
                            if i.pointer.button_triple_clicked(button) {
                                3
                            } else if i.pointer.button_double_clicked(button) {
                                2
                            } else {
                                1
                            }
                        });
                        if clicks > 1 && !pressed {
                            engine.mouse_button(page, x, y, b, true, clicks, fast::modifiers(modifiers));
                        }
                        engine.mouse_button(page, x, y, b, pressed, clicks, fast::modifiers(modifiers));
                    }
                    Event::MouseWheel { unit, delta, modifiers, .. } if response.hovered() && !modifiers.command => {
                        let step = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => 50.0,
                            egui::MouseWheelUnit::Page => area.height(),
                        };
                        let delta = if modifiers.shift && delta.x == 0.0 { vec2(delta.y, 0.0) } else { delta };
                        if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
                            let (x, y) = css(p);
                            engine.wheel(page, x, y, (-delta.x * step / zoom) as f64, (-delta.y * step / zoom) as f64);
                        }
                    }
                    Event::Key { key, pressed: true, modifiers, .. } if focused => {
                        fast::press(engine, page, key, modifiers);
                        typed |= key == Key::Backspace;
                    }
                    Event::Text(text) if focused => {
                        fast::type_text(engine, page, &text, ui.input(|i| i.modifiers));
                        // A space usually scrolls.
                        typed |= text != " ";
                    }
                    Event::Ime(egui::ImeEvent::Commit(text)) if focused => {
                        engine.insert_text(page, &text);
                        typed = true;
                    }
                    Event::Paste(text) if focused => {
                        engine.insert_text(page, &text);
                        typed = true;
                    }
                    Event::Copy if focused => engine.copy(page, false),
                    Event::Cut if focused => engine.copy(page, true),
                    _ => {}
                }
            }
            self.tabs[index].typed |= typed;
        }
        let private = self.tabs[index].private;
        if let Some(url) = open_behind {
            self.todo.push(Do::Open { url, private, behind: true });
        }
        self.draw_link_target(ui, area, &response);
        self.draw_fast_menu(&response, page);
        self.draw_drop_down(ui, area, page, zoom);
        self.draw_dialog(ui, page);
    }

    fn draw_link_target(&self, ui: &Ui, area: Rect, response: &egui::Response) {
        let c = self.colors;
        let Some(link) = self.tab().link.as_ref().filter(|_| response.hovered()) else { return };
        let mut job = egui::text::LayoutJob::simple_singleline(link.clone(), FontId::proportional(13.0), c.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(area.width() * 0.6);
        let galley = ui.painter().layout_job(job);
        let size = galley.size() + vec2(16.0, 8.0);
        let rect = Rect::from_min_size(area.left_bottom() - vec2(0.0, size.y), size);
        ui.painter().rect_filled(rect, CornerRadius::same(6), c.frame);
        ui.painter().galley(rect.min + vec2(8.0, 4.0), galley, c.text);
    }

    fn draw_fast_menu(&mut self, response: &egui::Response, page: u64) {
        let key = egui::Id::unique("link under menu");
        if response.secondary_clicked() {
            let link = self.tab().link.clone().unwrap_or_default();
            response.ctx.data_mut(|d| d.insert_temp(key, link));
        }
        response.context_menu(|ui| {
            use crate::shortcuts::Action;
            let private = self.tab().private;
            let link = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_default();
            if !link.is_empty() {
                if ui.button("Open link in new tab").clicked() {
                    self.todo.push(Do::Open { url: link.clone(), private, behind: true });
                }
                if !private && ui.button("Open link in private tab").clicked() {
                    self.todo.push(Do::Open { url: link.clone(), private: true, behind: false });
                }
                if ui.button("Copy link").clicked() {
                    ui.ctx().copy_text(link);
                }
                ui.separator();
            }
            if ui.button("Copy").clicked() {
                if let Some(fast) = &self.fast {
                    fast.engine.copy(page, false);
                }
            }
            for (name, action) in
                [("Back", Action::Back), ("Forward", Action::Forward), ("Reload", Action::Reload), ("Find in page", Action::Find), ("Open in full mode", Action::ToggleMode)]
            {
                if ui.button(name).clicked() {
                    self.todo.push(Do::Shortcut(action));
                }
            }
        });
    }

    fn draw_drop_down(&mut self, ui: &Ui, area: Rect, page: u64, zoom: f32) {
        let c = self.colors;
        let Some(list) = &self.tab().drop_down else { return };
        let at = area.min + vec2(list.x, list.y) * zoom;
        let mut chosen = None;
        let shown = egui::Area::new(egui::Id::unique("drop-down")).fixed_pos(at).order(egui::Order::Foreground).constrain_to(area).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).fill(c.surface).show(ui, |ui| {
                ui.set_min_width(list.width * zoom);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                        for (i, option) in list.options.iter().enumerate() {
                            if ui.selectable_label(i as i64 == list.selected, option).clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
                });
            });
        });
        let away = shown.response.clicked_elsewhere() && ui.input(|i| i.pointer.any_click());
        if chosen.is_some() || away || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.tab_mut().drop_down = None;
        }
        if let (Some(i), Some(fast)) = (chosen, &self.fast) {
            fast.engine.choose_option(page, i);
        }
    }

    fn draw_dialog(&mut self, ui: &Ui, page: u64) {
        let c = self.colors;
        let index = self.current;
        let site = site_of(&self.tabs[index].url).unwrap_or_default();
        let Some(dialog) = &mut self.tabs[index].dialog else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("dialog")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            let title = if dialog.kind == DialogKind::LeavePage { "Leave this page?".to_string() } else { format!("{site} says") };
            ui.label(RichText::new(title).font(bold(17.0)));
            ui.add_space(6.0);
            let message = if dialog.kind == DialogKind::LeavePage { "What you typed may be lost." } else { &dialog.message };
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| ui.label(message));
            if dialog.kind == DialogKind::Prompt {
                ui.text_edit_singleline(&mut dialog.input).request_focus();
            }
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let yes = if dialog.kind == DialogKind::LeavePage { "Leave" } else { "OK" };
                if button(ui, yes, true, &c).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    answer = Some(true);
                }
                if dialog.kind != DialogKind::Alert && button(ui, "Cancel", false, &c).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
        if let Some(accept) = answer {
            let input = std::mem::take(&mut dialog.input);
            self.tabs[index].dialog = None;
            if let Some(fast) = &self.fast {
                fast.engine.answer_dialog(page, accept, &input);
            }
        }
    }
}
