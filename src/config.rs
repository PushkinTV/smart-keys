//! Настройки. Хранятся рядом с программой в `config.json`; сам набранный текст туда
//! не попадает — только слова, которые человек вернул после исправления.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Номер формата. Меняется, когда старые настройки надо перенести в новые поля.
pub const CONFIG_VERSION: u32 = 2;

/// Где программа молчит совсем.
pub const DEFAULT_EXCLUDED: &[&str] = &[
    // Менеджеры паролей
    "keepass.exe", "keepassxc.exe", "bitwarden.exe", "1password.exe",
    // CAD, 3D и графика: клавиши без Ctrl — это команды
    "acad.exe", "blender.exe", "photoshop.exe", "illustrator.exe", "afterfx.exe",
    "premiere pro.exe", "adobe premiere pro.exe", "figma.exe",
    // Удалённый рабочий стол: там работает своя раскладка
    "mstsc.exe", "anydesk.exe", "teamviewer.exe", "parsec.exe", "moonlight.exe",
    // Игры — на случай оконного режима
    "cs2.exe", "dota2.exe", "valorant-win64-shipping.exe", "javaw.exe", "r5apex.exe",
    "rustclient.exe", "escapefromtarkov.exe", "gta5.exe", "rdr2.exe", "cyberpunk2077.exe",
    "witcher3.exe", "league of legends.exe", "overwatch.exe", "helldivers2.exe",
    "fortniteclient-win64-shipping.exe", "eldenring.exe", "bg3.exe",
];

/// Редакторы кода и терминалы: исправляется только русский текст. Код, команды и
/// английские слова остаются как есть.
pub const DEFAULT_PROSE_ONLY: &[&str] = &[
    "code.exe", "code - insiders.exe", "cursor.exe", "windsurf.exe", "antigravity.exe", "zed.exe",
    "pycharm64.exe", "idea64.exe", "clion64.exe", "rustrover64.exe", "webstorm64.exe",
    "devenv.exe", "sublime_text.exe", "notepad++.exe", "claude.exe",
    "windowsterminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe",
    "openconsole.exe", "mintty.exe", "bash.exe", "wsl.exe", "wezterm-gui.exe", "alacritty.exe",
];

const BROWSERS: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "brave.exe", "browser.exe",
    "vivaldi.exe", "chromium.exe", "helium.exe", "arc.exe",
];

pub const DEFAULT_PAUSE_HOTKEY: &str = "Ctrl+Alt+P";

/// Что делать в конкретной программе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    /// Исправлять всё.
    Full,
    /// Только русский текст.
    ProseOnly,
    /// Ничего.
    Off,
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
fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}
fn default_excluded() -> Vec<String> {
    owned(DEFAULT_EXCLUDED)
}
fn default_prose_only() -> Vec<String> {
    owned(DEFAULT_PROSE_ONLY)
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
        process.is_some_and(|p| BROWSERS.contains(&p.to_lowercase().as_str()))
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

    /// Переносит настройки прошлых версий. Возвращает true, если что-то поменялось.
    fn migrate(&mut self) -> bool {
        if self.version >= CONFIG_VERSION {
            return false;
        }
        // В первой версии редакторы кода и терминалы были в полных исключениях. Теперь
        // для них есть режим «только русский текст».
        self.excluded_processes
            .retain(|p| !DEFAULT_PROSE_ONLY.contains(&p.trim().to_lowercase().as_str()));
        self.version = CONFIG_VERSION;
        true
    }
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
