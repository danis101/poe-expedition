//! Baza rumorów (assets/rumors_db.json) i template'y – wszystko wbudowane w plik wykonywalny.

use std::collections::BTreeMap;

use image::GrayImage;
use serde::Deserialize;

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

const DB_JSON: &str = include_str!("../assets/rumors_db.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Map,
    Unique,
    Boss,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rumor {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub score: f32,
    pub tier: String,
    pub desc: String,
}

pub struct Template {
    pub name: &'static str,
    pub image: GrayImage,
}

pub struct Database {
    pub rumors: BTreeMap<String, Rumor>,
    pub templates: Vec<Template>,
}

impl Database {
    /// Wczytuje wbudowaną bazę. Panika tylko przy błędzie w samych assetach (wykrywane w testach).
    pub fn embedded() -> Self {
        let rumors: BTreeMap<String, Rumor> =
            serde_json::from_str(DB_JSON).expect("niepoprawny assets/rumors_db.json");
        let templates = TEMPLATES
            .iter()
            .map(|(name, bytes)| Template {
                name,
                image: image::load_from_memory(bytes)
                    .unwrap_or_else(|e| panic!("niepoprawny template {name}: {e}"))
                    .to_luma8(),
            })
            .collect();
        Self { rumors, templates }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_has_db_entry_and_vice_versa() {
        let db = Database::embedded();
        for t in &db.templates {
            assert!(
                db.rumors.contains_key(t.name),
                "template bez wpisu w bazie: {}",
                t.name
            );
        }
        for name in db.rumors.keys() {
            assert!(
                db.templates.iter().any(|t| t.name == name),
                "rumor bez template'u (nigdy nie zostanie wykryty): {name}"
            );
        }
    }
}
