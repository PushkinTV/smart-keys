use smart_keys::config::{load_config, save_config, AppConfig};
use smart_keys::corrector::SmartCorrector;
use smart_keys::lexicon::Lexicon;
use smart_keys::model::Params;
use smart_keys::engine::{Action, TypingEngine};
use smart_keys::keyboard_geo::{is_adjacent, preserve_case, switch_layout, Lang};
use smart_keys::secrets_guard::{detect_secret, luhn_check};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Виртуальное текстовое поле приложения (эмулирует реальное окно Windows).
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

fn mini_corrector() -> SmartCorrector {
    let mut ru = Lexicon::new(Lang::Ru, Params::default());
    for &(w, f) in &[
        ("привет", 50000),
        ("сегодня", 40000),
        ("хорошо", 45000),
        ("жизнь", 30000),
        ("люблю", 35000),
        ("нормально", 25000),
        ("программа", 20000),
        ("клавиатура", 15000),
        ("тест", 18000),
        ("работает", 22000),
        ("спасибо", 30000),
        ("ёлка", 5000),
        ("елка", 5000),
        ("дела", 40000),
        ("поехали", 12000),
    ] {
        ru.add_word(w, f);
    }
    let mut en = Lexicon::new(Lang::En, Params::default());
    for &(w, f) in &[
        ("the", 900000),
        ("hello", 80000),
        ("world", 70000),
        ("python", 40000),
        ("rust", 35000),
        ("keyboard", 25000),
        ("windows", 50000),
        ("test", 60000),
    ] {
        en.add_word(w, f);
    }
    SmartCorrector::new(ru, en)
}

#[test]
fn test_keyboard_geometry_and_layout() {
    assert!(is_adjacent('о', 'л', Lang::Ru));
    assert!(is_adjacent('ф', 'ы', Lang::Ru));
    assert!(!is_adjacent('й', 'ю', Lang::Ru));
    assert!(is_adjacent('a', 's', Lang::En));
    assert!(!is_adjacent('q', 'm', Lang::En));

    assert_eq!(switch_layout("ghbdtn", Lang::Ru), "привет");
    assert_eq!(switch_layout("Ghbdtn", Lang::Ru), "Привет");
    assert_eq!(switch_layout("[jhjij", Lang::Ru), "хорошо");
    assert_eq!(switch_layout(";bpym", Lang::Ru), "жизнь");
    assert_eq!(switch_layout("k.,k.", Lang::Ru), "люблю");
    assert_eq!(switch_layout("{jhjij", Lang::Ru), "Хорошо");
    assert_eq!(switch_layout("руддщ", Lang::En), "hello");

    assert_eq!(preserve_case("Првиет", "привет"), "Привет");
    assert_eq!(preserve_case("ПРВИЕТ", "привет"), "ПРИВЕТ");
    assert_eq!(preserve_case("првиет", "привет"), "привет");
}

#[test]
fn test_secrets_detection_and_luhn() {
    assert!(luhn_check("4532015112830366"));
    assert!(!luhn_check("4532015112830367"));
    assert!(!luhn_check("12345"));

    assert_eq!(
        detect_secret("my key sk-ant-api03-1234567890abcdefghijklmno"),
        Some("Anthropic API key")
    );
    assert_eq!(
        detect_secret("token sk-proj-1234567890abcdefghijklmnop"),
        Some("OpenAI / DeepSeek API key")
    );
    assert_eq!(
        detect_secret("ds sk-1234567890abcdefghijklmnop"),
        Some("OpenAI / DeepSeek API key")
    );
    assert_eq!(
        detect_secret("g AIzaSyA1234567890abcdefghijklmnopqrstuv"),
        Some("Google API key")
    );
    assert_eq!(
        detect_secret("gh ghp_1234567890abcdefghijklmnopqrstuvwxyz"),
        Some("GitHub token")
    );
    assert_eq!(
        detect_secret("tg 123456789:ABCdefGHIjklMNOpqrsTUVwxyz012345678"),
        Some("Telegram Bot token")
    );
    assert_eq!(
        detect_secret("aws AKIAIOSFODNN7EXAMPLE"),
        Some("AWS Access Key")
    );
    assert_eq!(
        detect_secret("-----BEGIN OPENSSH PRIVATE KEY-----"),
        Some("Private Key header")
    );
    assert_eq!(
        detect_secret("card 4532 0151 1283 0366 ok"),
        Some("Bank card number")
    );
    assert_eq!(
        detect_secret("card 4532-0151-1283-0366 ok"),
        Some("Bank card number")
    );
    assert_eq!(detect_secret("обычный текст без ключей 123456"), None);
    assert_eq!(detect_secret("bad card 4532 0151 1283 0367"), None);
}

#[test]
fn test_multi_app_realistic_typing_simulation() {
    let mut engine = TypingEngine::new(mini_corrector(), AppConfig::default());

    let mut tg = VirtualApp::new("telegram.exe");
    let mut obsidian = VirtualApp::new("obsidian.exe");
    let mut cmd = VirtualApp::new("cmd.exe");
    let mut vscode = VirtualApp::new("code.exe");
    let mut keepass = VirtualApp::new("keepassxc.exe");

    // 1. Печатаем в Telegram: опечатки, знаки, раскладка
    tg.type_str(&mut engine, "Првиет, сеглдня [jhjij! ");
    assert_eq!(tg.text, "Привет, сегодня хорошо! ");

    tg.type_str(&mut engine, "ghbdtn ;bpym k.,k. ");
    assert_eq!(tg.text, "Привет, сегодня хорошо! привет жизнь люблю ");

    tg.type_str(&mut engine, "приввет ");
    assert_eq!(tg.text, "Привет, сегодня хорошо! привет жизнь люблю привет ");
    assert_eq!(engine.stats.typos_fixed, 3);
    assert_eq!(engine.stats.layouts_fixed, 4);

    // 2. В терминале и редакторе правится только русский текст, английский — нет.
    engine.on_window_change();
    cmd.type_str(&mut engine, "првиет ghbdtn teh ");
    assert_eq!(cmd.text, "привет привет teh ");
    engine.on_window_change();
    vscode.type_str(&mut engine, "teh првиет ");
    assert_eq!(vscode.text, "teh привет ");

    // 3. Менеджер паролей выключен полностью: ни правок, ни предупреждений.
    engine.on_window_change();
    keepass.type_str(&mut engine, "првиет ghbdtn 4532015112830366 ");
    assert_eq!(keepass.text, "првиет ghbdtn 4532015112830366 ");
    assert!(keepass.warnings.is_empty());

    // 4. Переключаемся в Obsidian: недописанное слово не переносится из другого окна
    engine.on_window_change();
    obsidian.type_str(&mut engine, "Прв");
    engine.on_window_change();
    obsidian.type_str(&mut engine, "иет ");
    assert_eq!(obsidian.text, "Првиет ");

    // 5. Английские слова и аббревиатуры
    obsidian.text.clear();
    obsidian.type_str(&mut engine, "teh helo API МЭИ руддщ ");
    assert_eq!(obsidian.text, "the hello API МЭИ hello ");

    // 6. Откат по Backspace + автодобавление в белый список после 2 откатов
    obsidian.text.clear();
    obsidian.type_str(&mut engine, "првиет ");
    assert_eq!(obsidian.text, "привет ");
    obsidian.backspace(&mut engine);
    assert_eq!(obsidian.text, "првиет ");
    assert_eq!(engine.stats.reverts, 1);
    assert!(!engine.config.user_words_set().contains("првиет"));

    obsidian.type_str(&mut engine, "првиет ");
    assert_eq!(obsidian.text, "првиет привет ");
    obsidian.backspace(&mut engine);
    assert_eq!(obsidian.text, "првиет првиет ");

    // Третий раз — уже в белом списке, не трогает!
    obsidian.type_str(&mut engine, "првиет ");
    assert_eq!(obsidian.text, "првиет првиет првиет ");
    assert!(engine.config.user_words_set().contains("првиет"));
    assert_eq!(engine.stats.auto_whitelisted, 1);

    // 7. Предупреждение о секрете в Telegram (один раз на строку, без спама)
    engine.on_window_change();
    tg.warnings.clear();
    tg.type_str(&mut engine, "вот ключ sk-ant-api03-1234567890abcdefghijklmno и ещё текст");
    assert_eq!(tg.warnings.len(), 1);
    assert_eq!(tg.warnings[0], "Anthropic API key");

    // Новая строка сбрасывает флаг спама
    tg.type_str(&mut engine, "\nAIzaSyA1234567890abcdefghijklmnopqrstuv");
    assert_eq!(tg.warnings.len(), 2);
    assert_eq!(tg.warnings[1], "Google API key");

    // 8. Пауза
    engine.config.enabled = false;
    obsidian.text.clear();
    obsidian.type_str(&mut engine, "сеглдня ghbdtn ");
    assert_eq!(obsidian.text, "сеглдня ghbdtn ");
}

#[test]
fn test_config_persistence_and_corrupt_recovery() {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("smart_keys_test_{ts}"));
    let path = dir.join("config.json");

    let mut cfg = load_config(&path);
    assert!(path.exists());
    assert!(cfg.enabled);
    assert!(!cfg.record_revert("Гиперпараметр"));
    assert!(cfg.record_revert("Гиперпараметр"));
    save_config(&cfg, &path).unwrap();

    let loaded = load_config(&path);
    assert!(loaded.user_words_set().contains("гиперпараметр"));

    // Битый JSON -> безопасный откат к дефолту
    std::fs::write(&path, "{ not valid json !!!").unwrap();
    let recovered = load_config(&path);
    assert!(recovered.enabled);
    assert!(recovered.auto_pause_fullscreen);
    assert!(recovered.user_words.is_empty());

    // Обратная совместимость: старый JSON без auto_pause_fullscreen
    std::fs::write(&path, r#"{"enabled": true}"#).unwrap();
    let legacy = load_config(&path);
    assert!(legacy.auto_pause_fullscreen);
    let excl = legacy.excluded_set();
    assert!(excl.contains("cs2.exe"));
    assert!(excl.contains("dota2.exe"));
    assert!(excl.contains("acad.exe"));
    assert!(excl.contains("blender.exe"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_real_dictionaries_benchmark_and_accuracy() {
    let dict_dir = Path::new("dictionaries");
    if !dict_dir.join("ru.skd").exists() || !dict_dir.join("en.skd").exists() {
        eprintln!("словари не собраны, проверка пропущена");
        return;
    }
    let t0 = Instant::now();
    let corr = SmartCorrector::load_default(dict_dir);
    let load_ms = t0.elapsed().as_millis();
    assert!(corr.ru.len() >= 45_000);
    assert!(corr.en.len() >= 45_000);
    println!("Loaded RU={} EN={} in {} ms", corr.ru.len(), corr.en.len(), load_ms);

    let empty = std::collections::HashSet::new();
    let cases = [
        ("првиет", Some("привет")),
        ("сеглдня", Some("сегодня")),
        ("приввет", Some("привет")),
        ("ghbdtn", Some("привет")),
        ("Ghbdtn", Some("Привет")),
        ("[jhjij", Some("хорошо")),
        (";bpym", Some("жизнь")),
        ("k.,k.", Some("люблю")),
        ("teh", Some("the")),
        ("API", None),
        ("МЭИ", None),
        ("нормально", None),
    ];
    let ts = Instant::now();
    for (inp, expected) in cases {
        let got = corr.correct(inp, &empty, true, true, 3);
        let got_s = got.as_ref().map(|c| c.corrected.as_str());
        assert_eq!(got_s, expected, "mismatch for input '{inp}'");
    }
    let elapsed_us = ts.elapsed().as_micros();
    println!("{} lookups in {} us (avg {} us)", cases.len(), elapsed_us, elapsed_us / cases.len() as u128);

    // Проверка контекстных фич (короткая раскладка 1-2 буквы, разделение, склейка, ru_extra)
    let mut engine = TypingEngine::new(corr, AppConfig::default());
    let mut tg = VirtualApp::new("telegram.exe");
    tg.type_str(&mut engine, "Привет как дела e меня хорошо ");
    assert_eq!(tg.text, "Привет как дела у меня хорошо ");

    tg.text.clear();
    tg.type_str(&mut engine, "я yt знаю ");
    assert_eq!(tg.text, "я не знаю ");

    tg.text.clear();
    tg.type_str(&mut engine, "иду в it ok ");
    assert_eq!(tg.text, "иду в it ok ");

    tg.text.clear();
    tg.type_str(&mut engine, "хотябы вцелом на расклдке ");
    assert_eq!(tg.text, "хотя бы в целом на раскладке ");

    tg.text.clear();
    tg.type_str(&mut engine, "пару слово сочетаний ");
    assert_eq!(tg.text, "пару словосочетаний ");
}
