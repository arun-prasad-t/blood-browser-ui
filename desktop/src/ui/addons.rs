//! Add-ons: their buttons, their pop-ups, the questions before adding one, and the list of them.

use super::{
    button, focus_ring, icon_button, line,
    sheets::{empty, heading, row, toggle},
    RADIUS,
};
use crate::{
    addons::Question,
    app::{App, Do, Sheet},
    theme::{self, bold, icon},
};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Panel, Rect, Response, RichText, Sense, TextureOptions, Ui,
    Vec2, WidgetInfo, Role,
};
use extensions::{catalogue, Info};
use std::path::Path;

const GUIDE: &str = "https://github.com/arun-prasad-t/blood-browser-ui/blob/HEAD/docs/extensions.md";

/// Buttons shown in the toolbar. The rest are behind the puzzle button.
const SHOWN: usize = 3;

impl App {
    pub(super) fn draw_addon_buttons(&mut self, ui: &mut Ui) {
        let c = self.colors;
        if icon_button(ui, icon::addon(), 40.0, "Extensions", c.text, true).clicked() {
            self.menu = false;
            self.addons.close_popup();
            self.addon_menu = !self.addon_menu;
        }
        let private = self.tab().private;
        let shown: Vec<Info> = self.addons.list.iter().filter(|a| a.enabled && a.button && (a.private || !private)).take(SHOWN).cloned().collect();
        // Drawn from the right.
        for a in shown.iter().rev() {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(40.0), if a.button_enabled { Sense::click() } else { Sense::hover() });
            response.widget_info(|| WidgetInfo::labeled(Role::Button, a.button_enabled, &a.title));
            let open = self.addons.popup.as_ref().is_some_and(|p| p.addon == a.uuid);
            if open || (a.button_enabled && response.hovered()) {
                ui.painter().rect_filled(rect, RADIUS, c.line);
            }
            focus_ring(ui, rect, &response, c.text);
            self.draw_addon_icon(ui, Rect::from_center_size(rect.center(), Vec2::splat(20.0)), a);
            draw_badge(ui, rect, a);
            if response.on_hover_text(&a.title).clicked() {
                self.todo.push(Do::PressAddon(a.uuid.clone()));
            }
        }
    }

    fn draw_addon_icon(&self, ui: &mut Ui, rect: Rect, a: &Info) {
        let tint = if a.enabled && a.button_enabled { Color32::WHITE } else { Color32::from_white_alpha(110) };
        let drawn = a.icon.as_ref().is_some_and(|icon| draw_picture(ui, rect, &a.root, icon, tint));
        if !drawn {
            theme::image(icon::addon(), rect.height(), self.colors.quiet).paint_at(ui, rect);
        }
    }

    /// The list of add-ons, or the pop-up of one, to the right of the page.
    pub(super) fn draw_addon_side(&mut self, ui: &mut Ui) {
        let c = self.colors;
        self.popup_area = None;
        let frame = Frame::new().fill(c.frame).inner_margin(Margin { left: 8, right: 0, top: 0, bottom: 0 });
        if self.addon_menu {
            Panel::right("addons").exact_size(320.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| self.draw_addon_menu(ui));
        } else if let Some(popup) = &self.addons.popup {
            let width = popup.size.x.min(ui.available_width() * 0.7).max(200.0);
            let height = popup.size.y;
            let name = self.addons.list.iter().find(|a| a.uuid == popup.addon).map(|a| a.name.clone()).unwrap_or_default();
            Panel::right("popup").exact_size(width + 8.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, icon::close(), 36.0, "Close", c.text, true).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            self.addons.close_popup();
                        }
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                        line(ui.painter(), rect.left_center(), rect.width(), &name, bold(15.0), c.text);
                    });
                });
                let area = ui.available_rect_before_wrap();
                self.popup_area = Some(Rect::from_min_size(area.min, vec2(width, height.min(area.height()))));
            });
        }
    }

    fn draw_addon_menu(&mut self, ui: &mut Ui) {
        let c = self.colors;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("Extensions").font(bold(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icon::close(), 40.0, "Close", c.text, true).clicked() {
                    self.addon_menu = false;
                }
            });
        });
        let private = self.tab().private;
        let list: Vec<Info> = self.addons.list.iter().filter(|a| a.enabled && (a.private || !private)).cloned().collect();
        egui::ScrollArea::vertical().max_height(ui.available_height() - 52.0).show(ui, |ui| {
            if list.is_empty() {
                let text = if private { "No extension may run in private tabs." } else { "Extensions change how pages look and work. Turn on some of ours, or add others." };
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(RichText::new(text).size(15.0).color(c.quiet)).wrap());
                });
                ui.add_space(12.0);
            }
            for a in &list {
                let can = a.button && a.button_enabled;
                let (rect, response) = side_row(ui, &a.name, 48.0, can, &c);
                self.draw_addon_icon(ui, Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(22.0)), a);
                let badge = if a.badge.is_empty() { 0.0 } else { line(ui.painter(), pos2(rect.right() - 44.0, rect.center().y), 40.0, &a.badge, bold(14.0), c.accent) };
                line(ui.painter(), pos2(rect.left() + 46.0, rect.center().y), rect.width() - 100.0 - badge, &a.name, FontId::proportional(15.0), c.text);
                if response.clicked() {
                    self.todo.push(Do::PressAddon(a.uuid.clone()));
                }
                for item in &a.menu {
                    let (rect, response) = side_row(ui, &item.title, 36.0, item.enabled, &c);
                    let ink = if item.enabled { c.text } else { c.quiet };
                    line(ui.painter(), pos2(rect.left() + 46.0, rect.center().y), rect.width() - 56.0, &item.title, FontId::proportional(14.0), ink);
                    if response.clicked() {
                        self.todo.push(Do::PressAddonMenu(a.uuid.clone(), item.id.clone()));
                    }
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if button(ui, "All extensions", list.is_empty(), &c).clicked() {
                self.addon_menu = false;
                self.todo.push(Do::Show(Sheet::Addons));
            }
        });
    }

    pub(super) fn draw_addon_question(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let Some(question) = self.addons.questions.first() else { return };
        let (title, lines, missing, mut note, yes, no) = match question {
            Question::Add(o) if o.updates => {
                (format!("Update {} to {}?", o.name, o.release), o.can.clone(), o.missing.clone(), None, "Update", "Keep the old one")
            }
            Question::Add(o) => (format!("Add {}?", o.name), o.can.clone(), o.missing.clone(), Some(o.collection), "Add", "Cancel"),
            Question::Permission { name, lines, .. } => (format!("{name} asks for more"), lines.clone(), Vec::new(), None, "Allow", "Don't allow"),
        };
        let icon = match question {
            Question::Add(o) => o.icon.clone(),
            Question::Permission { .. } => None,
        };
        let frame = Frame::new().fill(c.selected).corner_radius(RADIUS).inner_margin(Margin::symmetric(20, 14));
        let mut answer = None;
        Panel::top("question").show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                let drawn = icon.is_some_and(|i| draw_picture(ui, rect, Path::new(""), &i.to_string_lossy(), Color32::WHITE));
                if !drawn {
                    theme::image(icon::addon(), 28.0, c.text).paint_at(ui, rect);
                }
                ui.label(RichText::new(title).font(bold(18.0)));
            });
            if !lines.is_empty() {
                ui.label(RichText::new("It can:").size(15.0));
                for l in &lines {
                    ui.label(RichText::new(format!("  •  {l}")).size(15.0));
                }
            } else {
                ui.label(RichText::new("It asks for no special rights.").size(15.0));
            }
            if !missing.is_empty() {
                let text = format!("Parts of it won't work, because this browser doesn't let extensions {} yet.", missing.join(", "));
                ui.label(RichText::new(text).font(bold(15.0)));
            }
            if let Some(collection) = note.take() {
                let text = if collection { "It comes from Mozilla's collection. We didn't make it and haven't checked it. Only add it if you trust its maker." } else { "We didn't make it and haven't checked it. Only add it if you trust where you got it." };
                ui.label(RichText::new(text).size(15.0));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if button(ui, yes, true, &c).clicked() {
                    answer = Some(true);
                }
                if button(ui, no, false, &c).clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(yes) = answer {
            self.todo.push(Do::AnswerAddon(yes));
        }
    }

    pub(super) fn draw_addons(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let (ours, others): (Vec<Info>, Vec<Info>) = self.addons.list.iter().cloned().partition(|a| a.ours);
        let modes = if self.fast_available() { " They work in fast mode and in full mode." } else { "" };
        ui.label(RichText::new(format!("Extensions change how pages look and work.{modes} Open pages follow when they reload.")).size(16.0).color(c.quiet));
        heading(ui, "Made by us");
        for a in &ours {
            self.draw_addon_row(ui, a);
        }

        heading(ui, "Made by others");
        for a in &others {
            self.draw_addon_row(ui, a);
        }
        if others.is_empty() {
            empty(ui, "None yet. Any developer can make one, in the same format as for Firefox and Chrome.", &c);
        }
        self.draw_collection(ui);

        heading(ui, "From a file");
        let mut add = None;
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.addon_path).hint_text("Path of an .xpi or .zip file, or of a folder").desired_width(400.0).margin(Margin::symmetric(12, 10));
            let response = Frame::new().stroke(egui::Stroke::new(1.0, c.quiet)).corner_radius(RADIUS).show(ui, |ui| ui.add(edit)).inner;
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Path of an extension"));
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if button(ui, "Add", false, &c).clicked() || enter {
                // Copied paths often come with quotes around them.
                add = Some(self.addon_path.trim().trim_matches(['"', '\'']).to_string()).filter(|p| !p.is_empty());
            }
            if button(ui, "How to make one", false, &c).clicked() {
                self.todo.push(Do::Open { url: GUIDE.into(), private: false, behind: false });
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("You can also drop the file or folder on this window.").size(14.0).color(c.quiet));
        if let Some(path) = add {
            self.addons.offer_file(Path::new(&path));
            self.addon_path.clear();
        }
        for file in ui.input(|i| i.raw.dropped_files.clone()) {
            self.addons.offer_file(file.path());
        }
        ui.add_space(24.0);
    }

    /// Mozilla's collection: the ones we tried, or what a search found.
    fn draw_collection(&mut self, ui: &mut Ui) {
        let c = self.colors;
        heading(ui, "From Mozilla's collection");
        ui.label(RichText::new("Thousands of extensions made for Firefox, straight from addons.mozilla.org. Some work here only in part. We tell you before you add one.").size(15.0).color(c.quiet));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.addons.search.text).hint_text("Search the collection").desired_width(400.0).margin(Margin::symmetric(12, 10));
            let response = Frame::new().stroke(egui::Stroke::new(1.0, c.quiet)).corner_radius(RADIUS).show(ui, |ui| ui.add(edit)).inner;
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Search Mozilla's collection"));
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (button(ui, "Search", true, &c).clicked() || enter) && !self.addons.search.busy {
                self.addons.find();
            }
            if self.addons.search.found.is_some() && button(ui, "Back to the short list", false, &c).clicked() {
                self.addons.search = Default::default();
            }
        });
        ui.add_space(12.0);
        let mut wanted = None;
        match &self.addons.search.found {
            _ if self.addons.search.busy => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Searching").size(15.0));
                });
            }
            None => {
                let limit = if cfg!(windows) { "" } else { " In full mode, blockers only do part of it." };
                ui.label(RichText::new(format!("We tried these here, and they do their work.{limit}")).font(bold(15.0)));
                ui.add_space(6.0);
                for t in catalogue::TRIED {
                    self.draw_entry(ui, t.id, t.name, "", t.does, "", &mut wanted);
                }
            }
            Some(Err(e)) => empty(ui, e, &c),
            Some(Ok(all)) if all.is_empty() => empty(ui, "Nothing found.", &c),
            Some(Ok(all)) => {
                for e in all {
                    let mut more = format!("{} users", grouped(e.users));
                    if !e.missing.is_empty() {
                        more += ". Works in part";
                    }
                    self.draw_entry(ui, &e.id, &e.name, &more, &e.summary, &e.page, &mut wanted);
                }
            }
        }
        match wanted {
            Some(Wanted::Add(id)) => self.addons.get(&id),
            Some(Wanted::Page(url)) => self.todo.push(Do::Open { url, private: false, behind: false }),
            None => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_entry(&self, ui: &mut Ui, id: &str, name: &str, more: &str, summary: &str, page: &str, wanted: &mut Option<Wanted>) {
        let c = self.colors;
        let row = row(ui, &c, 64.0);
        let width = row.width() - 220.0;
        let used = line(ui.painter(), pos2(row.left(), row.top() + 21.0), width, name, bold(16.0), c.text);
        line(ui.painter(), pos2(row.left() + used + 10.0, row.top() + 21.0), width - used - 10.0, more, FontId::proportional(14.0), c.quiet);
        line(ui.painter(), pos2(row.left(), row.top() + 44.0), width, summary, FontId::proportional(14.0), c.quiet);
        ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
            if self.addons.list.iter().any(|a| a.id == id) {
                ui.label(RichText::new("Added").size(15.0).color(c.quiet));
            } else if self.addons.coming.contains(id) {
                ui.spinner();
            } else if button(ui, "Add", false, &c).on_hover_text(format!("Add {name}")).clicked() {
                *wanted = Some(Wanted::Add(id.into()));
            }
            if !page.is_empty() && button(ui, "About", false, &c).on_hover_text(format!("{name} at Mozilla")).clicked() {
                *wanted = Some(Wanted::Page(page.into()));
            }
        });
    }

    fn draw_addon_row(&mut self, ui: &mut Ui, a: &Info) {
        let c = self.colors;
        let more = if a.ours || a.can.is_empty() { a.description.clone() } else { a.can.join(". ") };
        let row = row(ui, &c, 76.0);
        self.draw_addon_icon(ui, Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(32.0)), a);
        let (left, width) = (row.left() + 56.0, row.width() - if a.ours { 260.0 } else { 420.0 });
        let used = line(ui.painter(), pos2(left, row.top() + 26.0), width, &a.name, bold(16.0), if a.enabled { c.text } else { c.quiet });
        if !a.ours {
            line(ui.painter(), pos2(left + used + 8.0, row.top() + 26.0), width - used, &a.release, FontId::proportional(14.0), c.quiet);
        }
        line(ui.painter(), pos2(left, row.top() + 50.0), width, &more, FontId::proportional(14.0), c.quiet);
        ui.scope_builder(egui::UiBuilder::new().id_salt(&a.uuid).max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
            let mut on = a.enabled;
            toggle(ui, &mut on, &format!("Use {}", a.name), &c);
            if on != a.enabled {
                self.addons.with(|h| h.enable(&a.uuid, on));
            }
            if !a.ours && button(ui, "Remove", false, &c).clicked() {
                self.addons.with(|h| h.remove(&a.uuid));
            }
            if let Some(source) = &a.source {
                if button(ui, "Load again", false, &c).on_hover_text(source.display().to_string()).clicked() {
                    self.addons.offer_file(source);
                }
            }
            if let Some(url) = a.options.clone().filter(|_| a.enabled) {
                if button(ui, "Options", false, &c).clicked() {
                    self.todo.push(Do::Open { url, private: false, behind: false });
                }
            }
            let mut private = a.private;
            if a.enabled && ui.checkbox(&mut private, "Private tabs").changed() {
                self.addons.with(|h| h.allow_private(&a.uuid, private));
            }
        });
    }
}

enum Wanted {
    Add(String),
    Page(String),
}

/// 1234567 as "1,234,567".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn side_row(ui: &mut Ui, name: &str, height: f32, enabled: bool, c: &theme::Palette) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, RADIUS, c.line.gamma_multiply(0.5));
    }
    focus_ring(ui, rect, &response, c.accent);
    (rect, response)
}

fn draw_badge(ui: &Ui, rect: Rect, a: &Info) {
    if a.badge.is_empty() {
        return;
    }
    let [r, g, b, alpha] = a.badge_color.unwrap_or([0x5F, 0x54, 0x5E, 255]);
    let fill = Color32::from_rgba_unmultiplied(r, g, b, alpha.max(200));
    let light = 0.3 * r as f32 + 0.59 * g as f32 + 0.11 * b as f32 > 150.0;
    let ink = if light { Color32::BLACK } else { Color32::WHITE };
    let text: String = a.badge.chars().take(4).collect();
    let galley = ui.painter().layout_no_wrap(text, bold(11.0), ink);
    let size = vec2((galley.size().x + 7.0).max(15.0), 15.0);
    let spot = Rect::from_min_size(pos2(rect.right() - size.x - 1.0, rect.bottom() - 17.0), size);
    ui.painter().rect_filled(spot, CornerRadius::same(5), fill);
    ui.painter().galley(spot.center() - galley.size() / 2.0, galley, ink);
}

/// Draws a picture of an add-on. Keeps what it decoded, by where it came from.
fn draw_picture(ui: &Ui, rect: Rect, root: &Path, icon: &str, tint: Color32) -> bool {
    let key = format!("{}|{icon}", root.display());
    let id = egui::Id::unique("addon picture").with(&key);
    let known: Option<Option<egui::TextureHandle>> = ui.data(|d| d.get_temp(id));
    let texture = known.unwrap_or_else(|| {
        let texture = decode(root, icon).map(|image| ui.ctx().load_texture(key, image, TextureOptions::LINEAR));
        ui.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let Some(texture) = texture else { return false };
    egui::Image::new((texture.id(), rect.size())).tint(tint).paint_at(ui, rect);
    true
}

fn decode(root: &Path, icon: &str) -> Option<egui::ColorImage> {
    use base64::prelude::*;
    let bytes = match icon.strip_prefix("data:") {
        Some(data) => BASE64_STANDARD.decode(data.split_once(";base64,")?.1).ok()?,
        None if root.as_os_str().is_empty() => std::fs::read(icon).ok()?,
        None => std::fs::read(root.join(icon.trim_start_matches('/'))).ok()?,
    };
    if bytes.starts_with(b"\x89PNG") {
        let png = eframe::icon_data::from_png_bytes(&bytes).ok()?;
        return Some(egui::ColorImage::from_rgba_unmultiplied([png.width as usize, png.height as usize], &png.rgba));
    }
    let size = egui::SizeHint::Size { width: 64, height: 64, maintain_aspect_ratio: true };
    egui_extras::image::load_svg_bytes_with_size(&bytes, size, &Default::default()).ok()
}
