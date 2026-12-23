//! Разговор с Hyprland через его сокеты и список окон из него.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::Value;

use super::var;
use super::windows::Names;

/// Hyprland отвечает сразу, разве что занят, когда человек только вошёл. Молчит дольше —
/// значит, завис, и ждать его незачем.
const PATIENCE: Duration = Duration::from_secs(5);

fn open(socket: &str) -> io::Result<UnixStream> {
    let folder = || Some(var("XDG_RUNTIME_DIR")?.join("hypr").join(var("HYPRLAND_INSTANCE_SIGNATURE")?));
    UnixStream::connect(folder().ok_or(io::ErrorKind::NotFound)?.join(socket))
}

/// Просит что-то сделать и возвращает ответ. На каждую просьбу — своё подключение.
pub fn run(command: &str) -> io::Result<String> {
    let mut socket = open(".socket.sock")?;
    socket.set_read_timeout(Some(PATIENCE))?;
    socket.write_all(command.as_bytes())?;
    let mut answer = String::new();
    socket.read_to_string(&mut answer)?;
    Ok(answer)
}

pub fn ask(about: &str) -> io::Result<Value> {
    Ok(serde_json::from_str(&run(&format!("j/{about}"))?)?)
}

/// Новости: что случилось и с чем. Заканчиваются вместе с Hyprland.
pub fn news() -> io::Result<impl Iterator<Item = (String, String)>> {
    Ok(BufReader::new(open(".socket2.sock")?).split(b'\n').map_while(Result::ok).filter_map(|line| parse(&line)))
}

fn parse(line: &[u8]) -> Option<(String, String)> {
    let line = String::from_utf8_lossy(line);
    line.split_once(">>").map(|(event, about)| (event.to_string(), about.to_string()))
}

pub fn windows() -> Option<Vec<Names>> {
    Some(names(&ask("clients").ok()?))
}

fn names(windows: &Value) -> Vec<Names> {
    let all = windows.as_array().into_iter().flatten();
    all.filter_map(|window| window["class"].as_str()).map(|name| vec![name.to_string()]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_is_an_event_and_what_it_is_about() {
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(parse(b"openlayer>>rofi"), pair("openlayer", "rofi"));
        assert_eq!(parse(b"activewindowv2>>"), pair("activewindowv2", ""));
        assert_eq!(parse("activewindow>>foot,a >> б".as_bytes()), pair("activewindow", "foot,a >> б"));
        assert_eq!(parse(b"?"), None);
    }

    #[test]
    fn windows_have_names() {
        let windows = r#"[{"address":"0x1","class":"foot","xwayland":false},{"address":"0x2","class":"Code"}]"#;
        assert_eq!(names(&serde_json::from_str(windows).unwrap()), [["foot"], ["Code"]]);
        assert!(names(&Value::Null).is_empty());
    }
}
