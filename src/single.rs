//! Jedna instancja programu.
//!
//! Pierwsza instancja trzyma blokadę pliku `instance.lock` w katalogu ustawień (system zwalnia ją
//! sam, także po awarii) i nasłuchuje na lokalnym porcie TCP zapisanym w `instance.port`.
//! Kolejne uruchomienie nie startuje drugiej kopii, tylko prosi pierwszą o pokazanie okna.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

const SHOW: &[u8] = b"poe-logbook:show";

pub enum Start {
    /// Jesteśmy jedyną instancją. Blokadę trzeba trzymać do końca działania programu.
    First(Instance),
    /// Program już działa – poprosiliśmy go o pokazanie okna, ta kopia powinna się zakończyć.
    AlreadyRunning,
}

pub struct Instance {
    _lock: Option<File>,
    listener: Option<TcpListener>,
}

fn dir() -> Option<PathBuf> {
    crate::config::config_path()?.parent().map(PathBuf::from)
}

/// Sprawdza, czy program już działa. Przy problemach z plikami (brak katalogu, uprawnienia)
/// po prostu startujemy – blokada nie może uniemożliwić uruchomienia.
pub fn acquire() -> Start {
    let Some(dir) = dir() else {
        return Start::First(Instance::unlocked());
    };
    let _ = std::fs::create_dir_all(&dir);
    let Ok(lock) = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("instance.lock"))
    else {
        return Start::First(Instance::unlocked());
    };
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            notify_running(&dir);
            return Start::AlreadyRunning;
        }
        Err(e) => {
            eprintln!("blokada instancji: {e}");
            return Start::First(Instance::unlocked());
        }
    }

    // Port w osobnym pliku: na Windows zablokowanego pliku nie da się czytać z innego procesu.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok();
    if let Some(port) = listener
        .as_ref()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
    {
        let _ = std::fs::write(dir.join("instance.port"), port.to_string());
    }
    Start::First(Instance {
        _lock: Some(lock),
        listener,
    })
}

fn notify_running(dir: &std::path::Path) {
    let Some(port) = std::fs::read_to_string(dir.join("instance.port"))
        .ok()
        .and_then(|p| p.trim().parse::<u16>().ok())
    else {
        return;
    };
    if let Ok(mut s) =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1))
    {
        let _ = s.write_all(SHOW);
    }
}

impl Instance {
    fn unlocked() -> Self {
        Self {
            _lock: None,
            listener: None,
        }
    }

    /// Nasłuchuje próśb o pokazanie okna (w osobnym wątku) i wywołuje `on_show`.
    pub fn listen(&mut self, on_show: impl Fn() + Send + 'static) {
        let Some(listener) = self.listener.take() else {
            return;
        };
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buf = [0u8; SHOW.len()];
                if stream.read_exact(&mut buf).is_ok() && buf == SHOW {
                    on_show();
                }
            }
        });
    }
}
