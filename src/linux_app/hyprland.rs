//! Hyprland. О клавиатурах и окнах он рассказывает через свои сокеты, а о том, что
//! клавиатуру взяло меню запуска, — нет: впереди, судя по всему, по-прежнему окно.
//!
//! Видно только, какие слои сейчас открыты: панель, обои, уведомления, меню. Кому из них
//! нужна клавиатура, не сказано. Поэтому безобидными считаем лишь те, о которых это
//! известно точно, а пока открыт любой другой — не вмешиваемся.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{iter, thread};

use serde::Deserialize;
use serde_json::Value;
use smart_keys::system::app_id;
use smart_keys::system::hyprland::{ask, news, run};

use super::desktop::{Desktop, Unknown};
use super::evdev::KEYBOARD_NAME;
use super::layouts::{names_in, Names};
use super::link::{Focus, ToKeyboard, Wire};
use super::sway::{follow_repeat, with_letters};
use super::toplevel::nowhere;
use super::{wayland, xwayland};

/// Слои, которым клавиатура не нужна никогда: панель, обои, уведомления, громкость.
const SILENT: [&str; 6] = ["hyprpaper", "mpvpaper", "notifications", "swayosd", "wallpaper", "waybar"];
/// Тоже обои, но эти программы к своему имени ещё что-нибудь дописывают.
const WALLPAPERS: [&str; 3] = ["awww-daemon", "swww-daemon", "wpaperd-"];
/// Меню столько открытым не держат. Значит, это оболочка рабочего стола, и в ней нам не
/// разобраться.
const LONG: Duration = Duration::from_secs(60);
/// Через сколько смотрим снова, пока что-то неизвестно.
const RETRY: Duration = Duration::from_secs(1);

pub fn connect(keyboard: Wire) -> Result<Arc<dyn Desktop>, String> {
    // Без этого ответа окно не отличить от экрана блокировки над ним, а старые версии его
    // не дают.
    if ask("locked").is_err() {
        return Ok(Arc::new(Unknown));
    }
    follow_repeat(keyboard.clone());
    let desktop = Arc::new(Hyprland { keyboard, known: Mutex::default(), is_strange: AtomicBool::new(false) });
    let own = desktop.clone();
    thread::spawn(move || own.follow_layouts());
    Ok(desktop)
}

struct Hyprland {
    keyboard: Wire,
    known: Mutex<Known>,
    is_strange: AtomicBool,
}

#[derive(Default)]
struct Known {
    /// Что знает клавиатурный процесс; пусто — он ещё ждёт.
    keymap: String,
    layout: Option<usize>,
    /// Из каких раскладок собрана эта карта.
    rules: Rules,
    /// Наша клавиатура появилась, и раскладки на ней уже те, что нужны.
    met: bool,
}

enum News {
    Event(String, String),
    Menu(xwayland::Menu),
    End,
}

impl Desktop for Hyprland {
    /// Следит за окнами и больше ни за чем: следующие нажатия будут уже для нового окна, и
    /// знать об этом надо сразу.
    fn watch(&self, changed: &dyn Fn()) {
        let Ok(news) = news() else { return };
        let (tell, inbox) = channel();
        let menus = tell.clone();
        thread::spawn(move || xwayland::watch(|menu| drop(menus.send(News::Menu(menu)))));
        thread::spawn(move || {
            news.map_while(|(event, about)| tell.send(News::Event(event, about)).ok()).for_each(drop);
            drop(tell.send(News::End));
        });
        let Ok(layers) = ask("layers") else { return };
        let mut attention = Attention::new(self.keyboard.clone(), layers_in(&layers));
        attention.look();
        loop {
            match inbox.recv_timeout(attention.patience()) {
                Ok(News::Event(event, about)) => attention.hear(&event, &about),
                Ok(News::Menu(menu)) => attention.menu_changed(menu),
                Err(RecvTimeoutError::Timeout) => attention.check(),
                Ok(News::End) | Err(RecvTimeoutError::Disconnected) => return,
            }
            let is_strange = attention.is_strange();
            if self.is_strange.swap(is_strange, Ordering::Relaxed) != is_strange {
                changed();
            }
        }
    }

    fn set_layout(&self, index: usize) {
        switch(index);
        // Раскладка могла быть уже нужной. Тогда новостей не будет, а ответа ждут.
        if let Ok(mut known) = self.known.lock() {
            known.layout = None;
        }
        self.settle(false);
    }

    /// Нашу клавиатуру встречает `settle`.
    fn welcome(&self) {}

    fn needs(&self) -> Option<&'static str> {
        self.is_strange.load(Ordering::Relaxed).then_some("layer")
    }
}

impl Hyprland {
    fn follow_layouts(&self) {
        let Ok(news) = news() else { return };
        let (tell, inbox) = channel();
        thread::spawn(move || news.map_while(|(event, _)| tell.send(event).ok()).for_each(drop));
        self.settle(true);
        loop {
            let started = self.known.lock().is_ok_and(|known| !known.keymap.is_empty());
            // Новости приходят пачками, а посмотреть хватит один раз.
            let news: Vec<String> = match inbox.recv_timeout(if started { Duration::MAX } else { RETRY }) {
                Ok(first) => iter::once(first).chain(inbox.try_iter()).collect(),
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let has = |event: &str| news.iter().any(|e| e == event);
            let reread = !started || has("configreloaded");
            if reread || has("activelayout") {
                self.settle(reread);
            }
        }
    }

    /// Сверяет нашу клавиатуру с клавиатурой человека: раскладки на ней должны быть те же,
    /// и выбрана — та же. `reread` — карта могла смениться и при тех же раскладках.
    fn settle(&self, reread: bool) -> Option<()> {
        let mut known = self.known.lock().ok()?;
        let all = keyboards()?;
        let his = persons(&all, &with_letters());
        let own = all.iter().find(|k| k.is_own());
        let is_new = own.is_some() && !known.met;
        // Пока нашей нет, запоминаем, что было: новой достались бы раскладки из общих
        // настроек, а человек мог выбрать их только для своей, по имени.
        let mut used = own.or(his)?.clone();
        let other = his.filter(|his| his.rules != used.rules);
        // Сменить раскладку человек мог и на своей клавиатуре — сочетанием, назначенным ей.
        let mut both = [Some(used.current), his.map(|his| his.current)].into_iter().flatten();
        let layout = match known.layout {
            // Наша только что появилась или потеряла раскладки: какая на ней, ещё не важно.
            Some(layout) if is_new || other.is_some() => layout,
            Some(layout) => both.find(|current| *current != layout).unwrap_or(layout),
            None => used.current,
        };
        if let Some(his) = other {
            used.take(&his.rules);
            used = used.now()?;
        }
        let keymap = if reread || is_new || used.rules != known.rules { used.keymap() } else { None };
        let keymap = keymap.or_else(|| Some(known.keymap.clone()).filter(|k| !k.is_empty()))?;
        known.rules = used.rules.clone();
        if used.current != layout || his.is_some_and(|his| his.current != layout) {
            switch(layout);
        }
        self.tell(&mut known, keymap, used.now()?.current);
        known.met = own.is_some();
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
}

// ── Клавиатуры ──────────────────────────────────────────────────────────────

/// Раскладки клавиатуры, как они записаны в настройках.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Rules {
    rules: String,
    model: String,
    layout: String,
    variant: String,
    options: String,
}

/// Клавиатура, как её описывает Hyprland.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Keyboard {
    name: String,
    #[serde(flatten)]
    rules: Rules,
    #[serde(rename = "active_layout_index")]
    current: usize,
    #[serde(rename = "active_keymap")]
    current_name: String,
    /// Ею пользовались последней.
    main: bool,
}

fn keyboards() -> Option<Vec<Keyboard>> {
    serde_json::from_value(ask("devices").ok()?["keyboards"].take()).ok()
}

/// Раскладка у клавиатур одна на всех: у каждой она своя, но человек печатает через нашу, а
/// переключает, бывает, и на своей.
fn switch(layout: usize) {
    // Не вышло — увидим это, когда спросим, что получилось.
    let _ = run(&format!("switchxkblayout all {layout}"));
}

impl Keyboard {
    /// Название Hyprland переделывает, а одинаковые нумерует.
    fn is_called(&self, device: &str) -> bool {
        let name = device.replace([' ', ',', '\n'], "-").to_ascii_lowercase();
        self.name.strip_prefix(&name).is_some_and(|rest| {
            rest.is_empty() || rest.strip_prefix('-').is_some_and(|n| n.parse::<u32>().is_ok())
        })
    }

    fn is_own(&self) -> bool {
        self.is_called(KEYBOARD_NAME)
    }

    /// Эта же клавиатура, какая она сейчас.
    fn now(&self) -> Option<Self> {
        keyboards()?.into_iter().find(|k| k.name == self.name)
    }

    /// Карта клавиш этой клавиатуры. Текст карты Hyprland показывает только для той, которой
    /// пользовались последней. Для остальных собираем её сами из тех же названий.
    fn keymap(&self) -> Option<String> {
        let is_its = |keymap: &String| names_in(keymap).get(self.current) == Some(&self.current_name);
        let Rules { model, layout, variant, options, .. } = self.rules.clone();
        let shown = || wayland::keymap().ok().filter(|_| self.main).filter(is_its);
        shown().or_else(|| Names { model, layout, variant, options }.keymap().filter(is_its))
    }

    fn take(&self, rules: &Rules) {
        let Rules { rules, model, layout, variant, options } = rules;
        let settings =
            [("rules", rules), ("model", model), ("layout", layout), ("variant", variant), ("options", options)];
        for (name, value) in settings {
            // Просьбу без значения Hyprland не поймёт, а для пустого у него есть свой знак.
            let value = if value.is_empty() { "[[EMPTY]]" } else { value };
            let _ = run(&format!("keyword device[{}]:kb_{name} {value}", self.name));
        }
    }
}

/// Клавиатура человека. Кнопка питания и наушники для Hyprland тоже клавиатуры, но раскладок
/// для них никто не выбирал.
fn persons<'a>(all: &'a [Keyboard], with_letters: &[String]) -> Option<&'a Keyboard> {
    let mut real = all.iter().filter(|k| !k.is_own() && with_letters.iter().any(|device| k.is_called(device)));
    let first = real.clone().next();
    real.find(|k| k.rules.layout.contains(',')).or(first)
}

// ── Окна ────────────────────────────────────────────────────────────────────

/// Куда идут нажатия: в окно или, возможно, в то, что открыто поверх него.
struct Attention {
    keyboard: Wire,
    window: Focus,
    is_locked: bool,
    /// Имя, которым называет себя окно: сменить его оно может и на ходу.
    class: String,
    /// Окно работает через X11. Такие меню запуска для Hyprland — тоже окна.
    is_x11: bool,
    menus: Vec<u32>,
    /// Открытые слои, которым может быть нужна клавиатура.
    layers: Vec<String>,
    /// С каких пор открыт хотя бы один из них.
    since: Instant,
    told: Option<Focus>,
}

impl Attention {
    fn new(keyboard: Wire, layers: Vec<String>) -> Self {
        let (window, since) = (nowhere(), Instant::now());
        let (class, menus) = (String::new(), Vec::new());
        Self { keyboard, window, is_locked: false, class, is_x11: false, menus, layers, since, told: None }
    }

    fn hear(&mut self, event: &str, about: &str) {
        match event {
            // Обе новости о текущем окне приходят и тогда, когда у него сменился только заголовок.
            "activewindow" if about.strip_prefix(&self.class).is_some_and(|rest| rest.starts_with(',')) => {}
            "activewindowv2" if u64::from_str_radix(about, 16) == Ok(self.window.window) => {}
            "activewindow" | "activewindowv2" | "fullscreen" => self.look(),
            "openlayer" if may_take_keyboard(about) => {
                if self.layers.is_empty() {
                    self.since = Instant::now();
                }
                self.layers.push(about.to_string());
                self.tell();
            }
            "closelayer" => {
                if let Some(place) = self.layers.iter().position(|layer| layer == about) {
                    self.layers.remove(place);
                }
                self.tell();
            }
            _ => {}
        }
    }

    fn menu_changed(&mut self, menu: xwayland::Menu) {
        match menu {
            xwayland::Menu::Opened(id) => self.menus.push(id),
            xwayland::Menu::Closed(id) => self.menus.retain(|m| *m != id),
            xwayland::Menu::AllClosed => self.menus.clear(),
        }
        self.tell();
    }

    /// Спрашивает, какое окно впереди. Экран блокировки окном не считается: впереди под ним
    /// остаётся прежнее.
    fn look(&mut self) {
        self.is_locked = !ask("locked").is_ok_and(|answer| answer["locked"] == false);
        let window = ask("activewindow").ok().filter(|_| !self.is_locked);
        self.is_x11 = window.as_ref().is_some_and(|w| w["xwayland"] == true);
        self.class = window.as_ref().and_then(|w| w["class"].as_str()).unwrap_or_default().to_string();
        self.window = window.as_ref().and_then(focus_on).unwrap_or_else(nowhere);
        self.tell();
    }

    /// Смотрит то, о чём могли и не сказать. После блокировки клавиатура возвращается к
    /// прежнему окну молча, а слой мог закрыться, пока мы только подключались.
    fn check(&mut self) {
        if self.is_locked {
            self.look();
        }
        if let Ok(open) = ask("layers") {
            let open = layers_in(&open);
            self.layers.retain(|layer| open.contains(layer));
            self.tell();
        }
    }

    fn patience(&self) -> Duration {
        let is_known = self.layers.is_empty() || self.is_strange();
        if is_known && !self.is_locked { Duration::MAX } else { RETRY }
    }

    fn is_strange(&self) -> bool {
        !self.layers.is_empty() && self.since.elapsed() > LONG
    }

    fn tell(&mut self) {
        let is_menu = !self.layers.is_empty() || self.is_x11 && !self.menus.is_empty();
        let focus = Focus { private: self.window.private || is_menu, ..self.window.clone() };
        if self.told.as_ref() != Some(&focus) {
            self.keyboard.send(&ToKeyboard::Focus(focus.clone()));
            self.told = Some(focus);
        }
    }
}

fn may_take_keyboard(layer: &str) -> bool {
    !SILENT.contains(&layer) && !WALLPAPERS.iter().any(|name| layer.starts_with(name))
}

/// Открытые слои, которым может быть нужна клавиатура, — на всех мониторах.
fn layers_in(all: &Value) -> Vec<String> {
    let monitors = all.as_object().into_iter().flatten().filter_map(|(_, monitor)| monitor["levels"].as_object());
    let layers = monitors.flatten().filter_map(|(_, level)| level.as_array()).flatten();
    let names = layers.map(|layer| layer["namespace"].as_str().unwrap_or_default());
    names.filter(|name| may_take_keyboard(name)).map(String::from).collect()
}

fn focus_on(window: &Value) -> Option<Focus> {
    /// Развёрнуто на весь экран, а не просто во всё место, что оставила панель.
    const FULLSCREEN: u64 = 2;
    let address = window["address"].as_str()?.strip_prefix("0x")?;
    Some(Focus {
        window: u64::from_str_radix(address, 16).ok()?,
        app: app_id(&[window["class"].as_str()?]),
        fullscreen: window["fullscreen"].as_u64().is_some_and(|mode| mode & FULLSCREEN != 0),
        private: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    fn keyboard(name: &str, layout: &str) -> Keyboard {
        let rules = Rules { layout: layout.to_string(), ..Rules::default() };
        Keyboard { name: name.to_string(), rules, ..Keyboard::default() }
    }

    #[test]
    fn keyboards_are_read_from_what_hyprland_says() {
        let said = r#"{"address":"0x1","name":"at-translated-set-2-keyboard","rules":"","model":"","layout":"us,ru",
            "variant":"","options":"grp:alt_shift_toggle","active_layout_index":1,"active_keymap":"Russian",
            "capsLock":false,"numLock":false,"main":true}"#;
        let k: Keyboard = serde_json::from_str(said).unwrap();
        assert_eq!((k.rules.layout.as_str(), k.rules.options.as_str()), ("us,ru", "grp:alt_shift_toggle"));
        assert_eq!((k.current, k.current_name.as_str(), k.main), (1, "Russian", true));
        assert!(k.keymap().is_some_and(|text| names_in(&text) == ["English (US)", "Russian"]));
        assert!(Keyboard { current_name: "German".to_string(), main: false, ..k }.keymap().is_none());
    }

    #[test]
    fn the_persons_keyboard_is_found() {
        let with_letters = ["Keychron K2, Pro", "Ноутбук", KEYBOARD_NAME].map(String::from);
        let find = |all: &[Keyboard]| persons(all, &with_letters).map(|k| k.name.clone());
        let own = || keyboard("smartkeys-virtual-keyboard", "us,ru");
        assert!(own().is_own() && keyboard("smartkeys-virtual-keyboard-1", "us").is_own());
        assert_eq!(find(&[keyboard("power-button", "us,de"), own()]), None);
        assert_eq!(find(&[own(), keyboard("Ноутбук", "us")]).as_deref(), Some("Ноутбук"));
        let all = [keyboard("Ноутбук", "us"), keyboard("keychron-k2--pro-1", "us,ru")];
        assert_eq!(find(&all).as_deref(), Some("keychron-k2--pro-1"), "раскладки выбирали для неё");
        assert_eq!(find(&[keyboard("keychron-k2--pro-mouse", "us")]), None);
    }

    #[test]
    fn layers_that_never_need_a_keyboard_are_ignored() {
        let layer = |name: &str| format!(r#"{{"address":"0x1","x":0,"y":0,"w":9,"h":9,"namespace":"{name}","pid":1}}"#);
        let level = |names: &[&str]| names.iter().map(|name| layer(name)).collect::<Vec<_>>().join(",");
        let all = format!(
            r#"{{"DP-1":{{"levels":{{"0":[{}],"1":[],"2":[{}],"3":[{}]}}}},"HDMI-A-1":{{"levels":{{"0":[{}]}}}}}}"#,
            level(&["hyprpaper", "awww-daemon"]),
            level(&["waybar", "rofi"]),
            level(&["notifications"]),
            level(&["wpaperd-HDMI-A-1", "quickshell"]),
        );
        assert_eq!(layers_in(&serde_json::from_str(&all).unwrap()), ["rofi", "quickshell"]);
        assert!(layers_in(&Value::Null).is_empty());
    }

    #[test]
    fn a_window_in_front_is_described() {
        let window = |mode| serde_json::json!({ "address": "0x55d0c0de", "class": "Foot", "fullscreen": mode });
        let focus = focus_on(&window(1)).unwrap();
        assert_eq!((focus.window, focus.app.as_deref(), focus.fullscreen), (0x55d0c0de, Some("foot"), false));
        assert!(focus_on(&window(2)).unwrap().fullscreen);
        assert_eq!(focus_on(&serde_json::json!({})), None, "впереди никого");
    }

    #[test]
    fn whatever_may_have_taken_the_keyboard_is_private() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.set_nonblocking(true).unwrap();
        let mut attention = Attention::new(Wire::new(ours), Vec::new());
        attention.window = Focus { window: 7, ..Focus::default() };
        attention.class = "foot".to_string();
        let mut hear = || {
            let mut buf = [0; 1000];
            let n = theirs.read(&mut buf).ok()?;
            match serde_json::from_slice(&buf[..n]).unwrap() {
                ToKeyboard::Focus(focus) => Some((focus.window, focus.private)),
                other => panic!("{other:?}"),
            }
        };
        attention.hear("openlayer", "waybar");
        attention.hear("openlayer", "rofi");
        assert_eq!(hear(), Some((7, true)));
        attention.hear("activewindow", "foot,заголовок, и длинный");
        attention.hear("activewindowv2", "7");
        attention.hear("closelayer", "waybar");
        assert_eq!(hear(), None, "сменился только заголовок окна под меню");
        attention.hear("closelayer", "rofi");
        assert_eq!(hear(), Some((7, false)));
        attention.menu_changed(xwayland::Menu::Opened(1));
        assert_eq!(hear(), None, "впереди окно Wayland");
        attention.is_x11 = true;
        attention.menu_changed(xwayland::Menu::Opened(2));
        assert_eq!(hear(), Some((7, true)));
        attention.menu_changed(xwayland::Menu::AllClosed);
        assert_eq!(hear(), Some((7, false)));
        assert_eq!(attention.patience(), Duration::MAX);
        attention.is_locked = true;
        assert_eq!(attention.patience(), RETRY, "о разблокировке не скажут");
    }

    #[test]
    fn a_shell_that_is_always_open_is_reported() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let mut attention = Attention::new(Wire::new(ours), vec!["quickshell".to_string()]);
        assert_eq!((attention.is_strange(), attention.patience()), (false, RETRY));
        attention.since = Instant::now().checked_sub(LONG * 2).unwrap();
        assert_eq!((attention.is_strange(), attention.patience()), (true, Duration::MAX));
        attention.hear("closelayer", "quickshell");
        assert!(!attention.is_strange());
    }
}
