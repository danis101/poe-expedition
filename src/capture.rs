//! Zrzut ekranu wokół kursora na monitorze, na którym jest kursor.
//!
//! Windows: proces musi być Per-Monitor DPI Aware v2 (`init_dpi_awareness`, wołane na starcie),
//! wtedy kursor i monitory są w pikselach fizycznych, także przy różnym skalowaniu monitorów.
//! Linux X11/XWayland: kursor z serwera X (gra przez Proton działa w XWayland).
//! Linux Wayland bez X: kursora nie znamy – skanujemy cały monitor główny.

use image::{imageops, GrayImage};
use xcap::Monitor;

/// Obszar skanu w pikselach ekranu 1440p (skalowany z wysokością monitora), względem kursora.
pub use crate::config::ScanArea as Area;

pub struct Capture {
    pub image: GrayImage,
    /// Wysokość monitora w px fizycznych – do wyliczenia skali template'ów.
    pub monitor_height: u32,
    pub cursor: Option<(i32, i32)>,
    /// Prostokąt monitora (x, y, szerokość, wysokość) w układzie współrzędnych kursora –
    /// do ustawienia overlaya tak, żeby nie wychodził poza ekran.
    pub monitor_rect: (i32, i32, u32, u32),
}

#[derive(Debug)]
pub struct CaptureError(pub String);

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for CaptureError {}

fn err(e: impl std::fmt::Display) -> CaptureError {
    CaptureError(e.to_string())
}

/// Ustawia tryb DPI procesu. Trzeba wywołać zanim powstanie jakiekolwiek okno.
pub fn init_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Pozycja kursora w pikselach fizycznych (globalnie), jeśli da się ją ustalić.
pub fn cursor_position() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT { x: 0, y: 0 };
        return (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y));
    }
    #[cfg(target_os = "linux")]
    {
        return x11_cursor();
    }
    #[allow(unreachable_code)]
    None
}

/// Wspólne, trzymane na stałe połączenie z serwerem X (kursor sprawdzamy kilka razy na sekundę).
#[cfg(target_os = "linux")]
fn with_x11<R>(
    f: impl FnOnce(&x11rb::rust_connection::RustConnection, u32) -> Option<R>,
) -> Option<R> {
    use std::sync::Mutex;
    use x11rb::connection::Connection;
    use x11rb::rust_connection::RustConnection;

    static CONN: Mutex<Option<(RustConnection, u32)>> = Mutex::new(None);
    let mut guard = CONN.lock().ok()?;
    if guard.is_none() {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        *guard = Some((conn, root));
    }
    let (conn, root) = guard.as_ref()?;
    let r = f(conn, *root);
    if r.is_none() {
        *guard = None; // np. zerwane połączenie – następnym razem połączymy się od nowa
    }
    r
}

#[cfg(target_os = "linux")]
fn x11_cursor() -> Option<(i32, i32)> {
    use x11rb::protocol::xproto::ConnectionExt;
    let reply = with_x11(|conn, root| conn.query_pointer(root).ok()?.reply().ok())?;
    // Pod XWayland pozycja jest aktualna tylko, gdy kursor jest nad oknem X (np. grą przez Proton).
    reply
        .same_screen
        .then_some((reply.root_x as i32, reply.root_y as i32))
}

/// Podnosi okno X11 na samą górę stosu (overlay nad grą na pełnym ekranie).
#[cfg(target_os = "linux")]
pub fn x11_raise(window: u32) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt, StackMode};
    with_x11(|conn, _| {
        conn.configure_window(
            window,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )
        .ok()?;
        conn.flush().ok()
    });
}

fn monitor_rect(m: &Monitor) -> Result<(i32, i32, u32, u32), CaptureError> {
    Ok((
        m.x().map_err(err)?,
        m.y().map_err(err)?,
        m.width().map_err(err)?,
        m.height().map_err(err)?,
    ))
}

/// Prostokąt wycinka (left, top, w, h) w pikselach zrzutu monitora `img` dla kursora w punkcie `at`.
/// Wymiary obszaru są w px przy 1440p i skalują się z wysokością monitora. Przy krawędzi ekranu
/// obszar jest przesuwany do środka, żeby zawsze miał pełny rozmiar.
pub fn crop_rect(at: (i32, i32), img: (u32, u32), area: Area) -> (u32, u32, u32, u32) {
    let (iw, ih) = img;
    let k = ih as f32 / crate::BASE_HEIGHT;
    let w = ((area.width as f32 * k) as u32).clamp(1, iw);
    let h = ((area.height as f32 * k) as u32).clamp(1, ih);
    let px = at.0 + (area.offset_x as f32 * k) as i32;
    let py = at.1 + (area.offset_y as f32 * k) as i32;
    let left = (px - w as i32 / 2).clamp(0, (iw - w) as i32) as u32;
    let top = (py - h as i32 / 2).clamp(0, (ih - h) as i32) as u32;
    (left, top, w, h)
}

/// Monitor pod kursorem (albo główny, gdy kursor nieznany).
fn pick_monitor(monitors: &[Monitor], cursor: Option<(i32, i32)>) -> &Monitor {
    let primary = || monitors.iter().find(|m| m.is_primary().unwrap_or(false));
    cursor
        .and_then(|(cx, cy)| {
            monitors.iter().find(|m| {
                monitor_rect(m).is_ok_and(|(x, y, w, h)| {
                    cx >= x && cy >= y && cx < x + w as i32 && cy < y + h as i32
                })
            })
        })
        .or_else(primary)
        .unwrap_or(&monitors[0])
}

/// Prostokąt monitora: x, y, szerokość, wysokość.
pub type Rect = (i32, i32, u32, u32);

/// Kursor (jeśli znany) i prostokąt monitora pod nim – np. do pokazania overlaya bez skanu.
pub fn cursor_monitor() -> Option<(Option<(i32, i32)>, Rect)> {
    let monitors = Monitor::all().ok()?;
    if monitors.is_empty() {
        return None;
    }
    let cursor = cursor_position();
    let rect = monitor_rect(pick_monitor(&monitors, cursor)).ok()?;
    Some((cursor, rect))
}

/// Przechwytuje obszar `area` wokół kursora (albo cały monitor główny, gdy kursor nieznany).
pub fn capture_around_cursor(area: Area) -> Result<Capture, CaptureError> {
    let monitors = Monitor::all().map_err(err)?;
    if monitors.is_empty() {
        return Err(CaptureError("nie znaleziono żadnego monitora".into()));
    }
    let cursor = cursor_position();
    let monitor = pick_monitor(&monitors, cursor);
    let (mx, my, mw, mh) = monitor_rect(monitor)?;

    let full = monitor.capture_image().map_err(err)?;
    // Zrzut może mieć inną rozdzielczość niż logiczny prostokąt monitora (skalowanie na Waylandzie).
    let (iw, ih) = full.dimensions();
    let sx = iw as f32 / mw as f32;
    let sy = ih as f32 / mh as f32;
    let image = match cursor {
        Some((cx, cy)) => {
            let at = (
                ((cx - mx) as f32 * sx) as i32,
                ((cy - my) as f32 * sy) as i32,
            );
            let (left, top, w, h) = crop_rect(at, (iw, ih), area);
            // Najpierw wycinek, potem szarość – nie przeliczamy całego monitora
            imageops::grayscale(&imageops::crop_imm(&full, left, top, w, h).to_image())
        }
        None => imageops::grayscale(&full),
    };

    Ok(Capture {
        image,
        monitor_height: ih,
        cursor,
        monitor_rect: (mx, my, mw, mh),
    })
}

/// Zrzut lewej części monitora pod kursorem (tam otwiera się panel „Runeshape Combinations”),
/// w kolorze – kolor pomaga odsiać ramki ikon od tekstu.
pub struct PanelCapture {
    pub image: image::RgbImage,
    pub monitor_height: u32,
    pub cursor: Option<(i32, i32)>,
    pub monitor_rect: Rect,
}

pub fn capture_panel() -> Result<PanelCapture, CaptureError> {
    let monitors = Monitor::all().map_err(err)?;
    if monitors.is_empty() {
        return Err(CaptureError("nie znaleziono żadnego monitora".into()));
    }
    let cursor = cursor_position();
    let monitor = pick_monitor(&monitors, cursor);
    let rect = monitor_rect(monitor)?;
    let full = monitor.capture_image().map_err(err)?;
    let (iw, ih) = full.dimensions();
    let w = ((crate::reward::PANEL_WIDTH as f32 * ih as f32 / crate::BASE_HEIGHT) as u32).min(iw);
    let image = image::DynamicImage::ImageRgba8(imageops::crop_imm(&full, 0, 0, w, ih).to_image())
        .to_rgb8();
    Ok(PanelCapture {
        image,
        monitor_height: ih,
        cursor,
        monitor_rect: rect,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prostokąt tooltipa „Uncharted Waters” względem kursora na ikonie statku, w px przy 1440p:
    /// ok. 470 x 560 (tytuł ... „Consumes”). Gra stawia go nad kursorem, a gdy brak miejsca –
    /// pod nim albo z boku.
    const TIP_W: i32 = 470;
    const TIP_H: i32 = 560;

    fn contains(outer: (u32, u32, u32, u32), inner: (i32, i32, i32, i32)) -> bool {
        let (l, t, w, h) = (
            outer.0 as i32,
            outer.1 as i32,
            outer.2 as i32,
            outer.3 as i32,
        );
        inner.0 >= l && inner.1 >= t && inner.0 + inner.2 <= l + w && inner.1 + inner.3 <= t + h
    }

    #[test]
    fn default_area_covers_tooltip_on_every_side() {
        let area = Area::default();
        for (iw, ih) in [(2560u32, 1440u32), (3440, 1440), (1920, 1080), (3840, 2160)] {
            let k = ih as f32 / crate::BASE_HEIGHT;
            let s = |v: i32| (v as f32 * k) as i32;
            // kursor: środek ekranu i okolice wszystkich krawędzi
            let cursors = [
                (iw as i32 / 2, ih as i32 / 2),
                (s(60), ih as i32 / 2),
                (iw as i32 - s(60), ih as i32 / 2),
                (iw as i32 / 2, s(60)),
                (iw as i32 / 2, ih as i32 - s(60)),
            ];
            for (cx, cy) in cursors {
                let rect = crop_rect((cx, cy), (iw, ih), area);
                let (tw, th, gap) = (s(TIP_W), s(TIP_H), s(30));
                // położenia tooltipa: nad, pod, z lewej, z prawej
                let tips = [
                    (cx - tw / 2, cy - gap - th),
                    (cx - tw / 2, cy + gap),
                    (cx - gap - tw, cy - th / 2),
                    (cx + gap, cy - th / 2),
                ];
                for (tx, ty) in tips {
                    // gra nie pokaże tooltipa poza ekranem – takie położenia pomijamy
                    if tx < 0 || ty < 0 || tx + tw > iw as i32 || ty + th > ih as i32 {
                        continue;
                    }
                    assert!(
                        contains(rect, (tx, ty, tw, th)),
                        "ekran {iw}x{ih}, kursor ({cx},{cy}), tooltip ({tx},{ty}) poza obszarem {rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn area_is_clamped_inside_the_screen() {
        let r = crop_rect((5, 5), (1920, 1080), Area::default());
        assert_eq!((r.0, r.1), (0, 0));
        let r = crop_rect((1915, 1075), (1920, 1080), Area::default());
        assert_eq!(r.0 + r.2, 1920);
        assert_eq!(r.1 + r.3, 1080);
    }
}
