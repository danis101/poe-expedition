//! Baza rumorów (assets/rumors_db.json) i template'y – wszystko wbudowane w plik wykonywalny.

use std::collections::BTreeMap;
use std::sync::Arc;

use image::GrayImage;
use serde::{Deserialize, Serialize};

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

const DB_JSON: &str = include_str!("../assets/rumors_db.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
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
    /// W pliku tylko informacyjnie – liczony z oceny (`tier_for_score`).
    #[serde(default)]
    pub tier: String,
    pub desc: String,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Map, Kind::Unique, Kind::Boss];
}

/// Tier pojedynczego rumoru z oceny – ta sama skala co we wbudowanej bazie.
pub fn tier_for_score(score: f32) -> &'static str {
    match score {
        s if s >= 6.0 => "S+",
        s if s >= 5.0 => "A+",
        s if s >= 4.0 => "A",
        s if s >= 3.0 => "B",
        s if s >= 2.0 => "C",
        _ => "D",
    }
}

/// Zmiany użytkownika względem wbudowanej bazy (zapisywane w configu).
/// Puste pola = bez zmian; tier liczy się z oceny.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RumorOverride {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
}

impl RumorOverride {
    pub fn is_empty(&self) -> bool {
        self.kind.is_none() && self.score.is_none() && self.desc.is_none()
    }

    /// Nadpisanie opisujące różnicę `edited` względem `base` (puste, gdy nic się nie zmieniło).
    pub fn diff(base: &Rumor, edited: &Rumor) -> Self {
        Self {
            kind: (edited.kind != base.kind).then_some(edited.kind),
            score: ((edited.score - base.score).abs() > 1e-4).then_some(edited.score),
            desc: (edited.desc != base.desc).then(|| edited.desc.clone()),
        }
    }
}

pub struct Template {
    pub name: &'static str,
    pub image: GrayImage,
}

#[derive(Clone)]
pub struct Database {
    pub rumors: BTreeMap<String, Rumor>,
    /// Template'y są niezmienne i współdzielone między kopiami bazy.
    pub templates: Arc<Vec<Template>>,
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
        Self {
            rumors,
            templates: Arc::new(templates),
        }
    }

    /// Kopia bazy z domyślnymi ocenami z innego `rumors_db.json` (np. pobranego z repo).
    /// Bierze tylko rumory, które mamy w bazie (bez template'u nie da się ich wykryć);
    /// błędne wpisy są pomijane, a tier zawsze liczy się z oceny. Zwraca liczbę przyjętych
    /// wpisów – 0 oznacza, że plik nic nie wniósł (np. niepoprawny JSON).
    pub fn with_defaults(&self, json: &str) -> (Self, usize) {
        let mut db = self.clone();
        let Ok(entries) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(json) else {
            return (db, 0);
        };
        let mut applied = 0;
        for (name, value) in entries {
            let Some(r) = db.rumors.get_mut(&name) else {
                continue;
            };
            let Ok(new) = serde_json::from_value::<Rumor>(value) else {
                continue;
            };
            if !new.score.is_finite() {
                continue;
            }
            r.tier = tier_for_score(new.score).to_owned();
            r.kind = new.kind;
            r.score = new.score;
            r.desc = new.desc;
            applied += 1;
        }
        (db, applied)
    }

    /// Kopia bazy z naniesionymi zmianami użytkownika. Nazwy spoza bazy są pomijane.
    pub fn with_overrides(&self, overrides: &BTreeMap<String, RumorOverride>) -> Self {
        let mut db = self.clone();
        for (name, o) in overrides {
            let Some(r) = db.rumors.get_mut(name) else {
                continue;
            };
            if let Some(k) = o.kind {
                r.kind = k;
            }
            if let Some(s) = o.score {
                r.score = s;
                r.tier = tier_for_score(s).to_owned();
            }
            if let Some(d) = &o.desc {
                r.desc = d.clone();
            }
        }
        db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tiers_match_scores() {
        for (name, r) in Database::embedded().rumors {
            assert_eq!(r.tier, tier_for_score(r.score), "{name}");
        }
    }

    #[test]
    fn overrides_apply_and_diff_roundtrip() {
        let base = Database::embedded();
        let mut o = BTreeMap::new();
        o.insert(
            "Warm but risky".to_owned(),
            RumorOverride {
                score: Some(6.0),
                kind: Some(Kind::Boss),
                desc: None,
            },
        );
        o.insert(
            "nie ma takiego".to_owned(),
            RumorOverride {
                score: Some(1.0),
                ..Default::default()
            },
        );
        let db = base.with_overrides(&o);
        let r = &db.rumors["Warm but risky"];
        assert_eq!((r.score, r.kind, r.tier.as_str()), (6.0, Kind::Boss, "S+"));
        assert_eq!(r.desc, base.rumors["Warm but risky"].desc);
        assert_eq!(db.rumors.len(), base.rumors.len());
        // różnica względem bazy odtwarza nadpisanie, a brak zmian daje puste
        assert_eq!(
            RumorOverride::diff(&base.rumors["Warm but risky"], r),
            o["Warm but risky"]
        );
        assert!(
            RumorOverride::diff(&base.rumors["Fallen Stars"], &db.rumors["Fallen Stars"])
                .is_empty()
        );
    }

    #[test]
    fn every_template_has_db_entry_and_vice_versa() {
        let db = Database::embedded();
        for t in db.templates.iter() {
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
