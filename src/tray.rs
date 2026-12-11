//! Ikona w zasobniku systemowym (tray) z menu: Ustawienia / Wyczyść / Zakończ.
//! Linux: StatusNotifierItem przez D-Bus (`ksni`) – natywnie w KDE, bez GTK.
//! Windows: `tray-icon` (Win32). Musi powstać w wątku głównym z pętlą zdarzeń.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use crate::i18n::{tr, Lang, T};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCmd {
    Settings,
    Clear,
    Quit,
}

/// Wywoływane przy każdej akcji z traya – wysyła komendę i budzi GUI.
pub type Notify = Arc<dyn Fn(TrayCmd) + Send + Sync>;

pub fn notifier(tx: Sender<TrayCmd>, wake: impl Fn() + Send + Sync + 'static) -> Notify {
    let tx = std::sync::Mutex::new(tx);
    Arc::new(move |cmd| {
        let _ = tx.lock().map(|t| t.send(cmd));
        wake();
    })
}

/// RGBA ikony aplikacji z wbudowanego assets/icon.ico.
fn icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.ico"))
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// Uchwyt traya – trzymaj go przy życiu, dopóki ikona ma być widoczna.
pub struct Tray {
    #[cfg(target_os = "linux")]
    handle: ksni::blocking::Handle<linux::KsniTray>,
    #[cfg(windows)]
    _icon: tray_icon::TrayIcon,
    #[cfg(windows)]
    items: Vec<(tray_icon::menu::MenuItem, TrayCmd)>,
}

impl Tray {
    /// Odświeża etykiety menu po zmianie języka.
    pub fn set_lang(&self, lang: Lang) {
        #[cfg(target_os = "linux")]
        {
            self.handle.update(|t| t.lang = lang);
        }
        #[cfg(windows)]
        {
            for (item, cmd) in &self.items {
                if let Some((_, label)) = labels(lang).into_iter().find(|(c, _)| c == cmd) {
                    item.set_text(label);
                }
            }
        }
    }
}

pub fn spawn(lang: Lang, notify: Notify) -> Result<Tray, String> {
    #[cfg(target_os = "linux")]
    {
        linux::spawn(lang, notify)
    }
    #[cfg(windows)]
    {
        windows::spawn(lang, notify)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (lang, notify);
        Err("tray nieobsługiwany na tym systemie".into())
    }
}

fn labels(lang: Lang) -> [(TrayCmd, &'static str); 3] {
    [
        (TrayCmd::Settings, tr(lang, T::Settings)),
        (TrayCmd::Clear, tr(lang, T::Reset)),
        (TrayCmd::Quit, tr(lang, T::Quit)),
    ]
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use ksni::blocking::TrayMethods;

    pub struct KsniTray {
        pub(super) lang: Lang,
        notify: Notify,
        icon: Vec<ksni::Icon>,
    }

    impl ksni::Tray for KsniTray {
        fn id(&self) -> String {
            "poe-logbook-accumulator".into()
        }
        fn title(&self) -> String {
            "PoE Logbook Accumulator".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icon.clone()
        }
        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: "PoE Logbook Accumulator".into(),
                ..Default::default()
            }
        }
        /// Lewy klik na ikonie – otwiera ustawienia.
        fn activate(&mut self, _x: i32, _y: i32) {
            (self.notify)(TrayCmd::Settings);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
            for (cmd, label) in labels(self.lang) {
                if cmd == TrayCmd::Quit {
                    items.push(ksni::MenuItem::Separator);
                }
                items.push(
                    ksni::menu::StandardItem {
                        label: label.into(),
                        activate: Box::new(move |t: &mut Self| (t.notify)(cmd)),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            items
        }
    }

    pub fn spawn(lang: Lang, notify: Notify) -> Result<Tray, String> {
        // ksni oczekuje ARGB32 w kolejności bajtów sieciowej (big-endian)
        let icon = icon_rgba()
            .map(|(rgba, w, h)| {
                let data = rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[3], p[0], p[1], p[2]])
                    .collect();
                vec![ksni::Icon {
                    width: w as i32,
                    height: h as i32,
                    data,
                }]
            })
            .unwrap_or_default();
        let handle = KsniTray { lang, notify, icon }
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(Tray { handle })
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    pub fn spawn(lang: Lang, notify: Notify) -> Result<Tray, String> {
        let menu = Menu::new();
        let mut ids = Vec::new();
        let mut items = Vec::new();
        for (cmd, label) in labels(lang) {
            if cmd == TrayCmd::Quit {
                menu.append(&PredefinedMenuItem::separator())
                    .map_err(|e| e.to_string())?;
            }
            let item = MenuItem::new(label, true, None);
            ids.push((item.id().clone(), cmd));
            menu.append(&item).map_err(|e| e.to_string())?;
            items.push((item, cmd));
        }

        let n = notify.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            if let Some((_, cmd)) = ids.iter().find(|(id, _)| *id == e.id) {
                n(*cmd);
            }
        })));
        // Lewy klik na ikonie – ustawienia
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                notify(TrayCmd::Settings);
            }
        }));

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("PoE Logbook Accumulator");
        if let Some((rgba, w, h)) = icon_rgba() {
            if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
                builder = builder.with_icon(icon);
            }
        }
        let icon = builder.build().map_err(|e| e.to_string())?;
        Ok(Tray { _icon: icon, items })
    }
}
