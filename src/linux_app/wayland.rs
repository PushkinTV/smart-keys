//! То, что в Wayland рассказывает любой рабочий стол: карта клавиш и повтор зажатых. Какая
//! из раскладок карты выбрана, он говорит только текущему окну, поэтому об этом узнаём
//! отдельно, у каждого по-своему.

use std::error::Error;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::mpsc::channel;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};

/// Повтор клавиш выключен: сколько ни держи, символ один.
pub const NEVER_MS: u64 = u32::MAX as u64;

pub enum Told {
    /// Карта клавиш текстом, все раскладки в ней.
    Keymap(String),
    /// Через сколько миллисекунд повторяется зажатая клавиша.
    RepeatDelay(u64),
}

struct Ear<T> {
    tell: T,
    keyboard: Option<WlKeyboard>,
}

fn open<T: FnMut(Told) + 'static>(tell: T) -> Result<(EventQueue<Ear<T>>, Ear<T>), Box<dyn Error>> {
    let desktop = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Ear<T>>(&desktop)?;
    let _seat: WlSeat = globals.bind(&queue.handle(), 4..=7, ())?;
    Ok((queue, Ear { tell, keyboard: None }))
}

/// Зовёт `tell` сразу и при каждой перемене. Возвращается, когда рабочего стола больше нет.
pub fn listen<T: FnMut(Told) + 'static>(tell: T) -> Result<(), Box<dyn Error>> {
    let (mut queue, mut ear) = open(tell)?;
    loop {
        queue.blocking_dispatch(&mut ear)?;
    }
}

/// Карта клавиш, которая действует прямо сейчас.
pub fn keymap() -> Result<String, Box<dyn Error>> {
    let (tell, told) = channel();
    let (mut queue, mut ear) = open(move |news| drop(tell.send(news)))?;
    // Сначала рабочий стол скажет, что клавиатура есть, и только на вопрос о ней — какая.
    for _ in 0..2 {
        queue.roundtrip(&mut ear)?;
    }
    let keymaps = told.try_iter().filter_map(|news| if let Told::Keymap(text) = news { Some(text) } else { None });
    keymaps.last().ok_or_else(|| "клавиатуры нет".into())
}

impl<T: FnMut(Told) + 'static> Dispatch<WlSeat, ()> for Ear<T> {
    fn event(ear: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
        // Клавиатуры может ещё не быть, а просить о том, чего нет, нельзя.
        if !has.contains(Capability::Keyboard) {
            ear.keyboard.take().filter(|k| k.version() >= 3).iter().for_each(WlKeyboard::release);
        } else if ear.keyboard.is_none() {
            ear.keyboard = Some(seat.get_keyboard(queue, ()));
        }
    }
}

impl<T: FnMut(Told) + 'static> Dispatch<WlKeyboard, ()> for Ear<T> {
    fn event(ear: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } => {
                let mut text = vec![0; size as usize];
                // Место чтения в файле общее для всех программ, поэтому читаем с начала.
                if File::from(fd).read_exact_at(&mut text, 0).is_ok() {
                    (ear.tell)(Told::Keymap(String::from_utf8_lossy(&text).trim_end_matches('\0').to_string()));
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                let delay = if rate > 0 { delay.max(0) as u64 } else { NEVER_MS };
                (ear.tell)(Told::RepeatDelay(delay));
            }
            _ => {}
        }
    }
}

impl<T: FnMut(Told) + 'static> Dispatch<WlRegistry, GlobalListContents> for Ear<T> {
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
