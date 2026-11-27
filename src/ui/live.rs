//! Live page: your game, read from the Live Client Data API.

use super::theme::*;
use super::widgets::*;
use crate::{App, Page};
use eframe::egui::{self, RichText};
use lolc::ddragon::Static;
use lolc::live::{AllGameData, Player};
use lolc::patch::PatchNotes;

pub fn show(app: &mut App, ui: &mut egui::Ui, game: Option<&AllGameData>, stat: &Static, notes: Option<&PatchNotes>) {
    let Some(g) = game else {
        empty(app, ui);
        return;
    };
    let clock = clock(g.game_data.game_time);
    page_header(ui, "Live game", mode_name(&g.game_data.game_mode), |ui| {
        pill(ui, &format!("\u{25cf} LIVE  {clock}"), GOOD, CARD_HI);
    });

    let Some(me) = g.me() else {
        card(ui, None, |ui| ui.label("In game, but your player wasn't found (spectating?)."));
        scoreboard(ui, g, stat);
        return;
    };
    let my_id = stat.resolve_champ(&me.champion_name, me.raw_key()).unwrap_or_default();
    let owned: Vec<u32> = me.items.iter().map(|i| i.item_id).collect();

    if ui.available_width() >= 900.0 {
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            me_card(app, l, g, stat, me, &my_id);
            if let Some(o) = g.lane_opponent() {
                lane_card(l, stat, me, o);
            }
            scoreboard(l, g, stat);
            patch_changes(l, g, stat, notes);
            build_section(app, r, stat, &my_id, &me.position, &owned);
        });
    } else {
        me_card(app, ui, g, stat, me, &my_id);
        if let Some(o) = g.lane_opponent() {
            lane_card(ui, stat, me, o);
        }
        build_section(app, ui, stat, &my_id, &me.position, &owned);
        scoreboard(ui, g, stat);
        patch_changes(ui, g, stat, notes);
    }
}

fn empty(app: &mut App, ui: &mut egui::Ui) {
    page_header(ui, "Live game", "Fills in automatically once your game loads", |_| {});
    card(ui, None, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            ui.label(bold("No game running", 24.0));
            ui.add_space(4.0);
            ui.label(RichText::new("Queue up. Champ select and your live game show here automatically.").color(SUB));
            ui.add_space(10.0);
            let client = lolc::lcu::CLIENT_UP.load(std::sync::atomic::Ordering::Relaxed);
            ui.horizontal(|ui| {
                let label = if client { "League client connected" } else { "League client not running" };
                let w = 200.0;
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, if client { GOOD } else { DIM });
                ui.label(RichText::new(label).color(if client { SUB } else { DIM }));
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let w = 150.0 * 2.0 + ui.spacing().item_spacing.x;
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                if ui.add_sized([150.0, 36.0], egui::Button::new(semi("Browse builds", 15.0))).clicked() {
                    app.page = Page::Builds;
                }
                if ui.add_sized([150.0, 36.0], egui::Button::new(semi("Patch notes", 15.0))).clicked() {
                    app.page = Page::Patch;
                }
            });
            ui.add_space(24.0);
        });
    });
}

fn build_section(app: &App, ui: &mut egui::Ui, stat: &Static, champ: &str, pos: &str, owned: &[u32]) {
    match app.builds.as_ref().and_then(|b| b.get(champ, pos)) {
        Some((role, b)) => {
            ui.horizontal(|ui| {
                ui.label(bold(format!("{} build", stat.champ_name(champ)), 20.0));
                pill(ui, pos_name(role), SUB, CARD_HI);
                ui.label(RichText::new(format!("{} games", b.games)).color(DIM));
            });
            ui.add_space(6.0);
            super::build::panel(ui, stat, b, owned);
        }
        None => super::build::missing(ui, stat, app.builds.as_ref(), champ),
    }
}

fn me_card(app: &mut App, ui: &mut egui::Ui, g: &AllGameData, stat: &Static, me: &Player, my_id: &str) {
    let t = g.game_data.game_time;
    let cs = me.scores.creep_score as f64;
    // Minions reach lane at ~1:05, so pace is measured from there.
    let target = app.cs_target as f64 * ((t - 65.0) / 60.0).max(0.0);
    let diff = cs - target;
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            portrait(ui, &stat.champ_icon(my_id), 72.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(bold(&me.champion_name, 26.0));
                ui.label(RichText::new(format!("{} {DOT} Level {}", pos_name(&me.position), me.level)).color(SUB));
                ui.horizontal(|ui| {
                    kda(ui, me, 18.0);
                    ui.add_space(8.0);
                    ui.label(bold(format!("{:.0}", g.active_player.current_gold), 18.0).color(GOLD));
                    ui.label(RichText::new("gold").color(DIM));
                });
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(bold(format!("{cs:.0}"), 44.0));
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(semi(format!("CS {DOT} {:.1} / min", cs / (t / 60.0).max(0.5)), 16.0).color(SUB));
                ui.label(
                    semi(format!("{:+.0} vs {:.1}/min target", diff, app.cs_target), 15.0)
                        .color(if diff >= 0.0 { GOOD } else { BAD }),
                );
            });
        });
        let frac = if target > 0.0 { (cs / target).min(1.0) as f32 } else { 1.0 };
        ui.add(
            egui::ProgressBar::new(frac)
                .desired_height(6.0)
                .corner_radius(3)
                .fill(if diff >= 0.0 { GOOD } else { BAD }),
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new("CS target").small().color(DIM));
            ui.spacing_mut().slider_width = 110.0;
            ui.add(egui::Slider::new(&mut app.cs_target, 5.0..=11.0).step_by(0.5).fixed_decimals(1).suffix(" /min"));
        });
        ui.add_space(8.0);
        item_slots(ui, stat, &me.items, 40.0);
    });
}

fn lane_card(ui: &mut egui::Ui, stat: &Static, me: &Player, o: &Player) {
    let oid = stat.resolve_champ(&o.champion_name, o.raw_key()).unwrap_or_default();
    let mine = stat.items_value(me.items.iter().map(|i| (i.item_id, i.count)));
    let theirs = stat.items_value(o.items.iter().map(|i| (i.item_id, i.count)));
    card(ui, Some("Lane opponent"), |ui| {
        ui.horizontal(|ui| {
            portrait(ui, &stat.champ_icon(&oid), 52.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(bold(&o.champion_name, 20.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Lv {}", o.level)).color(SUB));
                    kda(ui, o, 15.5);
                    ui.label(RichText::new(format!("{} CS", o.scores.creep_score)).color(SUB));
                });
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            diff_pill(ui, "CS", me.scores.creep_score as i64 - o.scores.creep_score as i64);
            diff_pill(ui, "Item gold", mine as i64 - theirs as i64);
            diff_pill(ui, "Level", me.level as i64 - o.level as i64);
        });
        ui.add_space(8.0);
        item_slots(ui, stat, &o.items, 32.0);
    });
}

fn scoreboard(ui: &mut egui::Ui, g: &AllGameData, stat: &Static) {
    let me_id = g.me().map(|p| p.riot_id.clone()).unwrap_or_default();
    card(ui, Some("Scoreboard"), |ui| {
        let item = if ui.available_width() < 470.0 { 20.0 } else { 24.0 };
        for (team, label, color) in [("ORDER", "Blue team", BLUE), ("CHAOS", "Red team", RED)] {
            ui.label(semi(label, 14.0).color(color));
            let mut players: Vec<&Player> = g.all_players.iter().filter(|p| p.team == team).collect();
            players.sort_by_key(|p| pos_order(&p.position));
            for p in players {
                let id = stat.resolve_champ(&p.champion_name, p.raw_key()).unwrap_or_default();
                let mine = p.riot_id == me_id;
                let frame = egui::Frame::default()
                    .fill(if mine { CARD_HI } else { egui::Color32::TRANSPARENT })
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(6, 3));
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let r = portrait(ui, &stat.champ_icon(&id), 34.0);
                        if p.is_dead {
                            ui.painter().circle_filled(r.rect.center(), 17.0, egui::Color32::from_black_alpha(150));
                        }
                        fixed(ui, 108.0, 34.0, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let n = semi(&p.champion_name, 15.0);
                                ui.add(egui::Label::new(if mine { n.color(GOLD) } else { n }).truncate());
                                if p.is_dead {
                                    ui.label(RichText::new(format!("Lv {} {DOT} {:.0}s", p.level, p.respawn_timer)).small().color(BAD));
                                } else {
                                    ui.label(RichText::new(format!("Lv {}", p.level)).small().color(DIM));
                                }
                            });
                        });
                        fixed(ui, 66.0, 34.0, |ui| kda(ui, p, 14.5));
                        fixed(ui, 46.0, 34.0, |ui| {
                            ui.label(RichText::new(format!("{}", p.scores.creep_score)).color(SUB));
                        });
                        item_slots(ui, stat, &p.items, item);
                    });
                });
            }
            ui.add_space(6.0);
        }
    });
}

fn patch_changes(ui: &mut egui::Ui, g: &AllGameData, stat: &Static, notes: Option<&PatchNotes>) {
    let me = g.me();
    let opp = g.lane_opponent();
    let entries: Vec<(String, bool, bool)> = g
        .all_players
        .iter()
        .filter_map(|p| {
            let id = stat.resolve_champ(&p.champion_name, p.raw_key())?;
            let ally = me.is_some_and(|m| m.team == p.team);
            let focus = me.is_some_and(|m| std::ptr::eq(m, p)) || opp.is_some_and(|o| std::ptr::eq(o, p));
            Some((id, ally, focus))
        })
        .collect();
    super::patch::changes_card(ui, stat, notes, &entries, "in this game");
}

pub fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn mode_name(m: &str) -> &str {
    match m {
        "CLASSIC" => "Summoner's Rift",
        "ARAM" => "ARAM",
        "CHERRY" => "Arena",
        "PRACTICETOOL" => "Practice Tool",
        o => o,
    }
}
