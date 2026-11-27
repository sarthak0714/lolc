//! Champ select page (League client LCU API).

use super::theme::*;
use super::widgets::*;
use crate::App;
use eframe::egui::{self, Color32, RichText, Vec2};
use lolc::ddragon::Static;
use lolc::lcu::{ChampSelect, Pick};
use lolc::patch::PatchNotes;

pub fn show(app: &mut App, ui: &mut egui::Ui, cs: Option<&ChampSelect>, stat: &Static, notes: Option<&PatchNotes>) {
    let Some(c) = cs else {
        page_header(ui, "Champ select", "Builds for your pick show here during champ select", |_| {});
        card(ui, None, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(bold("Not in champ select", 22.0));
                ui.label(RichText::new("Hover a champion in the client and its build appears here.").color(SUB));
                ui.add_space(20.0);
            });
        });
        return;
    };
    page_header(ui, "Champ select", phase_name(&c.phase), |ui| {
        let secs = (c.time_left_ms / 1000.0).max(0.0);
        pill(ui, &format!("{secs:.0}s"), if secs < 10.0 { BAD } else { TEXT }, CARD_HI);
    });

    let me = c.me();
    let my_champ = me.and_then(|p| stat.champ_by_num(p.champion_id));
    let my_pos = me.map_or("", |p| p.position.as_str());

    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            match my_champ {
                Some(ch) => {
                    portrait(ui, &stat.champ_icon(&ch.id), 72.0);
                }
                None => {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(72.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 36.0, SLOT);
                }
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let name = my_champ.map_or("Pick a champion".to_string(), |ch| ch.name.clone());
                ui.label(bold(name, 26.0));
                ui.horizontal(|ui| {
                    pill(ui, pos_name(my_pos), SUB, CARD_HI);
                    match me {
                        Some(p) if p.locked => pill(ui, "Locked in", GOOD, CARD_HI),
                        Some(p) if p.champion_id != 0 => pill(ui, "Hovering", GOLD, CARD_HI),
                        _ => {}
                    }
                });
            });
        });
    });

    let opp = c
        .enemies
        .iter()
        .find(|p| !my_pos.is_empty() && p.position == my_pos && p.champion_id != 0)
        .and_then(|p| stat.champ_by_num(p.champion_id));

    let teams = |ui: &mut egui::Ui| {
        card(ui, Some("Teams"), |ui| {
            ui.columns(2, |cols| {
                let [left, right] = cols else { return };
                team(left, stat, &c.allies, "Your team", BLUE);
                team(right, stat, &c.enemies, "Enemy team", RED);
            });
            if !c.bans.is_empty() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Bans").color(DIM));
                    for &b in &c.bans {
                        if let Some(ch) = stat.champ_by_num(b) {
                            let r = portrait(ui, &stat.champ_icon(&ch.id), 28.0).on_hover_text(&ch.name);
                            ui.painter().line_segment(
                                [r.rect.left_bottom(), r.rect.right_top()],
                                egui::Stroke::new(2.0, BAD),
                            );
                        }
                    }
                });
            }
        });
    };

    let entries: Vec<(String, bool, bool)> = c
        .allies
        .iter()
        .map(|p| (p, true))
        .chain(c.enemies.iter().map(|p| (p, false)))
        .filter_map(|(p, ally)| {
            let ch = stat.champ_by_num(p.champion_id)?;
            let focus = p.is_me || opp.is_some_and(|o| o.id == ch.id);
            Some((ch.id.clone(), ally, focus))
        })
        .collect();

    let build = |ui: &mut egui::Ui| {
        if let Some(ch) = my_champ {
            match app.builds.as_ref().and_then(|b| b.get(&ch.id, my_pos)) {
                Some((role, b)) => {
                    ui.horizontal(|ui| {
                        ui.label(bold(format!("{} build", ch.name), 20.0));
                        pill(ui, pos_name(role), SUB, CARD_HI);
                        ui.label(RichText::new(format!("{} games", b.games)).color(DIM));
                    });
                    ui.add_space(6.0);
                    super::build::panel(ui, stat, b, &[]);
                }
                None => super::build::missing(ui, stat, app.builds.as_ref(), &ch.id),
            }
        }
    };

    if ui.available_width() >= 900.0 {
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            teams(l);
            super::patch::changes_card(l, stat, notes, &entries, "in this draft");
            build(r);
        });
    } else {
        build(ui);
        teams(ui);
        super::patch::changes_card(ui, stat, notes, &entries, "in this draft");
    }
}

fn team(ui: &mut egui::Ui, stat: &Static, picks: &[Pick], label: &str, color: Color32) {
    ui.label(semi(label, 14.0).color(color));
    for p in picks {
        ui.horizontal(|ui| {
            match stat.champ_by_num(p.champion_id) {
                Some(ch) => {
                    let r = portrait(ui, &stat.champ_icon(&ch.id), 36.0);
                    if !p.locked {
                        ui.painter().circle_filled(r.rect.center(), 18.0, Color32::from_black_alpha(130));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let n = semi(&ch.name, 15.0);
                        ui.label(if p.is_me { n.color(GOLD) } else if p.locked { n } else { n.color(SUB) });
                        let sub = match (p.position.is_empty(), p.locked) {
                            (false, true) => pos_name(&p.position).to_string(),
                            (false, false) => format!("{} {DOT} hovering", pos_name(&p.position)),
                            (true, true) => String::new(),
                            (true, false) => "hovering".into(),
                        };
                        if !sub.is_empty() {
                            ui.label(RichText::new(sub).small().color(DIM));
                        }
                    });
                }
                None => {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 18.0, SLOT);
                    ui.label(RichText::new(if p.position.is_empty() { "Picking..." } else { pos_name(&p.position) }).color(DIM));
                }
            }
        });
    }
}

fn phase_name(p: &str) -> &str {
    match p {
        "PLANNING" => "Declaring intent",
        "BAN_PICK" => "Pick & ban",
        "FINALIZATION" => "Finalizing",
        "GAME_STARTING" => "Game starting",
        o => o,
    }
}
