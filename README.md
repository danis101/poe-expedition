# PoE Logbook Accumulator

A small overlay tool for **Path of Exile 2 Expedition**. Hover a chart area (the ship icon) in game, press a hotkey, and it reads the **Island Rumours** from the tooltip and rates the whole logbook, so you can decide at a glance whether it is worth running.

> **2.0 is a full rewrite.** The tool is now a single small native app (written in Rust) for **Windows and Linux**. It has no Python, no installer and no console window.

## [⬇ Download the latest release](https://github.com/danis101/poe-expedition/releases/latest)

| System | File |
|---|---|
| Windows 10/11 (x64) | `PoE_Logbook_Accumulator-<version>-windows-x64.exe`: just run it |
| Linux (x86_64) | `PoE_Logbook_Accumulator-<version>-x86_64.AppImage`: `chmod +x` and run it |

Each release includes `SHA256SUMS.txt`. Every binary is built from this repository by [GitHub Actions](.github/workflows/build.yml), and the build logs are public.

## Screenshots

| Logbook rating next to the cursor | Pricecheck (beta): prices next to the rewards |
|---|---|
| <img src="docs/screenshots/overlay.jpg" alt="Overlay with the logbook rating next to the Uncharted Waters tooltip" width="420"> | <img src="docs/screenshots/pricecheck.jpg" alt="Price tags from poe.ninja next to the Runeshape Combinations rewards" width="420"> |

| Main window | Your own rumour ratings | Settings and calibration |
|---|---|---|
| <img src="docs/screenshots/main-window.png" alt="Main window with the current logbook" width="270"> | <img src="docs/screenshots/rumours.png" alt="Rumours tab with editable scores" width="270"> | <img src="docs/screenshots/settings.png" alt="Settings with hotkeys, price currency and calibration" width="270"> |

## How it works

1. Start the app. It sits in the **system tray**.
2. In game, hover a chart area (the ship icon) so its **Uncharted Waters / Island Rumours** tooltip is visible.
3. Press **F11**. An overlay with the rating appears next to your cursor:
   - the **logbook tier** (S+ … D), the number of rumours and the average score,
   - rumours grouped into **maps / unique islands / bosses**, each with its own tier and destination.
4. Move the mouse away and the overlay hides. Scan more tooltips to add their rumours to the same logbook.
5. Press **F10** (Windows) / **F12** (Linux) to clear the logbook and start the next one.

Use the tray icon to open the main window (rumour pool, settings, calibration) or to quit.

## Pricecheck (beta)

The app can also price the rewards in the **Runeshape Combinations** panel.

1. Open the Runeshape Combinations panel in game. Fullscreen and windowed mode both work, also on ultrawide monitors.
2. Press **F8**. The cursor can be anywhere.
3. A small price tag appears next to each reward row: the price for the whole stack (for example `3x`), from [poe.ninja](https://poe.ninja/poe2/economy) for the current league.
4. Move the mouse away, press F8 again or press the clear hotkey to hide the prices.

- Prices are shown in **chaos** by default. You can switch to exalted, divine or auto in the settings.
- Generic rewards such as `Unique Ring` have no price. A grey `?` means the row could not be matched to a known item. `Undiscovered` rows are skipped.
- Prices are downloaded when you first press the hotkey and then refreshed every hour. The last copy is kept next to `config.json`, so the tool still works if poe.ninja is unreachable for a while.
- By default the reward text is read with small templates of single letters cut from 1440p screenshots (`assets/glyphs`). Reading a panel takes about 20–50 ms.
- **Pricecheck OCR** (optional, off by default) reads the rewards with [ocrs](https://github.com/robertknight/ocrs), a neural OCR written in Rust. It reads more rows correctly, especially on other resolutions, in windowed mode and with the large font of long names. When you turn it on, the app downloads the OCR models (about 12 MB) to the `ocr` folder next to `config.json`. The models are loaded only for each F8 scan and released after it: a scan takes about 0.2–0.3 s and briefly uses up to about 250 MB more RAM. With the option off, nothing is downloaded or loaded. The letter templates still run as a fallback, and the reading that recognises more rewards wins.

**This is a beta and needs more testing**, especially on other resolutions, UI scales and on Windows. Reports are very welcome. If a price is wrong or missing, please [open an issue](https://github.com/danis101/poe-expedition/issues/new) and attach:

- a screenshot of the panel,
- the file `pricecheck_last.png` from the settings folder (see [Settings](#settings)). It is the exact image the tool read on your last F8 press,
- your resolution and in-game UI scale.

If the tool finds no rewards at all, turn on **Pricecheck debug** in the settings and press F8 with the panel open. Each scan then saves a folder with a screenshot of the whole monitor, the panel crops and a `log.txt` that shows where the tool looked for the panel. The **Open folder** button next to the setting opens it. Zip the newest `scan_…` folder and attach it to the issue. Check first that nothing private is visible on the screenshot.

## Features

- **Fast template matching**: about 0.1–0.2 s per scan, no OCR and no GPU needed.
- **Resolution independent**: the scale follows your screen height (1080p, 1440p, 4K, ultrawide). It is designed for multi-monitor setups, including different Windows scaling per monitor.
- **Editable ratings**: in the **Rumours** tab you can change each rumour's score (the tier follows), type and description. Your changes are kept in your settings and survive updates. Each rumour has its own reset button.
- **Priority mode**: maps, unique islands or bosses score ×1.5, depending on what you farm.
- **Simple / detailed view**.
- **Configurable global hotkeys**: you can use combinations such as `ctrl+shift+KeyS`.
- **Calibration view**: shows the last capture and the match score for every rumour. Use it if your in-game UI scale is not 100%.
- **Pricecheck (beta)**: price tags from poe.ninja next to the rewards in the Runeshape Combinations panel.
- **Update notifications**: the app checks GitHub Releases and tells you when a new version is out. It never downloads anything on its own.
- **English / Polish** interface.

## Requirements and notes

- Run the game in **Windowed Fullscreen** (or Windowed). The overlay cannot draw over exclusive fullscreen.
- **Windows:** if the game runs as Administrator, run this tool as Administrator too, or the hotkeys will not reach it. The binaries are not code-signed, so SmartScreen may ask for confirmation.
- **Linux:** the game runs under Proton and therefore through XWayland. The overlay uses X11/XWayland the same way, which works on KDE Plasma and other Wayland desktops. The overlay needs a Vulkan driver.

## Settings

Settings are stored in:

- Windows: `%APPDATA%\poe-logbook-accumulator\config.json`
- Linux: `~/.config/poe-logbook-accumulator/config.json`

| Setting | What it does |
|---|---|
| Hotkeys | Scan (default `F11`), clear (default `F10` on Windows, where `F12` is reserved by the system; `F12` on Linux) and pricecheck (default `F8`) |
| Price currency | Currency for pricecheck tags: chaos (default), exalted, divine or auto |
| Pricecheck OCR | Read rewards with OCR instead of letter templates. Downloads the models (~12 MB) when turned on |
| Pricecheck debug | Each F8 press saves a screenshot, the panel crops and a log to `pricecheck_debug` in the settings folder (the last 5 scans are kept) |
| Priority | Which rumour type scores ×1.5 |
| Scan area | Size and offset of the captured area around the cursor, in 1440p pixels (scaled automatically) |
| Scale correction | Change it only if your in-game UI scale differs from default. `1.00` = automatic |
| Check for updates | Turn update notifications on or off |

## Tier system

Every rumour has a score (1–6) in [`assets/rumors_db.json`](assets/rumors_db.json). With *Check for updates* on, the program downloads this file from the `main` branch at start-up (and every few hours) and uses it as the default ratings, so rating changes reach everyone without a new release. The last downloaded copy is kept next to `config.json`; offline, the copy built into the program is used. Your own edits from the **Rumours** tab are always applied on top and are never overwritten.

The logbook tier depends on the number of rumours and their average score:

| Tier | Requirement |
|------|-------------|
| S+ | 6+ rumours, avg ≥ 4.0 |
| S  | 5+ rumours, avg ≥ 3.7 |
| A+ | 4+ rumours, avg ≥ 3.5 |
| A  | 4+ rumours, avg ≥ 3.0 |
| B+ | 3+ rumours, avg ≥ 2.8 |
| B  | 3+ rumours, avg ≥ 2.2 |
| C  | 2+ rumours, avg ≥ 1.8 |
| D  | everything else |

## TODO / help wanted

- [ ] **Missing rumour: "Crazed Chieftain..."** (The Jade Isles, boss Manoki). It is listed on [poe2db](https://poe2db.tw/us/Island_Rumours) but not in the database yet, so the tool cannot detect it.
  **If you come across it, please [open an issue](https://github.com/danis101/poe-expedition/issues/new) with a screenshot** of the *Uncharted Waters* tooltip showing it. A full-screen screenshot is best, ideally at 1440p, and tell us your resolution and in-game UI scale. The template is cut from that screenshot.

### Why screenshots and not OCR?

Detection uses **template matching**: every rumour is compared against a small image of its text cut from a real in-game screenshot. The 1.x versions also tried OCR (EasyOCR), but it kept misreading the handwritten tooltip font. It also turned a small helper into a heavy bundle of ML libraries. Template matching is fast (about 50 ms per scan), reliable on this font and has no extra dependencies. The cost is that each rumour needs one real screenshot of its text, so new rumours require a screenshot.

## Adding or changing rumours

1. Add an entry to [`assets/rumors_db.json`](assets/rumors_db.json):
   ```json
   "Fallen Stars": { "type": "map", "score": 6, "tier": "S+", "desc": "Moor [Runestones]" }
   ```
   `type` is `map`, `unique` or `boss`.
2. Add a template image `assets/templates/<exact same name>.png`: the rumour text cropped from a **1440p** screenshot, black text on a white background.
3. Run `cargo test`. It fails if a template has no database entry or the other way round.

The templates and the database are embedded into the binary at build time.

## Building from source

You need a stable Rust toolchain (`rustup`).

```bash
cargo build --release          # target/release/poe-logbook (+ poe-logbook-cli)
cargo test --release           # includes a test on a real in-game screenshot
```

Linux build dependencies (Debian/Ubuntu names): `pkg-config clang libxcb1-dev libxkbcommon-dev libwayland-dev libx11-dev libxext-dev libxcursor-dev libgl-dev libegl-dev libdrm-dev libgbm-dev libpipewire-0.3-dev libspa-0.2-dev libdbus-1-dev`.

To build the Windows `.exe` from Linux, run `rustup target add x86_64-pc-windows-gnu`, install `mingw-w64-gcc`, then:

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

There is also a CLI for testing detection on screenshots:

```bash
poe-logbook-cli scan screenshot.png --height 1440 --all
```

The old Python prototype (1.x) is kept in [`legacy/`](legacy/) for reference.

## License

[Apache License 2.0](LICENSE). Path of Exile is a trademark of Grinding Gear Games. This project is not affiliated with or endorsed by Grinding Gear Games.
