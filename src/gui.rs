//! Interfejs w stylu nakładki (jak Exiled Exchange 2):
//! - aplikacja siedzi w zasobniku systemowym (tray),
//! - po skrócie skanu przy kursorze pojawia się overlay z oceną logbooka i znika,
//!   gdy odsuniesz mysz,
//! - okno główne (pula rumorów, ustawienia, kalibracja) otwiera się z traya.
//!
//! Overlay to główne okno eframe: bez ramki, przezroczyste, zawsze na wierzchu, nie przyjmuje
//! kliknięć ani fokusu. Gdy jest „schowany”, ma rozmiar 1×1 i nic nie rysuje – dzięki temu
//! pętla zdarzeń działa normalnie, a okno nie przeszkadza grze.

use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, ViewportCommand, ViewportId};
use image::GrayImage;

use crate::capture;
use crate::config::Config;
use crate::db::{Database, Kind, RumorOverride};
use crate::eval;
use crate::hotkeys::{self, Action, Hotkeys};
use crate::i18n::{tr, Lang, T};
use crate::matcher::{self, Detection};
use crate::prices::PriceTable;
use crate::reward::{self, Alphabet, Reward, RewardName};
use crate::scale_for;
use crate::tray::{self, Tray, TrayCmd};
use crate::update::{self, UpdateInfo};

/// Szerokość overlaya w punktach.
const OVERLAY_WIDTH: f32 = 380.0;
/// Odstęp overlaya od kursora (px przy 1440p).
const OVERLAY_GAP: f32 = 32.0;
/// Overlay chowa się, gdy kursor odsunie się dalej niż tyle od miejsca skanu (px przy 1440p).
const HIDE_DISTANCE: f32 = 320.0;
/// Jak długo widać komunikat „program działa” po starcie.
const STARTUP_NOTICE: Duration = Duration::from_secs(5);
/// Ceny przy wierszach panelu: odstęp od końca wiersza i szerokość pasa z cenami (px przy 1440p).
const PRICE_GAP: f32 = 14.0;
const PRICE_WIDTH: f32 = 120.0;
/// Ceny przy panelu chowają się, gdy kursor odejdzie tyle od miejsca, w którym naciśnięto
/// skrót (px przy 1440p) – kursor może być wtedy gdziekolwiek, więc nie liczymy od panelu.
const PRICE_HIDE_DISTANCE: f32 = 500.0;
/// Jak często sprawdzamy kursor, gdy overlay jest widoczny.
const CURSOR_POLL: Duration = Duration::from_millis(100);

struct Shot {
    image: GrayImage,
    monitor_height: u32,
    cursor: Option<(i32, i32)>,
    monitor_rect: (i32, i32, u32, u32),
}

enum Msg {
    Scanned {
        shot: Shot,
        scores: Vec<Detection>,
        elapsed: Duration,
    },
    ScanFailed(String),
    /// Pricecheck: odczytane nagrody i ceny (albo błąd).
    Priced {
        rewards: Vec<(Reward, ScreenRow)>,
        table: Option<Arc<PriceTable>>,
        error: Option<String>,
        cursor: Option<(i32, i32)>,
        monitor_rect: (i32, i32, u32, u32),
        monitor_height: u32,
        /// Folder z zapisem trybu debug (gdy włączony).
        debug_dir: Option<std::path::PathBuf>,
    },
    Rescored {
        multiplier: f32,
        scores: Vec<Detection>,
    },
    /// Koniec pobierania modeli OCR.
    OcrModels(Result<(), String>),
}

/// Stan pobierania modeli OCR.
enum OcrDownload {
    Idle,
    Running,
    Failed(String),
}

#[derive(PartialEq)]
enum View {
    Main,
    Settings,
    Rumors,
}

enum Status {
    Idle,
    Scanning,
    Done { found: usize, ms: u128 },
    Error(String),
}

/// Stan nakładki przy kursorze.
struct Overlay {
    visible: bool,
    /// Kursor w chwili skanu (px fizyczne) – od niego liczymy odległość do schowania.
    anchor: (i32, i32),
    monitor_rect: (i32, i32, u32, u32),
    monitor_height: u32,
    /// Ostatnio zmierzony rozmiar treści (punkty).
    size: egui::Vec2,
    /// Czy przy następnym przebiegu trzeba ustawić pozycję (np. po zmianie rozmiaru).
    reposition: bool,
    /// Powiadomienie „program działa” (po starcie do traya) – do kiedy je pokazywać.
    notice_until: Option<Instant>,
    /// Ceny przy wierszach panelu: prostokąt okna (px fizyczne: x, y, szer., wys.).
    /// Gdy ustawiony, overlay leży przy panelu zamiast przy kursorze.
    inline: Option<(f32, f32, f32, f32)>,
}

/// Wiersz nagrody na ekranie (px fizyczne): prawy koniec tekstu i zakres w pionie.
#[derive(Clone, Copy)]
struct ScreenRow {
    right: f32,
    top: f32,
    bottom: f32,
}

pub struct App {
    /// Baza wbudowana w program – podstawa, na którą nakładamy domyślne oceny z repo.
    builtin_db: Database,
    /// Domyślne oceny (wbudowane albo pobrane z repo) – wzorzec do „przywróć” i do liczenia zmian.
    base_db: Arc<Database>,
    /// Baza z naniesionymi zmianami użytkownika – ta służy do oceny.
    db: Arc<Database>,
    /// Zmiany w rumorach czekają na zapis (zapisujemy po puszczeniu myszy, nie co klatkę).
    rumors_dirty: bool,
    /// Czy już wyłączyliśmy cień/zaokrąglenie okna overlaya (Windows).
    window_tweaked: bool,
    /// Id okna X11 overlaya (Linux) – podnosimy je nad grę.
    x11_window: Option<u32>,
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
    /// Poprawka skali znaleziona w trakcie działania (do restartu) – patrz `matcher::scan_adaptive`.
    learned_scale: Arc<std::sync::Mutex<Option<f32>>>,
    tray: Option<Tray>,
    tray_rx: Receiver<TrayCmd>,
    update: Option<UpdateInfo>,
    update_rx: Receiver<UpdateInfo>,
    /// Pricecheck (beta): wzory liter, ostatnie ceny i odczytane nagrody (Some = overlay z cenami).
    alphabet: Arc<Alphabet>,
    prices: Option<Arc<PriceTable>>,
    price_busy: bool,
    ocr_download: OcrDownload,
    rewards: Option<Vec<(Reward, ScreenRow)>>,
    price_error: Option<String>,
    /// Folder ostatniego zapisu trybu debug pricechecka.
    price_debug_last: Option<std::path::PathBuf>,
    /// Świeżo pobrany `rumors_db.json` z repo.
    defaults_rx: Receiver<String>,
    main_open: bool,
    overlay: Overlay,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, instance: &mut crate::single::Instance) -> Self {
        let first_run = crate::config::config_path().is_none_or(|p| !p.exists());
        let cfg = Config::load();
        // Zawsze ciemny motyw – kolory tierów są dobrane pod ciemne tło.
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let (tx, rx) = channel();

        let ctx = cc.egui_ctx.clone();
        let (hotkeys, hotkey_error) = match Hotkeys::new(move || ctx.request_repaint()) {
            Ok(mut h) => {
                let err = h
                    .set(&cfg.hotkey_scan, &cfg.hotkey_reset, &cfg.hotkey_price)
                    .err();
                (Some(h), err)
            }
            Err(e) => (None, Some(e)),
        };
        if let Some(e) = &hotkey_error {
            eprintln!("skróty: {e}");
        }

        let (tray_tx, tray_rx) = channel();
        // Ponowne uruchomienie programu = „pokaż okno” (jak z menu traya).
        let (show_tx, ctx) = (tray_tx.clone(), cc.egui_ctx.clone());
        instance.listen(move || {
            let _ = show_tx.send(TrayCmd::Settings);
            ctx.request_repaint();
        });
        let ctx = cc.egui_ctx.clone();
        let tray = match tray::spawn(
            cfg.lang,
            tray::notifier(tray_tx, move || ctx.request_repaint()),
        ) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("tray: {e}");
                None
            }
        };

        let (update_tx, update_rx) = channel();
        let (defaults_tx, defaults_rx) = channel();
        if cfg.check_updates {
            spawn_update_checker(update_tx, cc.egui_ctx.clone());
            spawn_defaults_fetcher(defaults_tx, cc.egui_ctx.clone());
        }

        let builtin_db = Database::embedded();
        // Ostatnio pobrane domyślne oceny działają od razu, także bez sieci.
        let base_db = crate::config::rumor_db_cache_path()
            .filter(|_| cfg.check_updates)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|json| builtin_db.with_defaults(&json))
            .filter(|(_, n)| *n > 0)
            .map_or_else(|| builtin_db.clone(), |(db, _)| db);
        let test_mode = std::env::var_os(TEST_IMAGE_ENV).is_some();
        let test_price = std::env::var_os(TEST_PRICE_ENV).is_some();
        let mut app = Self {
            db: Arc::new(base_db.with_overrides(&cfg.rumor_overrides)),
            base_db: Arc::new(base_db),
            builtin_db,
            rumors_dirty: false,
            window_tweaked: false,
            x11_window: None,
            calib_multiplier: cfg.scale_multiplier,
            // Okno główne od razu: przy pierwszym uruchomieniu albo gdy nie ma traya
            main_open: first_run || tray.is_none() || std::env::var_os(TEST_MAIN_ENV).is_some(),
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
            learned_scale: Default::default(),
            tray,
            tray_rx,
            update: None,
            update_rx,
            alphabet: Arc::new(Alphabet::embedded()),
            prices: crate::prices::load_cache().map(Arc::new),
            price_busy: false,
            ocr_download: OcrDownload::Idle,
            rewards: None,
            price_error: None,
            price_debug_last: None,
            defaults_rx,
            overlay: Overlay {
                visible: false,
                anchor: (0, 0),
                monitor_rect: (0, 0, 1920, 1080),
                monitor_height: 1080,
                size: egui::vec2(OVERLAY_WIDTH, 120.0),
                reposition: false,
                notice_until: None,
                inline: None,
            },
        };
        // Start prosto do traya łatwo przeoczyć – krótki komunikat w overlayu, że program działa.
        if test_price {
            app.start_price(&cc.egui_ctx);
        }
        if !test_mode && !test_price && !app.main_open {
            app.show_startup_notice();
        }
        if test_mode {
            app.start_scan(&cc.egui_ctx);
            match std::env::var("POE_LOGBOOK_TEST_VIEW").as_deref() {
                Ok("settings") => app.view = View::Settings,
                Ok("rumors") => app.view = View::Rumors,
                _ => {}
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

    // ---------------- skanowanie ----------------

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = Status::Scanning;
        let (db, tx, ctx) = (self.db.clone(), self.tx.clone(), ctx.clone());
        let (area, multiplier) = (self.cfg.area, self.cfg.scale_multiplier);
        let learned = self.learned_scale.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let msg = match test_image().unwrap_or_else(|| capture::capture_around_cursor(area)) {
                Ok(c) => {
                    let prev = *learned.lock().unwrap();
                    let (scores, new) = matcher::scan_adaptive(
                        &db,
                        &c.image,
                        scale_for(c.monitor_height, multiplier),
                        prev,
                        matcher::DEFAULT_THRESHOLD,
                    );
                    *learned.lock().unwrap() = new;
                    Msg::Scanned {
                        shot: Shot {
                            image: c.image,
                            monitor_height: c.monitor_height,
                            cursor: c.cursor,
                            monitor_rect: c.monitor_rect,
                        },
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

    /// Pricecheck: zrzut monitora, odszukanie panelu (także gry w oknie), odczyt nagród z panelu i ceny z poe.ninja.
    fn start_price(&mut self, ctx: &egui::Context) {
        if self.price_busy {
            return;
        }
        self.price_busy = true;
        // własny overlay (ceny, komunikat) nie może trafić na zrzut – zasłania panel
        let hide_first = self.overlay.visible;
        self.overlay.visible = false;
        self.overlay.notice_until = None;
        ctx.request_repaint();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let (alphabet, cached) = (self.alphabet.clone(), self.prices.clone());
        let multiplier = self.cfg.scale_multiplier;
        let debug = self.cfg.price_debug;
        // OCR tylko z kompletem modeli; brakuje ich – pobieramy, a ten skan idzie wzorami liter
        let ocr_dir = if self.cfg.price_ocr {
            let dir = crate::config::ocr_models_dir().filter(|d| crate::ocr::models_present(d));
            if dir.is_none() {
                self.start_ocr_download(&ctx);
            }
            dir
        } else {
            None
        };
        std::thread::spawn(move || {
            if hide_first {
                std::thread::sleep(OVERLAY_HIDE_WAIT);
            }
            // tryb debug: folder na ten skan, zapis plików po wysłaniu wyniku
            let dir = if debug { new_debug_dir() } else { None };
            let mut files: Vec<(String, image::RgbImage)> = Vec::new();
            let mut log = debug_header(multiplier);
            let msg = match test_price_image().unwrap_or_else(capture::capture_panel) {
                Ok(c) => {
                    let t = Instant::now();
                    let (table, error) = match crate::prices::current(cached.map(|t| (*t).clone()))
                    {
                        Ok(t) => (Some(Arc::new(t)), None),
                        Err(e) => (None, Some(e)),
                    };
                    let names: Vec<&str> = table.iter().flat_map(|t| t.names()).collect();
                    // px zrzutu (fizyczne) → współrzędne ekranu
                    let k = c.monitor_rect.3 as f32 / c.monitor_height as f32;
                    let (mx, my) = (c.monitor_rect.0 as f32, c.monitor_rect.1 as f32);
                    let scale = scale_for(c.monitor_height, multiplier);
                    let mut steps = Vec::new();
                    let views = reward::panel_views_logged(&c.image, scale, &mut steps);
                    if debug {
                        for (i, v) in views.iter().enumerate() {
                            files.push((format!("crop{i}.png"), v.image.clone()));
                        }
                    }
                    // OCR (modele wczytywane na ten skan i zwalniane po nim): najpierw
                    // znaleziony panel, stały wycinek tylko gdy tam nic. Wzory liter zawsze –
                    // wygrywa odczyt z największą liczbą rozpoznanych nagród, przy remisie OCR.
                    let mut all = Vec::new();
                    let mut labels: Vec<(&str, usize)> = Vec::new();
                    if let Some(dir) = &ocr_dir {
                        match crate::ocr::Ocr::load(dir) {
                            Ok(ocr) => {
                                for (i, v) in views.iter().enumerate().rev() {
                                    let r = reward::read_all_with(vec![v.clone()], &names, |img| {
                                        ocr.read_panel(img, &names)
                                    });
                                    let found = r.iter().any(|(_, _, n)| *n > 0);
                                    all.extend(r);
                                    labels.push(("OCR", i));
                                    if found {
                                        break;
                                    }
                                }
                            }
                            Err(e) => steps.push(format!("OCR: {e}")),
                        }
                        crate::ocr::release_memory();
                    }
                    let n_ocr = all.len();
                    labels.extend((0..views.len()).map(|i| ("wzory liter", i)));
                    all.extend(reward::read_all(views, &alphabet, &names));
                    let best = reward::best_of(&all);
                    if debug {
                        log += &format!(
                            "monitor: rect {:?}, wysokość zrzutu {} px, zrzut {}x{}, kursor {:?}\n\
                             skala z ustawień: {scale:.3}\n\
                             ceny: {}\n\n",
                            c.monitor_rect,
                            c.monitor_height,
                            c.image.width(),
                            c.image.height(),
                            c.cursor,
                            match (&table, &error) {
                                (Some(t), _) =>
                                    format!("liga {}, {} pozycji", t.league, t.items.len()),
                                (None, e) => format!("brak ({})", e.as_deref().unwrap_or("?")),
                            }
                        );
                        for line in &steps {
                            log += line;
                            log += "\n";
                        }
                        for (i, ((view, lines, n), (engine, j))) in
                            all.iter().zip(&labels).enumerate()
                        {
                            log += &format!(
                                "\nwycinek {j} ({engine}, {}): od {:?}, skala {:.3}, obraz {}x{}, wierszy {}, rozpoznanych {n}{}\n",
                                if *j == 0 { "stały, lewa krawędź" } else { "znaleziony panel" },
                                view.origin,
                                view.scale,
                                view.image.width(),
                                view.image.height(),
                                lines.len(),
                                if i == best { "  <- użyty" } else { "" }
                            );
                            for l in lines {
                                let r = match reward::resolve(&l.text, names.iter().copied()) {
                                    Some(r) => format!(
                                        "{:?} x{:?} ({:.2})",
                                        r.name, r.quantity, r.confidence
                                    ),
                                    None => "pominięty".into(),
                                };
                                log += &format!(
                                    "  {:?}{} {:?} -> {r}\n",
                                    l.rect,
                                    if l.clipped { " ucięty" } else { "" },
                                    l.text
                                );
                            }
                        }
                        log += &format!("\nczas: {:.0?}\n", t.elapsed());
                    }
                    let (view, raws, _) = all.swap_remove(best);
                    eprintln!(
                        "pricecheck ({}): monitor {}px, panel od {:?} w skali {:.3}, wierszy {} w {:.0?}: {:?}",
                        if best < n_ocr { "OCR" } else { "wzory liter" },
                        c.monitor_height,
                        view.origin,
                        view.scale,
                        raws.len(),
                        t.elapsed(),
                        raws.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()
                    );
                    // Ostatni czytany obraz – do zgłaszania błędów odczytu
                    if let Some(p) = crate::config::price_debug_path() {
                        if let Err(e) = view.image.save(&p) {
                            eprintln!("pricecheck: zapis {}: {e}", p.display());
                        }
                    }
                    let rewards = raws
                        .iter()
                        .filter_map(|l| {
                            let r = reward::resolve(&l.text, names.iter().copied())?;
                            if l.clipped && matches!(r.name, RewardName::Unknown(_)) {
                                return None;
                            }
                            let (_, y0, x1, y1) = l.rect;
                            let (right, top) = view.to_capture(x1, y0);
                            let (_, bottom) = view.to_capture(x1, y1);
                            Some((
                                r,
                                ScreenRow {
                                    right: mx + right * k,
                                    top: my + top * k,
                                    bottom: my + bottom * k,
                                },
                            ))
                        })
                        .collect();
                    if debug {
                        files.insert(0, ("screen.png".into(), c.image));
                    }
                    Msg::Priced {
                        rewards,
                        table,
                        error,
                        cursor: c.cursor,
                        monitor_rect: c.monitor_rect,
                        monitor_height: c.monitor_height,
                        debug_dir: dir.clone(),
                    }
                }
                Err(e) => {
                    log += &format!("błąd zrzutu ekranu: {e}\n");
                    Msg::ScanFailed(match &dir {
                        Some(d) => format!("{e} (debug: {})", d.display()),
                        None => e.to_string(),
                    })
                }
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
            if let Some(dir) = dir {
                write_debug(&dir, &log, &files);
            }
        });
    }

    /// Pobieranie modeli OCR w tle (jeśli jeszcze nie trwa).
    fn start_ocr_download(&mut self, ctx: &egui::Context) {
        if matches!(self.ocr_download, OcrDownload::Running) {
            return;
        }
        let Some(dir) = crate::config::ocr_models_dir() else {
            self.ocr_download = OcrDownload::Failed("brak katalogu konfiguracji".into());
            return;
        };
        self.ocr_download = OcrDownload::Running;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::OcrModels(update::download_ocr_models(&dir)));
            ctx.request_repaint();
        });
    }

    /// Ponowne dopasowanie ostatniego zrzutu przy innej korekcie skali (kalibracja).
    fn start_rescore(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.last_shot.clone() else {
            return;
        };
        if self.rescoring {
            return;
        }
        self.rescoring = true;
        // ręczna zmiana korekty – zapamiętaną skalę wyznaczamy od nowa
        *self.learned_scale.lock().unwrap() = None;
        let (db, tx, ctx) = (self.db.clone(), self.tx.clone(), ctx.clone());
        let multiplier = self.cfg.scale_multiplier;
        std::thread::spawn(move || {
            let scores =
                matcher::score_all(&db, &shot.image, scale_for(shot.monitor_height, multiplier));
            let _ = tx.send(Msg::Rescored { multiplier, scores });
            ctx.request_repaint();
        });
    }

    fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Scanned {
                    shot,
                    scores,
                    elapsed,
                } => {
                    self.busy = false;
                    let found: Vec<&str> = scores
                        .iter()
                        .filter(|d| d.score >= matcher::DEFAULT_THRESHOLD)
                        .map(|d| d.name)
                        .collect();
                    self.pool.extend(found.iter().map(|s| s.to_string()));
                    self.status = Status::Done {
                        found: found.len(),
                        ms: elapsed.as_millis(),
                    };
                    let img = &shot.image;
                    let color = egui::ColorImage::from_gray(
                        [img.width() as usize, img.height() as usize],
                        img.as_raw(),
                    );
                    self.last_texture =
                        Some(ctx.load_texture("last-capture", color, egui::TextureOptions::LINEAR));
                    self.calib_scores = scores;
                    self.calib_multiplier = self.cfg.scale_multiplier;
                    self.rewards = None;
                    self.show_overlay(&shot);
                    self.last_shot = Some(Arc::new(shot));
                }
                Msg::ScanFailed(e) => {
                    self.busy = false;
                    self.price_busy = false;
                    self.status = Status::Error(e);
                }
                Msg::Priced {
                    rewards,
                    table,
                    error,
                    cursor,
                    monitor_rect,
                    monitor_height,
                    debug_dir,
                } => {
                    self.price_busy = false;
                    self.price_debug_last = debug_dir;
                    if table.is_some() {
                        self.prices = table;
                    }
                    self.price_error = error;
                    self.show_overlay_at(cursor, monitor_rect, monitor_height);
                    self.overlay.inline = inline_rect(&rewards, monitor_height);
                    self.rewards = Some(rewards);
                }
                Msg::OcrModels(r) => {
                    self.ocr_download = match r {
                        Ok(()) => OcrDownload::Idle,
                        Err(e) => OcrDownload::Failed(e),
                    };
                }
                Msg::Rescored { multiplier, scores } => {
                    self.rescoring = false;
                    self.calib_scores = scores;
                    self.calib_multiplier = multiplier;
                }
            }
        }
        // Suwak przesunięty w trakcie liczenia – policz jeszcze raz dla aktualnej wartości
        if !self.rescoring
            && self.last_shot.is_some()
            && (self.calib_multiplier - self.cfg.scale_multiplier).abs() > 1e-4
        {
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
                Action::Price => self.start_price(ctx),
            }
        }
    }

    fn handle_update(&mut self) {
        while let Ok(info) = self.update_rx.try_recv() {
            if self.update.as_ref() != Some(&info) {
                // Nowa wersja – pokaż okno główne z informacją
                self.update = Some(info);
                self.main_open = true;
            }
        }
    }

    /// Nowe domyślne oceny z repo. Zmiany użytkownika zostają – nakładamy je na nowe oceny.
    fn handle_defaults(&mut self) {
        while let Ok(json) = self.defaults_rx.try_recv() {
            let (base, n) = self.builtin_db.with_defaults(&json);
            if n == 0 {
                eprintln!("domyślne oceny z repo: plik bez poprawnych wpisów – pomijam");
                continue;
            }
            if let Some(p) = crate::config::rumor_db_cache_path() {
                let saved = p
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|_| std::fs::write(&p, &json));
                if let Err(e) = saved {
                    eprintln!("zapis domyślnych ocen: {e}");
                }
            }
            self.db = Arc::new(base.with_overrides(&self.cfg.rumor_overrides));
            self.base_db = Arc::new(base);
        }
    }

    fn update_banner(&self, ui: &mut egui::Ui) {
        let Some(info) = &self.update else { return };
        egui::Frame::new()
            .fill(Color32::from_rgb(40, 70, 40))
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let text = self
                        .t(T::UpdateAvailable)
                        .replace("{new}", &info.version)
                        .replace("{cur}", update::CURRENT_VERSION);
                    ui.label(RichText::new(text).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(self.t(T::Download)).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(&info.url));
                        }
                    });
                });
            });
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        while let Ok(cmd) = self.tray_rx.try_recv() {
            match cmd {
                TrayCmd::Settings => {
                    self.main_open = true;
                    ctx.send_viewport_cmd_to(main_viewport_id(), ViewportCommand::Focus);
                }
                TrayCmd::Clear => self.reset(),
                TrayCmd::Quit => ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close),
            }
        }
    }

    fn reset(&mut self) {
        self.pool.clear();
        self.rewards = None;
        self.status = Status::Idle;
        self.overlay.visible = false;
        self.overlay.notice_until = None;
    }

    fn apply_hotkeys(&mut self) {
        if let Some(h) = &mut self.hotkeys {
            self.hotkey_error = h
                .set(
                    &self.cfg.hotkey_scan,
                    &self.cfg.hotkey_reset,
                    &self.cfg.hotkey_price,
                )
                .err();
        }
    }

    fn handle_recording(&mut self, ui: &egui::Ui) {
        let Some(target) = self.recording else { return };
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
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
                Action::Price => self.cfg.hotkey_price = s,
            }
            self.recording = None;
            self.apply_hotkeys();
            self.save();
        }
    }

    // ---------------- overlay ----------------

    fn show_startup_notice(&mut self) {
        let Some((cursor, rect)) = capture::cursor_monitor() else {
            return;
        };
        let o = &mut self.overlay;
        o.visible = true;
        o.anchor = cursor.unwrap_or((rect.0 + rect.2 as i32 / 2, rect.1 + rect.3 as i32 / 2));
        o.monitor_rect = rect;
        o.monitor_height = rect.3;
        o.reposition = true;
        o.notice_until = Some(Instant::now() + STARTUP_NOTICE);
    }

    fn show_overlay(&mut self, shot: &Shot) {
        self.show_overlay_at(shot.cursor, shot.monitor_rect, shot.monitor_height);
    }

    fn show_overlay_at(
        &mut self,
        cursor: Option<(i32, i32)>,
        monitor_rect: (i32, i32, u32, u32),
        monitor_height: u32,
    ) {
        let o = &mut self.overlay;
        o.visible = true;
        o.notice_until = None;
        o.anchor = cursor.unwrap_or((
            monitor_rect.0 + monitor_rect.2 as i32 / 2,
            monitor_rect.1 + monitor_rect.3 as i32 / 2,
        ));
        o.monitor_rect = monitor_rect;
        o.monitor_height = monitor_height;
        o.reposition = true;
        o.inline = None;
    }

    /// Chowa overlay, gdy kursor odsunął się od miejsca skanu.
    fn track_cursor(&mut self, ctx: &egui::Context) {
        if !self.overlay.visible {
            return;
        }
        ctx.request_repaint_after(CURSOR_POLL);
        self.raise_overlay();
        if std::env::var_os(TEST_IMAGE_ENV).is_some() || std::env::var_os(TEST_PRICE_ENV).is_some()
        {
            return; // w trybie testowym overlay zostaje
        }
        if let Some(until) = self.overlay.notice_until {
            // komunikat startowy znika po czasie, nie po ruchu myszy
            if Instant::now() >= until {
                self.overlay.visible = false;
                self.overlay.notice_until = None;
            }
            return;
        }
        let Some((x, y)) = capture::cursor_position() else {
            return;
        };
        let (ax, ay) = self.overlay.anchor;
        let k = self.overlay.monitor_height as f32 / crate::BASE_HEIGHT;
        let dist = (((x - ax) as f32).powi(2) + ((y - ay) as f32).powi(2)).sqrt();
        let limit = if self.overlay.inline.is_some() {
            PRICE_HIDE_DISTANCE
        } else {
            HIDE_DISTANCE
        };
        if dist > limit * k {
            self.overlay.visible = false;
        }
    }

    /// Gra na pełnym ekranie (KWin i inne WM-y) przykrywa okna „zawsze na wierzchu”, więc overlay
    /// (override-redirect, poza kontrolą WM) podnosimy sami, dopóki jest widoczny.
    fn raise_overlay(&self) {
        #[cfg(target_os = "linux")]
        if let Some(w) = self.x11_window {
            capture::x11_raise(w);
        }
    }

    /// Pozycja okna overlaya (px fizyczne): obok kursora, w granicach monitora.
    fn overlay_position(&self, size_px: egui::Vec2) -> egui::Pos2 {
        let o = &self.overlay;
        let (mx, my, mw, mh) = o.monitor_rect;
        let (mx, my, mw, mh) = (mx as f32, my as f32, mw as f32, mh as f32);
        let gap = OVERLAY_GAP * o.monitor_height as f32 / crate::BASE_HEIGHT;
        let (ax, ay) = (o.anchor.0 as f32, o.anchor.1 as f32);
        // Na prawo od kursora, a gdy się nie mieści – na lewo
        let mut x = ax + gap;
        if x + size_px.x > mx + mw {
            x = ax - gap - size_px.x;
        }
        let y = (ay - size_px.y / 2.0).clamp(my, (my + mh - size_px.y).max(my));
        egui::pos2(x.clamp(mx, (mx + mw - size_px.x).max(mx)), y)
    }

    fn overlay_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !self.overlay.visible {
            if self.overlay.size != egui::Vec2::splat(1.0) {
                self.overlay.size = egui::Vec2::splat(1.0);
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::Vec2::splat(1.0)));
                // Windows i tak potrafi dorysować coś wokół okna (cień, rogi) – schowany overlay
                // wysuwamy poza ekran, żeby nic nie było widać.
                if cfg!(windows) {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                        -32000.0, -32000.0,
                    )));
                }
            }
            return;
        }

        if let Some(rect) = self.overlay.inline.filter(|_| self.rewards.is_some()) {
            self.inline_prices_ui(ui, rect);
            return;
        }

        let frame = egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(18, 18, 22, 235))
            .stroke(egui::Stroke::new(1.0, Color32::from_rgb(90, 80, 60)))
            .corner_radius(8.0)
            .inner_margin(10.0);
        let notice = self.overlay.notice_until.is_some();
        let response = frame.show(ui, |ui| {
            ui.set_width(OVERLAY_WIDTH - 20.0);
            if notice {
                ui.label(
                    RichText::new(format!(
                        "PoE Logbook Accumulator {}",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(18.0)
                    .strong()
                    .color(Color32::from_rgb(230, 200, 120)),
                );
                ui.label(self.t(T::Running));
                ui.label(
                    self.t(T::RunningKeys)
                        .replace("{scan}", &self.cfg.hotkey_scan)
                        .replace("{reset}", &self.cfg.hotkey_reset)
                        .replace("{price}", &self.cfg.hotkey_price),
                );
            } else if let Some(rewards) = &self.rewards {
                self.price_ui(ui, rewards);
            } else if self.pool.is_empty() {
                ui.label(
                    RichText::new(self.t(T::NothingDetected))
                        .color(Color32::from_rgb(230, 120, 90)),
                );
            } else {
                self.logbook_summary(ui, true);
            }
        });

        let size = response.response.rect.size();
        if (size - self.overlay.size).length() > 0.5 || self.overlay.reposition {
            self.overlay.size = size;
            self.overlay.reposition = false;
            let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
            let pos_px = self.overlay_position(size * ppp);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(
                pos_px.x / ppp,
                pos_px.y / ppp,
            )));
        }
    }

    /// Ceny przy wierszach panelu: przezroczyste okno tuż na prawo od panelu.
    fn inline_prices_ui(&mut self, ui: &mut egui::Ui, rect: (f32, f32, f32, f32)) {
        const GOLD: Color32 = Color32::from_rgb(240, 210, 130);
        let ctx = ui.ctx().clone();
        let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
        let (x, y, w, h) = rect;
        let size = egui::vec2(w, h) / ppp;
        if self.overlay.reposition || (size - self.overlay.size).length() > 0.5 {
            self.overlay.reposition = false;
            self.overlay.size = size;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x / ppp, y / ppp)));
        }
        let k = self.overlay.monitor_height as f32 / crate::BASE_HEIGHT;
        let font = egui::FontId::proportional((18.0 * k / ppp).max(11.0));
        let painter = ui.painter();
        let table = self.prices.as_deref();
        let rows = self.rewards.as_deref().unwrap_or_default();
        for (r, row) in rows {
            let text = match (&r.name, table) {
                (RewardName::Item(n), Some(t)) => t.items.get(n).map(|unit| match r.quantity {
                    Some(q) => t.format_in(self.cfg.price_unit, unit * q as f32),
                    None => format!("?×{}", t.format_in(self.cfg.price_unit, *unit)),
                }),
                (RewardName::Unknown(_), _) => Some("?".to_owned()),
                _ => None,
            };
            let Some(text) = text else { continue };
            let color = if matches!(r.name, RewardName::Item(_)) {
                GOLD
            } else {
                Color32::GRAY
            };
            let galley = painter.layout_no_wrap(text, font.clone(), color);
            let cy = ((row.top + row.bottom) / 2.0 - y) / ppp;
            let pos = egui::pos2(4.0, cy - galley.size().y / 2.0);
            let bg = egui::Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(5.0, 2.0));
            painter.rect_filled(bg, 4.0, Color32::from_rgba_unmultiplied(18, 18, 22, 225));
            painter.galley(pos, galley, color);
        }
    }

    /// Lista nagród z cenami (overlay pricechecka) – gdy nie ma czego pokazać przy panelu.
    fn price_ui(&self, ui: &mut egui::Ui, rewards: &[(Reward, ScreenRow)]) {
        const GOLD: Color32 = Color32::from_rgb(230, 200, 120);
        ui.label(RichText::new(self.t(T::PriceTitle)).strong().color(GOLD));
        if let Some(e) = &self.price_error {
            ui.label(
                RichText::new(e)
                    .small()
                    .color(Color32::from_rgb(230, 120, 90)),
            );
        }
        if let Some(t) = self.prices.as_ref().filter(|t| t.is_stale()) {
            let h = (t.age_secs() / 3600).to_string();
            ui.label(
                RichText::new(self.t(T::PriceStale).replace("{h}", &h))
                    .small()
                    .weak(),
            );
        }
        if let Some(d) = &self.price_debug_last {
            ui.label(
                RichText::new(format!("{} {}", self.t(T::PriceDebugSaved), d.display()))
                    .small()
                    .weak(),
            );
        }
        ui.separator();
        if rewards.is_empty() {
            ui.label(RichText::new(self.t(T::PriceEmpty)).color(Color32::from_rgb(230, 120, 90)));
            return;
        }
        let table = self.prices.as_deref();
        let mut total = 0.0f32;
        let mut rows: Vec<(f32, &Reward, Option<f32>)> = rewards
            .iter()
            .map(|(r, _)| {
                let value = match (&r.name, table) {
                    (RewardName::Item(n), Some(t)) => t.items.get(n).map(|unit| {
                        let v = unit * r.quantity.unwrap_or(1) as f32;
                        total += v;
                        v
                    }),
                    _ => None,
                };
                (value.unwrap_or(-1.0), r, value)
            })
            .collect();
        // najdroższe na górze
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        egui::Grid::new("prices")
            .num_columns(2)
            .spacing([12.0, 3.0])
            .show(ui, |ui| {
                for (_, r, value) in rows {
                    let qty = r.quantity.map_or("?".to_owned(), |q| q.to_string());
                    let (name, weak) = match &r.name {
                        RewardName::Item(n) => (format!("{qty}x {n}"), false),
                        RewardName::Generic(n) => (n.clone(), true),
                        RewardName::Unknown(raw) => (format!("? {raw}"), true),
                    };
                    let label = RichText::new(name);
                    ui.label(if weak { label.weak() } else { label });
                    let price = match (value, table, &r.name) {
                        (Some(v), Some(t), _) => {
                            let txt = if r.quantity.is_some() {
                                t.format(v)
                            } else {
                                format!("? × {}", t.format(v))
                            };
                            RichText::new(txt).strong().color(GOLD)
                        }
                        (_, _, RewardName::Unknown(_)) => {
                            RichText::new(self.t(T::PriceUnknown)).weak()
                        }
                        _ => RichText::new(self.t(T::PriceNoPrice)).weak(),
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(price);
                    });
                    ui.end_row();
                }
            });
        if let Some(t) = table.filter(|_| total > 0.0) {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t(T::PriceTotal)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(t.format(total)).strong().color(GOLD));
                });
            });
            ui.label(
                RichText::new(format!("poe.ninja · {}", t.league))
                    .small()
                    .weak(),
            );
        }
    }

    // ---------------- widoki okna głównego ----------------

    fn logbook_summary(&self, ui: &mut egui::Ui, compact: bool) {
        let e = eval::evaluate(&self.db, &self.pool, self.cfg.priority);
        ui.horizontal(|ui| {
            let size = if compact { 22.0 } else { 26.0 };
            ui.label(
                RichText::new(format!("{} {}", self.t(T::Logbook), e.tier))
                    .size(size)
                    .strong()
                    .color(tier_color(e.tier)),
            );
            ui.label(format!(
                "{} {}, {} {:.2}",
                e.rumors.len(),
                self.t(T::Rumors),
                self.t(T::Avg),
                e.avg
            ));
        });
        ui.separator();

        for (kind, title) in [
            (Kind::Map, T::Maps),
            (Kind::Unique, T::Uniques),
            (Kind::Boss, T::Bosses),
        ] {
            let items: Vec<_> = e.rumors.iter().filter(|r| r.rumor.kind == kind).collect();
            if items.is_empty() {
                continue;
            }
            let avg = items.iter().map(|r| r.score).sum::<f32>() / items.len() as f32;
            let sec_tier = eval::section_tier(avg);
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.t(title)).strong());
                ui.label(
                    RichText::new(format!("×{}  {} {:.1}", items.len(), self.t(T::Avg), avg))
                        .weak(),
                );
                ui.label(RichText::new(sec_tier).strong().color(tier_color(sec_tier)));
            });
            if !self.cfg.simple_view {
                for r in items {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("{:<2}", r.rumor.tier))
                                .monospace()
                                .color(tier_color(&r.rumor.tier)),
                        );
                        let name = RichText::new(r.name).strong();
                        if r.prioritized {
                            ui.label(name.color(PRIORITY_COLOR))
                                .on_hover_text(self.t(T::Priority));
                        } else {
                            ui.label(name);
                        }
                        if !compact {
                            ui.label(RichText::new(&r.rumor.desc).weak());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(format!("{:.1}", r.score));
                        });
                    });
                    if compact {
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            ui.label(RichText::new(&r.rumor.desc).weak().small());
                        });
                    }
                }
            }
            ui.add_space(4.0);
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Logbook Accumulator");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.view != View::Main {
                    if ui.button(self.t(T::Back)).clicked() {
                        self.view = View::Main;
                        self.recording = None;
                    }
                    return;
                }
                if ui.button(self.t(T::Settings)).clicked() {
                    self.view = View::Settings;
                }
                if ui.button(self.t(T::RumorsTab)).clicked() {
                    self.view = View::Rumors;
                }
                if ui.button(self.t(T::Reset)).clicked() {
                    self.reset();
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new(self.t(T::ScanNow)))
                    .clicked()
                {
                    self.start_scan(ui.ctx());
                }
            });
        });
    }

    /// Edycja typu, oceny i opisu rumorów. Zmiany działają od razu (także na bieżącą pulę).
    fn rumors_view(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(self.t(T::RumorsHint)).weak());
        ui.add_space(4.0);
        let mut changed: Vec<(String, RumorOverride)> = Vec::new();
        let names: Vec<String> = self.base_db.rumors.keys().cloned().collect();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Grid::new("rumors")
                    .num_columns(5)
                    .striped(true)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new(self.t(T::RumorName)).strong());
                        ui.label(RichText::new(self.t(T::RumorType)).strong());
                        ui.label(RichText::new(self.t(T::RumorScore)).strong());
                        ui.label(RichText::new(self.t(T::RumorDesc)).strong());
                        ui.label("");
                        ui.end_row();

                        for name in &names {
                            let base = &self.base_db.rumors[name];
                            let mut r = self.db.rumors[name].clone();
                            let edited = !RumorOverride::diff(base, &r).is_empty();

                            let label = RichText::new(name.as_str()).strong();
                            ui.label(if edited {
                                label.color(PRIORITY_COLOR)
                            } else {
                                label
                            });

                            let mut any = false;
                            egui::ComboBox::from_id_salt(("kind", name))
                                .width(90.0)
                                .selected_text(self.t(kind_label(r.kind)))
                                .show_ui(ui, |ui| {
                                    for k in Kind::ALL {
                                        any |= ui
                                            .selectable_value(&mut r.kind, k, self.t(kind_label(k)))
                                            .changed();
                                    }
                                });

                            ui.horizontal(|ui| {
                                any |= ui
                                    .add(
                                        egui::DragValue::new(&mut r.score)
                                            .range(0.0..=10.0)
                                            .speed(0.05)
                                            .fixed_decimals(1),
                                    )
                                    .changed();
                                let tier = crate::db::tier_for_score(r.score);
                                ui.label(RichText::new(tier).strong().color(tier_color(tier)));
                            });

                            any |= ui
                                .add(egui::TextEdit::singleline(&mut r.desc).desired_width(200.0))
                                .changed();

                            if ui
                                .add_enabled(
                                    edited,
                                    egui::Button::new(self.t(T::RestoreOne)).small(),
                                )
                                .clicked()
                            {
                                changed.push((name.clone(), RumorOverride::default()));
                            } else if any {
                                changed.push((name.clone(), RumorOverride::diff(base, &r)));
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(8.0);
                let any_edited = !self.cfg.rumor_overrides.is_empty();
                if ui
                    .add_enabled(any_edited, egui::Button::new(self.t(T::RestoreAllRumors)))
                    .clicked()
                {
                    for name in &names {
                        changed.push((name.clone(), RumorOverride::default()));
                    }
                }
            });

        if !changed.is_empty() {
            for (name, o) in changed {
                if o.is_empty() {
                    self.cfg.rumor_overrides.remove(&name);
                } else {
                    self.cfg.rumor_overrides.insert(name, o);
                }
            }
            self.db = Arc::new(self.base_db.with_overrides(&self.cfg.rumor_overrides));
            self.rumors_dirty = true;
        }
        // Zapis dopiero po puszczeniu myszy (przeciąganie oceny zmienia ją co klatkę)
        if self.rumors_dirty && !ui.input(|i| i.pointer.any_down()) {
            self.rumors_dirty = false;
            self.save();
        }
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let hint = self
                .t(T::HintKeys)
                .replace("{scan}", &self.cfg.hotkey_scan)
                .replace("{reset}", &self.cfg.hotkey_reset)
                .replace("{price}", &self.cfg.hotkey_price);
            ui.label(RichText::new(hint).weak());
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| match &self.status {
                    Status::Idle => {}
                    Status::Scanning => {
                        ui.spinner();
                    }
                    Status::Done { found: 0, .. } => {
                        ui.label(
                            RichText::new(self.t(T::NothingDetected))
                                .color(Color32::from_rgb(230, 120, 90)),
                        );
                    }
                    Status::Done { found, ms } => {
                        let s = self
                            .t(T::Detected)
                            .replace("{n}", &found.to_string())
                            .replace("{ms}", &ms.to_string());
                        ui.label(RichText::new(s).weak());
                    }
                    Status::Error(e) => {
                        ui.label(
                            RichText::new(self.t(T::ScanError))
                                .color(Color32::from_rgb(230, 90, 90)),
                        )
                        .on_hover_text(e);
                    }
                },
            );
        });
        if let Some(e) = &self.hotkey_error {
            ui.label(
                RichText::new(self.t(T::HotkeyTaken).replace("{keys}", e))
                    .color(Color32::from_rgb(230, 120, 90)),
            );
        }
        if self.tray.is_none() {
            ui.label(RichText::new(self.t(T::TrayFailed)).weak().small());
        }
        ui.label(
            RichText::new(format!("v{}", update::CURRENT_VERSION))
                .weak()
                .small(),
        );
    }

    fn main_view(&mut self, ui: &mut egui::Ui) {
        if self.pool.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(self.t(T::EmptyPool)).italics());
                ui.add_space(8.0);
                ui.label(RichText::new(self.t(T::OverlayHint)).weak().small());
            });
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| self.logbook_summary(ui, false));
    }

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let old_lang = self.cfg.lang;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Grid::new("settings")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(self.t(T::Language));
                        egui::ComboBox::from_id_salt("lang")
                            .selected_text(self.cfg.lang.label())
                            .show_ui(ui, |ui| {
                                for l in Lang::ALL {
                                    changed |= ui
                                        .selectable_value(&mut self.cfg.lang, l, l.label())
                                        .changed();
                                }
                            });
                        ui.end_row();

                        ui.label(self.t(T::Priority));
                        ui.horizontal(|ui| {
                            for (k, label) in [
                                (Kind::Map, T::Maps),
                                (Kind::Unique, T::Uniques),
                                (Kind::Boss, T::Bosses),
                            ] {
                                let text = self.t(label);
                                changed |=
                                    ui.radio_value(&mut self.cfg.priority, k, text).changed();
                            }
                        });
                        ui.end_row();

                        for (action, label) in [
                            (Action::Scan, T::HotkeyScan),
                            (Action::Reset, T::HotkeyReset),
                            (Action::Price, T::HotkeyPrice),
                        ] {
                            ui.label(format!("{} – {}", self.t(T::Hotkeys), self.t(label)));
                            ui.horizontal(|ui| {
                                let current = match action {
                                    Action::Scan => &self.cfg.hotkey_scan,
                                    Action::Reset => &self.cfg.hotkey_reset,
                                    Action::Price => &self.cfg.hotkey_price,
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

                        ui.label(self.t(T::PriceUnitLabel));
                        egui::ComboBox::from_id_salt("price_unit")
                            .selected_text(unit_label(self.cfg.price_unit, self.cfg.lang))
                            .show_ui(ui, |ui| {
                                for u in crate::prices::PriceUnit::ALL {
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.cfg.price_unit,
                                            u,
                                            unit_label(u, self.cfg.lang),
                                        )
                                        .changed();
                                }
                            });
                        ui.end_row();

                        ui.label(self.t(T::PriceOcr));
                        ui.horizontal(|ui| {
                            let r = ui
                                .checkbox(&mut self.cfg.price_ocr, "")
                                .on_hover_text(self.t(T::PriceOcrHint));
                            if r.changed() {
                                changed = true;
                                let missing = crate::config::ocr_models_dir()
                                    .is_none_or(|d| !crate::ocr::models_present(&d));
                                if self.cfg.price_ocr && missing {
                                    self.start_ocr_download(ui.ctx());
                                }
                            }
                            if self.cfg.price_ocr {
                                match &self.ocr_download {
                                    OcrDownload::Running => {
                                        ui.spinner();
                                        ui.label(self.t(T::OcrDownloading));
                                    }
                                    OcrDownload::Failed(e) => {
                                        ui.colored_label(
                                            ui.visuals().error_fg_color,
                                            format!("{} {e}", self.t(T::OcrFailed)),
                                        );
                                        if ui.button("↻").clicked() {
                                            self.start_ocr_download(ui.ctx());
                                        }
                                    }
                                    OcrDownload::Idle => {
                                        if crate::config::ocr_models_dir()
                                            .is_some_and(|d| crate::ocr::models_present(&d))
                                        {
                                            ui.weak(self.t(T::OcrReady));
                                        }
                                    }
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(self.t(T::PriceDebug));
                        ui.horizontal(|ui| {
                            changed |= ui
                                .checkbox(&mut self.cfg.price_debug, "")
                                .on_hover_text(self.t(T::PriceDebugHint))
                                .changed();
                            if let Some(dir) = crate::config::price_debug_dir() {
                                if ui.button(self.t(T::OpenFolder)).clicked() {
                                    open_folder(&dir);
                                }
                            }
                        });
                        ui.end_row();

                        ui.label(self.t(T::SimpleView));
                        changed |= ui.checkbox(&mut self.cfg.simple_view, "").changed();
                        ui.end_row();

                        ui.label(self.t(T::CheckUpdates));
                        changed |= ui.checkbox(&mut self.cfg.check_updates, "").changed();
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
                        changed |= ui
                            .add(egui::DragValue::new(v).range(range).speed(5))
                            .changed();
                    }
                    for (label, v) in [(T::OffsetX, &mut a.offset_x), (T::OffsetY, &mut a.offset_y)]
                    {
                        ui.label(tr(self.cfg.lang, label));
                        changed |= ui
                            .add(egui::DragValue::new(v).range(-1500..=1500).speed(5))
                            .changed();
                    }
                });

                ui.separator();
                ui.label(RichText::new(self.t(T::ScaleMultiplier)).strong());
                ui.label(RichText::new(self.t(T::ScaleHint)).weak());
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.cfg.scale_multiplier, 0.5..=2.0)
                            .step_by(0.01)
                            .fixed_decimals(2),
                    )
                    .changed();

                ui.separator();
                ui.label(RichText::new(self.t(T::Calibration)).strong());
                self.calibration(ui);

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(self.t(T::Restore)).clicked() {
                        // Język i własne oceny rumorów zostają (oceny mają osobne „przywróć”)
                        let lang = self.cfg.lang;
                        let rumor_overrides = std::mem::take(&mut self.cfg.rumor_overrides);
                        self.cfg = Config {
                            lang,
                            rumor_overrides,
                            ..Config::default()
                        };
                        self.apply_hotkeys();
                        changed = true;
                    }
                    if let Some(p) = crate::config::config_path() {
                        ui.label(
                            RichText::new(format!("{}: {}", self.t(T::ConfigFile), p.display()))
                                .weak()
                                .small(),
                        );
                    }
                });
            });
        if self.cfg.lang != old_lang {
            if let Some(t) = &self.tray {
                t.set_lang(self.cfg.lang);
            }
        }
        if changed {
            self.save();
        }
    }

    fn calibration(&mut self, ui: &mut egui::Ui) {
        let Some(tex) = &self.last_texture else {
            ui.label(RichText::new(self.t(T::NoCapture)).weak());
            return;
        };
        let hint = self
            .t(T::CalibrationHint)
            .replace("{th}", &format!("{:.2}", matcher::DEFAULT_THRESHOLD));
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
                    let color = if hit {
                        Color32::from_rgb(90, 200, 110)
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    ui.label(
                        RichText::new(format!("{:.3}  {}", d.score, d.name))
                            .monospace()
                            .color(color),
                    );
                }
            });
        });
    }

    fn main_window(&mut self, ctx: &egui::Context) {
        if !self.main_open {
            return;
        }
        let mut builder = egui::ViewportBuilder::default()
            .with_title("PoE Logbook Accumulator")
            .with_app_id("poe-logbook-accumulator")
            .with_inner_size([480.0, 560.0])
            .with_min_inner_size([360.0, 300.0]);
        if let Some(icon) = window_icon() {
            builder = builder.with_icon(icon);
        }
        ctx.show_viewport_immediate(main_viewport_id(), builder, |ui, _class| {
            self.handle_recording(ui);
            egui::Panel::top("top").show(ui, |ui| {
                ui.add_space(4.0);
                self.top_bar(ui);
                self.update_banner(ui);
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
                View::Rumors => self.rumors_view(ui),
            });
            if ui.input(|i| i.viewport().close_requested()) {
                if self.rumors_dirty {
                    self.rumors_dirty = false;
                    self.save();
                }
                self.main_open = false;
                self.recording = None;
                if self.tray.is_none() {
                    // Bez traya nie byłoby jak wrócić do programu – zamknięcie okna kończy program.
                    ui.ctx()
                        .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        });
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0] // overlay: przezroczyste tło
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages(ctx);
        self.handle_hotkeys(ctx);
        self.handle_tray(ctx);
        self.handle_update();
        self.handle_defaults();
        self.track_cursor(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if !self.window_tweaked {
            self.window_tweaked = true;
            disable_window_shadow(frame);
            self.x11_window = x11_window_id(frame);
        }
        self.overlay_ui(ui);
        let ctx = ui.ctx().clone();
        self.main_window(&ctx);
    }
}

/// Wątek sprawdzający nowe wydania: przy starcie i potem co kilka godzin.
fn spawn_update_checker(tx: Sender<UpdateInfo>, ctx: egui::Context) {
    std::thread::spawn(move || loop {
        match update::check() {
            Ok(Some(info)) => {
                if tx.send(info).is_err() {
                    return; // aplikacja się zamyka
                }
                ctx.request_repaint();
            }
            Ok(None) => {}
            Err(e) => eprintln!("sprawdzanie aktualizacji: {e}"),
        }
        std::thread::sleep(update::CHECK_INTERVAL);
    });
}

/// Wątek pobierający domyślne oceny rumorów z repo: przy starcie i potem co kilka godzin.
fn spawn_defaults_fetcher(tx: Sender<String>, ctx: egui::Context) {
    std::thread::spawn(move || loop {
        match update::fetch_rumor_db() {
            Ok(json) => {
                if tx.send(json).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            Err(e) => eprintln!("pobieranie domyślnych ocen: {e}"),
        }
        std::thread::sleep(update::CHECK_INTERVAL);
    });
}

fn unit_label(u: crate::prices::PriceUnit, lang: Lang) -> &'static str {
    use crate::prices::PriceUnit::*;
    match u {
        Chaos => "Chaos (c)",
        Exalted => "Exalted (ex)",
        Divine => "Divine (div)",
        Auto => tr(lang, T::PriceUnitAuto),
    }
}

/// Prostokąt pasa z cenami przy panelu (px fizyczne) albo None, gdy nie ma czego pokazać.
fn inline_rect(rows: &[(Reward, ScreenRow)], monitor_height: u32) -> Option<(f32, f32, f32, f32)> {
    // nic do pokazania przy panelu (np. same „Unique …”) – wtedy okienko z listą
    if !rows
        .iter()
        .any(|(r, _)| matches!(r.name, RewardName::Item(_) | RewardName::Unknown(_)))
    {
        return None;
    }
    let k = monitor_height as f32 / crate::BASE_HEIGHT;
    let right = rows.iter().map(|(_, r)| r.right).fold(f32::MIN, f32::max);
    let top = rows.iter().map(|(_, r)| r.top).fold(f32::MAX, f32::min) - 10.0 * k;
    let bottom = rows.iter().map(|(_, r)| r.bottom).fold(f32::MIN, f32::max) + 10.0 * k;
    Some((right + PRICE_GAP * k, top, PRICE_WIDTH * k, bottom - top))
}

/// Windows (DWM) rysuje oknom bez ramki cień i – na Windows 11 – zaokrąglone rogi; egui włącza
/// to celowo. Na przezroczystym overlayu wygląda to jak „kulka” albo ramka, więc wyłączamy oba.
/// Do tego inicjalizujemy atrybuty okna warstwowego (inaczej overlay jest niewidoczny).
#[cfg(windows)]
fn disable_window_shadow(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    };
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let set = |attr: u32, value: i32| unsafe {
        // Błędy pomijamy: na starszym Windows atrybutu rogów po prostu nie ma.
        DwmSetWindowAttribute(hwnd, attr as _, (&value as *const i32).cast(), 4);
    };
    set(DWMWA_NCRENDERING_POLICY as u32, DWMNCRP_DISABLED);
    set(DWMWA_WINDOW_CORNER_PREFERENCE as u32, DWMWCP_DONOTROUND);

    // „Klikanie przez okno” (mouse passthrough) winit robi stylem WS_EX_LAYERED, ale nie wywołuje
    // SetLayeredWindowAttributes – a okno warstwowe bez tego Windows w ogóle NIE wyświetla
    // (overlay istniał, ale był niewidoczny). Tak samo robi GLFW: pełna nieprzezroczystość
    // okna, przezroczystość per piksel zostaje po stronie DWM.
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, GWL_EXSTYLE, LWA_ALPHA, WS_EX_LAYERED,
    };
    unsafe {
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0 {
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
    }
}

#[cfg(not(windows))]
fn disable_window_shadow(_frame: &eframe::Frame) {}

/// Id okna X11 (Linux przez X11/XWayland); na Wayland i Windows – brak.
#[cfg(target_os = "linux")]
fn x11_window_id(frame: &eframe::Frame) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn x11_window_id(_frame: &eframe::Frame) -> Option<u32> {
    None
}

fn main_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("main-window")
}

/// Do testów bez gry: `POE_LOGBOOK_TEST_IMAGE=zrzut.png [POE_LOGBOOK_TEST_HEIGHT=1080]` –
/// skan bierze obraz z pliku zamiast z ekranu (i wykonuje się raz od razu po starcie),
/// a overlay pojawia się przy aktualnej pozycji kursora i nie chowa się sam.
const TEST_IMAGE_ENV: &str = "POE_LOGBOOK_TEST_IMAGE";
/// `POE_LOGBOOK_TEST_MAIN=1` – otwórz od razu okno główne.
const TEST_MAIN_ENV: &str = "POE_LOGBOOK_TEST_MAIN";

/// `POE_LOGBOOK_TEST_PRICE=panel.png [POE_LOGBOOK_TEST_HEIGHT=1440]` – pricecheck z pliku
/// (wykonuje się raz od razu po starcie).
/// Czas na schowanie overlaya przed zrzutem (kilka klatek okna).
const OVERLAY_HIDE_WAIT: Duration = Duration::from_millis(150);

const TEST_PRICE_ENV: &str = "POE_LOGBOOK_TEST_PRICE";

fn test_price_image() -> Option<Result<capture::PanelCapture, capture::CaptureError>> {
    let path = std::env::var(TEST_PRICE_ENV).ok()?;
    Some(
        image::open(&path)
            .map_err(|e| capture::CaptureError(format!("{path}: {e}")))
            .map(|img| {
                let image = img.to_rgb8();
                let monitor_height = std::env::var("POE_LOGBOOK_TEST_HEIGHT")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1440);
                let rect = capture::cursor_monitor()
                    .map(|(_, r)| r)
                    .unwrap_or((0, 0, 2560, 1440));
                capture::PanelCapture {
                    image,
                    monitor_height,
                    cursor: capture::cursor_position(),
                    monitor_rect: rect,
                }
            }),
    )
}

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
                capture::Capture {
                    image,
                    monitor_height,
                    cursor: capture::cursor_position(),
                    monitor_rect: (0, 0, 2560, 1440),
                }
            }),
    )
}

fn kind_label(k: Kind) -> T {
    match k {
        Kind::Map => T::Maps,
        Kind::Unique => T::Uniques,
        Kind::Boss => T::Bosses,
    }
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

/// Ikona okna z wbudowanego assets/icon.ico.
pub fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.ico"))
        .ok()?
        .to_rgba8();
    Some(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// Okno główne eframe = overlay: bez ramki, przezroczysty, na wierzchu, bez fokusu i kliknięć,
/// niewidoczny na pasku zadań. Startuje jako 1×1 (schowany).
pub fn native_options() -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PoE Logbook Accumulator – overlay")
        .with_app_id("poe-logbook-accumulator-overlay")
        .with_inner_size([1.0, 1.0])
        .with_position([0.0, 0.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_taskbar(false)
        .with_active(false)
        .with_mouse_passthrough(true);
    // KWin (i inne WM-y) stawiają aktywną grę na pełnym ekranie (także „bez ramek”) WYŻEJ niż okna
    // „zawsze na wierzchu” – nawet typu tooltip. Okno override-redirect jest poza kontrolą WM,
    // a na wierzch podnosimy je sami (`raise_overlay`). Działa przez X11/XWayland.
    #[cfg(target_os = "linux")]
    {
        viewport = viewport
            .with_window_type(egui::X11WindowType::Tooltip)
            .with_override_redirect(true);
    }
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

/// Nowy folder trybu debug pricechecka; zostawia tylko kilka ostatnich (zrzuty są duże).
fn new_debug_dir() -> Option<std::path::PathBuf> {
    const KEEP: usize = 5;
    let base = crate::config::price_debug_dir()?;
    std::fs::create_dir_all(&base).ok()?;
    let mut old: Vec<_> = std::fs::read_dir(&base)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("scan_"))
        .map(|e| e.path())
        .collect();
    old.sort();
    for p in old.iter().take((old.len() + 1).saturating_sub(KEEP)) {
        let _ = std::fs::remove_dir_all(p);
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = base.join(format!("scan_{secs}"));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn debug_header(multiplier: f32) -> String {
    format!(
        "PoE Logbook Accumulator {} ({} {})\nkorekta skali: {multiplier:.3}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

fn write_debug(dir: &std::path::Path, log: &str, files: &[(String, image::RgbImage)]) {
    let mut log = log.to_owned();
    for (name, img) in files {
        if let Err(e) = img.save(dir.join(name)) {
            log += &format!("zapis {name}: {e}\n");
        }
    }
    if let Err(e) = std::fs::write(dir.join("log.txt"), log) {
        eprintln!("pricecheck debug: zapis logu w {}: {e}", dir.display());
    }
}

/// Otwiera folder w menedżerze plików systemu.
fn open_folder(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
    let cmd = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(cmd).arg(p).spawn() {
        eprintln!("{cmd} {}: {e}", p.display());
    }
}
