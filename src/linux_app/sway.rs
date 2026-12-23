//! Sway. О клавиатурах он рассказывает через свой сокет, об окнах — как панелям задач.
//!
//! Раскладки у каждой клавиатуры свои, и человек мог выбрать их только для одной, по
//! имени. Печатает же он через нашу, поэтому ей достаётся всё, что было у его клавиатуры.

use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{env, fs, io, iter, thread};

use serde::Deserialize;
use serde_json::Value;
use smart_keys::system::sway::{ask, news, COMMAND, INPUTS};

use super::desktop::Desktop;
use super::evdev::KEYBOARD_NAME;
use super::layouts::names_in;
use super::link::{Focus, ToKeyboard, Wire};
use super::wayland::{self, Told};
use super::{toplevel, xwayland};

/// Пока раскладки человека неизвестны, смотрим снова с такими промежутками.
const RETRY: Duration = Duration::from_secs(1);

pub fn connect(keyboard: Wire) -> Result<Arc<dyn Desktop>, String> {
    ask(INPUTS, "").map_err(|why| format!("нет связи с sway: {why}"))?;
    follow_windows(keyboard.clone());
    follow_repeat(keyboard.clone());
    Ok(Arc::new(Sway { keyboard, known: Mutex::default() }))
}

pub fn follow_repeat(keyboard: Wire) {
    thread::spawn(move || {
        drop(wayland::listen(move |news| {
            if let Told::RepeatDelay(ms) = news {
                keyboard.send(&ToKeyboard::RepeatDelay(ms));
            }
        }))
    });
}

struct Sway {
    keyboard: Wire,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// Что знает клавиатурный процесс; пусто — он ещё ждёт.
    keymap: String,
    layout: Option<usize>,
    /// Наша клавиатура появилась, и раскладки на ней уже те, что нужны.
    met: bool,
    /// Карта клавиатуры человека.
    his: String,
    /// Какую карту мы дали своей клавиатуре и какой она после этого стала.
    given: Option<(String, String)>,
}

impl Desktop for Sway {
    fn watch(&self, _changed: &dyn Fn()) {
        let Ok(news) = news(r#"["input"]"#) else { return };
        let (tell, inbox) = channel();
        thread::spawn(move || news.map_while(|news| tell.send(news).ok()).for_each(drop));
        self.settle();
        loop {
            let started = self.known.lock().is_ok_and(|known| !known.keymap.is_empty());
            // Новости приходят пачками, а посмотреть хватит один раз.
            let news: Vec<Value> = match inbox.recv_timeout(if started { Duration::MAX } else { RETRY }) {
                Ok(first) => iter::once(first).chain(inbox.try_iter()).collect(),
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let devices = with_letters();
            let is = |news: &Value, changes: &[&str]| {
                let name = news["input"]["name"].as_str().unwrap_or_default();
                changes.iter().any(|c| news["change"] == *c)
                    && (name == KEYBOARD_NAME || devices.iter().any(|d| d == name))
            };
            if !started || news.iter().any(|news| is(news, &["added", "removed", "xkb_keymap"])) {
                self.settle();
            } else if news.iter().any(|news| is(news, &["xkb_layout"])) {
                self.look();
            }
        }
    }

    fn set_layout(&self, index: usize) {
        run(&switch("type:keyboard", index));
        // Раскладка могла быть уже нужной. Тогда новостей не будет, а ответа ждут.
        if let Ok(mut known) = self.known.lock() {
            known.layout = None;
        }
        self.look();
    }

    /// Нашу клавиатуру встречает `settle`.
    fn welcome(&self) {}
}

impl Sway {
    /// Сверяет нашу клавиатуру с клавиатурой человека. Пока нашей нет, запоминает, что
    /// было: новая клавиатура может и сбить раскладку.
    fn settle(&self) -> Option<()> {
        let mut known = self.known.lock().ok()?;
        let all = keyboards()?;
        let his = persons(&all, &with_letters());
        let wanted = his.and_then(|his| his.keymap(&known.his));
        let own = all.iter().find(|k| k.is_own());
        let is_new = own.is_some() && !known.met;
        known.met = own.is_some();
        let Some(own) = own else {
            known.his = wanted?;
            let keymap = known.his.clone();
            self.tell(&mut known, keymap, his?.current);
            return Some(());
        };
        let layout = known.layout.filter(|_| is_new).unwrap_or(own.current);
        if let (Some(his), Some(wanted)) = (his, wanted) {
            own.repeat_like(his);
            let pair = (wanted, own.keymap(&known.keymap).unwrap_or_default());
            // Второй раз то же самое не даём: если sway понял карту по-своему, лучше не станет.
            if pair.0 != pair.1 && known.given.as_ref() != Some(&pair) {
                let _ = own.take_keymap(&pair.0);
                known.given = Some((pair.0.clone(), own_now()?.keymap(&known.keymap).unwrap_or_default()));
            }
            known.his = pair.0;
        }
        run(&switch(&own.identifier, layout));
        let own = own_now()?;
        let keymap = own.keymap(&known.keymap).unwrap_or_default();
        self.tell(&mut known, keymap, own.current);
        if is_new {
            self.keyboard.send(&ToKeyboard::Ready);
        }
        Some(())
    }

    fn tell(&self, known: &mut Known, keymap: String, layout: usize) {
        if keymap != known.keymap {
            let keymaps = vec![keymap.clone()];
            self.keyboard.send(&ToKeyboard::Keymap { keymaps, current: layout, can_switch: true });
            known.keymap = keymap;
        } else if known.layout != Some(layout) {
            self.keyboard.send(&ToKeyboard::Layout(layout));
        }
        known.layout = Some(layout);
    }

    /// Смотрит, какая раскладка выбрана сейчас. Самим новостям не верим: пока мы их читали,
    /// всё могло смениться ещё раз.
    fn look(&self) -> Option<()> {
        let mut known = self.known.lock().ok()?;
        let all = keyboards()?;
        let own = all.iter().find(|k| k.is_own());
        // Наша клавиатура только что появилась: раскладка, возможно, сбита, запоминать её рано.
        if own.is_some() != known.met {
            return None;
        }
        let current = own.or_else(|| persons(&all, &with_letters()))?.current;
        let keymap = known.keymap.clone();
        self.tell(&mut known, keymap, current);
        Some(())
    }
}

// ── Клавиатуры ──────────────────────────────────────────────────────────────

/// Клавиатура, как её описывает sway.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Keyboard {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    identifier: String,
    #[serde(rename = "xkb_layout_names")]
    layouts: Vec<Option<String>>,
    #[serde(rename = "xkb_active_layout_index")]
    current: usize,
    repeat_delay: i64,
    repeat_rate: i64,
}

fn keyboards() -> Option<Vec<Keyboard>> {
    let all: Vec<Keyboard> = serde_json::from_value(ask(INPUTS, "").ok()?).ok()?;
    Some(all.into_iter().filter(|k| k.kind == "keyboard").collect())
}

fn own_now() -> Option<Keyboard> {
    keyboards()?.into_iter().find(Keyboard::is_own)
}

fn run(command: &str) {
    // Не вышло — увидим это, когда спросим, что получилось.
    let _ = ask(COMMAND, command);
}

fn switch(device: &str, layout: usize) -> String {
    format!("input \"{device}\" xkb_switch_layout {layout}")
}

impl Keyboard {
    fn is_own(&self) -> bool {
        self.name == KEYBOARD_NAME
    }

    /// Карта клавиш этой клавиатуры. Рабочий стол показывает карту только той, которой
    /// пользовались последней, поэтому сначала пользуемся этой: меняем на ней раскладку и
    /// сразу возвращаем. С одной раскладкой так не выйдет — тогда годится `before`,
    /// прошлая карта.
    fn keymap(&self, before: &str) -> Option<String> {
        if self.layouts.len() > 1 {
            let other = (self.current + 1) % self.layouts.len();
            run(&[other, self.current].map(|layout| switch(&self.identifier, layout)).join("; "));
        }
        let is_its = |keymap: &String| {
            let names = self.layouts.iter().map(|name| name.as_deref().unwrap_or_default());
            !self.layouts.is_empty() && names.eq(names_in(keymap))
        };
        wayland::keymap().ok().filter(is_its).or_else(|| Some(before.to_string()).filter(is_its))
    }

    fn take_keymap(&self, keymap: &str) -> io::Result<()> {
        let folder = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?).join("smart-keys");
        fs::create_dir_all(&folder)?;
        let file = folder.join("keymap.xkb");
        fs::write(&file, keymap)?;
        run(&format!("input \"{}\" xkb_file \"{}\"", self.identifier, file.display()));
        Ok(())
    }

    fn repeat_like(&self, other: &Keyboard) {
        let (delay, rate) = (other.repeat_delay, other.repeat_rate);
        if (self.repeat_delay, self.repeat_rate) != (delay, rate) {
            let device = &self.identifier;
            run(&format!("input \"{device}\" repeat_delay {delay}; input \"{device}\" repeat_rate {rate}"));
        }
    }
}

/// Клавиатура человека. Кнопка питания и наушники для sway тоже клавиатуры, но раскладок
/// для них никто не выбирал.
fn persons<'a>(all: &'a [Keyboard], with_letters: &[String]) -> Option<&'a Keyboard> {
    let mut real = all.iter().filter(|k| !k.is_own() && with_letters.contains(&k.name));
    let first = real.clone().next();
    real.find(|k| k.layouts.len() > 1).or(first)
}

/// Имена подключённых устройств, на которых есть все буквы.
pub fn with_letters() -> Vec<String> {
    names_with_letters(&fs::read_to_string("/proc/bus/input/devices").unwrap_or_default())
}

fn names_with_letters(devices: &str) -> Vec<String> {
    /// Клавиши от Q до P, от A до L и от Z до M: каждой — бит с её номером.
    const LETTERS: u64 = 0x3ff << 16 | 0x1ff << 30 | 0x7f << 44;
    let name = |device: &str| {
        let line = |start| device.lines().find_map(|line| line.strip_prefix(start));
        let keys = u64::from_str_radix(line("B: KEY=")?.split(' ').next_back()?, 16).ok()?;
        let name = line("N: Name=")?.trim_matches('"').to_string();
        (keys & LETTERS == LETTERS).then_some(name)
    };
    devices.split("\n\n").filter_map(name).collect()
}

// ── Окна ────────────────────────────────────────────────────────────────────

/// Куда идут нажатия: в окно или в меню, которое открыто поверх него.
struct Attention {
    keyboard: Wire,
    window: Focus,
    menus: Vec<u32>,
}

impl Attention {
    fn window_changed(&mut self, window: Focus) {
        // Человек перешёл в другое окно: меню, если и осталось открытым, клавиатуру отдало.
        if window.window != self.window.window {
            self.menus.clear();
        }
        self.window = window;
        self.tell();
    }

    fn menu_changed(&mut self, menu: xwayland::Menu) {
        match menu {
            xwayland::Menu::Opened(id) => self.menus.push(id),
            xwayland::Menu::Closed(id) => self.menus.retain(|m| *m != id),
            xwayland::Menu::AllClosed => self.menus.clear(),
        }
        self.tell();
    }

    fn tell(&self) {
        let private = self.window.private || !self.menus.is_empty();
        self.keyboard.send(&ToKeyboard::Focus(Focus { private, ..self.window.clone() }));
    }
}

fn follow_windows(keyboard: Wire) {
    let attention = Attention { keyboard, window: toplevel::nowhere(), menus: Vec::new() };
    let attention = Arc::new(Mutex::new(attention));
    let shared = attention.clone();
    thread::spawn(move || {
        let change = |window| drop(shared.lock().map(|mut a| a.window_changed(window)));
        let _ = toplevel::watch(change);
        // Больше об окнах не расскажут, а последнее могло и закрыться.
        change(toplevel::nowhere());
    });
    thread::spawn(move || {
        xwayland::watch(|menu| drop(attention.lock().map(|mut a| a.menu_changed(menu))));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICES: &str = "I: Bus=0019 Vendor=0000 Product=0001 Version=0000\nN: Name=\"Power Button\"\n\
        H: Handlers=kbd event0 \nB: EV=3\nB: KEY=10000000000000 0\n\n\
        I: Bus=0011 Vendor=0001 Product=0001 Version=ab41\nN: Name=\"AT Translated Set 2 keyboard\"\n\
        H: Handlers=sysrq kbd event1 leds \nB: EV=120013\nB: KEY=402000000 3803078f800d001 feffffdfffefffff fffffffffffffffe\n\n\
        I: Bus=0003 Vendor=046d Product=c52b Version=0111\nN: Name=\"Мышь \"Быстрая\"\"\nB: KEY=ffff0000 0 0 0 0\n\n";

    fn keyboard(name: &str, layouts: &[&str]) -> Keyboard {
        let layouts = layouts.iter().map(|l| Some(l.to_string())).collect();
        Keyboard { name: name.to_string(), layouts, ..Keyboard::default() }
    }

    #[test]
    fn a_keyboard_is_a_device_with_letters() {
        assert_eq!(names_with_letters(DEVICES), ["AT Translated Set 2 keyboard"]);
        assert!(names_with_letters("").is_empty());
    }

    #[test]
    fn the_persons_keyboard_is_found() {
        let with_letters = ["Ноутбук", "Настольная", KEYBOARD_NAME].map(String::from);
        let find = |all: &[Keyboard]| persons(all, &with_letters).map(|k| k.name.clone());
        let button = || keyboard("Power Button", &["English (US)", "German"]);
        let own = || keyboard(KEYBOARD_NAME, &["English (US)", "Russian"]);
        assert_eq!(find(&[button(), own()]), None);
        let one = || keyboard("Ноутбук", &["English (US)"]);
        let two = || keyboard("Настольная", &["English (US)", "Russian"]);
        assert_eq!(find(&[button(), own(), one()]).as_deref(), Some("Ноутбук"));
        assert_eq!(find(&[own(), one(), two()]).as_deref(), Some("Настольная"), "раскладки выбирали для неё");
    }

    #[test]
    fn keyboards_are_read_from_what_sway_says() {
        let all = r#"[{"type":"pointer","name":"Mouse","identifier":"1:2:Mouse","scroll_factor":1.0},
            {"type":"keyboard","name":"AT","identifier":"1:1:AT","repeat_delay":600,"repeat_rate":25,
            "xkb_layout_names":["English (US)",null],"xkb_active_layout_index":1,"xkb_active_layout_name":null}]"#;
        let all: Vec<Keyboard> = serde_json::from_str(all).unwrap();
        assert_eq!((all[1].kind.as_str(), all[1].current, all[1].repeat_delay), ("keyboard", 1, 600));
        assert_eq!(all[1].layouts, [Some("English (US)".to_string()), None]);
    }

    #[test]
    fn a_menu_over_a_window_is_not_the_window() {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut attention =
            Attention { keyboard: Wire::new(ours), window: toplevel::nowhere(), menus: Vec::new() };
        let mut hear = || {
            let mut buf = [0; 1000];
            let n = theirs.read(&mut buf).unwrap();
            match serde_json::from_slice(&buf[..n]).unwrap() {
                ToKeyboard::Focus(focus) => (focus.window, focus.private),
                other => panic!("{other:?}"),
            }
        };
        let window = |window| Focus { window, ..Focus::default() };
        attention.window_changed(window(1));
        assert_eq!(hear(), (1, false));
        attention.menu_changed(xwayland::Menu::Opened(7));
        assert_eq!(hear(), (1, true));
        attention.window_changed(Focus { fullscreen: true, ..window(1) });
        assert_eq!(hear(), (1, true), "меню всё ещё поверх");
        attention.menu_changed(xwayland::Menu::Closed(7));
        assert_eq!(hear(), (1, false));
        attention.menu_changed(xwayland::Menu::Opened(8));
        assert_eq!(hear(), (1, true));
        attention.window_changed(window(2));
        assert_eq!(hear(), (2, false), "клавиатура ушла в другое окно");
        attention.window_changed(toplevel::nowhere());
        assert_eq!(hear(), (0, true));
    }
}
