//! Ustawienia użytkownika zapisywane w JSON w katalogu konfiguracyjnym systemu:
//! Windows: %APPDATA%\poe-logbook-accumulator\config.json
//! Linux:   $XDG_CONFIG_HOME/poe-logbook-accumulator/config.json (domyślnie ~/.config/...)

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::db::Kind;
use crate::i18n::Lang;

const APP_DIR: &str = "poe-logbook-accumulator";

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
        // Tooltip „Uncharted Waters” jest NAD ikoną statku (wiersze rumorów ok. 260–375 px wyżej
        // przy 1440p), więc obszar przesuwamy w górę: od 650 px nad kursorem do 150 px pod nim.
        Self {
            width: 1000,
            height: 800,
            offset_x: 0,
            offset_y: -250,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lang: Lang,
    pub hotkey_scan: String,
    pub hotkey_reset: String,
    pub priority: Kind,
    /// Ręczna korekta skali template'ów (1.0 = brak), np. pod skalę UI w grze.
    pub scale_multiplier: f32,
    pub area: ScanArea,
    pub simple_view: bool,
    /// Sprawdzanie nowych wersji na GitHubie przy starcie.
    pub check_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: Lang::default(),
            hotkey_scan: "F11".into(),
            hotkey_reset: "F12".into(),
            priority: Kind::Map,
            scale_multiplier: 1.0,
            area: ScanArea::default(),
            simple_view: false,
            check_updates: true,
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join(APP_DIR).join("config.json"))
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
        assert_eq!(cfg.hotkey_reset, "F12");
        assert_eq!(cfg.area, ScanArea::default());
        assert!(
            ScanArea::default().offset_y < 0,
            "obszar musi być przesunięty nad kursor"
        );
    }
}
