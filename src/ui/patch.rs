//! Patch notes page, plus the "changes in this game / draft" card.

use super::theme::*;
use super::widgets::*;
use crate::App;
use eframe::egui::{self, RichText};
use lolc::ddragon::Static;
use lolc::patch::PatchNotes;

fn icon_for(stat: &Static, heading: &str) -> Option<String> {
    stat.resolve_champ(heading, &heading.replace([' ', '\'', '.'], ""))
        .map(|id| stat.champ_icon(&id))
}

pub fn show(app: &mut App, ui: &mut egui::Ui, stat: &Static, notes: Option<&PatchNotes>, err: Option<&str>, retry: &mut bool) {
    let Some(n) = notes else {
        page_header(ui, "Patch notes", "", |_| {});
        match err {
            Some(e) => error_card(ui, "Couldn't load patch notes", e, || *retry = true),
            None => loading(ui, "Loading the latest patch notes..."),
        }
        return;
    };
    page_header(ui, &n.title, &format!("{} champion and item changes", n.changes.len()), |ui| {
        if ui.button(semi("Open full notes  \u{2197}", 14.5)).on_hover_text(&n.url).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&n.url));
        }
    });
    if n.changes.is_empty() {
        card(ui, None, |ui| {
            ui.label(RichText::new("No champion or item changes found in these notes.").color(SUB));
        });
        return;
    }

    if ui.available_width() < 760.0 {
        // Narrow: expandable list.
        card(ui, None, |ui| {
            for (i, (h, body)) in n.changes.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                patch_entry(ui, ("pn", h), i == 0, icon_for(stat, h), h, None, body);
            }
        });
        return;
    }

    // Wide: list on the left, selected change on the right.
    let sel = app
        .patch_sel
        .clone()
        .filter(|s| n.changes.iter().any(|(h, _)| h == s))
        .unwrap_or_else(|| n.changes[0].0.clone());
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(250.0);
            card(ui, None, |ui| {
                for (h, _) in &n.changes {
                    let on = *h == sel;
                    let r = row_button(ui, 44.0, on, |ui| {
                        match icon_for(stat, h) {
                            Some(u) => {
                                img(ui, &u, 30.0);
                            }
                            None => {
                                empty_slot(ui, 30.0);
                            }
                        }
                        ui.add(egui::Label::new(semi(h, 15.0).color(if on { TEXT } else { SUB })).truncate());
                    });
                    if r.clicked() {
                        app.patch_sel = Some(h.clone());
                    }
                }
            });
        });
        ui.vertical(|ui| {
            let Some((h, body)) = n.changes.iter().find(|(h, _)| *h == sel) else { return };
            card(ui, None, |ui| {
                ui.horizontal(|ui| {
                    match icon_for(stat, h) {
                        Some(u) => {
                            img(ui, &u, 56.0);
                        }
                        None => {
                            empty_slot(ui, 56.0);
                        }
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(bold(h, 26.0));
                        let kind = if icon_for(stat, h).is_some() { "Champion" } else { "Item / system" };
                        ui.label(RichText::new(kind).color(DIM));
                    });
                });
                ui.add_space(6.0);
                patch_body(ui, body);
            });
        });
    });
}

/// Changes for a set of champions: (ddragon id, is ally, open by default).
pub fn changes_card(ui: &mut egui::Ui, stat: &Static, notes: Option<&PatchNotes>, champs: &[(String, bool, bool)], where_: &str) {
    let Some(n) = notes else { return };
    let hits: Vec<_> = champs
        .iter()
        .filter_map(|(id, ally, focus)| {
            let name = stat.champ_name(id);
            n.find(&name).map(|body| (id, name, *ally, *focus, body))
        })
        .collect();
    card(ui, Some(&format!("{} changes {where_}", n.title)), |ui| {
        if hits.is_empty() {
            ui.label(RichText::new("None of these champions changed this patch.").color(SUB));
        }
        for (id, name, ally, focus, body) in hits {
            let tag = if ally { ("Ally", BLUE) } else { ("Enemy", RED) };
            patch_entry(ui, ("pc", id), focus, Some(stat.champ_icon(id)), &name, Some(tag), body);
        }
    });
}
