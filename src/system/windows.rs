use std::ffi::OsStr;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{pretty_name, App, Icon, Paths};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "SmartKeys";
/// С этим ключом программа запускается молча, без окна настроек.
pub const HIDDEN_ARG: &str = "--hidden";
const ICON_SIZE: u32 = 48;

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn own_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Программа переносная: всё лежит рядом с ней.
pub fn paths() -> Paths {
    let base = own_dir();
    Paths { config: base.join("config.json"), dicts: base.join("dictionaries") }
}

// ── Запуск при входе в систему ──────────────────────────────────────────────

fn read_text_value(root: HKEY, key: &str, value: Option<&str>) -> Option<String> {
    let (key, value) = (to_wide(key), value.map(to_wide));
    let mut buf = [0u16; 1024];
    let mut bytes = size_of::<[u16; 1024]>() as u32;
    let ok = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            value.as_ref().map_or(null(), |v| v.as_ptr()),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let len = (bytes as usize / 2).saturating_sub(1).min(buf.len());
    (ok == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..len]))
}

/// Записана ли в автозапуске именно эта копия программы.
pub fn autostart() -> Option<bool> {
    let own = std::env::current_exe().ok()?.with_file_name("smart_keys.exe");
    let entry = read_text_value(HKEY_CURRENT_USER, RUN_KEY, Some(RUN_VALUE)).unwrap_or_default();
    Some(entry.to_lowercase().contains(&own.to_string_lossy().to_lowercase()))
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let own = std::env::current_exe()?.with_file_name("smart_keys.exe");
    let mut key: HKEY = null_mut();
    unsafe {
        let code = RegCreateKeyW(HKEY_CURRENT_USER, to_wide(RUN_KEY).as_ptr(), &mut key);
        if code != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let name = to_wide(RUN_VALUE);
        let code = if on {
            let line = to_wide(&format!("\"{}\" {HIDDEN_ARG}", own.display()));
            RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, line.as_ptr().cast(), 2 * line.len() as u32)
        } else {
            RegDeleteValueW(key, name.as_ptr())
        };
        RegCloseKey(key);
        // Выключить и без того выключенное — не ошибка.
        if code != ERROR_SUCCESS && (on || autostart() == Some(true)) {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
    }
    Ok(())
}

/// Дописывает к старой записи автозапуска ключ, с которым окно настроек не открывается.
pub fn renew_autostart() {
    let entry = read_text_value(HKEY_CURRENT_USER, RUN_KEY, Some(RUN_VALUE)).unwrap_or_default();
    if autostart() == Some(true) && !entry.contains(HIDDEN_ARG) {
        let _ = set_autostart(true);
    }
}

// ── Окна и программы ────────────────────────────────────────────────────────

fn process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(process);
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..size as usize])))
    }
}

fn id_of(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).filter(|n| !n.is_empty())
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

unsafe extern "system" fn find_foreign_child(hwnd: HWND, found: LPARAM) -> i32 {
    let found = &mut *(found as *mut (u32, u32));
    let pid = window_pid(hwnd);
    if pid != 0 && pid != found.0 {
        found.1 = pid;
        return 0;
    }
    1
}

/// Файл программы, которой принадлежит окно.
pub fn window_app(hwnd: HWND) -> Option<(String, PathBuf)> {
    let pid = window_pid(hwnd);
    let mut path = process_path(pid)?;
    if id_of(&path)? == "applicationframehost.exe" {
        // Окна программ из Магазина держит общий процесс, сама программа — внутри.
        let mut found = (pid, 0u32);
        unsafe { EnumChildWindows(hwnd, Some(find_foreign_child), &mut found as *mut _ as LPARAM) };
        path = process_path(found.1).unwrap_or(path);
    }
    Some((id_of(&path)?, path))
}

/// Служебные окна системы и мы сами.
fn is_background(id: &str) -> bool {
    matches!(
        id,
        "smart_keys.exe" | "smart_keys_settings.exe" | "applicationframehost.exe"
            | "shellexperiencehost.exe" | "startmenuexperiencehost.exe" | "searchhost.exe"
            | "searchapp.exe" | "textinputhost.exe" | "lockapp.exe"
    )
}

unsafe extern "system" fn collect_window(hwnd: HWND, list: LPARAM) -> i32 {
    let list = &mut *(list as *mut Vec<(String, PathBuf)>);
    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let owned = !GetWindow(hwnd, GW_OWNER).is_null();
    let on_taskbar = style & WS_EX_APPWINDOW != 0 || (!owned && style & WS_EX_TOOLWINDOW == 0);
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&mut cloaked as *mut u32).cast(), 4);
    if IsWindowVisible(hwnd) != 0 && on_taskbar && cloaked == 0 && GetWindowTextLengthW(hwnd) > 0 {
        if let Some((id, path)) = window_app(hwnd) {
            if !is_background(&id) && !list.iter().any(|(known, _)| *known == id) {
                list.push((id, path));
            }
        }
    }
    1
}

pub fn running_apps() -> Vec<App> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    unsafe { EnumWindows(Some(collect_window), &mut found as *mut _ as LPARAM) };
    found.into_iter().map(|(id, path)| describe(id, &path)).collect()
}

fn describe(id: String, path: &Path) -> App {
    let mut own = file_description(path);
    if id == "explorer.exe" {
        own = Some("Проводник".into());
    }
    App { name: pretty_name(&id, own), icon: file_icon(path), id }
}

/// Программа, которая установлена, но сейчас не запущена.
pub fn installed_app(id: &str) -> Option<App> {
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{id}");
    let path = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| read_text_value(root, &key, None))
        .map(|p| PathBuf::from(p.trim_matches('"')))
        .or_else(|| {
            let system = std::env::var_os("SystemRoot")?;
            let tail = if id == "powershell.exe" { r"System32\WindowsPowerShell\v1.0" } else { "System32" };
            Some(Path::new(&system).join(tail).join(id))
        })
        .filter(|p| p.is_file())?;
    Some(describe(id.to_string(), &path))
}

pub fn app_from_file(path: &Path) -> Option<App> {
    Some(describe(id_of(path)?, path))
}

pub fn choose_app_file() -> Option<PathBuf> {
    let filter: Vec<u16> = "Программы (*.exe)\0*.exe\0\0".encode_utf16().collect();
    let title = to_wide("Какую программу добавить?");
    let mut file = [0u16; 1024];
    let mut ask: OPENFILENAMEW = unsafe { zeroed() };
    ask.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ask.hwndOwner = unsafe { GetActiveWindow() };
    ask.lpstrFilter = filter.as_ptr();
    ask.lpstrFile = file.as_mut_ptr();
    ask.nMaxFile = file.len() as u32;
    ask.lpstrTitle = title.as_ptr();
    ask.Flags = OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;
    let ok = unsafe { GetOpenFileNameW(&mut ask) } != 0;
    let len = file.iter().position(|c| *c == 0).unwrap_or(0);
    (ok && len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&file[..len])))
}

/// Как программа называет себя в свойствах файла.
fn file_description(path: &Path) -> Option<String> {
    let name = to_wide(&path.to_string_lossy());
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        let mut info = vec![0u8; size as usize];
        if GetFileVersionInfoW(name.as_ptr(), 0, size, info.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let ask = |what: &str| {
            let (mut at, mut len) = (null_mut(), 0u32);
            let ok = VerQueryValueW(info.as_ptr().cast(), to_wide(what).as_ptr(), &mut at, &mut len);
            (ok != 0 && len > 0 && !at.is_null()).then_some((at as *const u16, len as usize))
        };
        let (lang, _) = ask(r"\VarFileInfo\Translation")?;
        let (language, codepage) = (lang.read_unaligned(), lang.add(1).read_unaligned());
        let (text, len) = ask(&format!(r"\StringFileInfo\{language:04x}{codepage:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        Some(text.trim_end_matches('\0').trim().to_string())
    }
}

fn file_icon(path: &Path) -> Option<Icon> {
    // Имя файла здесь всегда занимает ровно MAX_PATH знаков.
    let mut name = [0u16; 260];
    let wide = to_wide(&path.to_string_lossy());
    name.get_mut(..wide.len())?.copy_from_slice(&wide);
    unsafe {
        let (mut icon, mut id): (HICON, u32) = (null_mut(), 0);
        let size = ICON_SIZE as i32;
        let n = PrivateExtractIconsW(name.as_ptr(), 0, size, size, &mut icon, &mut id, 1, 0);
        if n == 0 || n == u32::MAX || icon.is_null() {
            return None;
        }
        let pixels = icon_pixels(icon);
        DestroyIcon(icon);
        pixels
    }
}

unsafe fn icon_pixels(icon: HICON) -> Option<Icon> {
    let mut info: ICONINFO = zeroed();
    if GetIconInfo(icon, &mut info) == 0 {
        return None;
    }
    let read = |bitmap| {
        let mut head: BITMAPINFO = zeroed();
        head.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        head.bmiHeader.biWidth = ICON_SIZE as i32;
        head.bmiHeader.biHeight = -(ICON_SIZE as i32); // сверху вниз
        head.bmiHeader.biPlanes = 1;
        head.bmiHeader.biBitCount = 32;
        head.bmiHeader.biCompression = BI_RGB;
        let mut out = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
        let dc = GetDC(null_mut());
        let lines = GetDIBits(dc, bitmap, 0, ICON_SIZE, out.as_mut_ptr().cast(), &mut head, DIB_RGB_COLORS);
        ReleaseDC(null_mut(), dc);
        (lines == ICON_SIZE as i32).then_some(out)
    };
    let color = if info.hbmColor.is_null() { None } else { read(info.hbmColor) };
    let mask = read(info.hbmMask);
    DeleteObject(info.hbmColor);
    DeleteObject(info.hbmMask);
    let mut rgba = color?;
    // У старых иконок прозрачность лежит отдельно, в маске.
    let no_alpha = rgba.chunks(4).all(|p| p[3] == 0);
    for (i, p) in rgba.chunks_mut(4).enumerate() {
        p.swap(0, 2);
        if no_alpha {
            p[3] = if mask.as_ref().is_some_and(|m| m[i * 4] != 0) { 0 } else { 255 };
        }
    }
    Some(Icon { size: ICON_SIZE, rgba })
}

// ── Отдать системе ──────────────────────────────────────────────────────────

fn shell(verb: &str, file: &str, args: &str) -> bool {
    let (verb, file, args) = (to_wide(verb), to_wide(file), to_wide(args));
    let code = unsafe {
        ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), null(), SW_SHOWNORMAL)
    };
    code as isize > 32
}

pub fn open_link(link: &str) -> bool {
    link.starts_with("https://") && shell("open", link, "")
}

pub fn show_in_folder(file: &Path) -> bool {
    shell("open", "explorer.exe", &format!("/select,\"{}\"", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_programs_are_described() {
        let cmd = installed_app("cmd.exe").expect("cmd.exe есть в любой Windows");
        assert_eq!((cmd.id.as_str(), cmd.name.as_str()), ("cmd.exe", "Командная строка"));
        let icon = cmd.icon.expect("и у неё есть иконка");
        assert_eq!(icon.rgba.len(), (icon.size * icon.size * 4) as usize);
        assert!(icon.rgba.chunks(4).any(|p| p[3] == 255) && icon.rgba.chunks(4).any(|p| p[3] == 0));
        assert_eq!(installed_app("нет такой программы.exe"), None);
    }

    #[test]
    fn unknown_program_names_itself() {
        let path = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\notepad.exe");
        let pad = app_from_file(&path).unwrap();
        assert_eq!(pad.id, "notepad.exe");
        assert!(!pad.name.is_empty() && !pad.name.ends_with(".exe"), "{}", pad.name);
    }

    #[test]
    fn only_web_links_are_opened() {
        assert!(!open_link("calc.exe"));
        assert!(!open_link("file:///C:/Windows/System32/calc.exe"));
    }
}
