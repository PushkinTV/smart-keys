//! SmartKeys в Linux.
//!
//! Программа сразу делится на два процесса. Клавиатурный (`keyboard`) забирает клавиатуры
//! у системы, решает и печатает; у него есть доступ к устройствам ввода, и он ничего не
//! ждёт. Второй — этот — знает всё остальное: рабочий стол, трей, окно настроек, файлы.
//! Доступа к клавиатурам у него нет. Если один из них упадёт или зависнет, клавиатура
//! вернётся к рабочему столу, а программа запустится заново.

#[path = "linux_app/cinnamon.rs"]
mod cinnamon;
#[path = "linux_app/desktop.rs"]
mod desktop;
#[path = "linux_app/evdev.rs"]
mod evdev;
#[path = "linux_app/gnome.rs"]
mod gnome;
#[path = "linux_app/hyprland.rs"]
mod hyprland;
#[path = "linux_app/kde.rs"]
mod kde;
#[path = "linux_app/keyboard.rs"]
mod keyboard;
#[path = "linux_app/layouts.rs"]
mod layouts;
#[path = "linux_app/link.rs"]
mod link;
#[path = "linux_app/passwords.rs"]
mod passwords;
#[path = "linux_app/seat.rs"]
mod seat;
#[path = "linux_app/session.rs"]
mod session;
#[path = "linux_app/single.rs"]
mod single;
#[path = "linux_app/sway.rs"]
mod sway;
#[path = "linux_app/toplevel.rs"]
mod toplevel;
#[path = "linux_app/tray.rs"]
mod tray;
#[path = "linux_app/typist.rs"]
mod typist;
#[path = "linux_app/wayland.rs"]
mod wayland;
#[path = "linux_app/x11.rs"]
mod x11;
#[path = "linux_app/xwayland.rs"]
mod xwayland;

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, io, thread};

use serde_json::json;
use smart_keys::config::{load_config, read_config, save_config};
use smart_keys::panel_link::{panel_program, FromPanel, PanelLink};
use smart_keys::system;

use crate::Options;
use desktop::Desktop;
use evdev::Access;
use link::{FromKeyboard, Status, ToKeyboard, Trouble, Wire};
use single::Single;

/// Столько раз подряд запускаемся заново после сбоя…
const MAX_RESTARTS: u32 = 5;
/// …а если с прошлого прошло столько секунд, это уже не подряд.
const CALM_S: u64 = 600;
/// Столько ждём, пока установщик закончит с новой версией программы.
const UPDATE_S: u32 = 60;
const RESTARTS: &str = "SMART_KEYS_RESTARTS";

/// Всё, на что отвечает программа на рабочем столе.
pub enum News {
    Keyboard(FromKeyboard),
    /// Клавиатурный процесс умер.
    KeyboardGone,
    /// Человек вышел из системы.
    DesktopGone,
    /// Рабочий стол упал и открылся снова: связь с ним нужна новая.
    DesktopRestarted,
    /// Рабочий стол стал давать то, чего не хватало.
    DesktopChanged,
    Panel(FromPanel),
    /// Показать окно настроек. С Wayland — ещё и разрешение выйти на передний план.
    Show(Option<String>),
    /// Команда из меню в трее, строкой JSON.
    Command(String),
    ConfigTouched,
    /// Доступ к клавиатуре только что дали.
    AccessGranted,
    /// Программу обновили: теперь на диске другая.
    Updated,
}

pub fn complain(text: &str) {
    eprintln!("{text}");
    tray::notify(text.to_string(), false);
    // Сообщение уходит в своём потоке, а программа сейчас закончится.
    thread::sleep(Duration::from_millis(500));
}

pub fn run(options: Options) -> Result<(), String> {
    let access = Access::take();
    // Другие программы печатают через такие же виртуальные клавиатуры, и отличить их не от
    // чего: принимаем всегда.
    let _ = options.accept_injected;
    let single = if options.single {
        match Single::claim(!options.hidden).map_err(|why| why.to_string())? {
            Some(single) => Some(single),
            None => return Ok(()),
        }
    } else {
        None
    };
    let config = load_config(&options.config);
    let (ours, theirs) = UnixStream::pair().map_err(|why| why.to_string())?;
    // Делимся до первого потока: после него раздвоиться целиком уже нельзя.
    match unsafe { libc::fork() } {
        -1 => Err(io::Error::last_os_error().to_string()),
        0 => {
            drop((single, ours));
            let ended = keyboard::run(&options.dicts, config, access, theirs);
            std::process::exit(ended.is_err().into())
        }
        pid => {
            drop(theirs);
            access.drop_for_good().map_err(|why| why.to_string())?;
            Shell::start(options, single, ours, pid)
        }
    }
}

struct Shell {
    options: Options,
    program: PathBuf,
    keyboard: Wire,
    desktop: Arc<dyn Desktop>,
    news: Sender<News>,
    /// Настройки, какими мы их видели на диске последний раз.
    written: Vec<u8>,
    tray: Option<ksni::blocking::Handle<tray::Tray>>,
    /// `None` — клавиатурный процесс ещё загружает словари.
    status: Option<Status>,
    trouble: Trouble,
    /// О беде уже сказали.
    complained: bool,
    panel: Option<PanelLink>,
    /// Окно открылось и что-то сказало.
    panel_spoke: bool,
}

impl Shell {
    fn start(options: Options, single: Option<Single>, socket: UnixStream, pid: i32) -> Result<(), String> {
        let (news, inbox) = channel();
        let reader = socket.try_clone().map_err(|why| why.to_string())?;
        let keyboard = Wire::new(socket);
        let desktop = desktop::find(keyboard.clone())?;

        listen_to_keyboard(reader, desktop.clone(), news.clone());
        in_background(&news, move || {
            wait_for_end(pid);
            News::KeyboardGone
        });
        let (watched, to_shell) = (desktop.clone(), news.clone());
        in_background(&news, move || {
            watched.watch(&|| drop(to_shell.send(News::DesktopChanged)));
            News::DesktopGone
        });
        in_background(&news, || match desktop::wait_for_end() {
            true => News::DesktopRestarted,
            false => News::DesktopGone,
        });
        let (told, (to_passwords, unlocked)) = (keyboard.clone(), channel());
        thread::spawn(move || {
            session::watch(|allowed| {
                told.send(&ToKeyboard::Allowed(allowed));
                let _ = to_passwords.send(allowed);
            })
        });
        let told = keyboard.clone();
        thread::spawn(move || {
            passwords::watch(&unlocked, move |on| told.send(&ToKeyboard::Password(on)))
        });
        if let Some(single) = single {
            let news = news.clone();
            thread::spawn(move || while single.wait().is_ok_and(|token| news.send(News::Show(token)).is_ok()) {});
        }
        let program = env::current_exe().map_err(|why| why.to_string())?;
        let to_shell = news.clone();
        when_replaced(&options.config, move || to_shell.send(News::ConfigTouched).is_ok());
        let (to_shell, fresh, had_rights) = (news.clone(), program.clone(), has_rights(&program));
        when_replaced(&program, move || {
            // Своей копии, у которой доступа к клавиатуре и не было, ждать нечего.
            if had_rights {
                wait_for_rights(&fresh);
            }
            to_shell.send(News::Updated).is_ok()
        });

        let mut shell = Self {
            program,
            written: fs::read(&options.config).unwrap_or_default(),
            tray: options.tray.then(|| tray::Tray::show(news.clone())).flatten(),
            options,
            keyboard,
            desktop,
            news,
            status: None,
            trouble: Trouble::None,
            complained: false,
            panel: None,
            panel_spoke: false,
        };
        shell.tell_about();
        if !shell.options.hidden {
            shell.open_panel();
        }
        for event in inbox {
            if shell.on(event) {
                break;
            }
        }
        Ok(())
    }

    /// Возвращает `true`, когда пора заканчивать.
    fn on(&mut self, news: News) -> bool {
        match news {
            News::Keyboard(message) => return self.on_keyboard(message),
            News::KeyboardGone => self.restart_after_crash(),
            News::DesktopGone => return true,
            News::DesktopChanged => {
                self.tell_about();
                self.show_status();
            }
            News::Panel(event) => self.on_panel(event),
            News::Show(token) => self.show_panel(token),
            News::Command(line) => self.keyboard.send(&ToKeyboard::Command(line)),
            News::ConfigTouched => self.reread_config(),
            News::AccessGranted | News::Updated | News::DesktopRestarted => self.restart(0),
        }
        false
    }

    fn on_keyboard(&mut self, message: FromKeyboard) -> bool {
        match message {
            FromKeyboard::Status(status) => {
                if self.status.is_none() && !status.ready {
                    tray::notify("Не найден словарь ru.skd — исправлять нечем".to_string(), false);
                }
                self.status = Some(status);
                self.show_status();
            }
            FromKeyboard::Trouble(trouble) => {
                self.trouble = trouble;
                self.tell_about();
                self.show_status();
            }
            FromKeyboard::Panel(state) => {
                if self.panel.as_ref().is_some_and(|p| !p.send(state)) {
                    self.panel = None;
                }
            }
            FromKeyboard::Save(config) => {
                if save_config(&config, &self.options.config).is_ok() {
                    self.written = fs::read(&self.options.config).unwrap_or_default();
                }
            }
            FromKeyboard::Secret { label, sound } => {
                tray::notify(format!("Похоже, вы вводите секрет: {label}"), sound);
            }
            FromKeyboard::Autostart(on) => {
                let _ = system::set_autostart(on);
                self.tell_about();
            }
            FromKeyboard::GrantAccess => self.grant_access(),
            FromKeyboard::Quit => return true,
            // Их забирает тот, кто читает сокет: ждать очереди им нельзя.
            FromKeyboard::Created(_) | FromKeyboard::SetLayout(_) => {}
        }
        false
    }

    // ── Настройки и состояние ───────────────────────────────────────────────

    /// Настройки могли поправить в файле руками.
    fn reread_config(&mut self) {
        let now = fs::read(&self.options.config).unwrap_or_default();
        if now == self.written {
            return;
        }
        // Файл с опечаткой не берём: подождём, пока его допишут.
        if let Some(config) = read_config(&self.options.config) {
            self.written = now;
            self.keyboard.send(&ToKeyboard::Config(Box::new(config)));
        }
    }

    /// Что мешает работать: название для окна настроек и слова для человека.
    fn needs(&self) -> Option<(&'static str, &'static str)> {
        match self.trouble {
            Trouble::NoAccess => return Some(("input", "нет доступа к клавиатуре")),
            Trouble::Taken => return Some(("taken", "клавиатуру забрала другая программа")),
            Trouble::None => {}
        }
        self.desktop.needs().map(|need| match need {
            "gnome_extension" => (need, "нужно расширение GNOME"),
            "layer" => (need, "Hyprland не говорит, куда идут нажатия"),
            _ => (need, "этот рабочий стол пока не поддерживается"),
        })
    }

    /// Сообщает клавиатурному процессу то, чего он сам узнать не может, а окно показывает.
    fn tell_about(&self) {
        self.keyboard.send(&ToKeyboard::About {
            config: self.options.config.clone(),
            autostart: system::autostart(),
            needs: self.needs().map(|(name, _)| name.to_string()),
        });
    }

    fn show_status(&mut self) {
        let trouble = self.needs().map(|(_, why)| why);
        if let (Some(tray), Some(status)) = (&self.tray, &self.status) {
            tray::update(tray, status, trouble);
        }
        // Запустились молча вместе с системой — а работать не можем.
        if let Some(why) = trouble.filter(|_| self.options.hidden && self.panel.is_none() && !self.complained) {
            self.complained = true;
            tray::notify(format!("Исправления не работают: {why}. Подробнее — в настройках SmartKeys."), false);
        }
    }

    // ── Окно настроек ───────────────────────────────────────────────────────

    fn show_panel(&mut self, token: Option<String>) {
        let line = json!({ "type": "show", "token": token }).to_string();
        if self.panel.as_ref().is_none_or(|p| !p.send(line)) {
            self.open_panel();
        }
    }

    fn open_panel(&mut self) {
        let news = self.news.clone();
        self.panel_spoke = false;
        self.panel = Some(PanelLink::open(panel_program(&self.program), move |event| {
            let _ = news.send(News::Panel(event));
        }));
    }

    fn on_panel(&mut self, event: FromPanel) {
        match event {
            FromPanel::Started(_) => {
                self.tell_about();
                self.keyboard.send(&ToKeyboard::PanelOpen(true));
            }
            FromPanel::Line(line) => {
                self.panel_spoke = true;
                self.keyboard.send(&ToKeyboard::Command(line));
            }
            FromPanel::Closed(why) => {
                self.panel = None;
                self.keyboard.send(&ToKeyboard::PanelOpen(false));
                if why.is_some() && !self.panel_spoke {
                    let place = self.options.config.display();
                    tray::notify(format!("Окно настроек не открылось. Настройки можно поменять в файле {place}"), false);
                }
            }
        }
    }

    // ── Доступ и перезапуск ─────────────────────────────────────────────────

    /// Исправляет то, что мешает работать. Доступ к клавиатуре выдаёт шаг установщика, и
    /// пароль для него спросит система.
    fn grant_access(&self) {
        if self.trouble != Trouble::NoAccess {
            let (desktop, news) = (self.desktop.clone(), self.news.clone());
            thread::spawn(move || match desktop.repair() {
                Some(text) => tray::notify(text.to_string(), false),
                None => drop(news.send(News::DesktopChanged)),
            });
            return;
        }
        let helper = self.program.with_file_name("grant-access");
        if !helper.exists() {
            tray::notify("Программа не установлена. Запустите install.sh из её папки.".to_string(), false);
            return;
        }
        let news = self.news.clone();
        thread::spawn(move || {
            if Command::new("pkexec").arg(&helper).status().is_ok_and(|s| s.success()) {
                let _ = news.send(News::AccessGranted);
            }
        });
    }

    fn restart_after_crash(&self) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let before = env::var(RESTARTS).unwrap_or_default();
        let mut parts = before.split(' ').filter_map(|p| p.parse::<u64>().ok());
        let (count, at) = (parts.next().unwrap_or(0) as u32, parts.next().unwrap_or(0));
        let count = if now < at + CALM_S { count + 1 } else { 1 };
        if count > MAX_RESTARTS {
            complain("SmartKeys несколько раз подряд завершился с ошибкой и больше не запускается сам.");
            std::process::exit(1);
        }
        env::set_var(RESTARTS, format!("{count} {now}"));
        self.restart(count);
    }

    /// Начинает с чистого листа. Окно настроек, если было открыто, откроется снова.
    fn restart(&self, count: u32) {
        let mut args: Vec<OsString> = env::args_os().skip(1).filter(|a| a != "--hidden").collect();
        if self.panel.is_none() {
            args.push("--hidden".into());
        }
        // Если дело в чём-то временном, пусть пройдёт.
        thread::sleep(Duration::from_millis(200) * count);
        let why = Command::new(&self.program).args(args).exec();
        complain(&format!("SmartKeys не смог запуститься заново: {why}"));
        std::process::exit(1);
    }
}

/// Делает долгое дело в стороне и сообщает, что оно кончилось.
fn in_background(news: &Sender<News>, work: impl FnOnce() -> News + Send + 'static) {
    let news = news.clone();
    thread::spawn(move || news.send(work()));
}

/// Читает клавиатурный процесс. Просьбы о раскладке выполняет сразу: он ждёт ответа, и
/// вместе с ним — нажатия человека.
fn listen_to_keyboard(socket: UnixStream, desktop: Arc<dyn Desktop>, news: Sender<News>) {
    thread::spawn(move || {
        for line in BufReader::new(socket).lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(FromKeyboard::SetLayout(index)) => desktop.set_layout(index),
                Ok(FromKeyboard::Created(_)) => {
                    let desktop = desktop.clone();
                    thread::spawn(move || desktop.welcome());
                }
                Ok(message) => drop(news.send(News::Keyboard(message))),
                Err(_) => {}
            }
        }
    });
}

/// Ждёт конца клавиатурного процесса. Остановленный — всё равно что умерший: клавиатура у
/// него, а нажатий он не читает.
fn wait_for_end(pid: i32) {
    loop {
        let mut status = 0;
        let found = unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED) };
        if found == pid && libc::WIFSTOPPED(status) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        } else if found == pid || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

fn has_rights(program: &Path) -> bool {
    fs::metadata(program).is_ok_and(|file| file.mode() & libc::S_ISGID != 0)
}

/// Доступ к клавиатуре установщик выдаёт новому файлу не сразу.
fn wait_for_rights(program: &Path) {
    for _ in 0..UPDATE_S {
        thread::sleep(Duration::from_secs(1));
        if has_rights(program) {
            return;
        }
    }
}

/// Зовёт `act`, когда файл подменили новым: так его меняют и редакторы, и установщики.
/// Вернула `false` — больше не нужно.
fn when_replaced(file: &Path, act: impl Fn() -> bool + Send + 'static) {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else { return };
    let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
    let (folder, name) = (folder.to_path_buf(), name.to_os_string());
    thread::spawn(move || {
        let Ok(watch) = evdev::Watch::new(&folder, libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) else { return };
        while let Ok(names) = watch.wait() {
            if names.contains(&name) && !act() {
                return;
            }
        }
    });
}
