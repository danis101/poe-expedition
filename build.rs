//! Generuje listę wbudowanych template'ów z katalogu `assets/templates`.
//! Dodanie nowego rumoru = wrzucenie PNG (nazwa pliku = klucz w rumors_db.json) + wpis w bazie.

use std::{env, fs, path::Path};

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let dir = Path::new(&manifest_dir).join("assets").join("templates");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed=assets/rumors_db.json");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    // Ikona pliku .exe (na Linuksie przy cross-kompilacji używa x86_64-w64-mingw32-windres)
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.compile().expect("nie udało się wbudować ikony");
    }

    let mut entries: Vec<(String, String)> = fs::read_dir(&dir)
        .expect("brak katalogu assets/templates")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (
                name,
                p.canonicalize().unwrap().to_string_lossy().into_owned(),
            )
        })
        .collect();
    entries.sort();

    let mut out = String::from("pub static TEMPLATES: &[(&str, &[u8])] = &[\n");
    for (name, path) in &entries {
        out.push_str(&format!("    ({name:?}, include_bytes!({path:?})),\n"));
    }
    out.push_str("];\n");

    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("templates.rs");
    fs::write(dest, out).unwrap();

    glyphs(Path::new(&manifest_dir).join("assets").join("glyphs"));
}

/// Wzory liter do czytania nagród: `assets/glyphs/<znak>/<n>.png` (np. `lower_a`, `digit_4`).
/// Brak katalogu = pusta lista (pricecheck wtedy nic nie odczyta).
fn glyphs(dir: std::path::PathBuf) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Ok(chars) = fs::read_dir(&dir) {
        for c in chars.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()) {
            println!("cargo:rerun-if-changed={}", c.path().display());
            let name = c.file_name().to_string_lossy().into_owned();
            for f in fs::read_dir(c.path()).unwrap().filter_map(|e| e.ok()) {
                let p = f.path();
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
                    entries.push((
                        name.clone(),
                        p.canonicalize().unwrap().to_string_lossy().into_owned(),
                    ));
                }
            }
        }
    }
    entries.sort();
    let mut out = String::from("pub static GLYPHS: &[(&str, &[u8])] = &[\n");
    for (name, path) in &entries {
        out.push_str(&format!("    ({name:?}, include_bytes!({path:?})),\n"));
    }
    out.push_str("];\n");
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("glyphs.rs");
    fs::write(dest, out).unwrap();
}
