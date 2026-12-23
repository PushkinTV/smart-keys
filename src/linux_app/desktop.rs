//! Какой рабочий стол запущен и кто умеет с ним говорить.
//!
//! X11 почти един для всех. В Wayland текущее окно и раскладку показывает только сам рабочий
//! стол, и каждый — по-своему.

use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::link::{ToKeyboard, Wire};
use super::x11::X11;
use super::{cinnamon, gnome, hyprland, kde, sway};

/// Связь с рабочим столом. Новости о раскладках и окнах она шлёт клавиатурному процессу
/// сама, минуя остальную программу: задержка здесь — это испорченное слово.
pub trait Desktop: Send + Sync {
    /// Следит за рабочим столом. Возвращается, когда того больше нет; `changed` зовёт, когда
    /// меняется ответ [`Desktop::needs`].
    fn watch(&self, changed: &dyn Fn());

    fn set_layout(&self, index: usize);

    /// Наша виртуальная клавиатура создана. Когда рабочий стол её увидит, об этом надо
    /// сказать: до того нажатия пропали бы.
    fn welcome(&self);

    /// Чего не хватает для полной работы (см. `Extras::needs`).
    fn needs(&self) -> Option<&'static str> {
        None
    }

    /// Человек попросил это исправить. Возвращает, что ему сказать, если сразу не вышло.
    fn repair(&self) -> Option<&'static str> {
        None
    }
}

impl Desktop for X11 {
    fn watch(&self, _changed: &dyn Fn()) {
        X11::watch(self);
    }

    fn set_layout(&self, index: usize) {
        X11::set_layout(self, index);
    }

    fn welcome(&self) {
        X11::welcome(self);
    }
}

/// Рабочий стол, который мы не знаем. Окно настроек работает, а клавиатуру не трогаем:
/// вслепую можно только навредить.
pub struct Unknown;

impl Desktop for Unknown {
    fn watch(&self, _changed: &dyn Fn()) {
        forever();
    }

    fn set_layout(&self, _index: usize) {}

    fn welcome(&self) {}

    fn needs(&self) -> Option<&'static str> {
        Some("desktop")
    }
}

fn forever() -> ! {
    loop {
        std::thread::park();
    }
}

/// Ждёт, пока рабочий стол Wayland закроется: тогда он закроет и нашу связь с ним. `true` —
/// он упал и открывается снова: так умеет KWin, и другие программы при этом не закрываются.
pub fn wait_for_end() -> bool {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let Some(name) = var("WAYLAND_DISPLAY") else { forever() };
    let place = var("XDG_RUNTIME_DIR").unwrap_or_default().join(name);
    let Ok(mut desktop) = UnixStream::connect(&place) else { forever() };
    // Мы ничего не просили, поэтому и ответа не будет.
    let _ = desktop.read(&mut [0]);
    // Если человек выходит из системы, сокет сейчас исчезнет.
    std::thread::sleep(Duration::from_secs(1));
    UnixStream::connect(&place).is_ok()
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default().to_lowercase()
}

/// Называет ли рабочий стол себя так. Имён у него бывает несколько.
fn is(name: &str) -> bool {
    var("XDG_CURRENT_DESKTOP").split(':').any(|n| n == name)
}

pub fn find(keyboard: Wire) -> Result<Arc<dyn Desktop>, String> {
    let has = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    // GNOME запускает IBus сам, в остальных он виден по настройкам для программ.
    let service = ["XMODIFIERS", "GTK_IM_MODULE", "QT_IM_MODULE"].map(var).join(" ");
    keyboard.send(&ToKeyboard::InputService(is("gnome") || service.contains("ibus") || service.contains("fcitx")));
    if has("WAYLAND_DISPLAY") {
        return match () {
            _ if is("gnome") => gnome::connect(keyboard, false),
            _ if is("kde") => kde::connect(keyboard),
            _ if has("HYPRLAND_INSTANCE_SIGNATURE") => hyprland::connect(keyboard),
            _ if has("SWAYSOCK") => sway::connect(keyboard),
            _ => Ok(Arc::new(Unknown)),
        };
    }
    if has("DISPLAY") {
        return match () {
            _ if is("gnome") => gnome::connect(keyboard, true),
            _ if is("x-cinnamon") => cinnamon::connect(keyboard),
            _ => Ok(X11::connect(keyboard)?),
        };
    }
    Err("не найден рабочий стол: программу надо запускать из него, а не из консоли".into())
}
