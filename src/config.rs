//! Настройки. Хранятся рядом с программой в `config.json`; сам набранный текст туда
//! не попадает — только слова, которые человек вернул после исправления.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::known_apps::{self, Kind};

/// Номер формата. Меняется, когда старые настройки надо перенести в новые поля.
pub const CONFIG_VERSION: u32 = 2;

pub const DEFAULT_PAUSE_HOTKEY: &str = "Ctrl+Alt+P";

/// Что делать в конкретной программе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppMode {
    /// Исправлять всё.
    Full,
    /// Только русский текст.
    ProseOnly,
    /// Ничего.
    Off,
}

/// Насколько уверенной должна быть замена. На 119 тысячах слов, которых не было при
/// настройке, осторожная портит 1,5 верных слова на тысячу и исправляет 48 % опечаток,
/// обычная — 2,2 и 60 %, смелая — 3,7 и 65 %.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Boldness {
    Careful,
    #[default]
    Normal,
    Bold,
}

impl Boldness {
    /// Прибавка к порогу решения, в тех же единицах, что и [`crate::model::Params`].
    pub fn threshold_shift(self) -> f32 {
        match self {
            Boldness::Careful => 2.4,
            Boldness::Normal => 0.0,
            Boldness::Bold => -1.4,
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_whitelist_after() -> u32 {
    2
}
fn default_min_len() -> usize {
    3
}
fn default_hotkey() -> String {
    DEFAULT_PAUSE_HOTKEY.to_string()
}
fn default_excluded() -> Vec<String> {
    known_apps::ids_with_mode(AppMode::Off)
}
fn default_prose_only() -> Vec<String> {
    known_apps::ids_with_mode(AppMode::ProseOnly)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub version: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub autocorrect: bool,
    #[serde(default = "default_true")]
    pub layout_switch: bool,
    /// После «ghbdtn» → «привет» переключать и раскладку самого окна.
    #[serde(default = "default_true")]
    pub switch_system_layout: bool,
    #[serde(default = "default_true")]
    pub secret_guard: bool,
    #[serde(default = "default_true")]
    pub sound_on_secret: bool,
    #[serde(default = "default_true")]
    pub auto_pause_fullscreen: bool,
    /// Пауза с клавиатуры; пустая строка — без горячей клавиши.
    #[serde(default = "default_hotkey")]
    pub pause_hotkey: String,
    #[serde(default = "default_whitelist_after")]
    pub auto_whitelist_after: u32,
    #[serde(default = "default_min_len")]
    pub min_word_len: usize,
    #[serde(default)]
    pub boldness: Boldness,
    #[serde(default = "default_excluded")]
    pub excluded_processes: Vec<String>,
    #[serde(default = "default_prose_only")]
    pub prose_only_processes: Vec<String>,
    #[serde(default)]
    pub user_words: Vec<String>,
    #[serde(default)]
    pub revert_counts: HashMap<String, u32>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            enabled: true,
            autocorrect: true,
            layout_switch: true,
            switch_system_layout: true,
            secret_guard: true,
            sound_on_secret: true,
            auto_pause_fullscreen: true,
            pause_hotkey: default_hotkey(),
            auto_whitelist_after: 2,
            min_word_len: 3,
            boldness: Boldness::Normal,
            excluded_processes: default_excluded(),
            prose_only_processes: default_prose_only(),
            user_words: Vec::new(),
            revert_counts: HashMap::new(),
        }
    }
}

fn listed(list: &[String], process: &str) -> bool {
    list.iter().any(|e| e.trim().eq_ignore_ascii_case(process) || e.trim().to_lowercase() == process.to_lowercase())
}

impl AppConfig {
    pub fn mode_of(&self, process: Option<&str>) -> AppMode {
        match process {
            Some(p) if listed(&self.excluded_processes, p) => AppMode::Off,
            Some(p) if listed(&self.prose_only_processes, p) => AppMode::ProseOnly,
            _ => AppMode::Full,
        }
    }

    pub fn set_mode(&mut self, process: &str, mode: AppMode) {
        let same = |e: &String| e.trim().to_lowercase() == process.to_lowercase();
        self.excluded_processes.retain(|e| !same(e));
        self.prose_only_processes.retain(|e| !same(e));
        match mode {
            AppMode::Off => self.excluded_processes.push(process.to_lowercase()),
            AppMode::ProseOnly => self.prose_only_processes.push(process.to_lowercase()),
            AppMode::Full => {}
        }
    }

    pub fn is_browser(&self, process: Option<&str>) -> bool {
        process
            .and_then(|p| known_apps::find(&p.to_lowercase()))
            .is_some_and(|k| k.kind == Kind::Browser)
    }

    /// Программы, где пишут текст и на весь экран: игровая пауза к ним не относится.
    pub fn is_text_app(&self, process: Option<&str>) -> bool {
        self.is_browser(process) || self.mode_of(process) == AppMode::ProseOnly
    }

    pub fn excluded_set(&self) -> HashSet<String> {
        self.excluded_processes
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn user_words_set(&self) -> HashSet<String> {
        self.user_words
            .iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// Возвращает true, если слово достигло порога откатов и попало в белый список.
    pub fn record_revert(&mut self, word: &str) -> bool {
        let key = word.trim().to_lowercase();
        if key.is_empty() || self.user_words_set().contains(&key) {
            return false;
        }
        let entry = self.revert_counts.entry(key.clone()).or_insert(0);
        *entry += 1;
        if *entry >= self.auto_whitelist_after {
            self.user_words.push(key);
            true
        } else {
            false
        }
    }

    /// Слово не исправлять, но и не предлагать вместо других: его могли набрать с ошибкой.
    pub fn protect_word(&mut self, word: &str) {
        let key = word.trim().to_lowercase();
        if key.is_empty() {
            return;
        }
        let count = self.revert_counts.entry(key.clone()).or_insert(0);
        *count = (*count).max(self.auto_whitelist_after.max(1));
        if !self.user_words_set().contains(&key) {
            self.user_words.push(key);
        }
    }

    /// Личное слово: не исправлять и предлагать, если в нём ошиблись.
    pub fn add_word(&mut self, word: &str) {
        let key = word.trim().to_lowercase();
        if key.is_empty() {
            return;
        }
        self.revert_counts.remove(&key);
        if !self.user_words_set().contains(&key) {
            self.user_words.push(key);
        }
    }

    /// Забывает слово совсем: и из белого списка, и из счётчика возвратов.
    pub fn remove_word(&mut self, word: &str) {
        let key = word.trim().to_lowercase();
        self.user_words.retain(|w| w.trim().to_lowercase() != key);
        self.revert_counts.remove(&key);
    }

    /// Переносит настройки прошлых версий. Возвращает true, если что-то поменялось.
    fn migrate(&mut self) -> bool {
        if self.version >= CONFIG_VERSION {
            return false;
        }
        // В первой версии редакторы кода и терминалы были в полных исключениях. Теперь
        // для них есть режим «только русский текст».
        let prose = default_prose_only();
        self.excluded_processes.retain(|p| !prose.contains(&p.trim().to_lowercase()));
        self.version = CONFIG_VERSION;
        true
    }
}

/// Настройки, если файл на месте и целый.
pub fn read_config(path: &Path) -> Option<AppConfig> {
    let mut cfg: AppConfig = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    cfg.migrate();
    Some(cfg)
}

pub fn load_config(path: &Path) -> AppConfig {
    let Ok(raw) = fs::read(path) else {
        let cfg = AppConfig::default();
        if !path.exists() {
            let _ = save_config(&cfg, path);
        }
        return cfg;
    };
    match serde_json::from_slice::<AppConfig>(&raw) {
        Ok(mut cfg) => {
            if cfg.migrate() {
                let _ = save_config(&cfg, path);
            }
            cfg
        }
        Err(_) => {
            // Файл испорчен (опечатка при ручной правке). Личные слова в нём ещё можно
            // спасти, поэтому откладываем копию, а не затираем.
            let _ = fs::copy(path, path.with_extension("broken.json"));
            AppConfig::default()
        }
    }
}

pub fn save_config(cfg: &AppConfig, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(cfg)?)?;
    // Замена одним действием: даже при сбое на диске останется целый файл.
    fs::rename(&tmp, path)
}
