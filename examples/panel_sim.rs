//! Окно настроек без окна и без перехвата клавиатуры: настоящий движок и настоящая
//! страница для проверок в браузере (`scripts/panel_test.cjs`).
//!
//! `panel_sim --page` печатает страницу. `panel_sim <словари>` читает строки JSON:
//! команды окна, `{"type":"текст","app":"программа"}` — будто это напечатали (⌫ —
//! Backspace), `{"extras":{…}}` — подменить то, что знает только оболочка. В ответ на
//! каждую — новое состояние. `{"host":"apps"}` и `{"file":"путь к программе"}` отвечают
//! тем же, чем настоящее окно.

use std::io::{stdin, stdout, BufRead, Write};
use std::path::Path;
use std::time::Instant;

use serde_json::Value;
use smart_keys::config::AppConfig;
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::TypingEngine;
use smart_keys::panel::{apply, state, Command, Extras, Flag};
use smart_keys::panel_page::{apps_message, chosen_message, page};
use smart_keys::system::app_from_file;

fn main() {
    let arg = std::env::args().nth(1).expect("--page или папка словарей");
    if arg == "--page" {
        return print!("{}", page());
    }
    let mut engine = TypingEngine::new(SmartCorrector::load_default(Path::new(&arg)), AppConfig::default());
    let mut extras = Extras {
        hotkey_ok: true,
        autostart: Some(true),
        config: r"C:\Programs\SmartKeys\config.json".into(),
        ..Extras::default()
    };
    let mut pause_until: Option<Instant> = None;
    for line in stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if message["host"] == "apps" {
            println!("{}", apps_message(&[]));
            continue;
        }
        if let Some(file) = message["file"].as_str() {
            if let Some(app) = app_from_file(Path::new(file)) {
                println!("{}", chosen_message(&app));
            }
            continue;
        }
        if let Some(text) = message["type"].as_str() {
            let app = message["app"].as_str();
            for c in text.chars() {
                if c == '⌫' { engine.on_backspace(app) } else { engine.on_char(c, app) };
            }
        } else if message["extras"].is_object() {
            let e = &message["extras"];
            extras.hotkey_ok = e["hotkey_ok"].as_bool().unwrap_or(extras.hotkey_ok);
            extras.autostart = e.get("autostart").map_or(extras.autostart, Value::as_bool);
            extras.needs = e["needs"].as_str().map(|n| &*n.to_string().leak());
            if e["unsupported"] == true {
                extras.unsupported = &[Flag::AutoPauseFullscreen, Flag::SwitchSystemLayout];
            }
        } else if let Ok(command) = serde_json::from_value::<Command>(message) {
            let out = apply(command, &mut engine);
            if let Some(pause) = out.switched {
                pause_until = pause.map(|left| Instant::now() + left);
            }
            extras.autostart = out.autostart.or(extras.autostart);
        }
        extras.pause_left = pause_until.map(|t| t.saturating_duration_since(Instant::now()));
        println!("{}", state(&engine, &extras));
        let _ = stdout().flush();
    }
}
