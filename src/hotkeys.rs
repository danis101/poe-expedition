//! Globalne skróty klawiszowe (działają, gdy aktywna jest gra).
//! Windows: RegisterHotKey. Linux: XGrabKey – działa, gdy fokus ma okno X11/XWayland
//! (gra przez Proton), także pod KDE Wayland.

use std::sync::mpsc::{channel, Receiver};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Scan,
    Reset,
    Price,
}

pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    scan: Option<HotKey>,
    reset: Option<HotKey>,
    price: Option<HotKey>,
    events: Receiver<u32>,
}

impl Hotkeys {
    /// Musi być wywołane w wątku z pętlą zdarzeń okna (na Windows – wątek główny).
    /// `wake` jest wołane przy każdym naciśnięciu, żeby obudzić GUI.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        let (tx, events) = channel();
        let tx = std::sync::Mutex::new(tx);
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                let _ = tx.lock().map(|t| t.send(e.id));
                wake();
            }
        }));
        Ok(Self {
            manager,
            scan: None,
            reset: None,
            price: None,
            events,
        })
    }

    /// Rejestruje skróty od nowa. Błąd = skróty (oddzielone przecinkami), których nie udało się ustawić.
    pub fn set(&mut self, scan: &str, reset: &str, price: &str) -> Result<(), String> {
        for hk in [self.scan.take(), self.reset.take(), self.price.take()]
            .into_iter()
            .flatten()
        {
            let _ = self.manager.unregister(hk);
        }
        let mut errors = Vec::new();
        let mut register = |s: &str| -> Option<HotKey> {
            let hk: HotKey = match s.parse() {
                Ok(hk) => hk,
                Err(e) => {
                    eprintln!("skrót {s}: {e}");
                    errors.push(s.to_owned());
                    return None;
                }
            };
            match self.manager.register(hk) {
                Ok(()) => Some(hk),
                Err(e) => {
                    eprintln!("skrót {s}: {e}");
                    errors.push(s.to_owned());
                    None
                }
            }
        };
        let scan = register(scan);
        let reset = register(reset);
        let price = register(price);
        self.scan = scan;
        self.reset = reset;
        self.price = price;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join(", "))
        }
    }

    /// Akcje z naciśnięć od ostatniego wywołania.
    pub fn poll(&self) -> Vec<Action> {
        self.events
            .try_iter()
            .filter_map(|id| {
                if self.scan.is_some_and(|h| h.id() == id) {
                    Some(Action::Scan)
                } else if self.reset.is_some_and(|h| h.id() == id) {
                    Some(Action::Reset)
                } else if self.price.is_some_and(|h| h.id() == id) {
                    Some(Action::Price)
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Zamienia klawisz naciśnięty w oknie (nagrywanie skrótu) na zapis zrozumiały dla `HotKey::from_str`,
/// np. "F11", "ctrl+shift+KeyS". Zwraca None dla klawiszy, których nie obsługujemy.
pub fn hotkey_string(key: eframe::egui::Key, mods: eframe::egui::Modifiers) -> Option<String> {
    use eframe::egui::Key;
    let name = key.name();
    let main = match key {
        k if (Key::F1 as u32..=Key::F24 as u32).contains(&(k as u32)) => name.to_owned(),
        k if (Key::A as u32..=Key::Z as u32).contains(&(k as u32)) => format!("Key{name}"),
        k if (Key::Num0 as u32..=Key::Num9 as u32).contains(&(k as u32)) => format!("Digit{name}"),
        Key::Insert
        | Key::Delete
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown
        | Key::Space
        | Key::Tab
        | Key::Backspace
        | Key::Enter => name.to_owned(),
        _ => return None,
    };
    let mut parts = Vec::new();
    if mods.ctrl || mods.command && !cfg!(target_os = "macos") {
        parts.push("ctrl");
    }
    if mods.alt {
        parts.push("alt");
    }
    if mods.shift {
        parts.push("shift");
    }
    let mut s = parts.join("+");
    if !s.is_empty() {
        s.push('+');
    }
    s.push_str(&main);
    // Windows nie pozwala zarejestrować samego F12; reszta musi przejść parser global-hotkey
    if !crate::config::hotkey_allowed(&s) {
        return None;
    }
    s.parse::<HotKey>().ok().map(|_| s)
}
