//! Программы для окна настроек. Какие окна открыты, говорит рабочий стол, а названия и
//! иконки лежат в файлах `.desktop`.

use std::fs;
use std::path::{Path, PathBuf};

use super::{var, windows, WINDOW_NAME};
use crate::engine::SETTINGS_WINDOW;
use crate::known_apps;
use crate::system::{pretty_name, App, Icon};

/// Имя программы для настроек. Рабочий стол знает её под несколькими: берём то, которое
/// знакомо и нам, а если незнакомы все — первое.
pub fn app_id<T: AsRef<str>>(names: &[T]) -> Option<String> {
    let names: Vec<String> =
        names.iter().map(|n| n.as_ref().trim().to_lowercase()).filter(|n| !n.is_empty()).collect();
    let first = names.first()?;
    if first == WINDOW_NAME {
        return Some(SETTINGS_WINDOW.to_string());
    }
    if first.starts_with("steam_app_") {
        return Some("steam_proton".to_string());
    }
    Some(names.iter().find(|n| known_apps::find(n).is_some()).unwrap_or(first).clone())
}

/// Служебные окна рабочего стола и мы сами.
fn is_background(id: &str) -> bool {
    matches!(
        id,
        SETTINGS_WINDOW | "gnome-shell" | "plasmashell" | "org.kde.plasmashell" | "krunner"
            | "org.kde.krunner" | "ding" | "gjs" | "xfdesktop" | "xfce4-panel" | "nemo-desktop" | "caja-desktop"
    )
}

pub fn running_apps() -> Vec<App> {
    let entries = entries();
    let mut found: Vec<App> = Vec::new();
    for names in windows::open() {
        let Some(id) = app_id(&names) else { continue };
        if !is_background(&id) && !found.iter().any(|a| a.id == id) {
            let entry = entry_for(&entries, &names);
            found.push(describe(id, entry));
        }
    }
    found
}

/// Программа, которая установлена, но сейчас не запущена.
pub fn installed_app(id: &str) -> Option<App> {
    let entries = entries();
    let entry = entry_for(&entries, &[id.to_string()])?;
    Some(describe(id.to_string(), Some(entry)))
}

/// Файлом программу в Linux не выбирают: по нему не узнать, как назовётся её окно.
pub fn app_from_file(_file: &Path) -> Option<App> {
    None
}

pub fn choose_app_file() -> Option<PathBuf> {
    None
}

fn describe(id: String, entry: Option<&Entry>) -> App {
    let name = pretty_name(&id, entry.map(|e| e.name.clone()));
    App { name, icon: entry.and_then(|e| find_icon(&e.icon)).and_then(|file| picture(&file)), id }
}

// ── Файлы .desktop ──────────────────────────────────────────────────────────

struct Entry {
    /// Имя файла и `StartupWMClass`: под одним из них программа открывает окна.
    names: Vec<String>,
    name: String,
    icon: String,
}

fn data_folders() -> Vec<PathBuf> {
    let own = var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")));
    let common = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders: Vec<PathBuf> = own.into_iter().chain(std::env::split_paths(&common)).collect();
    // Здесь лежат программы из flatpak и snap; переменную для них настраивают не везде.
    for extra in ["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from) {
        if !folders.contains(&extra) {
            folders.push(extra);
        }
    }
    folders
}

fn entries() -> Vec<Entry> {
    let files = data_folders().into_iter().filter_map(|d| fs::read_dir(d.join("applications")).ok()).flatten();
    let files = files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop"));
    files.filter_map(|file| read_entry(&file.file_stem()?.to_string_lossy(), &fs::read_to_string(&file).ok()?)).collect()
}

fn read_entry(file: &str, text: &str) -> Option<Entry> {
    // Дальше идут отдельные действия программы, со своими названиями.
    let main = text.split("[Desktop Entry]").nth(1)?.split("\n[").next()?;
    let get = |key: &str| {
        let value = main.lines().find_map(|line| line.strip_prefix(key)?.trim_start().strip_prefix('='));
        value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
    };
    if get("Hidden").as_deref() == Some("true") || get("Type").is_some_and(|t| t != "Application") {
        return None;
    }
    let names = [Some(file.to_string()), get("StartupWMClass")];
    Some(Entry {
        names: names.into_iter().flatten().map(|n| n.to_lowercase()).collect(),
        name: get("Name[ru]").or_else(|| get("Name"))?,
        icon: get("Icon").unwrap_or_default(),
    })
}

fn entry_for<'a>(entries: &'a [Entry], names: &[String]) -> Option<&'a Entry> {
    let names: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let exact = entries.iter().find(|e| e.names.iter().any(|n| names.contains(n)));
    // Окно `gedit` открывает программа `org.gnome.gedit`.
    exact.or_else(|| {
        entries.iter().find(|e| e.names.iter().any(|n| n.rsplit('.').next().is_some_and(|n| names.iter().any(|m| m == n))))
    })
}

// ── Иконки ──────────────────────────────────────────────────────────────────

/// Файл иконки: не мельче нужного, а среди таких — самый маленький.
fn find_icon(name: &str) -> Option<PathBuf> {
    const THEMES: [&str; 5] = ["hicolor", "Yaru", "breeze", "Adwaita", "gnome"];
    const SIZES: [&str; 9] = ["48", "64", "96", "128", "scalable", "256", "512", "32", "24"];
    if name.is_empty() || name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.is_file());
    }
    let mut places = Vec::new();
    for folder in data_folders() {
        for theme in THEMES.map(|theme| folder.join("icons").join(theme)).iter().filter(|t| t.is_dir()) {
            for size in SIZES {
                let square = if size == "scalable" { size.to_string() } else { format!("{size}x{size}") };
                places.extend([theme.join(square).join("apps"), theme.join("apps").join(size)]);
            }
        }
        places.push(folder.join("pixmaps"));
    }
    let files = places.iter().flat_map(|p| ["png", "svg", "xpm"].map(|kind| p.join(format!("{name}.{kind}"))));
    files.into_iter().find(|p| p.is_file())
}

/// Читает PNG и SVG той же библиотекой, что рисует окно.
#[cfg(feature = "panel")]
fn picture(file: &Path) -> Option<Icon> {
    use gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
    const SIDE: i32 = 48;
    let picture = Pixbuf::from_file_at_scale(file, SIDE, SIDE, true).ok()?;
    // Иконка не обязана быть квадратной, а место под неё — квадрат.
    let square = Pixbuf::new(Colorspace::Rgb, true, 8, SIDE, SIDE)?;
    square.fill(0);
    let (width, height) = (picture.width().min(SIDE), picture.height().min(SIDE));
    let (x, y) = ((SIDE - width) / 2, (SIDE - height) / 2);
    picture.composite(&square, x, y, width, height, x.into(), y.into(), 1.0, 1.0, InterpType::Nearest, 255);
    let (bytes, row) = (square.read_pixel_bytes(), square.rowstride() as usize);
    let rgba = bytes.chunks(row).flat_map(|line| line.iter().take(4 * SIDE as usize).copied()).collect();
    Some(Icon { size: SIDE as u32, rgba })
}

/// Самой программе иконки не нужны, а библиотека ради них — лишний груз.
#[cfg(not(feature = "panel"))]
fn picture(_file: &Path) -> Option<Icon> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_called_by_the_name_we_know() {
        assert_eq!(app_id(&["Gnome-terminal", "gnome-terminal-server"]).unwrap(), "gnome-terminal-server");
        assert_eq!(app_id(&["", "Mousepad"]).unwrap(), "mousepad");
        assert_eq!(app_id(&["Telegram", "org.telegram.desktop"]).unwrap(), "telegram");
        assert_eq!(app_id(&["steam_app_570"]).unwrap(), "steam_proton");
        assert_eq!(app_id(&["Smart-keys", "smart-keys"]).unwrap(), SETTINGS_WINDOW);
        assert_eq!(app_id(&["", " "]), None);
    }

    #[test]
    fn desktop_files_are_read() {
        let text = "#!/usr/bin/env xdg-open\n[Desktop Entry]\nType=Application\nName=Text Editor\nName[ru] = Редактор\n\
                    Icon=editor\nStartupWMClass=Editor\n\n[Desktop Action new]\nName=New Window\nHidden=true\n";
        let entry = read_entry("org.example.Editor", text).unwrap();
        assert_eq!((entry.name.as_str(), entry.icon.as_str()), ("Редактор", "editor"));
        assert_eq!(entry.names, ["org.example.editor", "editor"]);
        assert!(read_entry("a", "[Desktop Entry]\nName=A\nHidden=true\n").is_none());
        assert!(read_entry("a", "[Desktop Entry]\nType=Link\nName=A\n").is_none());
        assert!(read_entry("a", "").is_none());
    }

    #[test]
    fn a_window_finds_its_desktop_file() {
        let all = [("org.gnome.gedit", "gedit"), ("code", "VS Code"), ("firefox_firefox", "Firefox")];
        let entries: Vec<Entry> = all
            .iter()
            .map(|(file, name)| read_entry(file, &format!("[Desktop Entry]\nName={name}\nStartupWMClass={name}\n")).unwrap())
            .collect();
        let find = |name: &str| entry_for(&entries, &[name.to_string()]).map(|e| e.name.as_str());
        assert_eq!(find("Gedit"), Some("gedit"));
        assert_eq!(find("Code"), Some("VS Code"));
        assert_eq!(find("firefox"), Some("Firefox"));
        assert_eq!(find("xterm"), None);
    }
}
