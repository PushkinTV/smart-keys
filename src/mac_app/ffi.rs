//! Функции macOS, к которым нет готовой обёртки: перехват нажатий, раскладки, разрешения,
//! очередь главного потока.

#![allow(non_upper_case_globals)]

use std::ffi::{c_int, c_ulong, c_void};

use objc2_foundation::{NSArray, NSDictionary, NSString};

/// Событие клавиатуры или мыши (`CGEventRef`).
pub type Event = *mut c_void;
/// Место в потоке событий, где стоит перехватчик: события, отправленные через него,
/// попадают в поток перед тем, которое он сейчас разбирает.
pub type Proxy = *mut c_void;
/// Источник ввода — раскладка или метод ввода (`TISInputSourceRef`).
pub type InputSource = *const c_void;
pub type OnEvent = unsafe extern "C" fn(Proxy, u32, Event, *mut c_void) -> Event;
pub type OnMessage = unsafe extern "C" fn(*mut c_void, i32, *const c_void, *mut c_void) -> *const c_void;
pub type Work = unsafe extern "C" fn(*mut c_void);

pub const SESSION_TAP: u32 = 1;
pub const HEAD_INSERT: u32 = 0;
pub const ACTIVE_TAP: u32 = 0;

pub const LEFT_DOWN: u32 = 1;
pub const RIGHT_DOWN: u32 = 3;
pub const KEY_DOWN: u32 = 10;
pub const KEY_UP: u32 = 11;
pub const FLAGS_CHANGED: u32 = 12;
pub const OTHER_DOWN: u32 = 25;
pub const TAP_TIMED_OUT: u32 = 0xFFFF_FFFE;
pub const TAP_DISABLED: u32 = 0xFFFF_FFFF;

// Поля события.
pub const REPEAT: u32 = 8;
pub const KEYCODE: u32 = 9;
pub const KEYBOARD_TYPE: u32 = 10;
/// Программа, которой предназначено нажатие.
pub const TARGET_PID: u32 = 40;
/// Программа, которая его отправила; у настоящей клавиатуры — ноль.
pub const SOURCE_PID: u32 = 41;
/// Число, которое отправитель положил в событие для себя.
pub const USER_DATA: u32 = 42;

pub const CAPS: u64 = 1 << 16;
pub const SHIFT: u64 = 1 << 17;
pub const CONTROL: u64 = 1 << 18;
pub const OPTION: u64 = 1 << 19;
pub const COMMAND: u64 = 1 << 20;
/// Клавиша с глобусом. Стрелки и F-клавиши сообщают о ней всегда.
pub const FN: u64 = 1 << 23;

/// Источник наших событий: у него своё состояние клавиш, не связанное с настоящим.
pub const PRIVATE_SOURCE: i32 = -1;
/// Всё, что дошло до программ этого пользователя.
pub const SESSION: i32 = 0;
/// Таймер, который macOS не сдвигает ради экономии энергии.
pub const TIMER_STRICT: usize = 1;
/// Часы, по которым macOS помечает события: наносекунды с запуска, без времени сна.
pub const CLOCK_UPTIME_RAW: u32 = 8;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: OnEvent,
        info: *mut c_void,
    ) -> *mut c_void;
    pub fn CGEventTapPostEvent(proxy: Proxy, event: Event);
    pub fn CGEventPost(tap: u32, event: Event);
    pub fn CGEventSourceCreate(state: i32) -> *mut c_void;
    pub fn CGEventSourceSetLocalEventsSuppressionInterval(source: *mut c_void, seconds: f64);
    pub fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    pub fn CGEventCreateKeyboardEvent(source: *mut c_void, key: u16, down: bool) -> Event;
    pub fn CGEventCreateCopy(event: Event) -> Event;
    pub fn CGEventKeyboardSetUnicodeString(event: Event, length: c_ulong, text: *const u16);
    pub fn CGEventGetFlags(event: Event) -> u64;
    pub fn CGEventSetFlags(event: Event, flags: u64);
    pub fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(event: Event, field: u32, value: i64);
    pub fn AXIsProcessTrusted() -> u8;
    pub fn AXIsProcessTrustedWithOptions(options: &NSDictionary) -> u8;
    pub static kAXTrustedCheckOptionPrompt: &'static NSString;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    pub fn TISCopyCurrentKeyboardInputSource() -> InputSource;
    pub fn TISCreateInputSourceList(filter: &NSDictionary, all: u8) -> *mut NSArray;
    pub fn TISGetInputSourceProperty(source: InputSource, key: &NSString) -> *mut c_void;
    pub fn TISSelectInputSource(source: InputSource) -> i32;
    pub static kTISPropertyInputSourceID: &'static NSString;
    pub static kTISPropertyInputSourceType: &'static NSString;
    pub static kTISPropertyInputSourceLanguages: &'static NSString;
    pub static kTISPropertyUnicodeKeyLayoutData: &'static NSString;
    pub static kTISTypeKeyboardLayout: &'static NSString;
    pub static kTISNotifyEnabledKeyboardInputSourcesChanged: &'static NSString;
    pub static kTISNotifySelectedKeyboardInputSourceChanged: &'static NSString;
    pub fn UCKeyTranslate(
        layout: *const c_void,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead: *mut u32,
        room: c_ulong,
        length: *mut c_ulong,
        out: *mut u16,
    ) -> i32;
    pub fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    pub fn CFMachPortInvalidate(port: *mut c_void);
    pub fn CFMessagePortCreateLocal(
        allocator: *const c_void,
        name: &NSString,
        callback: OnMessage,
        context: *const c_void,
        should_free: *mut u8,
    ) -> *mut c_void;
    pub fn CFMessagePortCreateRemote(allocator: *const c_void, name: &NSString) -> *mut c_void;
    pub fn CFMessagePortCreateRunLoopSource(allocator: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    pub fn CFMessagePortSendRequest(
        port: *mut c_void,
        id: i32,
        data: *const c_void,
        send_timeout: f64,
        reply_timeout: f64,
        reply_mode: *const c_void,
        reply: *mut *const c_void,
    ) -> i32;
    pub fn CFRunLoopGetMain() -> *mut c_void;
    pub fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: &NSString);
    pub fn CFRelease(object: *const c_void);
    pub static kCFRunLoopCommonModes: &'static NSString;
}

extern "C" {
    pub static _dispatch_main_q: c_void;
    pub static _dispatch_source_type_timer: c_void;
    pub fn dispatch_after_f(when: u64, queue: *const c_void, context: *mut c_void, work: Work);
    pub fn dispatch_time(from: u64, nanoseconds: i64) -> u64;
    pub fn dispatch_source_create(kind: *const c_void, handle: usize, mask: usize, queue: *const c_void) -> *mut c_void;
    pub fn dispatch_source_set_event_handler_f(source: *mut c_void, work: Work);
    pub fn dispatch_source_set_timer(source: *mut c_void, start: u64, interval: u64, leeway: u64);
    pub fn dispatch_resume(object: *mut c_void);
    pub fn clock_gettime_nsec_np(clock: u32) -> u64;
    pub fn kill(pid: c_int, signal: c_int) -> c_int;
}
