#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(windows, path = "win_app.rs")]
#[cfg_attr(target_os = "macos", path = "mac_app.rs")]
#[cfg_attr(target_os = "linux", path = "linux_app.rs")]
mod app;

use smart_keys::system;
use std::io::Write;
use std::path::PathBuf;

pub struct Options {
    pub config: PathBuf,
    pub dicts: PathBuf,
    /// Иконка в трее и горячая клавиша. Тестовая копия живёт без них.
    pub tray: bool,
    /// Запуститься молча, без окна настроек: так программа стартует вместе с системой.
    pub hidden: bool,
    /// Если программа уже работает, открыть её окно настроек и выйти.
    pub single: bool,
    /// Принимать нажатия от других программ. Нужно только живому тесту.
    pub accept_injected: bool,
}

fn options() -> Options {
    let place = system::paths();
    let mut options = Options {
        config: place.config,
        dicts: place.dicts,
        tray: true,
        hidden: false,
        single: true,
        accept_injected: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => options.config = args.next().map_or(options.config, PathBuf::from),
            "--dicts" => options.dicts = args.next().map_or(options.dicts, PathBuf::from),
            "--hidden" => options.hidden = true,
            "--no-mutex" => options.single = false,
            "--no-tray" => options.tray = false,
            "--accept-injected" => options.accept_injected = true,
            _ => {}
        }
    }
    options
}

/// Пишет в журнал место сбоя — без текста сообщения, где могло бы оказаться
/// набранное слово.
fn log_crashes_to(path: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map_or("?".to_string(), |l| format!("{}:{}", l.file(), l.line()));
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "unix {secs}  v{}  {place}", env!("CARGO_PKG_VERSION"));
        }
    }));
}

fn main() {
    let options = options();
    log_crashes_to(options.config.with_file_name("smart_keys_crash.log"));
    if let Err(why) = app::run(options) {
        app::complain(&format!("SmartKeys не запустился: {why}"));
        std::process::exit(1);
    }
}
