//! Поля пароля. Рабочий стол о них не знает, но программы сами рассказывают о своих полях
//! службе специальных возможностей (AT-SPI) — той, через которую экран читают вслух.
//!
//! Рассказывают не все: GTK — всегда, Qt и браузеры — только когда такое чтение включено.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use zbus::blocking::{connection, Connection, MessageIterator, Proxy};
use zbus::message::Type;
use zbus::zvariant::{Structure, Value};
use zbus::{MatchRule, Message};

const PASSWORD_TEXT: u32 = 40;
/// «Курсор здесь» — двенадцатый из признаков, которые поле сообщает о себе.
const FOCUSED: u32 = 1 << 12;
/// Программа могла зависнуть: ждать её ответа до бесконечности незачем.
const PATIENCE: Duration = Duration::from_millis(500);

/// Слушает программы, пока `unlocked` говорит, что экран открыт. `tell` зовётся, когда курсор
/// входит в поле пароля и когда уходит из него.
///
/// На время блокировки связь рвём. Оболочка GNOME 46, когда её слушают, помнит то, что уже
/// закрыла, — и падает, если потом экран читает кто-то другой. А закрывает и открывает она
/// больше всего, когда экран блокируют.
pub fn watch(unlocked: &Receiver<bool>, tell: impl Fn(bool) + Send + Sync + 'static) {
    let tell = Arc::new(tell);
    let (mut ear, mut last) = (None::<(Connection, thread::JoinHandle<_>)>, None);
    for on in unlocked {
        if let Some((bus, listener)) = ear.take() {
            let _ = bus.close();
            last = listener.join().unwrap_or_default();
        }
        if on {
            ear = connect().ok().map(|bus| {
                let (own, tell, last) = (bus.clone(), tell.clone(), last.take());
                (bus, thread::spawn(move || listen(&own, last, &*tell)))
            });
        }
    }
}

fn connect() -> zbus::Result<Connection> {
    let session = Connection::session()?;
    let address: String =
        Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?.call("GetAddress", &())?;
    connection::Builder::address(address.as_str())?.method_timeout(PATIENCE).build()
}

fn events(bus: &Connection) -> zbus::Result<MessageIterator> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.a11y.atspi.Event.Object")?
        .member("StateChanged")?
        .add_arg("focused")?
        .build();
    let events = MessageIterator::for_match_rule(rule, bus, None)?;
    // Без этого программы молчат, чтобы не тратиться зря.
    let registry = "org.a11y.atspi.Registry";
    let event = ("object:state-changed:focused",);
    bus.call_method(Some(registry), "/org/a11y/atspi/registry", Some(registry), "RegisterEvent", &event)?;
    Ok(events)
}

/// Принимает и возвращает последнее поле пароля: после блокировки человек снова в нём, а новость
/// об этом мы не застали.
fn listen(bus: &Connection, mut last: Option<Place>, tell: &impl Fn(bool)) -> Option<Place> {
    let events = events(bus).into_iter().flatten();
    let mut field = last.clone().filter(|place| !is_shell(bus, place) && has_cursor(bus, place));
    if field.is_some() {
        tell(true);
    }
    for event in events.map_while(Result::ok) {
        let Some((place, entered)) = read(&event) else { continue };
        if entered && is_password(bus, &place) {
            last = Some(place.clone());
            field = Some(place);
            tell(true);
        } else if field.is_some() && (entered || field.as_ref() == Some(&place)) {
            field = None;
            tell(false);
        }
    }
    if field.is_some() {
        tell(false);
    }
    last
}

/// Какое поле — программа и место в ней.
type Place = (String, String);

/// Место и вошёл ли в него курсор.
fn read(event: &Message) -> Option<(Place, bool)> {
    let header = event.header();
    let place = (header.sender()?.to_string(), header.path()?.to_string());
    let body = event.body();
    let details: Structure = body.deserialize().ok()?;
    let entered = i32::try_from(details.fields().get(1)?).ok()? != 0;
    Some((place, entered))
}

fn is_password(bus: &Connection, place: &Place) -> bool {
    let role = ask(bus, place, "GetRole");
    role.is_some_and(|said| said.body().deserialize::<u32>().is_ok_and(|role| role == PASSWORD_TEXT))
}

/// Поле в самой оболочке, а не в программе. О нём спрашивать нельзя: она его уже закрыла.
fn is_shell(bus: &Connection, (program, _): &Place) -> bool {
    let root = "/org/a11y/atspi/accessible/root";
    let name = ("org.a11y.atspi.Application", "ToolkitName");
    let said = bus.call_method(Some(program.as_str()), root, Some("org.freedesktop.DBus.Properties"), "Get", &name);
    said.map_or(true, |said| said.body().deserialize::<Value>().map_or(true, |name| name == Value::from("clutter")))
}

fn has_cursor(bus: &Connection, place: &Place) -> bool {
    let has_focus = |bits: Vec<u32>| bits.first().is_some_and(|bits| bits & FOCUSED != 0);
    ask(bus, place, "GetState").is_some_and(|said| said.body().deserialize().is_ok_and(has_focus))
}

fn ask(bus: &Connection, (program, path): &Place, what: &str) -> Option<Message> {
    bus.call_method(Some(program.as_str()), path.as_str(), Some("org.a11y.atspi.Accessible"), what, &()).ok()
}
