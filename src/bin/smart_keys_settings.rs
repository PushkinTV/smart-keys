//! Окно настроек. Открывает его основная программа с ключом `--panel` и говорит с ним
//! строками JSON через ввод и вывод (см. `panel.rs`). Команды страницы окно передаёт ей
//! как есть, а само отвечает только за то, что от движка не зависит: список открытых
//! программ, выбор файла, ссылки.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::error::Error;
use std::io::{stdin, stdout, BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use tao::dpi::LogicalSize;
#[cfg(not(target_os = "macos"))]
use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
#[cfg(not(target_os = "macos"))]
use tao::monitor::MonitorHandle;
use tao::window::{Icon, Theme, Window, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

use smart_keys::panel_page::{apps_message, chosen_message, page};
use smart_keys::{icon, system};

const SIZE: LogicalSize<f64> = LogicalSize::new(980.0, 700.0);
const MIN_SIZE: LogicalSize<f64> = LogicalSize::new(780.0, 480.0);
/// Окно появляется, когда страница нарисована: без белой вспышки. Но если она молчит,
/// через столько покажем как есть.
const PATIENCE: Duration = Duration::from_secs(5);

enum Message {
    /// Строка от основной программы.
    FromProgram(String),
    /// Основная программа закрылась, окну без неё делать нечего.
    ProgramGone,
    FromPage(String),
    ToPage(String),
    ShowAnyway,
}

fn main() -> ExitCode {
    if !std::env::args().any(|a| a == "--panel") {
        // Окно запустили само по себе. Открыть его — дело основной программы.
        let Ok(own) = std::env::current_exe() else { return ExitCode::FAILURE };
        let program = own.with_file_name(format!("smart_keys{}", std::env::consts::EXE_SUFFIX));
        return if Command::new(program).spawn().is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    #[cfg(target_os = "linux")]
    gdk_pixbuf::glib::set_prgname(Some(system::WINDOW_NAME));
    let event_loop = EventLoopBuilder::<Message>::with_user_event().build();
    let to_loop = event_loop.create_proxy();
    let window = WindowBuilder::new()
        .with_title("SmartKeys")
        .with_inner_size(SIZE)
        .with_min_inner_size(MIN_SIZE)
        .with_window_icon(Icon::from_rgba(icon::app(64), 64, 64).ok())
        .with_visible(false)
        .build(&event_loop)?;
    window.set_background_color(Some(background(window.theme())));
    centre(&window);

    let mut context = WebContext::new(data_folder());
    let webview = open_page(&window, &mut context, to_loop.clone())?;
    listen_to_program(to_loop.clone());
    later(to_loop.clone(), || {
        thread::sleep(PATIENCE);
        Message::ShowAnyway
    });

    let mut config = PathBuf::new();
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. }
            | Event::UserEvent(Message::ProgramGone) => *flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::ThemeChanged(theme), .. } => {
                window.set_background_color(Some(background(theme)));
                let _ = webview.set_background_color(background(theme));
            }
            Event::UserEvent(Message::ShowAnyway) if !window.is_visible() => show(&window, &webview),
            Event::UserEvent(Message::ToPage(line)) => give(&webview, &line),
            Event::UserEvent(Message::FromProgram(line)) => {
                let message: Value = serde_json::from_str(&line).unwrap_or_default();
                match message["type"].as_str() {
                    Some("show") => {
                        #[cfg(target_os = "linux")]
                        message["token"].as_str().into_iter().for_each(|token| let_forward(&window, token));
                        show(&window, &webview);
                        #[cfg(target_os = "linux")]
                        system::bring_forward();
                    }
                    Some(_) => {
                        config = message["config"].as_str().unwrap_or_default().into();
                        give(&webview, &line);
                    }
                    None => {}
                }
            }
            Event::UserEvent(Message::FromPage(text)) => {
                let message: Value = serde_json::from_str(&text).unwrap_or_default();
                if message["cmd"].is_string() {
                    let mut out = stdout().lock();
                    if writeln!(out, "{message}").and_then(|()| out.flush()).is_err() {
                        *flow = ControlFlow::Exit;
                    }
                    return;
                }
                match message["host"].as_str() {
                    Some("ready") => show(&window, &webview),
                    Some("apps") => {
                        let known = strings(&message["known"]);
                        later(to_loop.clone(), move || Message::ToPage(apps_message(&known)));
                    }
                    Some("choose") => {
                        if let Some(app) = system::choose_app_file().and_then(|f| system::app_from_file(&f)) {
                            give(&webview, &chosen_message(&app));
                        }
                    }
                    Some("link") => {
                        system::open_link(message["url"].as_str().unwrap_or_default());
                    }
                    Some("folder") => {
                        system::show_in_folder(&config);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    })
}

fn strings(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// Делает долгое дело в стороне: окно в это время должно откликаться.
fn later(to_loop: EventLoopProxy<Message>, work: impl FnOnce() -> Message + Send + 'static) {
    thread::spawn(move || {
        let _ = to_loop.send_event(work());
    });
}

fn listen_to_program(to_loop: EventLoopProxy<Message>) {
    thread::spawn(move || {
        for line in stdin().lock().lines().map_while(Result::ok) {
            if to_loop.send_event(Message::FromProgram(line)).is_err() {
                return;
            }
        }
        let _ = to_loop.send_event(Message::ProgramGone);
    });
}

/// Передаёт странице сообщение. JSON — это готовое выражение на её языке.
fn give(webview: &WebView, json: &str) {
    let _ = webview.evaluate_script(&format!("receive({json})"));
}

fn show(window: &Window, webview: &WebView) {
    window.set_minimized(false);
    window.set_visible(true);
    #[cfg(target_os = "linux")]
    touch(window);
    window.set_focus();
    let _ = webview.focus();
}

/// X11 пускает вперёд только окно, которым человек занимался позже всех. Показать это окно он
/// попросил сейчас.
#[cfg(target_os = "linux")]
fn touch(window: &Window) {
    use gtk::prelude::{Cast, WidgetExt};
    use tao::platform::unix::WindowExtUnix;
    let own = window.gtk_window().window().and_then(|window| window.downcast::<gdkx11::X11Window>().ok());
    if let Some(own) = own {
        own.set_user_time(gdkx11::x11_get_server_time(&own));
    }
}

/// Wayland не пускает вперёд окно, которое само об этом попросило. Нужен пропуск: рабочий
/// стол выдаёт его, когда человек щёлкает по значку или запускает программу.
#[cfg(target_os = "linux")]
fn let_forward(window: &Window, token: &str) {
    use gtk::prelude::GtkWindowExt;
    use tao::platform::unix::WindowExtUnix;
    window.gtk_window().set_startup_id(token);
}

/// Цвет страницы: виден, пока она не нарисована и когда окно растягивают.
fn background(theme: Theme) -> (u8, u8, u8, u8) {
    if theme == Theme::Dark { (0x19, 0x1c, 0x1a, 255) } else { (0xf1, 0xf3, 0xef, 255) }
}

/// Ставит окно посередине того экрана, где сейчас мышь, целиком над панелью задач.
#[cfg(not(target_os = "macos"))]
fn centre(window: &Window) {
    let monitor = window
        .cursor_position()
        .ok()
        .and_then(|at| window.monitor_from_point(at.x, at.y))
        .or_else(|| window.primary_monitor());
    let Some(monitor) = monitor else { return };
    let (at, free) = free_area(&monitor);
    let (outer, inner) = (window.outer_size(), window.inner_size());
    let wanted: PhysicalSize<u32> = SIZE.to_physical(monitor.scale_factor());
    // Место по одной оси: где встанет окно и сколько в нём останется без рамки.
    let place = |at: i32, free: u32, frame: u32, wanted: u32| {
        let size = wanted.min(free.saturating_sub(frame));
        (at + (free.saturating_sub(size + frame) / 2) as i32, size)
    };
    let (x, width) = place(at.x, free.width, outer.width.saturating_sub(inner.width), wanted.width);
    let (y, height) = place(at.y, free.height, outer.height.saturating_sub(inner.height), wanted.height);
    window.set_outer_position(PhysicalPosition::new(x, y));
    window.set_inner_size(PhysicalSize::new(width, height));
}

/// Часть экрана, не занятая панелью задач: её начало и размер.
#[cfg(windows)]
fn free_area(monitor: &MonitorHandle) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    use tao::platform::windows::MonitorHandleExtWindows;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor.hmonitor() as _, &mut info) } == 0 {
        return (monitor.position(), monitor.size());
    }
    let free = info.rcWork;
    (
        PhysicalPosition::new(free.left, free.top),
        PhysicalSize::new((free.right - free.left) as u32, (free.bottom - free.top) as u32),
    )
}

#[cfg(target_os = "linux")]
fn free_area(monitor: &MonitorHandle) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    (monitor.position(), monitor.size())
}

/// То же для macOS, без Dock и строки меню. Здесь всё в точках: библиотека переводит их в
/// пиксели по тому экрану, где окно создано, а мышь может быть на экране с другим масштабом.
#[cfg(target_os = "macos")]
fn centre(window: &Window) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSScreen, NSWindow};
    use objc2_foundation::{NSMouseInRect, NSPoint, NSRect, NSSize};
    use tao::platform::macos::WindowExtMacOS;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(window) = (unsafe { window.ns_window().cast::<NSWindow>().as_ref() }) else { return };
    let (screens, mouse) = (NSScreen::screens(mtm), NSEvent::mouseLocation());
    let here = screens.iter().find(|s| NSMouseInRect(mouse, s.frame(), false));
    let Some(screen) = here.or_else(|| screens.firstObject()) else { return };
    let free = screen.visibleFrame();
    let inside = NSRect::new(NSPoint::ZERO, NSSize::new(SIZE.width, SIZE.height));
    let wanted = window.frameRectForContentRect(inside).size;
    let size = NSSize::new(wanted.width.min(free.size.width), wanted.height.min(free.size.height));
    let at = NSPoint::new(
        free.origin.x + (free.size.width - size.width) / 2.0,
        free.origin.y + (free.size.height - size.height) / 2.0,
    );
    window.setFrame_display(NSRect::new(at, size), false);
}

fn open_page(
    window: &Window,
    context: &mut WebContext,
    to_loop: EventLoopProxy<Message>,
) -> wry::Result<WebView> {
    let builder = WebViewBuilder::new_with_web_context(context)
        .with_html(page())
        .with_background_color(background(window.theme()))
        .with_incognito(true)
        .with_clipboard(true)
        .with_general_autofill_enabled(false)
        .with_ipc_handler(move |request| {
            let _ = to_loop.send_event(Message::FromPage(request.into_body()));
        })
        // Странице некуда уходить: всё, что ей нужно, уже внутри.
        .with_navigation_handler(|url| url.starts_with("data:") || url.starts_with("about:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false);
    attach(builder, window)
}

#[cfg(windows)]
fn attach(builder: WebViewBuilder, window: &Window) -> wry::Result<WebView> {
    use wry::WebViewBuilderExtWindows;
    builder
        .with_browser_accelerator_keys(false)
        // Первая строка — то, что библиотека передаёт сама. Без видеокарты окно занимает
        // вдвое меньше памяти и не зависит от её драйвера. Остальное — чтобы движок
        // браузера не ходил в сеть по своим делам.
        .with_additional_browser_args(concat!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu",
            " --disable-background-networking --disable-component-update --disable-sync",
            " --disable-domain-reliability --no-pings",
            " --host-resolver-rules=\"MAP * ~NOTFOUND\"",
        ))
        .build(window)
}

#[cfg(target_os = "macos")]
fn attach(builder: WebViewBuilder, window: &Window) -> wry::Result<WebView> {
    add_menu();
    builder.build(window)
}

/// В macOS сочетания клавиш берутся из меню: без него не работали бы ни ⌘C с ⌘V, ни ⌘W.
/// ⌘Q закрывает только окно, сама программа работает дальше.
#[cfg(target_os = "macos")]
fn add_menu() {
    use objc2::runtime::Sel;
    use objc2::{sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;

    type Items<'a> = &'a [(&'a str, Sel, &'a str)];
    let menus: [(&str, Items); 3] = [
        ("SmartKeys", &[("Закрыть настройки", sel!(terminate:), "q")]),
        ("Правка", &[
            ("Отменить", sel!(undo:), "z"),
            ("Повторить", sel!(redo:), "Z"),
            ("Вырезать", sel!(cut:), "x"),
            ("Скопировать", sel!(copy:), "c"),
            ("Вставить", sel!(paste:), "v"),
            ("Выбрать все", sel!(selectAll:), "a"),
        ]),
        ("Окно", &[("Свернуть", sel!(performMiniaturize:), "m"), ("Закрыть", sel!(performClose:), "w")]),
    ];
    let Some(mtm) = MainThreadMarker::new() else { return };
    let text = NSString::from_str;
    let bar = NSMenu::new(mtm);
    for (title, items) in menus {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &text(title));
        for (title, action, key) in items {
            unsafe { menu.addItemWithTitle_action_keyEquivalent(&text(title), Some(*action), &text(key)) };
        }
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    }
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
}

#[cfg(target_os = "linux")]
fn attach(builder: WebViewBuilder, window: &Window) -> wry::Result<WebView> {
    use tao::platform::unix::WindowExtUnix;
    use wry::WebViewBuilderExtUnix;
    let frame = window.default_vbox().ok_or(wry::Error::MessageSender)?;
    builder.build_gtk(frame)
}

/// Где движок браузера держит своё служебное. Личного там нет: окно открывается как
/// приватное.
fn data_folder() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("SmartKeys").join("WebView2"))
}
