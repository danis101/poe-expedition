// Na Windows bez okna konsoli w wersji release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use logbook::config::Config;
use logbook::{capture, gui};

fn main() -> eframe::Result {
    // Musi być przed utworzeniem jakiegokolwiek okna.
    capture::init_dpi_awareness();

    let cfg = Config::load();
    eframe::run_native(
        "poe-logbook-accumulator",
        gui::native_options(&cfg),
        Box::new(|cc| Ok(Box::new(gui::App::new(cc)))),
    )
}
