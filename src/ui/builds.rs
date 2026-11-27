//! Builds page: tier-list style champion list, and a detail page per champion.

use super::theme::*;
use super::widgets::*;
use crate::App;
use eframe::egui::{self, Color32, RichText, Vec2};
use lolc::ddragon::Static;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Tier,
    WinRate,
    PickRate,
    Games,
}

pub fn show(app: &mut App, ui: &mut egui::Ui, stat: &Static) {
    if app.browse.is_some() {
        detail(app, ui, stat);
    } else {
        list(app, ui, stat);
    }
}

fn sync_line(app: &App) -> String {
    let s = app.sync.lock().unwrap();
    let src = if s.enabled {
        match (&s.error, s.last_ok) {
            (Some(e), _) => format!("{} sync failed: {e}", s.source),
            (None, Some(t)) => format!("synced from {} {} min ago", s.source, t.elapsed().as_secs() / 60),
            (None, None) => format!("connecting to {}...", s.source),
        }
    } else {
        "local data".into()
    };
    match &app.builds {
        Some(b) => format!("Patch {} {DOT} {} games {DOT} {} {DOT} {src}", b.patch, b.matches, b.platform.to_uppercase()),
        None => format!("No build data {DOT} {src}"),
    }
}

struct Row {
    champ: String,
    name: String,
    role: String,
    games: u32,
    wr: f32,
    pick: f32,
    tier: char,
    keystone: Option<u32>,
    core: Vec<u32>,
}

/// Win rate pulled toward 50% for small samples (50 wins / 100 games prior),
/// plus a little credit for being picked a lot, so a 5-0 champion doesn't
/// top the list.
fn score(wins: u32, games: u32) -> f32 {
    (wins as f32 + 50.0) / (games as f32 + 100.0) + (games as f32).ln_1p() * 0.004
}

fn tier_badge(ui: &mut egui::Ui, tier: char) {
    let (fill, fg) = match tier {
        'S' => (GOLD, Color32::from_rgb(30, 22, 6)),
        'A' => (ACCENT, BG),
        'B' => (Color32::from_rgb(64, 64, 74), TEXT),
        _ => (CARD_HI, DIM),
    };
    let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 6.0, fill);
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, tier.to_string(), font_bold(15.0), fg);
}

/// Clickable column header; shows a marker when it's the active sort.
fn header(ui: &mut egui::Ui, app: &mut App, label: &str, sort: Sort, w: f32) {
    fixed(ui, w, 20.0, |ui| {
        let on = app.sort == sort;
        let text = if on { format!("{label} \u{25bc}") } else { label.to_string() };
        let b = egui::Button::new(semi(text, 12.0).color(if on { TEXT } else { DIM })).frame(false);
        if ui.add(b).on_hover_text("Sort").clicked() {
            app.sort = sort;
        }
    });
}

fn list(app: &mut App, ui: &mut egui::Ui, stat: &Static) {
    let sub = sync_line(app);
    page_header(ui, "Champion builds", &sub, |ui| {
        if ui.button(semi("Refresh", 14.5)).on_hover_text("Download the latest builds").clicked() {
            app.refresh_builds();
        }
    });

    // Search + role filter.
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.search)
                .hint_text("Search champion")
                .desired_width(220.0)
                .margin(egui::Margin::symmetric(10, 7))
                .font(egui::FontId::proportional(15.5)),
        );
        if !app.search.is_empty() && ui.add(egui::Button::new(RichText::new("Clear").color(SUB)).frame(false)).clicked() {
            app.search.clear();
        }
        ui.add_space(6.0);
        for (key, label) in [("", "All"), ("TOP", "Top"), ("JUNGLE", "Jungle"), ("MIDDLE", "Mid"), ("BOTTOM", "Bot"), ("UTILITY", "Support")] {
            let on = app.role_filter == key;
            let btn = egui::Button::new(semi(label, 14.0).color(if on { BG } else { SUB }))
                .fill(if on { ACCENT } else { CARD_HI })
                .corner_radius(egui::CornerRadius::same(16));
            if ui.add(btn).clicked() {
                app.role_filter = key.to_string();
            }
        }
    });
    ui.add_space(10.0);

    let Some(bf) = &app.builds else {
        card(ui, None, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                ui.label(bold("No build data yet", 20.0));
                ui.label(
                    RichText::new("Set BUILDS_URL in .env to your crawler server, or run lolc-crawl.exe once.").color(SUB),
                );
                ui.add_space(16.0);
            });
        });
        return;
    };

    // Rows for the current filter, with tiers ranked inside that set.
    let q = app.search.trim().to_lowercase();
    let total = bf.matches.max(1) as f32;
    let mut rows: Vec<Row> = Vec::new();
    let mut scored: Vec<(f32, usize)> = Vec::new();
    for (champ, roles) in &bf.champions {
        for (role, b) in roles {
            if (!app.role_filter.is_empty() && *role != app.role_filter) || b.games < 3 {
                continue;
            }
            scored.push((score(b.wins, b.games), rows.len()));
            rows.push(Row {
                champ: champ.clone(),
                name: stat.champ_name(champ),
                role: role.clone(),
                games: b.games,
                wr: b.wins as f32 * 100.0 / b.games as f32,
                pick: b.games as f32 * 100.0 / total,
                tier: 'C',
                keystone: b.runes.first().and_then(|r| r.v.get(1).copied()),
                core: b.core.first().map(|c| c.v.clone()).unwrap_or_default(),
            });
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let n = scored.len().max(1) as f32;
    for (rank, (_, i)) in scored.iter().enumerate() {
        let pct = rank as f32 / n;
        let tier = if pct < 0.1 {
            'S'
        } else if pct < 0.35 {
            'A'
        } else if pct < 0.7 {
            'B'
        } else {
            'C'
        };
        // Not enough games to trust a high tier: under 10 games caps at B,
        // under 20 caps at A.
        let games = rows[*i].games;
        let cap = if games < 10 {
            'B'
        } else if games < 20 {
            'A'
        } else {
            'S'
        };
        // Tiers are letters where earlier = better ('A' < 'B'), except S is best.
        let rank = |t: char| match t {
            'S' => 0,
            'A' => 1,
            'B' => 2,
            _ => 3,
        };
        rows[*i].tier = if rank(tier) < rank(cap) { cap } else { tier };
    }
    let rank_of: std::collections::HashMap<usize, usize> = scored.iter().enumerate().map(|(r, (_, i))| (*i, r)).collect();
    let mut order: Vec<usize> = (0..rows.len()).filter(|&i| q.is_empty() || rows[i].name.to_lowercase().contains(&q)).collect();
    match app.sort {
        Sort::Tier => order.sort_by_key(|i| rank_of[i]),
        Sort::WinRate => order.sort_by(|a, b| rows[*b].wr.total_cmp(&rows[*a].wr)),
        Sort::PickRate | Sort::Games => order.sort_by(|a, b| rows[*b].games.cmp(&rows[*a].games)),
    }

    card(ui, None, |ui| {
        let avail = ui.available_width();
        let narrow = avail < 560.0;
        let show_build = avail >= 860.0;
        let build_w = 200.0;
        // Name column takes whatever the fixed columns leave.
        let fixed_cols = 20.0 + 44.0 + 46.0 + 86.0 * 2.0 + if narrow { 0.0 } else { 70.0 } + if show_build { build_w } else { 0.0 } + 60.0;
        let name_w = (avail - fixed_cols).clamp(120.0, 320.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            header(ui, app, "TIER", Sort::Tier, 44.0);
            fixed(ui, 46.0 + name_w, 20.0, |ui| {
                ui.label(semi("CHAMPION", 12.0).color(DIM));
            });
            if show_build {
                fixed(ui, build_w, 20.0, |ui| {
                    ui.label(semi("CORE BUILD", 12.0).color(DIM));
                });
            }
            header(ui, app, "WIN RATE", Sort::WinRate, 86.0);
            header(ui, app, "PICK RATE", Sort::PickRate, 86.0);
            if !narrow {
                header(ui, app, "GAMES", Sort::Games, 70.0);
            }
        });
        ui.separator();
        if order.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(if q.is_empty() { "No champions with enough games for this role yet." } else { "No champions match your search." }).color(SUB));
            ui.add_space(8.0);
        }
        let mut clicked = None;
        for &i in &order {
            let r = &rows[i];
            let resp = row_button(ui, 52.0, false, |ui| {
                fixed(ui, 44.0, 40.0, |ui| tier_badge(ui, r.tier));
                portrait(ui, &stat.champ_icon(&r.champ), 38.0);
                ui.add_space(2.0);
                fixed(ui, name_w, 40.0, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(semi(&r.name, 16.0)).truncate());
                        ui.label(RichText::new(pos_name(&r.role)).small().color(DIM));
                    });
                });
                if show_build {
                    fixed(ui, build_w, 40.0, |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if let Some(u) = r.keystone.and_then(|k| stat.rune_icon(k)) {
                            img(ui, &u, 30.0).on_hover_text(stat.rune_name(r.keystone.unwrap_or(0)));
                            ui.add_space(4.0);
                        }
                        for &id in &r.core {
                            item_icon(ui, stat, id, 30.0, false);
                        }
                    });
                }
                fixed(ui, 86.0, 40.0, |ui| {
                    ui.label(bold(format!("{:.1}%", r.wr), 16.0).color(wr_color(r.wr, r.games)));
                });
                fixed(ui, 86.0, 40.0, |ui| {
                    ui.label(RichText::new(format!("{:.1}%", r.pick)).color(SUB));
                });
                if !narrow {
                    fixed(ui, 70.0, 40.0, |ui| {
                        ui.label(RichText::new(r.games.to_string()).color(SUB));
                    });
                }
            });
            if resp.clicked() {
                clicked = Some((r.champ.clone(), r.role.clone()));
            }
        }
        if let Some(c) = clicked {
            app.browse = Some(c);
        }
    });
    ui.label(
        RichText::new("Tiers rank win rate adjusted for sample size within the current filter. Small samples sit near 50%.")
            .small()
            .color(DIM),
    );
}

fn detail(app: &mut App, ui: &mut egui::Ui, stat: &Static) {
    let Some((champ, mut role)) = app.browse.clone() else { return };

    if ui.add(egui::Button::new(semi("\u{2190}  All champions", 14.5)).frame(false)).clicked() {
        app.browse = None;
        return;
    }
    ui.add_space(6.0);

    let roles: Vec<(String, u32)> = {
        let mut r: Vec<(String, u32)> = app
            .builds
            .as_ref()
            .and_then(|b| b.champions.get(&champ))
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.games)).collect())
            .unwrap_or_default();
        r.sort_by_key(|(k, _)| pos_order(k));
        r
    };
    if role.is_empty() || !roles.iter().any(|(k, _)| *k == role) {
        if let Some((k, _)) = roles.iter().max_by_key(|(_, g)| *g) {
            role = k.clone();
            app.browse = Some((champ.clone(), role.clone()));
        }
    }

    // Hero header.
    let total = app.builds.as_ref().map_or(1, |b| b.matches.max(1));
    let b = app.builds.as_ref().and_then(|bf| bf.champions.get(&champ)).and_then(|m| m.get(&role));
    let tiles = |ui: &mut egui::Ui, b: &lolc::builds::RoleBuild| {
        let wr = b.wins as f32 * 100.0 / b.games.max(1) as f32;
        stat_tile(ui, "Win rate", &format!("{wr:.1}%"), wr_color(wr, b.games));
        stat_tile(ui, "Pick rate", &format!("{:.1}%", b.games as f32 * 100.0 / total as f32), TEXT);
        stat_tile(ui, "Games", &b.games.to_string(), TEXT);
    };
    card(ui, None, |ui| {
        let w = ui.available_width();
        let wide = w >= 720.0;
        ui.horizontal(|ui| {
            let start = ui.cursor().left();
            img(ui, &stat.champ_icon(&champ), 88.0);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(bold(stat.champ_name(&champ), 30.0));
                ui.horizontal_wrapped(|ui| {
                    for (k, games) in &roles {
                        let on = *k == role;
                        let btn = egui::Button::new(semi(pos_name(k), 14.0).color(if on { BG } else { SUB }))
                            .fill(if on { ACCENT } else { CARD_HI })
                            .corner_radius(egui::CornerRadius::same(16));
                        if ui.add(btn).on_hover_text(format!("{games} games")).clicked() {
                            app.browse = Some((champ.clone(), k.clone()));
                        }
                    }
                });
            });
            // Wide: stat tiles on the right of the same row.
            if let (true, Some(b)) = (wide, b) {
                let used = ui.cursor().left() - start;
                ui.add_space((w - used - 350.0).max(12.0));
                tiles(ui, b);
            }
        });
        if let (false, Some(b)) = (wide, b) {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| tiles(ui, b));
        }
    });

    match b {
        Some(b) => {
            let b = b.clone();
            super::build::panel(ui, stat, &b, &[]);
        }
        None => super::build::missing(ui, stat, app.builds.as_ref(), &champ),
    }
}
