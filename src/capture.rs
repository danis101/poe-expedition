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

#[cfg(target_os = "linux")]
fn x11_cursor() -> Option<(i32, i32)> {
    use std::sync::Mutex;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::rust_connection::RustConnection;

    // Połączenie z serwerem X trzymamy na stałe – overlay pyta o kursor kilka razy na sekundę.
    static CONN: Mutex<Option<(RustConnection, u32)>> = Mutex::new(None);
    let mut guard = CONN.lock().ok()?;
    if guard.is_none() {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        *guard = Some((conn, root));
    }
    let (conn, root) = guard.as_ref()?;
    let Some(reply) = conn.query_pointer(*root).ok().and_then(|c| c.reply().ok()) else {
        *guard = None; // zerwane połączenie – następnym razem połączymy się od nowa
        return None;
    };
    // Pod XWayland pozycja jest aktualna tylko, gdy kursor jest nad oknem X (np. grą przez Proton).
    reply
        .same_screen
        .then_some((reply.root_x as i32, reply.root_y as i32))
}

fn monitor_rect(m: &Monitor) -> Result<(i32, i32, u32, u32), CaptureError> {
    Ok((
        m.x().map_err(err)?,
        m.y().map_err(err)?,
        m.width().map_err(err)?,
        m.height().map_err(err)?,
    ))
}

/// Przechwytuje obszar `area` wokół kursora (albo cały monitor główny, gdy kursor nieznany).
pub fn capture_around_cursor(area: Area) -> Result<Capture, CaptureError> {
    let monitors = Monitor::all().map_err(err)?;
    if monitors.is_empty() {
        return Err(CaptureError("nie znaleziono żadnego monitora".into()));
    }
    let cursor = cursor_position();

    let monitor = match cursor {
        Some((cx, cy)) => monitors
            .iter()
            .find(|m| {
                monitor_rect(m).is_ok_and(|(x, y, w, h)| {
                    cx >= x && cy >= y && cx < x + w as i32 && cy < y + h as i32
                })
            })
            .or_else(|| monitors.iter().find(|m| m.is_primary().unwrap_or(false)))
            .unwrap_or(&monitors[0]),
        None => monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .unwrap_or(&monitors[0]),
    };
    let (mx, my, mw, mh) = monitor_rect(monitor)?;

    let full = monitor.capture_image().map_err(err)?;
    // Zrzut może mieć inną rozdzielczość niż logiczny prostokąt monitora (skalowanie na Waylandzie).
    let (iw, ih) = full.dimensions();
    let sx = iw as f32 / mw as f32;
    let sy = ih as f32 / mh as f32;
    let gray = imageops::grayscale(&full);

    let image = match cursor {
        Some((cx, cy)) => {
            let k = ih as f32 / crate::BASE_HEIGHT;
            let w = ((area.width as f32 * k) as u32).clamp(1, iw);
            let h = ((area.height as f32 * k) as u32).clamp(1, ih);
            let px = ((cx - mx) as f32 * sx) as i32 + (area.offset_x as f32 * k) as i32;
            let py = ((cy - my) as f32 * sy) as i32 + (area.offset_y as f32 * k) as i32;
            let left = (px - w as i32 / 2).clamp(0, (iw - w) as i32) as u32;
            let top = (py - h as i32 / 2).clamp(0, (ih - h) as i32) as u32;
            imageops::crop_imm(&gray, left, top, w, h).to_image()
        }
        None => gray,
    };

    Ok(Capture {
        image,
        monitor_height: ih,
        cursor,
        monitor_rect: (mx, my, mw, mh),
    })
}
