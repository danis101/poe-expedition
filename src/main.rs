// Na Windows bez okna konsoli w wersji release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use logbook::{capture, gui, single};

fn main() -> eframe::Result {
    // Musi być przed utworzeniem jakiegokolwiek okna.
    capture::init_dpi_awareness();
    // Przed startem wątków: pamięć po OCR pricechecka wraca do systemu.
    logbook::ocr::limit_malloc_arenas();

    // Linux: okna przez X11 (XWayland). Tylko tam overlay może sam ustawić swoją pozycję
    // i trzymać się nad grą – gra przez Protona i tak działa w XWayland.
    // Zrzuty ekranu nadal idą przez Wayland (xcap patrzy na XDG_SESSION_TYPE).
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        // Bezpieczne: jesteśmy na początku main, przed startem jakichkolwiek wątków.
        std::env::remove_var("WAYLAND_DISPLAY");
    }

    // Tylko jedna kopia programu – kolejne uruchomienie pokazuje okno już działającej.
    let mut instance = match single::acquire() {
        single::Start::First(i) => i,
        single::Start::AlreadyRunning => return Ok(()),
    };

    eframe::run_native(
        "poe-logbook-accumulator",
        gui::native_options(),
        Box::new(|cc| Ok(Box::new(gui::App::new(cc, &mut instance)))),
    )
}
