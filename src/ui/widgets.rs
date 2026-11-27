//! Reusable pieces: cards, stat tiles, icons, item rows, skill grid.

use super::theme::*;
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use lolc::ddragon::Static;
use lolc::live::{self, Player};

/// Page title + subtitle, with optional content on the right.
pub fn page_header(ui: &mut egui::Ui, title: &str, subtitle: &str, right: impl FnOnce(&mut egui::Ui)) {
    egui::Sides::new().show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(bold(title, 28.0));
                if !subtitle.is_empty() {
                    ui.label(RichText::new(subtitle).color(DIM));
                }
            });
        },
        right,
    );
    ui.add_space(14.0);
}

/// Grey card with an optional uppercase title.
pub fn card<R>(ui: &mut egui::Ui, title: Option<&str>, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let r = egui::Frame::default()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(t) = title {
                section(ui, t);
            }
            f(ui)
        })
        .inner;
    ui.add_space(12.0);
    r
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(semi(title.to_uppercase(), 12.5).color(DIM).extra_letter_spacing(0.8));
    ui.add_space(4.0);
}

/// Big number with a label under it (win rate, pick rate, games...).
pub fn stat_tile(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    egui::Frame::default()
        .fill(CARD_HI)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.vertical(|ui| {
                ui.label(bold(value, 22.0).color(color));
                ui.label(RichText::new(label).small().color(DIM));
            });
        });
}

/// Small pill: label + signed value coloured by sign.
pub fn diff_pill(ui: &mut egui::Ui, label: &str, v: i64) {
    egui::Frame::default()
        .fill(CARD_HI)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(label).color(DIM));
                ui.label(bold(format!("{v:+}"), 16.0).color(sign(v)));
            });
        });
}

pub fn pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::default()
        .fill(bg)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| ui.label(semi(text, 13.0).color(fg)));
}

pub fn img(ui: &mut egui::Ui, url: &str, size: f32) -> egui::Response {
    ui.add(
        egui::Image::new(url.to_string())
            .fit_to_exact_size(Vec2::splat(size))
            .corner_radius((size * 0.12) as u8),
    )
}

/// Round champion portrait.
pub fn portrait(ui: &mut egui::Ui, url: &str, size: f32) -> egui::Response {
    ui.add(
        egui::Image::new(url.to_string())
            .fit_to_exact_size(Vec2::splat(size))
            .corner_radius((size / 2.0) as u8),
    )
}

pub fn empty_slot(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(rect, size * 0.12, SLOT);
    r
}

/// Error card with a message and a Retry button.
pub fn error_card(ui: &mut egui::Ui, title: &str, msg: &str, on_retry: impl FnOnce()) {
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 13.0, Color32::from_rgb(60, 24, 24));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "!", font_bold(16.0), BAD);
            ui.vertical(|ui| {
                ui.label(semi(title, 17.0));
                ui.label(RichText::new(msg).color(SUB));
            });
        });
        ui.add_space(8.0);
        if ui.button(semi("Retry", 14.5)).clicked() {
            on_retry();
        }
    });
}

/// Spinner with a message, centred in a card.
pub fn loading(ui: &mut egui::Ui, msg: &str) {
    card(ui, None, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(18.0);
            ui.add(egui::Spinner::new().size(26.0).color(SUB));
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(SUB));
            ui.add_space(18.0);
        });
    });
}

/// Hover card for an item: name and cost.
fn item_tooltip(ui: &mut egui::Ui, stat: &Static, id: u32) {
    ui.label(semi(stat.item_name(id), 15.0));
    if let Some(info) = stat.items.get(&id) {
        if info.gold_total > 0 {
            ui.label(RichText::new(format!("{} gold", info.gold_total)).color(GOLD));
        }
    }
}

pub fn item_icon(ui: &mut egui::Ui, stat: &Static, id: u32, size: f32, owned: bool) -> egui::Response {
    let r = img(ui, &stat.item_icon(id), size).on_hover_ui(|ui| {
        item_tooltip(ui, stat, id);
        if owned {
            ui.label(RichText::new("You own this").small().color(GOOD));
        }
    });
    if owned {
        ui.painter()
            .rect_stroke(r.rect.expand(1.5), size * 0.12, Stroke::new(2.0, GOOD), egui::StrokeKind::Outside);
    }
    r
}

/// Six item slots plus trinket, in slot order, with empty slots drawn.
pub fn item_slots(ui: &mut egui::Ui, stat: &Static, items: &[live::Item], size: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for slot in 0..7u32 {
            if slot == 6 {
                ui.add_space(5.0);
            }
            match items.iter().find(|i| i.slot == slot) {
                Some(it) => {
                    let r = item_icon(ui, stat, it.item_id, size, false);
                    if it.count > 1 {
                        ui.painter().text(
                            r.rect.right_bottom() - Vec2::new(2.0, 1.0),
                            Align2::RIGHT_BOTTOM,
                            it.count.to_string(),
                            font_bold(11.0),
                            Color32::WHITE,
                        );
                    }
                }
                None => {
                    empty_slot(ui, size);
                }
            }
        }
    });
}

/// Small right-pointing chevron between build steps.
pub fn arrow(ui: &mut egui::Ui, h: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, h), Sense::hover());
    let c = rect.center();
    let s = Stroke::new(2.0, DIM);
    ui.painter().line_segment([c + Vec2::new(-3.0, -5.0), c + Vec2::new(2.0, 0.0)], s);
    ui.painter().line_segment([c + Vec2::new(2.0, 0.0), c + Vec2::new(-3.0, 5.0)], s);
}

/// Items bought together (no arrows).
pub fn item_set(ui: &mut egui::Ui, stat: &Static, ids: &[u32], size: f32, owned: &[u32]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for &id in ids {
            item_icon(ui, stat, id, size, owned.contains(&id));
        }
    });
}

/// Item path: icons joined by chevrons.
pub fn item_path(ui: &mut egui::Ui, stat: &Static, ids: &[u32], size: f32, owned: &[u32]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, &id) in ids.iter().enumerate() {
            if i > 0 {
                arrow(ui, size);
            }
            item_icon(ui, stat, id, size, owned.contains(&id));
        }
    });
}

pub fn wr_color(wr: f32, games: u32) -> Color32 {
    if games < 10 {
        SUB
    } else if wr >= 52.0 {
        GOOD
    } else if wr < 48.0 {
        BAD
    } else {
        TEXT
    }
}

/// "55.1% WR" over "42 games", right aligned in its own column.
pub fn wr_block(ui: &mut egui::Ui, wr: f32, games: u32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(bold(format!("{wr:.1}%"), 16.0).color(wr_color(wr, games)));
        ui.label(RichText::new(format!("{games} games")).small().color(DIM));
    });
}

pub fn kda(ui: &mut egui::Ui, p: &Player, size: f32) {
    let s = &p.scores;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(bold(s.kills.to_string(), size));
        ui.label(RichText::new(" / ").size(size).color(DIM));
        ui.label(bold(s.deaths.to_string(), size).color(BAD));
        ui.label(RichText::new(" / ").size(size).color(DIM));
        ui.label(bold(s.assists.to_string(), size));
    });
}

/// Fixed-size box so table columns line up.
pub fn fixed(ui: &mut egui::Ui, w: f32, h: f32, f: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(w, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(Vec2::new(w, h));
        ui.set_max_width(w);
        f(ui);
    });
}

/// Skill order grid: rows Q W E R, columns levels 1-18.
pub fn skill_grid(ui: &mut egui::Ui, seq: &[char]) {
    let rows = ['Q', 'W', 'E', 'R'];
    let label_w = 26.0;
    let gap = 3.0;
    let cell = ((ui.available_width() - label_w - gap * 18.0) / 18.0).clamp(14.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(label_w + (cell + gap) * 18.0, (cell + gap) * 4.0),
        Sense::hover(),
    );
    let p = ui.painter_at(rect);
    for (ri, key) in rows.iter().enumerate() {
        let y = rect.top() + ri as f32 * (cell + gap);
        let color = if *key == 'R' { GOLD } else { ACCENT };
        p.text(
            egui::pos2(rect.left() + label_w / 2.0 - 2.0, y + cell / 2.0),
            Align2::CENTER_CENTER,
            key.to_string(),
            font_bold(14.0),
            color,
        );
        for lvl in 0..18 {
            let x = rect.left() + label_w + lvl as f32 * (cell + gap);
            let r = Rect::from_min_size(egui::pos2(x, y), Vec2::splat(cell));
            if seq.get(lvl) == Some(key) {
                let fill = if *key == 'R' { Color32::from_rgb(120, 92, 30) } else { Color32::from_rgb(70, 70, 80) };
                p.rect_filled(r, 4.0, fill);
                p.text(r.center(), Align2::CENTER_CENTER, (lvl + 1).to_string(), font_bold(cell * 0.45), TEXT);
            } else {
                p.rect_filled(r, 4.0, CARD_HI);
            }
        }
    }
}

/// Clickable full-width row with hover highlight. Returns the click response.
pub fn row_button(ui: &mut egui::Ui, height: f32, selected: bool, f: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let bg = if selected {
        SLOT
    } else if resp.hovered() {
        CARD_HI
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8.0, bg);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(10.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    f(&mut child);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Collapsible patch-note entry: [icon] Name [tag], body underneath.
pub fn patch_entry(ui: &mut egui::Ui, id: impl std::hash::Hash, open: bool, icon: Option<String>, title: &str, tag: Option<(&str, Color32)>, body: &str) {
    let id = ui.make_persistent_id(id);
    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open)
        .show_header(ui, |ui| {
            match &icon {
                Some(u) => {
                    img(ui, u, 30.0);
                }
                None => {
                    empty_slot(ui, 30.0);
                }
            }
            ui.label(semi(title, 16.5));
            if let Some((t, c)) = tag {
                pill(ui, t, c, CARD_HI);
            }
        })
        .body(|ui| patch_body(ui, body));
}

/// Patch text: designer context in a quote block, ability headings, and
/// "Stat: old -> new" lines with the new value highlighted.
pub fn patch_body(ui: &mut egui::Ui, body: &str) {
    ui.add_space(4.0);
    let mut lines = body.lines().peekable();
    // Leading long sentences are the designer's context.
    let mut context = Vec::new();
    while let Some(l) = lines.peek() {
        if l.starts_with('\u{2022}') || (l.len() < 60 && !l.ends_with('.') && !l.ends_with('!')) {
            break;
        }
        context.push(*l);
        lines.next();
    }
    if !context.is_empty() {
        let r = egui::Frame::default()
            .fill(CARD_HI)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin { left: 14, right: 10, top: 8, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(context.join(" ")).italics().color(SUB));
            });
        let bar = Rect::from_min_size(r.response.rect.left_top(), Vec2::new(3.0, r.response.rect.height()));
        ui.painter().rect_filled(bar, 2.0, DIM);
        ui.add_space(4.0);
    }
    for line in lines {
        if let Some(rest) = line.strip_prefix('\u{2022}') {
            change_line(ui, rest.trim());
        } else if line.len() < 60 && !line.ends_with('.') {
            // Short lines are ability / stat headings.
            ui.add_space(6.0);
            ui.label(semi(line, 15.5).color(GOLD));
        } else {
            ui.label(RichText::new(line).color(SUB));
        }
    }
    ui.add_space(6.0);
}

/// "Attack Range: 525 -> 550" with label dim, old value dim, new value bright.
fn change_line(ui: &mut egui::Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.add_space(6.0);
        let (dot, _) = ui.allocate_exact_size(Vec2::new(6.0, 18.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 2.5, DIM);
        match (text.split_once(':'), text.contains("->")) {
            (Some((label, rest)), true) => {
                let (old, new) = rest.split_once("->").unwrap_or((rest, ""));
                ui.label(RichText::new(format!("{label}:")).color(SUB));
                ui.label(RichText::new(old.trim()).color(DIM));
                ui.label(RichText::new("\u{2192}").color(DIM));
                ui.label(semi(new.trim(), 15.5).color(TEXT));
            }
            _ => {
                ui.label(RichText::new(text).color(SUB));
            }
        }
    });
}

pub fn sign(v: i64) -> Color32 {
    match v.signum() {
        1 => GOOD,
        -1 => BAD,
        _ => DIM,
    }
}

pub fn pos_name(p: &str) -> &str {
    match p {
        "TOP" => "Top",
        "JUNGLE" => "Jungle",
        "MIDDLE" => "Mid",
        "BOTTOM" => "Bot",
        "UTILITY" => "Support",
        "" => "Any role",
        o => o,
    }
}

pub fn pos_order(p: &str) -> u8 {
    match p {
        "TOP" => 0,
        "JUNGLE" => 1,
        "MIDDLE" => 2,
        "BOTTOM" => 3,
        "UTILITY" => 4,
        _ => 5,
    }
}
