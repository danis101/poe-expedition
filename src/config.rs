//! Ustawienia użytkownika zapisywane w JSON w katalogu konfiguracyjnym systemu:
//! Windows: %APPDATA%\poe-logbook-accumulator\config.json
//! Linux:   $XDG_CONFIG_HOME/poe-logbook-accumulator/config.json (domyślnie ~/.config/...)

use std::path::PathBuf;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::{Kind, RumorOverride};
use crate::i18n::Lang;
use crate::prices::PriceUnit;

const APP_DIR: &str = "poe-logbook-accumulator";

/// Windows rezerwuje F12 dla debuggera – RegisterHotKey zawsze go odrzuca.
pub const DEFAULT_RESET_HOTKEY: &str = if cfg!(windows) { "F10" } else { "F12" };

/// Czy skrót da się zarejestrować na tym systemie (sam F12 nie działa na Windows).
pub fn hotkey_allowed(hotkey: &str) -> bool {
    !(cfg!(windows) && hotkey.trim().eq_ignore_ascii_case("F12"))
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanArea {
    /// Wymiary i przesunięcie obszaru wokół kursora w pikselach ekranu 1440p.
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
}

impl Default for ScanArea {
    fn default() -> Self {
        // Tooltip „Uncharted Waters” zwykle jest nad ikoną statku, ale przy krawędzi ekranu
        // gra stawia go pod nią albo z boku – skanujemy więc we wszystkich kierunkach:
        // ±800 px w poziomie i ±700 px w pionie (przy 1440p). Skan trwa ok. 0,2 s.
        Self {
            width: 1600,
            height: 1400,
            offset_x: 0,
            offset_y: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lang: Lang,
    pub hotkey_scan: String,
    pub hotkey_reset: String,
    /// Pricecheck nagród z panelu „Runeshape Combinations” (beta).
    pub hotkey_price: String,
    /// Waluta cen w pricechecku.
    pub price_unit: PriceUnit,
    /// Tryb debug pricechecka: każdy skan zapisuje zrzut, wycinki i log do folderu.
    pub price_debug: bool,
    /// Pricecheck przez OCR (ocrs) zamiast wzorów liter; modele pobierane po włączeniu.
    pub price_ocr: bool,
    pub priority: Kind,
    /// Ręczna korekta skali template'ów (1.0 = brak), np. pod skalę UI w grze.
    pub scale_multiplier: f32,
    pub area: ScanArea,
    pub simple_view: bool,
    /// Sprawdzanie nowych wersji i pobieranie domyślnych ocen rumorów z GitHuba.
    pub check_updates: bool,
    /// Własne oceny/typy/opisy rumorów (zmiany względem wbudowanej bazy).
    pub rumor_overrides: BTreeMap<String, RumorOverride>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: Lang::default(),
            hotkey_scan: "F11".into(),
            hotkey_reset: DEFAULT_RESET_HOTKEY.into(),
            hotkey_price: "F8".into(),
            price_unit: PriceUnit::Chaos,
            price_debug: false,
            price_ocr: false,
            priority: Kind::Map,
            scale_multiplier: 1.0,
            area: ScanArea::default(),
            simple_view: false,
            check_updates: true,
            rumor_overrides: BTreeMap::new(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    Some(config_dir()?.join("config.json"))
}

/// Ostatnio pobrana z repo baza domyślnych ocen (`assets/rumors_db.json` z gałęzi main).
pub fn rumor_db_cache_path() -> Option<PathBuf> {
    Some(config_dir()?.join("rumors_db.json"))
}

/// Ostatni obraz przeczytany przez pricecheck (do zgłaszania błędów odczytu).
pub fn price_debug_path() -> Option<PathBuf> {
    Some(config_dir()?.join("pricecheck_last.png"))
}

/// Folder z zapisami trybu debug pricechecka (podfolder na każdy skan).
pub fn price_debug_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("pricecheck_debug"))
}

/// Modele OCR pricechecka.
pub fn ocr_models_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("ocr"))
}

/// Ostatnio pobrane ceny z poe.ninja (pricecheck).
pub fn prices_cache_path() -> Option<PathBuf> {
    Some(config_dir()?.join("prices.json"))
}

fn config_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join(APP_DIR))
}

impl Config {
    /// Wczytuje ustawienia; przy braku pliku lub błędzie – domyślne (nieznane/brakujące pola też).
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let mut cfg: Self = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !(cfg.scale_multiplier.is_finite() && cfg.scale_multiplier > 0.0) {
            cfg.scale_multiplier = 1.0;
        }
        // Stary domyślny F12 nie działa na Windows – zamieniamy na działające domyślne
        let defaults = Self::default();
        if !hotkey_allowed(&cfg.hotkey_scan) {
            cfg.hotkey_scan = defaults.hotkey_scan;
        }
        if !hotkey_allowed(&cfg.hotkey_reset) {
            cfg.hotkey_reset = defaults.hotkey_reset;
        }
        if !hotkey_allowed(&cfg.hotkey_price) {
            cfg.hotkey_price = defaults.hotkey_price;
        }
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path =
            config_path().ok_or_else(|| std::io::Error::other("brak katalogu konfiguracji"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Zapis przez plik tymczasowy, żeby przerwany zapis nie zostawił uszkodzonego configu.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_uses_defaults() {
        let cfg: Config =
            serde_json::from_str(r#"{"hotkey_scan":"F9","priority":"boss"}"#).unwrap();
        assert_eq!(cfg.hotkey_scan, "F9");
        assert_eq!(cfg.priority, Kind::Boss);
        assert_eq!(cfg.hotkey_reset, DEFAULT_RESET_HOTKEY);
        assert!(hotkey_allowed(DEFAULT_RESET_HOTKEY) && hotkey_allowed(&cfg.hotkey_scan));
        assert_eq!(cfg.area, ScanArea::default());
    }
}
