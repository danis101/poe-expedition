//! Ceny z poe.ninja (PoE2) dla pricechecka. Nieoficjalne API – gdy zawiedzie, po prostu nie ma ceny.
//!
//! `/poe2/api/data/index-state` → aktualna liga, potem
//! `/poe2/api/economy/exchange/current/overview?league=…&type=…` dla kilku kategorii.
//! Cena (`primaryValue`) jest w divine'ach; przelicznik na exalted jest w `core.rates`.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Kategorie poe.ninja, w których są nagrody z panelu.
pub const TYPES: &[&str] = &[
    "Currency",
    "Runes",
    "Expedition",
    "Verisium",
    "Ritual",
    "UncutGems",
    "LineageSupportGems",
    "Fragments",
    "Abyss",
    "Essences",
    "SoulCores",
    "Idols",
    "Delirium",
    "Breach",
];
/// Po jakim czasie ceny są nieaktualne (s).
pub const MAX_AGE_SECS: u64 = 60 * 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PriceTable {
    pub league: String,
    /// Ile exalted za 1 divine.
    pub exalted_per_divine: f32,
    /// Ile chaos za 1 divine (0 = nieznane, np. stara kopia na dysku).
    #[serde(default)]
    pub chaos_per_divine: f32,
    /// Kategorie poe.ninja, z których pobrano ceny (inne niż [`TYPES`] – pobieramy od nowa).
    #[serde(default)]
    pub types: Vec<String>,
    /// Cena 1 sztuki w divine'ach.
    pub items: BTreeMap<String, f32>,
    /// Kiedy pobrano (sekundy od 1970).
    pub fetched: u64,
}

impl PriceTable {
    pub fn age_secs(&self) -> u64 {
        now().saturating_sub(self.fetched)
    }

    pub fn is_stale(&self) -> bool {
        self.age_secs() > MAX_AGE_SECS
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.items.keys().map(String::as_str)
    }

    /// Cena w wybranej walucie (krótko, np. „12c”, „3.5ex”, „1.20div”).
    pub fn format_in(&self, unit: PriceUnit, divine: f32) -> String {
        fn num(v: f32) -> String {
            if v >= 10.0 {
                format!("{v:.0}")
            } else {
                format!("{v:.1}")
            }
        }
        match unit {
            PriceUnit::Chaos if self.chaos_per_divine > 0.0 => {
                format!("{}c", num(divine * self.chaos_per_divine))
            }
            PriceUnit::Exalted if self.exalted_per_divine > 0.0 => {
                format!("{}ex", num(divine * self.exalted_per_divine))
            }
            PriceUnit::Divine => format!("{divine:.2}div"),
            _ => self.format(divine),
        }
    }

    /// Cena w czytelnej postaci: poniżej 1 divine – w exalted, wyżej – w divine'ach.
    pub fn format(&self, divine: f32) -> String {
        if divine >= 1.0 || self.exalted_per_divine <= 0.0 {
            format!("{divine:.2} div")
        } else {
            let ex = divine * self.exalted_per_divine;
            if ex >= 10.0 {
                format!("{ex:.0} ex")
            } else {
                format!("{ex:.1} ex")
            }
        }
    }
}

/// Waluta, w której pokazujemy ceny.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PriceUnit {
    #[default]
    Chaos,
    Exalted,
    Divine,
    /// Poniżej 1 divine w exalted, wyżej w divine'ach.
    Auto,
}

impl PriceUnit {
    pub const ALL: [PriceUnit; 4] = [Self::Chaos, Self::Exalted, Self::Divine, Self::Auto];
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Deserialize)]
struct IndexState {
    #[serde(rename = "economyLeagues", default)]
    economy_leagues: Vec<League>,
}

#[derive(Deserialize)]
struct League {
    name: String,
    #[serde(default)]
    hardcore: bool,
    #[serde(default)]
    indexed: bool,
}

#[derive(Deserialize)]
struct Overview {
    #[serde(default)]
    core: Option<Core>,
    #[serde(default)]
    lines: Vec<OverviewLine>,
    #[serde(default)]
    items: Vec<OverviewItem>,
}

#[derive(Deserialize)]
struct Core {
    #[serde(default)]
    rates: BTreeMap<String, f32>,
}

#[derive(Deserialize)]
struct OverviewLine {
    id: String,
    #[serde(rename = "primaryValue")]
    primary_value: Option<f32>,
}

#[derive(Deserialize)]
struct OverviewItem {
    id: String,
    name: String,
}

/// Aktualna liga (pierwsza indeksowana, nie hardcore).
fn pick_league(json: &str) -> Result<String, String> {
    let s: IndexState = serde_json::from_str(json).map_err(|e| e.to_string())?;
    s.economy_leagues
        .into_iter()
        .find(|l| l.indexed && !l.hardcore)
        .map(|l| l.name)
        .ok_or_else(|| "poe.ninja: brak aktywnej ligi".into())
}

/// Dokłada ceny z jednej kategorii. Zwraca przeliczniki (exalted, chaos) za divine, jeśli były.
fn add_overview(
    json: &str,
    items: &mut BTreeMap<String, f32>,
) -> Result<Option<(f32, f32)>, String> {
    let o: Overview = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let names: BTreeMap<&str, &str> = o
        .items
        .iter()
        .map(|i| (i.id.as_str(), i.name.as_str()))
        .collect();
    for l in &o.lines {
        if let (Some(name), Some(v)) = (names.get(l.id.as_str()), l.primary_value) {
            if v.is_finite() && v > 0.0 {
                items.insert((*name).to_owned(), v);
            }
        }
    }
    Ok(o.core.map(|c| {
        (
            c.rates.get("exalted").copied().unwrap_or(0.0),
            c.rates.get("chaos").copied().unwrap_or(0.0),
        )
    }))
}

/// Pobiera ceny z poe.ninja (kilka zapytań, ~100 KB).
#[cfg(feature = "gui")]
pub fn fetch() -> Result<PriceTable, String> {
    let league = pick_league(&crate::update::get(
        "https://poe.ninja/poe2/api/data/index-state",
        "application/json",
    )?)?;
    let mut items = BTreeMap::new();
    let (mut rate, mut chaos) = (0.0, 0.0);
    let mut errors = Vec::new();
    for t in TYPES {
        let url = format!(
            "https://poe.ninja/poe2/api/economy/exchange/current/overview?league={}&type={t}",
            league.replace(' ', "%20")
        );
        match crate::update::get(&url, "application/json")
            .and_then(|j| add_overview(&j, &mut items))
        {
            Ok(Some((ex, c))) => (rate, chaos) = (ex, c),
            Ok(None) => {}
            Err(e) => errors.push(format!("{t}: {e}")),
        }
    }
    if items.is_empty() {
        return Err(format!("poe.ninja: brak cen ({})", errors.join("; ")));
    }
    Ok(PriceTable {
        league,
        exalted_per_divine: rate,
        chaos_per_divine: chaos,
        types: TYPES.iter().map(|t| t.to_string()).collect(),
        items,
        fetched: now(),
    })
}

/// Ostatnio pobrane ceny z dysku (także nieaktualne – lepsze niż nic).
pub fn load_cache() -> Option<PriceTable> {
    let p = crate::config::prices_cache_path()?;
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

pub fn save_cache(t: &PriceTable) {
    let Some(p) = crate::config::prices_cache_path() else {
        return;
    };
    let res = p
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&p, serde_json::to_string(t).unwrap_or_default()));
    if let Err(e) = res {
        eprintln!("zapis cen: {e}");
    }
}

/// Aktualne ceny: z dysku, a gdy ich brak albo są stare – z sieci (przy błędzie sieci zostają stare).
#[cfg(feature = "gui")]
pub fn current(cached: Option<PriceTable>) -> Result<PriceTable, String> {
    match cached.or_else(load_cache) {
        // kopia bez kursu chaos pochodzi ze starszej wersji – pobieramy od nowa
        Some(t) if !t.is_stale() && t.chaos_per_divine > 0.0 && t.types == TYPES => Ok(t),
        old => match fetch() {
            Ok(t) => {
                save_cache(&t);
                Ok(t)
            }
            Err(e) => old.ok_or(e),
        },
    }
}
