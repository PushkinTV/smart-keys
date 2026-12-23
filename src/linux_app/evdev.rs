//! Клавиатуры ядра: чтение `/dev/input/event*`, захват и своя виртуальная клавиатура.

use std::ffi::{CString, OsStr, OsString};
use std::mem::{size_of, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::{fs, io, ptr};

use libc::{c_int, c_void, gid_t, input_event, input_id, input_mask, uinput_setup, _IO, _IOR, _IOW};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const EV_LED: u16 = 0x11;
const SYN_DROPPED: u16 = 3;
const ABS_X: u16 = 0;
const ABS_MT_POSITION_X: u16 = 0x35;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_TOUCH: u16 = 0x14a;
const BTN_TOOL_FINGER: u16 = 0x145;
const INPUT_PROP_DIRECT: u16 = 1;
const LED_COUNT: u16 = 11;

/// По этим приметам узнаём свои виртуальные устройства — и чужой копии программы тоже.
const VENDOR: u16 = 0x534b;
const PRODUCT: u16 = 0x4559;
pub const KEYBOARD_NAME: &str = "SmartKeys virtual keyboard";
const POINTER_NAME: &str = "SmartKeys virtual pointer";

const E: u32 = b'E' as u32;
const U: u32 = b'U' as u32;

/// Набор кодов — в том виде, в каком его отдаёт ядро.
#[derive(Clone, Copy)]
pub struct Bits([u8; Bits::BYTES]);

impl Bits {
    const BYTES: usize = 0x300 / 8;
    pub const EMPTY: Bits = Bits([0; Bits::BYTES]);

    pub fn has(&self, code: u16) -> bool {
        self.0.get(code as usize / 8).is_some_and(|b| b & (1 << (code % 8)) != 0)
    }

    /// Меняет один бит; `false` — он и так был таким.
    pub fn set(&mut self, code: u16, on: bool) -> bool {
        if self.has(code) == on || code as usize / 8 >= Self::BYTES {
            return false;
        }
        self.0[code as usize / 8] ^= 1 << (code % 8);
        true
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|b| *b == 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        (0..(Self::BYTES * 8) as u16).filter(|c| self.has(*c))
    }

    fn any(&self, mut codes: std::ops::RangeInclusive<u16>) -> bool {
        codes.any(|c| self.has(c))
    }
}

/// Право открывать устройства ввода: группа, которую дал программе её файл.
///
/// Включаем её только на время открытия устройства и только этому потоку. Всё остальное,
/// включая файлы по путям из настроек, открывается с обычными правами человека.
#[derive(Clone, Copy)]
pub struct Access {
    own: gid_t,
    extra: Option<gid_t>,
}

impl Access {
    /// Прячет лишнюю группу в запас. Вызывать раньше всего остального.
    pub fn take() -> Self {
        unsafe {
            let (own, effective) = (libc::getgid(), libc::getegid());
            if own == effective {
                return Self { own, extra: None };
            }
            libc::setresgid(own, own, effective);
            Self { own, extra: Some(effective) }
        }
    }

    /// Доступ дан только программе: сам человек в этой группе не состоит.
    pub fn is_only_ours(&self) -> bool {
        let Some(extra) = self.extra else { return false };
        let count = unsafe { libc::getgroups(0, ptr::null_mut()) };
        let mut groups: Vec<gid_t> = vec![0; count.max(0) as usize];
        let count = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
        !groups[..count.max(0) as usize].contains(&extra)
    }

    /// Отказывается от лишней группы насовсем.
    pub fn drop_for_good(self) -> io::Result<()> {
        check(unsafe { libc::setresgid(self.own, self.own, self.own) }).map(drop)
    }

    fn open(&self, path: &Path) -> io::Result<OwnedFd> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        let flags = libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC;
        let fd = unsafe {
            if let Some(gid) = self.extra {
                libc::setfsgid(gid);
            }
            let fd = libc::open(name.as_ptr(), flags);
            let why = io::Error::last_os_error();
            if self.extra.is_some() {
                libc::setfsgid(self.own);
            }
            if fd < 0 {
                return Err(why);
            }
            fd
        };
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn check(code: c_int) -> io::Result<c_int> {
    if code < 0 { Err(io::Error::last_os_error()) } else { Ok(code) }
}

unsafe fn ask<T>(fd: &OwnedFd, request: libc::Ioctl) -> io::Result<T> {
    let mut out: T = zeroed();
    check(libc::ioctl(fd.as_raw_fd(), request, &mut out))?;
    Ok(out)
}

type Raw = [u8; Bits::BYTES];

fn codes_of(fd: &OwnedFd, kind: u16) -> Bits {
    // Коды одного вида событий: EVIOCGBIT.
    Bits(unsafe { ask::<Raw>(fd, _IOR::<Raw>(E, 0x20 + kind as u32)) }.unwrap_or([0; Bits::BYTES]))
}

fn text_of(fd: &OwnedFd, request: libc::Ioctl) -> String {
    let raw = unsafe { ask::<[u8; 128]>(fd, request) }.unwrap_or([0; 128]);
    let len = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..len]).into_owned()
}

/// Чем для нас полезно устройство.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Буквенная клавиатура: захватываем. `pointer` — в том же устройстве есть и мышь.
    Keyboard { pointer: bool },
    /// Мышь, цифровой блок отдельно: только слушаем.
    Buttons,
    /// Касания: на тачпаде щелчком может быть короткое касание, на экране — любое.
    Touch { screen: bool },
}

/// Событие в том виде, в каком его пишут и читают программы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// 1 — нажата, 0 — отпущена, 2 — повтор.
    Key { code: u16, value: i32, at: u64 },
    Move { axis: u16, value: i32 },
    /// Ядро не дождалось нас и часть событий выбросило.
    Lost,
}

pub struct Device {
    fd: OwnedFd,
    pub path: PathBuf,
    pub role: Role,
    pub grabbed: bool,
    /// Нажатое на этом устройстве, как мы его знаем.
    pub down: Bits,
    /// Создано программой, а не железом.
    pub is_virtual: bool,
}

impl Device {
    /// `None` — устройство не про набор текста или это мы сами.
    pub fn open(path: &Path, access: &Access) -> io::Result<Option<Self>> {
        let fd = access.open(path)?;
        let id: input_id = unsafe { ask(&fd, _IOR::<input_id>(E, 0x02))? };
        if (id.vendor, id.product) == (VENDOR, PRODUCT) {
            return Ok(None);
        }
        let Some(role) = role_of(&fd) else { return Ok(None) };
        // Время событий — по тем же часам, что и у нас.
        let clock = libc::CLOCK_MONOTONIC;
        unsafe { libc::ioctl(fd.as_raw_fd(), _IOW::<c_int>(E, 0xa0), &clock) };
        let moves = if role == (Role::Keyboard { pointer: true }) { 1 << EV_REL } else { 0 };
        want_only(&fd, 1 << EV_SYN | 1 << EV_KEY | moves);
        let node = path.file_name().unwrap_or_default();
        let is_virtual = fs::canonicalize(Path::new("/sys/class/input").join(node))
            .is_ok_and(|p| p.starts_with("/sys/devices/virtual"));
        Ok(Some(Self { fd, path: path.into(), role, grabbed: false, down: Bits::EMPTY, is_virtual }))
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Что нажато прямо сейчас по мнению ядра.
    pub fn pressed(&self) -> Bits {
        Bits(unsafe { ask::<Raw>(&self.fd, _IOR::<Raw>(E, 0x18)) }.unwrap_or([0; Bits::BYTES]))
    }

    /// Забирает устройство себе: остальные перестают видеть его нажатия.
    pub fn grab(&mut self, on: bool) -> io::Result<()> {
        if self.grabbed != on {
            check(unsafe { libc::ioctl(self.fd(), _IOW::<c_int>(E, 0x90), on as c_int) })?;
            self.grabbed = on;
        }
        Ok(())
    }

    /// Отпускает клавишу за человека — для всех, кто видел её нажатой.
    pub fn let_go(&self, code: u16) {
        write_events(&self.fd, &[(EV_KEY, code, 0)]);
    }

    pub fn set_led(&self, led: u16, on: bool) {
        write_events(&self.fd, &[(EV_LED, led, on as i32)]);
    }

    /// Всё, что накопилось. Ошибка — устройство отключили.
    pub fn read(&self, out: &mut Vec<Input>) -> io::Result<()> {
        let mut lost = false;
        read_events(&self.fd, |event| match event.type_ {
            EV_SYN if event.code == SYN_DROPPED => lost = true,
            EV_KEY => out.push(Input::Key {
                code: event.code,
                value: event.value,
                at: event.time.tv_sec as u64 * 1000 + event.time.tv_usec as u64 / 1000,
            }),
            EV_REL => out.push(Input::Move { axis: event.code, value: event.value }),
            _ => {}
        })?;
        if lost {
            out.push(Input::Lost);
        }
        Ok(())
    }
}

fn role_of(fd: &OwnedFd) -> Option<Role> {
    let kinds = codes_of(fd, 0);
    if !kinds.has(EV_KEY) {
        return None;
    }
    let keys = codes_of(fd, EV_KEY);
    let moves = if kinds.has(EV_REL) { codes_of(fd, EV_REL) } else { Bits::EMPTY };
    let axes = if kinds.has(EV_ABS) { codes_of(fd, EV_ABS) } else { Bits::EMPTY };
    // Три ряда букв и пробел.
    let letters = (16..=25).chain(30..=38).chain(44..=50).chain([57]).all(|c| keys.has(c));
    // Клавиатуру с сенсорной панелью в одном устройстве повторить нечем: не берём.
    if letters && !axes.has(ABS_X) && !axes.has(ABS_MT_POSITION_X) {
        return Some(Role::Keyboard { pointer: moves.has(0) || keys.has(BTN_LEFT) });
    }
    if keys.has(BTN_TOUCH) {
        let props = Bits(unsafe { ask::<Raw>(fd, _IOR::<Raw>(E, 0x09)) }.unwrap_or([0; Bits::BYTES]));
        // Перо планшета — тоже не тачпад: любое его касание — щелчок.
        return Some(Role::Touch { screen: props.has(INPUT_PROP_DIRECT) || !keys.has(BTN_TOOL_FINGER) });
    }
    // Цифры, Enter, стрелки или кнопки мыши.
    let changes_text = keys.any(2..=14) || keys.any(71..=83) || keys.any(102..=111) || keys.has(28);
    (keys.any(BTN_LEFT..=0x117) || changes_text).then_some(Role::Buttons)
}

/// Просит ядро не будить нас движениями мыши и пальцев, только нужными событиями.
fn want_only(fd: &OwnedFd, kinds: u32) {
    let kinds = kinds.to_ne_bytes();
    let mask = input_mask {
        type_: EV_SYN as u32,
        codes_size: kinds.len() as u32,
        codes_ptr: kinds.as_ptr() as u64,
    };
    unsafe { libc::ioctl(fd.as_raw_fd(), _IOW::<input_mask>(E, 0x93), &mask) };
}

fn read_events(fd: &OwnedFd, mut each: impl FnMut(&input_event)) -> io::Result<()> {
    let mut buf: [input_event; 64] = unsafe { zeroed() };
    loop {
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr() as *mut c_void, size_of_val(&buf)) };
        if n < 0 {
            let why = io::Error::last_os_error();
            return match why.kind() {
                io::ErrorKind::WouldBlock => Ok(()),
                io::ErrorKind::Interrupted => continue,
                _ => Err(why),
            };
        }
        let n = n as usize / size_of::<input_event>();
        buf[..n].iter().for_each(&mut each);
        if n < buf.len() {
            return Ok(());
        }
    }
}

/// Пишет события и отметку о конце пачки: читатели получают их вместе.
fn write_events(fd: &OwnedFd, events: &[(u16, u16, i32)]) -> bool {
    let mut raw: Vec<input_event> = Vec::with_capacity(events.len() + 1);
    for &(type_, code, value) in events.iter().chain(&[(EV_SYN, 0, 0)]) {
        let mut event: input_event = unsafe { zeroed() };
        (event.type_, event.code, event.value) = (type_, code, value);
        raw.push(event);
    }
    let bytes = raw.len() * size_of::<input_event>();
    let n = unsafe { libc::write(fd.as_raw_fd(), raw.as_ptr() as *const c_void, bytes) };
    n == bytes as isize
}

/// Свои устройства: клавиатура, которую вместо настоящих видит рабочий стол, и мышь — на
/// случай клавиатур, у которых мышь в том же устройстве.
pub struct Virtual {
    fd: OwnedFd,
}

impl Virtual {
    pub fn keyboard(access: &Access) -> io::Result<Self> {
        // Все клавиши, кроме кнопок мышей, джойстиков и экранов.
        let keys = (1..0x100).chain(0x160..0x220).chain(0x224..0x2c0);
        Self::create(access, KEYBOARD_NAME, keys, 0..0, 0..LED_COUNT)
    }

    pub fn pointer(access: &Access) -> io::Result<Self> {
        Self::create(access, POINTER_NAME, BTN_LEFT..0x118, 0..13, 0..0)
    }

    fn create(
        access: &Access,
        name: &str,
        keys: impl Iterator<Item = u16>,
        moves: std::ops::Range<u16>,
        leds: std::ops::Range<u16>,
    ) -> io::Result<Self> {
        let fd = access.open(Path::new("/dev/uinput"))?;
        let set = |request: u32, value: u16| {
            check(unsafe { libc::ioctl(fd.as_raw_fd(), _IOW::<c_int>(U, request), value as c_int) })
        };
        set(100, EV_KEY)?;
        for code in keys {
            set(101, code)?;
        }
        if !moves.is_empty() {
            set(100, EV_REL)?;
        }
        for code in moves {
            set(102, code)?;
        }
        if !leds.is_empty() {
            set(100, EV_LED)?;
        }
        for code in leds {
            set(105, code)?;
        }
        let mut setup: uinput_setup = unsafe { zeroed() };
        setup.id = input_id { bustype: 0x06, vendor: VENDOR, product: PRODUCT, version: 1 };
        for (to, from) in setup.name.iter_mut().zip(name.bytes()) {
            *to = from as libc::c_char;
        }
        check(unsafe { libc::ioctl(fd.as_raw_fd(), _IOW::<uinput_setup>(U, 3), &setup) })?;
        check(unsafe { libc::ioctl(fd.as_raw_fd(), _IO(U, 1)) })?;
        Ok(Self { fd })
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Имя в `/dev/input`, например `event12`.
    pub fn node(&self) -> Option<String> {
        let sys = text_of(&self.fd, _IOR::<[u8; 128]>(U, 44));
        fs::read_dir(Path::new("/sys/devices/virtual/input").join(sys))
            .ok()?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|n| n.starts_with("event"))
    }

    pub fn key(&self, code: u16, value: i32) -> bool {
        write_events(&self.fd, &[(EV_KEY, code, value)])
    }

    pub fn moved(&self, moves: &[(u16, i32)]) {
        let events: Vec<_> = moves.iter().map(|&(axis, value)| (EV_REL, axis, value)).collect();
        write_events(&self.fd, &events);
    }

    /// Лампочки, которые зажёг или погасил рабочий стол.
    pub fn read_leds(&self, out: &mut Vec<(u16, bool)>) {
        let _ = read_events(&self.fd, |event| {
            if event.type_ == EV_LED {
                out.push((event.code, event.value != 0));
            }
        });
    }
}

/// Захватил ли кто-то нашу виртуальную клавиатуру. Такое делают keyd и похожие
/// программы; забирать клавиши у них нельзя: нажатие пошло бы по кругу.
pub fn is_taken(node: &str, access: &Access) -> bool {
    let Ok(fd) = access.open(&Path::new("/dev/input").join(node)) else { return false };
    let grab = |on: c_int| unsafe { libc::ioctl(fd.as_raw_fd(), _IOW::<c_int>(E, 0x90), on) };
    let taken = grab(1) < 0;
    if !taken {
        grab(0);
    }
    taken
}

/// Место, к которому относится устройство: у одного компьютера их может быть несколько.
pub fn seat_of(path: &Path) -> String {
    let number = fs::metadata(path).map(|m| std::os::unix::fs::MetadataExt::rdev(&m)).unwrap_or(0);
    let (major, minor) = (libc::major(number), libc::minor(number));
    fs::read_to_string(format!("/run/udev/data/c{major}:{minor}"))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("E:ID_SEAT=").map(str::to_string)))
        .unwrap_or_else(|| "seat0".to_string())
}

pub fn nodes() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir("/dev/input")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event")))
        .collect();
    found.sort();
    found
}

/// Следит за папкой: что в ней появилось, изменилось или исчезло.
pub struct Watch {
    fd: OwnedFd,
}

impl Watch {
    pub fn new(folder: &Path, mask: u32) -> io::Result<Self> {
        let fd = check(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })?;
        let watch = Self { fd: unsafe { OwnedFd::from_raw_fd(fd) } };
        watch.add(folder, mask)?;
        Ok(watch)
    }

    /// Следит ещё за одной папкой.
    pub fn add(&self, folder: &Path, mask: u32) -> io::Result<()> {
        let folder = CString::new(folder.as_os_str().as_bytes())?;
        check(unsafe { libc::inotify_add_watch(self.fd(), folder.as_ptr(), mask) }).map(drop)
    }

    /// За устройствами ввода. Права на новое выдают уже после того, как оно появилось.
    pub fn devices() -> io::Result<Self> {
        Self::new(Path::new("/dev/input"), libc::IN_CREATE | libc::IN_ATTRIB | libc::IN_DELETE)
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Имена, с которыми что-то случилось; пусто — пока ничего.
    pub fn read(&self) -> Vec<OsString> {
        // Место под одно имя наибольшей длины и заголовок перед ним.
        const HEAD: usize = size_of::<libc::inotify_event>();
        let mut names = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(self.fd(), buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n <= 0 {
                return names;
            }
            let mut rest = &buf[..n as usize];
            while rest.len() >= HEAD {
                let event: libc::inotify_event = unsafe { ptr::read_unaligned(rest.as_ptr() as *const _) };
                let (name, next) = rest[HEAD..].split_at((event.len as usize).min(rest.len() - HEAD));
                let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
                names.push(OsStr::from_bytes(&name[..end]).to_os_string());
                rest = next;
            }
        }
    }

    /// То же самое, но ждёт, пока что-нибудь случится.
    pub fn wait(&self) -> io::Result<Vec<OsString>> {
        let mut fd = libc::pollfd { fd: self.fd(), events: libc::POLLIN, revents: 0 };
        check(unsafe { libc::poll(&mut fd, 1, -1) })?;
        Ok(self.read())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_file_is_noticed_by_name() {
        let folder = std::env::temp_dir().join(format!("smart_keys_watch_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let watch = Watch::new(&folder, libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO).unwrap();
        assert!(watch.read().is_empty());
        fs::write(folder.join("новый.tmp"), "1").unwrap();
        fs::rename(folder.join("новый.tmp"), folder.join("config.json")).unwrap();
        assert_eq!(watch.wait().unwrap(), ["новый.tmp", "config.json"]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn bits_are_set_and_listed() {
        let mut bits = Bits::EMPTY;
        assert!(bits.is_empty());
        assert!(bits.set(30, true) && bits.set(0x2ff, true) && !bits.set(30, true));
        assert!(bits.has(30) && !bits.has(31) && !bits.has(0xffff));
        assert_eq!(bits.iter().collect::<Vec<_>>(), [30, 0x2ff]);
        assert!(bits.set(30, false) && !bits.set(30, false) && !bits.set(0xfff0, true));
    }

    #[test]
    fn request_numbers_match_the_kernel_headers() {
        assert_eq!(_IOW::<c_int>(E, 0x90) as u32, 0x4004_4590, "EVIOCGRAB");
        assert_eq!(_IOR::<input_id>(E, 0x02) as u32, 0x8008_4502, "EVIOCGID");
        assert_eq!(_IOW::<input_mask>(E, 0x93) as u32, 0x4010_4593, "EVIOCSMASK");
        assert_eq!(_IO(U, 1) as u32, 0x5501, "UI_DEV_CREATE");
        assert_eq!(_IOW::<uinput_setup>(U, 3) as u32, 0x405c_5503, "UI_DEV_SETUP");
        assert_eq!(size_of::<input_event>(), 24);
    }
}
