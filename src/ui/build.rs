//! The build view (runes, spells, skills, items), shared by Live, Draft and
//! Builds pages.

use super::theme::*;
use super::widgets::*;
use eframe::egui::{self, RichText};
use lolc::builds::{skill_sequence, BuildsFile, RoleBuild};
use lolc::ddragon::Static;

/// Card title on the left, win rate on the right.
fn head(ui: &mut egui::Ui, title: &str, wr: Option<(f32, u32)>) {
    egui::Sides::new().show(
        ui,
        |ui| section(ui, title),
        |ui| {
            if let Some((wr, games)) = wr {
                ui.label(RichText::new(format!("{games} games")).small().color(DIM));
                ui.label(bold(format!("{wr:.1}% WR"), 14.0).color(wr_color(wr, games)));
            }
        },
    );
}

/// Shown when there is no data for this champion / role.
pub fn missing(ui: &mut egui::Ui, stat: &Static, bf: Option<&BuildsFile>, champ: &str) {
    card(ui, Some("Build"), |ui| {
        let msg = match bf {
            None => "No build data yet. Set BUILDS_URL to your server in .env, or run lolc-crawl.exe.".to_string(),
            Some(b) => format!(
                "No games recorded for {} on patch {} yet. The crawler will pick them up.",
                stat.champ_name(champ),
                b.patch
            ),
        };
        ui.label(RichText::new(msg).color(SUB));
    });
}

/// The full build for one champion + role.
pub fn panel(ui: &mut egui::Ui, stat: &Static, b: &RoleBuild, owned: &[u32]) {
    if ui.available_width() >= 760.0 {
        ui.columns(2, |cols| {
            let [left, right] = cols else { return };
            runes_card(left, stat, b);
            spells_skills_card(left, stat, b);
            items_card(right, stat, b, owned);
        });
    } else {
        runes_card(ui, stat, b);
        items_card(ui, stat, b, owned);
        spells_skills_card(ui, stat, b);
    }
}

fn runes_card(ui: &mut egui::Ui, stat: &Static, b: &RoleBuild) {
    let Some(r) = b.runes.first() else { return };
    card(ui, None, |ui| {
        head(ui, "Runes", Some((r.wr(), r.games)));
        ui.add_space(4.0);
        // Layout: [primary tree, keystone, 3 runes, secondary tree, 2 runes]
        let v = &r.v;
        if v.len() < 8 {
            return;
        }
        let rune_row = |ui: &mut egui::Ui, id: u32, size: f32, strong: bool| {
            ui.horizontal(|ui| {
                if let Some(u) = stat.rune_icon(id) {
                    img(ui, &u, size);
                }
                let name = stat.rune_name(id);
                ui.label(if strong { semi(name, 16.0) } else { RichText::new(name).color(SUB) });
            });
        };
        let tree = |ui: &mut egui::Ui, id: u32| {
            ui.horizontal(|ui| {
                if let Some(u) = stat.rune_icon(id) {
                    img(ui, &u, 22.0);
                }
                ui.label(semi(stat.rune_name(id), 14.0).color(DIM));
            });
        };
        ui.columns(2, |cols| {
            let [a, bcol] = cols else { return };
            a.spacing_mut().item_spacing.y = 6.0;
            tree(a, v[0]);
            rune_row(a, v[1], 48.0, true);
            for &id in &v[2..5] {
                rune_row(a, id, 30.0, false);
            }
            bcol.spacing_mut().item_spacing.y = 6.0;
            tree(bcol, v[5]);
            for &id in &v[6..8] {
                rune_row(bcol, id, 30.0, false);
            }
        });
        // Only worth showing when the alternative uses a different keystone.
        if let Some(alt) = b.runes.iter().skip(1).find(|a| a.v.get(1) != v.get(1)).filter(|a| a.v.len() > 1) {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Alt").small().color(DIM));
                if let Some(u) = alt.v.get(1).and_then(|&k| stat.rune_icon(k)) {
                    img(ui, &u, 22.0);
                }
                ui.label(RichText::new(stat.rune_name(alt.v[1])).small().color(SUB));
                ui.label(RichText::new(format!("{:.0}% {DOT} {} games", alt.wr(), alt.games)).small().color(DIM));
            });
        }
    });
}

fn spells_skills_card(ui: &mut egui::Ui, stat: &Static, b: &RoleBuild) {
    card(ui, None, |ui| {
        if let Some(s) = b.spells.first() {
            head(ui, "Summoner spells", Some((s.wr(), s.games)));
            ui.horizontal(|ui| {
                for &id in &s.v {
                    if let Some(u) = stat.spell_icon(id) {
                        img(ui, &u, 40.0);
                    }
                    let name = stat.spells.get(&id).map_or(String::new(), |s| s.0.clone());
                    ui.label(semi(name, 15.0));
                    ui.add_space(8.0);
                }
            });
            ui.add_space(10.0);
        }
        if let Some(s) = b.skills.first() {
            head(ui, "Skill order", Some((s.wr(), s.games)));
            // "Max Q > W > E" chips.
            let order: Vec<&str> = s.v.rsplit(' ').next().unwrap_or("").split('>').collect();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Max").color(DIM));
                for (i, k) in order.iter().enumerate() {
                    if i > 0 {
                        arrow(ui, 28.0);
                    }
                    egui::Frame::default()
                        .fill(SLOT)
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| ui.label(bold(*k, 16.0)));
                }
            });
            ui.add_space(6.0);
            skill_grid(ui, &skill_sequence(&s.v));
        }
    });
}

fn items_card(ui: &mut egui::Ui, stat: &Static, b: &RoleBuild, owned: &[u32]) {
    card(ui, None, |ui| {
        if let Some(s) = b.starters.first() {
            head(ui, "Starting items", Some((s.wr(), s.games)));
            item_set(ui, stat, &s.v, 40.0, owned);
            ui.add_space(12.0);
        }
        if !b.core.is_empty() {
            section(ui, "Core build");
            for (i, c) in b.core.iter().enumerate() {
                let r = egui::Frame::default()
                    .fill(if i == 0 { CARD_HI } else { egui::Color32::TRANSPARENT })
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        let w = ui.available_width();
                        ui.set_width(w);
                        ui.horizontal(|ui| {
                            let start = ui.cursor().left();
                            item_path(ui, stat, &c.v, if i == 0 { 48.0 } else { 38.0 }, owned);
                            // Push the win rate to the right edge.
                            let used = ui.cursor().left() - start;
                            ui.add_space((w - used - 84.0).max(8.0));
                            wr_block(ui, c.wr(), c.games);
                        });
                    });
                if i == 0 {
                    r.response.on_hover_text("Most common core build");
                }
            }
            ui.add_space(12.0);
        }
        if !b.boots.is_empty() {
            section(ui, "Boots");
            ui.horizontal(|ui| {
                for o in &b.boots {
                    item_icon(ui, stat, o.v, 40.0, owned.contains(&o.v));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(bold(format!("{:.0}%", o.wr()), 15.0).color(wr_color(o.wr(), o.games)));
                        ui.label(RichText::new(format!("{} games", o.games)).small().color(DIM));
                    });
                    ui.add_space(10.0);
                }
            });
            ui.add_space(12.0);
        }
        let core0: &[u32] = b.core.first().map_or(&[], |c| &c.v);
        let extra: Vec<_> = b.items.iter().filter(|o| !core0.contains(&o.v)).take(8).collect();
        if !extra.is_empty() {
            section(ui, "Other items");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for o in extra {
                    item_icon(ui, stat, o.v, 38.0, owned.contains(&o.v)).on_hover_text(format!(
                        "{}\n{:.0}% WR {DOT} {} games",
                        stat.item_name(o.v),
                        o.wr(),
                        o.games
                    ));
                }
            });
        }
    });
}
