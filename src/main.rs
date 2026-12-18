#![windows_subsystem = "windows"]

mod win_app;

use std::env;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut dict_dir: Option<PathBuf> = None;
    let mut no_mutex = false;
    let mut no_tray = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" if i + 1 < args.len() => {
                config_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--dicts" if i + 1 < args.len() => {
                dict_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--no-mutex" => {
                no_mutex = true;
                i += 1;
            }
            "--no-tray" => {
                no_tray = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    let base = exe_dir();
    let cfg = config_path.unwrap_or_else(|| base.join("config.json"));
    let dicts = dict_dir.unwrap_or_else(|| base.join("dictionaries"));

    let mutex = if !no_mutex {
        unsafe {
            let h = CreateMutexW(null(), 1, to_wide("Local\\SmartKeys_SingleInstance_v1").as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if !h.is_null() {
                    CloseHandle(h);
                }
                return;
            }
            Some(h)
        }
    } else {
        None
    };

    let _ = win_app::run(cfg, dicts, !no_tray);

    if let Some(h) = mutex {
        if !h.is_null() {
            unsafe { CloseHandle(h) };
        }
    }
}
