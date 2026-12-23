//! Значок в трее и всплывающие сообщения.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::thread;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{MenuItem, ToolTip};
use serde_json::json;
use smart_keys::config::AppMode;
use smart_keys::{icon, known_apps};
use zbus::zvariant::Value;

use super::link::Status;
use super::News;

/// Размеры, из которых рабочий стол выберет подходящий.
const SIZES: [u32; 5] = [16, 22, 24, 32, 48];
const NAME: &str = "SmartKeys";
const PAUSE_MINUTES: u32 = 60;

const MODES: [(AppMode, &str); 3] = [
    (AppMode::Full, "Исправлять всё"),
    (AppMode::ProseOnly, "Только русский текст (код и команды не трогать)"),
    (AppMode::Off, "Ничего не исправлять"),
];

pub struct Tray {
    status: Status,
    /// Что мешает работать; `None` — всё в порядке.
    trouble: Option<&'static str>,
    news: Sender<News>,
}

impl Tray {
    /// Значок появится, когда рабочий стол будет к этому готов: при входе в систему
    /// программы запускаются раньше панели.
    pub fn show(news: Sender<News>) -> Option<Handle<Self>> {
        let tray = Self { status: Status::default(), trouble: None, news };
        // Обычное имя значка — с номером процесса, а он после обновления прежний. Панель Ubuntu
        // приняла бы значок за старый и убрала, поэтому имя у него — сама связь.
        tray.assume_sni_available(true).disable_dbus_name(true).spawn().ok()
    }

    fn is_working(&self) -> bool {
        self.status.on && self.status.ready && self.trouble.is_none()
    }

    fn command(&self, command: serde_json::Value) {
        let _ = self.news.send(News::Command(command.to_string()));
    }

    fn flag(label: &str, name: &'static str, checked: bool) -> MenuItem<Self> {
        CheckmarkItem {
            label: label.into(),
            checked,
            activate: Box::new(move |t: &mut Self| t.command(json!({ "cmd": "flag", "name": name, "on": !checked }))),
            ..Default::default()
        }
        .into()
    }

    fn app_menu(app: &str, mode: AppMode) -> MenuItem<Self> {
        let name = known_apps::find(app).map_or(app, |k| k.name);
        let options = MODES.iter().map(|(_, label)| RadioItem { label: label.to_string(), ..Default::default() });
        let id = app.to_string();
        let choice = RadioGroup {
            selected: MODES.iter().position(|(m, _)| *m == mode).unwrap_or(0),
            select: Box::new(move |t: &mut Self, i| t.command(json!({ "cmd": "mode", "app": id, "mode": MODES[i].0 }))),
            options: options.collect(),
        };
        // Подчёркивание в меню — это буква быстрого доступа.
        let label = format!("В программе {}", name.replace('_', "__"));
        SubMenu { label, submenu: vec![choice.into()], ..Default::default() }.into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "smart-keys".into()
    }

    fn title(&self) -> String {
        NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let look = if self.is_working() { icon::Tray::On } else { icon::Tray::Paused };
        let draw = |size| {
            let mut data = icon::tray(size, look);
            // Рабочий стол ждёт прозрачность первой, а не последней.
            data.chunks_exact_mut(4).for_each(|p| p.rotate_right(1));
            ksni::Icon { width: size as i32, height: size as i32, data }
        };
        SIZES.into_iter().map(draw).collect()
    }

    fn tool_tip(&self) -> ToolTip {
        let title = match self.trouble {
            Some(why) => format!("{NAME} — {why}"),
            None if self.is_working() => format!("{NAME} — работает"),
            None => format!("{NAME} — пауза"),
        };
        ToolTip { title, ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.news.send(News::Show(ksni::current_xdg_activation_token()));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = &self.status;
        let item = |label: &str, activate: fn(&mut Self)| -> MenuItem<Self> {
            StandardItem { label: label.into(), activate: Box::new(activate), ..Default::default() }.into()
        };
        let on = s.on;
        let hotkey = if s.hotkey.is_empty() { String::new() } else { format!("  ({})", s.hotkey) };
        let mut menu = vec![
            item("Настройки…", |t| drop(t.news.send(News::Show(ksni::current_xdg_activation_token())))),
            MenuItem::Separator,
            CheckmarkItem {
                label: format!("Включено{hotkey}"),
                checked: on,
                activate: Box::new(move |t: &mut Self| t.command(json!({ "cmd": "enable", "on": !on }))),
                ..Default::default()
            }
            .into(),
        ];
        if on {
            menu.push(item("Пауза на час", |t| t.command(json!({ "cmd": "pause", "minutes": PAUSE_MINUTES }))));
        }
        menu.push(MenuItem::Separator);
        if let Some((app, mode)) = &s.last_app {
            menu.push(Self::app_menu(app, *mode));
        }
        menu.extend([
            Self::flag("Исправлять опечатки", "autocorrect", s.autocorrect),
            Self::flag("Исправлять слова в чужой раскладке", "layout_switch", s.layout_switch),
            MenuItem::Separator,
            item("Выход", |t| t.command(json!({ "cmd": "quit" }))),
        ]);
        menu
    }
}

/// Меняет значок и меню.
pub fn update(tray: &Handle<Tray>, status: &Status, trouble: Option<&'static str>) {
    tray.update(|t| (t.status, t.trouble) = (status.clone(), trouble));
}

/// Показывает сообщение. Ждать ответа некогда, поэтому в стороне.
pub fn notify(text: String, sound: bool) {
    thread::spawn(move || {
        let show = || -> zbus::Result<()> {
            let bus = zbus::blocking::Connection::session()?;
            let mut hints: HashMap<&str, Value> = HashMap::from([("desktop-entry", "smart-keys".into())]);
            if sound {
                hints.insert("sound-name", "dialog-warning".into());
            } else {
                hints.insert("suppress-sound", true.into());
            }
            let nothing: [&str; 0] = [];
            bus.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(NAME, 0u32, "smart-keys", NAME, text, nothing, hints, -1i32),
            )
            .map(drop)
        };
        let _ = show();
    });
}
