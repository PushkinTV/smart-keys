use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

pub const DEFAULT_EXCLUDED: &[&str] = &[
    // Терминалы и оболочки
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "conhost.exe",
    "mintty.exe",
    "bash.exe",
    "wsl.exe",
    // IDE и редакторы кода
    "code.exe",
    "pycharm64.exe",
    "idea64.exe",
    "clion64.exe",
    "rustrover64.exe",
    "cursor.exe",
    "antigravity.exe",
    "devenv.exe",
    // Менеджеры паролей
    "keepass.exe",
    "keepassxc.exe",
    "bitwarden.exe",
    "1password.exe",
    // CAD, 3D и графика (одиночные хоткеи без Ctrl)
    "acad.exe",
    "blender.exe",
    "photoshop.exe",
    "illustrator.exe",
    "afterfx.exe",
    "premiere pro.exe",
    "figma.exe",
    // Удалённый рабочий стол (чтобы не дублировать ввод)
    "mstsc.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "parsec.exe",
    "moonlight.exe",
    // Популярные игры (на случай оконного / borderless режима)
    "cs2.exe",
    "dota2.exe",
    "valorant-win64-shipping.exe",
    "javaw.exe",
    "r5apex.exe",
    "rustclient.exe",
    "escapefromtarkov.exe",
    "gta5.exe",
    "rdr2.exe",
    "cyberpunk2077.exe",
    "witcher3.exe",
    "league of legends.exe",
    "overwatch.exe",
    "helldivers2.exe",
    "fortniteclient-win64-shipping.exe",
    "eldenring.exe",
    "bg3.exe",
];

fn default_true() -> bool {
    true
}
fn default_whitelist_after() -> u32 {
    2
}
fn default_min_len() -> usize {
    3
}
fn default_excluded() -> Vec<String> {
    DEFAULT_EXCLUDED.iter().map(|s| s.to_string()).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub autocorrect: bool,
    #[serde(default = "default_true")]
    pub layout_switch: bool,
    #[serde(default = "default_true")]
    pub secret_guard: bool,
    #[serde(default = "default_true")]
    pub sound_on_secret: bool,
    #[serde(default = "default_true")]
    pub auto_pause_fullscreen: bool,
    #[serde(default = "default_whitelist_after")]
    pub auto_whitelist_after: u32,
    #[serde(default = "default_min_len")]
    pub min_word_len: usize,
    #[serde(default = "default_excluded")]
    pub excluded_processes: Vec<String>,
    #[serde(default)]
    pub user_words: Vec<String>,
    #[serde(default)]
    pub revert_counts: HashMap<String, u32>,
    #[serde(default)]
    pub typo_stats: HashMap<String, u32>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            autocorrect: true,
            layout_switch: true,
            secret_guard: true,
            sound_on_secret: true,
            auto_pause_fullscreen: true,
            auto_whitelist_after: 2,
            min_word_len: 3,
            excluded_processes: default_excluded(),
            user_words: Vec::new(),
            revert_counts: HashMap::new(),
            typo_stats: HashMap::new(),
        }
    }
}

impl AppConfig {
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

    pub fn record_typo(&mut self, original: &str) {
        let key = original.trim().to_lowercase();
        if !key.is_empty() {
            *self.typo_stats.entry(key).or_insert(0) += 1;
        }
    }
}

pub fn load_config(path: &Path) -> AppConfig {
    if !path.exists() {
        let cfg = AppConfig::default();
        let _ = save_config(&cfg, path);
        return cfg;
    }
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(cfg: &AppConfig, path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension("tmp");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(&tmp, json)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)
}
