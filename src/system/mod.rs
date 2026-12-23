//! То, что в каждой системе своё, но нужно и самой программе, и окну настроек.
//! В каждом файле — одинаковый набор функций:
//!
//! * [`paths`] — где лежат настройки и словари;
//! * [`autostart`], [`set_autostart`] — запуск при входе в систему;
//! * [`running_apps`], [`installed_app`], [`app_from_file`] — программы для списка в окне;
//! * [`choose_app_file`] — окно выбора файла; `None` — передумали или такого окна нет;
//! * [`open_link`], [`show_in_folder`] — отдать системе ссылку или показать файл.

use std::path::PathBuf;

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod imp;

pub use imp::*;

pub struct Paths {
    pub config: PathBuf,
    pub dicts: PathBuf,
}

/// Программа, как её видит человек.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// Имя, под которым она записана в настройках: строчными.
    pub id: String,
    pub name: String,
    pub icon: Option<Icon>,
}

/// Квадратная картинка: строки сверху вниз, по четыре байта на точку.
#[derive(Clone, PartialEq)]
pub struct Icon {
    pub size: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Icon({0}×{0})", self.size)
    }
}

/// Как назвать программу: известное имя, иначе то, что она сказала о себе.
pub fn pretty_name(id: &str, own: Option<String>) -> String {
    if let Some(known) = crate::known_apps::find(id) {
        return known.name.to_string();
    }
    own.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let stem = id.strip_suffix(".exe").unwrap_or(id);
        let mut letters = stem.chars();
        letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
    })
}
