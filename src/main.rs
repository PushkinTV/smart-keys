#![windows_subsystem = "windows"]

mod win_app;

use std::env;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

use win_app::{run, to_wide, Options};

fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn main() {
    let base = exe_dir();
    let mut options = Options {
        config: base.join("config.json"),
        dicts: base.join("dictionaries"),
        tray: true,
        accept_injected: false,
    };
    let mut single = true;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => options.config = args.next().map_or(options.config, PathBuf::from),
            "--dicts" => options.dicts = args.next().map_or(options.dicts, PathBuf::from),
            "--no-mutex" => single = false,
            "--no-tray" => options.tray = false,
            "--accept-injected" => options.accept_injected = true,
            _ => {}
        }
    }

    // Имя прежнее: новая версия не запустится рядом со старой.
    let mutex = if single {
        unsafe {
            let handle = CreateMutexW(null(), 1, to_wide("Local\\SmartKeys_SingleInstance_v1").as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return;
            }
            handle
        }
    } else {
        null_mut()
    };

    if let Err(why) = run(options) {
        let text = to_wide(&format!("SmartKeys не запустился: {why}"));
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), to_wide("SmartKeys").as_ptr(), MB_OK | MB_ICONWARNING) };
    }
    if !mutex.is_null() {
        unsafe { CloseHandle(mutex) };
    }
}
