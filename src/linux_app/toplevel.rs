//! Какое окно впереди — у рабочих столов, которые рассказывают об окнах панелям задач
//! (протокол wlr-foreign-toplevel-management).
//!
//! Впереди всегда не больше одного. Когда клавиатуру берёт меню запуска или экран
//! блокировки, впереди нет никого: им протокол не показывают, и трогать их нельзя.

use std::collections::HashMap;
use std::error::Error;

use smart_keys::system::app_id;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};

use super::link::Focus;

#[derive(Default)]
struct Window {
    /// Номера объектов достаются новым окнам от закрытых, поэтому ведём свои.
    number: u64,
    name: String,
    active: bool,
    fullscreen: bool,
}

#[derive(Default)]
struct Windows {
    open: HashMap<ObjectId, Window>,
    count: u64,
}

impl Windows {
    fn focus(&self) -> Focus {
        let mut active = self.open.values().filter(|w| w.active);
        match (active.next(), active.next()) {
            (Some(w), None) => {
                Focus { window: w.number, app: app_id(&[&w.name]), fullscreen: w.fullscreen, private: false }
            }
            _ => nowhere(),
        }
    }
}

/// Неизвестно где: не вмешиваться.
pub fn nowhere() -> Focus {
    Focus { private: true, ..Focus::default() }
}

/// Зовёт `tell` сразу и при каждой перемене. Возвращается, когда рабочего стола больше нет.
pub fn watch(mut tell: impl FnMut(Focus)) -> Result<(), Box<dyn Error>> {
    let desktop = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Windows>(&desktop)?;
    let _manager: ZwlrForeignToplevelManagerV1 = globals.bind(&queue.handle(), 1..=3, ())?;
    let mut windows = Windows::default();
    let mut told = nowhere();
    loop {
        // Одно окно теряет клавиатуру, другое получает — и обе новости приходят вместе.
        queue.blocking_dispatch(&mut windows)?;
        let focus = windows.focus();
        if focus != told {
            tell(focus.clone());
            told = focus;
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Windows {
    fn event(
        windows: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            windows.count += 1;
            windows.open.insert(toplevel.id(), Window { number: windows.count, ..Window::default() });
        }
    }

    event_created_child!(Windows, ZwlrForeignToplevelManagerV1, [
        manager::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Windows {
    fn event(
        windows: &mut Self,
        toplevel: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, handle::Event::Closed) {
            windows.open.remove(&toplevel.id());
            return toplevel.destroy();
        }
        let Some(window) = windows.open.get_mut(&toplevel.id()) else { return };
        match event {
            handle::Event::AppId { app_id } => window.name = app_id,
            handle::Event::State { state } => {
                let (all, _) = state.as_chunks();
                let is = |wanted: handle::State| all.contains(&(wanted as u32).to_ne_bytes());
                window.active = is(handle::State::Activated);
                window.fullscreen = is(handle::State::Fullscreen);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Windows {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
