//! Czytanie nagród z panelu „Runeshape Combinations” (pricecheck, beta).
//!
//! Nagrody są pisane zwykłą drukowaną czcionką, więc zamiast szablonu całej linii (jak przy
//! rumorach) mamy wzory pojedynczych znaków (`assets/glyphs`, wycięte z ekranu 1440p):
//! 1. jasne paski pergaminu = wiersze nagród; tekst jest w nich ciemny i wyrównany do prawej,
//! 2. tekst dzielimy na znaki po pustych kolumnach i każdy porównujemy ze wzorami (NCC),
//!    sklejając kawałki, gdy litera się rozpadła (np. „m” → „n” + „)”),
//! 3. odczyt dopasowujemy do listy znanych nazw (poe.ninja) – pojedyncze błędne litery nie szkodzą.
//!
//! Obraz musi być w skali 1440p (patrz [`normalize`]).

use image::{imageops, imageops::FilterType, RgbImage};

include!(concat!(env!("OUT_DIR"), "/glyphs.rs"));

/// Piksel tekstu: jasność poniżej tej wartości (i mało koloru).
const DARK: u8 = 120;
/// Maksymalne nasycenie piksela tekstu (odsiewa kolorowe ramki ikon).
const MAX_SAT: u8 = 60;
/// Przerwa (px) większa niż to oddziela słowa od ikon.
const WORD_GAP: usize = 14;
/// Przerwa (px) większa niż to między znakami = spacja.
const SPACE_GAP: usize = 5;
/// Kara za sklejanie kawałków w jedną literę (inaczej „lt” → „h”).
const MERGE_PENALTY: f32 = 0.8;
/// Minimalne podobieństwo odczytu do nazwy, żeby uznać dopasowanie.
pub const MIN_CONF: f32 = 0.65;

/// Nagrody bez konkretnego przedmiotu – rozpoznajemy, ale nie mają ceny.
pub const GENERIC: &[&str] = &[
    "Unique Ring",
    "Unique Belt",
    "Unique Amulet",
    "Unique Jewellery",
    "Unique Jewel",
    "Unique Weapon",
    "Unique Armour",
    "Unique Helmet",
    "Unique Gloves",
    "Unique Boots",
    "Unique Body Armour",
    "Unique Shield",
    "Unique Flask",
    "Unique Charm",
    "Rare Unique Item",
];
/// Wiersze, które pomijamy (jeszcze nieodkryte).
pub const SKIP: &[&str] = &["Undiscovered", "Runeshape Combinations"];

struct Glyph {
    /// Znak albo para sklejonych liter (np. „ry”, gdy ogonek „y” wchodzi pod „r”).
    text: String,
    w: usize,
    h: usize,
    /// „Tusz”: 255 − jasność.
    ink: Vec<f32>,
}

pub struct Alphabet {
    glyphs: Vec<Glyph>,
}

fn text_of(dir: &str) -> Option<String> {
    match dir.strip_prefix("lig_") {
        Some(l) if l.chars().all(|c| c.is_ascii_alphabetic()) && l.len() >= 2 => Some(l.into()),
        _ => char_of(dir).map(String::from),
    }
}

fn char_of(dir: &str) -> Option<char> {
    let (kind, rest) = dir.split_once('_').unwrap_or((dir, ""));
    match kind {
        "upper" | "lower" | "digit" => rest.chars().next(),
        _ => match dir {
            "apostrophe" => Some('\''),
            "paren_open" => Some('('),
            "paren_close" => Some(')'),
            "hyphen" => Some('-'),
            "comma" => Some(','),
            "dot" => Some('.'),
            "colon" => Some(':'),
            "percent" => Some('%'),
            "plus" => Some('+'),
            _ => None,
        },
    }
}

impl Alphabet {
    pub fn embedded() -> Self {
        let glyphs = GLYPHS
            .iter()
            .filter_map(|(dir, bytes)| {
                let text = text_of(dir)?;
                let img = image::load_from_memory(bytes).ok()?.to_luma8();
                Some(Glyph {
                    text,
                    w: img.width() as usize,
                    h: img.height() as usize,
                    ink: img.as_raw().iter().map(|&v| 255.0 - v as f32).collect(),
                })
            })
            .collect();
        Self { glyphs }
    }

    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }
}

/// Szerokość obszaru z panelem (px przy 1440p): panel otwiera się przy lewej krawędzi ekranu.
pub const PANEL_WIDTH: u32 = 820;

/// Zrzut (cały monitor albo już wycinek) → lewa część z panelem, w skali 1440p.
pub fn prepare(img: &RgbImage, scale: f32) -> RgbImage {
    let w = ((PANEL_WIDTH as f32 * scale) as u32).min(img.width());
    let left = imageops::crop_imm(img, 0, 0, w, img.height()).to_image();
    normalize(&left, scale)
}

/// Wycinek zrzutu z panelem, przeskalowany do 1440p.
#[derive(Clone)]
pub struct PanelView {
    pub image: RgbImage,
    /// Lewy górny róg wycinka na zrzucie (px zrzutu).
    pub origin: (u32, u32),
    /// Skala zrzutu względem 1440p: px obrazu `image` × `scale` = px zrzutu.
    pub scale: f32,
}

impl PanelView {
    /// Punkt obrazu `image` → punkt zrzutu.
    pub fn to_capture(&self, x: usize, y: usize) -> (f32, f32) {
        (
            self.origin.0 as f32 + x as f32 * self.scale,
            self.origin.1 as f32 + y as f32 * self.scale,
        )
    }
}

/// Odstęp kolejnych wierszy nagród przy 1440p (początek paska → początek następnego).
const ROW_PITCH: f32 = 63.0;
/// Prawa krawędź pergaminu wierszy w obrazie z [`prepare`] (px przy 1440p).
const ROW_RIGHT: f32 = 723.0;

/// Obrazy do odczytu: stały wycinek przy lewej krawędzi (pełny ekran) i, jeśli jest gdzie
/// indziej albo w innej skali, panel znaleziony na zrzucie (gra w oknie, szeroki ekran).
pub fn panel_views(img: &RgbImage, scale: f32) -> Vec<PanelView> {
    panel_views_logged(img, scale, &mut Vec::new())
}

/// Jak [`panel_views`], z opisem wyszukiwania panelu w `log` (tryb debug pricechecka).
pub fn panel_views_logged(img: &RgbImage, scale: f32, log: &mut Vec<String>) -> Vec<PanelView> {
    let mut out = vec![PanelView {
        image: prepare(img, scale),
        origin: (0, 0),
        scale,
    }];
    if let Some(v) = locate_logged(img, scale, log) {
        let same = v.origin.0 as f32 <= 40.0 * scale && (v.scale / scale - 1.0).abs() < 0.03;
        if same {
            log.push("locate: panel w miejscu pełnego ekranu – tylko stały wycinek".into());
        } else {
            out.push(v);
        }
    }
    out
}

/// Odczyt z [`panel_views`], z którego wyszło najwięcej rozpoznanych nagród (przy remisie
/// pierwszy – stały wycinek, jak dotąd).
pub fn read_best(
    img: &RgbImage,
    scale: f32,
    alphabet: &Alphabet,
    names: &[&str],
) -> (PanelView, Vec<PanelLine>) {
    let mut all = read_all(panel_views(img, scale), alphabet, names);
    let (view, lines, _) = all.swap_remove(best_of(&all));
    (view, lines)
}

/// Odczyt każdego wycinka: (wycinek, wiersze, liczba rozpoznanych nagród).
pub fn read_all(
    views: Vec<PanelView>,
    alphabet: &Alphabet,
    names: &[&str],
) -> Vec<(PanelView, Vec<PanelLine>, usize)> {
    read_all_with(views, names, |img| read_panel(img, alphabet))
}

/// Jak [`read_all`], z innym odczytem obrazu panelu (np. OCR).
pub fn read_all_with(
    views: Vec<PanelView>,
    names: &[&str],
    read: impl Fn(&RgbImage) -> Vec<PanelLine>,
) -> Vec<(PanelView, Vec<PanelLine>, usize)> {
    views
        .into_iter()
        .map(|view| {
            let lines = read(&view.image);
            let n = lines
                .iter()
                .filter(|l| {
                    resolve(&l.text, names.iter().copied())
                        .is_some_and(|r| !matches!(r.name, RewardName::Unknown(_)))
                })
                .count();
            (view, lines, n)
        })
        .collect()
}

/// Indeks odczytu z największą liczbą rozpoznanych nagród (przy remisie wcześniejszy).
pub fn best_of(all: &[(PanelView, Vec<PanelLine>, usize)]) -> usize {
    let mut best = 0;
    for (i, (_, _, n)) in all.iter().enumerate() {
        if *n > all[best].2 {
            best = i;
        }
    }
    best
}

/// Szuka panelu nagród w dowolnym miejscu zrzutu: kolumny z regularnymi jasnymi paskami
/// pergaminu (stały odstęp, podobna wysokość). Skala z odstępu wierszy, a jeśli zgadza się
/// z `scale` (±3%) – `scale` (np. po kalibracji).
pub fn locate(img: &RgbImage, scale: f32) -> Option<PanelView> {
    locate_logged(img, scale, &mut Vec::new())
}

fn locate_logged(img: &RgbImage, scale: f32, log: &mut Vec<String>) -> Option<PanelView> {
    const WIN: usize = 120;
    const STEP: usize = 8;
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w <= WIN || h < 100 {
        log.push(format!("locate: obraz za mały ({w}x{h})"));
        return None;
    }
    // jasny, ciepły pergamin; biel (strony WWW, okna) i szarości odpadają
    let parchment: Vec<bool> = img
        .pixels()
        .map(|p| {
            let [r, g, b] = p.0;
            let gray = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
            (151..=235).contains(&gray) && r as i32 - b as i32 >= 10
        })
        .collect();
    // sumy prefiksowe pikseli pergaminu w wierszach
    let mut pre = vec![0u32; (w + 1) * h];
    for y in 0..h {
        for x in 0..w {
            pre[y * (w + 1) + x + 1] = pre[y * (w + 1) + x] + parchment[y * w + x] as u32;
        }
    }
    log.push(format!(
        "locate: zrzut {w}x{h}, skala z ustawień {scale:.3}, pikseli pergaminu {:.2}%",
        parchment.iter().filter(|&&p| p).count() as f32 * 100.0 / (w * h) as f32
    ));
    let mut best: Option<(Vec<(usize, usize)>, usize)> = None;
    // kolumna z największą liczbą pasków o wysokości wiersza (do opisu, gdy brak panelu)
    let mut most: (usize, usize, Vec<(usize, usize)>) = (0, 0, Vec::new());
    let mut bright = vec![false; h];
    for x in (0..w - WIN).step_by(STEP) {
        for (y, b) in bright.iter_mut().enumerate() {
            let n = pre[y * (w + 1) + x + WIN] - pre[y * (w + 1) + x];
            // jak w `strips`: 75. percentyl > 150
            *b = n as usize * 4 > WIN;
        }
        let r = runs(&bright, 20, 1);
        let plausible: Vec<_> = r.iter().copied().filter(|&(a, b)| b - a <= 100).collect();
        if plausible.len() > most.0 {
            most = (plausible.len(), x, plausible);
        }
        let chain = row_chain(&r);
        // przy remisie najbardziej prawe okno – najbliżej prawej krawędzi wierszy
        if chain.len() >= 2 && best.as_ref().is_none_or(|(c, _)| chain.len() >= c.len()) {
            best = Some((chain, x));
        }
    }
    let Some((chain, bx)) = best else {
        log.push(format!(
            "locate: brak ≥2 regularnych pasków; najwięcej pasków ({}) w kolumnie x={}: {:?}",
            most.0, most.1, most.2
        ));
        return None;
    };
    let pitch = (chain[chain.len() - 1].0 - chain[0].0) as f32 / (chain.len() - 1) as f32;
    let est = pitch / ROW_PITCH;
    let s = if (est / scale - 1.0).abs() < 0.03 {
        scale
    } else {
        est
    };
    // prawa krawędź: pierwsze 3 kolumny z rzędu, w których pasek jest prawie cały ciemny
    let rows: Vec<usize> = chain
        .iter()
        .flat_map(|&(a, b)| a + 3..b.saturating_sub(3))
        .collect();
    let dark = |x: usize| {
        let n = rows.iter().filter(|&&y| parchment[y * w + x]).count();
        n * 5 < rows.len()
    };
    let mut xr = w;
    let mut x = bx + WIN / 2;
    while x + 3 < w {
        if (x..x + 3).all(dark) {
            xr = x;
            break;
        }
        x += 1;
    }
    let x0 = (xr as f32 - ROW_RIGHT * s).max(0.0) as u32;
    let x1 = ((xr as f32 + (PANEL_WIDTH as f32 - ROW_RIGHT) * s) as u32).min(w as u32);
    let y0 = (chain[0].0 as f32 - pitch).max(0.0) as u32;
    let y1 = ((chain[chain.len() - 1].1 as f32 + pitch) as u32).min(h as u32);
    log.push(format!(
        "locate: wiersze {chain:?} (okno x={bx}), odstęp {pitch:.1}, skala z odstępu {est:.3} → {s:.3}, prawa krawędź x={xr}, wycinek ({x0},{y0})–({x1},{y1})"
    ));
    let crop = imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
    Some(PanelView {
        image: normalize(&crop, s),
        origin: (x0, y0),
        scale: s,
    })
}

/// Najdłuższy ciąg kolejnych pasków o podobnej wysokości i stałym odstępie (wiersze panelu).
fn row_chain(r: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let fits = |a: (usize, usize), b: (usize, usize), pitch: Option<f32>| {
        let (ha, hb) = ((a.1 - a.0) as f32, (b.1 - b.0) as f32);
        let p = (b.0 - a.0) as f32;
        (20.0..=100.0).contains(&ha)
            && (hb / ha - 1.0).abs() < 0.2
            && (1.1..=1.45).contains(&(p / ha))
            && pitch.is_none_or(|p0| (p - p0).abs() <= 3f32.max(0.06 * p0))
    };
    let mut best: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < r.len() {
        let mut chain = vec![r[i]];
        let mut pitch = None;
        while let Some(&next) = r.get(i + chain.len()) {
            let last = chain[chain.len() - 1];
            if !fits(last, next, pitch) {
                break;
            }
            pitch.get_or_insert((next.0 - last.0) as f32);
            chain.push(next);
        }
        i += chain.len().max(1);
        if chain.len() > best.len() {
            best = chain;
        }
    }
    if best.len() < 2 {
        best.clear();
    }
    best
}

/// Przeskalowanie zrzutu do 1440p. `scale` = jak dla template'ów (`scale_for`).
pub fn normalize(img: &RgbImage, scale: f32) -> RgbImage {
    if (scale - 1.0).abs() < 0.01 {
        return img.clone();
    }
    let w = (img.width() as f32 / scale).round().max(1.0) as u32;
    let h = (img.height() as f32 / scale).round().max(1.0) as u32;
    imageops::resize(img, w, h, FilterType::Lanczos3)
}

/// Prosta macierz bajtów (wiersz po wierszu).
struct Plane {
    w: usize,
    h: usize,
    gray: Vec<u8>,
    sat: Vec<u8>,
}

impl Plane {
    fn new(img: &RgbImage) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let mut gray = Vec::with_capacity(w * h);
        let mut sat = Vec::with_capacity(w * h);
        for p in img.pixels() {
            let [r, g, b] = p.0;
            // jak PIL „L”: ITU-R 601-2
            gray.push(((r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000) as u8);
            sat.push(r.max(g).max(b) - r.min(g).min(b));
        }
        Self { w, h, gray, sat }
    }
    #[inline]
    fn g(&self, x: usize, y: usize) -> u8 {
        self.gray[y * self.w + x]
    }
    #[inline]
    fn ink(&self, x: usize, y: usize) -> bool {
        let i = y * self.w + x;
        self.gray[i] < DARK && self.sat[i] < MAX_SAT
    }
}

/// Zakresy [a, b) z `true`, z łączeniem dziur o długości ≤ `max_gap`.
fn runs(mask: &[bool], min_len: usize, max_gap: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut cur: Option<(usize, usize)> = None;
    for (i, &v) in mask.iter().enumerate() {
        if !v {
            continue;
        }
        cur = match cur {
            Some((a, prev)) if i - prev - 1 <= max_gap => Some((a, i)),
            Some((a, prev)) => {
                if prev + 1 - a >= min_len {
                    out.push((a, prev + 1));
                }
                Some((i, i))
            }
            None => Some((i, i)),
        };
    }
    if let Some((a, prev)) = cur {
        if prev + 1 - a >= min_len {
            out.push((a, prev + 1));
        }
    }
    out
}

fn percentile(v: &mut [u8], p: f32) -> f32 {
    v.sort_unstable();
    // jak numpy (interpolacja liniowa)
    let pos = p / 100.0 * (v.len() - 1) as f32;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    v[lo] as f32 + (v[hi] as f32 - v[lo] as f32) * (pos - lo as f32)
}

/// Pionowe zakresy jasnych pasków pergaminu (mierzone na prawej części obrazu).
fn strips(p: &Plane) -> Vec<(usize, usize)> {
    let (x0, x1) = ((p.w as f32 * 0.6) as usize, p.w.saturating_sub(20));
    if x1 <= x0 {
        return Vec::new();
    }
    let mut row = vec![0u8; x1 - x0];
    let bright: Vec<bool> = (0..p.h)
        .map(|y| {
            row.copy_from_slice(&p.gray[y * p.w + x0..y * p.w + x1]);
            percentile(&mut row, 75.0) > 150.0
        })
        .collect();
    // Długa nazwa trafia do osobnego paska pod ikonami, oddzielonego 1-pikselową kreską –
    // za wysoki pasek (dwa sklejone) dzielimy na kawałki bez łączenia dziur.
    let tight = runs(&bright, 24, 0);
    runs(&bright, 24, 1)
        .into_iter()
        .flat_map(|(a, b)| {
            let parts: Vec<_> = tight
                .iter()
                .copied()
                .filter(|&(c, d)| c >= a && d <= b)
                .collect();
            if b - a > MAX_STRIP && parts.len() >= 2 {
                parts
            } else {
                vec![(a, b)]
            }
        })
        .collect()
}

/// Najwyższy pojedynczy pasek (1440p); wyższy to dwa sklejone.
const MAX_STRIP: usize = 70;

/// Prawy koniec paska: idąc od środka w prawo, pierwsze 3 kolumny z rzędu ciemniejsze niż pergamin.
fn right_limit(p: &Plane, y0: usize, y1: usize) -> usize {
    let mut col = vec![0u8; y1 - y0];
    let med: Vec<f32> = (0..p.w)
        .map(|x| {
            for (i, y) in (y0..y1).enumerate() {
                col[i] = p.g(x, y);
            }
            // ramka jest ciemna na całej wysokości; wysoka litera (np. „l”) w cienkim
            // pasku z samym tekstem bywa ciemna w ponad połowie wierszy, ale nie w 80%
            percentile(&mut col, 80.0)
        })
        .collect();
    let mut x = (p.w as f32 * 0.6) as usize;
    while x + 3 < p.w {
        if med[x..x + 3].iter().all(|&v| v < 140.0) {
            return x;
        }
        x += 1;
    }
    p.w
}

/// Wiersz tekstu: maska tuszu i szary wycinek (wys. × szer.), oba w skali 1440p.
pub struct Line {
    w: usize,
    h: usize,
    mask: Vec<bool>,
    gray: Vec<u8>,
    /// Położenie w obrazie: (x0, y0, x1, y1).
    pub rect: (usize, usize, usize, usize),
    /// Pasek ucięty krawędzią panelu (przewinięta lista) – tekst może być niepełny.
    pub clipped: bool,
    /// Pasek bez ikon (długa nazwa pod wierszem ikon).
    text_only: bool,
    /// Pionowy zakres paska w obrazie.
    strip: (usize, usize),
}

/// Początek tekstu (po ramce ikony) bliżej lewej krawędzi = pasek bez ikon.
const TEXT_ONLY_START: usize = 90;

/// Pełny pasek ma ok. 44–52 px (1440p); niższy jest ucięty krawędzią panelu.
const MIN_FULL_STRIP: usize = 36;

fn text_line(p: &Plane, y0: usize, y1: usize) -> Option<Line> {
    if y1 <= y0 + 4 {
        return None;
    }
    let x_end = right_limit(p, y0, y1).saturating_sub(2);
    let bh = y1 - y0;
    let ink = |x: usize, y: usize| p.ink(x, y0 + y);

    // pas wysokości tekstu z prawego końca (tam zawsze jest tekst)
    let tail0 = x_end.saturating_sub(120);
    let row_sum: Vec<usize> = (0..bh)
        .map(|y| (tail0..x_end).filter(|&x| ink(x, y)).count())
        .collect();
    let rows = runs(&row_sum.iter().map(|&s| s > 0).collect::<Vec<_>>(), 1, 3);
    let &(ra, rb) = rows
        .iter()
        .max_by_key(|(a, b)| row_sum[*a..*b].iter().sum::<usize>())?;
    let (lo, hi) = (ra.saturating_sub(6), (rb + 6).min(bh));

    // ramka ikony = ciemna pionowa linia ≥ 30 px (żaden znak tekstu nie jest tak wysoki; próg
    // 130, bo przy 150 cień pergaminu nad i pod literą wydłużał ją do ponad 30 px)
    // pasek ucięty krawędzią panelu (przewijanie) bywa niższy niż 30 px – wtedy ramka ikony
    // zajmuje prawie całą wysokość (litery mają najwyżej ~18 px)
    let need = 30.min(bh.saturating_sub(3)).max(21);
    let mut start = 0;
    for x in 0..x_end.saturating_sub(60) {
        let mut run = 0;
        for y in 0..bh {
            if p.g(x, y0 + y) < 130 {
                run += 1;
                if run >= need {
                    start = x + 1;
                    break;
                }
            } else {
                run = 0;
            }
        }
    }
    if start >= x_end {
        return None;
    }
    let cols: Vec<bool> = (start..x_end)
        .map(|x| (lo..hi).any(|y| ink(x, y)))
        .collect();
    let groups = runs(&cols, 1, WORD_GAP);
    let &(mut x0, x1) = groups.last()?;
    for &(a, b) in groups.iter().rev().skip(1) {
        if x0 - b > 40 {
            break;
        }
        x0 = a;
    }
    let (x0, x1) = (x0 + start, x1 + start);

    let used: Vec<bool> = (lo..hi).map(|y| (x0..x1).any(|x| ink(x, y))).collect();
    let r = runs(&used, 1, 3);
    let (a, b) = (r.first()?.0, r.last()?.1);
    let (a, b) = (lo + a.saturating_sub(1), (lo + b + 1).min(hi));

    let (w, h) = (x1 - x0, b - a);
    let mut mask = Vec::with_capacity(w * h);
    let mut gray = Vec::with_capacity(w * h);
    for y in a..b {
        for x in x0..x1 {
            mask.push(ink(x, y));
            gray.push(p.g(x, y0 + y));
        }
    }
    let mut line = Line {
        clipped: false,
        text_only: start < TEXT_ONLY_START,
        strip: (y0, y1),
        w,
        h,
        mask,
        gray,
        rect: (x0, y0 + a, x1, y0 + b),
    };
    line.remove_underline();
    Some(line)
}

impl Line {
    /// Podkreślenie (np. „Unique”) skleja litery – czyścimy wiersze z długim ciągiem tuszu.
    fn remove_underline(&mut self) {
        let mut sorted = self.gray.clone();
        let bg = percentile(&mut sorted, 50.0) as u8;
        for y in self.h / 2..self.h {
            let row = &self.mask[y * self.w..(y + 1) * self.w];
            if let Some(&(a, b)) = runs(row, 25, 0).iter().max_by_key(|(a, b)| b - a) {
                for x in a..b {
                    self.mask[y * self.w + x] = false;
                    self.gray[y * self.w + x] = bg;
                }
            }
        }
    }

    /// Znaki jako zakresy kolumn rozdzielone pustymi kolumnami.
    fn segments(&self) -> Vec<(usize, usize)> {
        let cols: Vec<bool> = (0..self.w)
            .map(|x| (0..self.h).any(|y| self.mask[y * self.w + x]))
            .collect();
        runs(&cols, 1, 0)
    }

    /// Wycinek tuszu kolumn [a, b).
    fn ink(&self, a: usize, b: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity((b - a) * self.h);
        for y in 0..self.h {
            for x in a..b {
                out.push(255.0 - self.gray[y * self.w + x] as f32);
            }
        }
        out
    }
}

/// Wiersze tekstu nagród na obrazie (w skali 1440p).
pub fn find_lines(img: &RgbImage) -> Vec<Line> {
    let p = Plane::new(img);
    strips(&p)
        .into_iter()
        // krawędzie pergaminu są postrzępione i ciemne – nie należą do tekstu
        .filter_map(|(y0, y1)| {
            let mut l = text_line(&p, y0 + 3, y1.saturating_sub(3))?;
            l.clipped = y1 - y0 < MIN_FULL_STRIP;
            Some(l)
        })
        .collect()
}

/// Podobieństwo wycinka i wzoru: najlepsza znormalizowana korelacja po małych przesunięciach
/// (w poziomie w obrębie szerokości, w pionie ±1 px – z zawijaniem jak `np.roll` w prototypie).
fn score(a: &[f32], aw: usize, ah: usize, g: &Glyph) -> f32 {
    let h = ah.min(g.h);
    let w = aw.max(g.w) + 2;
    let ob = (w - g.w) / 2;
    let n = (w * h) as f32;
    // wzór na płótnie (stały dla wszystkich przesunięć wycinka)
    let mut best = -1.0f32;
    for dy in [-1i32, 0, 1] {
        let mut cb = vec![0f32; w * h];
        for y in 0..h {
            let sy = (y as i32 - dy).rem_euclid(h as i32) as usize;
            cb[y * w + ob..y * w + ob + g.w].copy_from_slice(&g.ink[sy * g.w..sy * g.w + g.w]);
        }
        let mb = cb.iter().sum::<f32>() / n;
        let vb: f32 = cb.iter().map(|v| (v - mb) * (v - mb)).sum();
        let sa: f32 = (0..h).flat_map(|y| &a[y * aw..y * aw + aw]).sum();
        let ma = sa / n;
        let va: f32 = (0..h)
            .flat_map(|y| &a[y * aw..y * aw + aw])
            .map(|v| (v - ma) * (v - ma))
            .sum::<f32>()
            + ((w - aw) * h) as f32 * ma * ma;
        let d = (va * vb).sqrt();
        if d <= 0.0 {
            continue;
        }
        let sum_b: f32 = cb.iter().sum();
        for ox in 0..=(w - aw) {
            // Σ (a−ma)(b−mb) = Σ a·b − ma·Σb (bo Σ(b−mb) = 0, a poza wycinkiem = 0)
            let mut ab = 0f32;
            for y in 0..h {
                let ra = &a[y * aw..y * aw + aw];
                let rb = &cb[y * w + ox..y * w + ox + aw];
                ab += ra.iter().zip(rb).map(|(x, y)| x * y).sum::<f32>();
            }
            let cov = ab - ma * sum_b;
            best = best.max(cov / d);
        }
    }
    best
}

fn best_char<'a>(seg: &[f32], w: usize, h: usize, alphabet: &'a Alphabet) -> (f32, &'a str) {
    alphabet
        .glyphs
        .iter()
        .filter(|g| g.w.abs_diff(w) <= 4)
        .map(|g| (score(seg, w, h, g), g.text.as_str()))
        .fold((-1.0, "?"), |acc, x| if x.0 > acc.0 { x } else { acc })
}

/// Odczyt wiersza. Podział na znaki z łączeniem kawałków: wybieramy podział o najwyższej sumie
/// (podobieństwo × szerokość), sklejenie musi się wyraźnie opłacić.
pub fn read_line(line: &Line, alphabet: &Alphabet) -> String {
    read_line_scored(line, alphabet).0
}

/// [`read_line`] i średnie podobieństwo znaków (ważone szerokością) – do porównania odczytów.
fn read_line_scored(line: &Line, alphabet: &Alphabet) -> (String, f32) {
    const MAX_MERGE: usize = 3;
    let segs = line.segments();
    let n = segs.len();
    let mut best: Vec<Option<(f32, String)>> = vec![None; n + 1];
    best[0] = Some((0.0, String::new()));
    for i in 0..n {
        let Some((base, text)) = best[i].clone() else {
            continue;
        };
        for k in 1..=MAX_MERGE {
            let j = i + k;
            if j > n {
                break;
            }
            // nie łączymy przez spację
            if k > 1 && segs[j - 1].0 - segs[j - 2].1 > 3 {
                break;
            }
            let (a, b) = (segs[i].0, segs[j - 1].1);
            let (sc, ch) = best_char(&line.ink(a, b), b - a, line.h, alphabet);
            let gain = sc * (b - a) as f32 * if k > 1 { MERGE_PENALTY } else { 1.0 };
            let mut t = text.clone();
            if i > 0 && a - segs[i - 1].1 > SPACE_GAP {
                t.push(' ');
            }
            t.push_str(ch);
            if best[j].as_ref().is_none_or(|(s, _)| base + gain > *s) {
                best[j] = Some((base + gain, t));
            }
        }
    }
    let width: usize = segs.iter().map(|(a, b)| b - a).sum();
    best[n]
        .take()
        .map(|(s, t)| (t, s / width.max(1) as f32))
        .unwrap_or_default()
}

/// Długa nazwa w osobnym pasku bez ikon jest pisana większą czcionką (~1,16×).
const BIG_FONT: f32 = 1.16;

/// Odczyt paska bez ikon w skali dużej czcionki: pasek zmniejszony o [`BIG_FONT`].
fn read_big_font(img: &RgbImage, line: &Line, alphabet: &Alphabet) -> Option<(String, f32)> {
    let (s0, s1) = line.strip;
    let y0 = s0.saturating_sub(6) as u32;
    let y1 = ((s1 + 6) as u32).min(img.height());
    let crop = imageops::crop_imm(img, 0, y0, img.width(), y1 - y0).to_image();
    let small = normalize(&crop, BIG_FONT);
    let lines = find_lines(&small);
    let l = lines.iter().max_by_key(|l| l.w)?;
    Some(read_line_scored(l, alphabet))
}

/// Odczytany wiersz i jego położenie (x0, y0, x1, y1) w obrazie z [`prepare`] (skala 1440p).
pub struct PanelLine {
    pub text: String,
    pub rect: (usize, usize, usize, usize),
    /// Wiersz ucięty krawędzią panelu – nierozpoznanego nie oznaczamy „?”.
    pub clipped: bool,
}

/// Odczyt wszystkich wierszy (równolegle).
pub fn read_panel(img: &RgbImage, alphabet: &Alphabet) -> Vec<PanelLine> {
    let lines = find_lines(img);
    std::thread::scope(|s| {
        let handles: Vec<_> = lines
            .iter()
            .map(|l| {
                s.spawn(move || {
                    let (text, sc) = read_line_scored(l, alphabet);
                    // pasek bez ikon: może być duża czcionka – lepszy z dwóch odczytów
                    match l
                        .text_only
                        .then(|| read_big_font(img, l, alphabet))
                        .flatten()
                    {
                        Some((big, bs)) if bs > sc => big,
                        _ => text,
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .zip(&lines)
            .map(|(h, l)| PanelLine {
                text: h.join().unwrap_or_default(),
                rect: l.rect,
                clipped: l.clipped,
            })
            .collect()
    })
}

/// „3x Regal Orb” → (Some(3), „Regal Orb”). Bez przedrostka – ilość 1 (np. „Unique Ring”).
/// Nierozpoznana cyfra – `None` (lepiej pokazać „?x” niż zaniżyć cenę).
pub fn split_quantity(raw: &str) -> (Option<u32>, &str) {
    let t = raw.trim();
    // okruchy przed ilością („l 3x …”, „: 1x …”, „ll l K l 1x …” – zdobienie pergaminu
    // w pasku bez ikon) – krótkie kawałki pomijamy, jeśli za nimi jest ilość
    let mut rest = t;
    for _ in 0..8 {
        if let Some(q) = split_quantity_head(rest) {
            return q;
        }
        match rest.split_once(' ') {
            Some((junk, r)) if junk.chars().count() <= 2 => rest = r.trim_start(),
            _ => break,
        }
    }
    (Some(1), t)
}

fn split_quantity_head(t: &str) -> Option<(Option<u32>, &str)> {
    let (head, rest) = t.split_once(' ')?;
    let head_chars: Vec<char> = head.chars().collect();
    if !(2..=3).contains(&head_chars.len()) || !matches!(head_chars.last(), Some('x' | 'X')) {
        return None;
    }
    // „1” bywa czytane jako „I”/„l” – w ilości to zawsze cyfra
    let num: String = head_chars[..head_chars.len() - 1]
        .iter()
        .map(|&c| if matches!(c, 'I' | 'l' | 'i') { '1' } else { c })
        .collect();
    Some((num.parse().ok(), rest.trim()))
}

/// Podobieństwo napisów jak `difflib.SequenceMatcher.ratio()` (2·M / (|a|+|b|)).
pub fn similarity(a: &str, b: &str) -> f32 {
    fn matches(a: &[char], b: &[char]) -> usize {
        let (mut bi, mut bj, mut bk) = (0, 0, 0);
        let mut prev = vec![0usize; b.len() + 1];
        for (i, ca) in a.iter().enumerate() {
            let mut cur = vec![0usize; b.len() + 1];
            for (j, cb) in b.iter().enumerate() {
                if ca == cb {
                    cur[j + 1] = prev[j] + 1;
                    if cur[j + 1] > bk {
                        (bi, bj, bk) = (i + 1 - cur[j + 1], j + 1 - cur[j + 1], cur[j + 1]);
                    }
                }
            }
            prev = cur;
        }
        if bk == 0 {
            return 0;
        }
        bk + matches(&a[..bi], &b[..bj]) + matches(&a[bi + bk..], &b[bj + bk..])
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    2.0 * matches(&a, &b) as f32 / (a.len() + b.len()) as f32
}

#[derive(Debug, Clone, PartialEq)]
pub enum RewardName {
    /// Przedmiot z listy cen.
    Item(String),
    /// Nagroda ogólna (np. „Unique Ring”) – bez ceny.
    Generic(String),
    /// Nie udało się dopasować – surowy odczyt.
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reward {
    pub quantity: Option<u32>,
    pub name: RewardName,
    pub confidence: f32,
    pub raw: String,
}

/// Dopasowuje odczyt do znanych nazw. `None` = wiersz do pominięcia („Undiscovered”).
/// Nagrody, których poe.ninja nie wycenia: gemy Verisium („Skill Level 20: …”, „Support: …”),
/// losowa waluta, dowolne unikaty („Unique Sword”, „Rare Unique Item”).
const NO_PRICE_WORDS: &[&str] = &[
    "Skill", "Level", "Support", "Unique", "Random", "Currency", "Verisium",
];

fn no_price_kind(raw: &str) -> bool {
    raw.split(|c: char| c.is_whitespace() || c == ':')
        .any(|w| w.len() >= 4 && NO_PRICE_WORDS.iter().any(|k| similarity(w, k) >= 0.75))
}

/// Czy odczyt ma choć jedno słowo z co najmniej 4 liter.
fn has_word(raw: &str) -> bool {
    raw.split_whitespace()
        .any(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 4)
}

/// Słowa odczytu z co najmniej 4 literami (bez okruchów i cyfr).
fn alpha_words(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 4)
        .collect::<Vec<_>>()
        .join(" ")
}

fn words_match(raw: &str, name: &str) -> bool {
    let raw: Vec<&str> = raw.split_whitespace().collect();
    name.split_whitespace()
        .filter(|w| w.chars().count() >= 3)
        .all(|w| raw.iter().any(|r| similarity(r, w) >= 0.5))
}

pub fn resolve<'a>(raw: &str, items: impl IntoIterator<Item = &'a str>) -> Option<Reward> {
    let (quantity, rest) = split_quantity(raw);
    // okruchy z ikon albo krawędzi paska (np. pojedynczy „'”) – to nie jest nagroda
    if rest.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return None;
    }
    let mut best = ("", 0.0f32, 0u8);
    for (kind, name) in items
        .into_iter()
        .map(|n| (0u8, n))
        .chain(GENERIC.iter().map(|n| (1u8, *n)))
        .chain(SKIP.iter().map(|n| (2u8, *n)))
    {
        let s = similarity(rest, name);
        if s > best.1 {
            best = (name, s, kind);
        }
    }
    let (name, mut confidence, kind) = best;
    // każde dłuższe słowo nazwy musi mieć podobne słowo w odczycie – inaczej
    // „Uhtred's Saga” (brak na liście) dopasowałoby się do „Uhtred's Sidereus”
    // i odwrotnie: dłuższe słowo odczytu bez odpowiednika w nazwie („Verisium Pile” to nie
    // „Verisium”)
    if !words_match(rest, name) || !words_match(name, &alpha_words(rest)) {
        confidence = confidence.min(MIN_CONF - 0.01);
    }
    if kind == 2 && confidence >= MIN_CONF {
        return None;
    }
    let name = match kind {
        _ if confidence < MIN_CONF && no_price_kind(rest) => RewardName::Generic(rest.to_owned()),
        // okruchy z pasków z ikonami: same krótkie „słowa” albo prawie nic wspólnego z nazwami
        _ if confidence < MIN_CONF && (confidence < 0.45 || !has_word(rest)) => return None,
        _ if confidence < MIN_CONF => RewardName::Unknown(rest.to_owned()),
        0 => RewardName::Item(name.to_owned()),
        _ => RewardName::Generic(name.to_owned()),
    };
    Some(Reward {
        quantity,
        name,
        confidence,
        raw: raw.to_owned(),
    })
}
