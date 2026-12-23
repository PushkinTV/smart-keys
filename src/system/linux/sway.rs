//! Разговор с sway через его сокет и список окон из него.

use std::io::{self, Read, Write};
use std::iter;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde_json::Value;

use super::var;
use super::windows::Names;

/// О чём можно спросить. Номера — из протокола i3, которому следует sway.
pub const COMMAND: u32 = 0;
const SUBSCRIBE: u32 = 2;
const TREE: u32 = 4;
pub const INPUTS: u32 = 100;

const MAGIC: &[u8; 6] = b"i3-ipc";
/// Sway отвечает сразу, разве что занят, когда человек только вошёл. Молчит дольше —
/// значит, завис, и ждать его незачем.
const PATIENCE: Duration = Duration::from_secs(5);

fn open() -> io::Result<UnixStream> {
    UnixStream::connect(var("SWAYSOCK").ok_or(io::ErrorKind::NotFound)?)
}

fn send(socket: &mut UnixStream, kind: u32, text: &str) -> io::Result<()> {
    let mut message = MAGIC.to_vec();
    message.extend((text.len() as u32).to_ne_bytes());
    message.extend(kind.to_ne_bytes());
    message.extend(text.as_bytes());
    socket.write_all(&message)
}

fn receive(socket: &mut UnixStream) -> io::Result<Value> {
    let (mut magic, mut size, mut kind) = ([0; MAGIC.len()], [0; 4], [0; 4]);
    socket.read_exact(&mut magic)?;
    socket.read_exact(&mut size)?;
    socket.read_exact(&mut kind)?;
    let mut text = vec![0; u32::from_ne_bytes(size) as usize];
    socket.read_exact(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}

/// Задаёт вопрос. У каждого своё подключение: опоздавший ответ на прошлый не спутать с
/// ответом на этот.
pub fn ask(kind: u32, text: &str) -> io::Result<Value> {
    let mut socket = open()?;
    socket.set_read_timeout(Some(PATIENCE))?;
    send(&mut socket, kind, text)?;
    receive(&mut socket)
}

/// Новости о том, что перечислено в `events`. Заканчиваются вместе с sway.
pub fn news(events: &str) -> io::Result<impl Iterator<Item = Value>> {
    let mut socket = open()?;
    send(&mut socket, SUBSCRIBE, events)?;
    receive(&mut socket)?;
    Ok(iter::from_fn(move || receive(&mut socket).ok()))
}

pub fn windows() -> Option<Vec<Names>> {
    let mut found = Vec::new();
    collect(&ask(TREE, "").ok()?, &mut found);
    Some(found)
}

/// Имена программ — у листьев дерева: выше них рабочие столы и мониторы.
fn collect(node: &Value, found: &mut Vec<Names>) {
    // Программы, которые работают через X11, называют себя иначе. Имя берём то же, что
    // sway сообщает и о текущем окне.
    let name = node["app_id"].as_str().or_else(|| node["window_properties"]["class"].as_str());
    found.extend(name.map(|name| vec![name.to_string()]));
    for inside in ["nodes", "floating_nodes"] {
        node[inside].as_array().into_iter().flatten().for_each(|node| collect(node, found));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_found_anywhere_in_the_tree() {
        let tree = r#"{"type":"root","nodes":[{"type":"output","name":"__i3","nodes":[{"type":"workspace",
            "nodes":[],"floating_nodes":[{"app_id":"foot","nodes":[]}]}]},{"type":"output","nodes":[
            {"type":"workspace","app_id":null,"nodes":[{"nodes":[{"app_id":"org.gnome.TextEditor"},
            {"app_id":null,"window_properties":{"class":"Code","instance":"code"}}]}],"floating_nodes":[]}]}]}"#;
        let mut found = Vec::new();
        collect(&serde_json::from_str(tree).unwrap(), &mut found);
        assert_eq!(found, [["foot"], ["org.gnome.TextEditor"], ["Code"]]);
    }

    #[test]
    fn messages_are_framed_as_sway_expects() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        send(&mut ours, COMMAND, "nop").unwrap();
        let mut got = [0; 17];
        theirs.read_exact(&mut got).unwrap();
        assert_eq!(got[..], [&MAGIC[..], &3u32.to_ne_bytes(), &0u32.to_ne_bytes(), b"nop"].concat());
        send(&mut theirs, INPUTS, r#"[{"success":true}]"#).unwrap();
        assert_eq!(receive(&mut ours).unwrap()[0]["success"], true);
        drop(theirs);
        assert!(receive(&mut ours).is_err(), "sway закрылся");
    }
}
