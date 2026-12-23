//! Иконка в строке меню, её меню и короткие сообщения.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{sel, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBeep, NSBitmapImageRep, NSBox, NSBoxType, NSColor, NSControlStateValueOn,
    NSDeviceRGBColorSpace, NSEventMask, NSFont, NSImage, NSMenu, NSMenuItem, NSPanel, NSScreen, NSStatusBar,
    NSStatusItem, NSStatusWindowLevel, NSTextField, NSTitlePosition, NSVariableStatusItemLength,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use smart_keys::config::AppMode;
use smart_keys::icon;
use smart_keys::panel::{Command, Flag};

use super::ffi::IsSecureEventInputEnabled;
use super::{later, with_state};

/// Высота картинки в строке меню; на экранах Retina на каждую точку их приходится две.
const ICON_POINTS: f64 = 18.0;
const ICON_PIXELS: u32 = 36;
const MESSAGE_WIDTH: f64 = 300.0;
const MESSAGE_MARGIN: f64 = 14.0;
/// Отступ сообщения от края экрана.
const MESSAGE_GAP: f64 = 10.0;
const MESSAGE_MS: u64 = 8000;

struct Tray {
    item: Retained<NSStatusItem>,
    /// Кому сообщать о щелчках по иконке и по пунктам меню.
    target: Retained<AnyObject>,
    working: Option<Retained<NSImage>>,
    paused: Option<Retained<NSImage>>,
    message: Option<Retained<NSPanel>>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// Что делают пункты меню, по порядку. `None` — открыть окно настроек.
    static CHOICES: RefCell<Vec<Option<Command>>> = const { RefCell::new(Vec::new()) };
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// Пока меню открыто, нажатия принадлежат ему.
pub fn is_menu_open() -> bool {
    MENU_OPEN.get()
}

pub fn choice(number: usize) -> Option<Option<Command>> {
    CHOICES.with_borrow(|all| all.get(number).cloned())
}

fn main_thread() -> Option<MainThreadMarker> {
    MainThreadMarker::new()
}

/// Чёрный рисунок на прозрачном: цвет под строку меню macOS подбирает сама.
fn image(look: icon::Tray) -> Option<Retained<NSImage>> {
    let side = ICON_PIXELS as isize;
    let canvas = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), null_mut(), side, side, 8, 4, true, false,
            NSDeviceRGBColorSpace, 4 * side, 32,
        )
    }?;
    let to = canvas.bitmapData();
    if to.is_null() {
        return None;
    }
    let from = icon::tray(ICON_PIXELS, look);
    unsafe { std::slice::from_raw_parts_mut(to, from.len()) }.copy_from_slice(&from);
    let size = NSSize::new(ICON_POINTS, ICON_POINTS);
    canvas.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&canvas);
    image.setTemplate(true);
    Some(image)
}

pub fn show(target: Retained<AnyObject>) {
    let Some(mtm) = main_thread() else { return };
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = item.button(mtm) {
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(iconClicked:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
    }
    let (working, paused) = (image(icon::Tray::Template), image(icon::Tray::TemplatePaused));
    TRAY.set(Some(Tray { item, target, working, paused, message: None }));
}

/// Обновляет картинку и подсказку.
pub fn update() {
    let Some((on, ready, hotkey)) = with_state(|st| (st.engine.is_on(), st.has_access, st.hotkey_note())) else {
        return;
    };
    let tip = match (ready, on) {
        (false, _) => "SmartKeys — нет доступа к клавиатуре".to_string(),
        (true, true) => format!("SmartKeys — работает{hotkey}"),
        (true, false) => format!("SmartKeys — пауза{hotkey}"),
    };
    TRAY.with_borrow(|tray| {
        let (Some(tray), Some(mtm)) = (tray, main_thread()) else { return };
        let Some(button) = tray.item.button(mtm) else { return };
        let image = if on && ready { &tray.working } else { &tray.paused };
        button.setImage(image.as_deref());
        button.setToolTip(Some(&NSString::from_str(&tip)));
    });
}

/// Собирает меню и запоминает, что делает каждый пункт.
struct Builder {
    mtm: MainThreadMarker,
    target: Retained<AnyObject>,
    choices: Vec<Option<Command>>,
}

impl Builder {
    fn menu(&self) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm);
        // Иначе macOS сама решала бы, какие пункты доступны.
        menu.setAutoenablesItems(false);
        menu
    }

    fn line(&self, menu: &NSMenu, title: &str) -> Retained<NSMenuItem> {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &NSString::from_str(title),
                None,
                &NSString::new(),
            )
        };
        menu.addItem(&item);
        item
    }

    fn item(&mut self, menu: &NSMenu, title: &str, checked: bool, choice: Option<Command>) {
        let item = self.line(menu, title);
        unsafe {
            item.setTarget(Some(&self.target));
            item.setAction(Some(sel!(menuChosen:)));
        }
        item.setTag(self.choices.len() as isize);
        if checked {
            item.setState(NSControlStateValueOn);
        }
        self.choices.push(choice);
    }

    fn separator(&self, menu: &NSMenu) {
        menu.addItem(&NSMenuItem::separatorItem(self.mtm));
    }
}

pub fn show_menu() {
    let Some((config, on, ready, app, hotkey)) = with_state(|st| {
        let app = st.last_app.clone();
        (st.engine.config.clone(), st.engine.is_on(), st.has_access, app, st.hotkey_note())
    }) else {
        return;
    };
    let Some(mtm) = main_thread() else { return };
    let Some((status, target)) = TRAY.with_borrow(|t| t.as_ref().map(|t| (t.item.clone(), t.target.clone()))) else {
        return;
    };
    let mut build = Builder { mtm, target, choices: Vec::new() };
    let menu = build.menu();
    if !ready {
        build.item(&menu, "Разрешить доступ к клавиатуре…", false, Some(Command::GrantAccess));
        build.separator(&menu);
    } else if unsafe { IsSecureEventInputEnabled() } != 0 {
        // Иначе непонятно, почему ничего не исправляется.
        build.line(&menu, "Сейчас открыто поле пароля: macOS никому не показывает нажатия").setEnabled(false);
        build.separator(&menu);
    }
    build.item(&menu, "Настройки…", false, None);
    build.separator(&menu);
    build.item(&menu, &format!("Включено{hotkey}"), on, Some(Command::Enable { on: !on }));
    if on {
        build.item(&menu, "Пауза на час", false, Some(Command::Pause { minutes: 60 }));
    }
    if let Some((id, name)) = app {
        let now = config.mode_of(Some(&id));
        let sub = build.menu();
        for (title, mode) in [
            ("Исправлять всё", AppMode::Full),
            ("Только русский текст (код и команды не трогать)", AppMode::ProseOnly),
            ("Ничего не исправлять", AppMode::Off),
        ] {
            build.item(&sub, title, now == mode, Some(Command::Mode { app: id.clone(), mode }));
        }
        build.line(&menu, &format!("В программе {name}")).setSubmenu(Some(&sub));
    }
    build.separator(&menu);
    let flag = |name, on: bool| Some(Command::Flag { name, on });
    let (typos, layout) = (config.autocorrect, config.layout_switch);
    build.item(&menu, "Исправлять опечатки", typos, flag(Flag::Autocorrect, !typos));
    build.item(&menu, "Исправлять слова в чужой раскладке", layout, flag(Flag::LayoutSwitch, !layout));
    build.separator(&menu);
    build.item(&menu, "Выход", false, Some(Command::Quit));

    CHOICES.set(std::mem::take(&mut build.choices));
    MENU_OPEN.set(true);
    // Постоянное меню открывалось бы и левой кнопкой, поэтому оно есть, только пока открыто.
    status.setMenu(Some(&menu));
    if let Some(button) = status.button(mtm) {
        unsafe { button.performClick(None) };
    }
    status.setMenu(None);
    MENU_OPEN.set(false);
}

/// Показывает сообщение в углу экрана, там же, где уведомления macOS. Сами уведомления не
/// годятся: на них нужно отдельное разрешение. И окошко под иконкой не годится: в macOS 27 оно
/// забирает себе клавиатуру, и всё, что человек в это время набрал, пропадает.
pub fn say(text: &str) {
    let Some(mtm) = main_thread() else { return };
    hide_message();
    let panel = message(text, mtm);
    if let Some(screen) = NSScreen::mainScreen(mtm) {
        let (free, size) = (screen.visibleFrame(), panel.frame().size);
        panel.setFrameOrigin(NSPoint::new(
            free.origin.x + free.size.width - size.width - MESSAGE_GAP,
            free.origin.y + free.size.height - size.height - MESSAGE_GAP,
        ));
    }
    panel.orderFrontRegardless();
    let shown = Retained::as_ptr(&panel) as usize;
    TRAY.with_borrow_mut(|t| {
        if let Some(tray) = t {
            tray.message = Some(panel);
        }
    });
    later(MESSAGE_MS, move || {
        let same = TRAY.with_borrow(|t| {
            t.as_ref().and_then(|t| t.message.as_ref()).is_some_and(|m| Retained::as_ptr(m) as usize == shown)
        });
        if same {
            hide_message();
        }
    });
}

/// Окошко без рамки: ни клавиатуру, ни щелчки оно не принимает.
fn message(text: &str, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let title = NSTextField::labelWithString(&NSString::from_str("SmartKeys"), mtm);
    title.setFont(Some(&NSFont::boldSystemFontOfSize(NSFont::systemFontSize())));
    let body = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    let heights = [&body, &title].map(|label| label.sizeThatFits(NSSize::new(MESSAGE_WIDTH, f64::MAX)).height);
    let size = NSSize::new(MESSAGE_WIDTH + 2.0 * MESSAGE_MARGIN, heights[0] + heights[1] + 2.0 * MESSAGE_MARGIN);
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);

    let back = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    back.setBoxType(NSBoxType::Custom);
    back.setTitlePosition(NSTitlePosition::NoTitle);
    back.setContentViewMargins(NSSize::new(0.0, 0.0));
    back.setBorderWidth(0.0);
    back.setCornerRadius(MESSAGE_MARGIN);
    back.setFillColor(&NSColor::windowBackgroundColor());
    let mut bottom = MESSAGE_MARGIN;
    for (label, height) in [body, title].iter().zip(heights) {
        label.setFrame(NSRect::new(NSPoint::new(MESSAGE_MARGIN, bottom), NSSize::new(MESSAGE_WIDTH, height)));
        back.addSubview(label);
        bottom += height;
    }

    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // Владеет окном Rust: второй раз освобождать его macOS не должна.
    unsafe { panel.setReleasedWhenClosed(false) };
    // Иначе у программы, которая не впереди, окно бы сразу спряталось.
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setContentView(Some(&back));
    panel
}

fn hide_message() {
    let old = TRAY.with_borrow_mut(|t| t.as_mut().and_then(|t| t.message.take()));
    if let Some(old) = old {
        old.orderOut(None);
    }
}

pub fn beep() {
    NSBeep();
}
