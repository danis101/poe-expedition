//! Sprawdzanie nowych wydań na GitHubie (Releases → latest).
//! Nic nie pobiera ani nie instaluje samo – tylko informuje i daje link do strony wydania.

use std::time::Duration;

pub const REPO: &str = "danis101/poe-expedition";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Co ile sprawdzać ponownie, gdy program działa długo.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

/// Wersja „x.y.z” (opcjonalnie z „v” na początku). Sufiksy typu „-beta” są ignorowane.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let major = it.next()??;
    let minor = it.next().unwrap_or(Some(0))?;
    let patch = it.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Domyślne oceny rumorów – plik z gałęzi main, więc zmiana ocen nie wymaga nowego wydania.
pub const RUMOR_DB_URL: &str = concat!(
    "https://raw.githubusercontent.com/",
    "danis101/poe-expedition",
    "/main/assets/rumors_db.json"
);

fn request(
    url: &str,
    accept: &str,
    timeout: Duration,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    // ring wystarcza do zapytań HTTPS (bez algorytmów post-kwantowych – tu bez znaczenia)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into();
    agent
        .get(url)
        .header(
            "User-Agent",
            concat!("poe-logbook-accumulator/", env!("CARGO_PKG_VERSION")),
        )
        .header("Accept", accept)
        .call()
        .map_err(|e| e.to_string())
}

pub(crate) fn get(url: &str, accept: &str) -> Result<String, String> {
    request(url, accept, Duration::from_secs(15))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())
}

/// Pobiera brakujące modele OCR do `dir` (najpierw do pliku `.part`, po sprawdzeniu
/// rozmiaru – właściwa nazwa).
pub fn download_ocr_models(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (file, url, size) in crate::ocr::MODELS {
        let path = dir.join(file);
        if path.metadata().is_ok_and(|m| m.len() == size) {
            continue;
        }
        let bytes = request(url, "application/octet-stream", Duration::from_secs(300))?
            .body_mut()
            .with_config()
            .limit(size + 1024)
            .read_to_vec()
            .map_err(|e| format!("{file}: {e}"))?;
        if bytes.len() as u64 != size {
            return Err(format!("{file}: {} B zamiast {size} B", bytes.len()));
        }
        let part = dir.join(format!("{file}.part"));
        std::fs::write(&part, &bytes).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Pobiera aktualną bazę domyślnych ocen z repo (surowy JSON, sprawdzany przy nakładaniu).
pub fn fetch_rumor_db() -> Result<String, String> {
    get(RUMOR_DB_URL, "application/json")
}

/// Pyta GitHuba o najnowsze wydanie. `Ok(None)` = brak nowszej wersji.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = get(&url, "application/vnd.github+json")?;
    let release: Release = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if release.draft || release.prerelease || !is_newer(&release.tag_name, CURRENT_VERSION) {
        return Ok(None);
    }
    Ok(Some(UpdateInfo {
        version: release.tag_name.trim_start_matches(['v', 'V']).to_owned(),
        url: release.html_url,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("v2.0.1", "2.0.0"));
        assert!(is_newer("2.1", "2.0.9"));
        assert!(is_newer("v10.0.0", "9.9.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("v1.0.7", "2.0.0"));
        assert!(!is_newer("v2.0.1-beta", "2.0.1"));
        assert!(!is_newer("nonsense", "2.0.0"));
    }

    /// Prawdziwe zapytanie do GitHuba: `cargo test -- --ignored github_reachable`
    #[test]
    #[ignore]
    fn github_reachable() {
        let r = check();
        assert!(r.is_ok(), "{r:?}");
        println!("wynik: {r:?}");
    }
}
