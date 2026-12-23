//! KDE Plasma в Wayland. Раскладками распоряжается KWin и рассказывает о них в D-Bus, а
//! текущее окно показывает только своим сценариям, поэтому о нём рассказывает наш, `kde.js`.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use serde::Deserialize;
use smart_keys::system::{app_id, kwin};
use zbus::blocking::{connection, fdo::DBusProxy, Connection, MessageIterator, Proxy};
use zbus::message::Type;
use zbus::zvariant::OwnedValue;
use zbus::{MatchRule, Message};

use super::desktop::Desktop;
use super::evdev::KEYBOARD_NAME;
use super::link::{Focus, ToKeyboard, Wire};
use super::wayland::{listen, Told};

const KEYBOARD: (&str, &str, &str) = ("org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts");
const DEVICES: &str = "/org/kde/KWin/InputDevice";
/// Обзор всех окон и окон одной программы: там есть строка поиска.
const OVERVIEWS: [&str; 2] = ["overview", "windowview"];
const SCRIPT: &str = "smart-keys";
/// KWin мог зависнуть: ждать его до бесконечности незачем.
const PATIENCE: Duration = Duration::from_secs(1);
/// Столько раз пробуем запустить сценарий.
const TRIES: u32 = 30;

struct Kde {
    bus: Connection,
    keyboard: Wire,
    layout: Mutex<Layout>,
    started: Instant,
    /// Сценарий заговорил.
    heard: AtomicBool,
}

/// Раскладка, о которой мы сказали последней, и сколько раз KWin сообщал о новой.
#[derive(Default)]
struct Layout {
    current: usize,
    news: u64,
}

/// Окно, каким его видит сценарий.
#[derive(Deserialize)]
struct Window {
    id: String,
    /// Имя файла `.desktop`, класс и программа, которая его открыла.
    names: Vec<String>,
    fullscreen: bool,
}

pub fn connect(keyboard: Wire) -> Result<Arc<dyn Desktop>, String> {
    let bus = connection::Builder::session().and_then(|bus| bus.method_timeout(PATIENCE).build());
    let bus = bus.map_err(|why| format!("нет связи с KWin: {why}"))?;
    let (layout, heard) = (Mutex::default(), AtomicBool::new(false));
    Ok(Arc::new(Kde { bus, keyboard, layout, started: Instant::now(), heard }))
}

impl Kde {
    fn send(&self, message: ToKeyboard) {
        self.keyboard.send(&message);
    }

    // ── Раскладки ───────────────────────────────────────────────────────────

    /// Пока её держат, другие о раскладке не говорят: две новости не поменяются местами.
    fn layout(&self) -> MutexGuard<'_, Layout> {
        self.layout.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Раскладка из ответа KWin. Пока спрашивали, могла прийти новость: она свежее.
    fn ask(&self, question: impl FnOnce(&Proxy) -> Option<usize>) -> MutexGuard<'_, Layout> {
        let (service, path, interface) = KEYBOARD;
        let before = self.layout().news;
        let answer = Proxy::new(&self.bus, service, path, interface).ok().and_then(|layouts| question(&layouts));
        let mut layout = self.layout();
        if let Some(index) = answer.filter(|_| layout.news == before) {
            layout.current = index;
        }
        layout
    }

    fn follow_keymap(&self, news: Receiver<Told>) {
        let mut last = String::new();
        for told in news {
            match told {
                Told::RepeatDelay(ms) => self.send(ToKeyboard::RepeatDelay(ms)),
                // Настройки применили заново, но карта та же.
                Told::Keymap(keymap) if keymap == last => {}
                Told::Keymap(keymap) => {
                    last.clone_from(&keymap);
                    let layout = self.ask(current);
                    self.send(ToKeyboard::Keymap { keymaps: vec![keymap], current: layout.current, can_switch: true });
                }
            }
        }
    }

    fn hear_layouts(&self, message: &Message) {
        match message.header().member().map(|name| name.as_str()) {
            Some("layoutChanged") => {
                let Ok(index) = message.body().deserialize::<u32>() else { return };
                let mut layout = self.layout();
                *layout = Layout { current: index as usize, news: layout.news + 1 };
                self.send(ToKeyboard::Layout(layout.current));
            }
            // Настройки применили заново: включена снова первая, а отдельно KWin об этом не
            // говорит.
            Some("layoutListChanged") => {
                let layout = self.ask(current);
                self.send(ToKeyboard::Layout(layout.current));
            }
            _ => {}
        }
    }

    // ── Окна ────────────────────────────────────────────────────────────────

    /// Рабочий стол, может быть, ещё открывается, и KWin занят: пробуем, пока сценарий не
    /// заговорит.
    fn start_script(&self) {
        for _ in 0..TRIES {
            let _ = kwin::start(&self.bus, SCRIPT, include_str!("kde.js"));
            sleep(PATIENCE);
            if self.heard.load(Ordering::Relaxed) {
                return;
            }
        }
    }

    fn hear_script(&self, window: &str) {
        if let Ok(window) = serde_json::from_str(window) {
            self.send(ToKeyboard::Focus(focus(window)));
        }
        if !self.heard.swap(true, Ordering::Relaxed) {
            kwin::remove_file(SCRIPT);
        }
    }

    /// Обзор — не окно: сценарий о нём не узнаёт, и текущим остаётся окно под ним.
    fn shows_overview(&self) -> bool {
        let effects: Option<Vec<String>> = self.property("/Effects", "org.kde.kwin.Effects", "activeEffects");
        effects.is_some_and(|all| all.iter().any(|name| OVERVIEWS.contains(&name.as_str())))
    }

    // ── Наша клавиатура ─────────────────────────────────────────────────────

    fn sees_our_keyboard(&self) -> bool {
        let all: Option<Vec<String>> = self.property(DEVICES, "org.kde.KWin.InputDeviceManager", "devicesSysNames");
        // Новые в конце.
        all.unwrap_or_default().iter().rev().any(|device| {
            let name: Option<String> = self.property(&format!("{DEVICES}/{device}"), "org.kde.KWin.InputDevice", "name");
            name.as_deref() == Some(KEYBOARD_NAME)
        })
    }

    fn property<T: TryFrom<OwnedValue>>(&self, path: &str, interface: &str, name: &str) -> Option<T> {
        let properties = Some("org.freedesktop.DBus.Properties");
        let answer = self.bus.call_method(Some("org.kde.KWin"), path, properties, "Get", &(interface, name)).ok()?;
        answer.body().deserialize::<OwnedValue>().ok()?.try_into().ok()
    }
}

fn current(layouts: &Proxy) -> Option<usize> {
    match layouts.call::<_, _, u32>("getLayout", &()) {
        Ok(index) => Some(index as usize),
        // В Plasma 5 спросить не у кого, пока раскладка одна.
        Err(zbus::Error::MethodError(..)) => Some(0),
        Err(_) => None,
    }
}

/// `None` — впереди нет никакого окна или о нём ничего не узнать.
fn focus(window: Option<Window>) -> Focus {
    let Some(Window { id, names, fullscreen }) = window else {
        return Focus { private: true, ..Focus::default() };
    };
    let mut number = DefaultHasher::new();
    id.hash(&mut number);
    Focus { window: number.finish(), app: app_id(&names), fullscreen, private: false }
}

impl Desktop for Kde {
    fn watch(&self, changed: &dyn Fn()) {
        let messages = MessageIterator::from(&self.bus);
        let (tell, keymaps) = channel();
        thread::scope(|scope| {
            scope.spawn(move || listen(move |told| drop(tell.send(told))).ok());
            scope.spawn(move || {
                let _ = subscribe(&self.bus);
                self.follow_keymap(keymaps);
            });
            scope.spawn(|| self.start_script());
            let mut needs = None;
            for message in messages.map_while(Result::ok) {
                match kwin::told(&self.bus, &message) {
                    Some(window) => self.hear_script(&window),
                    None if message.message_type() == Type::Signal => self.hear_layouts(&message),
                    None => {}
                }
                if needs != self.needs() {
                    needs = self.needs();
                    changed();
                }
            }
        });
    }

    fn set_layout(&self, index: usize) {
        // Раскладка не переключится — и слово в строке поиска останется как набрано.
        if self.shows_overview() {
            return;
        }
        // Если раскладка и так нужная, новости о ней не будет: подтверждением служит ответ.
        let mut done = false;
        let layout = self.ask(|layouts| {
            done = layouts.call("setLayout", &(index as u32,)).unwrap_or(false);
            done.then_some(index)
        });
        if done {
            self.send(ToKeyboard::Layout(layout.current));
        }
    }

    fn welcome(&self) {
        for _ in 0..100 {
            if self.sees_our_keyboard() {
                return self.send(ToKeyboard::Ready);
            }
            sleep(Duration::from_millis(30));
        }
    }

    fn needs(&self) -> Option<&'static str> {
        let silent = !self.heard.load(Ordering::Relaxed) && self.started.elapsed() > 5 * PATIENCE;
        silent.then_some("desktop")
    }
}

fn subscribe(bus: &Connection) -> zbus::Result<()> {
    let (service, path, interface) = KEYBOARD;
    let rule = MatchRule::builder().msg_type(Type::Signal).sender(service)?.path(path)?.interface(interface)?.build();
    Ok(DBusProxy::new(bus)?.add_match_rule(rule)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str) -> Focus {
        focus(serde_json::from_str(text).unwrap())
    }

    #[test]
    fn a_window_is_described_by_the_script() {
        let kate = r#"{"id":"{6b1e}","names":["org.kde.kate","org.kde.kate","kate"],"fullscreen":true}"#;
        let konsole = r#"{"id":"{77aa}","names":["org.kde.konsole","org.kde.konsole","konsole"],"fullscreen":false}"#;
        assert_eq!(seen(kate), seen(kate));
        assert_ne!(seen(kate).window, seen(konsole).window, "другое окно — другой текст");
        assert_eq!((seen(kate).app.as_deref(), seen(kate).fullscreen), (Some("org.kde.kate"), true));
        assert!(!seen(kate).private && !seen(konsole).private);
        assert!(seen("null").private, "окна нет — нажатия идут неизвестно куда");
    }
}
