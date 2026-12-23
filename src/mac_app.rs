//! Оболочка для macOS: перехват клавиатуры, иконка в строке меню, окно настроек.
//!
//! Перехватчик живёт в главном потоке: спрашивать раскладку macOS разрешает только там.
//! Отсюда два правила этого файла. Пока он не ответил, клавиатура стоит у всех программ,
//! поэтому ждать здесь нельзя ничего: диск и окно настроек — в своих потоках. И пока
//! занята `STATE`, нельзя звать функции, которые сами крутят цикл событий, — меню,
//! сообщения, выход: внутри них macOS снова зовёт перехватчик, а взять занятую `STATE`
//! он не может. Такие дела откладываем через [`later`].

#[path = "mac_app/access.rs"]
mod access;
#[path = "mac_app/disk.rs"]
mod disk;
#[path = "mac_app/ffi.rs"]
mod ffi;
#[path = "mac_app/hotkey.rs"]
mod hotkey;
#[path = "mac_app/keys.rs"]
mod keys;
#[path = "mac_app/outbox.rs"]
mod outbox;
#[path = "mac_app/tray.rs"]
mod tray;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, SystemTime};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEventModifierFlags,
    NSEventType, NSMenuItem, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::{
    NSActivityOptions, NSDistributedNotificationCenter, NSNotification, NSNotificationSuspensionBehavior,
    NSProcessInfo, NSString,
};
use smart_keys::config::{load_config, AppMode};
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::{Action, TypingEngine, SETTINGS_WINDOW};
use smart_keys::panel::{self, Command, Effects, Extras};
use smart_keys::panel_link::{panel_program, FromPanel, PanelLink};
use smart_keys::system;

use self::disk::{Errand, News};
use self::ffi::*;
use self::hotkey::Hotkey;
use self::keys::{Key, Printer, Typed};
use self::outbox::{Item, Kind, Next, Outbox, Pauses};
use crate::Options;

/// Наши нажатия помечены: старшая половина метки говорит, чьи они, младшая — номер.
/// Замена, которую печатает программа.
const OWN: i64 = 0x534B_4559;
/// Клавиша человека, придержанная до конца замены и возвращённая в очередь.
const HELD: i64 = 0x534B_4548;

/// Программы на движке Safari. Если нажатия приходят вплотную, буква в них обгоняет пробел,
/// который был перед ней.
const WEBKIT: [&str; 6] = [
    "com.apple.safari",
    "com.apple.safaritechnologypreview",
    "com.apple.mail",
    "com.kagi.kagimacos",
    "com.duckduckgo.macos.browser",
    SETTINGS_WINDOW,
];
/// Программы на движке Firefox. Несколько символов в одном нажатии они вводят отдельным путём,
/// и следующие буквы успевают раньше.
const GECKO: [&str; 9] = [
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "org.mozilla.nightly",
    "org.mozilla.thunderbird",
    "app.zen-browser.zen",
    "io.gitlab.librewolf-community.librewolf",
    "net.librewolf.librewolf",
    "net.waterfox.waterfox",
    "org.torproject.torbrowser",
];

/// Столько программа, в которой печатают, может не знать о раскладке, которую мы только
/// что переключили, и вводить буквы по-старому.
const NEW_LAYOUT_MS: u64 = 1000;
/// Как часто, пока человек печатает, проверять, не открылось ли поле пароля.
const WATCH_MS: u64 = 500;
/// После такой паузы строку забываем и больше ничего не проверяем.
const IDLE_MS: u64 = 60_000;

struct AppState {
    engine: TypingEngine,
    config_path: PathBuf,
    disk: Sender<Errand>,
    printer: Printer,
    accept_injected: bool,
    tray: bool,
    /// Есть разрешение следить за клавиатурой, и перехватчик работает.
    has_access: bool,
    /// Программа, в которой печатают: номер и имя в настройках.
    pid: i32,
    app: Option<String>,
    game: bool,
    /// Последняя программа, где печатали, — для меню: имя в настройках и название.
    last_app: Option<(String, String)>,
    /// Надстрочный знак, который ждёт свою букву.
    accent: u32,
    /// Букву держат: вместо повторов macOS предлагает над ней варианты со знаками.
    held_letter: bool,
    last_key_ms: u64,
    new_layout_until: u64,
    watching: bool,
    hotkey: Option<Hotkey>,
    /// Когда кончится временная пауза. По обычным часам: сон в неё тоже входит.
    pause_until: Option<SystemTime>,
    autostart: Option<bool>,
    panel: Option<PanelLink>,
    panel_pid: i32,
    /// Окно открылось и что-то сказало.
    panel_spoke: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    /// Нажатие пришло, пока `STATE` была занята: строка на экране уже другая.
    static MISSED_KEY: Cell<bool> = const { Cell::new(false) };
    static OUTBOX: RefCell<Outbox<Key>> = RefCell::new(Outbox::default());
    /// Перехватчик; пусто — разрешения нет.
    static TAP: Cell<*mut c_void> = const { Cell::new(null_mut()) };
    /// Когда он последний раз что-то видел.
    static SEEN_MS: Cell<u64> = const { Cell::new(0) };
    /// Когда он пропустил дальше последнее нажатие клавиши или кнопки мыши, пока его не проверили.
    static PASSED_MS: Cell<u64> = const { Cell::new(0) };
}

/// Короткий доступ к состоянию. Внутри `f` — никаких меню, окон и сообщений.
fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut st| st.as_mut().map(f)))
}

/// Ошибка внутри не должна ронять программу: слово останется неисправленным, и всё.
fn guarded<R>(f: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

fn now_ms() -> u64 {
    unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1_000_000 }
}

/// Выполнит `job` в главном потоке через столько миллисекунд. Звать можно откуда угодно.
fn later(ms: u64, job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    unsafe extern "C" fn run(job: *mut c_void) {
        let job = Box::from_raw(job.cast::<Job>());
        guarded(*job);
    }
    let job: *mut Job = Box::into_raw(Box::new(Box::new(job)));
    unsafe {
        let when = dispatch_time(0, ms as i64 * 1_000_000);
        dispatch_after_f(when, &raw const _dispatch_main_q, job.cast(), run);
    }
}

// ── Клавиатура ──────────────────────────────────────────────────────────────

fn field(event: Event, number: u32) -> i64 {
    unsafe { CGEventGetIntegerValueField(event, number) }
}

unsafe extern "C" fn on_tap(proxy: Proxy, kind: u32, event: Event, _: *mut c_void) -> Event {
    if guarded(|| on_event(proxy, kind, event)) == Some(true) {
        return null_mut();
    }
    if kind == KEY_DOWN || kind == LEFT_DOWN {
        PASSED_MS.set(now_ms());
    }
    event
}

/// Любое событие, которое видит перехватчик. `true` — дальше его не пускать.
fn on_event(proxy: Proxy, kind: u32, event: Event) -> bool {
    SEEN_MS.set(now_ms());
    match kind {
        TAP_TIMED_OUT | TAP_DISABLED => {
            later(0, access::renew);
            return false;
        }
        // Щелчок переставляет курсор: остаток замены должен успеть до него.
        LEFT_DOWN | RIGHT_DOWN | OTHER_DOWN => {
            flush(proxy);
            forget();
            return false;
        }
        _ => {}
    }
    let (down, now, mark) = (kind == KEY_DOWN, now_ms(), field(event, USER_DATA));
    match mark >> 32 {
        OWN => !on_passed(mark as u32, now),
        HELD => !on_passed(mark as u32, now) || (down && on_key(proxy, event, false)),
        // Напечатала другая программа. Её нажатия не придерживаем и не разбираем. Чужую метку
        // мы и заменить не смогли бы, и своего нажатия потом не узнали бы.
        _ if mark != 0 || is_foreign(event) => down && on_key(proxy, event, true),
        _ => {
            let what = kind_of(kind, event);
            if down && keys::is_shortcut(unsafe { CGEventGetFlags(event) }) {
                // Сочетание клавиш может открыть другое окно, ждать очереди ему нельзя.
                flush(proxy);
            } else if hold(event, what, now) {
                return true;
            }
            let swallowed = down && on_key(proxy, event, false);
            if !swallowed {
                OUTBOX.with_borrow_mut(|out| out.note(what, false, now));
            }
            swallowed
        }
    }
}

/// `None` — отпускание или Shift: сами по себе они ничего не вводят.
fn kind_of(kind: u32, event: Event) -> Option<Kind> {
    (kind == KEY_DOWN).then(|| match field(event, KEYCODE) as u16 {
        keys::BACKSPACE => Kind::Erase,
        keys::SPACE => Kind::Space,
        keys::RETURN | keys::KEYPAD_ENTER => Kind::Enter,
        _ => Kind::Text,
    })
}

/// Нажатие отправила программа, а не клавиатура. У клавиатуры отправителя нет. А если им
/// назвалась служба самой macOS (сигнал ей послать нельзя), то это тоже не программа.
fn is_foreign(event: Event) -> bool {
    let pid = field(event, SOURCE_PID) as i32;
    pid > 0
        && pid != std::process::id() as i32
        && unsafe { kill(pid, 0) } == 0
        && with_state(|st| st.accept_injected) != Some(true)
}

fn forget() {
    if with_state(|st| st.engine.forget()).is_none() {
        MISSED_KEY.set(true);
    }
}

/// Замечает, что печатают уже в другой программе: недописанное слово туда не переносится.
fn notice_app(pid: i32) {
    with_state(|st| {
        if st.pid == pid {
            return;
        }
        (st.pid, st.app, st.game) = (pid, None, false);
        (st.accent, st.held_letter) = (0, false);
        st.engine.on_window_change();
        if pid == st.panel_pid {
            st.app = Some(SETTINGS_WINDOW.to_string());
            return;
        }
        let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else { return };
        let Some(id) = system::app_id(&app) else { return };
        if let Some(folder) = app.bundleURL().and_then(|url| url.path()) {
            let _ = st.disk.send(Errand::IsGame(pid, folder.to_string()));
        }
        if id != system::BUNDLE_ID {
            let own = app.localizedName().map(|n| n.to_string());
            st.last_app = Some((id.clone(), system::pretty_name(&id, own)));
        }
        st.app = Some(id);
    });
}

/// Разбирает нажатие. `true` — дальше его не пускать.
fn on_key(proxy: Proxy, event: Event, foreign: bool) -> bool {
    let (key, flags) = (field(event, KEYCODE) as u16, unsafe { CGEventGetFlags(event) });
    if with_state(|st| st.hotkey.as_ref().is_some_and(|h| h.is(key, flags))) == Some(true) {
        if field(event, REPEAT) == 0 {
            later(0, toggle);
        }
        return true;
    }
    notice_app(match field(event, TARGET_PID) as i32 {
        0 => front_pid(),
        pid => pid,
    });
    let Some((action, typed)) = with_state(|st| st.decide(event, foreign)) else {
        MISSED_KEY.set(true);
        return false;
    };
    let Action::Replace { backspaces, insert_text, switch_to, .. } = action else { return false };
    let swallowed = replace(proxy, event, typed, backspaces, &insert_text);
    if switch_to.is_some_and(keys::select) {
        with_state(|st| st.new_layout_until = now_ms() + NEW_LAYOUT_MS);
    }
    swallowed
}

/// Печатает замену. `true` — вместе с самой нажатой клавишей, дальше её не пускать.
fn replace(proxy: Proxy, event: Event, typed: Option<char>, backspaces: usize, text: &str) -> bool {
    // Последний символ замены — нажатая клавиша. Её и нажимаем, а не печатаем символ:
    // Shift+Enter останется Shift+Enter.
    let last = typed.filter(|ch| text.ends_with(*ch));
    let text = last.and_then(|ch| text.strip_suffix(ch)).unwrap_or(text);
    let Some((pauses, erase, print, key)) = with_state(|st| {
        let erase = st.printer.press(keys::BACKSPACE, backspaces);
        (st.pauses(), erase, st.printer.text(text, st.units()), last.map(|ch| st.printer.again(event, ch)))
    }) else {
        return false;
    };
    if pauses == Pauses::Nowhere {
        for key in erase.iter().chain(&print) {
            unsafe { CGEventTapPostEvent(proxy, key.raw()) };
        }
        return last.is_none();
    }
    let mut steps = vec![(erase, Kind::Erase), (print, Kind::Text)];
    steps.extend(key.map(|key| (vec![key], kind_of(KEY_DOWN, event).unwrap_or_default())));
    OUTBOX.with_borrow_mut(|out| out.put_first(steps, front_pid(), pauses));
    later(0, pump);
    true
}

impl AppState {
    /// Терминал или редактор кода.
    fn is_careful(&self) -> bool {
        self.engine.mode_of(self.app.as_deref()) == AppMode::ProseOnly
    }

    fn is_one_of(&self, apps: &[&str]) -> bool {
        self.app.as_deref().is_some_and(|app| apps.contains(&app))
    }

    fn pauses(&self) -> Pauses {
        if self.is_one_of(&WEBKIT) {
            Pauses::Everywhere
        } else if self.is_careful() {
            Pauses::BetweenKinds
        } else {
            Pauses::Nowhere
        }
    }

    /// Сколько символов печатать одним нажатием.
    fn units(&self) -> usize {
        if self.is_one_of(&GECKO) { 1 } else { keys::MAX_UNITS }
    }

    /// Что делать с нажатием и какой символ оно вводит.
    fn decide(&mut self, event: Event, foreign: bool) -> (Action, Option<char>) {
        let (key, flags) = (field(event, KEYCODE) as u16, unsafe { CGEventGetFlags(event) });
        if MISSED_KEY.take() {
            self.engine.forget();
        }
        self.last_key_ms = now_ms();
        if keys::is_harmless(key, flags) {
            return (Action::None, None);
        }
        // Что именно напечатала другая программа и куда — неизвестно.
        let mut lost = foreign
            || keys::is_shortcut(flags)
            || tray::is_menu_open()
            || unsafe { IsSecureEventInputEnabled() } != 0
            || (self.game && self.engine.config.auto_pause_fullscreen);
        // В редакторах и терминалах Option с буквой — тоже команда.
        lost |= self.is_careful() && flags & OPTION != 0;
        if field(event, REPEAT) != 0 && key != keys::BACKSPACE {
            self.held_letter = true;
            lost = true;
        }
        if lost {
            return self.lose_track();
        }
        let after_held = std::mem::take(&mut self.held_letter);
        let action = if key == keys::BACKSPACE {
            // Стирает не букву, а знак, который её ждал.
            if self.accent != 0 || flags & OPTION != 0 {
                return self.lose_track();
            }
            self.engine.on_backspace(self.app.as_deref())
        } else {
            let ch = match keys::typed(event, &mut self.accent) {
                Typed::Accent => return (Action::None, None),
                Typed::Unknown => return self.lose_track(),
                Typed::Char(ch) => ch,
            };
            // Цифрой или Enter выбирают вариант из тех, что macOS показала над буквой.
            if after_held && !ch.is_alphabetic() {
                return self.lose_track();
            }
            if self.last_key_ms < self.new_layout_until && !ch.is_whitespace() {
                keys::set_text(event, ch);
            }
            return (self.typed(ch), Some(ch));
        };
        self.after(&action);
        (action, None)
    }

    fn lose_track(&mut self) -> (Action, Option<char>) {
        self.accent = 0;
        self.engine.forget();
        (Action::None, None)
    }

    fn typed(&mut self, ch: char) -> Action {
        let action = self.engine.on_char(ch, self.app.as_deref());
        self.after(&action);
        action
    }

    /// Всё, что из-за нажатия надо сделать не сейчас.
    fn after(&mut self, action: &Action) {
        if std::mem::take(&mut self.engine.config_dirty) {
            self.save();
            later(0, tell_panel);
        }
        match action {
            Action::WarnSecret(label) => {
                let (label, sound) = (*label, self.engine.config.sound_on_secret);
                later(0, move || warn_secret(label, sound));
            }
            Action::Replace { .. } if self.panel.is_some() => later(0, tell_panel),
            _ => {}
        }
        if !self.watching && self.engine.is_tracking() {
            self.watching = true;
            later(WATCH_MS, watch);
        }
    }

    fn save(&self) {
        let _ = self.disk.send(Errand::Save(self.engine.config.clone()));
    }

    fn hotkey_note(&self) -> String {
        self.hotkey.as_ref().map_or(String::new(), |h| format!("  ({})", h.shown))
    }
}

/// В поле пароля macOS нажатий не показывает, и о том, что в нём печатали, узнать потом
/// неоткуда. Поэтому, пока есть что помнить, посматриваем, не открыто ли такое поле.
fn watch() {
    let again = with_state(|st| {
        let idle = now_ms().saturating_sub(st.last_key_ms) > IDLE_MS;
        if idle || unsafe { IsSecureEventInputEnabled() } != 0 {
            st.engine.forget();
        }
        st.watching = st.engine.is_tracking();
        st.watching
    });
    if again != Some(false) {
        later(WATCH_MS, watch);
    }
}

fn warn_secret(label: &str, sound: bool) {
    if sound {
        tray::beep();
    }
    tray::say(&format!("Похоже, вы вводите секрет: {label}"));
}

// ── Очередь для тех, кому нужны паузы ───────────────────────────────────────

/// Программа, которая сейчас впереди.
fn front_pid() -> i32 {
    NSWorkspace::sharedWorkspace().frontmostApplication().map_or(0, |app| app.processIdentifier())
}

/// Если замена ещё печатается, ставит нажатие человека в очередь за ней.
fn hold(event: Event, what: Option<Kind>, now: u64) -> bool {
    let busy = OUTBOX.with_borrow_mut(|out| {
        let busy = out.is_busy(what, now);
        if busy {
            out.queue.push_back(Item::Held(Key::copy_of(event), what));
        }
        busy
    });
    if busy {
        later(0, pump);
    }
    busy
}

/// Наше событие дошло до перехватчика. `false` — дальше его не пускать.
fn on_passed(number: u32, now: u64) -> bool {
    let (wanted, more) = OUTBOX.with_borrow_mut(|out| (out.on_passed(number, now), !out.queue.is_empty()));
    if more {
        later(0, pump);
    }
    wanted
}

/// Отправляет всё, что уже пора. Нажатия человека — по одному: любое из них может
/// закончить слово, и тогда новая замена встанет в очередь перед остальными.
fn pump() {
    loop {
        let (now, front) = (now_ms(), front_pid());
        let (events, kind, mark) = match OUTBOX.with_borrow_mut(|out| out.next(now, front)) {
            Next::Idle => return,
            Next::Wait(ms) => return pump_in(ms),
            Next::Own(events, kind) => (events, Some(kind), OWN),
            Next::Held(event, kind) => (vec![event], kind, HELD),
        };
        OUTBOX.with_borrow_mut(|out| {
            out.note(kind, true, now);
            for event in events {
                let (number, event) = out.fly(event, now);
                event.mark(mark << 32 | i64::from(*number));
                unsafe { CGEventPost(SESSION_TAP, event.raw()) };
            }
        });
    }
}

/// Разбудит [`pump`] точно в срок. Обычные таймеры macOS собирает в кучки: у программы без
/// окон 25 мс легко превращаются в 100.
fn pump_in(ms: u64) {
    unsafe extern "C" fn ring(_: *mut c_void) {
        guarded(pump);
    }
    thread_local! {
        static TIMER: *mut c_void = unsafe {
            let timer = dispatch_source_create(
                &raw const _dispatch_source_type_timer, 0, TIMER_STRICT, &raw const _dispatch_main_q,
            );
            dispatch_source_set_event_handler_f(timer, ring);
            dispatch_resume(timer);
            timer
        };
    }
    TIMER.with(|timer| unsafe {
        dispatch_source_set_timer(*timer, dispatch_time(0, ms as i64 * 1_000_000), u64::MAX, 0);
    });
}

/// Отправляет сразу и без пауз всё, что ещё не дошло до программы: то, что сейчас
/// произойдёт, ждать не может.
fn flush(proxy: Proxy) {
    if !OUTBOX.with_borrow_mut(|out| out.is_busy(None, now_ms())) {
        return;
    }
    let front = front_pid();
    for event in OUTBOX.with_borrow_mut(|out| out.recall(front)) {
        unsafe { CGEventTapPostEvent(proxy, event.raw()) };
    }
    // Придержанные нажатия прошли мимо движка.
    forget();
}

// ── Разрешение ──────────────────────────────────────────────────────────────

/// Ставит перехватчик. Без разрешения «Универсальный доступ» macOS его не даёт.
fn start_tap() -> bool {
    let kinds = [LEFT_DOWN, RIGHT_DOWN, OTHER_DOWN, KEY_DOWN, KEY_UP, FLAGS_CHANGED];
    let mask = kinds.iter().fold(0, |mask, kind| mask | 1u64 << kind);
    unsafe {
        let tap = CGEventTapCreate(SESSION_TAP, HEAD_INSERT, ACTIVE_TAP, mask, on_tap, null_mut());
        if tap.is_null() {
            return false;
        }
        let source = CFMachPortCreateRunLoopSource(null(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
        CFRelease(source);
        TAP.set(tap);
    }
    SEEN_MS.set(now_ms());
    true
}

fn stop_tap() {
    let tap = TAP.replace(null_mut());
    if !tap.is_null() {
        unsafe {
            CFMachPortInvalidate(tap);
            CFRelease(tap);
        }
        // Подтверждать, что замена дошла, больше некому, поэтому остаток отдаём сразу.
        let front = front_pid();
        for event in OUTBOX.with_borrow_mut(|out| out.recall(front)) {
            unsafe { CGEventPost(SESSION_TAP, event.raw()) };
        }
        // Всё, что нажмут, пока его нет, пройдёт мимо нас.
        forget();
    }
}

// ── Настройки ───────────────────────────────────────────────────────────────

/// Меняет настройку — из меню, с клавиатуры или из окна настроек.
fn run_command(command: Command) {
    let Some(Effects { save, switched, hotkey, autostart, grant_access, quit }) =
        with_state(|st| panel::apply(command, &mut st.engine))
    else {
        return;
    };
    with_state(|st| {
        if let Some(pause) = switched {
            st.pause_until = pause.map(|left| SystemTime::now() + left);
        }
        if hotkey {
            st.read_hotkey();
        }
        if let Some(on) = autostart {
            let _ = st.disk.send(Errand::Autostart(on));
        }
        if save {
            st.save();
        }
    });
    if let Some(Some(left)) = switched {
        later(left.as_millis() as u64, end_pause);
    }
    if grant_access {
        access::ask();
    }
    if quit {
        return quit_app();
    }
    tray::update();
    tell_panel();
}

impl AppState {
    fn read_hotkey(&mut self) {
        // Вторая копия (тест) чужую горячую клавишу не занимает.
        self.hotkey = Hotkey::parse(&self.engine.config.pause_hotkey).filter(|_| self.tray);
    }

    fn pause_left(&self) -> Option<Duration> {
        let until = self.pause_until.filter(|_| self.engine.paused)?;
        Some(until.duration_since(SystemTime::now()).unwrap_or_default())
    }
}

fn toggle() {
    if let Some(on) = with_state(|st| st.engine.is_on()) {
        run_command(Command::Enable { on: !on });
    }
}

fn end_pause() {
    if with_state(|st| st.pause_left()) == Some(Some(Duration::ZERO)) {
        run_command(Command::Enable { on: true });
    }
}

fn on_news(news: News) {
    match news {
        News::Edited(config) => {
            with_state(|st| {
                st.engine.set_config(config);
                st.read_hotkey();
            });
            tray::update();
            tell_panel();
        }
        News::Autostart(on) => {
            with_state(|st| st.autostart = on);
            tell_panel();
        }
        News::AutostartFailed(why) => tray::say(&format!("Автозапуск не включился: {why}")),
        News::Game(pid) => {
            with_state(|st| st.game |= st.pid == pid);
        }
        News::Round => {
            access::on_round(disk::ROUND.as_millis() as u64);
            end_pause();
        }
    }
}

// ── Окно настроек ───────────────────────────────────────────────────────────

fn open_panel() {
    if with_state(|st| st.panel.as_ref().map(|p| p.send(r#"{"type":"show"}"#.into()))) != Some(None) {
        return;
    }
    let Ok(own) = std::env::current_exe() else { return };
    let link = PanelLink::open(panel_program(&own), |event| later(0, move || on_panel(event)));
    with_state(|st| (st.panel, st.panel_spoke) = (Some(link), false));
}

/// Отправляет окну, если оно открыто, свежее состояние.
fn tell_panel() {
    with_state(|st| {
        let Some(panel) = &st.panel else { return };
        let extras = Extras {
            hotkey_ok: st.hotkey.is_some(),
            pause_left: st.pause_left(),
            autostart: st.autostart,
            last_app: st.last_app.as_ref().map(|(id, _)| id.clone()),
            config: st.config_path.clone(),
            needs: (!st.has_access).then_some("accessibility"),
            unsupported: &[],
        };
        panel.send(panel::state(&st.engine, &extras));
    });
}

fn on_panel(event: FromPanel) {
    match event {
        FromPanel::Started(pid) => {
            with_state(|st| st.panel_pid = pid as i32);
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
                let file = with_state(|st| st.config_path.display().to_string()).unwrap_or_default();
                tray::say(&format!("Окно настроек не открылось. Настройки можно поменять в файле {file}"));
            }
        }
    }
}

// ── Запуск и выход ──────────────────────────────────────────────────────────

define_class!(
    /// Принимает всё, о чём сообщает macOS: щелчки по иконке и меню, повторный запуск,
    /// перемены в разрешениях, выход.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "SmartKeysDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopened(&self, _: &NSApplication, _: bool) -> bool {
            guarded(open_panel);
            false
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn quitting(&self, _: &NSNotification) {
            guarded(finish);
        }
    }

    impl Delegate {
        #[unsafe(method(iconClicked:))]
        fn icon_clicked(&self, _: Option<&AnyObject>) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let wants_menu = event.is_some_and(|e| {
                e.r#type() == NSEventType::RightMouseUp || e.modifierFlags().contains(NSEventModifierFlags::Control)
            });
            guarded(if wants_menu { tray::show_menu } else { open_panel });
        }

        #[unsafe(method(menuChosen:))]
        fn menu_chosen(&self, item: &NSMenuItem) {
            guarded(|| match tray::choice(item.tag() as usize) {
                Some(Some(command)) => run_command(command),
                Some(None) => open_panel(),
                None => {}
            });
        }

        #[unsafe(method(accessChanged:))]
        fn access_changed(&self, _: &NSNotification) {
            guarded(access::on_changed);
        }

        #[unsafe(method(layoutsChanged:))]
        fn layouts_changed(&self, _: &NSNotification) {
            guarded(keys::notice_layouts);
        }
    }
);

fn quit_app() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
}

/// Последнее перед выходом: отпустить клавиатуру, закрыть окно и дождаться диска.
fn finish() {
    stop_tap();
    let Some(st) = STATE.take() else { return };
    let (done, wait) = channel();
    if st.disk.send(Errand::Finish(done)).is_ok() {
        let _ = wait.recv_timeout(Duration::from_secs(2));
    }
}

unsafe extern "C" fn on_message(_: *mut c_void, _: i32, _: *const c_void, _: *mut c_void) -> *const c_void {
    later(0, open_panel);
    null()
}

/// Занимает место единственной копии. Если оно занято, та копия покажет окно настроек.
fn is_only_copy(show: bool) -> bool {
    let name = NSString::from_str(&format!("{}.single", system::BUNDLE_ID));
    unsafe {
        let port = CFMessagePortCreateLocal(null(), &name, on_message, null(), null_mut());
        if !port.is_null() {
            let source = CFMessagePortCreateRunLoopSource(null(), port, 0);
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            CFRelease(source);
            return true;
        }
        let other = CFMessagePortCreateRemote(null(), &name);
        if show && !other.is_null() {
            CFMessagePortSendRequest(other, 0, null(), 2.0, 0.0, null(), null_mut());
        }
        // Место заняли, но ответить некому: лучше работать, чем не запуститься.
        other.is_null()
    }
}

pub fn complain(text: &str) {
    eprintln!("{text}");
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(text));
        alert.runModal();
    }
}

pub fn run(options: Options) -> Result<(), String> {
    if let Some(yes) = access::answer() {
        std::process::exit(i32::from(!yes));
    }
    let mtm = MainThreadMarker::new().ok_or("не главный поток")?;
    if options.single {
        if !is_only_copy(!options.hidden) {
            return Ok(());
        }
        system::renew_autostart();
    }
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let config = load_config(&options.config);
    let corrector = SmartCorrector::load_default(&options.dicts);
    let ready = corrector.is_ready();
    let state = AppState {
        engine: TypingEngine::new(corrector, config),
        disk: disk::start(options.config.clone(), |news| later(0, move || on_news(news))),
        config_path: options.config,
        printer: Printer::new(),
        accept_injected: options.accept_injected,
        tray: options.tray,
        has_access: false,
        pid: 0,
        app: None,
        game: false,
        last_app: None,
        accent: 0,
        held_letter: false,
        last_key_ms: 0,
        new_layout_until: 0,
        watching: false,
        hotkey: None,
        pause_until: None,
        autostart: None,
        panel: None,
        panel_pid: 0,
        panel_spoke: false,
    };
    STATE.set(Some(state));
    with_state(AppState::read_hotkey);
    if options.tray {
        tray::show(Retained::into_super(Retained::into_super(delegate.clone())));
    }
    keys::notice_layouts();
    access::set(access::has_access());
    access::watch();
    tray::update();
    let access: &NSString = &NSString::from_str("com.apple.accessibility.api");
    for (action, name) in [
        (sel!(accessChanged:), access),
        (sel!(layoutsChanged:), unsafe { kTISNotifyEnabledKeyboardInputSourcesChanged }),
        (sel!(layoutsChanged:), unsafe { kTISNotifySelectedKeyboardInputSourceChanged }),
    ] {
        // Иначе программе, которая не впереди, macOS могла бы всё это придержать.
        let at_once = NSNotificationSuspensionBehavior::DeliverImmediately;
        unsafe {
            NSDistributedNotificationCenter::defaultCenter()
                .addObserver_selector_name_object_suspensionBehavior(&delegate, action, Some(name), None, at_once)
        };
    }
    // Иначе macOS усыпляла бы программу без окон, и паузы между частями замены растянулись бы.
    let _awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Исправляет набор текста"),
    );
    // Без разрешения программа молча ничего не делала бы: окно объяснит, что нажать.
    let has_access = with_state(|st| st.has_access) == Some(true);
    if options.tray && (!options.hidden || !has_access) {
        later(0, open_panel);
    }
    if !ready {
        later(0, || tray::say("Не найден словарь ru.skd — исправлять нечем"));
    }
    app.run();
    Ok(())
}
