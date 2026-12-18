//! Нативное Win32-приложение: скрытое окно + WH_KEYBOARD_LL + системный трей (Shell_NotifyIconW).
use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardState, RegisterHotKey, SendInput,
    ToUnicodeEx, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_BACK, VK_CAPITAL, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_PACKET, VK_RETURN, VK_RWIN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE,
    NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, PostMessageW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, SetWindowsHookExW, TrackPopupMenu, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, HICON, ICONINFO, KBDLLHOOKSTRUCT, MB_ICONEXCLAMATION, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SW_SHOWNORMAL, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, WH_KEYBOARD_LL, WM_APP, WM_COMMAND, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN,
    WM_KEYUP, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW,
};

use smart_keys::config::{load_config, save_config};
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::{Action, TypingEngine};

const SMARTKEYS_EXTRA: usize = 0x534B_4559; // 'SKEY'
const WM_TRAY: u32 = WM_APP + 1;
const WM_DO_WORK: u32 = WM_APP + 2;
const TRAY_UID: u32 = 1;
const HOTKEY_PAUSE_ID: i32 = 100;

const ID_TOGGLE_ENABLED: usize = 1001;
const ID_TOGGLE_AUTOCORRECT: usize = 1002;
const ID_TOGGLE_LAYOUT: usize = 1003;
const ID_TOGGLE_SECRET: usize = 1004;
const ID_TOGGLE_SOUND: usize = 1005;
const ID_TOGGLE_FULLSCREEN: usize = 1009;
const ID_EXCLUDE_LAST_APP: usize = 1010;
const ID_OPEN_CONFIG: usize = 1006;
const ID_RELOAD_CONFIG: usize = 1007;
const ID_EXIT: usize = 1008;

const NAV_VKS: &[u32] = &[
    0x1B, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E,
];

enum DeferredJob {
    WarnSecret(&'static str),
    SaveConfig,
}

struct AppState {
    engine: TypingEngine,
    config_path: PathBuf,
    hwnd: HWND,
    hook: HHOOK,
    icon_on: HICON,
    icon_off: HICON,
    last_hwnd: isize,
    last_app_proc: Option<String>,
    last_vk: u32,
    same_vk_count: u32,
    last_fs_check_ms: u64,
    cached_fullscreen: bool,
    jobs: Vec<DeferredJob>,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn copy_wide_into(dst: &mut [u16], s: &str) {
    dst.fill(0);
    for (i, ch) in OsStr::new(s).encode_wide().take(dst.len().saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

/// Программно создаёт 32×32 ARGB-иконку клавиатуры (зелёная = активна, серая = пауза).
unsafe fn create_keyboard_icon(r: u8, g: u8, b: u8) -> HICON {
    let size = 32i32;
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits_ptr: *mut std::ffi::c_void = null_mut();
    let hbm_color = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits_ptr, null_mut(), 0);
    if !bits_ptr.is_null() {
        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize);
        pixels.fill(0);
        let bg = (0xFFu32 << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        let border = 0xFFFF_FFFFu32;
        let key = 0xFFFF_FFFFu32;
        for y in 6..26 {
            for x in 2..30 {
                // Скругление углов
                let corner = (x <= 3 || x >= 28) && (y <= 7 || y >= 24);
                if corner {
                    continue;
                }
                let is_edge = x == 2 || x == 29 || y == 6 || y == 25;
                let mut col = if is_edge { border } else { bg };
                // 4 «клавиши» сверху и «пробел» снизу
                if (10..=14).contains(&y)
                    && ((6..=9).contains(&x)
                        || (12..=15).contains(&x)
                        || (18..=21).contains(&x)
                        || (24..=25).contains(&x))
                {
                    col = key;
                }
                if (18..=21).contains(&y) && (8..=23).contains(&x) {
                    col = key;
                }
                pixels[(y * size + x) as usize] = col;
            }
        }
    }
    let hbm_mask = CreateBitmap(size, size, 1, 1, null());
    let mut ii: ICONINFO = zeroed();
    ii.fIcon = 1;
    ii.hbmMask = hbm_mask;
    ii.hbmColor = hbm_color;
    let hicon = CreateIconIndirect(&ii);
    DeleteObject(hbm_color);
    DeleteObject(hbm_mask);
    hicon
}

unsafe fn update_tray(st: &AppState, balloon: Option<&str>, add: bool) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = st.hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = if st.engine.config.enabled { st.icon_on } else { st.icon_off };
    let tip = if st.engine.config.enabled {
        "SmartKeys — активен (Ctrl+Shift+P пауза)"
    } else {
        "SmartKeys — на паузе (Ctrl+Shift+P вкл)"
    };
    copy_wide_into(&mut nid.szTip, tip);
    if let Some(msg) = balloon {
        nid.uFlags |= NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 4000 };
        copy_wide_into(&mut nid.szInfoTitle, "SmartKeys — внимание");
        copy_wide_into(&mut nid.szInfo, msg);
    }
    Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
}

unsafe fn remove_tray(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn get_active_process_name(hwnd: HWND) -> Option<String> {
    if hwnd.is_null() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 {
        return None;
    }
    let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if hproc.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(hproc, 0, buf.as_mut_ptr(), &mut size);
    CloseHandle(hproc);
    if ok == 0 || size == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    full.rsplit('\\').next().map(|s| s.to_lowercase())
}

unsafe fn vk_to_char(vk: u32, scan: u32, hwnd: HWND) -> Option<char> {
    if vk == VK_PACKET as u32 {
        return char::from_u32(scan);
    }
    if vk == VK_RETURN as u32 {
        return Some('\n');
    }
    if vk == VK_TAB as u32 {
        return Some('\t');
    }
    let mut state = [0u8; 256];
    GetKeyboardState(state.as_mut_ptr());
    if (GetAsyncKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0 {
        state[VK_SHIFT as usize] = 0x80;
    }
    if (GetKeyState(VK_CAPITAL as i32) as u16) & 0x0001 != 0 {
        state[VK_CAPITAL as usize] = 0x01;
    }
    let tid = if hwnd.is_null() {
        0
    } else {
        GetWindowThreadProcessId(hwnd, null_mut())
    };
    let hkl = GetKeyboardLayout(tid);
    let mut out = [0u16; 8];
    let rc = ToUnicodeEx(vk, scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 0, hkl);
    if rc > 0 {
        let n = (rc as usize).min(out.len());
        let s = String::from_utf16_lossy(&out[..n]);
        s.chars().next()
    } else {
        None
    }
}

unsafe fn send_replacement(backspaces: usize, text: &str) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity((backspaces + text.chars().count()) * 2);
    for _ in 0..backspaces {
        for flags in [0u32, KEYEVENTF_KEYUP] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_BACK,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: SMARTKEYS_EXTRA,
                    },
                },
            });
        }
    }
    for ch in text.chars() {
        if ch == '\n' {
            for flags in [0u32, KEYEVENTF_KEYUP] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_RETURN,
                            wScan: 0,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: SMARTKEYS_EXTRA,
                        },
                    },
                });
            }
            continue;
        }
        let mut buf = [0u16; 2];
        for &unit in ch.encode_utf16(&mut buf).iter() {
            for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: unit,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: SMARTKEYS_EXTRA,
                        },
                    },
                });
            }
        }
    }
    if !inputs.is_empty() {
        SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

unsafe fn mod_pressed() -> bool {
    for vk in [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN] {
        if (GetAsyncKeyState(vk as i32) as u16) & 0x8000 != 0 {
            return true;
        }
    }
    false
}

unsafe fn is_fullscreen_game_cached(st: &mut AppState) -> bool {
    if !st.engine.config.auto_pause_fullscreen {
        st.cached_fullscreen = false;
        return false;
    }
    let now = GetTickCount64();
    if now.saturating_sub(st.last_fs_check_ms) < 500 {
        return st.cached_fullscreen;
    }
    st.last_fs_check_ms = now;
    let mut state: i32 = 0;
    let hr = SHQueryUserNotificationState(&mut state);
    st.cached_fullscreen = hr == 0
        && (state == QUNS_RUNNING_D3D_FULL_SCREEN
            || state == QUNS_BUSY
            || state == QUNS_PRESENTATION_MODE);
    st.cached_fullscreen
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Ключ отпущен — сбрасываем счётчик повторов, иначе обычный набор «аааа» или «1111»
    // ошибочно считался бы автоповтором зажатой клавиши.
    if code >= 0 && (wparam as u32 == WM_KEYUP || wparam as u32 == WM_SYSKEYUP) {
        let info = &*(lparam as *const KBDLLHOOKSTRUCT);
        if info.dwExtraInfo != SMARTKEYS_EXTRA {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    if info.vkCode == st.last_vk {
                        st.last_vk = 0;
                        st.same_vk_count = 0;
                    }
                }
            });
        }
        return CallNextHookEx(null_mut(), code, wparam, lparam);
    }
    if code >= 0 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
        let info = &*(lparam as *const KBDLLHOOKSTRUCT);
        if info.dwExtraInfo == SMARTKEYS_EXTRA {
            return CallNextHookEx(null_mut(), code, wparam, lparam);
        }

        let suppress = STATE.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return false;
            };

            let hwnd = GetForegroundWindow();
            let hwnd_val = hwnd as isize;
            if hwnd_val != st.last_hwnd {
                st.last_hwnd = hwnd_val;
                st.engine.on_window_change();
            }

            if info.vkCode != VK_PACKET as u32 && mod_pressed() {
                st.engine.on_navigation();
                return false;
            }

            if NAV_VKS.contains(&info.vkCode) {
                st.engine.on_navigation();
                return false;
            }

            if is_fullscreen_game_cached(st) {
                st.engine.reset_buffer();
                return false;
            }

            // Игнорируем длинное зажатие одной клавиши (напр. W в игре в окне: wwwwwww)
            if info.vkCode != VK_PACKET as u32 && info.vkCode != VK_BACK as u32 {
                if info.vkCode == st.last_vk {
                    st.same_vk_count = st.same_vk_count.saturating_add(1);
                    if st.same_vk_count >= 4 {
                        st.engine.reset_buffer();
                        return false;
                    }
                } else {
                    st.last_vk = info.vkCode;
                    st.same_vk_count = 1;
                }
            } else {
                st.last_vk = 0;
                st.same_vk_count = 0;
            }

            let proc_name = get_active_process_name(hwnd);
            if let Some(ref p) = proc_name {
                if p != "explorer.exe" && p != "shellexperiencehost.exe" && p != "smart_keys.exe" {
                    st.last_app_proc = Some(p.clone());
                }
            }
            let action = if info.vkCode == VK_BACK as u32 {
                st.engine.on_backspace(proc_name.as_deref())
            } else if let Some(ch) = vk_to_char(info.vkCode, info.scanCode, hwnd) {
                st.engine.on_char(ch, proc_name.as_deref())
            } else {
                Action::None
            };

            let mut need_post = false;
            if st.engine.config_dirty {
                st.engine.config_dirty = false;
                st.jobs.push(DeferredJob::SaveConfig);
                need_post = true;
            }

            let suppress = match action {
                Action::None => false,
                Action::WarnSecret(label) => {
                    st.jobs.push(DeferredJob::WarnSecret(label));
                    need_post = true;
                    false
                }
                Action::Replace {
                    backspaces,
                    insert_text,
                    ..
                } => {
                    // SendInput вызываем синхронно до return 1, чтобы следующая быстрая клавиша
                    // (при слепой печати) не вклинилась внутрь заменяемого слова.
                    send_replacement(backspaces, &insert_text);
                    true
                }
            };

            if need_post {
                PostMessageW(st.hwnd, WM_DO_WORK, 0, 0);
            }
            suppress
        });

        if suppress {
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

unsafe fn show_context_menu(st: &AppState) {
    let menu = CreatePopupMenu();
    let cfg = &st.engine.config;
    let s = &st.engine.stats;
    let flag = |b: bool| MF_STRING | if b { MF_CHECKED } else { MF_UNCHECKED };

    AppendMenuW(menu, flag(cfg.enabled), ID_TOGGLE_ENABLED, to_wide("Включено  (Ctrl+Shift+P)").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, flag(cfg.autocorrect), ID_TOGGLE_AUTOCORRECT, to_wide("Автокоррекция RU/EN").as_ptr());
    AppendMenuW(menu, flag(cfg.layout_switch), ID_TOGGLE_LAYOUT, to_wide("Автопереключение раскладки").as_ptr());
    AppendMenuW(menu, flag(cfg.secret_guard), ID_TOGGLE_SECRET, to_wide("Защита от утечки ключей (только предупреждение)").as_ptr());
    AppendMenuW(menu, flag(cfg.sound_on_secret), ID_TOGGLE_SOUND, to_wide("Звук при секрете").as_ptr());
    AppendMenuW(menu, flag(cfg.auto_pause_fullscreen), ID_TOGGLE_FULLSCREEN, to_wide("Автопауза в играх (полный экран / презентация)").as_ptr());
    if let Some(ref last_p) = st.last_app_proc {
        if !st.engine.is_excluded(Some(last_p)) {
            let lbl = format!("Добавить в исключения: {last_p}");
            AppendMenuW(menu, MF_STRING, ID_EXCLUDE_LAST_APP, to_wide(&lbl).as_ptr());
        }
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    let stat_txt = format!(
        "Опечаток: {} | Раскладка: {} | Откатов: {} | Белый сп.: {}",
        s.typos_fixed, s.layouts_fixed, s.reverts, cfg.user_words.len()
    );
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&stat_txt).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_OPEN_CONFIG, to_wide("Открыть config.json").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_RELOAD_CONFIG, to_wide("Перечитать config.json").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_EXIT, to_wide("Выход").as_ptr());

    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(st.hwnd);
    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, st.hwnd, null());
    DestroyMenu(menu);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_DO_WORK => {
            let drained: Vec<DeferredJob> = STATE.with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map(|st| std::mem::take(&mut st.jobs))
                    .unwrap_or_default()
            });
            let mut need_save = false;
            for job in drained {
                match job {
                    DeferredJob::WarnSecret(label) => {
                        STATE.with(|c| {
                            if let Some(st) = c.borrow().as_ref() {
                                if st.engine.config.sound_on_secret {
                                    MessageBeep(MB_ICONEXCLAMATION);
                                }
                                let msg = format!("Похоже, вы вводите секрет: {label}");
                                update_tray(st, Some(&msg), false);
                            }
                        });
                    }
                    DeferredJob::SaveConfig => need_save = true,
                }
            }
            if need_save {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        let _ = save_config(&st.engine.config, &st.config_path);
                    }
                });
            }
            0
        }
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        show_context_menu(st);
                    }
                });
            } else if ev == WM_LBUTTONDBLCLK {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.engine.config.enabled = !st.engine.config.enabled;
                        let _ = save_config(&st.engine.config, &st.config_path);
                        update_tray(st, None, false);
                    }
                });
            }
            0
        }
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_PAUSE_ID {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.engine.config.enabled = !st.engine.config.enabled;
                        let _ = save_config(&st.engine.config, &st.config_path);
                        update_tray(st, None, false);
                    }
                });
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            if id == ID_EXIT {
                DestroyWindow(hwnd);
                return 0;
            }
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    match id {
                        ID_TOGGLE_ENABLED => st.engine.config.enabled = !st.engine.config.enabled,
                        ID_TOGGLE_AUTOCORRECT => st.engine.config.autocorrect = !st.engine.config.autocorrect,
                        ID_TOGGLE_LAYOUT => st.engine.config.layout_switch = !st.engine.config.layout_switch,
                        ID_TOGGLE_SECRET => st.engine.config.secret_guard = !st.engine.config.secret_guard,
                        ID_TOGGLE_SOUND => st.engine.config.sound_on_secret = !st.engine.config.sound_on_secret,
                        ID_TOGGLE_FULLSCREEN => {
                            st.engine.config.auto_pause_fullscreen = !st.engine.config.auto_pause_fullscreen;
                        }
                        ID_EXCLUDE_LAST_APP => {
                            if let Some(p) = st.last_app_proc.clone() {
                                if !st.engine.is_excluded(Some(&p)) {
                                    st.engine.config.excluded_processes.push(p);
                                }
                            }
                        }
                        ID_OPEN_CONFIG => {
                            let _ = save_config(&st.engine.config, &st.config_path);
                            ShellExecuteW(
                                null_mut(),
                                to_wide("open").as_ptr(),
                                to_wide(&st.config_path.to_string_lossy()).as_ptr(),
                                null(),
                                null(),
                                SW_SHOWNORMAL,
                            );
                            return;
                        }
                        ID_RELOAD_CONFIG => {
                            st.engine.config = load_config(&st.config_path);
                        }
                        _ => return,
                    }
                    let _ = save_config(&st.engine.config, &st.config_path);
                    update_tray(st, None, false);
                }
            });
            0
        }
        WM_DESTROY => {
            UnregisterHotKey(hwnd, HOTKEY_PAUSE_ID);
            remove_tray(hwnd);
            STATE.with(|c| {
                if let Some(mut st) = c.borrow_mut().take() {
                    if !st.hook.is_null() {
                        UnhookWindowsHookEx(st.hook);
                        st.hook = null_mut();
                    }
                    DestroyIcon(st.icon_on);
                    DestroyIcon(st.icon_off);
                }
            });
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn run(config_path: PathBuf, dict_dir: PathBuf, register_tray: bool) -> Result<(), String> {
    let cfg = load_config(&config_path);
    let corrector = SmartCorrector::load_default(&dict_dir);
    let engine = TypingEngine::new(corrector, cfg);

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(null());
        let cls_name = to_wide("SmartKeysHiddenWindowClass");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinst;
        wc.lpszClassName = cls_name.as_ptr();
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            to_wide("SmartKeys").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return Err(format!("CreateWindowExW failed: {}", GetLastError()));
        }

        let icon_on = create_keyboard_icon(0x16, 0xA3, 0x4A);
        let icon_off = create_keyboard_icon(0x64, 0x74, 0x8B);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hinst, 0);
        if hook.is_null() {
            DestroyWindow(hwnd);
            return Err(format!("SetWindowsHookExW failed: {}", GetLastError()));
        }

        // Ctrl+Shift+P — быстрая пауза/возобновление
        RegisterHotKey(hwnd, HOTKEY_PAUSE_ID, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, b'P' as u32);

        STATE.with(|c| {
            let st = AppState {
                engine,
                config_path,
                hwnd,
                hook,
                icon_on,
                icon_off,
                last_hwnd: 0,
                last_app_proc: None,
                last_vk: 0,
                same_vk_count: 0,
                last_fs_check_ms: 0,
                cached_fullscreen: false,
                jobs: Vec::new(),
            };
            if register_tray {
                update_tray(&st, None, true);
            }
            *c.borrow_mut() = Some(st);
        });

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
