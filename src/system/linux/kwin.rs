//! Окна KWin. Он показывает их только своим сценариям, поэтому спрашиваем через сценарий.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use zbus::blocking::{connection, Connection, MessageIterator, Proxy};
use zbus::message::Type;
use zbus::Message;

use super::var;
use super::windows::Names;
use crate::known_apps;

const PATIENCE: Duration = Duration::from_millis(500);

/// Есть в каждом нашем сценарии. `ME` — имя нашей связи в шине.
const COMMON: &str = r#"
function tell(what) {
    callDBus(ME, "/", "io.github.PushkinTV.SmartKeys", "Tell", JSON.stringify(what));
}
function names(window) {
    return [window.desktopFileName, window.resourceClass, window.resourceName].map(String);
}
"#;

const LIST: &str = r#"
const all = workspace.windowList ? workspace.windowList() : workspace.clientList();
tell(all.filter((window) => window.normalWindow && !window.skipTaskbar).map(names));
"#;

pub fn windows() -> Option<Vec<Names>> {
    // На X11 тоже бывает KWin, но там мы узнаём программы по-другому: см. `windows.rs`.
    var("WAYLAND_DISPLAY")?;
    let bus = connection::Builder::session().and_then(|bus| bus.method_timeout(PATIENCE).build()).ok()?;
    let (send, answer) = channel();
    let (mut messages, ear) = (MessageIterator::from(&bus), bus.clone());
    thread::spawn(move || messages.find_map(|message| told(&ear, &message.ok()?)).map(|text| send.send(text)));
    let name = "smart-keys-windows";
    let text = start(&bus, name, LIST).ok().and_then(|()| answer.recv_timeout(PATIENCE).ok());
    let _ = scripting(&bus).and_then(|all| all.call_noreply("unloadScript", &(name,)));
    remove_file(name);
    // Ответа могло и не быть, а его всё ещё ждут: без связи перестанут.
    let _ = bus.close();
    let all: Vec<Names> = serde_json::from_str(&text?).ok()?;
    Some(all.into_iter().map(own_names).collect())
}

/// Последнее имя окна Wayland — файл программы, а у всего, что написано на Python, он один.
/// Верить ему можно, если программа известна или сама никак не назвалась.
fn own_names(mut names: Names) -> Names {
    let file = names.pop().unwrap_or_default();
    if names.iter().all(String::is_empty) || known_apps::find(&file.to_lowercase()).is_some() {
        names.push(file);
    }
    names
}

fn scripting(bus: &Connection) -> zbus::Result<Proxy<'_>> {
    Proxy::new(bus, "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting")
}

fn file(name: &str) -> PathBuf {
    var("XDG_RUNTIME_DIR").unwrap_or_default().join(format!("{name}.js"))
}

/// Запускает сценарий внутри KWin. Там он и останется, пока его не выгрузят, — даже если
/// нас уже нет. Ответы придут вызовами на эту же связь: слушать их надо начать заранее.
pub fn start(bus: &Connection, name: &str, script: &str) -> zbus::Result<()> {
    let me = bus.unique_name().map(ToString::to_string).unwrap_or_default();
    let all = scripting(bus)?;
    // Прошлая копия программы могла закончиться внезапно, и её сценарий остался.
    all.call::<_, _, bool>("unloadScript", &(name,))?;
    fs::write(file(name), format!("const ME = \"{me}\";{COMMON}{script}"))?;
    all.call::<_, _, i32>("loadScript", &(file(name).display().to_string(), name))?;
    // Запускает всё, что загружено. По номеру нельзя: KWin может выдать один номер дважды.
    all.call("start", &())
}

/// Файл сценария больше не нужен. До первого ответа его удалять нельзя: KWin читает его не
/// сразу.
pub fn remove_file(name: &str) {
    let _ = fs::remove_file(file(name));
}

/// Что сказал наш сценарий — если это сообщение от него.
pub fn told(bus: &Connection, message: &Message) -> Option<String> {
    let header = message.header();
    if message.message_type() != Type::MethodCall || header.member()?.as_str() != "Tell" {
        return None;
    }
    // Шина помнит каждый вызов без ответа, а накопив их слишком много, перестала бы
    // передавать вызовы самого KWin.
    let _ = bus.reply(&header, &());
    message.body().deserialize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_not_named_after_python() {
        let left = |names: [&str; 3]| own_names(names.map(String::from).to_vec()).join(" ");
        assert_eq!(left(["org.gajim.Gajim", "org.gajim.gajim", "python3.14"]), "org.gajim.Gajim org.gajim.gajim");
        assert_eq!(left(["notes", "notes", "foot"]), "notes notes foot", "терминал под чужим именем");
        assert_eq!(left(["", "", "python3.14"]), "  python3.14", "другого имени нет");
    }
}
