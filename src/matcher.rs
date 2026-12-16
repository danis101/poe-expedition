//! Dopasowanie template'ów: znormalizowana korelacja wzajemna (odpowiednik OpenCV TM_CCOEFF_NORMED).
//!
//! Pełne przeszukanie każdej pozycji jest drogie (obraz ~750x600 × template ~150x30), więc:
//! 1. szukamy zgrubnie na obrazie i template'cie zmniejszonych `f` razy,
//! 2. kilka najlepszych kandydatów doprecyzowujemy w pełnej rozdzielczości (okno ±f px).
//!
//! Template'y liczone są równolegle na wszystkich rdzeniach.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use image::{imageops, imageops::FilterType, GrayImage};

use crate::db::Database;

/// Domyślny próg jak w prototypie (OpenCV, 0.68).
pub const DEFAULT_THRESHOLD: f32 = 0.68;
/// Ilu kandydatów z etapu zgrubnego sprawdzamy w pełnej rozdzielczości.
const COARSE_CANDIDATES: usize = 5;
/// Docelowa minimalna wysokość template'u na etapie zgrubnym (px).
const COARSE_MIN_HEIGHT: u32 = 8;
/// Względne skale, w których sprawdzamy każdy template. Tooltip w grze potrafi różnić się od
/// template'ów o kilka % (inna liga, inna rozdzielczość źródła template'u), a NCC przy tekście
/// spada mocno już przy ~2% różnicy – dlatego szukamy w kilku skalach i bierzemy najlepszą.
pub const WIDE_STEPS: [f32; 9] = [1.0, 0.985, 1.015, 0.97, 1.03, 0.955, 1.045, 0.94, 1.06];
/// Po znalezieniu właściwej skali kolejne skany sprawdzają tylko jej najbliższe otoczenie.
pub const NARROW_STEPS: [f32; 3] = [1.0, 0.985, 1.015];

#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub name: &'static str,
    pub score: f32,
    pub x: u32,
    pub y: u32,
    /// Skala template'u, przy której padł najlepszy wynik.
    pub scale: f32,
}

/// Obraz w odcieniach szarości jako f32 + sumy prefiksowe (do szybkiej średniej/wariancji okna).
struct Plane {
    w: usize,
    h: usize,
    px: Vec<f32>,
    sum: Vec<f64>,
    sum_sq: Vec<f64>,
}

impl Plane {
    fn new(img: &GrayImage) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let px: Vec<f32> = img.as_raw().iter().map(|&v| v as f32).collect();
        let stride = w + 1;
        let mut sum = vec![0f64; stride * (h + 1)];
        let mut sum_sq = vec![0f64; stride * (h + 1)];
        for y in 0..h {
            let (mut row, mut row_sq) = (0f64, 0f64);
            for x in 0..w {
                let v = px[y * w + x] as f64;
                row += v;
                row_sq += v * v;
                sum[(y + 1) * stride + x + 1] = sum[y * stride + x + 1] + row;
                sum_sq[(y + 1) * stride + x + 1] = sum_sq[y * stride + x + 1] + row_sq;
            }
        }
        Self {
            w,
            h,
            px,
            sum,
            sum_sq,
        }
    }

    #[inline]
    fn window_stats(&self, x: usize, y: usize, tw: usize, th: usize) -> (f64, f64) {
        let s = self.w + 1;
        let rect = |t: &[f64]| {
            t[(y + th) * s + x + tw] - t[y * s + x + tw] - t[(y + th) * s + x] + t[y * s + x]
        };
        (rect(&self.sum), rect(&self.sum_sq))
    }
}

/// Template po odjęciu średniej (Σt' = 0), z zapamiętaną normą Σt'².
struct ZeroMeanTemplate {
    w: usize,
    h: usize,
    px: Vec<f32>,
    norm_sq: f64,
}

impl ZeroMeanTemplate {
    fn new(img: &GrayImage) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let raw = img.as_raw();
        let mean = raw.iter().map(|&v| v as f64).sum::<f64>() / raw.len() as f64;
        let px: Vec<f32> = raw.iter().map(|&v| (v as f64 - mean) as f32).collect();
        let norm_sq = px.iter().map(|&v| (v as f64) * (v as f64)).sum();
        Self { w, h, px, norm_sq }
    }
}

/// Iloczyn skalarny z 8 niezależnymi akumulatorami – kompilator ładnie to wektoryzuje.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let chunks = a.len() / 8;
    for i in 0..chunks {
        for l in 0..8 {
            acc[l] += a[i * 8 + l] * b[i * 8 + l];
        }
    }
    let mut s: f32 = acc.iter().sum();
    for i in chunks * 8..a.len() {
        s += a[i] * b[i];
    }
    s
}

/// Wartość NCC dla template'u w lewym górnym rogu (x, y).
#[inline]
fn ncc_at(img: &Plane, t: &ZeroMeanTemplate, x: usize, y: usize) -> f32 {
    let mut num = 0f64;
    for r in 0..t.h {
        let irow = &img.px[(y + r) * img.w + x..][..t.w];
        num += dot(&t.px[r * t.w..][..t.w], irow) as f64;
    }
    let n = (t.w * t.h) as f64;
    let (s, s2) = img.window_stats(x, y, t.w, t.h);
    let var = s2 - s * s / n;
    let denom = (t.norm_sq * var).sqrt();
    if var <= 1e-6 || denom <= 1e-6 {
        return 0.0;
    }
    (num / denom) as f32
}

/// Mapa NCC dla wszystkich pozycji (w_out × h_out).
fn ncc_map(img: &Plane, t: &ZeroMeanTemplate) -> (Vec<f32>, usize, usize) {
    let (mw, mh) = (img.w - t.w + 1, img.h - t.h + 1);
    let mut map = vec![0f32; mw * mh];
    for y in 0..mh {
        for x in 0..mw {
            map[y * mw + x] = ncc_at(img, t, x, y);
        }
    }
    (map, mw, mh)
}

/// `n` najlepszych maksimów z tłumieniem sąsiedztwa (żeby nie brać 5 razy tego samego miejsca).
fn top_peaks(
    map: &mut [f32],
    mw: usize,
    mh: usize,
    n: usize,
    rx: usize,
    ry: usize,
) -> Vec<(usize, usize)> {
    let mut peaks = Vec::with_capacity(n);
    for _ in 0..n {
        let Some((idx, &best)) = map.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else {
            break;
        };
        if best <= 0.0 {
            break;
        }
        let (px, py) = (idx % mw, idx / mw);
        peaks.push((px, py));
        for y in py.saturating_sub(ry)..(py + ry + 1).min(mh) {
            for x in px.saturating_sub(rx)..(px + rx + 1).min(mw) {
                map[y * mw + x] = f32::NEG_INFINITY;
            }
        }
    }
    peaks
}

/// Zmniejszenie obrazu f razy przez uśrednianie bloków f×f.
fn box_downscale(img: &GrayImage, f: u32) -> GrayImage {
    let (w, h) = (img.width() / f, img.height() / f);
    GrayImage::from_fn(w.max(1), h.max(1), |x, y| {
        let mut s = 0u32;
        for dy in 0..f {
            for dx in 0..f {
                s += img.get_pixel(
                    (x * f + dx).min(img.width() - 1),
                    (y * f + dy).min(img.height() - 1),
                )[0] as u32;
            }
        }
        image::Luma([(s / (f * f)) as u8])
    })
}

fn scale_template(t: &GrayImage, scale: f32) -> Option<GrayImage> {
    let w = (t.width() as f32 * scale) as u32;
    let h = (t.height() as f32 * scale) as u32;
    if w < 4 || h < 4 {
        return None;
    }
    let filter = if scale < 1.0 {
        FilterType::Triangle
    } else {
        FilterType::CatmullRom
    };
    Some(imageops::resize(t, w, h, filter))
}

/// Najlepszy wynik jednego template'u w obrazie: (score, x, y).
fn best_match(
    full: &Plane,
    full_img: &GrayImage,
    coarse: &CoarseCache,
    tmpl: &GrayImage,
) -> Option<(f32, usize, usize)> {
    let t_full = ZeroMeanTemplate::new(tmpl);
    if t_full.w > full.w || t_full.h > full.h || t_full.norm_sq <= 0.0 {
        return None;
    }

    let f = (tmpl.height() / COARSE_MIN_HEIGHT).clamp(1, 4);
    if f == 1 {
        let (map, mw, _) = ncc_map(full, &t_full);
        let (idx, &s) = map.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        return Some((s, idx % mw, idx / mw));
    }

    let small_img = coarse.get(full_img, f);
    let t_small = ZeroMeanTemplate::new(&box_downscale(tmpl, f));
    if t_small.w > small_img.w || t_small.h > small_img.h || t_small.norm_sq <= 0.0 {
        return None;
    }
    let (mut map, mw, mh) = ncc_map(&small_img, &t_small);
    let peaks = top_peaks(
        &mut map,
        mw,
        mh,
        COARSE_CANDIDATES,
        t_small.w / 2,
        t_small.h / 2,
    );

    let f = f as usize;
    let (max_x, max_y) = (full.w - t_full.w, full.h - t_full.h);
    let mut best: Option<(f32, usize, usize)> = None;
    for (cx, cy) in peaks {
        let (x0, y0) = (
            (cx * f).saturating_sub(f + 1),
            (cy * f).saturating_sub(f + 1),
        );
        let (x1, y1) = ((cx * f + f + 1).min(max_x), (cy * f + f + 1).min(max_y));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let s = ncc_at(full, &t_full, x, y);
                if best.is_none_or(|b| s > b.0) {
                    best = Some((s, x, y));
                }
            }
        }
    }
    best
}

/// Zmniejszone wersje obrazu współdzielone przez wątki (liczone raz na współczynnik f).
struct CoarseCache {
    planes: Mutex<Vec<(u32, std::sync::Arc<Plane>)>>,
}

impl CoarseCache {
    fn get(&self, img: &GrayImage, f: u32) -> std::sync::Arc<Plane> {
        let mut planes = self.planes.lock().unwrap();
        if let Some((_, p)) = planes.iter().find(|(k, _)| *k == f) {
            return p.clone();
        }
        let p = std::sync::Arc::new(Plane::new(&box_downscale(img, f)));
        planes.push((f, p.clone()));
        p
    }
}

/// Wynik każdego template'u (także poniżej progu) – przydatne do kalibracji i diagnostyki.
/// Szuka szeroko (±6% wokół `scale`).
pub fn score_all(db: &Database, img: &GrayImage, scale: f32) -> Vec<Detection> {
    score_steps(db, img, scale, &WIDE_STEPS)
}

/// Jak [`score_all`], ale tylko w skalach `scale × steps`.
pub fn score_steps(db: &Database, img: &GrayImage, scale: f32, steps: &[f32]) -> Vec<Detection> {
    // Lekkie rozmycie jak w prototypie (cv2.GaussianBlur 3x3 ≈ sigma 0.8) – tłumi szum/kompresję.
    let blurred = imageops::blur(img, 0.8);
    let full = Plane::new(&blurred);
    let coarse = CoarseCache {
        planes: Mutex::new(Vec::new()),
    };

    let next = AtomicUsize::new(0);
    let jobs = db.templates.len() * steps.len();
    // najlepszy wynik każdego template'u ze wszystkich skal
    // (score, x, y, skala) najlepszego dopasowania każdego template'u
    type Best = Option<(f32, usize, usize, f32)>;
    let best: Mutex<Vec<Best>> = Mutex::new(vec![None; db.templates.len()]);
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(jobs.max(1));

    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= jobs {
                    break;
                }
                let (ti, si) = (i / steps.len(), i % steps.len());
                let t = &db.templates[ti];
                let sc = scale * steps[si];
                let Some(scaled) = scale_template(&t.image, sc) else {
                    continue;
                };
                if let Some((score, x, y)) = best_match(&full, &blurred, &coarse, &scaled) {
                    let mut b = best.lock().unwrap();
                    if b[ti].is_none_or(|old| score > old.0) {
                        b[ti] = Some((score, x, y, sc));
                    }
                }
            });
        }
    });

    let results = Mutex::new(
        best.into_inner()
            .unwrap()
            .into_iter()
            .zip(db.templates.iter())
            .filter_map(|(m, t)| {
                m.map(|(score, x, y, scale)| Detection {
                    name: t.name,
                    score,
                    x: x as u32,
                    y: y as u32,
                    scale,
                })
            })
            .collect::<Vec<_>>(),
    );

    let mut out = results.into_inner().unwrap();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

/// Skan z zapamiętywaną skalą: `learned` to poprawka względem `scale` znaleziona wcześniej
/// (trzymana w pamięci do restartu). Najpierw szukamy wąsko wokół niej; gdy nic nie przejdzie
/// progu (albo poprawki jeszcze nie ma) – szeroko. Zwraca wyniki i nową poprawkę.
pub fn scan_adaptive(
    db: &Database,
    img: &GrayImage,
    scale: f32,
    learned: Option<f32>,
    threshold: f32,
) -> (Vec<Detection>, Option<f32>) {
    let learn = |scores: &[Detection]| -> Option<f32> {
        let mut r: Vec<f32> = scores
            .iter()
            .filter(|d| d.score >= threshold)
            .map(|d| d.scale / scale)
            .collect();
        r.sort_by(f32::total_cmp);
        r.get(r.len() / 2).copied()
    };
    if let Some(l) = learned {
        let scores = score_steps(db, img, scale * l, &NARROW_STEPS);
        if let Some(new) = learn(&scores) {
            return (scores, Some(new));
        }
    }
    let base = scale * learned.unwrap_or(1.0);
    let scores = score_steps(db, img, base, &WIDE_STEPS);
    let new = learn(&scores).or(learned);
    (scores, new)
}

/// Rumory wykryte z pewnością co najmniej `threshold`, od najlepszego dopasowania.
pub fn detect(db: &Database, img: &GrayImage, scale: f32, threshold: f32) -> Vec<Detection> {
    score_all(db, img, scale)
        .into_iter()
        .filter(|d| d.score >= threshold)
        .collect()
}
