//! Рабочие столы на X11: раскладки держит сам X-сервер, а о текущем окне рассказывает оконный
//! менеджер. Свои порядки только у GNOME и Cinnamon: переключать раскладку надо через них.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceType};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ModMask, NotifyMode, PropMode, Window,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use smart_keys::system::{app_id, class_names};

use super::evdev::KEYBOARD_NAME;
use super::keyboard::now_ms;
use super::link::{Focus, ToKeyboard, Wire};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _XKB_RULES_NAMES,
    }
}

type Reply<T> = Result<T, x11rb::errors::ReplyError>;

/// Столько даём рабочему столу, чтобы переключить раскладку.
const SWITCH_MS: u64 = 300;
/// Оболочки GNOME и Cinnamon кладут в карту клавиш столько раскладок сразу.
const IN_KEYMAP: usize = 3;

/// Номер раскладки среди всех, что выбрал человек, по её месту в карте клавиш.
pub fn source_of(group: usize, current: usize) -> usize {
    current / IN_KEYMAP * IN_KEYMAP + group
}

pub struct X11 {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    keyboard: Wire,
    /// Клавиатура, какой она была до появления нашей.
    before: Before,
    /// Номер нашей, когда она уже в порядке.
    own: AtomicU16,
    /// Когда рабочий стол последний раз просили переключить раскладку.
    asked: AtomicU64,
}

struct Before {
    /// Карта клавиш целиком — вместе с тем, что человек поменял в ней сам.
    keymap: String,
    symbols: u32,
    /// Через сколько и как часто повторяется зажатая клавиша.
    repeat: (u16, u16),
    names: Vec<u8>,
}

fn core() -> u16 {
    xkb::ID::USE_CORE_KBD.into()
}

impl X11 {
    pub fn connect(keyboard: Wire) -> Result<Arc<Self>, String> {
        let open = || -> Result<Self, Box<dyn std::error::Error>> {
            let (conn, screen) = x11rb::connect(None)?;
            conn.xkb_use_extension(1, 0)?.reply()?;
            conn.xinput_xi_query_version(2, 0)?.reply()?;
            let root = conn.setup().roots[screen].root;
            let atoms = Atoms::new(&conn)?.reply()?;
            let chosen = chosen_keyboard(&conn)?;
            let controls = conn.xkb_get_controls(chosen)?.reply()?;
            let names = conn.get_property(false, root, atoms._XKB_RULES_NAMES, AtomEnum::STRING, 0, 1024)?.reply()?;
            let before = Before {
                keymap: keymap_of(chosen).unwrap_or_default(),
                symbols: symbols_of(&conn, chosen)?,
                repeat: (controls.repeat_delay, controls.repeat_interval),
                names: names.value,
            };
            Ok(Self { conn, root, atoms, keyboard, before, own: AtomicU16::new(0), asked: AtomicU64::new(0) })
        };
        open().map(Arc::new).map_err(|why| format!("нет связи с X-сервером: {why}"))
    }

    pub fn set_layout(&self, index: usize) {
        let none = ModMask::default();
        let group = xkb::Group::from(index.min(3) as u8);
        let _ = self.conn.xkb_latch_lock_state(core(), none, none, true, group, none, false, 0);
        let _ = self.conn.flush();
    }

    /// Рабочий стол сейчас переключит раскладку сам и на это время задержит нажатия у себя.
    pub fn let_desktop_grab(&self) {
        self.asked.store(now_ms(), Ordering::Relaxed);
    }

    fn is_switching(&self) -> bool {
        now_ms().saturating_sub(self.asked.load(Ordering::Relaxed)) < SWITCH_MS
    }

    /// Живёт, пока жив X-сервер.
    pub fn watch(&self) {
        let _ = self.follow();
    }

    fn follow(&self) -> Result<(), Box<dyn std::error::Error>> {
        let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.change_window_attributes(self.root, &watch)?;
        let (state, controls) = (xkb::StatePart::GROUP_STATE, repeat_keys());
        let wanted = xkb::SelectEventsAux {
            state_notify: Some(xkb::SelectEventsAuxStateNotify { affect_state: state, state_details: state }),
            controls_notify: Some(xkb::SelectEventsAuxControlsNotify {
                affect_ctrls: controls,
                ctrl_details: controls,
            }),
            ..Default::default()
        };
        self.select(core(), xkb::MapPart::default(), &wanted)?;
        self.tell_repeat(self.before.repeat.0);
        self.tell_keymap(self.before.keymap.clone())?;
        let (mut window, mut private) = (0, false);
        // Рабочий стол переключает раскладку и держит пока все нажатия у себя.
        let mut is_held = false;
        // Раскладка уже новая, но клавиатурный процесс об этом ещё не знает.
        let mut turned = None;
        self.look_at(&mut window)?;
        loop {
            match self.conn.wait_for_event()? {
                Event::PropertyNotify(e) if e.window == self.root && e.atom == self.atoms._NET_ACTIVE_WINDOW => {
                    self.look_at(&mut window)?;
                    (private, is_held) = (false, false);
                }
                Event::PropertyNotify(e)
                    if e.window == window
                        && (e.atom == self.atoms._NET_WM_STATE || e.atom == u32::from(AtomEnum::WM_CLASS)) =>
                {
                    self.tell_focus(window, private)?;
                }
                // Клавиатуру целиком забрал кто-то один: блокировка экрана, запрос пароля,
                // открытое меню.
                Event::FocusOut(e) if e.event == window && e.mode == NotifyMode::GRAB => {
                    is_held = self.is_switching();
                    if !is_held {
                        private = true;
                        self.tell_focus(window, private)?;
                    }
                }
                Event::FocusIn(e) if e.event == window && e.mode == NotifyMode::UNGRAB => {
                    (private, is_held) = (false, false);
                    self.tell_focus(window, private)?;
                }
                Event::XkbStateNotify(e) => turned = Some(u8::from(e.group).into()),
                Event::XkbControlsNotify(_) => {
                    let controls = self.conn.xkb_get_controls(core())?.reply()?;
                    self.tell_repeat(controls.repeat_delay);
                }
                Event::XkbNewKeyboardNotify(e) => self.keymap_changed(e.device_id)?,
                Event::XkbMapNotify(e) => self.keymap_changed(e.device_id)?,
                _ => {}
            }
            // Нажатия, которые рабочий стол держал у себя, он отдаёт все разом, и служба ввода
            // их путает. Поэтому печатать ещё рано, даже если раскладка уже новая.
            if let Some(layout) = turned.take_if(|_| !is_held) {
                self.keyboard.send(&ToKeyboard::Layout(layout));
            }
        }
    }

    fn select(&self, device: u16, map: xkb::MapPart, wanted: &xkb::SelectEventsAux) -> Reply<()> {
        let nothing = xkb::EventType::default();
        self.conn.xkb_select_events(device, nothing, nothing, map, map, wanted)?;
        self.conn.flush()?;
        Ok(())
    }

    fn tell_repeat(&self, delay: u16) {
        self.keyboard.send(&ToKeyboard::RepeatDelay(delay.into()));
    }

    /// Человек поменял раскладки. Смотрим только на свою клавиатуру: печатает он теперь ею,
    /// а у общей карта переписывается заново после каждого щелчка мышью.
    fn keymap_changed(&self, device: u8) -> Reply<()> {
        if u16::from(device) != self.own.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.tell_keymap(keymap_of(device.into()).unwrap_or_default())
    }

    fn tell_keymap(&self, keymap: String) -> Reply<()> {
        let group = self.conn.xkb_get_state(core())?.reply()?.group;
        let current = u8::from(group).into();
        self.keyboard.send(&ToKeyboard::Keymap { keymaps: vec![keymap], current, can_switch: true });
        Ok(())
    }

    /// Узнаёт, какое окно теперь впереди, и начинает следить за ним.
    fn look_at(&self, window: &mut Window) -> Reply<()> {
        let active = self
            .conn
            .get_property(false, self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, 0, 1)?
            .reply()?
            .value32()
            .and_then(|mut ids| ids.next())
            .unwrap_or(0);
        if active != 0 {
            // За старым окном следить не перестаём: событий от него почти нет, а окно
            // могло уже и закрыться.
            let mask = EventMask::PROPERTY_CHANGE | EventMask::FOCUS_CHANGE;
            self.conn.change_window_attributes(active, &ChangeWindowAttributesAux::new().event_mask(mask))?;
        }
        *window = active;
        self.tell_focus(active, false)
    }

    fn tell_focus(&self, window: Window, private: bool) -> Reply<()> {
        // Окно могло закрыться, пока мы спрашивали: тогда просто ничего не узнаем.
        let class = self
            .conn
            .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?
            .reply()
            .map_or_else(|_| Vec::new(), |r| r.value);
        let fullscreen = self
            .conn
            .get_property(false, window, self.atoms._NET_WM_STATE, AtomEnum::ATOM, 0, 64)?
            .reply()
            .is_ok_and(|r| r.value32().into_iter().flatten().any(|a| a == self.atoms._NET_WM_STATE_FULLSCREEN));
        let focus = Focus { window: window.into(), app: app_id(&class_names(&class)), fullscreen, private };
        self.keyboard.send(&ToKeyboard::Focus(focus));
        Ok(())
    }

    // ── Наша клавиатура ─────────────────────────────────────────────────────

    /// Ждёт, пока X-сервер увидит нашу клавиатуру, и приводит её в порядок.
    ///
    /// Большие рабочие столы настраивают новую клавиатуру сами. Без них она получает одну
    /// английскую раскладку, и всё, что человек выбрал через `setxkbmap`, пропало бы.
    pub fn welcome(&self) {
        for _ in 0..100 {
            if let Some(device) = self.own_device().ok().flatten() {
                sleep(Duration::from_millis(200));
                let _ = self.settle(device);
                break;
            }
            sleep(Duration::from_millis(30));
        }
        self.keyboard.send(&ToKeyboard::Ready);
    }

    fn own_device(&self) -> Reply<Option<u16>> {
        let own = |(id, name): (u16, String)| Some(id).filter(|_| name == KEYBOARD_NAME);
        Ok(keyboards(&self.conn)?.into_iter().find_map(own))
    }

    fn settle(&self, device: u16) -> Reply<()> {
        let before = &self.before;
        if symbols_of(&self.conn, device)? != before.symbols && !before.keymap.is_empty() {
            let display = std::env::var("DISPLAY").unwrap_or_default();
            xkbcomp(&["-i", &device.to_string(), "-", &display], &before.keymap);
            // Заодно сервер забыл и общую запись о раскладках, а её читают индикаторы.
            let (names, kind) = (self.atoms._XKB_RULES_NAMES, AtomEnum::STRING);
            self.conn.change_property8(PropMode::REPLACE, self.root, names, kind, &before.names)?;
        }
        self.set_repeat(device)?;
        let news = xkb::NKNDetail::KEYCODES;
        let wanted = xkb::SelectEventsAux {
            new_keyboard_notify: Some(xkb::SelectEventsAuxNewKeyboardNotify {
                affect_new_keyboard: news,
                new_keyboard_details: news,
            }),
            ..Default::default()
        };
        self.select(device, xkb::MapPart::KEY_SYMS, &wanted)?;
        self.own.store(device, Ordering::Relaxed);
        self.tell_keymap(keymap_of(device).unwrap_or_default())?;
        // Наша клавиатура начинает с первой раскладки, а включена может быть другая. Узнаём её
        // только теперь: пока грузилась карта, человек мог переключиться.
        let group = self.conn.xkb_get_state(core())?.reply()?.group;
        self.set_layout(u8::from(group).into());
        Ok(())
    }

    fn set_repeat(&self, device: u16) -> Reply<()> {
        let (none, no_mods) = (ModMask::default(), xkb::VMod::default());
        let (no_options, no_controls) = (xkb::AXOption::default(), xkb::BoolCtrl::default());
        let (delay, interval) = self.before.repeat;
        self.conn.xkb_set_controls(
            device, none, none, none, none, no_mods, no_mods, no_mods, no_mods, 0, 0, no_options, no_controls,
            no_controls, repeat_keys(), delay, interval, 0, 0, 0, 0, 0, 0, 0, 0, no_controls, no_controls,
            no_options, no_options, &[0; 32],
        )?;
        Ok(())
    }
}

fn repeat_keys() -> xkb::Control {
    u32::from(xkb::BoolCtrl::REPEAT_KEYS).into()
}

/// Номера и названия клавиатур, которые видит X-сервер.
fn keyboards(conn: &RustConnection) -> Reply<Vec<(u16, String)>> {
    let all = conn.xinput_xi_query_device(xinput::Device::ALL)?.reply()?.infos;
    let used = all.into_iter().filter(|d| d.type_ == DeviceType::SLAVE_KEYBOARD && d.enabled);
    Ok(used.map(|d| (d.deviceid, String::from_utf8_lossy(&d.name).into_owned())).collect())
}

/// Клавиатура, раскладки которой выбрал человек. Общая берёт их у той, на которой печатали
/// последней, а сразу после входа в систему не печатали ещё ни на одной.
fn chosen_keyboard(conn: &RustConnection) -> Reply<u16> {
    let shared = symbols_of(conn, core())?;
    let mut real = keyboards(conn)?;
    real.retain(|(_, name)| name != KEYBOARD_NAME && !name.contains("XTEST"));
    let is_same = |(id, _): &(u16, String)| symbols_of(conn, *id).is_ok_and(|symbols| symbols == shared);
    Ok(real.first().filter(|_| !real.iter().any(is_same)).map_or(core(), |(id, _)| *id))
}

/// Имя набора раскладок, который сейчас на клавиатуре.
fn symbols_of(conn: &RustConnection, device: u16) -> Reply<u32> {
    let names = conn.xkb_get_names(device, xkb::NameDetail::SYMBOLS)?.reply()?;
    Ok(names.value_list.symbols_name.unwrap_or(0))
}

/// Карта клавиш этой клавиатуры. Программу, которая её выгружает, X-сервер использует и
/// сам, поэтому она есть всегда.
fn keymap_of(device: u16) -> Option<String> {
    let display = std::env::var("DISPLAY").ok()?;
    xkbcomp(&["-i", &device.to_string(), &display, "-"], "").filter(|text| !text.is_empty())
}

fn xkbcomp(args: &[&str], input: &str) -> Option<String> {
    let mut child = Command::new("xkbcomp")
        .args(["-w", "0"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(input.as_bytes()).ok()?;
    String::from_utf8(child.wait_with_output().ok()?.stdout).ok()
}

#[cfg(test)]
mod tests {
    use super::source_of;

    #[test]
    fn the_fourth_layout_starts_the_second_keymap() {
        assert_eq!([(0, 1), (1, 0), (2, 2), (0, 3), (1, 5), (2, 4)].map(|(group, now)| source_of(group, now)), [
            0, 1, 2, 3, 4, 5
        ]);
    }
}
