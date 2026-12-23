//! Разговор с окном настроек.
//!
//! Окно — отдельная программа `smart_keys_settings`: пока оно закрыто, памяти не
//! занимает, а если вдруг упадёт, печатать это не помешает. Общаются они строками JSON:
//! окно присылает команды ([`Command`]), в ответ получает состояние целиком ([`state`]).
//! Настройки хранит и записывает только сама программа.

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

use crate::config::{AppConfig, AppMode, Boldness};
use crate::engine::TypingEngine;
use crate::known_apps::KNOWN;

/// Больше за один раз из буфера обмена не берём.
const MAX_WORDS_AT_ONCE: usize = 500;
const MAX_WORD_LETTERS: usize = 40;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Окно открылось и ждёт данных.
    Hello,
    /// Включить или выключить совсем.
    Enable { on: bool },
    /// Замолчать на столько минут.
    Pause { minutes: u32 },
    Flag { name: Flag, on: bool },
    Boldness { value: Boldness },
    MinWordLen { value: usize },
    WhitelistAfter { value: u32 },
    Hotkey { text: String },
    Autostart { on: bool },
    Mode { app: String, mode: AppMode },
    /// Вернуть всем программам режимы по умолчанию.
    ResetApps,
    /// Личные слова: можно сразу несколько, через пробел, запятую или с новой строки.
    AddWords { text: String },
    RemoveWord { word: String },
    /// Больше не исправлять это слово.
    ProtectWord { word: String },
    ClearRecent,
    /// Открыто поле «Попробуйте». `empty` — в нём ещё ничего нет.
    Try { on: bool, #[serde(default)] empty: bool },
    /// Попросить у системы доступ, которого не хватает (см. [`Extras::needs`]).
    GrantAccess,
    /// Настройки по умолчанию; личные слова остаются.
    Reset,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    Autocorrect,
    LayoutSwitch,
    SwitchSystemLayout,
    SecretGuard,
    SoundOnSecret,
    AutoPauseFullscreen,
}

/// Что после команды осталось сделать оболочке.
#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    /// Записать настройки на диск.
    pub save: bool,
    /// Программа включилась, выключилась или встала на паузу. Внутри — когда кончится
    /// пауза, если она на время.
    pub switched: Option<Option<Duration>>,
    /// Поменялась горячая клавиша.
    pub hotkey: bool,
    pub autostart: Option<bool>,
    pub grant_access: bool,
    pub quit: bool,
}

/// То, о чём знает только оболочка.
#[derive(Debug, Default, Clone)]
pub struct Extras {
    /// Удалось ли занять горячую клавишу.
    pub hotkey_ok: bool,
    pub pause_left: Option<Duration>,
    /// `None` — программа не умеет запускаться сама в этой системе.
    pub autostart: Option<bool>,
    pub last_app: Option<String>,
    pub config: PathBuf,
    /// Чего не хватает, чтобы программа работала: `accessibility` — разрешения в macOS,
    /// `input` — доступа к клавиатуре в Linux, `gnome_extension` — расширения GNOME.
    /// `taken` — клавиатуру забрала другая программа, `desktop` — такой рабочий стол мы не знаем,
    /// `layer` — Hyprland не говорит, окну или панели достаются нажатия.
    pub needs: Option<&'static str>,
    /// Настройки, которых в этой системе нет.
    pub unsupported: &'static [Flag],
}

fn flag(config: &mut AppConfig, name: Flag) -> &mut bool {
    match name {
        Flag::Autocorrect => &mut config.autocorrect,
        Flag::LayoutSwitch => &mut config.layout_switch,
        Flag::SwitchSystemLayout => &mut config.switch_system_layout,
        Flag::SecretGuard => &mut config.secret_guard,
        Flag::SoundOnSecret => &mut config.sound_on_secret,
        Flag::AutoPauseFullscreen => &mut config.auto_pause_fullscreen,
    }
}

/// Слова из того, что вставили в поле: без знаков вокруг и без мусора.
fn words_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| w.chars().any(char::is_alphabetic) && w.chars().count() <= MAX_WORD_LETTERS)
        .take(MAX_WORDS_AT_ONCE)
        .collect()
}

/// Выполняет команду над движком и говорит, что осталось сделать снаружи.
pub fn apply(command: Command, engine: &mut TypingEngine) -> Effects {
    let mut out = Effects { save: true, ..Effects::default() };
    let config = &mut engine.config;
    match command {
        Command::Hello => out.save = false,
        Command::Enable { on } => {
            config.enabled = on;
            engine.paused = false;
            out.switched = Some(None);
        }
        Command::Pause { minutes } => {
            engine.paused = true;
            out.save = !config.enabled;
            config.enabled = true;
            out.switched = Some(Some(Duration::from_secs(60 * u64::from(minutes.clamp(1, 24 * 60)))));
        }
        Command::Flag { name, on } => *flag(config, name) = on,
        Command::Boldness { value } => config.boldness = value,
        Command::MinWordLen { value } => config.min_word_len = value.clamp(1, 10),
        Command::WhitelistAfter { value } => config.auto_whitelist_after = value.clamp(1, 10),
        Command::Hotkey { text } => {
            config.pause_hotkey = text.trim().to_string();
            out.hotkey = true;
        }
        Command::Autostart { on } => {
            out.save = false;
            out.autostart = Some(on);
        }
        Command::Mode { app, mode } => {
            let app = app.trim();
            out.save = !app.is_empty();
            if !app.is_empty() {
                config.set_mode(app, mode);
            }
        }
        Command::ResetApps => {
            let fresh = AppConfig::default();
            config.excluded_processes = fresh.excluded_processes;
            config.prose_only_processes = fresh.prose_only_processes;
        }
        Command::AddWords { text } => words_in(&text).iter().for_each(|w| config.add_word(w)),
        Command::RemoveWord { word } => config.remove_word(&word),
        Command::ProtectWord { word } => config.protect_word(&word),
        Command::ClearRecent => {
            engine.recent.clear();
            out.save = false;
        }
        Command::Try { on, empty } => {
            engine.trying = on;
            engine.forget();
            if empty {
                engine.start_line();
            }
            out.save = false;
        }
        Command::GrantAccess => {
            out.save = false;
            out.grant_access = true;
        }
        Command::Reset => {
            *config = AppConfig {
                user_words: std::mem::take(&mut config.user_words),
                revert_counts: std::mem::take(&mut config.revert_counts),
                ..AppConfig::default()
            };
            engine.paused = false;
            out.switched = Some(None);
            out.hotkey = true;
        }
        Command::Quit => {
            out.save = false;
            out.quit = true;
        }
    }
    if out != Effects::default() {
        engine.refresh();
        // Окно настроек — другое окно: набранное до него больше ни при чём.
        engine.on_window_change();
    }
    out
}

/// Всё, что показывает окно, одной строкой.
pub fn state(engine: &TypingEngine, extras: &Extras) -> String {
    let c = &engine.config;
    let apps: Vec<_> = c
        .excluded_processes
        .iter()
        .map(|a| (a, AppMode::Off))
        .chain(c.prose_only_processes.iter().map(|a| (a, AppMode::ProseOnly)))
        .map(|(id, mode)| json!({ "id": id.trim().to_lowercase(), "mode": mode }))
        .collect();
    let known: Vec<_> = KNOWN
        .iter()
        .map(|k| json!({ "id": k.id, "name": k.name, "kind": k.kind, "mode": k.kind.default_mode() }))
        .collect();
    let mut words: Vec<_> = c
        .user_words_set()
        .into_iter()
        .map(|w| (c.revert_counts.contains_key(&w), w))
        .collect();
    words.sort_by(|a, b| a.1.cmp(&b.1));
    let mut returned: Vec<_> = c
        .revert_counts
        .iter()
        .filter(|(w, _)| !words.iter().any(|(_, own)| own == *w))
        .collect();
    returned.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let recent: Vec<_> = engine
        .recent
        .iter()
        .map(|r| {
            let (typed, fixed) = without_marks(&r.typed, &r.fixed);
            json!({
                "typed": typed, "fixed": fixed, "word": r.word, "app": r.app,
                "kind": format!("{:?}", r.kind).to_lowercase(),
                "ago": r.at.elapsed().as_secs(), "undone": r.undone,
                "kept": c.user_words_set().contains(&r.word),
            })
        })
        .collect();
    json!({
        "type": "state",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "on": engine.is_on(),
        "enabled": c.enabled,
        "pause_left": extras.pause_left.map(|d| d.as_secs()),
        "ready": engine.corrector.is_ready(),
        "needs": extras.needs,
        "unsupported": extras.unsupported,
        "flags": {
            "autocorrect": c.autocorrect,
            "layout_switch": c.layout_switch,
            "switch_system_layout": c.switch_system_layout,
            "secret_guard": c.secret_guard,
            "sound_on_secret": c.sound_on_secret,
            "auto_pause_fullscreen": c.auto_pause_fullscreen,
        },
        "boldness": c.boldness,
        "min_word_len": c.min_word_len,
        "auto_whitelist_after": c.auto_whitelist_after,
        "hotkey": c.pause_hotkey,
        "hotkey_ok": extras.hotkey_ok,
        "autostart": extras.autostart,
        "last_app": extras.last_app,
        "config": extras.config,
        "apps": apps,
        "known": known,
        "words": words.iter().map(|(back, w)| json!({ "word": w, "own": !back })).collect::<Vec<_>>(),
        "returned": returned.iter().map(|(w, n)| json!({ "word": w, "count": n })).collect::<Vec<_>>(),
        "recent": recent,
        "stats": {
            "typos": engine.stats.typos_fixed,
            "layouts": engine.stats.layouts_fixed,
            "reverts": engine.stats.reverts,
        },
    })
    .to_string()
}

/// Знаки по краям, которых исправление не касалось, на экране лишние: «првиет,» → «првиет».
/// А вот «,eltn» остаётся целиком: там запятая — это буква «б».
fn without_marks<'a>(mut typed: &'a str, mut fixed: &'a str) -> (&'a str, &'a str) {
    let mark = |a: Option<char>, b: Option<char>| a.filter(|c| a == b && !c.is_alphanumeric());
    while let Some(c) = mark(typed.chars().next_back(), fixed.chars().next_back()) {
        (typed, fixed) = (typed.strip_suffix(c).unwrap_or(typed), fixed.strip_suffix(c).unwrap_or(fixed));
    }
    while let Some(c) = mark(typed.chars().next(), fixed.chars().next()) {
        (typed, fixed) = (typed.strip_prefix(c).unwrap_or(typed), fixed.strip_prefix(c).unwrap_or(fixed));
    }
    (typed, fixed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corrector::SmartCorrector;
    use crate::engine::{Action, SETTINGS_WINDOW};
    use crate::keyboard_geo::Lang;
    use crate::lexicon::Lexicon;
    use crate::model::Params;

    fn engine() -> TypingEngine {
        let mut ru = Lexicon::new(Lang::Ru, Params::default());
        for w in ["привет", "сегодня", "погода", "хорошая", "проверь"] {
            ru.add_word(w, 1000);
        }
        let en = Lexicon::new(Lang::En, Params::default());
        TypingEngine::new(SmartCorrector::new(ru, en), AppConfig::default())
    }

    fn typed(engine: &mut TypingEngine, text: &str, app: &str) -> bool {
        text.chars().any(|c| matches!(engine.on_char(c, Some(app)), Action::Replace { .. }))
    }

    fn run(engine: &mut TypingEngine, json: &str) -> Effects {
        apply(serde_json::from_str(json).expect(json), engine)
    }

    fn see(engine: &TypingEngine) -> serde_json::Value {
        serde_json::from_str(&state(engine, &Extras::default())).unwrap()
    }

    #[test]
    fn switches_reach_the_engine() {
        let mut e = engine();
        assert!(typed(&mut e, "првиет ", "notepad.exe"));
        assert_eq!(run(&mut e, r#"{"cmd":"enable","on":false}"#).switched, Some(None));
        assert!(!typed(&mut e, "првиет ", "notepad.exe"));
        run(&mut e, r#"{"cmd":"enable","on":true}"#);
        run(&mut e, r#"{"cmd":"flag","name":"autocorrect","on":false}"#);
        assert!(!typed(&mut e, "првиет ", "notepad.exe"));
        run(&mut e, r#"{"cmd":"flag","name":"autocorrect","on":true}"#);
        assert!(typed(&mut e, "првиет ", "notepad.exe"));
    }

    #[test]
    fn pause_is_not_written_to_the_config() {
        let mut e = engine();
        let out = run(&mut e, r#"{"cmd":"pause","minutes":30}"#);
        assert_eq!(out.switched, Some(Some(Duration::from_secs(1800))));
        assert!(!out.save && e.config.enabled && !e.is_on());
        assert!(!typed(&mut e, "првиет ", "notepad.exe"));
        run(&mut e, r#"{"cmd":"enable","on":true}"#);
        assert!(e.is_on());
    }

    #[test]
    fn app_modes_are_changed_and_reset() {
        let mut e = engine();
        run(&mut e, r#"{"cmd":"mode","app":"Notepad.exe","mode":"off"}"#);
        assert!(!typed(&mut e, "првиет ", "notepad.exe"));
        assert!(see(&e)["apps"].as_array().unwrap().iter().any(|a| a["id"] == "notepad.exe" && a["mode"] == "off"));
        run(&mut e, r#"{"cmd":"mode","app":"notepad.exe","mode":"full"}"#);
        assert!(typed(&mut e, "првиет ", "notepad.exe"));
        run(&mut e, r#"{"cmd":"mode","app":"notepad.exe","mode":"off"}"#);
        run(&mut e, r#"{"cmd":"reset_apps"}"#);
        assert!(typed(&mut e, "првиет ", "notepad.exe"));
        assert!(!run(&mut e, r#"{"cmd":"mode","app":"  ","mode":"off"}"#).save);
    }

    #[test]
    fn words_are_added_forgotten_and_protected() {
        let mut e = engine();
        run(&mut e, r#"{"cmd":"add_words","text":"Рилс, такопи;\n «вайбкодинг» 123 --"}"#);
        assert_eq!(e.config.user_words, ["рилс", "такопи", "вайбкодинг"]);
        assert!(typed(&mut e, "вайбкоднг ", "notepad.exe"), "личное слово предлагается вместо опечатки");
        run(&mut e, r#"{"cmd":"remove_word","word":"вайбкодинг"}"#);
        e.on_navigation();
        assert!(!typed(&mut e, "вайбкоднг ", "notepad.exe"), "удалённое слово больше не предлагается");

        run(&mut e, r#"{"cmd":"protect_word","word":"првиет"}"#);
        assert!(!typed(&mut e, "првиет ", "notepad.exe"), "слово больше не исправляется");
        typed(&mut e, "првие ", "notepad.exe");
        assert!(e.recent.iter().all(|r| r.fixed != "првиет"), "и как исправление не предлагается");
        let words = see(&e)["words"].clone();
        assert!(words.as_array().unwrap().iter().any(|w| w["word"] == "првиет" && w["own"] == false));
        run(&mut e, r#"{"cmd":"remove_word","word":"првиет"}"#);
        assert!(typed(&mut e, "првиет ", "notepad.exe"));
    }

    #[test]
    fn recent_fixes_are_shown_until_cleared() {
        let mut e = engine();
        typed(&mut e, "Првиет ", "notepad.exe");
        let recent = see(&e)["recent"].clone();
        assert_eq!((&recent[0]["typed"], &recent[0]["fixed"]), (&json!("Првиет"), &json!("Привет")));
        assert_eq!((&recent[0]["word"], &recent[0]["undone"]), (&json!("првиет"), &json!(false)));
        e.on_backspace(Some("notepad.exe"));
        assert_eq!(see(&e)["recent"][0]["undone"], json!(true));
        run(&mut e, r#"{"cmd":"clear_recent"}"#);
        assert_eq!(see(&e)["recent"], json!([]));
        for _ in 0..100 {
            typed(&mut e, "сеглдня ", "notepad.exe");
        }
        assert_eq!(e.recent.len(), 30);
    }

    #[test]
    fn untouched_marks_are_not_shown() {
        assert_eq!(without_marks("(првиет),", "(привет),"), ("првиет", "привет"));
        assert_eq!(without_marks("ghbdtn!", "привет!"), ("ghbdtn", "привет"));
        assert_eq!(without_marks(",eltn", "будет"), (",eltn", "будет"));
        assert_eq!(without_marks("чтото", "что-то"), ("чтото", "что-то"));
        assert_eq!(without_marks("...", "..."), ("", ""));
    }

    #[test]
    fn settings_window_is_left_alone_except_the_try_field() {
        let mut e = engine();
        assert!(!typed(&mut e, "првиет ", SETTINGS_WINDOW), "в поле для личных слов не вмешиваемся");
        run(&mut e, r#"{"cmd":"try","on":true}"#);
        assert!(typed(&mut e, "првиет ", SETTINGS_WINDOW));
    }

    #[test]
    fn reset_keeps_personal_words() {
        let mut e = engine();
        run(&mut e, r#"{"cmd":"add_words","text":"рилс"}"#);
        run(&mut e, r#"{"cmd":"boldness","value":"bold"}"#);
        run(&mut e, r#"{"cmd":"min_word_len","value":99}"#);
        assert_eq!((e.config.min_word_len, e.config.boldness), (10, Boldness::Bold));
        run(&mut e, r#"{"cmd":"reset"}"#);
        assert_eq!((e.config.min_word_len, e.config.boldness), (3, Boldness::Normal));
        assert_eq!(e.config.user_words, ["рилс"]);
    }

    #[test]
    fn boldness_moves_the_threshold() {
        let mut e = engine();
        let normal = e.corrector.params.threshold;
        run(&mut e, r#"{"cmd":"boldness","value":"careful"}"#);
        assert!(e.corrector.params.threshold > normal);
        run(&mut e, r#"{"cmd":"boldness","value":"bold"}"#);
        assert!(e.corrector.params.threshold < normal);
        run(&mut e, r#"{"cmd":"boldness","value":"normal"}"#);
        assert_eq!(e.corrector.params.threshold, normal);
    }

    #[test]
    fn unknown_commands_are_refused() {
        assert!(serde_json::from_str::<Command>(r#"{"cmd":"format_disk"}"#).is_err());
        assert!(serde_json::from_str::<Command>(r#"{"cmd":"flag","name":"nope","on":true}"#).is_err());
    }
}
