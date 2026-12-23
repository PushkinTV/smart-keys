//! Вторая копия не запускается, а просит первую показать окно настроек.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

const SHOW: &str = "show";

/// Право быть единственной копией в этом сеансе.
pub struct Single {
    /// Замок держится, пока файл открыт: даже после сбоя он не останется закрытым.
    _lock: File,
    listener: UnixListener,
}

/// Папка, куда другим пользователям хода нет, и имя, своё у каждого экрана.
fn place() -> io::Result<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let folder = var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("HOME")?).join(".cache")))
        .ok_or(io::ErrorKind::NotFound)?
        .join("smart-keys");
    DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    let screen = var("WAYLAND_DISPLAY").or_else(|| var("DISPLAY")).unwrap_or_default();
    let name: String =
        screen.to_string_lossy().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    Ok(folder.join(name))
}

impl Single {
    /// `None` — копия уже работает; если `show`, она откроет своё окно.
    pub fn claim(show: bool) -> io::Result<Option<Self>> {
        let place = place()?;
        let (lock, socket) = (place.with_extension("lock"), place.with_extension("socket"));
        let lock = File::options().create(true).truncate(false).write(true).open(lock)?;
        if lock.try_lock().is_err() {
            let request = format!("{SHOW}{}", std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default());
            // Первая копия могла сама только что запуститься и ещё не слушать.
            for _ in 0..40 {
                if !show || UnixStream::connect(&socket).and_then(|mut s| s.write_all(request.as_bytes())).is_ok() {
                    break;
                }
                sleep(Duration::from_millis(50));
            }
            return Ok(None);
        }
        let _ = fs::remove_file(&socket);
        Ok(Some(Self { _lock: lock, listener: UnixListener::bind(&socket)? }))
    }

    /// Ждёт следующую копию, которая просит показать окно. Возвращает её пропуск: рабочий
    /// стол выдал его, когда человек её запустил, а без него окно вперёд не пустит.
    pub fn wait(&self) -> io::Result<Option<String>> {
        loop {
            let (guest, _) = self.listener.accept()?;
            guest.set_read_timeout(Some(Duration::from_secs(1)))?;
            let mut said = String::new();
            let _ = guest.take(1000).read_to_string(&mut said);
            if let Some(token) = said.strip_prefix(SHOW) {
                return Ok(Some(token.to_string()).filter(|t| !t.is_empty()));
            }
        }
    }
}
