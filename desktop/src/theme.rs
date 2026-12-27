//! Colours, type and icons from the Foundations page of the design.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Image, ImageSource, Stroke, Visuals};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub frame: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub quiet: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub selected: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const LIGHT: Palette = Palette {
    dark: false,
    frame: rgb(0xE9E5EB),
    surface: rgb(0xFCFBFD),
    text: rgb(0x241A23),
    quiet: rgb(0x5F545E),
    line: rgb(0xCFC6D0),
    accent: rgb(0x8E1231),
    on_accent: rgb(0xFFFFFF),
    selected: rgb(0xF4DDE2),
};

pub const DARK: Palette = Palette {
    dark: true,
    frame: rgb(0x1E171E),
    surface: rgb(0x2B232B),
    text: rgb(0xF1EBF0),
    quiet: rgb(0xB6A9B4),
    line: rgb(0x4B3F4A),
    accent: rgb(0xF28CA0),
    on_accent: rgb(0x1E171E),
    selected: rgb(0x4C2631),
};

pub const PRIVATE: Palette = Palette {
    dark: true,
    frame: rgb(0x14233B),
    surface: rgb(0x1E3150),
    text: rgb(0xE9EFF8),
    quiet: rgb(0xAEBDD3),
    line: rgb(0x3A5074),
    accent: rgb(0x9CC3F5),
    on_accent: rgb(0x14233B),
    selected: rgb(0x2B4570),
};

impl Palette {
    /// Tints for the segments of the memory bar.
    pub fn segment(&self, i: usize) -> Color32 {
        let share = [0.0, 0.25, 0.5, 0.65][i % 4];
        self.accent.lerp_to_gamma(self.frame, share)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        let radius = CornerRadius::same(10);
        v.override_text_color = Some(self.text);
        v.panel_fill = self.frame;
        v.window_fill = self.surface;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.extreme_bg_color = self.surface;
        v.faint_bg_color = self.frame;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.selected;
        v.selection.stroke = Stroke::new(1.0, self.text);
        v.popup_shadow.color = Color32::from_black_alpha(40);
        v.window_shadow.color = Color32::from_black_alpha(40);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, Color32::TRANSPARENT),
            (&mut v.widgets.inactive, self.line.gamma_multiply(0.5)),
            (&mut v.widgets.hovered, self.line),
            (&mut v.widgets.active, self.line),
            (&mut v.widgets.open, self.line),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.0, self.text);
            w.corner_radius = radius;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        ctx.all_styles_mut(|style| {
            style.visuals = v.clone();
            style.spacing.button_padding = egui::vec2(14.0, 9.0);
            style.spacing.interact_size.y = 32.0;
            style.interaction.selectable_labels = false;
            for (name, id) in &mut style.text_styles {
                *id = match name {
                    egui::TextStyle::Small => FontId::proportional(13.0),
                    egui::TextStyle::Heading => bold(28.0),
                    egui::TextStyle::Monospace => FontId::monospace(14.0),
                    _ => FontId::proportional(15.0),
                };
            }
        });
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    for (name, bytes) in [
        ("regular", include_bytes!("../assets/AtkinsonHyperlegibleNext-Regular.ttf").as_slice()),
        ("semibold", include_bytes!("../assets/AtkinsonHyperlegibleNext-SemiBold.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    fonts.families.insert(FontFamily::Proportional, vec!["regular".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["regular".into()]);
    fonts.families.insert(FontFamily::Name("bold".into()), vec!["semibold".into(), "regular".into()]);
    ctx.set_fonts(fonts);
}

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        $(pub fn $name() -> ImageSource<'static> { egui::include_image!(concat!("../assets/icons/", $file, ".svg")) })*
    };
}

/// White line icons; tint them with the text colour.
pub mod icon {
    use super::*;
    icons! {
        back = "chevron-left", forward = "chevron-right", reload = "rotate-cw", lock = "lock", unlocked = "lock-open",
        plus = "plus", close = "x", settings = "settings", moon = "moon", search = "search", more = "ellipsis-vertical",
        history = "history", play = "circle-play", rail = "panel-left", bookmark = "bookmark", bookmarked = "bookmark-filled",
        download = "download", private = "hat-glasses", globe = "globe", gauge = "gauge", tabs = "layers",
        info = "info", addon = "puzzle", reader = "book-open",
    }
}

pub fn image(source: ImageSource<'static>, size: f32, color: Color32) -> Image<'static> {
    Image::new(source).fit_to_exact_size(egui::Vec2::splat(size)).tint(color)
}
