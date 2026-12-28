//! Odczyt panelu nagród przez OCR (ocrs, sieci w czystym Ruście). Opcjonalny: modele
//! (~12 MB) leżą w katalogu konfiguracji i są wczytywane dopiero przy włączonej opcji.

use std::path::{Path, PathBuf};

use image::RgbImage;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;

use crate::reward::{resolve, PanelLine, RewardName};

/// Pliki modeli: nazwa, skąd pobrać, rozmiar w bajtach (sprawdzany po pobraniu).
pub const MODELS: [(&str, &str, u64); 2] = [
    (
        "text-detection.onnx",
        "https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx",
        2_499_479,
    ),
    (
        "text-recognition.onnx",
        "https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx",
        9_713_177,
    ),
];

/// Czy w katalogu są oba modele (w pełni pobrane).
pub fn models_present(dir: &Path) -> bool {
    MODELS
        .iter()
        .all(|(f, _, size)| dir.join(f).metadata().is_ok_and(|m| m.len() == *size))
}

const ALLOWED: &str = " 0123456789'(),-.:ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

pub struct Ocr {
    engine: OcrEngine,
}

impl Ocr {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let load = |f: &str| -> Result<Model, String> {
            let p: PathBuf = dir.join(f);
            Model::load_file(&p).map_err(|e| format!("{}: {e}", p.display()))
        };
        let engine = OcrEngine::new(OcrEngineParams {
            detection_model: Some(load(MODELS[0].0)?),
            recognition_model: Some(load(MODELS[1].0)?),
            // tylko znaki z nazw nagród – mniej okruchów („[x”, „*8x”) z ikon i zdobień
            allowed_chars: Some(ALLOWED.into()),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        Ok(Self { engine })
    }

    /// Wiersze nagród z obrazu panelu (np. [`crate::reward::PanelView::image`]), z położeniem
    /// w tym obrazie. Kawałki jednego wiersza (ocrs dzieli go np. na „1x Uncut” i resztę)
    /// są łączone tak, by najlepiej pasowały do `names`; okruchy przed ilością (ikony) – obcięte.
    pub fn read_panel(&self, img: &RgbImage, names: &[&str]) -> Vec<PanelLine> {
        let Ok(src) = ImageSource::from_bytes(img.as_raw(), img.dimensions()) else {
            return Vec::new();
        };
        let Ok(input) = self.engine.prepare_input(src) else {
            return Vec::new();
        };
        let Ok(words) = self.engine.detect_words(&input) else {
            return Vec::new();
        };
        let lines = self.engine.find_text_lines(&input, &words);
        let Ok(texts) = self.engine.recognize_text(&input, &lines) else {
            return Vec::new();
        };
        let pieces: Vec<Piece> = texts
            .into_iter()
            .flatten()
            .map(|line| {
                let r = line.bounding_rect();
                let c = |v: i32| v.max(0) as usize;
                Piece {
                    words: line.words().map(|w| w.to_string()).collect(),
                    rect: (c(r.left()), c(r.top()), c(r.right()), c(r.bottom())),
                }
            })
            .filter(|p| !p.words.is_empty())
            .collect();
        if std::env::var_os("OCR_DEBUG").is_some() {
            for p in &pieces {
                eprintln!("ocr {:?} {:?}", p.rect, p.words);
            }
        }
        rows(pieces)
            .into_iter()
            .map(|row| best_join(&row, names))
            .collect()
    }
}

type Rect = (usize, usize, usize, usize);

struct Piece {
    words: Vec<String>,
    rect: Rect,
}

/// Kawałki w wiersze: nachodzące w pionie o ponad połowę wysokości niższego; w wierszu od lewej.
fn rows(pieces: Vec<Piece>) -> Vec<Vec<Piece>> {
    let mut out: Vec<Vec<Piece>> = Vec::new();
    for p in pieces {
        let (t, b) = (p.rect.1 as f32, p.rect.3 as f32);
        let same = out.iter_mut().find(|row| {
            row.iter().any(|o| {
                let (ot, ob) = (o.rect.1 as f32, o.rect.3 as f32);
                b.min(ob) - t.max(ot) > 0.5 * (b - t).min(ob - ot)
            })
        });
        match same {
            Some(row) => row.push(p),
            None => out.push(vec![p]),
        }
    }
    for row in &mut out {
        row.sort_by_key(|p| p.rect.0);
    }
    out.sort_by_key(|row| row[0].rect.1);
    out
}

/// Najlepszy tekst wiersza: kolejne kawałki od i do j (sklejone), obcięte do ilości.
fn best_join(row: &[Piece], names: &[&str]) -> PanelLine {
    let mut best: Option<(f32, String, bool, Rect)> = None;
    for i in 0..row.len() {
        for j in i..row.len() {
            let all: Vec<&str> = row[i..=j]
                .iter()
                .flat_map(|p| p.words.iter().map(String::as_str))
                .collect();
            // też bez okruchów z początku („aKaat x Thane …”) i bez ceny na końcu („10.5c” –
            // dorysowana na zrzucie z czatu)
            let junk = all.iter().take_while(|w| is_junk(w)).count().min(3);
            let end = if all.last().is_some_and(|w| is_price(w)) {
                all.len() - 1
            } else {
                all.len()
            };
            for (a, b) in (0..=junk)
                .flat_map(|a| [(a, all.len()), (a, end)])
                .filter(|(a, b)| b > a)
            {
                let words = &all[a..b];
                let mut qty = words.iter().position(|w| is_quantity(w));
                // bez ilości: okruchy z ikon przed pierwszym prawdziwym słowem („CF Skill …”),
                // a w nich może być sklejona ilość („JelfIx Thaumaturgic …”)
                let mut start =
                    qty.unwrap_or_else(|| words.iter().position(|w| is_word(w)).unwrap_or(0));
                // pierwsze „słowo” to sama sklejona ilość („JelfIx”) – nie należy do nazwy
                if qty.is_none()
                    && words.len() > start + 1
                    && glued_quantity(words[start]).is_some()
                {
                    start += 1;
                }
                let mut text = words[start..].join(" ");
                if qty.is_none() {
                    if let Some(q) = words[..start].iter().rev().find_map(|w| glued_quantity(w)) {
                        text = format!("{q} {text}");
                        qty = Some(start);
                    }
                }
                let conf = resolve(&text, names.iter().copied()).map_or(0.0, |r| match r.name {
                    RewardName::Unknown(_) => r.confidence * 0.5,
                    _ => r.confidence,
                });
                // przy równej pewności – z ilością, potem dłuższy (więcej kawałków)
                let key = conf + if qty.is_some() { 0.001 } else { 0.0 };
                if best.as_ref().is_none_or(|b| key > b.0) {
                    let rect = (
                        row[i..=j].iter().map(|p| p.rect.0).min().unwrap_or(0),
                        row[i..=j].iter().map(|p| p.rect.1).min().unwrap_or(0),
                        row[i..=j].iter().map(|p| p.rect.2).max().unwrap_or(0),
                        row[i..=j].iter().map(|p| p.rect.3).max().unwrap_or(0),
                    );
                    best = Some((key, text, qty.is_none(), rect));
                }
            }
        }
    }
    let (_, mut text, mut no_qty, rect) = best.unwrap_or_default();
    // ilość jako osobny kawałek, a nazwa najlepiej pasuje bez niego – ilość i tak bierzemy
    if no_qty {
        if let Some(q) = row.iter().flat_map(|p| &p.words).find(|w| is_quantity(w)) {
            text = format!("{q} {text}");
            no_qty = false;
        }
    }
    PanelLine {
        text,
        rect,
        // bez ilości (tytuł panelu, napisy na ikonach) – nierozpoznany to nie nagroda;
        // nagrody bez ilości („Unique Ring”) i tak są rozpoznawane
        clipped: no_qty,
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
extern "C" {
    fn malloc_trim(pad: usize) -> i32;
    fn mallopt(param: i32, value: i32) -> i32;
}

/// Linux (glibc): najwyżej 2 pule alokatora. Domyślnie każdy wątek sieci OCR dostaje własną
/// i po skanie zostaje w nich ~100 MB. Wywołać na początku `main`, przed innymi wątkami.
pub fn limit_malloc_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_ARENA_MAX: i32 = -8;
        // SAFETY: mallopt z glibc, wywoływane przed startem wątków
        unsafe {
            mallopt(M_ARENA_MAX, 2);
        }
    }
}

/// Oddaje systemowi pamięć zwolnioną po OCR (glibc trzyma ją w puli procesu; Windows
/// zwalnia duże bloki sam).
pub fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim z glibc nie ma warunków wstępnych
    unsafe {
        malloc_trim(0);
    }
}

/// „3x”, „12x”, „Ix” – ilość na początku nazwy nagrody.
fn is_quantity(w: &str) -> bool {
    let c: Vec<char> = w.chars().collect();
    (2..=3).contains(&c.len())
        && matches!(c.last(), Some('x' | 'X'))
        && c[..c.len() - 1]
            .iter()
            .all(|&ch| ch.is_ascii_digit() || matches!(ch, 'I' | 'l' | 'i'))
}

/// Słowo z nazwy: same litery (ew. „'”, „:” na końcu), co najmniej 3.
fn is_word(w: &str) -> bool {
    let w = w.trim_end_matches([':', ',']);
    w.chars().count() >= 3 && w.chars().all(|c| c.is_alphabetic() || c == '\'')
}

/// Ilość sklejona z okruchem ikony („JelfIx” → „1x”, „z3x” → „3x”).
fn glued_quantity(w: &str) -> Option<String> {
    let c: Vec<char> = w.chars().collect();
    let n = c.len();
    if n < 3 || !matches!(c[n - 1], 'x' | 'X') {
        return None;
    }
    let d = c[n - 2];
    (d.is_ascii_digit() || matches!(d, 'I' | 'l')).then(|| {
        let d = if d.is_ascii_digit() { d } else { '1' };
        format!("{d}x")
    })
}

/// Okruch z ikony albo zdobienia: nie słowo, albo wielka litera w środku („aKaat”).
fn is_junk(w: &str) -> bool {
    !is_word(w) || w.chars().skip(1).any(|c| c.is_uppercase())
}

/// Cena („10.5c”, „0.2”, „3ex”).
fn is_price(w: &str) -> bool {
    let num = w.trim_end_matches(|c: char| c.is_alphabetic());
    !num.is_empty()
        && num
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
        && w.len() - num.len() <= 3
}
