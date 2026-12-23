//! Клавиатурный процесс: забирает клавиатуры себе, спрашивает [`Typist`], что делать с
//! каждым нажатием, и печатает через свою, виртуальную.
//!
//! Пока он стоит, стоит и клавиатура. Поэтому ждёт он только в `poll`, а диск, D-Bus, окна
//! и трей живут во втором процессе. Если этот процесс умрёт — как угодно, — ядро само
//! вернёт клавиатуры рабочему столу и отпустит всё нажатое на виртуальной.

use std::collections::HashMap;
use std::os::fd::RawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::{fs, io, mem, ptr};

use smart_keys::config::AppConfig;
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::TypingEngine;

use super::evdev::{self, Access, Bits, Device, Input, Role, Virtual, Watch, BTN_LEFT, BTN_TOUCH};
use super::link::{FromKeyboard, Line, ToKeyboard, Trouble};
use super::seat::Seat;
use super::typist::{Host, Key, Typist};

/// Столько ждём, пока рабочий стол увидит нашу клавиатуру; потом начинаем и так.
const READY_MS: u64 = 3000;
/// Забираем клавиатуру, только когда на ней ничего не нажато: иначе рабочий стол не узнает,
/// что клавишу отпустили. Не дождались — отпускаем за человека.
const RELEASE_MS: u64 = 5000;
const RETRY_MS: u64 = 30;
/// Новое устройство сначала настраивает система.
const SETTLE_MS: u64 = 200;
/// Система не сообщает о новых устройствах и о том, кто за компьютером: смотрим сами.
const BLIND_MS: u64 = 1000;
/// Доступа нет. Вдруг его уже дали.
const ACCESS_MS: u64 = 3000;
/// Если за столько секунд не разобрались с одним нажатием, программа зависла. Ядро
/// завершит её, и клавиатура вернётся к рабочему столу.
const STUCK_S: i64 = 2;

/// Короткое касание тачпада — это щелчок…
const TAP_MS: u64 = 250;
/// …но не посреди набора: так и рабочие столы узнают ладонь.
const PALM_MS: u64 = 200;
const BUTTONS: std::ops::RangeInclusive<u16> = BTN_LEFT..=0x117;

pub fn now_ms() -> u64 {
    let mut t: libc::timespec = unsafe { mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000
}

/// Заводит будильник; ноль — снимает. Звонок завершает процесс, что бы тот ни делал.
fn alarm(seconds: i64) {
    let mut timer: libc::itimerval = unsafe { mem::zeroed() };
    timer.it_value.tv_sec = seconds;
    unsafe { libc::setitimer(libc::ITIMER_REAL, &timer, ptr::null_mut()) };
}

/// Программа могла достаться нам с выключенным сигналом: тогда будильник не сработал бы.
fn let_the_alarm_ring() {
    unsafe {
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        let mut set: libc::sigset_t = mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGALRM);
        libc::sigprocmask(libc::SIG_UNBLOCK, &set, ptr::null_mut());
    }
}

/// Куда уходит всё решённое.
struct Out {
    keyboard: Option<Virtual>,
    /// Мышь — если у чьей-то клавиатуры она в том же устройстве.
    pointer: Option<Virtual>,
    line: Line,
}

impl Host for Out {
    fn key(&mut self, code: u16, value: i32) {
        if let Some(keyboard) = &self.keyboard {
            keyboard.key(code, value);
        }
    }

    fn tell(&mut self, message: FromKeyboard) {
        self.line.send(&message);
    }
}

/// Устройство и то, что мы о нём помним.
struct Source {
    device: Device,
    /// С какого времени ждём, пока на нём всё отпустят.
    waiting: Option<u64>,
    /// Что нажато до захвата, рабочий стол получил сам.
    grabbed_at: u64,
    touched_at: Option<u64>,
}

struct Keyboard {
    access: Access,
    seat: Seat,
    /// За компьютером тот, кто нас запустил.
    ours: bool,
    out: Out,
    typist: Typist,
    changes: Option<Watch>,
    sources: Vec<Source>,
    /// Устройства, которые уже смотрели. Номер узла — на случай, если под тем же именем
    /// появится другое.
    seen: HashMap<PathBuf, u64>,
    /// Какие лампочки горят.
    lamps: Bits,
    /// Рабочий стол рассказал о раскладках: можно создавать клавиатуру.
    has_keymap: bool,
    allowed: bool,
    ready_at: u64,
    rescan_at: Option<u64>,
    retry_at: Option<u64>,
    trouble: Trouble,
    last_press: u64,
}

pub fn run(dicts: &Path, config: AppConfig, access: Access, socket: UnixStream) -> io::Result<()> {
    unsafe { libc::prctl(libc::PR_SET_NAME, c"smart-keys-kbd".as_ptr()) };
    let_the_alarm_ring();
    let typist = Typist::new(TypingEngine::new(SmartCorrector::load_default(dicts), config));
    let now = now_ms();
    let seat = Seat::new(&access);
    let mut keyboard = Keyboard {
        access,
        changes: Watch::devices().and_then(|watch| seat.follow(&watch).map(|()| watch)).ok(),
        seat,
        ours: false,
        out: Out { keyboard: None, pointer: None, line: Line::new(socket)? },
        typist,
        sources: Vec::new(),
        seen: HashMap::new(),
        lamps: Bits::EMPTY,
        has_keymap: false,
        allowed: false,
        ready_at: now + READY_MS,
        rescan_at: Some(now),
        retry_at: None,
        trouble: Trouble::None,
        last_press: 0,
    };
    keyboard.live();
    keyboard.release();
    Ok(())
}

impl Keyboard {
    fn live(&mut self) {
        let mut wake = Some(0);
        loop {
            let ready = self.sleep(wake);
            alarm(STUCK_S);
            let now = now_ms();
            self.check_seat(now);
            // Сначала новости рабочего стола: нажатия после них — уже про другое окно.
            let Ok(news) = self.out.line.receive::<ToKeyboard>() else { return };
            news.into_iter().for_each(|message| self.hear(message, now));
            self.follow_lamps();
            self.read_sources(&ready, now);
            self.look_around(now);
            let next_key = self.typist.pump(&mut self.out, now);
            if !self.typist.is_busy() {
                self.typist.report(&mut self.out, now);
            }
            self.out.line.flush();
            wake = [next_key, self.rescan_at, self.retry_at].into_iter().flatten().min();
            alarm(0);
        }
    }

    /// Ждёт событий и говорит, какие устройства что-то прислали.
    fn sleep(&mut self, wake: Option<u64>) -> Vec<bool> {
        let watch = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds: Vec<libc::pollfd> = self.sources.iter().map(|s| watch(s.device.fd())).collect();
        let devices = fds.len();
        fds.push(watch(self.out.line.fd()));
        if self.out.line.is_waiting() {
            fds[devices].events |= libc::POLLOUT;
        }
        // Отрицательный номер `poll` пропускает.
        fds.push(watch(self.out.keyboard.as_ref().map_or(-1, Virtual::fd)));
        fds.push(watch(self.changes.as_ref().map_or(-1, Watch::fd)));
        fds.push(libc::pollfd { fd: self.seat.console().unwrap_or(-1), events: libc::POLLPRI, revents: 0 });
        let timeout = wake.map_or(-1, |at| at.saturating_sub(now_ms()).min(60_000) as libc::c_int);
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if fds[devices + 2].revents != 0 {
            self.changes.iter().for_each(|c| drop(c.read()));
            self.rescan_at = Some(now_ms() + SETTLE_MS);
        }
        fds[..devices].iter().map(|f| f.revents != 0).collect()
    }

    fn hear(&mut self, message: ToKeyboard, now: u64) {
        match message {
            ToKeyboard::Allowed(yes) => {
                self.allowed = yes;
                if yes {
                    self.retry_at = Some(now);
                } else {
                    self.release();
                }
            }
            ToKeyboard::Ready => {
                self.ready_at = now;
                self.retry_at = Some(now);
            }
            message => {
                if matches!(message, ToKeyboard::Keymap { .. }) && !self.has_keymap {
                    self.has_keymap = true;
                    self.rescan_at = Some(now);
                }
                self.typist.on_message(&mut self.out, message, now);
            }
        }
    }

    /// Лампочки зажигает рабочий стол, а видит он только нашу клавиатуру.
    fn follow_lamps(&mut self) {
        let mut changes = Vec::new();
        self.out.keyboard.iter().for_each(|k| k.read_leds(&mut changes));
        for (lamp, on) in changes {
            self.lamps.set(lamp, on);
            self.typist.on_led(lamp, on);
            self.sources.iter().filter(|s| s.device.grabbed).for_each(|s| s.device.set_led(lamp, on));
        }
    }

    // ── События ─────────────────────────────────────────────────────────────

    fn read_sources(&mut self, ready: &[bool], now: u64) {
        let mut keys: Vec<(usize, Key)> = Vec::new();
        let (mut moves, mut lost, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        for i in (0..self.sources.len()).filter(|i| ready.get(*i) == Some(&true)) {
            let mut inputs = Vec::new();
            if self.sources[i].device.read(&mut inputs).is_err() {
                gone.push(i);
            }
            for input in inputs {
                match input {
                    Input::Key { code, value, at } => keys.push((i, Key { code, value, at })),
                    Input::Move { axis, value } if self.sources[i].device.grabbed => moves.push((axis, value)),
                    Input::Move { .. } => {}
                    Input::Lost => lost.push(i),
                }
            }
        }
        if let Some(pointer) = self.out.pointer.as_ref().filter(|_| !moves.is_empty()) {
            pointer.moved(&moves);
        }
        // Щелчок мышью и нажатие с другого устройства могли прийти вместе.
        keys.sort_by_key(|(_, key)| key.at);
        keys.into_iter().for_each(|(i, key)| self.on_event(i, key, now));
        for i in lost {
            let real = self.sources[i].device.pressed();
            self.catch_up(i, &real, now);
        }
        for i in gone.into_iter().rev() {
            // Клавиши, зажатые на отключённой клавиатуре, больше никто не отпустит.
            self.catch_up(i, &Bits::EMPTY, now);
            let source = self.sources.remove(i);
            self.seen.remove(&source.device.path);
        }
    }

    /// Часть событий пропала: приводит всё в согласие с тем, что нажато на самом деле.
    fn catch_up(&mut self, i: usize, real: &Bits, now: u64) {
        let known = self.sources[i].device.down;
        for code in (0..0x300).filter(|c| known.has(*c) != real.has(*c)) {
            self.on_event(i, Key { code, value: real.has(code) as i32, at: now }, now);
        }
        self.typist.on_click();
    }

    fn on_event(&mut self, i: usize, key: Key, now: u64) {
        let Source { device, grabbed_at, touched_at, .. } = &mut self.sources[i];
        if key.value != 2 {
            device.down.set(key.code, key.value != 0);
        }
        let pressed = key.value == 1;
        match device.role {
            Role::Keyboard { .. } if device.grabbed => {
                if key.at < *grabbed_at {
                    return;
                }
                if BUTTONS.contains(&key.code) {
                    if let Some(pointer) = &self.out.pointer {
                        pointer.key(key.code, key.value);
                    }
                    if pressed {
                        self.typist.on_click();
                    }
                    return;
                }
                if pressed {
                    self.last_press = key.at;
                }
                self.typist.on_key(&mut self.out, key, now);
                self.typist.pump(&mut self.out, now);
            }
            Role::Touch { screen: false } if key.code == BTN_TOUCH => {
                if pressed {
                    *touched_at = Some(key.at).filter(|at| *at >= self.last_press + PALM_MS);
                } else if touched_at.take().is_some_and(|since| key.at < since + TAP_MS) {
                    self.typist.on_click();
                }
            }
            // Нажатие прошло мимо нас, но текст или место в нём изменить могло.
            _ if pressed && (key.code <= 111 || key.code == BTN_TOUCH || BUTTONS.contains(&key.code)) => {
                self.typist.on_click();
            }
            _ => {}
        }
    }

    // ── Устройства ──────────────────────────────────────────────────────────

    /// Чужие клавиатуры даже не держим открытыми.
    fn check_seat(&mut self, now: u64) {
        let ours = self.seat.is_ours();
        if ours == self.ours {
            return;
        }
        self.ours = ours;
        if ours {
            self.rescan_at = Some(now);
        } else {
            self.release();
            self.sources.clear();
            self.seen.clear();
        }
    }

    fn look_around(&mut self, now: u64) {
        if !self.ours {
            (self.rescan_at, self.retry_at) = (self.changes.is_none().then_some(now + BLIND_MS), None);
            return;
        }
        let due = |at: Option<u64>| at.is_some_and(|at| now >= at);
        if due(self.rescan_at) {
            self.rescan_at = None;
            let blind = !self.scan();
            self.make_keyboard(now);
            if blind || (self.out.keyboard.is_none() && self.has_keymap) {
                self.report_trouble(Trouble::NoAccess);
                self.rescan_at = Some(now + ACCESS_MS);
                return;
            }
            self.retry_at = Some(now);
            if self.changes.is_none() {
                self.rescan_at = Some(now + BLIND_MS);
            }
        }
        if due(self.retry_at) {
            self.retry_at = self.grab(now);
        }
    }

    fn report_trouble(&mut self, trouble: Trouble) {
        if self.trouble != trouble {
            self.trouble = trouble;
            self.out.tell(FromKeyboard::Trouble(trouble));
        }
    }

    /// Своя клавиатура появляется после того, как рабочий стол рассказал о раскладках: на
    /// иных новая клавиатура сбрасывает их, и второй процесс должен успеть их запомнить.
    fn make_keyboard(&mut self, now: u64) {
        if self.out.keyboard.is_some() || !self.has_keymap {
            return;
        }
        self.out.keyboard = Virtual::keyboard(&self.access).ok();
        if let Some(keyboard) = &self.out.keyboard {
            self.ready_at = now + READY_MS;
            let node = keyboard.node().unwrap_or_default();
            self.out.tell(FromKeyboard::Created(node));
        }
    }

    /// Открывает новые устройства. `false` — система не даёт открыть ни одного.
    fn scan(&mut self) -> bool {
        let nodes = evdev::nodes();
        self.seen.retain(|path, _| nodes.contains(path));
        let mut denied = 0;
        for path in &nodes {
            let number = fs::metadata(path).map_or(0, |m| m.ino());
            if self.seen.get(path) == Some(&number) {
                continue;
            }
            match Device::open(path, &self.access) {
                Ok(device) => {
                    self.seen.insert(path.clone(), number);
                    self.sources.retain(|s| s.device.path != *path);
                    if let Some(device) = device.filter(|_| evdev::seat_of(path) == self.seat.name) {
                        self.sources.push(Source { device, waiting: None, grabbed_at: 0, touched_at: None });
                    }
                }
                Err(why) if why.kind() == io::ErrorKind::PermissionDenied => denied += 1,
                Err(_) => {}
            }
        }
        denied == 0 || denied < nodes.len()
    }

    /// Забирает клавиатуры, на которых ничего не нажато. Возвращает, когда зайти снова.
    fn grab(&mut self, now: u64) -> Option<u64> {
        let node = self.out.keyboard.as_ref()?.node().unwrap_or_default();
        if !self.allowed {
            return None;
        }
        if now < self.ready_at {
            return Some(self.ready_at);
        }
        let (mut taken, mut again) = (None, None);
        for source in &mut self.sources {
            let Role::Keyboard { pointer } = source.device.role else { continue };
            if source.device.grabbed {
                continue;
            }
            // keyd и похожие программы забирают все клавиатуры подряд, нашу тоже. Если
            // забрать у них их виртуальную, нажатие пойдёт по кругу.
            if source.device.is_virtual && *taken.get_or_insert_with(|| evdev::is_taken(&node, &self.access)) {
                continue;
            }
            let pressed = source.device.pressed();
            if !pressed.is_empty() {
                if now < *source.waiting.get_or_insert(now) + RELEASE_MS {
                    again = Some(now + RETRY_MS);
                    continue;
                }
                pressed.iter().for_each(|code| source.device.let_go(code));
            }
            if pointer && self.out.pointer.is_none() {
                self.out.pointer = Virtual::pointer(&self.access).ok();
            }
            // Мышь без замены забирать нельзя. А занятую кем-то клавиатуру не отдадут.
            if (pointer && self.out.pointer.is_none()) || source.device.grab(true).is_err() {
                continue;
            }
            if !source.device.pressed().is_empty() {
                // Нажали в этот самый миг: пусть рабочий стол увидит и конец нажатия.
                let _ = source.device.grab(false);
                again = Some(now + RETRY_MS);
                continue;
            }
            (source.waiting, source.grabbed_at, source.device.down) = (None, now_ms(), Bits::EMPTY);
            self.lamps.iter().for_each(|lamp| source.device.set_led(lamp, true));
        }
        let has_any = self.sources.iter().any(|s| s.device.grabbed);
        self.report_trouble(if taken == Some(true) && !has_any { Trouble::Taken } else { Trouble::None });
        again
    }

    /// Возвращает клавиатуры рабочему столу.
    fn release(&mut self) {
        self.typist.rest(&mut self.out);
        for source in &mut self.sources {
            let _ = source.device.grab(false);
            source.waiting = None;
        }
    }
}
