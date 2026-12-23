//! Какие окна сейчас открыты. У каждого — имена, под которыми его знает рабочий стол.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

use super::{hyprland, kwin, sway, var, WINDOW_NAME};

pub type Names = Vec<String>;

/// Наше расширение для GNOME в шине D-Bus: чьё, где и под каким именем.
pub const GNOME_HELPER: (&str, &str, &str) =
    ("org.gnome.Shell", "/io/github/PushkinTV/SmartKeys", "io.github.PushkinTV.SmartKeys");

pub fn open() -> Vec<Names> {
    let by_name = from_gnome().or_else(kwin::windows).or_else(sway::windows).or_else(hyprland::windows);
    by_name.or_else(from_x11).unwrap_or_default()
}

/// Выводит окно настроек вперёд. С обычным пропуском sway и Hyprland окно только отмечают на
/// панели, и человек, который щёлкнул по значку, не увидел бы ничего.
pub fn bring_forward() {
    let _ = sway::ask(sway::COMMAND, &format!("[app_id=\"^{WINDOW_NAME}$\"] focus"));
    let _ = hyprland::run(&format!("dispatch focuswindow class:^({WINDOW_NAME})$"));
}

fn from_gnome() -> Option<Vec<Names>> {
    let (shell, path, interface) = GNOME_HELPER;
    let bus = zbus::blocking::Connection::session().ok()?;
    let answer = bus.call_method(Some(shell), path, Some(interface), "Windows", &()).ok()?;
    serde_json::from_str(&answer.body().deserialize::<String>().ok()?).ok()
}

/// Класс окна и имя программы из него.
pub fn class_names(property: &[u8]) -> Names {
    let mut names: Names = property.split(|b| *b == 0).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
    names.truncate(2);
    names.reverse();
    names
}

/// В Wayland X11 знает только о старых программах, а сам запускается, когда о нём вспомнят:
/// вопрос к нему зря держал бы его в памяти до конца сеанса.
fn from_x11() -> Option<Vec<Names>> {
    if var("WAYLAND_DISPLAY").is_some() {
        return None;
    }
    ask_x11().ok()
}

fn ask_x11() -> Result<Vec<Names>, Box<dyn std::error::Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let list = conn.intern_atom(true, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let windows = conn.get_property(false, root, list, AtomEnum::WINDOW, 0, 1024)?.reply()?;
    let mut found = Vec::new();
    for window in windows.value32().into_iter().flatten() {
        let class = conn.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?;
        // Окно могло закрыться, пока мы спрашивали.
        if let Ok(class) = class.reply() {
            found.push(class_names(&class.value));
        }
    }
    Ok(found)
}
