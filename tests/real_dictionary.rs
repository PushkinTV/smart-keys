//! Проверка на настоящих словарях `ru.skd` и `en.skd`. В репозитории их может не быть
//! (собираются из открытых источников) — тогда тесты пропускаются.

use smart_keys::config::AppConfig;
use smart_keys::corrector::SmartCorrector;
use smart_keys::engine::{Action, TypingEngine};
use std::path::PathBuf;

const CHAT: &str = "telegram.exe";
const EDITOR: &str = "code.exe";
const TERMINAL: &str = "windowsterminal.exe";

fn engine() -> Option<TypingEngine> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dictionaries");
    if !dir.join("ru.skd").exists() || !dir.join("en.skd").exists() {
        eprintln!("словарей нет, тест пропущен: см. README, раздел «Сборка»");
        return None;
    }
    Some(TypingEngine::new(SmartCorrector::load_default(&dir), AppConfig::default()))
}

fn typed(engine: &mut TypingEngine, process: &str, text: &str) -> String {
    engine.on_navigation();
    let mut screen = String::new();
    for ch in text.chars() {
        match engine.on_char(ch, Some(process)) {
            Action::Replace { backspaces, insert_text, .. } => {
                for _ in 0..backspaces {
                    screen.pop();
                }
                screen.push_str(&insert_text);
            }
            _ => screen.push(ch),
        }
    }
    screen
}

fn check(process: &str, cases: &[(&str, &str)]) {
    let Some(mut engine) = engine() else { return };
    let wrong: Vec<String> = cases
        .iter()
        .map(|(text, wanted)| (typed(&mut engine, process, text), wanted, text))
        .filter(|(got, wanted, _)| got != *wanted)
        .map(|(got, wanted, text)| format!("{text:?}: {got:?} вместо {wanted:?}"))
        .collect();
    assert!(wrong.is_empty(), "{process}:\n{}", wrong.join("\n"));
}

fn unchanged(process: &str, lines: &[&str]) {
    check(process, &lines.iter().map(|&l| (l, l)).collect::<Vec<_>>());
}

const TYPOS: &[(&str, &str)] = &[
    ("првиет, как дела ", "привет, как дела "),
    ("сеглдня хорошая погода ", "сегодня хорошая погода "),
    ("незнаю, потомучто не смотрел ", "не знаю, потому что не смотрел "),
    ("вообщем все понятно ", "в общем все понятно "),
    ("провреь ещё раз ", "проверь ещё раз "),
    ("исправь ошибку в програме ", "исправь ошибку в программе "),
    ("ghbdtn rfr ltkf ", "привет как дела "),
    ("tot hfp ghjdthm ", "еще раз проверь "),
];

#[test]
fn everyday_typos_are_fixed_everywhere() {
    for process in [CHAT, EDITOR, TERMINAL] {
        check(process, TYPOS);
    }
}

#[test]
fn chat_words_are_not_typos() {
    let words = "тк тд мб хз имхо кмк неа спс пжлст норм щас чё чета ваще кста короч акк впн впна снилс инн физру ргр \
                 курсач матстат общага рилс рилсы сторис вайбкодинг такопи дипсик клод гпт промпт промпты токены коммит \
                 запушь закоммить задеплоил релизнул дебажу фича баги апишка конфиг конфиге скрипте няша кринж рофл \
                 пиарят наггетс сандалях исправляется";
    let lines: Vec<String> = words.split_whitespace().map(|w| format!("мне нужно {w} потом ")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    unchanged(CHAT, &lines);
    unchanged(EDITOR, &lines);
}

#[test]
fn commands_and_code_are_not_touched_in_editors() {
    let lines = [
        "git comit -m fix && npm runn dev ",
        "cargo build --offline --release ",
        "ssh root@example.com -p 2222 ",
        "let nstart = hend.min(len); ",
        "const relpath = path.realtive(root, file) ",
        "for (const pchild of nodes) pcall(pchild) ",
        "import numpy as np\n",
        "def __init__(self, cfg): ",
        "SELECT usr_id FROM ordrs WHERE dt > now() ",
    ];
    unchanged(EDITOR, &lines);
    unchanged(TERMINAL, &lines);
}

#[test]
fn russian_text_with_terms_is_kept() {
    let lines = [
        "открой src/main.rs и запусти npm run dev, потом глянь логи ",
        "задеплой на vps через docker compose ",
        "в конфиге поставь timeout = 30 ",
        "это API или SDK? ",
        "Москвариум прислал письмо по аквариуму ",
    ];
    unchanged(CHAT, &lines);
    unchanged(EDITOR, &lines);
}
