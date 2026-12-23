//! Можно ли сейчас трогать клавиатуру: на экране ли наш сеанс и не заблокирован ли он.
//!
//! На экране блокировки, в другой консоли и у другого пользователя клавиши не наши, и
//! захват на это время снимается.

use std::sync::mpsc::{channel, Sender};
use std::thread;

use zbus::blocking::{connection, fdo::PropertiesProxy, Connection, MessageIterator, Proxy};
use zbus::zvariant::OwnedObjectPath;
use zbus::MatchRule;

/// Адрес постоянный: переменной с другим адресом тут верить нельзя.
const SYSTEM_BUS: &str = "unix:path=/run/dbus/system_bus_socket";
const LOGIND: &str = "org.freedesktop.login1";
const SESSION: &str = "org.freedesktop.login1.Session";

/// Что известно о сеансе. Разные источники узнают разное, поэтому складываем.
#[derive(Clone, Copy)]
struct Session {
    active: bool,
    remote: bool,
    locked: bool,
    /// То же самое, но от самой программы блокировки: в logind сообщают не все.
    covered: bool,
}

enum Change {
    Logind { active: Option<bool>, locked: Option<bool> },
    Covered(bool),
}

/// Следит за сеансом; `tell` зовётся сразу и при каждой перемене.
pub fn watch(tell: impl Fn(bool)) {
    let (send, changes) = channel();
    let to_screensaver = send.clone();
    thread::spawn(move || drop(listen_to_screensaver(&to_screensaver)));
    let mut now = Session { active: true, remote: false, locked: false, covered: false };
    // Нет logind — нет и переключения сеансов: считаем, что наш всегда на экране.
    if let Ok((session, start)) = own_session() {
        now = start;
        thread::spawn(move || drop(listen_to_logind(&session, &send)));
    }
    let allowed = |s: Session| s.active && !s.remote && !s.locked && !s.covered;
    let mut told = allowed(now);
    tell(told);
    for change in changes {
        match change {
            Change::Logind { active, locked } => {
                now.active = active.unwrap_or(now.active);
                now.locked = locked.unwrap_or(now.locked);
            }
            Change::Covered(on) => now.covered = on,
        }
        if allowed(now) != told {
            told = !told;
            tell(told);
        }
    }
    // Все, кто следил, замолчали: последнее известное состояние остаётся в силе.
}

fn own_session() -> zbus::Result<(Proxy<'static>, Session)> {
    let bus = connection::Builder::address(SYSTEM_BUS)?.build()?;
    let user = unsafe { libc::getuid() };
    let manager = Proxy::new(&bus, LOGIND, "/org/freedesktop/login1", "org.freedesktop.login1.Manager")?;
    // Номер сеанса приходит из переменной, а сеанс должен быть наш.
    let is_ours = |path: &OwnedObjectPath| {
        let owner = Proxy::new(&bus, LOGIND, path, SESSION).and_then(|s| s.get_property::<(u32, OwnedObjectPath)>("User"));
        owner.is_ok_and(|(owner, _)| owner == user)
    };
    let by_id = |id: String| manager.call::<_, _, OwnedObjectPath>("GetSession", &(id,)).ok().filter(is_ours);
    let path = std::env::var("XDG_SESSION_ID")
        .ok()
        .and_then(by_id)
        .or_else(|| manager.call("GetSessionByPID", &(std::process::id(),)).ok())
        // Программу запустил не сам сеанс, а служба пользователя: берём его главный.
        .or_else(|| {
            let user: OwnedObjectPath = manager.call("GetUser", &(user,)).ok()?;
            let user = Proxy::new(&bus, LOGIND, user, "org.freedesktop.login1.User").ok()?;
            user.get_property::<(String, OwnedObjectPath)>("Display").ok().map(|(_, path)| path)
        })
        .ok_or(zbus::Error::InterfaceNotFound)?;
    let session = Proxy::new(&bus, LOGIND, path, SESSION)?;
    let start = Session {
        active: session.get_property("Active")?,
        remote: session.get_property("Remote")?,
        locked: session.get_property("LockedHint").unwrap_or(false),
        covered: false,
    };
    Ok((session, start))
}

fn listen_to_logind(session: &Proxy, send: &Sender<Change>) -> zbus::Result<()> {
    let properties =
        PropertiesProxy::builder(session.connection()).destination(LOGIND)?.path(session.path())?.build()?;
    let changes = properties.receive_properties_changed()?;
    // Между первым чтением и подпиской состояние могло смениться.
    let read = |name| session.get_property::<bool>(name).ok();
    let _ = send.send(Change::Logind { active: read("Active"), locked: read("LockedHint") });
    for change in changes {
        let change = change.args()?;
        let read = |name| change.changed_properties().get(name).and_then(|v| bool::try_from(v).ok());
        let _ = send.send(Change::Logind { active: read("Active"), locked: read("LockedHint") });
    }
    Ok(())
}

/// Программы блокировки разных рабочих столов сообщают об одном и том же одинаково:
/// сигналом `ActiveChanged`.
fn listen_to_screensaver(send: &Sender<Change>) -> zbus::Result<()> {
    let bus = Connection::session()?;
    let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).member("ActiveChanged")?.build();
    for message in MessageIterator::for_match_rule(rule, &bus, None)? {
        let message = message?;
        let is_saver = message.header().interface().is_some_and(|i| i.ends_with("ScreenSaver"));
        if let Ok(on) = message.body().deserialize::<bool>() {
            if is_saver {
                let _ = send.send(Change::Covered(on));
            }
        }
    }
    Ok(())
}
