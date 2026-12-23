//! Разговор двух процессов программы: клавиатурного и того, что на рабочем столе.
//!
//! Строки JSON через пару связанных сокетов. Никто третий к ним не подключится: пару
//! создаёт сама программа до того, как раздвоиться.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use smart_keys::config::{AppConfig, AppMode};

/// Куда сейчас идут нажатия.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    /// Номер окна: другое окно той же программы — это другой текст.
    pub window: u64,
    /// `None` — программу узнать не удалось.
    pub app: Option<String>,
    pub fullscreen: bool,
    /// Поле пароля, меню системы, экран блокировки: не вмешиваться.
    pub private: bool,
}

/// Рабочий стол → клавиатура.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToKeyboard {
    Config(Box<AppConfig>),
    /// Карты клавиш выбранных в системе раскладок; номера раскладок в них сквозные.
    /// `can_switch` — умеем ли мы их переключать.
    Keymap { keymaps: Vec<String>, current: usize, can_switch: bool },
    Layout(usize),
    /// Через сколько миллисекунд рабочий стол начинает повторять зажатую клавишу.
    RepeatDelay(u64),
    /// Проходят ли нажатия через службу ввода: IBus или fcitx.
    InputService(bool),
    Focus(Focus),
    /// Курсор вошёл в поле пароля или вышел из него.
    Password(bool),
    /// Наш ли сейчас сеанс, не заблокирован ли экран. Пока нет — клавиатуру не трогаем.
    Allowed(bool),
    /// Рабочий стол увидел нашу виртуальную клавиатуру.
    Ready,
    /// Команда окна настроек, как она пришла: строка JSON.
    Command(String),
    PanelOpen(bool),
    /// То, что нужно окну настроек, но чего клавиатурный процесс сам не знает.
    About { config: PathBuf, autostart: Option<bool>, needs: Option<String> },
}

/// Клавиатура → рабочий стол.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FromKeyboard {
    /// Словари загружены, виртуальная клавиатура создана: её имя в `/dev/input`.
    Created(String),
    /// Что мешает работать: доступа нет или клавиатуру держит другая программа.
    Trouble(Trouble),
    SetLayout(usize),
    Status(Status),
    /// Состояние для окна настроек.
    Panel(String),
    Save(Box<AppConfig>),
    Secret { label: String, sound: bool },
    Autostart(bool),
    GrantAccess,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trouble {
    /// Всё в порядке.
    None,
    /// Нет прав на `/dev/uinput` или `/dev/input`.
    NoAccess,
    /// Нашу клавиатуру забрала программа вроде keyd.
    Taken,
}

/// То, что видно в трее.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub on: bool,
    pub ready: bool,
    pub autocorrect: bool,
    pub layout_switch: bool,
    pub hotkey: String,
    /// Последняя программа, где печатали, и её режим.
    pub last_app: Option<(String, AppMode)>,
}

/// Конец сокета, который никогда не ждёт. Клавиатурному процессу ждать нельзя: пока он
/// стоит, стоит и клавиатура.
pub struct Line {
    socket: UnixStream,
    incoming: Vec<u8>,
    outgoing: VecDeque<u8>,
}

/// Если второй процесс столько не прочитал, он завис: копить дальше незачем.
const TOO_MUCH: usize = 4 << 20;

impl Line {
    pub fn new(socket: UnixStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self { socket, incoming: Vec::new(), outgoing: VecDeque::new() })
    }

    pub fn fd(&self) -> RawFd {
        self.socket.as_raw_fd()
    }

    /// Осталось ли что-то неотправленное.
    pub fn is_waiting(&self) -> bool {
        !self.outgoing.is_empty()
    }

    pub fn send(&mut self, message: &impl Serialize) {
        if self.outgoing.len() > TOO_MUCH {
            return;
        }
        self.outgoing.extend(pack(message));
        self.flush();
    }

    pub fn flush(&mut self) {
        while !self.outgoing.is_empty() {
            match self.socket.write(self.outgoing.as_slices().0) {
                Ok(n) if n > 0 => drop(self.outgoing.drain(..n)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                _ => return,
            }
        }
    }

    /// Пришедшие сообщения. `Err` — второго процесса больше нет.
    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Vec<T>> {
        let mut buf = [0u8; 16 << 10];
        loop {
            match self.socket.read(&mut buf) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.incoming.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let Some(end) = self.incoming.iter().rposition(|b| *b == b'\n') else { return Ok(Vec::new()) };
        let whole: Vec<u8> = self.incoming.drain(..=end).collect();
        Ok(whole.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect())
    }
}

/// Клавиатурный процесс, каким его видят потоки рабочего стола: писать могут все.
#[derive(Clone)]
pub struct Wire(Arc<Mutex<UnixStream>>);

impl Wire {
    pub fn new(socket: UnixStream) -> Self {
        Self(Arc::new(Mutex::new(socket)))
    }

    pub fn send(&self, message: &ToKeyboard) {
        if let Ok(mut socket) = self.0.lock() {
            // Не прошло — процесса уже нет, и об этом позаботится тот, кто за ним следит.
            let _ = socket.write_all(&pack(message));
        }
    }
}

/// Сообщение одной строкой.
fn pack(message: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(message).unwrap_or_default();
    line.push(b'\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_trip() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Line::new(a).unwrap(), Line::new(b).unwrap());
        // Больше, чем помещается в сокет: остаток уходит, когда вторая сторона прочитала.
        let long = "ы".repeat(400_000);
        a.send(&ToKeyboard::Layout(1));
        a.send(&ToKeyboard::Command(long.clone()));
        a.send(&ToKeyboard::Focus(Focus { app: Some("Код\n".into()), ..Focus::default() }));
        let mut got: Vec<ToKeyboard> = Vec::new();
        for _ in 0..1000 {
            got.extend(b.receive::<ToKeyboard>().unwrap());
            a.flush();
        }
        assert_eq!(got.len(), 3);
        assert!(matches!(got[0], ToKeyboard::Layout(1)));
        assert!(matches!(&got[1], ToKeyboard::Command(c) if *c == long));
        assert!(matches!(&got[2], ToKeyboard::Focus(f) if f.app.as_deref() == Some("Код\n")));
        drop(a);
        assert!(b.receive::<ToKeyboard>().is_err(), "вторая сторона закрылась");
    }

    #[test]
    fn a_stuck_reader_does_not_eat_memory() {
        let (a, _b) = UnixStream::pair().unwrap();
        let mut a = Line::new(a).unwrap();
        for _ in 0..100 {
            a.send(&FromKeyboard::Panel("x".repeat(100_000)));
        }
        assert!(a.outgoing.len() < TOO_MUCH + 200_000);
    }
}
