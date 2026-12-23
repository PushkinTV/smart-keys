//! Слова, набранные не в той раскладке, у тех, кто печатает в «Русской» от Apple: знаки и
//! «ё» у неё на других клавишах, чем в Windows. Отдельный файл, потому что переключатель
//! один на весь процесс.

use smart_keys::config::AppConfig;
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::{Action, TypingEngine};
use smart_keys::keyboard_geo::{set_apple_russian, switch_layout, switch_punct, Lang};
use std::path::PathBuf;

#[test]
fn apple_russian_signs() {
    set_apple_russian(true);
    assert_eq!(switch_layout("to\\", Lang::Ru), "ещё");
    assert_eq!(switch_layout("ещё", Lang::En), "to\\");
    assert_eq!(switch_layout("[jhjij", Lang::Ru), "хорошо");
    for (typed, wanted) in [('^', ','), ('&', '.'), ('?', '?'), ('!', '!')] {
        assert_eq!(switch_punct(typed, Lang::Ru), wanted);
    }

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dictionaries");
    if !dir.join("ru.skd").exists() || !dir.join("en.skd").exists() {
        eprintln!("словарей нет, дальше не проверяю: см. README, раздел «Сборка»");
        return;
    }
    let mut engine = TypingEngine::new(SmartCorrector::load_default(&dir), AppConfig::default());
    for (typed, wanted) in [
        ("rfr ltkf? ", "как дела? "),
        ("ghbdtn^ rfr ltkf ", "привет, как дела "),
        ("z yt pyf.& ", "я не знаю. "),
        ("jy bl\\n ljvjq ", "он идёт домой "),
    ] {
        engine.on_navigation();
        let mut screen = String::new();
        for ch in typed.chars() {
            match engine.on_char(ch, Some("com.tdesktop.telegram")) {
                Action::Replace { backspaces, insert_text, .. } => {
                    for _ in 0..backspaces {
                        screen.pop();
                    }
                    screen.push_str(&insert_text);
                }
                _ => screen.push(ch),
            }
        }
        assert_eq!(screen, wanted, "набрано: {typed}");
    }
}
