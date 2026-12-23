//! Программы, на которых проверяется поведение. В каждой системе они называются по-своему,
//! а тестам важно только, какой у программы режим.
#![allow(dead_code)]

const fn name(windows: &'static str, macos: &'static str, linux: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        macos
    } else if cfg!(target_os = "linux") {
        linux
    } else {
        windows
    }
}

pub const EDITOR: &str = name("code.exe", "com.microsoft.vscode", "code");
pub const TERMINAL: &str = name("cmd.exe", "com.apple.terminal", "xterm");
pub const BROWSER: &str = name("chrome.exe", "com.google.chrome", "google-chrome");
pub const PASSWORDS: &str = name("keepassxc.exe", "org.keepassxc.keepassxc", "keepassxc");
pub const DESIGN: &str = name("blender.exe", "org.blenderfoundation.blender", "blender");

/// Для любой системы это имя ничего не значит, поэтому исправляется всё.
pub const CHAT: &str = "telegram.exe";

/// Выдуманный ключ: цифры и алфавит. Разрезан, чтобы его не принимали за настоящий те, кто
/// ищет утечки в чужих репозиториях.
pub const GOOGLE_KEY: &str = concat!("AIza", "SyA1234567890abcdefghijklmnopqrstuv");
