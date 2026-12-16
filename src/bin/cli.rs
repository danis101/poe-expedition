//! Tymczasowe CLI szkieletu (GUI przyjdzie później):
//!   poe-logbook scan <obraz.png> [--height H] [--multiplier M] [--priority map|unique|boss] [--all]
//!   poe-logbook capture [--out zrzut.png] [--multiplier M] [--priority ...]

use std::process::ExitCode;
use std::time::Instant;

use logbook::capture::{self, Area};
use logbook::db::{Database, Kind};
use logbook::{eval, matcher, scale_for};

struct Args {
    cmd: String,
    path: Option<String>,
    height: Option<u32>,
    multiplier: f32,
    priority: Kind,
    all: bool,
    out: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().ok_or("brak komendy: scan | capture")?;
    let mut a = Args {
        cmd,
        path: None,
        height: None,
        multiplier: 1.0,
        priority: Kind::Map,
        all: false,
        out: None,
    };
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} wymaga wartości"));
        match arg.as_str() {
            "--height" => {
                a.height = Some(
                    val("--height")?
                        .parse()
                        .map_err(|e| format!("--height: {e}"))?,
                )
            }
            "--multiplier" => {
                a.multiplier = val("--multiplier")?
                    .parse()
                    .map_err(|e| format!("--multiplier: {e}"))?
            }
            "--priority" => {
                a.priority = match val("--priority")?.as_str() {
                    "map" => Kind::Map,
                    "unique" => Kind::Unique,
                    "boss" => Kind::Boss,
                    o => return Err(format!("nieznany priorytet: {o}")),
                }
            }
            "--out" => a.out = Some(val("--out")?),
            "--all" => a.all = true,
            p if !p.starts_with("--") && a.path.is_none() => a.path = Some(p.to_owned()),
            o => return Err(format!("nieznany argument: {o}")),
        }
    }
    Ok(a)
}

fn report(db: &Database, img: &image::GrayImage, monitor_height: u32, a: &Args) {
    let scale = scale_for(monitor_height, a.multiplier);
    let t = Instant::now();
    let scores = matcher::score_all(db, img, scale);
    let elapsed = t.elapsed();

    println!(
        "obraz {}x{}, monitor {}px, skala {:.3}, czas {:.0?}",
        img.width(),
        img.height(),
        monitor_height,
        scale,
        elapsed
    );
    for d in &scores {
        let hit = d.score >= matcher::DEFAULT_THRESHOLD;
        if hit || a.all {
            println!(
                "  {} {:<22} {:.3}  @({},{})  skala {:.3}",
                if hit { "✔" } else { " " },
                d.name,
                d.score,
                d.x,
                d.y,
                d.scale
            );
        }
    }
    // jak w aplikacji: kolejny skan z zapamiętaną skalą (wąsko)
    let (_, learned) = matcher::scan_adaptive(db, img, scale, None, matcher::DEFAULT_THRESHOLD);
    if let Some(l) = learned {
        let t = Instant::now();
        let (again, _) =
            matcher::scan_adaptive(db, img, scale, Some(l), matcher::DEFAULT_THRESHOLD);
        let n = again
            .iter()
            .filter(|d| d.score >= matcher::DEFAULT_THRESHOLD)
            .count();
        println!(
            "zapamiętana poprawka skali {l:.3}; kolejny skan: {n} trafień w {:.0?}",
            t.elapsed()
        );
    }
    let found = scores
        .iter()
        .filter(|d| d.score >= matcher::DEFAULT_THRESHOLD)
        .map(|d| d.name);
    let e = eval::evaluate(db, found, a.priority);
    if !e.rumors.is_empty() {
        println!(
            "logbook: tier {} (rumorów {}, średnia {:.2}, suma {:.1})",
            e.tier,
            e.rumors.len(),
            e.avg,
            e.total
        );
        for r in &e.rumors {
            println!(
                "  {}[{}] {} – {} ({:.1})",
                if r.prioritized { "⭐ " } else { "" },
                r.rumor.tier,
                r.name,
                r.rumor.desc,
                r.score
            );
        }
    }
}

fn run() -> Result<(), String> {
    capture::init_dpi_awareness();
    let a = parse_args()?;
    let db = Database::embedded();

    match a.cmd.as_str() {
        "scan" => {
            let path = a.path.as_deref().ok_or("scan wymaga ścieżki do obrazu")?;
            let img = image::open(path)
                .map_err(|e| format!("{path}: {e}"))?
                .to_luma8();
            // Bez --height zakładamy, że obraz to pełny ekran (jego wysokość = wysokość monitora).
            report(&db, &img, a.height.unwrap_or(img.height()), &a);
        }
        "capture" => {
            let c = capture::capture_around_cursor(Area::default()).map_err(|e| e.to_string())?;
            println!("kursor: {:?}", c.cursor);
            if let Some(out) = &a.out {
                c.image.save(out).map_err(|e| format!("{out}: {e}"))?;
                println!("zapisano {out}");
            }
            report(&db, &c.image, a.height.unwrap_or(c.monitor_height), &a);
        }
        o => return Err(format!("nieznana komenda: {o}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("błąd: {e}");
            ExitCode::FAILURE
        }
    }
}
