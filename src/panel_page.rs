//! То, что окно настроек показывает само, без участия основной программы: страница и
//! список программ с иконками. Разметка, стили, код и шрифт лежат внутри, поэтому ни
//! сеть, ни файлы рядом окну не нужны.

use serde_json::{json, Value};

use crate::system::{self, App};

const PAGE: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const SCRIPT: &str = include_str!("../ui/app.js");
const FONT: &[u8] = include_bytes!("../ui/onest.woff2");

pub fn page() -> String {
    PAGE.replace("/*STYLE*/", &STYLE.replace("{FONT}", &base64(FONT))).replace("/*SCRIPT*/", SCRIPT)
}

fn describe(app: &App) -> Value {
    let icon = app.icon.as_ref().map(|i| json!({ "size": i.size, "data": base64(&i.rgba) }));
    json!({ "id": app.id, "name": app.name, "icon": icon })
}

/// Программы, которые сейчас открыты, и те из известных, что установлены.
pub fn apps_message(known: &[String]) -> String {
    let open = system::running_apps();
    let installed: Vec<Value> = known
        .iter()
        .filter(|id| !open.iter().any(|a| a.id == **id))
        .filter_map(|id| system::installed_app(id))
        .map(|a| describe(&a))
        .collect();
    let open: Vec<Value> = open.iter().map(describe).collect();
    json!({ "type": "apps", "open": open, "installed": installed }).to_string()
}

/// Программа, файл которой выбрал человек.
pub fn chosen_message(app: &App) -> String {
    json!({ "type": "chosen", "app": describe(app) }).to_string()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let n = part.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            let letter = LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char;
            out.push(if i <= part.len() { letter } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Icon;

    #[test]
    fn base64_is_standard() {
        for (raw, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(raw.as_bytes()), coded);
        }
        assert_eq!(base64(&[255, 254, 253]), "//79");
    }

    #[test]
    fn page_is_whole_and_needs_no_network() {
        let page = page();
        for mark in ["/*STYLE*/", "/*SCRIPT*/", "{FONT}"] {
            assert!(!page.contains(mark), "{mark} не подставлен");
        }
        assert_eq!(page.matches("</script").count(), 1, "код страницы обрывается раньше времени");
        assert_eq!(page.matches("</style").count(), 1);
        for (at, _) in page.match_indices("http") {
            let rest: String = page[at..].chars().take(60).collect();
            let known = ["https://github.com/PushkinTV/smart-keys", "http://www.w3.org/2000/svg", "http-equiv"];
            assert!(known.iter().any(|k| rest.starts_with(k)), "лишний адрес: {rest}");
        }
    }

    #[test]
    fn programs_are_described_for_the_page() {
        let icon = Some(Icon { size: 1, rgba: vec![1, 2, 3, 4] });
        let app = App { id: "a.exe".into(), name: "А".into(), icon };
        let sent: Value = serde_json::from_str(&chosen_message(&app)).unwrap();
        assert_eq!(sent["app"], json!({ "id": "a.exe", "name": "А", "icon": { "size": 1, "data": "AQIDBA==" } }));
    }
}
