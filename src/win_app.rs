//! Оконная часть: перехват клавиатуры, иконка в трее, горячая клавиша паузы.
//!
//! Главное правило этого файла: пока занята `STATE`, нельзя звать функции Windows,
//! которые сами принимают сообщения, — меню, уведомления трея, запуск программ,
//! `SendInput`. Внутри них Windows снова зовёт наш перехватчик, а взять занятую
//! `STATE` он не может. Так падала версия 1.0: открытое меню и любая клавиша.
//! Поэтому данные берём коротким `with_state`, а действуем уже снаружи.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, Shell_NotifyIconW, NIF_ICON, NIF_INFO,
    NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    NOTIFYICONDATAW_0, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use smart_keys::config::{load_config, read_config, save_config, AppMode};
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::{Action, TypingEngine, SETTINGS_WINDOW};
use smart_keys::icon;
use smart_keys::keyboard_geo::Lang;
use smart_keys::panel::{self, Command, Effects, Extras};
use smart_keys::panel_link::{panel_program, FromPanel, PanelLink};
use smart_keys::system::{self, to_wide};

use crate::Options;

/// Наши нажатия помечены: старшая половина метки говорит, чьи они, младшая — номер.
const TAG_MASK: usize = !0 << 32;
/// Замена, которую печатает программа.
const OWN: usize = 0x534B_4559 << 32;
/// Клавиша человека, придержанная до конца замены и возвращённая в очередь.
const HELD: usize = 0x534B_4548 << 32;
const WM_TRAY: u32 = WM_APP + 1;
const WM_JOBS: u32 = WM_APP + 2;
const WM_PUMP: u32 = WM_APP + 3;
/// Окно настроек что-то прислало.
const WM_PANEL: u32 = WM_APP + 4;
/// Программу запустили ещё раз: показать окно настроек.
const WM_SHOW_PANEL: u32 = WM_APP + 5;
const WINDOW_CLASS: &str = "SmartKeysHiddenWindowClass";
const TRAY_UID: u32 = 1;
const PAUSE_HOTKEY_ID: i32 = 100;
const HOUSEKEEPING_TIMER: usize = 1;
const STEP_TIMER: usize = 2;
const PAUSE_TIMER: usize = 3;

const HOUSEKEEPING_MS: u32 = 10_000;
/// Пауза между текстом, стиранием и Enter в терминалах и редакторах.
const STEP_MS: u32 = 25;
/// Если отправленное не дошло за это время, оно уже не дойдёт.
const LOST_MS: u64 = 300;
/// Windows ждёт ответа перехватчика 300 мс, потом пропускает клавишу сама. Опоздали
/// с решением — слово лучше не трогать, иначе клавиша сработает дважды.
const LATE_MS: u64 = 200;
/// Windows молча снимает перехватчик, если тот хоть раз замешкался под нагрузкой.
const HOOK_REFRESH_MS: u64 = 60_000;
/// После такой паузы за мышью больше не следим, а строку забываем.
const MOUSE_IDLE_MS: u64 = 60_000;

const ID_PANEL: usize = 1000;
const ID_ENABLED: usize = 1001;
const ID_AUTOCORRECT: usize = 1002;
const ID_LAYOUT: usize = 1003;
const ID_PAUSE_HOUR: usize = 1004;
const ID_EXIT: usize = 1010;
const ID_APP_FULL: usize = 1021;
const ID_APP_PROSE: usize = 1022;
const ID_APP_OFF: usize = 1023;

enum Job {
    WarnSecret(&'static str),
    SaveConfig,
    /// Показать новое исправление в окне настроек.
    TellPanel,
}

struct AppState {
    engine: TypingEngine,
    config_path: PathBuf,
    /// Когда файл настроек записали в последний раз — мы или человек.
    config_time: Option<SystemTime>,
    hwnd: HWND,
    hook: HHOOK,
    icon_on: HICON,
    icon_off: HICON,
    tray: bool,
    tray_shown: bool,
    accept_injected: bool,
    /// Что сейчас открыто и какая это программа.
    foreground: isize,
    process: Option<String>,
    /// Последняя программа, где печатали, — для меню.
    last_app: Option<String>,
    held_vk: u32,
    held_count: u32,
    last_key_ms: u64,
    hook_set_ms: u64,
    fullscreen: bool,
    fullscreen_checked_ms: u64,
    watching_mouse: bool,
    /// Горячая клавиша, которую удалось занять; пусто — не удалось.
    hotkey: String,
    /// Когда кончится временная пауза.
    pause_until_ms: u64,
    panel: Option<PanelLink>,
    panel_pid: u32,
    /// Окно открылось и что-то сказало.
    panel_spoke: bool,
    jobs: Vec<Job>,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    /// Нажатие пришло, пока `STATE` была занята: строка на экране уже другая.
    static MISSED_KEY: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static OUTBOX: RefCell<Outbox> = RefCell::new(Outbox::default());
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// Что прислало окно настроек. Кладёт сюда другой поток, разбираем в своём.
static FROM_PANEL: Mutex<Vec<FromPanel>> = Mutex::new(Vec::new());

/// Очередь на отправку: замена и нажатия, сделанные, пока она печатается.
///
/// `SendInput` не мгновенна и не цельна. Каждое событие проходит через перехватчики
/// всех программ, и тем временем Windows может позвать нас с новым нажатием: оно
/// вклинилось бы в середину замены. А если печатать прямо из перехватчика, на
/// загруженном компьютере он не успеет ответить вовремя, и съеденная клавиша всё равно
/// попадёт в окно. Поэтому перехватчик только решает и складывает сюда, а отправляет
/// `pump` из обычного цикла сообщений.
#[derive(Default)]
struct Outbox {
    queue: VecDeque<Item>,
    /// Прямо сейчас работает `SendInput`.
    sending: bool,
    /// Замена идёт в терминал или редактор: нажатия разного рода разделять паузой.
    in_steps: bool,
    /// Что и когда ушло последним, и наше ли это.
    last: Kind,
    last_ms: u64,
    last_is_own: bool,
    /// Номера последних событий: отправленного и прошедшего через перехватчик.
    sent: u32,
    passed: u32,
    progress_ms: u64,
    /// Отправленное не дошло до перехватчика. Пока снова не начнёт доходить, не ждём
    /// его: лучше спутать порядок, чем потерять клавиши.
    lost: bool,
}

/// Программа в терминале читает всё, что накопилось, одним куском. Стирание вперемешку
/// с буквами она может разобрать неверно, а Enter сразу после текста принять за перенос
/// строки из вставки.
#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Text,
    Erase,
    Enter,
}

impl Kind {
    /// `None` — отпускание или Shift: сами по себе они ничего не вводят.
    fn of(vk: u16, release: bool) -> Option<Kind> {
        match vk {
            _ if release || is_modifier(vk) => None,
            VK_BACK => Some(Kind::Erase),
            VK_RETURN => Some(Kind::Enter),
            _ => Some(Kind::Text),
        }
    }
}

enum Item {
    /// Шаг замены и окно, в котором она началась.
    Own { inputs: Vec<INPUT>, window: isize, kind: Kind },
    /// Нажатие человека, которое ждёт своей очереди.
    Held(INPUT),
}

enum Next {
    Send(Vec<INPUT>, Option<Kind>),
    Wait,
    Idle,
}

impl Outbox {
    fn on_passed(&mut self, number: u32, now: u64) {
        if (number.wrapping_sub(self.passed) as i32) > 0 {
            self.passed = number;
        }
        self.progress_ms = now;
        self.lost = false;
    }

    /// Отправленное ещё не дошло.
    fn in_flight(&mut self, now: u64) -> bool {
        if self.sent != self.passed && now.saturating_sub(self.progress_ms) > LOST_MS {
            self.lost = true;
            self.passed = self.sent;
        }
        self.sent != self.passed && !self.lost
    }

    /// Нажатие другого рода, чем прошлое, и слишком скоро после него.
    fn too_soon(&self, kind: Option<Kind>, now: u64) -> bool {
        self.in_steps && kind.is_some_and(|k| k != self.last) && now < self.last_ms + STEP_MS as u64
    }

    fn note(&mut self, kind: Option<Kind>, own: bool, now: u64) {
        if let Some(kind) = kind {
            (self.last, self.last_ms, self.last_is_own) = (kind, now, own);
        }
    }

    /// Новое нажатие должно подождать.
    fn is_busy(&mut self, kind: Option<Kind>, now: u64) -> bool {
        self.sending
            || !self.queue.is_empty()
            || self.in_flight(now)
            || (self.last_is_own && self.too_soon(kind, now))
    }

    fn next(&mut self, now: u64, foreground: isize) -> Next {
        if self.queue.is_empty() {
            return Next::Idle;
        }
        if self.sending || self.in_flight(now) {
            return Next::Wait;
        }
        // Открылось другое окно: остаток замены предназначен не ему.
        while matches!(self.queue.front(), Some(Item::Own { window, .. }) if *window != foreground) {
            self.queue.pop_front();
        }
        let kind = match self.queue.front() {
            None => return Next::Idle,
            Some(Item::Own { kind, .. }) => Some(*kind),
            Some(Item::Held(input)) => {
                let key = unsafe { input.Anonymous.ki };
                Kind::of(key.wVk, key.dwFlags & KEYEVENTF_KEYUP != 0)
            }
        };
        if self.too_soon(kind, now) {
            return Next::Wait;
        }
        match self.queue.pop_front() {
            Some(Item::Own { inputs, .. }) => Next::Send(inputs, kind),
            Some(Item::Held(input)) => Next::Send(vec![input], kind),
            None => Next::Idle,
        }
    }
}

/// Короткий доступ к состоянию. Внутри `f` — никаких окон, меню и `SendInput`.
fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut st| st.as_mut().map(f)))
}

/// Ошибка внутри не должна ронять программу: слово останется неисправленным, и всё.
fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

fn copy_wide_into(dst: &mut [u16], s: &str) {
    dst.fill(0);
    let room = dst.len().saturating_sub(1);
    for (slot, unit) in dst[..room].iter_mut().zip(OsStr::new(s).encode_wide()) {
        *slot = unit;
    }
}

// ── Активное окно ───────────────────────────────────────────────────────────

/// Замечает смену окна: недописанное слово в другое окно не переносится.
unsafe fn refresh_foreground() -> HWND {
    let hwnd = GetForegroundWindow();
    if with_state(|st| st.foreground != hwnd as isize) == Some(true) {
        let mut name = if hwnd.is_null() { None } else { system::window_app(hwnd).map(|(id, _)| id) };
        let console = !hwnd.is_null() && is_console(hwnd);
        with_state(|st| {
            // У консольного окна Windows называет не его программу, а ту, что внутри:
            // node.exe, python.exe. Для нас это всё равно терминал.
            if console && st.engine.config.mode_of(name.as_deref()) == AppMode::Full {
                name = Some("conhost.exe".to_string());
            }
            if name.as_deref() == Some("smart_keys_settings.exe") {
                name = Some(SETTINGS_WINDOW.to_string());
            }
            st.foreground = hwnd as isize;
            st.fullscreen_checked_ms = 0;
            st.engine.on_window_change();
            if let Some(p) = &name {
                if !matches!(p.as_str(), "explorer.exe" | "shellexperiencehost.exe" | "smart_keys.exe" | SETTINGS_WINDOW) {
                    st.last_app = name.clone();
                }
            }
            st.process = name;
        });
    }
    hwnd
}

/// Элемент, в который идёт ввод, и поток, которому он принадлежит.
unsafe fn focused(hwnd: HWND) -> (HWND, u32) {
    let thread = GetWindowThreadProcessId(hwnd, null_mut());
    let mut info: GUITHREADINFO = zeroed();
    info.cbSize = size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(thread, &mut info) != 0 && !info.hwndFocus.is_null() {
        return (info.hwndFocus, GetWindowThreadProcessId(info.hwndFocus, null_mut()));
    }
    (hwnd, thread)
}

unsafe fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn is_console(hwnd: HWND) -> bool {
    class_name(hwnd) == "ConsoleWindowClass"
}

unsafe fn keyboard_layout(hwnd: HWND) -> HKL {
    let (_, mut thread) = focused(hwnd);
    // У консольного окна поток чужой, и раскладка по нему неверная; настоящую знает
    // его окно ввода.
    if is_console(hwnd) {
        let ime = ImmGetDefaultIMEWnd(hwnd);
        if !ime.is_null() {
            thread = GetWindowThreadProcessId(ime, null_mut());
        }
    }
    GetKeyboardLayout(thread)
}

/// Обычное поле пароля Windows. (Поле пароля в браузере так не распознать, для него
/// правило про одинокое слово есть в движке.)
unsafe fn is_password_field(hwnd: HWND) -> bool {
    let (focus, _) = focused(hwnd);
    class_name(focus).to_lowercase().contains("edit")
        && GetWindowLongPtrW(focus, GWL_STYLE) & ES_PASSWORD as isize != 0
}

/// Игра или показ слайдов на весь экран. Редактор и браузер по F11 — не игра.
unsafe fn is_game() -> bool {
    let now = GetTickCount64();
    let Some((on, fresh, last, text_app)) = with_state(|st| {
        let cfg = &st.engine.config;
        (
            cfg.auto_pause_fullscreen,
            now.saturating_sub(st.fullscreen_checked_ms) < 1000,
            st.fullscreen,
            cfg.is_text_app(st.process.as_deref()),
        )
    }) else {
        return false;
    };
    if !on || fresh {
        return on && last;
    }
    let mut state = 0i32;
    let game = SHQueryUserNotificationState(&mut state) == 0
        && match state {
            QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE => true,
            QUNS_BUSY => !text_app,
            _ => false,
        };
    with_state(|st| {
        st.fullscreen = game;
        st.fullscreen_checked_ms = now;
    });
    game
}

// ── Клавиатура ──────────────────────────────────────────────────────────────

unsafe fn is_down(vk: u16) -> bool {
    (GetAsyncKeyState(vk as i32) as u16) & 0x8000 != 0
}

unsafe fn char_of(key: &KBDLLHOOKSTRUCT, hwnd: HWND) -> Option<char> {
    match key.vkCode as u16 {
        VK_PACKET => return char::from_u32(key.scanCode),
        VK_RETURN => return Some('\n'),
        VK_TAB => return Some('\t'),
        VK_SPACE => return Some(' '),
        _ => {}
    }
    let mut state = [0u8; 256];
    if is_down(VK_SHIFT) {
        state[VK_SHIFT as usize] = 0x80;
    }
    if (GetKeyState(VK_CAPITAL as i32) as u16) & 1 != 0 {
        state[VK_CAPITAL as usize] = 1;
    }
    let mut out = [0u16; 8];
    // 4 — «только посмотреть»: не сбивать надстрочные знаки, которые человек набирает.
    let n = ToUnicodeEx(
        key.vkCode,
        key.scanCode,
        state.as_ptr(),
        out.as_mut_ptr(),
        out.len() as i32,
        4,
        keyboard_layout(hwnd),
    );
    if n <= 0 {
        return None;
    }
    char::decode_utf16(out[..n as usize].iter().copied()).next()?.ok()
}

fn key_input(tag: usize, vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: tag },
        },
    }
}

unsafe fn press(inputs: &mut Vec<INPUT>, vk: u16) {
    let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16;
    inputs.push(key_input(OWN, vk, scan, 0));
    inputs.push(key_input(OWN, vk, scan, KEYEVENTF_KEYUP));
}

unsafe fn send(mut inputs: Vec<INPUT>) -> bool {
    // Номера — до отправки: `SendInput` зовёт перехватчик, ещё не вернувшись.
    OUTBOX.with_borrow_mut(|out| {
        for input in &mut inputs {
            out.sent = out.sent.wrapping_add(1);
            let mark = &mut input.Anonymous.ki.dwExtraInfo;
            *mark = (*mark & TAG_MASK) | out.sent as usize;
        }
        out.progress_ms = GetTickCount64();
        out.sending = true;
    });
    let n = SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) as usize;
    OUTBOX.with_borrow_mut(|out| {
        out.sending = false;
        if n < inputs.len() {
            out.passed = out.sent;
        }
    });
    n == inputs.len()
}

/// Отправляет всё, что накопилось. Нажатия человека — по одному: любое из них может
/// закончить слово, и тогда новая замена встанет в очередь перед остальными.
unsafe fn pump() {
    let own = WINDOW.get();
    loop {
        let (now, here) = (GetTickCount64(), GetForegroundWindow() as isize);
        match OUTBOX.with_borrow_mut(|out| out.next(now, here)) {
            Next::Idle => {
                KillTimer(own, STEP_TIMER);
                return;
            }
            Next::Wait => {
                SetTimer(own, STEP_TIMER, STEP_MS, None);
                return;
            }
            Next::Send(inputs, kind) => {
                if !send(inputs) {
                    OUTBOX.with_borrow_mut(|out| out.queue.retain(|item| matches!(item, Item::Held(_))));
                    with_state(|st| st.engine.forget());
                }
                OUTBOX.with_borrow_mut(|out| out.note(kind, true, GetTickCount64()));
            }
        }
    }
}

/// Ставит в очередь: стереть и напечатать. `in_steps` — для терминалов и редакторов,
/// зачем — см. [`Kind`].
unsafe fn queue_replacement(backspaces: usize, text: &str, in_steps: bool, hwnd: HWND) {
    let (mut erase, mut print, mut enter) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..backspaces {
        press(&mut erase, VK_BACK);
    }
    for unit in text.encode_utf16() {
        match unit {
            0x0A => press(&mut enter, VK_RETURN),
            0x09 => press(&mut print, VK_TAB),
            0x20 => press(&mut print, VK_SPACE),
            _ => {
                print.push(key_input(OWN, 0, unit, KEYEVENTF_UNICODE));
                print.push(key_input(OWN, 0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
    }
    let steps = if in_steps {
        vec![(erase, Kind::Erase), (print, Kind::Text), (enter, Kind::Enter)]
    } else {
        vec![([erase, print, enter].concat(), Kind::Text)]
    };
    OUTBOX.with_borrow_mut(|out| {
        out.in_steps = in_steps;
        for (inputs, kind) in steps.into_iter().rev().filter(|(inputs, _)| !inputs.is_empty()) {
            out.queue.push_front(Item::Own { inputs, window: hwnd as isize, kind });
        }
    });
    PostMessageW(WINDOW.get(), WM_PUMP, 0, 0);
}

/// Если замена ещё печатается, ставит нажатие человека в очередь за ней.
unsafe fn hold(message: u32, key: &KBDLLHOOKSTRUCT) -> bool {
    let (vk, scan, now) = (key.vkCode as u16, key.scanCode as u16, GetTickCount64());
    if !OUTBOX.with_borrow_mut(|out| out.is_busy(Kind::of(vk, is_release(message)), now)) {
        return false;
    }
    let mut flags = if is_release(message) { KEYEVENTF_KEYUP } else { 0 };
    if key.flags & LLKHF_EXTENDED != 0 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = match vk {
        VK_PACKET => key_input(HELD, 0, scan, flags | KEYEVENTF_UNICODE),
        _ => key_input(HELD, vk, scan, flags),
    };
    OUTBOX.with_borrow_mut(|out| out.queue.push_back(Item::Held(input)));
    PostMessageW(WINDOW.get(), WM_PUMP, 0, 0);
    true
}

/// Переключает раскладку того окна, куда идёт ввод.
unsafe fn set_window_layout(hwnd: HWND, lang: Lang) {
    let primary = match lang {
        Lang::Ru => LANG_RUSSIAN,
        Lang::En => LANG_ENGLISH,
    };
    let mut list: [HKL; 32] = [null_mut(); 32];
    let n = GetKeyboardLayoutList(list.len() as i32, list.as_mut_ptr()).max(0) as usize;
    if let Some(&hkl) = list[..n].iter().find(|h| (**h as usize) & 0x3FF == primary) {
        let (focus, _) = focused(hwnd);
        PostMessageW(focus, WM_INPUTLANGCHANGEREQUEST, 0, hkl as LPARAM);
    }
}
const LANG_RUSSIAN: usize = 0x19;
const LANG_ENGLISH: usize = 0x09;

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let key = *(lparam as *const KBDLLHOOKSTRUCT);
        if guarded(|| on_event(wparam as u32, &key)) == Some(true) {
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

fn is_modifier(vk: u16) -> bool {
    matches!(
        vk,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU
            | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL
            | VK_VOLUME_MUTE..=VK_MEDIA_PLAY_PAUSE | VK_SNAPSHOT | VK_DELETE
    )
}

fn is_release(message: u32) -> bool {
    matches!(message, WM_KEYUP | WM_SYSKEYUP)
}

/// Любое событие клавиатуры. `true` — дальше его не пускать.
unsafe fn on_event(message: u32, key: &KBDLLHOOKSTRUCT) -> bool {
    let tag = key.dwExtraInfo & TAG_MASK;
    if matches!(tag, OWN | HELD) {
        let now = GetTickCount64();
        let more = OUTBOX.with_borrow_mut(|out| {
            out.on_passed(key.dwExtraInfo as u32, now);
            !out.sending && !out.queue.is_empty()
        });
        if more {
            PostMessageW(WINDOW.get(), WM_PUMP, 0, 0);
        }
    }
    match tag {
        OWN => false,
        HELD => on_key(message, key, false),
        // Напечатала другая программа. Её нажатия не придерживаем и не разбираем.
        _ if key.flags & LLKHF_INJECTED != 0 && with_state(|st| st.accept_injected) != Some(true) => {
            on_key(message, key, true)
        }
        _ if hold(message, key) => true,
        _ => {
            let (kind, now) = (Kind::of(key.vkCode as u16, is_release(message)), GetTickCount64());
            let swallowed = on_key(message, key, false);
            if !swallowed {
                OUTBOX.with_borrow_mut(|out| out.note(kind, false, now));
            }
            swallowed
        }
    }
}

/// Сколько миллисекунд назад нажали клавишу. Windows отсчитывает своё ожидание от
/// нажатия, а наш поток мог задержаться ещё до вызова перехватчика.
fn age(now: u64, pressed: u32) -> u64 {
    let age = (now as u32).wrapping_sub(pressed);
    // Нелепое время бывает у нажатий из удалённого доступа и виртуальных машин.
    if age < 10_000 { age as u64 } else { 0 }
}

/// Обрабатывает нажатие. `true` — клавишу съели, вместо неё уже отправлена замена.
unsafe fn on_key(message: u32, key: &KBDLLHOOKSTRUCT, foreign: bool) -> bool {
    let vk = key.vkCode as u16;
    if is_release(message) {
        with_state(|st| {
            if key.vkCode == st.held_vk {
                st.held_vk = 0;
                st.held_count = 0;
            }
        });
        return false;
    }
    // Сами по себе эти клавиши не меняют текст слева от курсора.
    if is_modifier(vk) {
        return false;
    }
    let now = GetTickCount64();
    let hwnd = refresh_foreground();
    let known = with_state(|st| {
        st.last_key_ms = now;
        if MISSED_KEY.take() {
            st.engine.forget();
        }
    });
    if known.is_none() {
        MISSED_KEY.set(true);
        return false;
    }
    // Что именно напечатала другая программа и куда — неизвестно.
    let mut forget = foreign;

    if is_down(VK_CONTROL) || is_down(VK_MENU) || is_down(VK_LWIN) || is_down(VK_RWIN) {
        // Ctrl+C и Ctrl+S текста не меняют, остальные сочетания — могут.
        let harmless = is_down(VK_CONTROL) && !is_down(VK_MENU) && matches!(vk, 0x43 | 0x53);
        forget |= !harmless;
        if !forget {
            return false;
        }
    }
    let moves = matches!(vk, VK_ESCAPE | VK_PRIOR..=VK_DOWN | VK_INSERT | VK_F1..=VK_F24 | VK_APPS);
    if forget || moves || hwnd.is_null() || is_game() {
        with_state(|st| st.engine.forget());
        return false;
    }

    // Клавиша зажата (например, W в игре в окне) — это не набор текста.
    let held = vk != VK_PACKET && vk != VK_BACK && with_state(|st| {
        if st.held_vk == key.vkCode {
            st.held_count += 1;
        } else {
            st.held_vk = key.vkCode;
            st.held_count = 1;
        }
        st.held_count >= 4
    }) == Some(true);
    if held {
        with_state(|st| st.engine.forget());
        return false;
    }

    let ch = if vk == VK_BACK { None } else { char_of(key, hwnd) };
    if vk != VK_BACK && ch.is_none() {
        return false;
    }
    if ch.is_some_and(char::is_whitespace) && is_password_field(hwnd) {
        with_state(|st| st.engine.forget());
        return false;
    }

    let Some((action, jobs, watch, own, careful)) = with_state(|st| {
        let process = st.process.clone();
        let action = match ch {
            Some(ch) => st.engine.on_char(ch, process.as_deref()),
            None => st.engine.on_backspace(process.as_deref()),
        };
        if std::mem::take(&mut st.engine.config_dirty) {
            st.jobs.push(Job::SaveConfig);
        }
        if let Action::WarnSecret(label) = &action {
            st.jobs.push(Job::WarnSecret(label));
        }
        if st.panel.is_some() && matches!(action, Action::Replace { .. }) {
            st.jobs.push(Job::TellPanel);
        }
        let watch = !st.watching_mouse && st.engine.is_tracking();
        st.watching_mouse |= watch;
        let careful = st.engine.mode_of(process.as_deref()) == AppMode::ProseOnly;
        (action, !st.jobs.is_empty(), watch, st.hwnd, careful)
    }) else {
        MISSED_KEY.set(true);
        return false;
    };
    if jobs {
        PostMessageW(own, WM_JOBS, 0, 0);
    }
    if watch {
        watch_mouse(own, true);
    }
    if let Action::Replace { backspaces, insert_text, switch_to, .. } = action {
        let done = GetTickCount64();
        if done.saturating_sub(now).max(age(done, key.time)) > LATE_MS {
            with_state(|st| st.engine.forget());
            return false;
        }
        queue_replacement(backspaces, &insert_text, careful, hwnd);
        if let Some(lang) = switch_to {
            set_window_layout(hwnd, lang);
        }
        return true;
    }
    false
}

// ── Мышь ────────────────────────────────────────────────────────────────────

/// Щелчок переставляет курсор. Слушаем мышь только пока есть недописанная строка:
/// движения без набора программу не будят.
unsafe fn watch_mouse(hwnd: HWND, on: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { null_mut() },
    };
    RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32);
}

unsafe fn is_click(lparam: LPARAM) -> bool {
    let mut raw: RAWINPUT = zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    let n = GetRawInputData(
        lparam as _,
        RID_INPUT,
        &mut raw as *mut RAWINPUT as *mut _,
        &mut size,
        size_of::<RAWINPUTHEADER>() as u32,
    );
    // Биты нажатия левой, правой, средней и двух боковых кнопок.
    const PRESSED: u16 = 0x0001 | 0x0004 | 0x0010 | 0x0040 | 0x0100;
    n != u32::MAX
        && raw.header.dwType == RIM_TYPEMOUSE
        && raw.data.mouse.Anonymous.Anonymous.usButtonFlags & PRESSED != 0
}

unsafe fn stop_watching_mouse() {
    if with_state(|st| {
        st.engine.forget();
        std::mem::take(&mut st.watching_mouse)
    }) == Some(true)
    {
        watch_mouse(null_mut(), false);
    }
}

// ── Трей и меню ─────────────────────────────────────────────────────────────

unsafe fn create_icon(look: icon::Tray) -> HICON {
    let size = GetSystemMetrics(SM_CXSMICON).max(16);
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size; // сверху вниз
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let mut bits: *mut std::ffi::c_void = null_mut();
    let color = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !bits.is_null() {
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for (to, from) in pixels.chunks_mut(4).zip(icon::tray(size as u32, look).chunks(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }
    }
    let mask = CreateBitmap(size, size, 1, 1, null());
    let mut info: ICONINFO = zeroed();
    info.fIcon = 1;
    info.hbmMask = mask;
    info.hbmColor = color;
    let icon = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

fn hotkey_note(hotkey: &str) -> String {
    if hotkey.is_empty() { String::new() } else { format!("  ({hotkey})") }
}

/// Обновляет иконку, подсказку и, если надо, показывает уведомление.
unsafe fn update_tray(balloon: Option<&str>) {
    let Some(Some((hwnd, icon, tip, shown))) = with_state(|st| {
        st.tray.then(|| {
            let on = st.engine.is_on();
            let state = if on { "SmartKeys — работает" } else { "SmartKeys — пауза" };
            let tip = format!("{state}{}", hotkey_note(&st.hotkey));
            (st.hwnd, if on { st.icon_on } else { st.icon_off }, tip, st.tray_shown)
        })
    }) else {
        return;
    };
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    copy_wide_into(&mut nid.szTip, &tip);
    if let Some(text) = balloon {
        nid.uFlags |= NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 4000 };
        copy_wide_into(&mut nid.szInfoTitle, "SmartKeys");
        copy_wide_into(&mut nid.szInfo, text);
    }
    // При входе в систему панель задач может быть ещё не готова: тогда иконка не
    // добавится, и таймер попробует снова.
    let ok = Shell_NotifyIconW(if shown { NIM_MODIFY } else { NIM_ADD }, &nid) != 0;
    with_state(|st| st.tray_shown = ok);
}

unsafe fn remove_tray(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn show_menu() {
    let Some((hwnd, cfg, on, app, hotkey)) = with_state(|st| {
        (st.hwnd, st.engine.config.clone(), st.engine.is_on(), st.last_app.clone(), st.hotkey.clone())
    }) else {
        return;
    };
    let item = |menu: HMENU, id: usize, text: &str, checked: bool| {
        let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(menu, flags, id, to_wide(text).as_ptr());
    };
    let line = |menu: HMENU| {
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
    };
    let menu = CreatePopupMenu();
    item(menu, ID_PANEL, "Настройки…", false);
    SetMenuDefaultItem(menu, ID_PANEL as u32, 0);
    line(menu);
    item(menu, ID_ENABLED, &format!("Включено{}", hotkey_note(&hotkey)), on);
    if on {
        item(menu, ID_PAUSE_HOUR, "Пауза на час", false);
    }
    if let Some(app) = &app {
        let mode = cfg.mode_of(Some(app));
        let sub = CreatePopupMenu();
        item(sub, ID_APP_FULL, "Исправлять всё", mode == AppMode::Full);
        item(sub, ID_APP_PROSE, "Только русский текст (код и команды не трогать)", mode == AppMode::ProseOnly);
        item(sub, ID_APP_OFF, "Ничего не исправлять", mode == AppMode::Off);
        // Подменю удалится вместе с меню.
        AppendMenuW(menu, MF_POPUP, sub as usize, to_wide(&format!("В программе {app}")).as_ptr());
    }
    line(menu);
    item(menu, ID_AUTOCORRECT, "Исправлять опечатки", cfg.autocorrect);
    item(menu, ID_LAYOUT, "Исправлять слова в чужой раскладке", cfg.layout_switch);
    line(menu);
    item(menu, ID_EXIT, "Выход", false);

    let mut at: POINT = zeroed();
    GetCursorPos(&mut at);
    SetForegroundWindow(hwnd);
    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, at.x, at.y, 0, hwnd, null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
}

// ── Настройки ───────────────────────────────────────────────────────────────

fn file_time(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn save_state() {
    if let Some((cfg, path)) = with_state(|st| (st.engine.config.clone(), st.config_path.clone())) {
        let _ = save_config(&cfg, &path);
        let time = file_time(&path);
        with_state(|st| st.config_time = time);
    }
}

/// Подхватывает правки, сделанные в `config.json` руками.
unsafe fn reread_config() {
    let Some((path, known)) = with_state(|st| (st.config_path.clone(), st.config_time)) else { return };
    let time = file_time(&path);
    if time.is_none() || time == known {
        return;
    }
    // Файл могли застать недописанным — тогда ждём следующей правки.
    if let Some(cfg) = read_config(&path) {
        with_state(|st| st.engine.set_config(cfg));
        register_hotkey(WINDOW.get());
        update_tray(None);
        tell_panel();
    }
    with_state(|st| st.config_time = time);
}

/// Меняет настройку — из меню, с клавиатуры или из окна настроек.
unsafe fn run_command(command: Command) {
    let Some(Effects { save, switched, hotkey, autostart, quit, .. }) =
        with_state(|st| panel::apply(command, &mut st.engine))
    else {
        return;
    };
    let own = WINDOW.get();
    if let Some(pause) = switched {
        KillTimer(own, PAUSE_TIMER);
        if let Some(left) = pause {
            let ms = left.as_millis() as u32;
            with_state(|st| st.pause_until_ms = GetTickCount64() + u64::from(ms));
            SetTimer(own, PAUSE_TIMER, ms, None);
        }
    }
    if hotkey {
        register_hotkey(own);
    }
    if let Some(on) = autostart {
        let _ = system::set_autostart(on);
    }
    if save {
        save_state();
    }
    if quit {
        DestroyWindow(own);
        return;
    }
    update_tray(None);
    tell_panel();
}

// ── Окно настроек ───────────────────────────────────────────────────────────

unsafe fn open_panel() {
    let Some((open, pid)) = with_state(|st| (st.panel.is_some(), st.panel_pid)) else { return };
    if open {
        // Последней щёлкнули по нашей иконке, поэтому право выйти вперёд есть только у
        // нас; передаём его окну.
        AllowSetForegroundWindow(pid);
        with_state(|st| st.panel.as_ref().map(|p| p.send(r#"{"type":"show"}"#.into())));
        return;
    }
    let Ok(own) = std::env::current_exe() else { return };
    let to = WINDOW.get() as isize;
    let link = PanelLink::open(panel_program(&own), move |event| {
        FROM_PANEL.lock().unwrap_or_else(|e| e.into_inner()).push(event);
        PostMessageW(to as HWND, WM_PANEL, 0, 0);
    });
    with_state(|st| st.panel = Some(link));
}

/// Отправляет окну, если оно открыто, свежее состояние.
unsafe fn tell_panel() {
    let now = GetTickCount64();
    let Some(true) = with_state(|st| st.panel.is_some()) else { return };
    let autostart = system::autostart();
    with_state(|st| {
        let left = st.engine.paused.then(|| Duration::from_millis(st.pause_until_ms.saturating_sub(now)));
        let extras = Extras {
            hotkey_ok: !st.hotkey.is_empty(),
            pause_left: left,
            autostart,
            last_app: st.last_app.clone(),
            config: st.config_path.clone(),
            ..Extras::default()
        };
        let line = panel::state(&st.engine, &extras);
        st.panel.as_ref().map(|p| p.send(line))
    });
}

unsafe fn on_panel() {
    let events = std::mem::take(&mut *FROM_PANEL.lock().unwrap_or_else(|e| e.into_inner()));
    for event in events {
        match event {
            FromPanel::Started(pid) => {
                AllowSetForegroundWindow(pid);
                with_state(|st| (st.panel_pid, st.panel_spoke) = (pid, false));
            }
            FromPanel::Line(line) => {
                with_state(|st| st.panel_spoke = true);
                if let Ok(command) = serde_json::from_str::<Command>(&line) {
                    run_command(command);
                }
            }
            FromPanel::Closed(why) => {
                let spoke = with_state(|st| {
                    st.panel = None;
                    st.engine.trying = false;
                    st.panel_spoke
                });
                if why.is_some() && spoke == Some(false) {
                    update_tray(Some("Окно настроек не открылось. Настройки можно поменять в config.json рядом с программой."));
                }
            }
        }
    }
}

unsafe fn on_command(hwnd: HWND, id: usize) {
    let Some((cfg, on, app)) =
        with_state(|st| (st.engine.config.clone(), st.engine.is_on(), st.last_app.clone()))
    else {
        return;
    };
    let flag = |name, on| Command::Flag { name, on };
    let command = match id {
        ID_PANEL => return open_panel(),
        ID_ENABLED => Command::Enable { on: !on },
        ID_PAUSE_HOUR => Command::Pause { minutes: 60 },
        ID_AUTOCORRECT => flag(panel::Flag::Autocorrect, !cfg.autocorrect),
        ID_LAYOUT => flag(panel::Flag::LayoutSwitch, !cfg.layout_switch),
        ID_APP_FULL | ID_APP_PROSE | ID_APP_OFF => {
            let mode = match id {
                ID_APP_FULL => AppMode::Full,
                ID_APP_PROSE => AppMode::ProseOnly,
                _ => AppMode::Off,
            };
            let Some(app) = app else { return };
            Command::Mode { app, mode }
        }
        ID_EXIT => {
            DestroyWindow(hwnd);
            return;
        }
        _ => return,
    };
    run_command(command);
}

// ── Горячая клавиша ─────────────────────────────────────────────────────────

/// «Ctrl+Alt+P» → модификаторы и код клавиши.
fn parse_hotkey(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = 0;
    let mut vk = None;
    for part in text.split('+').map(|p| p.trim().to_uppercase()) {
        match part.as_str() {
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "ALT" => mods |= MOD_ALT,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" => mods |= MOD_WIN,
            key => {
                let first = key.chars().next()?;
                vk = Some(if key.chars().count() == 1 && first.is_ascii_alphanumeric() {
                    first as u32
                } else {
                    let n: u32 = key.strip_prefix('F')?.parse().ok()?;
                    if !(1..=24).contains(&n) {
                        return None;
                    }
                    VK_F1 as u32 + n - 1
                });
            }
        }
    }
    // Без модификатора клавиша перестала бы печатать.
    vk.filter(|_| mods != 0).map(|vk| (mods, vk))
}

unsafe fn register_hotkey(hwnd: HWND) {
    let Some(text) = with_state(|st| st.engine.config.pause_hotkey.trim().to_string()) else { return };
    UnregisterHotKey(hwnd, PAUSE_HOTKEY_ID);
    let ok = parse_hotkey(&text)
        .is_some_and(|(mods, vk)| RegisterHotKey(hwnd, PAUSE_HOTKEY_ID, mods | MOD_NOREPEAT, vk) != 0);
    with_state(|st| st.hotkey = if ok { text } else { String::new() });
}

// ── Окно и запуск ───────────────────────────────────────────────────────────

unsafe fn run_jobs() {
    let jobs = with_state(|st| std::mem::take(&mut st.jobs)).unwrap_or_default();
    let (mut save, mut tell) = (false, false);
    for job in jobs {
        match job {
            Job::SaveConfig => save = true,
            Job::TellPanel => tell = true,
            Job::WarnSecret(label) => {
                if with_state(|st| st.engine.config.sound_on_secret) == Some(true) {
                    MessageBeep(MB_ICONEXCLAMATION);
                }
                update_tray(Some(&format!("Похоже, вы вводите секрет: {label}")));
            }
        }
    }
    if save {
        save_state();
    }
    if save || tell {
        tell_panel();
    }
}

unsafe fn housekeeping() {
    reread_config();
    let now = GetTickCount64();
    let Some((idle, hook_age, old, tray_missing, watching)) = with_state(|st| {
        (
            now.saturating_sub(st.last_key_ms),
            now.saturating_sub(st.hook_set_ms),
            st.hook,
            st.tray && !st.tray_shown,
            st.watching_mouse,
        )
    }) else {
        return;
    };
    if tray_missing {
        update_tray(None);
    }
    if watching && idle > MOUSE_IDLE_MS {
        stop_watching_mouse();
    }
    if hook_age > HOOK_REFRESH_MS && idle > 3_000 {
        // Сначала новый, потом снимаем старый: ни одно нажатие не проскочит мимо.
        let fresh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), GetModuleHandleW(null()), 0);
        if !fresh.is_null() {
            with_state(|st| {
                st.hook = fresh;
                st.hook_set_ms = now;
            });
            UnhookWindowsHookEx(old);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    guarded(|| handle_message(hwnd, msg, wparam, lparam))
        .unwrap_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam))
}

unsafe fn handle_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_JOBS => run_jobs(),
        WM_TIMER if wparam == HOUSEKEEPING_TIMER => housekeeping(),
        WM_TIMER if wparam == STEP_TIMER => pump(),
        WM_TIMER if wparam == PAUSE_TIMER => run_command(Command::Enable { on: true }),
        WM_PUMP => pump(),
        WM_PANEL => on_panel(),
        WM_SHOW_PANEL => open_panel(),
        WM_INPUT => {
            if is_click(lparam) {
                stop_watching_mouse();
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_TRAY => match (lparam & 0xFFFF) as u32 {
            WM_RBUTTONUP => show_menu(),
            WM_LBUTTONUP => open_panel(),
            _ => {}
        },
        WM_HOTKEY if wparam as i32 == PAUSE_HOTKEY_ID => on_command(hwnd, ID_ENABLED),
        WM_COMMAND => on_command(hwnd, wparam & 0xFFFF),
        WM_DESTROY => {
            KillTimer(hwnd, HOUSEKEEPING_TIMER);
            KillTimer(hwnd, PAUSE_TIMER);
            UnregisterHotKey(hwnd, PAUSE_HOTKEY_ID);
            stop_watching_mouse();
            remove_tray(hwnd);
            if let Some(st) = STATE.with(|c| c.try_borrow_mut().ok().and_then(|mut s| s.take())) {
                UnhookWindowsHookEx(st.hook);
                DestroyIcon(st.icon_on);
                DestroyIcon(st.icon_off);
            }
            PostQuitMessage(0);
        }
        // Проводник перезапустился и забыл все иконки.
        _ if msg != 0 && msg == TASKBAR_CREATED.get() => {
            with_state(|st| st.tray_shown = false);
            update_tray(None);
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}

/// Просит уже работающую программу открыть окно настроек.
unsafe fn wake_running() {
    let running = FindWindowW(to_wide(WINDOW_CLASS).as_ptr(), null());
    if !running.is_null() {
        let mut pid = 0;
        GetWindowThreadProcessId(running, &mut pid);
        AllowSetForegroundWindow(pid);
        PostMessageW(running, WM_SHOW_PANEL, 0, 0);
    }
}

pub fn complain(text: &str) {
    let (text, title) = (to_wide(text), to_wide("SmartKeys"));
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING) };
}

pub fn run(options: Options) -> Result<(), String> {
    let mut mutex = null_mut();
    if options.single {
        // Имя прежнее: новая версия не запустится рядом со старой.
        unsafe {
            mutex = CreateMutexW(null(), 1, to_wide("Local\\SmartKeys_SingleInstance_v1").as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if !options.hidden {
                    wake_running();
                }
                return Ok(());
            }
        }
        system::renew_autostart();
    }
    let show_panel = !options.hidden && options.tray;
    let config = load_config(&options.config);
    let corrector = SmartCorrector::load_default(&options.dicts);
    let ready = corrector.is_ready();
    let engine = TypingEngine::new(corrector, config);

    unsafe {
        // Клавиатура ждёт ответа перехватчика: под нагрузкой он не должен стоять в очереди.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        // Иначе на экране с увеличением иконка и меню будут размытыми.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        TASKBAR_CREATED.set(RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr()));

        let instance: HINSTANCE = GetModuleHandleW(null());
        let class = to_wide(WINDOW_CLASS);
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let title = to_wide("SmartKeys");
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance, null(),
        );
        if hwnd.is_null() {
            return Err(format!("не создалось окно (код {})", GetLastError()));
        }
        WINDOW.set(hwnd);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), instance, 0);
        if hook.is_null() {
            let code = GetLastError();
            DestroyWindow(hwnd);
            return Err(format!("Windows не дала следить за клавиатурой (код {code})"));
        }
        let now = GetTickCount64();
        let state = AppState {
            engine,
            config_time: file_time(&options.config),
            config_path: options.config,
            hwnd,
            hook,
            icon_on: create_icon(icon::Tray::On),
            icon_off: create_icon(icon::Tray::Paused),
            tray: options.tray,
            tray_shown: false,
            accept_injected: options.accept_injected,
            foreground: 0,
            process: None,
            last_app: None,
            held_vk: 0,
            held_count: 0,
            last_key_ms: now,
            hook_set_ms: now,
            fullscreen: false,
            fullscreen_checked_ms: 0,
            watching_mouse: false,
            hotkey: String::new(),
            pause_until_ms: 0,
            panel: None,
            panel_pid: 0,
            panel_spoke: false,
            jobs: Vec::new(),
        };
        STATE.with(|c| *c.borrow_mut() = Some(state));
        // Вторая копия (тест) чужую горячую клавишу не занимает.
        if options.tray {
            register_hotkey(hwnd);
        }
        update_tray((!ready).then_some("Не найден словарь ru.skd — исправлять нечем"));
        SetTimer(hwnd, HOUSEKEEPING_TIMER, HOUSEKEEPING_MS, None);
        if show_panel {
            open_panel();
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_of_a_key_press() {
        assert_eq!(age(5_000, 4_750), 250);
        assert_eq!(age(5_000, 5_000), 0);
        // Счётчик нажатий 32-битный и раз в 49 дней начинается сначала.
        assert_eq!(age((1 << 32) + 100, u32::MAX - 99), 200);
        assert_eq!(age(50_000, 0), 0, "времени нет");
        assert_eq!(age(5_000, 5_016), 0, "чуть впереди наших часов");
    }

    #[test]
    fn hotkey_text_is_parsed() {
        assert_eq!(parse_hotkey("Ctrl+Alt+P"), Some((MOD_CONTROL | MOD_ALT, 'P' as u32)));
        assert_eq!(parse_hotkey(" ctrl + shift + f9 "), Some((MOD_CONTROL | MOD_SHIFT, VK_F9 as u32)));
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("P"), None);
        assert_eq!(parse_hotkey("Ctrl+Щ"), None);
        assert_eq!(parse_hotkey("Ctrl+F99"), None);
    }

    fn press_of(vk: u16) -> INPUT {
        key_input(HELD, vk, 0, 0)
    }

    fn own(kind: Kind, window: isize) -> Item {
        Item::Own { inputs: vec![press_of(0x41)], window, kind }
    }

    /// Отправляет, что можно, и сообщает, что это было.
    fn step(out: &mut Outbox, now: u64) -> &'static str {
        match out.next(now, 1) {
            Next::Idle => "пусто",
            Next::Wait => "ждём",
            Next::Send(_, kind) => {
                out.note(kind, true, now);
                match kind {
                    Some(Kind::Text) => "текст",
                    Some(Kind::Erase) => "стереть",
                    Some(Kind::Enter) => "Enter",
                    None => "отпускание",
                }
            }
        }
    }

    #[test]
    fn terminal_gets_letters_erasing_and_enter_apart() {
        let mut out = Outbox { in_steps: true, ..Default::default() };
        out.note(Some(Kind::Text), false, 1000);
        out.queue.extend([own(Kind::Erase, 1), own(Kind::Text, 1), own(Kind::Enter, 1)]);
        assert_eq!(step(&mut out, 1004), "ждём", "буква только что ушла, стирать рано");
        assert_eq!(step(&mut out, 1030), "стереть");
        assert_eq!(step(&mut out, 1031), "ждём");
        assert_eq!(step(&mut out, 1060), "текст");
        assert_eq!(step(&mut out, 1061), "ждём");
        assert_eq!(step(&mut out, 1090), "Enter");
        assert_eq!(step(&mut out, 1090), "пусто");
    }

    #[test]
    fn usual_typing_is_not_delayed() {
        let mut out = Outbox { in_steps: true, ..Default::default() };
        out.note(Some(Kind::Text), false, 1000);
        out.queue.extend([own(Kind::Erase, 1), own(Kind::Text, 1)]);
        assert_eq!(step(&mut out, 1100), "стереть", "после буквы прошло достаточно");
        // Обычная программа читает нажатия по одному, паузы ей не нужны.
        let mut out = Outbox::default();
        out.note(Some(Kind::Text), false, 1000);
        out.queue.extend([own(Kind::Erase, 1), own(Kind::Text, 1)]);
        assert_eq!((step(&mut out, 1000), step(&mut out, 1000)), ("стереть", "текст"));
    }

    #[test]
    fn keys_pressed_meanwhile_wait_for_their_turn() {
        let mut out = Outbox { in_steps: true, ..Default::default() };
        assert!(!out.is_busy(Some(Kind::Text), 1000));
        out.queue.push_back(own(Kind::Text, 1));
        assert!(out.is_busy(Some(Kind::Text), 1000), "замена ещё не напечатана");
        out.queue.extend([Item::Held(press_of(0x42)), Item::Held(press_of(VK_BACK)), Item::Held(press_of(VK_RETURN))]);
        assert_eq!((step(&mut out, 1000), step(&mut out, 1000)), ("текст", "текст"), "буква после букв не ждёт");
        assert_eq!((step(&mut out, 1001), step(&mut out, 1030)), ("ждём", "стереть"));
        assert_eq!((step(&mut out, 1031), step(&mut out, 1060)), ("ждём", "Enter"));
        assert!(out.is_busy(Some(Kind::Text), 1061), "сразу после нашего Enter");
        assert!(!out.is_busy(Some(Kind::Text), 1090));
        // Своё человек набирает как хочет.
        out.note(Some(Kind::Text), false, 2000);
        assert!(!out.is_busy(Some(Kind::Erase), 2001));
    }

    #[test]
    fn replacement_does_not_follow_into_another_window() {
        let mut out = Outbox::default();
        out.queue.extend([own(Kind::Erase, 2), own(Kind::Text, 2), Item::Held(press_of(0x42))]);
        assert_eq!(step(&mut out, 1000), "текст", "осталось только нажатие человека");
        assert_eq!(step(&mut out, 1000), "пусто");
    }

    #[test]
    fn lost_events_do_not_block_the_keyboard() {
        let mut out = Outbox { sent: 5, passed: 3, progress_ms: 1000, ..Default::default() };
        assert!(out.is_busy(Some(Kind::Text), 1100));
        assert!(!out.is_busy(Some(Kind::Text), 1000 + LOST_MS + 1));
        assert!(!out.lost || out.sent == out.passed);
    }
}
