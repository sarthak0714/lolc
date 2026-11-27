#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Keep this file ASCII-only: non-ASCII glyphs are written as \u{..} escapes.

mod ui;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use lolc::builds::BuildsFile;
use lolc::ddragon::Static;
use lolc::patch::PatchNotes;
use std::sync::{Arc, Mutex};
use ui::theme::*;

type Slot<T> = Arc<Mutex<Option<Result<T, String>>>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Live,
    Draft,
    Builds,
    Patch,
}

/// What the game / client is doing right now; used to auto-switch pages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detected {
    Idle,
    Draft,
    Game,
}

fn main() -> eframe::Result {
    // Debug: LOLC_SIZE=600x1000 sets the starting window size.
    let size = std::env::var("LOLC_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([620.0, 1000.0]);
    let debug = std::env::var_os("LOLC_SHOT").is_some();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("lolc")
            .with_app_id("lolc")
            .with_inner_size(size)
            .with_min_inner_size([460.0, 480.0]),
        vsync: true,
        // Remember window size / position between runs (not for debug screenshots).
        persist_window: !debug,
        ..Default::default()
    };
    eframe::run_native("lolc", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// Saved between runs via eframe's storage.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    /// 0 = automatic (bigger on large monitors)
    zoom: f32,
    cs_target: f32,
    on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { zoom: 0.0, cs_target: 8.0, on_top: false }
    }
}

/// Content never gets wider than this; it's centred on big windows.
const MAX_CONTENT: f32 = 1180.0;

pub struct App {
    live: lolc::live::Shared,
    stat: Slot<Static>,
    patch: Slot<PatchNotes>,
    pub builds: Option<BuildsFile>,
    pub cs_target: f32,
    on_top: bool,
    shot: Option<(std::path::PathBuf, std::time::Instant, bool)>,
    champ_select: lolc::lcu::Shared,
    pub sync: lolc::sync::Shared,
    pub page: Page,
    detected: Detected,
    /// Builds page state
    pub search: String,
    pub role_filter: String,
    pub browse: Option<(String, String)>,
    pub sort: ui::builds::Sort,
    pub patch_sel: Option<String>,
    /// UI scale: 0 = auto
    zoom: f32,
    auto_zoom: Option<f32>,
    apply_on_top: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        install(&cc.egui_ctx);

        let live: lolc::live::Shared = Default::default();
        lolc::live::spawn(live.clone(), cc.egui_ctx.clone());
        let champ_select: lolc::lcu::Shared = Default::default();
        lolc::lcu::spawn(champ_select.clone(), cc.egui_ctx.clone());
        let sync: lolc::sync::Shared = Default::default();
        lolc::sync::spawn(sync.clone(), cc.egui_ctx.clone());

        let stat: Slot<Static> = Default::default();
        let patch: Slot<PatchNotes> = Default::default();
        spawn_loaders(&stat, &patch, &cc.egui_ctx);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let debug = std::env::var_os("LOLC_SHOT").is_some();
        let settings: Settings = if debug {
            Settings::default()
        } else {
            cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default()
        };

        // Debug: LOLC_PAGE=builds|patch|draft|live, LOLC_BROWSE=Ahri opens a champion.
        let page = match std::env::var("LOLC_PAGE").unwrap_or_default().as_str() {
            "builds" => Page::Builds,
            "patch" => Page::Patch,
            "draft" => Page::Draft,
            _ => Page::Live,
        };
        let browse = std::env::var("LOLC_BROWSE").ok().map(|c| (c, String::new()));

        Self {
            live,
            stat,
            patch,
            builds: BuildsFile::load(),
            cs_target: settings.cs_target,
            on_top: settings.on_top,
            apply_on_top: settings.on_top,
            zoom: settings.zoom,
            auto_zoom: None,
            sort: ui::builds::Sort::Tier,
            patch_sel: None,
            shot: std::env::var_os("LOLC_SHOT").map(|p| (p.into(), std::time::Instant::now(), false)),
            champ_select,
            sync,
            page,
            detected: Detected::Idle,
            search: String::new(),
            role_filter: String::new(),
            browse,
        }
    }

    /// Retry loading champion data and patch notes after an error.
    pub fn retry_static(&self, ctx: &egui::Context) {
        *self.stat.lock().unwrap() = None;
        *self.patch.lock().unwrap() = None;
        spawn_loaders(&self.stat, &self.patch, ctx);
    }

    /// Current UI scale (explicit, or auto from monitor size).
    fn zoom_target(&mut self, ctx: &egui::Context) -> f32 {
        if self.zoom > 0.0 {
            return self.zoom;
        }
        if self.auto_zoom.is_none() {
            // Decide once from the monitor size (points at 1.0 zoom).
            let w = ctx.input(|i| i.viewport().monitor_size).map(|s| s.x * ctx.zoom_factor());
            if let Some(w) = w {
                self.auto_zoom = Some(if w >= 2400.0 {
                    1.2
                } else if w >= 1800.0 {
                    1.1
                } else {
                    1.0
                });
            }
        }
        self.auto_zoom.unwrap_or(1.0)
    }

    /// Server sync if configured, else reload the local file.
    pub fn refresh_builds(&mut self) {
        let mut s = self.sync.lock().unwrap();
        if s.enabled {
            s.force = true;
        } else {
            drop(s);
            self.builds = BuildsFile::load();
        }
    }

    /// Debug: LOLC_SHOT=out.png saves a screenshot of the window after 6s, then exits.
    fn debug_shot(&mut self, ctx: &egui::Context) {
        let Some((path, start, sent)) = &mut self.shot else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        if !*sent && start.elapsed().as_secs() >= 6 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            *sent = true;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buf.save(&*path);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn spawn_loaders(stat: &Slot<Static>, patch: &Slot<PatchNotes>, ctx: &egui::Context) {
    let (stat, patch, ctx) = (stat.clone(), patch.clone(), ctx.clone());
    std::thread::spawn(move || {
        let agent = lolc::net::web_agent();
        *stat.lock().unwrap() = Some(lolc::ddragon::load(&agent));
        ctx.request_repaint();
        *patch.lock().unwrap() = Some(lolc::patch::load(&agent));
        ctx.request_repaint();
    });
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.shot.is_some() {
            return;
        }
        let s = Settings { zoom: self.zoom, cs_target: self.cs_target, on_top: self.on_top };
        eframe::set_value(storage, eframe::APP_KEY, &s);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.debug_shot(ctx);
        let z = self.zoom_target(ctx);
        if (ctx.zoom_factor() - z).abs() > 0.001 {
            ctx.set_zoom_factor(z);
        }
        if std::mem::take(&mut self.apply_on_top) {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        }
        if std::mem::take(&mut self.sync.lock().unwrap().new_data) {
            self.builds = BuildsFile::load();
        }
        let game = self.live.lock().unwrap().clone();
        // In game wins over champ select (the LCU session can linger briefly).
        let cs = if game.is_none() { self.champ_select.lock().unwrap().clone() } else { None };

        // Jump to the relevant page when the state changes; manual nav still works.
        let det = match (&game, &cs) {
            (Some(_), _) => Detected::Game,
            (None, Some(_)) => Detected::Draft,
            _ => Detected::Idle,
        };
        if det != self.detected {
            self.detected = det;
            match det {
                Detected::Game => self.page = Page::Live,
                Detected::Draft => self.page = Page::Draft,
                Detected::Idle => {}
            }
        }

        let (stat_arc, patch_arc) = (self.stat.clone(), self.patch.clone());
        let stat_guard = stat_arc.lock().unwrap();
        let stat = stat_guard.as_ref().and_then(|r| r.as_ref().ok());
        let stat_err = stat_guard.as_ref().and_then(|r| r.as_ref().err()).cloned();
        let patch_guard = patch_arc.lock().unwrap();
        let notes = patch_guard.as_ref().and_then(|r| r.as_ref().ok());
        let patch_err = patch_guard.as_ref().and_then(|r| r.as_ref().err()).cloned();

        self.rail(ctx, det, stat, notes);

        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.page as u8)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // Centred column with a max width, so big windows don't stretch everything.
                        let avail = ui.available_width() - 44.0;
                        let w = avail.min(MAX_CONTENT);
                        let pad = 22.0 + ((avail - w) / 2.0).max(0.0);
                        ui.add_space(20.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                if let Some(e) = &stat_err {
                                    ui::widgets::error_card(
                                        ui,
                                        "Couldn't load champion data",
                                        &format!("{e}\nCheck your internet connection."),
                                        || self.retry_static(ctx),
                                    );
                                    return;
                                }
                                let Some(stat) = stat else {
                                    ui::widgets::loading(ui, "Loading champion and item data...");
                                    return;
                                };
                                match self.page {
                                    Page::Live => ui::live::show(self, ui, game.as_ref(), stat, notes),
                                    Page::Draft => ui::draft::show(self, ui, cs.as_ref(), stat, notes),
                                    Page::Builds => ui::builds::show(self, ui, stat),
                                    Page::Patch => {
                                        let mut retry = false;
                                        ui::patch::show(self, ui, stat, notes, patch_err.as_deref(), &mut retry);
                                        if retry {
                                            self.retry_static(ctx);
                                        }
                                    }
                                }
                            });
                        });
                        ui.add_space(24.0);
                    });
            });
    }
}

// ---------------------------------------------------------------- sidebar

impl App {
    fn rail(&mut self, ctx: &egui::Context, det: Detected, stat: Option<&Static>, notes: Option<&PatchNotes>) {
        egui::SidePanel::left("rail")
            .exact_width(90.0)
            .resizable(false)
            .frame(egui::Frame::default().fill(RAIL).stroke(Stroke::new(1.0, BORDER)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.add_space(16.0);
                ui.vertical_centered(|ui| ui.label(bold("lolc", 20.0).color(TEXT)));
                ui.add_space(18.0);

                for (page, label, icon) in [
                    (Page::Live, "Live", Icon::Live),
                    (Page::Draft, "Draft", Icon::Draft),
                    (Page::Builds, "Builds", Icon::Builds),
                    (Page::Patch, "Patch", Icon::Patch),
                ] {
                    let badge = match page {
                        Page::Live => det == Detected::Game,
                        Page::Draft => det == Detected::Draft,
                        _ => false,
                    };
                    if nav_button(ui, label, icon, self.page == page, badge).clicked() {
                        // Clicking Builds while already there returns to the list.
                        if page == Page::Builds && self.page == Page::Builds {
                            self.browse = None;
                        }
                        self.page = page;
                    }
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    if let Some(s) = stat {
                        ui.label(egui::RichText::new(&s.version).size(11.5).color(DIM));
                    }
                    if let Some(n) = notes {
                        ui.label(egui::RichText::new(&n.title).size(11.5).color(DIM));
                    }
                    // Text size: A- [100%] A+  (click the % to go back to auto).
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.spacing_mut().button_padding = Vec2::new(3.0, 1.0);
                        ui.add_space(6.0);
                        let cur = if self.zoom > 0.0 { self.zoom } else { self.auto_zoom.unwrap_or(1.0) };
                        let small = |t: &str| egui::Button::new(egui::RichText::new(t).size(11.5).color(SUB)).fill(CARD_HI).min_size(Vec2::new(24.0, 22.0));
                        if ui.add(small("A-")).on_hover_text("Smaller text").clicked() {
                            self.zoom = (cur - 0.1).max(0.8);
                        }
                        let label = egui::RichText::new(format!("{:.0}%", cur * 100.0)).size(11.0).color(if self.zoom > 0.0 { TEXT } else { DIM });
                        if ui.add(egui::Button::new(label).frame(false)).on_hover_text("Text size (click for automatic)").clicked() {
                            self.zoom = 0.0;
                        }
                        if ui.add(small("A+")).on_hover_text("Bigger text").clicked() {
                            self.zoom = (cur + 0.1).min(1.6);
                        }
                    });
                    ui.add_space(6.0);

                    // Status lights.
                    let (enabled, err, ok, src) = {
                        let s = self.sync.lock().unwrap();
                        (s.enabled, s.error.clone(), s.last_ok, s.source.clone())
                    };
                    if enabled {
                        let (c, tip) = match (&err, ok) {
                            (Some(e), _) => (BAD, format!("Builds ({src}): {e}")),
                            (None, Some(t)) => (GOOD, format!("Builds synced from {src} {} min ago", t.elapsed().as_secs() / 60)),
                            (None, None) => (DIM, format!("Connecting to {src}...")),
                        };
                        status_light(ui, "Sync", c, &tip);
                    }
                    let game_on = det == Detected::Game;
                    status_light(
                        ui,
                        "Game",
                        if game_on { GOOD } else { DIM },
                        if game_on { "Reading your live game" } else { "No game running" },
                    );
                    let client = lolc::lcu::CLIENT_UP.load(std::sync::atomic::Ordering::Relaxed);
                    status_light(
                        ui,
                        "Client",
                        if client { GOOD } else { DIM },
                        if client { "League client connected" } else { "League client not running" },
                    );
                    ui.add_space(8.0);
                    let pin_label = if self.on_top { "Pinned" } else { "Pin" };
                    ui.spacing_mut().button_padding = Vec2::new(4.0, 2.0);
                    let pin = egui::Button::new(egui::RichText::new(pin_label).size(13.0).color(if self.on_top { BG } else { SUB }))
                        .fill(if self.on_top { ACCENT } else { CARD_HI })
                        .min_size(Vec2::new(68.0, 26.0));
                    if ui.add(pin).on_hover_text("Keep this window above other windows").clicked() {
                        self.on_top = !self.on_top;
                        let lvl = if self.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
                        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(lvl));
                    }
                });
            });
    }
}

/// "( ) Label" status row for the sidebar footer.
fn status_light(ui: &mut egui::Ui, label: &str, color: Color32, tip: &str) {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(64.0, 16.0), Sense::hover());
    ui.painter().circle_filled(Pos2::new(r.left() + 8.0, r.center().y), 3.5, color);
    ui.painter().text(Pos2::new(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, label, egui::FontId::proportional(11.5), SUB);
    resp.on_hover_text(tip);
}

#[derive(Clone, Copy)]
enum Icon {
    Live,
    Draft,
    Builds,
    Patch,
}

/// Sidebar button: drawn icon + label, active bar on the left, optional dot.
fn nav_button(ui: &mut egui::Ui, label: &str, icon: Icon, active: bool, badge: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.0), Sense::click());
    let p = ui.painter();
    let inner = rect.shrink2(Vec2::new(8.0, 2.0));
    if active {
        p.rect_filled(inner, 10.0, CARD_HI);
        p.rect_filled(Rect::from_min_size(Pos2::new(rect.left(), inner.top() + 14.0), Vec2::new(3.0, inner.height() - 28.0)), 2.0, ACCENT);
    } else if resp.hovered() {
        p.rect_filled(inner, 10.0, CARD);
    }
    let col = if active { TEXT } else if resp.hovered() { SUB } else { DIM };
    let c = Pos2::new(rect.center().x, rect.top() + 23.0);
    draw_icon(p, icon, c, col);
    p.text(Pos2::new(rect.center().x, rect.top() + 46.0), Align2::CENTER_CENTER, label, font_semi(12.5), col);
    if badge {
        p.circle_filled(c + Vec2::new(13.0, -9.0), 4.0, GOOD);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_icon(p: &egui::Painter, icon: Icon, c: Pos2, col: Color32) {
    let s = Stroke::new(1.8, col);
    match icon {
        Icon::Live => {
            // Play triangle in a ring.
            p.circle_stroke(c, 10.0, s);
            p.add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(-3.0, -5.0), c + Vec2::new(5.5, 0.0), c + Vec2::new(-3.0, 5.0)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Draft => {
            // Two player cards.
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(-5.0, 0.0), Vec2::new(9.0, 16.0)), 2.0, s, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(6.0, 0.0), Vec2::new(9.0, 16.0)), 2.0, s, egui::StrokeKind::Middle);
        }
        Icon::Builds => {
            // 2x2 grid.
            for (dx, dy) in [(-5.5, -5.5), (5.5, -5.5), (-5.5, 5.5), (5.5, 5.5)] {
                p.rect_stroke(Rect::from_center_size(c + Vec2::new(dx, dy), Vec2::splat(8.0)), 2.0, s, egui::StrokeKind::Middle);
            }
        }
        Icon::Patch => {
            // Document with lines.
            p.rect_stroke(Rect::from_center_size(c, Vec2::new(16.0, 20.0)), 2.5, s, egui::StrokeKind::Middle);
            for dy in [-4.0, 0.0, 4.0] {
                p.line_segment([c + Vec2::new(-4.5, dy), c + Vec2::new(4.5, dy)], Stroke::new(1.5, col));
            }
        }
    }
}
