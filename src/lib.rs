//! Rdzeń skanera: baza rumorów, dopasowanie template'ów i ocena logbooka.
//! Nie zależy od systemu – zrzut ekranu i kursor są w module `capture` (feature "capture").

pub mod config;
pub mod db;
pub mod eval;
pub mod i18n;
pub mod matcher;
#[cfg(feature = "ocr")]
pub mod ocr;
pub mod prices;
pub mod reward;

#[cfg(feature = "capture")]
pub mod capture;

#[cfg(feature = "gui")]
pub mod gui;
#[cfg(feature = "gui")]
pub mod hotkeys;
#[cfg(feature = "gui")]
pub mod single;
#[cfg(feature = "gui")]
pub mod tray;
#[cfg(feature = "gui")]
pub mod update;

/// Template'y są wycięte z ekranu o tej wysokości. UI w PoE skaluje się z WYSOKOŚCIĄ ekranu,
/// więc skala = wysokość monitora / BASE_HEIGHT (proporcje 16:9 / 21:9 / 16:10 bez znaczenia).
pub const BASE_HEIGHT: f32 = 1440.0;

/// Skala template'ów dla monitora o danej wysokości, z ręczną korektą (1.0 = brak).
pub fn scale_for(monitor_height: u32, multiplier: f32) -> f32 {
    monitor_height as f32 / BASE_HEIGHT * multiplier
}
