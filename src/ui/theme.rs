//! Colours, fonts and text sizes. Black / grey with colour only for meaning
//! (win rate, damage, team).

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextStyle, Vec2};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(9, 9, 11);
pub const RAIL: Color32 = Color32::from_rgb(14, 14, 17);
pub const CARD: Color32 = Color32::from_rgb(20, 20, 24);
pub const CARD_HI: Color32 = Color32::from_rgb(28, 28, 33);
pub const SLOT: Color32 = Color32::from_rgb(34, 34, 40);
pub const BORDER: Color32 = Color32::from_rgb(36, 36, 42);
pub const TEXT: Color32 = Color32::from_rgb(236, 236, 240);
pub const SUB: Color32 = Color32::from_rgb(170, 170, 180);
pub const DIM: Color32 = Color32::from_rgb(118, 118, 128);
pub const ACCENT: Color32 = Color32::from_rgb(220, 220, 228);

pub const GOOD: Color32 = Color32::from_rgb(74, 222, 128);
pub const BAD: Color32 = Color32::from_rgb(248, 113, 113);
pub const GOLD: Color32 = Color32::from_rgb(234, 189, 88);
pub const BLUE: Color32 = Color32::from_rgb(96, 165, 250);
pub const RED: Color32 = Color32::from_rgb(248, 113, 113);

pub const DOT: &str = "\u{b7}";

fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}
fn semi_family() -> FontFamily {
    FontFamily::Name("semi".into())
}

/// Bold text at a size.
pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(bold_family()).size(size)
}
/// Semibold text at a size.
pub fn semi(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(semi_family()).size(size)
}
pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}
pub fn font_semi(size: f32) -> FontId {
    FontId::new(size, semi_family())
}

pub fn install(ctx: &egui::Context) {
    // Segoe UI ships with Windows, so nothing is bundled or downloaded.
    // Falls back to egui's built-in font elsewhere.
    let mut fonts = FontDefinitions::default();
    let load = |file: &str| std::fs::read(format!(r"C:\Windows\Fonts\{file}")).ok();
    let regular = load("segoeui.ttf");
    let semibold = load("seguisb.ttf");
    let boldf = load("segoeuib.ttf");
    let defaults = fonts.families[&FontFamily::Proportional].clone();

    if let Some(b) = regular {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "segoe".into());
    }
    let mut family = |name: &str, data: Option<Vec<u8>>, family: FontFamily| {
        let mut list = defaults.clone();
        if let Some(b) = data {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
            list.insert(0, name.into());
        } else if fonts.font_data.contains_key("segoe") {
            list.insert(0, "segoe".into());
        }
        fonts.families.insert(family, list);
    };
    family("segoe-semi", semibold, semi_family());
    family("segoe-bold", boldf, bold_family());
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(16, 16, 19);
    v.faint_bg_color = CARD_HI;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = Color32::from_rgb(60, 60, 70);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, SUB);
    v.widgets.inactive.bg_fill = CARD_HI;
    v.widgets.inactive.weak_bg_fill = CARD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, SUB);
    v.widgets.hovered.bg_fill = SLOT;
    v.widgets.hovered.weak_bg_fill = SLOT;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(60, 60, 68));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.bg_fill = Color32::from_rgb(48, 48, 56);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(48, 48, 56);
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.open.weak_bg_fill = SLOT;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = egui::CornerRadius::same(6);
    }
    v.window_corner_radius = egui::CornerRadius::same(10);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        use FontFamily::Proportional;
        s.text_styles = [
            (TextStyle::Heading, FontId::new(26.0, bold_family())),
            (TextStyle::Body, FontId::new(15.5, Proportional)),
            (TextStyle::Button, FontId::new(15.0, Proportional)),
            (TextStyle::Small, FontId::new(13.0, Proportional)),
            (TextStyle::Monospace, FontId::new(15.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.floating = true;
    });
}
