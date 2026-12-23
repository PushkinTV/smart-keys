//! Стресс-тесты и граничные сценарии SmartKeys.
//!
//! Здесь собраны намеренно странные, длинные и «нечеловеческие» входные данные:
//! URL/пути/почты, смешанный RU+EN, эмодзи, откаты всех видов, контекстная
//! раскладка 1–2 букв, секреты, склейки/разделения, конфиг и детерминированный fuzz.

mod apps;

use apps::{BROWSER, CHAT, DESIGN, EDITOR, GOOGLE_KEY, PASSWORDS, TERMINAL};
use smart_keys::config::{load_config, save_config, AppConfig, AppMode};
use smart_keys::corrector::{CorrectionKind, SmartCorrector};
use smart_keys::lexicon::Lexicon;
use smart_keys::model::Params;
use smart_keys::engine::{Action, TypingEngine};
use smart_keys::keyboard_geo::{
    detect_script, is_adjacent, preserve_case, switch_layout, Lang, Script,
};
use smart_keys::secrets_guard::{detect_secret, detect_secrets, luhn_check};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Мини-приложение, эмулирующее текстовое поле Windows.
struct VirtualApp {
    process: &'static str,
    text: String,
    warnings: Vec<String>,
}

impl VirtualApp {
    fn new(process: &'static str) -> Self {
        Self {
            process,
            text: String::new(),
            warnings: Vec::new(),
        }
    }

    fn type_str(&mut self, engine: &mut TypingEngine, s: &str) {
        for ch in s.chars() {
            match engine.on_char(ch, Some(self.process)) {
                Action::None => self.text.push(ch),
                Action::WarnSecret(label) => {
                    self.text.push(ch);
                    self.warnings.push(label.to_string());
                }
                Action::Replace {
                    backspaces,
                    insert_text,
                    original,
                    ..
                } => {
                    assert!(self.text.ends_with(&original), "стёр бы чужой текст: {original:?} в {:?}", self.text);
                    for _ in 0..backspaces {
                        self.text.pop();
                    }
                    self.text.push_str(&insert_text);
                }
            }
        }
    }

    fn backspace(&mut self, engine: &mut TypingEngine) {
        match engine.on_backspace(Some(self.process)) {
            Action::None => {
                self.text.pop();
            }
            Action::Replace {
                backspaces,
                insert_text,
                original,
                ..
            } => {
                assert!(self.text.ends_with(&original), "стёр бы чужой текст: {original:?} в {:?}", self.text);
                for _ in 0..backspaces {
                    self.text.pop();
                }
                self.text.push_str(&insert_text);
            }
            Action::WarnSecret(label) => {
                self.warnings.push(label.to_string());
            }
        }
    }
}

fn main_corrector() -> SmartCorrector {
    let mut ru = Lexicon::new(Lang::Ru, Params::default());
    for &(w, f) in &[
        ("привет", 50_000),
        ("сегодня", 40_000),
        ("хорошо", 45_000),
        ("жизнь", 30_000),
        ("люблю", 35_000),
        ("нормально", 25_000),
        ("программа", 20_000),
        ("клавиатура", 15_000),
        ("тест", 18_000),
        ("работает", 22_000),
        ("спасибо", 30_000),
        ("ёлка", 5_000),
        ("елка", 5_000),
        ("дела", 40_000),
        ("поехали", 12_000),
        ("хотя", 46_068),
        ("бы", 594_884),
        ("целом", 20_000),
        ("раскладке", 10_000),
        ("слово", 25_563),
        ("словосочетаний", 10_000),
        ("пишу", 15_000),
        ("на", 50_000),
        ("скинь", 20_000),
        ("открой", 20_000),
        ("сделай", 20_000),
        ("файл", 20_000),
        ("зал", 15_000),
        ("знаю", 30_000),
        ("иду", 20_000),
        ("меня", 40_000),
        ("как", 50_000),
        ("он", 50_000),
        ("я", 50_000),
        ("в", 50_000),
        ("и", 50_000),
        ("не", 50_000),
        ("у", 50_000),
        ("мы", 50_000),
        ("текст", 25_000),
        ("пару", 20_000),
        ("хотя бы", 9_000),
        ("в целом", 9_000),
        ("не знаю", 9_000),
        ("диск", 9_000),
        ("скорость", 9_000),
        ("проекте", 9_000),
        ("где", 40_000),
        ("ты", 50_000),
        ("это", 90_000),
    ] {
        ru.add_word(w, f);
    }
    let mut en = Lexicon::new(Lang::En, Params::default());
    for &(w, f) in &[
        ("the", 900_000),
        ("hello", 80_000),
        ("world", 70_000),
        ("python", 40_000),
        ("rust", 35_000),
        ("keyboard", 25_000),
        ("windows", 50_000),
        ("test", 60_000),
        ("here", 70_000),
        ("json", 12_000),
        ("git", 30_000),
        ("push", 20_000),
        ("code", 25_000),
        ("am", 10_000),
        ("to", 700_000),
        ("github", 9_000),
        ("users", 20_000),
        ("name", 30_000),
    ] {
        en.add_word(w, f);
    }
    SmartCorrector::new(ru, en)
}

fn temp_config(tag: &str) -> (PathBuf, PathBuf) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("smart_keys_edge_{tag}_{ts}"));
    let path = dir.join("config.json");
    (dir, path)
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------
// 1. URL, пути, почты, теги, версии, технический ввод
// ---------------------------------------------------------------------------

#[test]
fn url_with_typo_is_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "https://example.com/prviet ");
    assert_eq!(app.text, "https://example.com/prviet ");
    assert_eq!(engine.stats.typos_fixed, 0);
    assert_eq!(engine.stats.layouts_fixed, 0);
}

#[test]
fn windows_paths_are_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, r"C:\Users\name\test.txt ");
    assert_eq!(app.text, r"C:\Users\name\test.txt ");
    // Путь с опечаткой в имени файла тоже не трогаем.
    app.text.clear();
    app.type_str(&mut engine, r"D:\docs\првиет.docx ");
    assert_eq!(app.text, r"D:\docs\првиет.docx ");
}

#[test]
fn email_is_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "user@mail.ru ");
    assert_eq!(app.text, "user@mail.ru ");
}

#[test]
fn hashtag_and_mention_are_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "#Antigravity @nick ");
    assert_eq!(app.text, "#Antigravity @nick ");
}

#[test]
fn versions_ip_and_time_are_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "v1.2.3 192.168.0.1 14:30 ");
    assert_eq!(app.text, "v1.2.3 192.168.0.1 14:30 ");
}

#[test]
fn cpp_and_csharp_are_not_corrected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "c++ c# ");
    assert_eq!(app.text, "c++ c# ");
}

#[test]
fn mixed_ru_en_it_sentences_are_preserved() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "пишу на rust и python ");
    assert_eq!(app.text, "пишу на rust и python ");

    app.text.clear();
    app.type_str(&mut engine, "скинь pr в tg ");
    assert_eq!(app.text, "скинь pr в tg ");

    app.text.clear();
    app.type_str(&mut engine, "сделай git push ");
    assert_eq!(app.text, "сделай git push ");

    app.text.clear();
    app.type_str(&mut engine, "открой json файл ");
    assert_eq!(app.text, "открой json файл ");

    app.text.clear();
    app.type_str(&mut engine, "в vs code ");
    assert_eq!(app.text, "в vs code ");
}

// ---------------------------------------------------------------------------
// 2. Эмодзи, Unicode, кавычки, скобки, суррогатные пары
// ---------------------------------------------------------------------------

#[test]
fn emoji_after_typo_does_not_break_correction() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "привте 😀 ");
    assert_eq!(app.text, "привет 😀 ");
}

#[test]
fn guillemets_still_trigger_correction() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "«првиет» ");
    assert_eq!(app.text, "«привет» ");
}

#[test]
fn parentheses_trigger_correction() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "(првиет) ");
    assert_eq!(app.text, "(привет) ");
}

#[test]
fn square_brackets_valid_word_stays_intact() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "[текст] ");
    assert_eq!(app.text, "[текст] ");
}

#[test]
fn quoted_word_in_wrong_layout_keeps_its_quotes() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "\"ghbdtn\" ");
    assert_eq!(app.text, "\"привет\" ");
}

#[test]
fn yo_words_and_uppercase_are_kept() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "ёлка ЁЛКА елка ");
    assert_eq!(app.text, "ёлка ЁЛКА елка ");
}

#[test]
fn unicode_dashes_and_ellipsis_do_not_break_stream() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "привет — хорошо… ");
    assert_eq!(app.text, "привет — хорошо… ");

    // Тире/многоточие как разделитель тоже завершают слово.
    app.text.clear();
    app.type_str(&mut engine, "првиет— хорошо… ");
    assert_eq!(app.text, "привет— хорошо… ");
}

#[test]
fn long_line_with_four_byte_emoji_truncates_safely() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut warns = 0usize;
    for _ in 0..200 {
        let a = engine.on_char('😀', Some("telegram.exe"));
        assert_eq!(a, Action::None);
    }
    for ch in "sk-ant-api03-1234567890abcdefghijklmno".chars() {
        if matches!(engine.on_char(ch, Some("telegram.exe")), Action::WarnSecret(_)) {
            warns += 1;
        }
    }
    assert_eq!(warns, 1);
}

#[test]
fn unicode_helpers_handle_non_letters() {
    assert_eq!(detect_script("😀🚀"), Script::Other);
    assert_eq!(detect_script("abcф"), Script::Mixed);
    assert_eq!(switch_layout("😀—…«»", Lang::Ru), "😀—…«»");
    assert_eq!(switch_layout("😀—…«»", Lang::En), "😀—…«»");
    assert!(!is_adjacent('😀', '🚀', Lang::Ru));
    // Первая буква заглавная даже после ведущего символа.
    assert_eq!(preserve_case("[Jhjij", "хорошо"), "Хорошо");
}

// ---------------------------------------------------------------------------
// 3. Пустой ввод, пробелы, длинные слова
// ---------------------------------------------------------------------------

#[test]
fn empty_input_and_repeated_whitespace_are_safe() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    for ch in [' ', ' ', '\t', '\t', '\n', '\r', ' '] {
        assert_eq!(engine.on_char(ch, Some("telegram.exe")), Action::None);
    }
    assert_eq!(engine.on_backspace(Some("telegram.exe")), Action::None);
    assert_eq!(engine.stats.typos_fixed, 0);
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn backspace_on_empty_buffer_is_safe() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    for _ in 0..10 {
        assert_eq!(engine.on_backspace(Some("telegram.exe")), Action::None);
    }
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn very_long_cyrillic_word_over_100_chars_does_not_panic() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let word = "а".repeat(120);
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, &format!("{word} "));
    assert_eq!(app.text, format!("{word} "));
}

#[test]
fn very_long_latin_word_over_100_chars_does_not_panic() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let word = "x".repeat(150);
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, &format!("{word} "));
    assert_eq!(app.text, format!("{word} "));
    assert_eq!(engine.stats.typos_fixed, 0);
}

#[test]
fn repeated_words_with_many_spaces_do_not_join() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "слово   сочетаний ");
    assert_eq!(app.text, "слово   сочетаний ");
}

// ---------------------------------------------------------------------------
// 4. Откат Backspace во всех режимах
// ---------------------------------------------------------------------------

#[test]
fn double_backspace_reverts_then_deletes_regular_char() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    assert_eq!(app.text, "привет ");

    app.backspace(&mut engine);
    assert_eq!(app.text, "првиет ");
    assert_eq!(engine.stats.reverts, 1);

    app.backspace(&mut engine);
    assert_eq!(app.text, "првиет");
    assert_eq!(engine.stats.reverts, 1);
}

#[test]
fn backspace_reverts_join_exactly() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "слово сочетаний ");
    assert_eq!(app.text, "словосочетаний ");

    app.backspace(&mut engine);
    assert_eq!(app.text, "слово сочетаний ");
    assert_eq!(engine.stats.reverts, 1);
}

#[test]
fn backspace_reverts_split_and_second_revert_whitelists() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");

    app.type_str(&mut engine, "хотябы ");
    assert_eq!(app.text, "хотя бы ");
    app.backspace(&mut engine);
    assert_eq!(app.text, "хотябы ");
    assert_eq!(engine.stats.reverts, 1);
    assert!(!engine.config.user_words_set().contains("хотябы"));

    // Второй раз — всё ещё исправляет, но откат добавляет в белый список.
    app.type_str(&mut engine, "хотябы ");
    assert_eq!(app.text, "хотябы хотя бы ");
    app.backspace(&mut engine);
    assert_eq!(app.text, "хотябы хотябы ");

    // Третий раз слово уже не трогаем.
    app.type_str(&mut engine, "хотябы ");
    assert_eq!(engine.stats.auto_whitelisted, 1);
    assert!(engine.config.user_words_set().contains("хотябы"));
    assert_eq!(app.text, "хотябы хотябы хотябы ");
}

#[test]
fn backspace_reverts_punctuation_tail() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "Првиет, ");
    assert_eq!(app.text, "Привет, ");

    app.backspace(&mut engine);
    assert_eq!(app.text, "Првиет, ");
    assert_eq!(engine.stats.reverts, 1);
}

#[test]
fn backspace_does_not_revert_after_next_letter() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    app.type_str(&mut engine, "x");
    let action = engine.on_backspace(Some("telegram.exe"));
    assert_eq!(action, Action::None);
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn backspace_does_not_revert_after_window_change() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    engine.on_window_change();
    assert_eq!(engine.on_backspace(Some("telegram.exe")), Action::None);
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn backspace_does_not_revert_after_navigation() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    engine.on_navigation();
    assert_eq!(engine.on_backspace(Some("telegram.exe")), Action::None);
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn backspace_reverts_layout_word_starting_with_bracket() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "[jhjij ");
    assert_eq!(app.text, "хорошо ");

    app.backspace(&mut engine);
    assert_eq!(app.text, "[jhjij ");
    assert_eq!(engine.stats.reverts, 1);
}

#[test]
fn backspace_reverts_title_case_layout_word() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "Ghbdtn ");
    assert_eq!(app.text, "Привет ");

    app.backspace(&mut engine);
    assert_eq!(app.text, "Ghbdtn ");
}

// ---------------------------------------------------------------------------
// 5. Контекстная раскладка 1–2 букв
// ---------------------------------------------------------------------------

#[test]
fn tiny_words_are_converted_together_with_the_next_one() {
    // Написал «github» и забыл переключиться: «d» само по себе ничего не доказывает,
    // но следующее слово показывает, что раскладка чужая.
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "github d ");
    assert_eq!(app.text, "github d ");
    app.type_str(&mut engine, "ghjtrnt ");
    assert_eq!(app.text, "github в проекте ");

    app.text.clear();
    engine.on_window_change();
    app.type_str(&mut engine, "ns ult ");
    assert_eq!(app.text, "ты где ");
}

#[test]
fn tiny_latin_word_is_fixed_by_a_frequent_phrase() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "я yt знаю ");
    assert_eq!(app.text, "я не знаю ");
}

#[test]
fn lone_latin_letter_inside_russian_text_is_a_name() {
    // Версия 1.0 превращала «диск d» в «диск в».
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "диск d текст c ");
    assert_eq!(app.text, "диск d текст c ");
}

#[test]
fn layout_switched_in_the_middle_of_a_word() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    // Первые буквы успели уйти латиницей; во втором слове «c» — латинская.
    app.type_str(&mut engine, "gривет cкорость web-сайт ");
    assert_eq!(app.text, "привет скорость web-сайт ");
}

#[test]
fn context_layout_switches_to_english_after_english() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "hello ещ world тфьу here ");
    assert_eq!(app.text, "hello to world name here ");
}

#[test]
fn context_layout_keeps_technical_abbreviations() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "привет ok ai it go id tg vk ");
    assert_eq!(app.text, "привет ok ai it go id tg vk ");
}

#[test]
fn context_layout_does_not_touch_single_e_at_line_start() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "e меня ");
    assert_eq!(app.text, "e меня ");
}

#[test]
fn context_layout_obeys_layout_switch_toggle() {
    let mut cfg = AppConfig::default();
    cfg.layout_switch = false;
    let mut engine = TypingEngine::new(main_corrector(), cfg);
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "Привет как дела e меня ");
    assert_eq!(app.text, "Привет как дела e меня ");
}

// ---------------------------------------------------------------------------
// 6. Секреты: граничные случаи
// ---------------------------------------------------------------------------

#[test]
fn secret_inside_url_is_detected() {
    let text = "https://api.example.com/v1?key=sk-proj-1234567890abcdefghijklmnop";
    assert_eq!(detect_secret(text), Some("OpenAI / DeepSeek API key"));

    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut warns = Vec::new();
    for ch in text.chars() {
        if let Action::WarnSecret(label) = engine.on_char(ch, Some("telegram.exe")) {
            warns.push(label);
        }
    }
    assert_eq!(warns, vec!["OpenAI / DeepSeek API key"]);
}

#[test]
fn two_different_secrets_on_one_line_both_warn() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut warns: Vec<&'static str> = Vec::new();
    let line = format!("sk-ant-api03-1234567890abcdefghijklmno {GOOGLE_KEY}");
    for ch in line.chars() {
        if let Action::WarnSecret(label) = engine.on_char(ch, Some("telegram.exe")) {
            warns.push(label);
        }
    }
    assert_eq!(warns, vec!["Anthropic API key", "Google API key"]);
    assert_eq!(engine.stats.secrets_warned, 2);
}

#[test]
fn anthropic_and_openai_on_same_line_both_warn() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut warns: Vec<&'static str> = Vec::new();
    let line = "sk-ant-api03-1234567890abcdefghijklmno sk-1234567890abcdefghijklmnop";
    for ch in line.chars() {
        if let Action::WarnSecret(label) = engine.on_char(ch, Some("telegram.exe")) {
            warns.push(label);
        }
    }
    assert_eq!(warns, vec!["Anthropic API key", "OpenAI / DeepSeek API key"]);
}

#[test]
fn same_secret_type_twice_on_line_does_not_spam() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut warns = 0usize;
    let line = "sk-ant-api03-1234567890abcdefghijklmno sk-ant-api03-1234567890abcdefghijklmno";
    for ch in line.chars() {
        if matches!(engine.on_char(ch, Some("telegram.exe")), Action::WarnSecret(_)) {
            warns += 1;
        }
    }
    assert_eq!(warns, 1);
    assert_eq!(engine.stats.secrets_warned, 1);
}

#[test]
fn sk_ant_short_tail_is_not_mistaken_for_openai() {
    assert_eq!(detect_secret("sk-ant-1234567890"), None);
    assert_eq!(detect_secret("sk-ant-1234567890abcdef"), None);
    assert_eq!(
        detect_secret("prefix sk-ant-1234567890abcdefghij token"),
        Some("Anthropic API key")
    );
    assert!(detect_secrets("sk-ant-1234567890abcdef").is_empty());
}

#[test]
fn phone_number_is_not_a_bank_card() {
    assert_eq!(detect_secret("+7 999 123-45-67"), None);
    assert_eq!(detect_secret("тел. +7 (999) 123-45-67"), None);
}

#[test]
fn sixteen_digits_bad_luhn_is_not_a_card() {
    assert!(!luhn_check("4532015112830367"));
    assert_eq!(detect_secret("4532 0151 1283 0367"), None);
    assert_eq!(detect_secret("4532015112830367"), None);
}

#[test]
fn amex_fifteen_digits_luhn_is_detected() {
    assert!(luhn_check("378282246310005"));
    assert!(!luhn_check("378282246310006"));
    assert_eq!(
        detect_secret("card 3782 822463 10005 ok"),
        Some("Bank card number")
    );
    assert_eq!(detect_secret("card 3782 822463 10006 ok"), None);
}

#[test]
fn secret_newline_resets_warning_state() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let key = "sk-ant-api03-1234567890abcdefghijklmno";
    let mut warns = 0usize;
    for ch in key.chars().chain(std::iter::once('\n')).chain(key.chars()) {
        if matches!(engine.on_char(ch, Some("telegram.exe")), Action::WarnSecret(_)) {
            warns += 1;
        }
    }
    assert_eq!(warns, 2);
    assert_eq!(engine.stats.secrets_warned, 2);
}

#[test]
fn luhn_length_boundaries() {
    assert!(!luhn_check("453201511283")); // 12 цифр — слишком коротко
    assert!(luhn_check("4532015112830366")); // 16
    assert!(!luhn_check("453201511283036a"));
    assert!(!luhn_check(""));
}

// ---------------------------------------------------------------------------
// 7. Склейки и разделения слов
// ---------------------------------------------------------------------------

/// Мини-словарь из пар «слово, частота».
fn corrector_of(ru: &[(&str, u64)], en: &[(&str, u64)]) -> SmartCorrector {
    let mut lex = (
        Lexicon::new(Lang::Ru, Params::default()),
        Lexicon::new(Lang::En, Params::default()),
    );
    ru.iter().for_each(|&(w, f)| lex.0.add_word(w, f));
    en.iter().for_each(|&(w, f)| lex.1.add_word(w, f));
    SmartCorrector::new(lex.0, lex.1)
}

#[test]
fn valid_long_word_is_not_split() {
    let corr = corrector_of(
        &[("слово", 50_000), ("сочетаний", 5_000), ("словосочетаний", 10_000), ("слово сочетаний", 5)],
        &[],
    );
    let mut engine = TypingEngine::new(corr, AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "словосочетаний ");
    assert_eq!(app.text, "словосочетаний ");
}

#[test]
fn two_frequent_words_are_not_glued() {
    // «за то» и «зато» — оба верны: выбор человека сильнее нашей догадки.
    let corr = corrector_of(
        &[("за", 900_000), ("то", 900_000), ("зато", 40_000), ("по", 900_000), ("этому", 90_000), ("поэтому", 90_000)],
        &[],
    );
    let mut engine = TypingEngine::new(corr, AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "за то по этому ");
    assert_eq!(app.text, "за то по этому ");
}

#[test]
fn stray_space_inside_a_word_is_removed() {
    let corr = corrector_of(&[("привет", 50_000), ("при", 40_000), ("как", 90_000)], &[]);
    let mut engine = TypingEngine::new(corr, AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "при вет ");
    assert_eq!(app.text, "привет ");
}

// ---------------------------------------------------------------------------
// 8. Конфиг, исключения процесса, странные значения
// ---------------------------------------------------------------------------

#[test]
fn excluded_processes_are_case_insensitive_and_none_is_not_excluded() {
    let engine = TypingEngine::new(main_corrector(), AppConfig::default());
    assert!(engine.is_excluded(Some(&PASSWORDS.to_uppercase())));
    assert!(engine.is_excluded(Some(DESIGN)));
    // Терминалы и редакторы кода больше не выключены: там правится русский текст.
    assert!(!engine.is_excluded(Some(&EDITOR.to_uppercase())));
    assert!(!engine.is_excluded(Some(TERMINAL)));
    assert!(!engine.is_excluded(None));
    assert!(!engine.is_excluded(Some("notepad.exe")));
}

#[test]
fn excluded_process_blocks_typing_and_none_process_allows_it() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new(PASSWORDS.to_uppercase().leak());
    app.type_str(&mut engine, "првиет ");
    assert_eq!(app.text, "првиет ");
    assert_eq!(engine.stats.typos_fixed, 0);

    engine.on_window_change();
    let mut actions = Vec::new();
    for ch in "првиет ".chars() {
        actions.push(engine.on_char(ch, None));
    }
    assert!(actions
        .last()
        .map(|a| matches!(a, Action::Replace { .. }))
        .unwrap_or(false));
}

#[test]
fn config_min_word_len_zero_is_safe() {
    let mut cfg = AppConfig::default();
    cfg.min_word_len = 0;
    let mut engine = TypingEngine::new(main_corrector(), cfg);
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    assert_eq!(app.text, "привет ");
    // Пустой/пробельный ввод по-прежнему безопасен.
    assert_eq!(engine.on_char(' ', Some("telegram.exe")), Action::None);
}

#[test]
fn config_auto_whitelist_after_zero_whitelists_immediately() {
    let mut cfg = AppConfig::default();
    cfg.auto_whitelist_after = 0;
    let mut engine = TypingEngine::new(main_corrector(), cfg);
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет ");
    app.backspace(&mut engine);
    assert_eq!(app.text, "првиет ");
    // Засчитываем, только когда человек пишет дальше.
    assert_eq!(engine.stats.auto_whitelisted, 0);
    app.type_str(&mut engine, "а");
    assert!(engine.config.user_words_set().contains("првиет"));
    assert_eq!(engine.stats.auto_whitelisted, 1);
}

#[test]
fn config_record_revert_edge_cases() {
    let mut cfg = AppConfig::default();
    cfg.auto_whitelist_after = 2;
    assert!(!cfg.record_revert(""));
    assert!(!cfg.record_revert("   "));
    assert!(!cfg.record_revert("Слово")); // 1-й откат, регистр нормализуется
    assert!(cfg.record_revert("слово")); // 2-й -> в белый список
    let words = cfg.user_words_set();
    assert!(words.contains("слово"));
    assert_eq!(cfg.user_words.len(), 1);
    assert!(!cfg.record_revert("слово"));
    assert!(!cfg.record_revert("СЛОВО"));
    assert_eq!(cfg.user_words.len(), 1);
}

#[test]
fn config_unknown_fields_and_partial_defaults() {
    let (dir, path) = temp_config("unknown");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        &path,
        r#"{"enabled": false, "unknown_field": 123, "nested": {"a": [1,2,3]}}"#,
    )
    .unwrap();
    let cfg = load_config(&path);
    assert!(!cfg.enabled);
    assert!(cfg.autocorrect);
    assert!(cfg.layout_switch);
    assert!(cfg.secret_guard);
    assert_eq!(cfg.min_word_len, 3);
    assert_eq!(cfg.auto_whitelist_after, 2);
    assert!(cfg.excluded_set().contains(PASSWORDS));
    cleanup(&dir);
}

#[test]
fn config_corrupt_json_and_invalid_utf8_fallback() {
    let (dir, path) = temp_config("corrupt");
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(&path, "{ not valid json !!!").unwrap();
    let cfg = load_config(&path);
    assert!(cfg.enabled);
    assert!(cfg.excluded_set().contains(PASSWORDS));

    std::fs::write(&path, vec![0xFFu8, 0xFE, 0x00, 0x80, 0x81]).unwrap();
    let cfg2 = load_config(&path);
    assert!(cfg2.enabled);
    assert_eq!(cfg2.min_word_len, 3);
    assert!(cfg2.user_words.is_empty());
    cleanup(&dir);
}

#[test]
fn config_roundtrip_with_edge_values() {
    let (dir, path) = temp_config("roundtrip");
    let mut cfg = AppConfig::default();
    cfg.min_word_len = 0;
    cfg.auto_whitelist_after = 0;
    cfg.excluded_processes.clear();
    cfg.user_words.push("Слово".to_string());
    save_config(&cfg, &path).unwrap();

    let loaded = load_config(&path);
    assert_eq!(loaded.min_word_len, 0);
    assert_eq!(loaded.auto_whitelist_after, 0);
    assert!(loaded.excluded_set().is_empty());
    assert!(loaded.user_words_set().contains("слово"));
    cleanup(&dir);
}

#[test]
fn config_missing_file_creates_defaults() {
    let (dir, path) = temp_config("missing");
    let cfg = load_config(&path);
    assert!(path.exists());
    assert!(cfg.enabled);
    assert!(cfg.excluded_set().contains(PASSWORDS));
    let loaded = load_config(&path);
    assert!(loaded.enabled);
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// 9. Детерминированный fuzz: никаких паник
// ---------------------------------------------------------------------------

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

#[test]
fn fuzz_6000_random_events_no_panic() {
    let chars: Vec<char> = concat!(
        "абвгдеёжзийклмнопрстуфхцчшщъыьэюя",
        "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ",
        "abcdefghijklmnopqrstuvwxyz",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
        "0123456789",
        " .,;:!?()[]{}<>\"'`~@#%^&*+-=_/\\|",
        "😀🚀🔥🎉",
        "—…«»",
        "\t\n\r"
    )
    .chars()
    .collect();
    let procs: &[Option<&str>] = &[
        None,
        Some("notepad.exe"),
        Some("telegram.exe"),
        Some(TERMINAL),
        Some(EDITOR),
    ];

    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut replaces = 0u32;
    let mut warns = 0u32;

    for i in 0..6000u32 {
        let r = xorshift64(&mut state);
        let proc = procs[(r as usize) % procs.len()];
        match r % 100 {
            0..=54 => {
                let ch = chars[(xorshift64(&mut state) as usize) % chars.len()];
                match engine.on_char(ch, proc) {
                    Action::None => {}
                    Action::WarnSecret(_) => warns += 1,
                    Action::Replace { .. } => replaces += 1,
                }
            }
            55..=70 => {
                if let Action::Replace { .. } = engine.on_backspace(proc) {
                    replaces += 1;
                }
            }
            71..=80 => {
                let _ = engine.on_char(' ', proc);
            }
            81..=87 => {
                let _ = engine.on_char('\n', proc);
            }
            88..=93 => engine.on_window_change(),
            94..=97 => engine.on_navigation(),
            _ => {
                // Иногда сбрасываем конфиг, чтобы прогнать и выключенные ветки.
                engine.config.enabled = i % 7 != 0;
            }
        }
    }
    // Просто убеждаемся, что состояние осталось согласованным.
    let _ = (replaces, warns, engine.stats.typos_fixed, engine.stats.reverts);
}

#[test]
fn correct_public_api_edge_inputs_and_kinds() {
    let corr = main_corrector();
    let empty: HashSet<String> = HashSet::new();
    assert!(corr.correct("", &empty, true, true, 3).is_none());
    assert!(corr.correct("123", &empty, true, true, 3).is_none());
    assert!(corr.correct("😀😀", &empty, true, true, 3).is_none());

    let typo = corr.correct("првиет", &empty, true, true, 3).unwrap();
    assert_eq!(typo.corrected, "привет");
    assert_eq!(typo.kind, CorrectionKind::Typo);

    let layout = corr.correct("[jhjij", &empty, true, true, 3).unwrap();
    assert_eq!(layout.corrected, "хорошо");
    assert_eq!(layout.kind, CorrectionKind::Layout);

    let split = corr.correct("хотябы", &empty, true, true, 3).unwrap();
    assert_eq!(split.corrected, "хотя бы");
    assert_eq!(split.kind, CorrectionKind::Split);
}

#[test]
fn split_of_two_dictionary_words_via_engine() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "вцелом на расклдке ");
    assert_eq!(app.text, "в целом на раскладке ");
}

#[test]
fn fuzz_corrector_and_secret_detector_unicode_no_panic() {
    let corr = main_corrector();
    let empty: HashSet<String> = HashSet::new();
    let pool: Vec<char> = "абвгдеёжзийклмнопрстуфхцчшщъыьэюяabcXYZ019 .,:;-_/@\\[]{}!?😀🚀—…«»ёЁ"
        .chars()
        .collect();
    let mut state = 0xDEAD_BEEF_CAFE_BABEu64;
    for _ in 0..5000 {
        let len = (xorshift64(&mut state) as usize) % 32;
        let mut s = String::new();
        for _ in 0..len {
            let ch = pool[(xorshift64(&mut state) as usize) % pool.len()];
            s.push(ch);
        }
        let _ = corr.correct(&s, &empty, true, true, 3);
        let _ = corr.correct_with_context(&s, &empty, true, true, 3, Some(Lang::Ru));
        let _ = detect_secret(&s);
        let _ = detect_secrets(&s);
    }
}

// ─────────────────────────────────────────────────────────────
// 10. Версия 2: терминалы и редакторы, отказы, перенос настроек
// ─────────────────────────────────────────────────────────────

/// Стирает `n` символов, как человек: по одному.
fn erase(app: &mut VirtualApp, engine: &mut TypingEngine, n: usize) {
    for _ in 0..n {
        app.backspace(engine);
    }
}

#[test]
fn code_editor_fixes_russian_and_leaves_code_alone() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new(EDITOR.to_uppercase().leak());
    app.type_str(&mut engine, "првиет, скинь файл config.json и сделай git psuh teh wrold ");
    assert_eq!(app.text, "привет, скинь файл config.json и сделай git psuh teh wrold ");

    app.text.clear();
    engine.on_window_change();
    app.type_str(&mut engine, "let yt = foo(`o`, '.pth'); if (x) { return b; } ");
    assert_eq!(app.text, "let yt = foo(`o`, '.pth'); if (x) { return b; } ");
}

#[test]
fn code_editor_still_converts_forgotten_layout() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new(EDITOR);
    app.type_str(&mut engine, "ghbdtn, rfr ltkf ");
    assert_eq!(app.text, "привет, как дела ");
}

#[test]
fn lone_latin_word_with_enter_is_a_password_in_terminal_and_browser() {
    for (process, expected) in [(TERMINAL, "ghbdtn\n"), (BROWSER, "ghbdtn\n"), (CHAT, "привет\n")] {
        let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
        let mut app = VirtualApp::new(process);
        app.type_str(&mut engine, "ghbdtn\n");
        assert_eq!(app.text, expected, "{process}");
    }
}

#[test]
fn tab_completion_in_terminal_is_not_touched() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new(TERMINAL);
    app.type_str(&mut engine, "привет првиет\t");
    assert_eq!(app.text, "привет првиет\t");
}

#[test]
fn retyped_word_is_respected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "скинь првиет как ");
    assert_eq!(app.text, "скинь привет как ");
    // Заметил через слово, стёр и набрал своё заново.
    erase(&mut app, &mut engine, "привет как ".chars().count());
    app.type_str(&mut engine, "првиет ");
    assert_eq!(app.text, "скинь првиет ");
    assert_eq!(engine.stats.reverts, 1);
    assert_eq!(engine.config.revert_counts.get("првиет"), Some(&1));
}

#[test]
fn erasing_a_fix_and_typing_another_word_is_not_a_refusal() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "скинь првиет как ");
    erase(&mut app, &mut engine, "привет как ".chars().count());
    app.type_str(&mut engine, "хорошо првиет ");
    assert_eq!(app.text, "скинь хорошо привет ");
    assert_eq!(engine.stats.reverts, 0);
}

#[test]
fn word_retyped_after_a_click_is_respected() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет как ");
    // Щёлкнул по слову, стёр его и набрал заново.
    engine.on_navigation();
    app.text.clear();
    app.type_str(&mut engine, "првиет ");
    assert_eq!(app.text, "првиет ");

    // В новом сообщении та же опечатка снова исправляется.
    app.type_str(&mut engine, "\n");
    app.text.clear();
    engine.config.revert_counts.clear();
    app.type_str(&mut engine, "скинь првиет ");
    assert_eq!(app.text, "скинь привет ");
}

/// Учебный словарь, дополненный словами из проверяемых фраз.
fn corrector_with(ru: &str, en: &str) -> SmartCorrector {
    let mut corrector = main_corrector();
    ru.split_whitespace().for_each(|w| corrector.ru.add_word(w, 30_000));
    en.split_whitespace().for_each(|w| corrector.en.add_word(w, 30_000));
    corrector
}

#[test]
fn same_typo_after_a_click_is_just_another_typo() {
    let words = corrector_with("хорошая погода идём гулять парк до вечера", "");
    let mut engine = TypingEngine::new(words, AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    // Одна и та же опечатка в разных местах длинного текста — не отказ от исправления.
    for _ in 0..4 {
        app.text.clear();
        app.type_str(&mut engine, "сеглдня хорошая погода, и мы идём гулять в парк до вечера ");
        assert_eq!(app.text, "сегодня хорошая погода, и мы идём гулять в парк до вечера ");
        engine.on_navigation();
    }
    assert_eq!(engine.stats.reverts, 0);
    assert!(engine.config.revert_counts.is_empty());
}

#[test]
fn short_words_before_a_wrong_layout_word_are_converted_too() {
    for process in ["telegram.exe", "code.exe", "windowsterminal.exe"] {
        for (typed, wanted) in [
            ("cfv ghjdthm ", "сам проверь "),
            ("tot hfp ghjdthm ", "еще раз проверь "),
            ("yfv yflj ", "нам надо "),
            // Команды и слова с настоящей латиницей остаются.
            ("npm ghjdthm ", "npm проверь "),
            ("git push ghjdthm ", "git push проверь "),
        ] {
            let words = corrector_with("сам проверь еще раз нам надо", "npm");
            let mut engine = TypingEngine::new(words, AppConfig::default());
            let mut app = VirtualApp::new(process);
            app.type_str(&mut engine, typed);
            assert_eq!(app.text, wanted, "{process}");
        }
    }
}

#[test]
fn word_returned_by_hand_is_not_converted_with_its_neighbour() {
    let mut engine = TypingEngine::new(corrector_with("что делаешь", ""), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "xnj ");
    assert_eq!(app.text, "что ");
    app.backspace(&mut engine);
    assert_eq!(app.text, "xnj ");
    app.type_str(&mut engine, "ltkftim ");
    assert_eq!(app.text, "xnj делаешь ");
}

#[test]
fn web_code_is_not_a_wrong_layout() {
    for process in ["code.exe", "telegram.exe"] {
        for typed in [
            "the <kbd key ", "press <img src ", "clone <git url ", "= ...options.headers, ", "use ...this.defaults, ",
            "return this.defaults, ", "from process.platform; ", "<div class ", "see <table ",
        ] {
            let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
            let mut app = VirtualApp::new(process);
            app.type_str(&mut engine, typed);
            assert_eq!(app.text, typed, "{process}");
        }
    }
}

#[test]
fn hyphens_and_british_spelling_are_kept() {
    for typed in [
        "the non-ASCII text ", "open a sub-folder now ", "we re-parse it ", "a pre-release build ",
        "the optimisation works ", "my favourite colour ", "we travelled there ", "an organised catalogue ",
    ] {
        // «sub-folder» и «subfolder», «optimization» и «optimisation» — все верны.
        let words = corrector_with(
            "",
            "ascii nonascii text open now we parse reparse it release prerelease build folder subfolder works my \
             there an a optimization optimisation favorite favourite color colour traveled travelled organized \
             organised catalog catalogue",
        );
        let mut engine = TypingEngine::new(words, AppConfig::default());
        let mut app = VirtualApp::new("telegram.exe");
        app.type_str(&mut engine, typed);
        assert_eq!(app.text, typed);
    }
}

#[test]
fn refused_late_fix_counts_against_the_word_that_was_changed() {
    let mut ru = Lexicon::new(Lang::Ru, Params::default());
    for (w, f) in [("потому что", 400_000), ("потому", 500_000), ("что", 3_000_000), ("я", 1_000_000)] {
        ru.add_word(w, f);
    }
    let mut engine = TypingEngine::new(SmartCorrector::new(ru, Lexicon::new(Lang::En, Params::default())), AppConfig::default());
    engine.config.autocorrect = false;
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "потмоу ");
    engine.config.autocorrect = true;
    app.type_str(&mut engine, "что ");
    assert_eq!(app.text, "потому что ");
    app.backspace(&mut engine);
    assert_eq!(app.text, "потмоу что ");
    app.type_str(&mut engine, "я");
    assert_eq!(engine.config.revert_counts.get("потмоу"), Some(&1));
    assert!(!engine.config.revert_counts.contains_key("что"));
}

#[test]
fn text_before_a_click_is_never_erased() {
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "при");
    engine.on_navigation();
    // Движок видел только «вет»: склеивать или стирать «при» он не вправе.
    app.type_str(&mut engine, "вет ");
    assert_eq!(app.text, "привет ");
    // Backspace по невиданному тексту — просто Backspace.
    engine.on_navigation();
    erase(&mut app, &mut engine, 3);
    assert_eq!(app.text, "прив");
}

#[test]
fn old_config_is_migrated() {
    let (dir, path) = temp_config("migrate");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        &path,
        serde_json::json!({
            "enabled": true, "min_word_len": 3, "user_words": ["рилс"],
            "excluded_processes": [EDITOR.to_uppercase(), TERMINAL, PASSWORDS, "myapp.exe"],
            "revert_counts": { "баный": 1 }, "typo_stats": { "сеглдня -> сегодня": 4 },
        })
        .to_string(),
    )
    .unwrap();
    let cfg = load_config(&path);
    // Терминалы и редакторы переехали в «только русский текст», остальное на месте.
    assert_eq!(cfg.mode_of(Some(EDITOR)), AppMode::ProseOnly);
    assert_eq!(cfg.mode_of(Some(&TERMINAL.to_uppercase())), AppMode::ProseOnly);
    assert_eq!(cfg.mode_of(Some(PASSWORDS)), AppMode::Off);
    assert_eq!(cfg.mode_of(Some("MyApp.exe")), AppMode::Off);
    assert_eq!(cfg.mode_of(Some("telegram.exe")), AppMode::Full);
    assert!(cfg.user_words_set().contains("рилс"));
    assert_eq!(cfg.revert_counts.get("баный"), Some(&1));
    // Список набранных опечаток с диска исчез.
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("typo_stats") && !saved.contains("сеглдня"), "{saved}");
    // Второй раз переносить нечего: выбор человека не затирается.
    let mut cfg = cfg;
    cfg.set_mode(EDITOR, AppMode::Off);
    save_config(&cfg, &path).unwrap();
    assert_eq!(load_config(&path).mode_of(Some(EDITOR)), AppMode::Off);
    cleanup(&dir);
}

#[test]
fn broken_config_is_kept_aside() {
    let (dir, path) = temp_config("broken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&path, r#"{"user_words": ["такопи" "рилс"]}"#).unwrap();
    assert!(load_config(&path).user_words.is_empty());
    let copy = std::fs::read_to_string(path.with_extension("broken.json")).unwrap();
    assert!(copy.contains("такопи"));
    cleanup(&dir);
}

#[test]
fn app_mode_can_be_changed_any_number_of_times() {
    let mut cfg = AppConfig::default();
    for mode in [AppMode::Off, AppMode::ProseOnly, AppMode::Full, AppMode::Off, AppMode::Full] {
        cfg.set_mode("Telegram.exe", mode);
        assert_eq!(cfg.mode_of(Some("telegram.exe")), mode);
    }
    assert!(!cfg.excluded_set().contains("telegram.exe"));
}

#[test]
fn hidden_text_never_leaves_the_engine() {
    // На диск идёт только то, что человек вернул сам.
    let mut engine = TypingEngine::new(main_corrector(), AppConfig::default());
    let mut app = VirtualApp::new("telegram.exe");
    app.type_str(&mut engine, "првиет сеглдня ghbdtn ");
    assert!(!engine.config_dirty);
    let json = serde_json::to_string(&engine.config).unwrap();
    for word in ["првиет", "сеглдня", "ghbdtn", "привет"] {
        assert!(!json.contains(word), "{word}");
    }
}
