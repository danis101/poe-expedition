//! Okno aplikacji (egui): pula wykrytych rumorów z oceną logbooka, ustawienia i kalibracja.

use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use image::GrayImage;

use crate::capture;
use crate::config::Config;
use crate::db::{Database, Kind};
use crate::eval;
use crate::hotkeys::{self, Action, Hotkeys};
use crate::i18n::{tr, Lang, T};
use crate::matcher::{self, Detection};
use crate::scale_for;

struct Shot {
    image: GrayImage,
    monitor_height: u32,
}

enum Msg {
    Scanned { shot: Shot, scores: Vec<Detection>, elapsed: Duration },
    ScanFailed(String),
    Rescored { multiplier: f32, scores: Vec<Detection> },
}

#[derive(PartialEq)]
enum View {
    Main,
    Settings,
}

enum Status {
    Idle,
    Scanning,
    Done { found: usize, ms: u128 },
    Error(String),
}

pub struct App {
    db: Arc<Database>,
    cfg: Config,
    pool: BTreeSet<String>,
    status: Status,
    view: View,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    busy: bool,
    hotkeys: Option<Hotkeys>,
    hotkey_error: Option<String>,
    recording: Option<Action>,
    last_shot: Option<Arc<Shot>>,
    last_texture: Option<egui::TextureHandle>,
    calib_scores: Vec<Detection>,
    calib_multiplier: f32,
    rescoring: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        // Zawsze ciemny motyw – to nakładka nad grą, a kolory tierów są dobrane pod ciemne tło.
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let (tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        let (hotkeys, hotkey_error) = match Hotkeys::new(move || ctx.request_repaint()) {
            Ok(mut h) => {
                let err = h.set(&cfg.hotkey_scan, &cfg.hotkey_reset).err();
                (Some(h), err)
            }
            Err(e) => (None, Some(e)),
        };
        let auto_scan = std::env::var_os(TEST_IMAGE_ENV).is_some();
        let mut app = Self {
            db: Arc::new(Database::embedded()),
            calib_multiplier: cfg.scale_multiplier,
            cfg,
            pool: BTreeSet::new(),
            status: Status::Idle,
            view: View::Main,
            tx,
            rx,
            busy: false,
            hotkeys,
            hotkey_error,
            recording: None,
            last_shot: None,
            last_texture: None,
            calib_scores: Vec::new(),
            rescoring: false,
        };
        if auto_scan {
            app.start_scan(&cc.egui_ctx);
            if std::env::var("POE_LOGBOOK_TEST_VIEW").as_deref() == Ok("settings") {
                app.view = View::Settings;
            }
        }
        app
    }

    fn t(&self, key: T) -> &'static str {
        tr(self.cfg.lang, key)
    }

    fn save(&self) {
        if let Err(e) = self.cfg.save() {
            eprintln!("zapis ustawień: {e}");
        }
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = Status::Scanning;
        let (db, tx, ctx) = (self.db.clone(), self.tx.clone(), ctx.clone());
        let (area, multiplier) = (self.cfg.area, self.cfg.scale_multiplier);
        std::thread::spawn(move || {
            let t = Instant::now();
            let msg = match test_image().unwrap_or_else(|| capture::capture_around_cursor(area)) {
                Ok(c) => {
                    let scores = matcher::score_all(&db, &c.image, scale_for(c.monitor_height, multiplier));
                    Msg::Scanned {
                        shot: Shot { image: c.image, monitor_height: c.monitor_height },
                        scores,
                        elapsed: t.elapsed(),
                    }
                }
                Err(e) => Msg::ScanFailed(e.to_string()),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    /// Ponowne dopasowanie ostatniego zrzutu przy innej korekcie skali (kalibracja).
    fn start_rescore(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.last_shot.clone() else { return };
        if self.rescoring {
            return;
        }
        self.rescoring = true;
        let (db, tx, ctx) = (self.db.clone(), self.tx.clone(), ctx.clone());
        let multiplier = self.cfg.scale_multiplier;
        std::thread::spawn(move || {
            let scores = matcher::score_all(&db, &shot.image, scale_for(shot.monitor_height, multiplier));
            let _ = tx.send(Msg::Rescored { multiplier, scores });
            ctx.request_repaint();
        });
    }

    fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Scanned { shot, scores, elapsed } => {
                    self.busy = false;
                    let found: Vec<&str> =
                        scores.iter().filter(|d| d.score >= matcher::DEFAULT_THRESHOLD).map(|d| d.name).collect();
                    self.pool.extend(found.iter().map(|s| s.to_string()));
                    self.status = Status::Done { found: found.len(), ms: elapsed.as_millis() };
                    let img = &shot.image;
                    let color = egui::ColorImage::from_gray([img.width() as usize, img.height() as usize], img.as_raw());
                    self.last_texture = Some(ctx.load_texture("last-capture", color, egui::TextureOptions::LINEAR));
                    self.calib_scores = scores;
                    self.calib_multiplier = self.cfg.scale_multiplier;
                    self.last_shot = Some(Arc::new(shot));
                }
                Msg::ScanFailed(e) => {
                    self.busy = false;
                    self.status = Status::Error(e);
                }
                Msg::Rescored { multiplier, scores } => {
                    self.rescoring = false;
                    self.calib_scores = scores;
                    self.calib_multiplier = multiplier;
                }
            }
        }
        // Suwak przesunięty w trakcie liczenia – policz jeszcze raz dla aktualnej wartości
        if !self.rescoring && self.last_shot.is_some() && (self.calib_multiplier - self.cfg.scale_multiplier).abs() > 1e-4 {
            self.start_rescore(ctx);
        }
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        let actions = self.hotkeys.as_ref().map(|h| h.poll()).unwrap_or_default();
        if self.recording.is_some() {
            return; // podczas nagrywania nowego skrótu ignorujemy stare
        }
        for a in actions {
            match a {
                Action::Scan => self.start_scan(ctx),
                Action::Reset => self.reset(),
            }
        }
    }

    fn reset(&mut self) {
        self.pool.clear();
        self.status = Status::Idle;
    }

    fn apply_hotkeys(&mut self) {
        if let Some(h) = &mut self.hotkeys {
            self.hotkey_error = h.set(&self.cfg.hotkey_scan, &self.cfg.hotkey_reset).err();
        }
    }

    fn handle_recording(&mut self, ctx: &egui::Context) {
        let Some(target) = self.recording else { return };
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = pressed else { return };
        if key == egui::Key::Escape {
            self.recording = None;
            return;
        }
        if let Some(s) = hotkeys::hotkey_string(key, mods) {
            match target {
                Action::Scan => self.cfg.hotkey_scan = s,
                Action::Reset => self.cfg.hotkey_reset = s,
            }
            self.recording = None;
            self.apply_hotkeys();
            self.save();
        }
    }

    // ---------------- widoki ----------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Logbook Accumulator");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = match self.view {
                    View::Main => self.t(T::Settings),
                    View::Settings => self.t(T::Back),
                };
                if ui.button(label).clicked() {
                    self.view = if self.view == View::Main { View::Settings } else { View::Main };
                    self.recording = None;
                }
                if self.view == View::Main {
                    if ui.button(self.t(T::Reset)).clicked() {
                        self.reset();
                    }
                    if ui.add_enabled(!self.busy, egui::Button::new(self.t(T::ScanNow))).clicked() {
                        self.start_scan(ui.ctx());
                    }
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let hint = self
                .t(T::HintKeys)
                .replace("{scan}", &self.cfg.hotkey_scan)
                .replace("{reset}", &self.cfg.hotkey_reset);
            ui.label(RichText::new(hint).weak());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &self.status {
                Status::Idle => {}
                Status::Scanning => {
                    ui.spinner();
                }
                Status::Done { found: 0, .. } => {
                    ui.label(RichText::new(self.t(T::NothingDetected)).color(Color32::from_rgb(230, 120, 90)));
                }
                Status::Done { found, ms } => {
                    let s = self.t(T::Detected).replace("{n}", &found.to_string()).replace("{ms}", &ms.to_string());
                    ui.label(RichText::new(s).weak());
                }
                Status::Error(e) => {
                    ui.label(RichText::new(self.t(T::ScanError)).color(Color32::from_rgb(230, 90, 90)))
                        .on_hover_text(e);
                }
            });
        });
        if let Some(e) = &self.hotkey_error {
            ui.label(RichText::new(self.t(T::HotkeyTaken)).color(Color32::from_rgb(230, 120, 90)))
                .on_hover_text(e);
        }
    }

    fn main_view(&mut self, ui: &mut egui::Ui) {
        if self.pool.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(self.t(T::EmptyPool)).italics()));
            return;
        }
        let e = eval::evaluate(&self.db, &self.pool, self.cfg.priority);

        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {}", self.t(T::Logbook), e.tier)).size(26.0).strong().color(tier_color(e.tier)));
            ui.label(format!("{} {}, {} {:.2}", e.rumors.len(), self.t(T::Rumors), self.t(T::Avg), e.avg));
        });
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (kind, title) in [(Kind::Map, T::Maps), (Kind::Unique, T::Uniques), (Kind::Boss, T::Bosses)] {
                let items: Vec<_> = e.rumors.iter().filter(|r| r.rumor.kind == kind).collect();
                if items.is_empty() {
                    continue;
                }
                let avg = items.iter().map(|r| r.score).sum::<f32>() / items.len() as f32;
                let sec_tier = eval::section_tier(avg);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t(title)).strong());
                    ui.label(RichText::new(format!("×{}  {} {:.1}", items.len(), self.t(T::Avg), avg)).weak());
                    ui.label(RichText::new(sec_tier).strong().color(tier_color(sec_tier)));
                });
                if !self.cfg.simple_view {
                    for r in items {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(RichText::new(format!("{:<2}", r.rumor.tier)).monospace().color(tier_color(&r.rumor.tier)));
                            let name = RichText::new(r.name).strong();
                            if r.prioritized {
                                ui.label(name.color(PRIORITY_COLOR)).on_hover_text(self.t(T::Priority));
                            } else {
                                ui.label(name);
                            }
                            ui.label(RichText::new(&r.rumor.desc).weak());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(format!("{:.1}", r.score));
                            });
                        });
                    }
                }
                ui.add_space(6.0);
            }
        });
    }

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("settings").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label(self.t(T::Language));
                egui::ComboBox::from_id_salt("lang").selected_text(self.cfg.lang.label()).show_ui(ui, |ui| {
                    for l in Lang::ALL {
                        changed |= ui.selectable_value(&mut self.cfg.lang, l, l.label()).changed();
                    }
                });
                ui.end_row();

                ui.label(self.t(T::Priority));
                ui.horizontal(|ui| {
                    for (k, label) in [(Kind::Map, T::Maps), (Kind::Unique, T::Uniques), (Kind::Boss, T::Bosses)] {
                        let text = self.t(label);
                        changed |= ui.radio_value(&mut self.cfg.priority, k, text).changed();
                    }
                });
                ui.end_row();

                for (action, label) in [(Action::Scan, T::HotkeyScan), (Action::Reset, T::HotkeyReset)] {
                    ui.label(format!("{} – {}", self.t(T::Hotkeys), self.t(label)));
                    ui.horizontal(|ui| {
                        let current = match action {
                            Action::Scan => &self.cfg.hotkey_scan,
                            Action::Reset => &self.cfg.hotkey_reset,
                        };
                        if self.recording == Some(action) {
                            ui.label(RichText::new(self.t(T::PressKey)).italics());
                        } else {
                            ui.monospace(current);
                            if ui.button(self.t(T::Change)).clicked() {
                                self.recording = Some(action);
                            }
                        }
                    });
                    ui.end_row();
                }

                ui.label(self.t(T::AlwaysOnTop));
                ui.vertical(|ui| {
                    if ui.checkbox(&mut self.cfg.always_on_top, "").changed() {
                        changed = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::WindowLevel(window_level(self.cfg.always_on_top)));
                    }
                    if is_wayland() {
                        ui.label(RichText::new(self.t(T::WaylandOnTopHint)).weak().small());
                    }
                });
                ui.end_row();

                ui.label(self.t(T::SimpleView));
                changed |= ui.checkbox(&mut self.cfg.simple_view, "").changed();
                ui.end_row();
            });

            ui.separator();
            ui.label(RichText::new(self.t(T::ScanArea)).strong());
            ui.horizontal_wrapped(|ui| {
                let a = &mut self.cfg.area;
                for (label, v, range) in [
                    (T::Width, &mut a.width, 100..=3000),
                    (T::Height, &mut a.height, 100..=3000),
                ] {
                    ui.label(tr(self.cfg.lang, label));
                    changed |= ui.add(egui::DragValue::new(v).range(range).speed(5)).changed();
                }
                for (label, v) in [(T::OffsetX, &mut a.offset_x), (T::OffsetY, &mut a.offset_y)] {
                    ui.label(tr(self.cfg.lang, label));
                    changed |= ui.add(egui::DragValue::new(v).range(-1500..=1500).speed(5)).changed();
                }
            });

            ui.separator();
            ui.label(RichText::new(self.t(T::ScaleMultiplier)).strong());
            ui.label(RichText::new(self.t(T::ScaleHint)).weak());
            changed |= ui
                .add(egui::Slider::new(&mut self.cfg.scale_multiplier, 0.5..=2.0).step_by(0.01).fixed_decimals(2))
                .changed();

            ui.separator();
            ui.label(RichText::new(self.t(T::Calibration)).strong());
            self.calibration(ui);

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(self.t(T::Restore)).clicked() {
                    let lang = self.cfg.lang;
                    self.cfg = Config { lang, ..Config::default() };
                    self.apply_hotkeys();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::WindowLevel(window_level(self.cfg.always_on_top)));
                    changed = true;
                }
                if let Some(p) = crate::config::config_path() {
                    ui.label(RichText::new(format!("{}: {}", self.t(T::ConfigFile), p.display())).weak().small());
                }
            });
        });
        if changed {
            self.save();
        }
    }

    fn calibration(&mut self, ui: &mut egui::Ui) {
        let Some(tex) = &self.last_texture else {
            ui.label(RichText::new(self.t(T::NoCapture)).weak());
            return;
        };
        let hint = self.t(T::CalibrationHint).replace("{th}", &format!("{:.2}", matcher::DEFAULT_THRESHOLD));
        ui.label(RichText::new(hint).weak());
        ui.horizontal_top(|ui| {
            let size = tex.resolution_vec2();
            let w = (ui.available_width() * 0.55).min(size.x);
            ui.image((tex.id(), size * (w / size.x)));
            ui.vertical(|ui| {
                if self.rescoring {
                    ui.spinner();
                }
                for d in self.calib_scores.iter().take(8) {
                    let hit = d.score >= matcher::DEFAULT_THRESHOLD;
                    let color = if hit { Color32::from_rgb(90, 200, 110) } else { ui.visuals().weak_text_color() };
                    ui.label(RichText::new(format!("{:.3}  {}", d.score, d.name)).monospace().color(color));
                }
            });
        });
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages(ctx);
        self.handle_hotkeys(ctx);
        self.handle_recording(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(2.0);
            self.status_bar(ui);
            ui.add_space(2.0);
        });
        egui::CentralPanel::default().show(ui, |ui| match self.view {
            View::Main => self.main_view(ui),
            View::Settings => self.settings_view(ui),
        });
    }
}

/// Do testów bez gry: `POE_LOGBOOK_TEST_IMAGE=zrzut.png [POE_LOGBOOK_TEST_HEIGHT=1080]` –
/// skan bierze obraz z pliku zamiast z ekranu (i wykonuje się raz od razu po starcie).
const TEST_IMAGE_ENV: &str = "POE_LOGBOOK_TEST_IMAGE";

fn test_image() -> Option<Result<capture::Capture, capture::CaptureError>> {
    let path = std::env::var(TEST_IMAGE_ENV).ok()?;
    Some(
        image::open(&path)
            .map_err(|e| capture::CaptureError(format!("{path}: {e}")))
            .map(|img| {
                let image = img.to_luma8();
                let monitor_height = std::env::var("POE_LOGBOOK_TEST_HEIGHT")
                    .ok()
                    .and_then(|h| h.parse().ok())
                    .unwrap_or(image.height());
                capture::Capture { image, monitor_height, cursor: None }
            }),
    )
}

/// Na Waylandzie aplikacja nie może sama ustawić „zawsze na wierzchu” – robi to kompozytor.
fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Kolor nazw rumorów z typu priorytetowego (×1.5).
const PRIORITY_COLOR: Color32 = Color32::from_rgb(120, 190, 255);

fn tier_color(tier: &str) -> Color32 {
    match tier {
        "S+" | "S" => Color32::from_rgb(255, 200, 60),
        "A+" | "A" => Color32::from_rgb(90, 200, 110),
        "B+" | "B" => Color32::from_rgb(220, 210, 120),
        "C" => Color32::from_rgb(230, 140, 70),
        _ => Color32::from_rgb(220, 80, 80),
    }
}

pub fn window_level(on_top: bool) -> egui::WindowLevel {
    if on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }
}

/// Ikona okna z wbudowanego assets/icon.ico.
pub fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.ico")).ok()?.to_rgba8();
    Some(egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() })
}

pub fn native_options(cfg: &Config) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PoE Logbook Accumulator")
        .with_app_id("poe-logbook-accumulator")
        .with_inner_size([460.0, 520.0])
        .with_min_inner_size([360.0, 300.0])
        .with_window_level(window_level(cfg.always_on_top));
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    eframe::NativeOptions { viewport, ..Default::default() }
}
