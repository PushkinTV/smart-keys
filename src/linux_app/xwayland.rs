//! Меню запуска, которые работают через X11: dmenu, старые rofi.
//!
//! Их окна мимо оконного менеджера, и о том, что клавиатура ушла к ним, в Wayland не
//! говорит никто: впереди, судя по всему, по-прежнему прошлое окно. Видит их сам Xwayland.

use std::error::Error;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;
use std::{env, fs};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt, EventMask, MapState, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

use super::evdev::Watch;

// Окна таких видов рабочий стол показывает, но клавиатуру им не отдаёт.
x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_COMBO,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DND,
        _NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
        _NET_WM_WINDOW_TYPE_MENU,
        _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_SPLASH,
        _NET_WM_WINDOW_TYPE_TOOLTIP,
        _NET_WM_WINDOW_TYPE_UTILITY,
    }
}

pub enum Menu {
    Opened(Window),
    Closed(Window),
    /// Xwayland закончил работу, и все его окна вместе с ним.
    AllClosed,
}

/// Зовёт `tell`, когда такое окно забирает клавиатуру и когда закрывается.
pub fn watch(tell: impl Fn(Menu)) {
    if env::var_os("DISPLAY").is_none_or(|v| v.is_empty()) {
        return;
    }
    loop {
        wait_for_start();
        let _ = follow(&tell);
        tell(Menu::AllClosed);
        sleep(Duration::from_secs(1));
    }
}

/// Xwayland запускается, когда его впервые о чём-то спросят. Спросив первыми, мы запустили
/// бы его зря, поэтому ждём, пока он понадобится кому-то ещё.
fn wait_for_start() {
    let Some(file) = program("Xwayland") else { return };
    let Ok(watch) = Watch::new(&file, libc::IN_OPEN) else { return };
    while !is_running("Xwayland") {
        if watch.wait().is_err() {
            return;
        }
        // Файл открыли, а своё имя программа получит чуть позже. Или не получит: могли
        // открыть и просто почитать.
        for _ in 0..40 {
            if is_running("Xwayland") {
                return;
            }
            sleep(Duration::from_millis(50));
        }
    }
}

fn program(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|folder| folder.join(name)).find(|file| file.is_file())
}

fn is_running(name: &str) -> bool {
    let names = fs::read_dir("/proc").into_iter().flatten().flatten();
    names.filter_map(|process| fs::read_to_string(process.path().join("comm")).ok()).any(|n| n.trim_end() == name)
}

fn follow(tell: &impl Fn(Menu)) -> Result<(), Box<dyn Error>> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atoms = Atoms::new(&conn)?.reply()?;
    let news = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
    conn.change_window_attributes(root, &news)?;
    for window in conn.query_tree(root)?.reply()?.children {
        if takes_keyboard(&conn, &atoms, window) {
            tell(Menu::Opened(window));
        }
    }
    loop {
        match conn.wait_for_event()? {
            Event::MapNotify(e) if takes_keyboard(&conn, &atoms, e.window) => tell(Menu::Opened(e.window)),
            Event::UnmapNotify(e) => tell(Menu::Closed(e.window)),
            Event::DestroyNotify(e) => tell(Menu::Closed(e.window)),
            _ => {}
        }
    }
}

/// Решает так же, как сам рабочий стол. Окно могло уже закрыться: тогда и решать нечего.
fn takes_keyboard(conn: &RustConnection, atoms: &Atoms, window: Window) -> bool {
    let about = conn.get_window_attributes(window).ok().and_then(|answer| answer.reply().ok());
    let is_menu = about.is_some_and(|w| {
        w.override_redirect && w.map_state != MapState::UNMAPPED && w.class != WindowClass::INPUT_ONLY
    });
    let kinds = || conn.get_property(false, window, atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, 0, 64).ok()?.reply().ok();
    let without_keyboard = [
        atoms._NET_WM_WINDOW_TYPE_COMBO,
        atoms._NET_WM_WINDOW_TYPE_DESKTOP,
        atoms._NET_WM_WINDOW_TYPE_DND,
        atoms._NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
        atoms._NET_WM_WINDOW_TYPE_MENU,
        atoms._NET_WM_WINDOW_TYPE_NOTIFICATION,
        atoms._NET_WM_WINDOW_TYPE_POPUP_MENU,
        atoms._NET_WM_WINDOW_TYPE_SPLASH,
        atoms._NET_WM_WINDOW_TYPE_TOOLTIP,
        atoms._NET_WM_WINDOW_TYPE_UTILITY,
    ];
    is_menu && !kinds().is_some_and(|k| k.value32().into_iter().flatten().any(|kind| without_keyboard.contains(&kind)))
}
