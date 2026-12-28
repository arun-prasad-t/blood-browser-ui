//! Draws the window: the rail with the tabs, the toolbar, and the page area.

mod addons;
mod bars;
mod page;
mod sheets;

use crate::{
    app::App,
    tab::Tab,
    theme::{self, bold, icon, Palette},
};
use eframe::egui::{
    self, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, ImageSource, Margin, Painter, Panel, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role,
};

const RADIUS: CornerRadius = CornerRadius::same(10);

impl App {
    pub fn draw(&mut self, ui: &mut Ui) {
        let c = self.colors;
        let bar = Frame::new().fill(c.frame);
        if self.rail {
            let frame = bar.inner_margin(Margin { left: 8, right: 0, top: 8, bottom: 8 });
            Panel::left("rail").exact_size(256.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| self.draw_rail(ui));
        }
        let frame = bar.inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 8 });
        Panel::top("toolbar").exact_size(56.0).show_separator_line(false).frame(frame).show(ui, |ui| self.draw_toolbar(ui));
        let frame = bar.inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 8 });
        egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| self.draw_center(ui));
    }
}

/// A square button with only an icon. `name` is read out and shown on hover.
fn icon_button(ui: &mut Ui, source: ImageSource<'static>, size: f32, name: &str, color: Color32, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), sense);
    paint_icon_button(ui, rect, &response, source, name, color, enabled);
    if enabled {
        response.on_hover_text(name)
    } else {
        response
    }
}

fn icon_button_at(ui: &mut Ui, rect: Rect, id: egui::Id, source: ImageSource<'static>, name: &str, color: Color32) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    paint_icon_button(ui, rect, &response, source, name, color, true);
    response.on_hover_text(name)
}

fn paint_icon_button(ui: &Ui, rect: Rect, response: &Response, source: ImageSource<'static>, name: &str, color: Color32, enabled: bool) {
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, RADIUS, color.gamma_multiply(0.12));
    }
    focus_ring(ui, rect, response, color);
    let side = (rect.height() * 0.5).clamp(16.0, 22.0);
    let tint = if enabled { color } else { color.gamma_multiply(0.35) };
    theme::image(source, side, tint).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(side)));
}

fn focus_ring(ui: &Ui, rect: Rect, response: &Response, color: Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect, RADIUS, Stroke::new(2.0, color), StrokeKind::Inside);
    }
}

/// Writes one line, cut with an ellipsis where the space ends.
fn line(painter: &Painter, at: Pos2, width: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace(['\n', '\r'], " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = painter.layout_job(job);
    let size = galley.size();
    painter.galley(at - vec2(0.0, size.y / 2.0), galley, color);
    size.x
}

/// The square with a letter that stands for a site. Dashed while the tab sleeps.
fn badge(ui: &Ui, rect: Rect, tab: &Tab, current: bool, c: &Palette) {
    let painter = ui.painter();
    let radius = CornerRadius::same(6);
    if tab.is_asleep() {
        let r = rect.shrink(0.75);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.5, c.quiet), 3.5, 3.0));
        painter.text(rect.center(), Align2::CENTER_CENTER, tab.letter(), bold(rect.height() * 0.55), c.quiet);
        return;
    }
    let (fill, ink) = if current { (c.accent, c.on_accent) } else { (c.quiet, c.frame) };
    painter.rect_filled(rect, radius, fill);
    if tab.private || tab.url.is_empty() {
        let source = if tab.private { icon::private() } else { icon::globe() };
        theme::image(source, rect.height() * 0.66, ink).paint_at(ui, Rect::from_center_size(rect.center(), rect.size() * 0.66));
    } else {
        painter.text(rect.center(), Align2::CENTER_CENTER, tab.letter(), bold(rect.height() * 0.55), ink);
    }
}

/// A button with text. `strong` is for the one thing most people want here.
fn button(ui: &mut Ui, text: &str, strong: bool, c: &Palette) -> Response {
    let ink = if strong { c.on_accent } else { c.text };
    let mut button = egui::Button::new(egui::RichText::new(text).color(ink).size(15.0)).corner_radius(RADIUS).min_size(vec2(0.0, 40.0));
    button = if strong { button.fill(c.accent) } else { button.fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, c.quiet)) };
    ui.add(button).on_hover_cursor(CursorIcon::PointingHand)
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1e6).round())
}
