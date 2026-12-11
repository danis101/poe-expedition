//! Test na prawdziwym screenie z gry (okno „Uncharted Waters”, ekran 1080p).

use std::collections::BTreeSet;

use image::{imageops, imageops::FilterType};
use logbook::db::Database;
use logbook::{matcher, scale_for};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/uncharted_waters_1080p.png"
);
const EXPECTED: [&str; 3] = ["Fallen Stars", "Nothing to drink", "Warm but risky"];

fn detected(img: &image::GrayImage, monitor_height: u32) -> BTreeSet<&'static str> {
    let db = Database::embedded();
    matcher::detect(
        &db,
        img,
        scale_for(monitor_height, 1.0),
        matcher::DEFAULT_THRESHOLD,
    )
    .into_iter()
    .map(|d| d.name)
    .collect()
}

#[test]
fn detects_rumors_at_1080p() {
    let img = image::open(FIXTURE).unwrap().to_luma8();
    assert_eq!(detected(&img, 1080), BTreeSet::from(EXPECTED));
}

#[test]
fn detects_rumors_at_1440p() {
    let img = image::open(FIXTURE).unwrap().to_luma8();
    let (w, h) = (img.width() * 4 / 3, img.height() * 4 / 3);
    let big = imageops::resize(&img, w, h, FilterType::CatmullRom);
    assert_eq!(detected(&big, 1440), BTreeSet::from(EXPECTED));
}

#[test]
fn wrong_scale_finds_nothing() {
    // Skala z błędnej wysokości (4K zamiast 1080p) – nic nie powinno przejść progu.
    let img = image::open(FIXTURE).unwrap().to_luma8();
    assert!(detected(&img, 2160).is_empty());
}

/// Pełnoekranowy screen 21:9 (przeskalowany do 2000x844), przycięty tak, jak przytnie go aplikacja
/// przy kursorze na ikonie statku i domyślnym obszarze skanu (wokół kursora, przy krawędzi
/// przesunięty do środka ekranu). Tooltip z 2 rumorami i pustym wierszem.
#[test]
fn detects_rumors_ultrawide_scan_area() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/uncharted_waters_ultrawide_844p.png"
    );
    let img = image::open(path).unwrap().to_luma8();
    assert_eq!(
        detected(&img, 844),
        BTreeSet::from(["Endless Cliffs", "Reflective Waters"])
    );
}
