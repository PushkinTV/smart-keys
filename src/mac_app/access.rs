//! Разрешение «Универсальный доступ»: узнать, есть ли оно, попросить о нём и вовремя
//! отпустить клавиатуру.
//!
//! Перехватчик, у которого забрали разрешение, нажатия и щелчки по-прежнему видит, но дальше
//! него macOS их не пускает: клавиатура и мышь молчат у всех программ. А мы можем об этом и не
//! узнать: если забрали его не переключателем в настройках, macOS 26 до самого выхода отвечает
//! программе по-старому. Правду знает только новый процесс, поэтому спрашиваем через копию
//! самих себя.

use std::cell::Cell;
use std::process::Command;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use smart_keys::system;

use super::ffi::*;
use super::{later, now_ms, start_tap, stop_tap, tell_panel, tray, with_state, IDLE_MS, PASSED_MS, SEEN_MS, TAP};

/// С такими ключами программа отвечает на один вопрос и выходит.
const HAS_ACCESS: &str = "--has-access";
const ASK_ACCESS: &str = "--ask-access";

/// «Системные настройки».
const SETTINGS: &str = "com.apple.systempreferences";

/// Как часто смотреть, не забрали ли разрешение.
const WATCH_MS: u64 = 1000;
/// Через сколько переспросить, если список программ с ним изменился: новое значение видно
/// не сразу.
const AGAIN_MS: u64 = 2000;
/// За столько нажатие точно доходит от перехватчика до программ.
const ARRIVE_MS: u64 = 300;
/// На столько могут расходиться наше время нажатия и время macOS.
const CLOCK_MS: u64 = 50;

thread_local! {
    /// Номер последнего вопроса: ответ на более ранний уже ничего не значит.
    static ASKED: Cell<u32> = const { Cell::new(0) };
    /// Номер последнего вопроса, на который ответили.
    static ANSWERED: Cell<u32> = const { Cell::new(0) };
}

/// Ответ, если программу запустили только ради вопроса.
pub fn answer() -> Option<bool> {
    match std::env::args().nth(1)?.as_str() {
        HAS_ACCESS => Some(has_access()),
        ASK_ACCESS => {
            let yes = NSNumber::new_bool(true);
            let options: Retained<NSDictionary<NSString, NSNumber>> =
                NSDictionary::from_slices(&[unsafe { kAXTrustedCheckOptionPrompt }], &[&*yes]);
            Some(unsafe { AXIsProcessTrustedWithOptions(options.cast_unchecked::<AnyObject, AnyObject>()) } != 0)
        }
        _ => None,
    }
}

/// То, что знает эта копия. Правда — только сразу после запуска.
pub fn has_access() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Спрашивает у новой копии. Не вышло спросить — считаем, что разрешения нет.
fn ask_copy(question: &str) -> bool {
    std::env::current_exe()
        .and_then(|own| Command::new(own).arg(question).status())
        .is_ok_and(|answer| answer.success())
}

/// Узнаёт правду и ведёт себя по ней. Спрашиваем в стороне: пока ждали бы ответа,
/// клавиатура стояла бы у всех программ.
fn check() {
    let number = ASKED.get().wrapping_add(1);
    ASKED.set(number);
    std::thread::spawn(move || {
        let trusted = ask_copy(HAS_ACCESS);
        later(0, move || {
            if ASKED.get() == number {
                ANSWERED.set(number);
                set(trusted);
            }
        });
    });
}

/// То же, но сначала отпускает клавиатуру. Нажатие, которое в этот миг проходит через
/// перехватчик, может пропасть, поэтому просто так это не делаем.
pub fn renew() {
    stop_tap();
    check();
}

/// Список программ с разрешением изменился.
pub fn on_changed() {
    renew();
    later(AGAIN_MS, check);
}

/// Следит за разрешением, пока программа работает. macOS сообщает, только если щёлкнули
/// переключателем в настройках, а о кнопке «−» под списком и о командах молчит.
pub fn watch() {
    later(WATCH_MS, watch);
    if is_in_settings() {
        // Настройки могут стоять открытыми и ночь, а каждый вопрос — это запуск программы.
        let is_idle = now_ms().saturating_sub(SEEN_MS.get()) > IDLE_MS;
        if !is_idle && ANSWERED.get() == ASKED.get() {
            check();
        }
        return;
    }
    // Каждое нажатие проверяем один раз: его могла забрать себе и другая программа.
    let passed = PASSED_MS.take();
    if !has_arrived(passed) {
        // Может быть, оно ещё в пути.
        later(ARRIVE_MS, move || {
            if !has_arrived(passed) {
                check();
            }
        });
    }
}

/// Нажатие, которое перехватчик в это время пропустил, дошло до программ — или дошло более
/// позднее.
fn has_arrived(passed: u64) -> bool {
    let last = |kind| {
        let ago = unsafe { CGEventSourceSecondsSinceLastEventType(SESSION, kind) } * 1000.0;
        now_ms().saturating_sub(ago as u64)
    };
    last(KEY_DOWN).max(last(LEFT_DOWN)) + CLOCK_MS >= passed
}

fn is_in_settings() -> bool {
    let front = NSWorkspace::sharedWorkspace().frontmostApplication();
    front.and_then(|app| system::app_id(&app)).as_deref() == Some(SETTINGS)
}

/// Раз в `round_ms` спрашивает и без причины: вдруг что-то прошло мимо [`watch`]. Перехватчику,
/// который стоит без дела, это не нужно.
pub fn on_round(round_ms: u64) {
    if TAP.get().is_null() || now_ms().saturating_sub(SEEN_MS.get()) < round_ms {
        check();
    }
}

pub fn set(trusted: bool) {
    let has = trusted && (!TAP.get().is_null() || start_tap());
    if !trusted {
        stop_tap();
    }
    let had = with_state(|st| std::mem::replace(&mut st.has_access, has));
    if had != Some(has) {
        tray::update();
        tell_panel();
    }
}

/// Просит macOS добавить нас в список и открывает его. Включить нас там может только сам
/// человек.
pub fn ask() {
    std::thread::spawn(|| {
        if ask_copy(HAS_ACCESS) {
            return later(0, || set(true));
        }
        // Подпись у каждой версии своя. После обновления в списке остаётся строка от прежней:
        // переключатель включён, а разрешения нет. Пока она там, новую macOS не добавит.
        let _ = system::forget_accessibility();
        ask_copy(ASK_ACCESS);
        later(0, || {
            system::open_accessibility_settings();
        });
    });
}
