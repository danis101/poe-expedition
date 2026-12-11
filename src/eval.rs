//! Ocena logbooka – port `evaluation.py`, `tiering.py` i liczenia punktów z `ui.py` prototypu.

use std::collections::BTreeSet;

use crate::db::{Database, Kind, Rumor};

/// Rumory typu „priorytetowego” (wybór gracza: mapy / bossowie / unikaty) liczą się ×1.5.
pub const PRIORITY_MULTIPLIER: f32 = 1.5;

#[derive(Debug, Clone)]
pub struct ScoredRumor<'a> {
    pub name: &'a str,
    pub rumor: &'a Rumor,
    pub score: f32,
    pub prioritized: bool,
}

#[derive(Debug, Clone)]
pub struct Evaluation<'a> {
    pub rumors: Vec<ScoredRumor<'a>>,
    pub total: f32,
    pub avg: f32,
    pub tier: &'static str,
    /// Do sortowania logbooków między sobą.
    pub raw_score: f32,
}

/// Tier pojedynczej sekcji wg średniej punktów (tiering.py).
pub fn section_tier(avg: f32) -> &'static str {
    match avg {
        a if a >= 5.5 => "S+",
        a if a >= 4.5 => "A+",
        a if a >= 3.6 => "A",
        a if a >= 3.0 => "B+",
        a if a >= 2.2 => "B",
        a if a >= 1.4 => "C",
        _ => "D",
    }
}

/// Tier całego logbooka wg liczby rumorów i średniej (evaluation.py).
pub fn logbook_tier(count: usize, avg: f32) -> &'static str {
    match (count, avg) {
        (c, a) if c >= 6 && a >= 4.0 => "S+",
        (c, a) if c >= 5 && a >= 3.7 => "S",
        (c, a) if c >= 4 && a >= 3.5 => "A+",
        (c, a) if c >= 4 && a >= 3.0 => "A",
        (c, a) if c >= 3 && a >= 2.8 => "B+",
        (c, a) if c >= 3 && a >= 2.2 => "B",
        (c, a) if c >= 2 && a >= 1.8 => "C",
        _ => "D",
    }
}

/// Ocenia zbiór wykrytych rumorów. Nazwy spoza bazy są pomijane.
pub fn evaluate<'a, I, S>(db: &'a Database, names: I, priority: Kind) -> Evaluation<'a>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let unique: BTreeSet<String> = names.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let rumors: Vec<ScoredRumor<'a>> = unique
        .iter()
        .filter_map(|n| db.rumors.get_key_value(n.as_str()))
        .map(|(name, rumor)| {
            let prioritized = rumor.kind == priority;
            let mult = if prioritized {
                PRIORITY_MULTIPLIER
            } else {
                1.0
            };
            ScoredRumor {
                name,
                rumor,
                score: rumor.score * mult,
                prioritized,
            }
        })
        .collect();

    let count = rumors.len();
    let total: f32 = rumors.iter().map(|r| r.score).sum();
    let avg = if count > 0 { total / count as f32 } else { 0.0 };

    let high_tier = rumors
        .iter()
        .filter(|r| matches!(r.rumor.tier.as_str(), "S+" | "A+"))
        .count();
    let kinds: BTreeSet<Kind> = rumors.iter().map(|r| r.rumor.kind).collect();
    let raw_score = total + count as f32 * 0.3 + high_tier as f32 * 0.5 + kinds.len() as f32 * 0.2;

    Evaluation {
        tier: logbook_tier(count, avg),
        rumors,
        total,
        avg,
        raw_score,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_multiplier_and_tier() {
        let db = Database::embedded();
        // Fallen Stars 6 (map), Warm but risky 3 (map), Nothing to drink 4 (map)
        let e = evaluate(
            &db,
            ["Fallen Stars", "Warm but risky", "Nothing to drink"],
            Kind::Map,
        );
        assert_eq!(e.rumors.len(), 3);
        assert!((e.total - 13.0 * 1.5).abs() < 1e-4);
        assert_eq!(e.tier, "B+"); // 3 rumory, średnia 6.5 – limit liczby rumorów
        let e = evaluate(
            &db,
            ["Fallen Stars", "Fallen Stars", "nieznany"],
            Kind::Boss,
        );
        assert_eq!(e.rumors.len(), 1);
        assert!((e.total - 6.0).abs() < 1e-4);
    }
}
