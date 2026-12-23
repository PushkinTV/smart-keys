//! GNOME. В Wayland текущее окно и раскладку оболочка показывает только своим расширениям,
//! поэтому рассказывает о них наше — `packaging/linux/gnome`. В сеансе Xorg их показывает
//! X-сервер, но раскладку оболочка держит сама и чужое переключение тут же отменяет.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use serde::Deserialize;
use zbus::blocking::{connection, Connection, MessageIterator, Proxy};
use zbus::message::Type;
use zbus::MatchRule;

use smart_keys::system::{app_id, GNOME_HELPER};

use super::desktop::{Desktop, Unknown};
use super::layouts::Names;
use super::link::{Focus, ToKeyboard, Wire};
use super::wayland::NEVER_MS;
use super::x11::{source_of, X11};

const EXTENSION: &str = "smart-keys@pushkintv.github.io";
const EXTENSIONS: &str = "org.gnome.Shell.Extensions";
/// Оболочка могла зависнуть: ждать её до бесконечности незачем.
const PATIENCE: Duration = Duration::from_secs(1);

struct Gnome {
    bus: Connection,
    keyboard: Wire,
    /// Расширение на связи.
    present: AtomicBool,
    /// Человек знает, что вместе с нашим включатся и остальные расширения.
    warned: AtomicBool,
}

/// То, что рассказывает расширение.
#[derive(Default, Deserialize)]
struct State {
    /// Раскладки в том порядке, в каком их выбрал человек: `us`, `ru+phonetic`.
    layouts: Vec<String>,
    current: usize,
    model: String,
    options: Vec<String>,
    delay: Option<u64>,
    window: u64,
    names: Vec<String>,
    fullscreen: bool,
    private: bool,
    /// Оболочка видит нашу клавиатуру.
    keyboard: bool,
    /// Расширение прощается.
    #[serde(default)]
    off: bool,
}

impl State {
    fn focus(&self) -> Focus {
        let (window, fullscreen, private) = (self.window, self.fullscreen, self.private);
        Focus { window, app: app_id(&self.names), fullscreen, private }
    }

    fn keymaps(&self) -> Vec<String> {
        let keymap = |id: &String| {
            let (layout, variant) = id.split_once('+').unwrap_or((id, ""));
            let (model, options) = (self.model.clone(), self.options.join(","));
            Names { model, layout: layout.into(), variant: variant.into(), options }.keymap()
        };
        self.layouts.iter().map(|id| keymap(id).filter(|_| !id.is_empty()).unwrap_or_default()).collect()
    }
}

pub fn connect(keyboard: Wire, on_xorg: bool) -> Result<Arc<dyn Desktop>, String> {
    match shell_version().map(|version| is_too_old(&version)) {
        Ok(false) => {}
        // Budgie и ещё некоторые называют себя GNOME, но оболочка у них своя.
        Err(_) if on_xorg => return Ok(X11::connect(keyboard)?),
        _ => return Ok(Arc::new(Unknown)),
    }
    let bus = connection::Builder::session().and_then(|bus| bus.method_timeout(PATIENCE).build());
    let bus = bus.map_err(|why| format!("нет связи с GNOME: {why}"))?;
    let shell = Gnome { bus, keyboard: keyboard.clone(), present: false.into(), warned: false.into() };
    if on_xorg {
        return Ok(Arc::new(OnXorg { server: X11::connect(keyboard)?, shell }));
    }
    Ok(Arc::new(shell))
}

/// Сразу после входа оболочка занята и отвечает не сразу, поэтому ждём её, сколько нужно.
fn shell_version() -> zbus::Result<String> {
    let bus = Connection::session()?;
    Proxy::new(&bus, "org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell")?.get_property("ShellVersion")
}

/// В GNOME 45 расширения стали писать по-другому, и в прежних наше не запустится.
fn is_too_old(version: &str) -> bool {
    version.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_some_and(|major| major < 45)
}

impl Gnome {
    fn helper(&self) -> zbus::Result<Proxy<'_>> {
        Proxy::new(&self.bus, GNOME_HELPER.0, GNOME_HELPER.1, GNOME_HELPER.2)
    }

    fn state(&self) -> zbus::Result<String> {
        self.helper()?.call("State", &())
    }

    fn set_source(&self, index: usize) {
        let _ = self.helper().and_then(|helper| helper.call_noreply("SetLayout", &(index as u32,)));
    }

    fn follow(&self, changed: &dyn Fn()) -> zbus::Result<()> {
        let (shell, path, interface) = GNOME_HELPER;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(shell)?
            .path(path)?
            .interface(interface)?
            .member("Changed")?
            .build();
        let news = MessageIterator::for_match_rule(rule, &self.bus, None)?;
        let mut last = State::default();
        if let Ok(text) = self.state() {
            self.hear(&text, &mut last, changed);
        }
        for message in news {
            if let Ok(text) = message?.body().deserialize::<String>() {
                self.hear(&text, &mut last, changed);
            }
        }
        Ok(())
    }

    fn hear(&self, text: &str, last: &mut State, changed: &dyn Fn()) {
        let Ok(state) = serde_json::from_str::<State>(text) else { return };
        let send = |message| self.keyboard.send(&message);
        let first = last.layouts.is_empty();
        if first || state.delay != last.delay {
            send(ToKeyboard::RepeatDelay(state.delay.unwrap_or(NEVER_MS)));
        }
        if first || state.focus() != last.focus() {
            send(ToKeyboard::Focus(state.focus()));
        }
        if (&state.layouts, &state.model, &state.options) != (&last.layouts, &last.model, &last.options) {
            send(ToKeyboard::Keymap { keymaps: state.keymaps(), current: state.current, can_switch: true });
        } else if state.current != last.current {
            send(ToKeyboard::Layout(state.current));
        }
        if state.keyboard && !last.keyboard {
            send(ToKeyboard::Ready);
        }
        let present = !state.off;
        *last = state;
        if self.present.swap(present, Ordering::Relaxed) != present && present {
            changed();
        }
    }

    fn extensions(&self) -> zbus::Result<Proxy<'_>> {
        Proxy::new(&self.bus, "org.gnome.Shell", "/org/gnome/Shell", EXTENSIONS)
    }

    /// Выключены все расширения разом. Так решил человек или сам GNOME: он поступает так, если
    /// упал сразу после входа.
    fn all_are_off(&self) -> bool {
        self.extensions().is_ok_and(|all| all.get_property("UserExtensionsEnabled").is_ok_and(|on: bool| !on))
    }

    fn turn_all_on(&self) -> zbus::Result<()> {
        Ok(self.extensions()?.set_property("UserExtensionsEnabled", true)?)
    }

    /// Просит оболочку включить расширение. `false` — она о нём ещё не знает: новые
    /// расширения она ищет, только когда человек входит в систему.
    fn enable(&self) -> zbus::Result<bool> {
        self.extensions()?.call("EnableExtension", &(EXTENSION,))
    }
}

impl Desktop for Gnome {
    fn watch(&self, changed: &dyn Fn()) {
        let _ = self.follow(changed);
    }

    fn set_layout(&self, index: usize) {
        self.set_source(index);
    }

    /// О нашей клавиатуре расширение расскажет само.
    fn welcome(&self) {}

    fn needs(&self) -> Option<&'static str> {
        let present = self.present.load(Ordering::Relaxed) || self.state().is_ok();
        (!present).then_some("gnome_extension")
    }

    fn repair(&self) -> Option<&'static str> {
        if self.all_are_off() {
            // Чужие расширения включаем только с его ведома.
            if !self.warned.swap(true, Ordering::Relaxed) {
                return Some("В GNOME выключены все расширения разом. Нажмите ещё раз, и они включатся вместе с нашим.");
            }
            let _ = self.turn_all_on();
        }
        if !self.enable().unwrap_or(false) {
            enable_later();
            return Some("GNOME увидит расширение, когда вы выйдете из системы и войдёте снова.");
        }
        for _ in 0..20 {
            self.needs()?;
            sleep(Duration::from_millis(100));
        }
        Some("GNOME не смог включить расширение. Возможно, поможет новая версия SmartKeys.")
    }
}

struct OnXorg {
    server: Arc<X11>,
    shell: Gnome,
}

impl Desktop for OnXorg {
    fn watch(&self, _changed: &dyn Fn()) {
        self.server.watch();
    }

    fn set_layout(&self, index: usize) {
        let state = self.shell.state().ok().and_then(|text| serde_json::from_str::<State>(&text).ok());
        let Some(state) = state else { return };
        self.server.let_desktop_grab();
        self.shell.set_source(source_of(index, state.current));
    }

    fn welcome(&self) {
        self.server.welcome();
    }

    fn needs(&self) -> Option<&'static str> {
        self.shell.needs()
    }

    fn repair(&self) -> Option<&'static str> {
        self.shell.repair()
    }
}

/// Записывает расширение в число включённых: оболочка прочитает это при следующем входе.
fn enable_later() {
    let gsettings = |args: &[&str]| Command::new("gsettings").args(args).output().ok();
    let key = ["org.gnome.shell", "enabled-extensions"];
    let Some(now) = gsettings(&["get", key[0], key[1]]) else { return };
    if let Some(list) = with_extension(&String::from_utf8_lossy(&now.stdout)) {
        gsettings(&["set", key[0], key[1], &list]);
    }
}

/// Список, как его пишет `gsettings`: `['a', 'b']` или `@as []`. `None` — мы в нём уже есть.
fn with_extension(list: &str) -> Option<String> {
    let inside = list.trim().trim_start_matches("@as").trim().strip_prefix('[')?.strip_suffix(']')?;
    let own = format!("'{EXTENSION}'");
    if inside.contains(&own) {
        return None;
    }
    let others = if inside.is_empty() { String::new() } else { format!("{inside}, ") };
    Some(format!("[{others}{own}]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_the_enabled_extensions() {
        let own = format!("'{EXTENSION}'");
        assert_eq!(with_extension("@as []\n").unwrap(), format!("[{own}]"));
        assert_eq!(with_extension("['a@b', 'c@d']\n").unwrap(), format!("['a@b', 'c@d', {own}]"));
        assert_eq!(with_extension(&format!("['a@b', {own}]\n")), None);
        assert_eq!(with_extension(""), None, "gsettings нечего сказать — ничего и не меняем");
    }

    #[test]
    fn old_gnome_is_recognised() {
        assert_eq!(["42.9", "43.6", "45.0", "46.2", "50.rc", "51.alpha", ""].map(is_too_old), [
            true, true, false, false, false, false, false
        ]);
    }

    #[test]
    fn layouts_are_built_from_what_the_shell_says() {
        let state = r#"{"layouts":["us","ru+phonetic",""],"current":1,"model":"pc105+inet","options":["compose:ralt"],
            "delay":null,"window":3,"names":["org.gnome.TextEditor"],"fullscreen":false,"private":true,"keyboard":false}"#;
        let state: State = serde_json::from_str(state).unwrap();
        let keymaps = state.keymaps();
        assert_eq!(keymaps.len(), 3);
        assert!(keymaps[0].contains("English") && keymaps[1].contains("Russian (phonetic)"));
        assert_eq!(keymaps[2], "", "китайский ввод: место за ним остаётся");
        let focus = state.focus();
        assert_eq!((focus.window, focus.app.as_deref(), focus.private), (3, Some("org.gnome.texteditor"), true));
    }
}
