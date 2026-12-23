//! Пути, автозапуск и список программ в Linux.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{fs, io};

use super::Paths;

#[path = "linux/apps.rs"]
mod apps;
#[path = "linux/hyprland.rs"]
pub mod hyprland;
#[path = "linux/kwin.rs"]
pub mod kwin;
#[path = "linux/sway.rs"]
pub mod sway;
#[path = "linux/windows.rs"]
mod windows;

pub use apps::*;
pub use windows::{bring_forward, class_names, GNOME_HELPER};

/// С этим ключом программа запускается молча, без окна настроек.
pub const HIDDEN_ARG: &str = "--hidden";
/// Так называет себя наше окно: по этому имени рабочий стол находит `smart-keys.desktop` с
/// названием и иконкой.
pub const WINDOW_NAME: &str = "smart-keys";

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Личная папка настроек: `~/.config`, если человек не выбрал другую.
fn config_home() -> PathBuf {
    var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config"))).unwrap_or_default()
}

pub fn paths() -> Paths {
    let config = config_home().join("smart-keys").join("config.json");
    let beside = std::env::current_exe().ok().map(|p| p.with_file_name("dictionaries")).filter(|p| p.is_dir());
    Paths { config, dicts: beside.unwrap_or_else(|| "/usr/share/smart-keys/dictionaries".into()) }
}

fn autostart_file() -> PathBuf {
    config_home().join("autostart").join("smart-keys.desktop")
}

/// Запускает ли рабочий стол то, что записано в `autostart`. Sway и Hyprland оставляют это
/// человеку, но иногда за них всё делает systemd.
fn reads_autostart() -> bool {
    let is_alone = ["SWAYSOCK", "HYPRLAND_INSTANCE_SIGNATURE"].iter().any(|name| var(name).is_some());
    let mut systemd = Command::new("systemctl");
    systemd.args(["--user", "--quiet", "is-active", "xdg-desktop-autostart.target"]).stderr(Stdio::null());
    !is_alone || systemd.status().is_ok_and(|answer| answer.success())
}

/// Записана ли в автозапуске именно эта копия программы. `None` — сама она здесь не запустится.
pub fn autostart() -> Option<bool> {
    let program = std::env::current_exe().ok().filter(|_| reads_autostart())?.display().to_string();
    let text = fs::read_to_string(autostart_file()).unwrap_or_default();
    // Настройщики рабочих столов не удаляют запись, а выключают её.
    let off = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];
    Some(text.contains(&program) && !text.lines().any(|line| off.contains(&line.trim())))
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let file = autostart_file();
    if !on {
        return fs::remove_file(file);
    }
    let program = std::env::current_exe()?;
    let program = program.display();
    // `TryExec` — чтобы запись молча отключилась, если программу удалят.
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=SmartKeys\nIcon=smart-keys\nTryExec={program}\nExec=\"{program}\" {HIDDEN_ARG}\n"
    );
    file.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(file, text)
}

fn hand_over(what: &std::ffi::OsStr) -> bool {
    Command::new("xdg-open").arg(what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

pub fn open_link(link: &str) -> bool {
    link.starts_with("https://") && hand_over(link.as_ref())
}

pub fn show_in_folder(file: &Path) -> bool {
    file.parent().is_some_and(|folder| hand_over(folder.as_os_str()))
}
