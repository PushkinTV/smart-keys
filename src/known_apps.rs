//! Программы, про которые заранее известно, как себя вести. Отсюда берутся списки по
//! умолчанию и понятные названия для окна настроек.
//!
//! Как называется программа, зависит от системы: в Windows это имя файла, в macOS —
//! идентификатор пакета, в Linux — класс окна (`WM_CLASS` или `app_id`), всё строчными.

use serde::Serialize;

use crate::config::AppMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Менеджеры паролей.
    Passwords,
    /// CAD, 3D и графика: клавиши без Ctrl — это команды.
    Design,
    /// Удалённый рабочий стол и виртуальные машины: там работает своя раскладка.
    Remote,
    /// Игры — на случай оконного режима.
    Game,
    Editor,
    Terminal,
    Browser,
}

impl Kind {
    pub fn default_mode(self) -> AppMode {
        match self {
            Kind::Passwords | Kind::Design | Kind::Remote | Kind::Game => AppMode::Off,
            Kind::Editor | Kind::Terminal => AppMode::ProseOnly,
            Kind::Browser => AppMode::Full,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Known {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
}

const fn app(kind: Kind, id: &'static str, name: &'static str) -> Known {
    Known { id, name, kind }
}

pub fn find(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.id == id)
}

pub fn ids_with_mode(mode: AppMode) -> Vec<String> {
    KNOWN.iter().filter(|k| k.kind.default_mode() == mode).map(|k| k.id.to_string()).collect()
}

use Kind::*;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub const KNOWN: &[Known] = &[
    app(Passwords, "keepass.exe", "KeePass"),
    app(Passwords, "keepassxc.exe", "KeePassXC"),
    app(Passwords, "bitwarden.exe", "Bitwarden"),
    app(Passwords, "1password.exe", "1Password"),
    app(Design, "acad.exe", "AutoCAD"),
    app(Design, "blender.exe", "Blender"),
    app(Design, "photoshop.exe", "Photoshop"),
    app(Design, "illustrator.exe", "Illustrator"),
    app(Design, "afterfx.exe", "After Effects"),
    app(Design, "premiere pro.exe", "Premiere Pro"),
    app(Design, "adobe premiere pro.exe", "Premiere Pro"),
    app(Design, "figma.exe", "Figma"),
    app(Remote, "mstsc.exe", "Удалённый рабочий стол"),
    app(Remote, "anydesk.exe", "AnyDesk"),
    app(Remote, "teamviewer.exe", "TeamViewer"),
    app(Remote, "parsec.exe", "Parsec"),
    app(Remote, "moonlight.exe", "Moonlight"),
    app(Game, "cs2.exe", "Counter-Strike 2"),
    app(Game, "dota2.exe", "Dota 2"),
    app(Game, "valorant-win64-shipping.exe", "Valorant"),
    app(Game, "javaw.exe", "Minecraft и другие игры на Java"),
    app(Game, "r5apex.exe", "Apex Legends"),
    app(Game, "rustclient.exe", "Rust"),
    app(Game, "escapefromtarkov.exe", "Escape from Tarkov"),
    app(Game, "gta5.exe", "GTA V"),
    app(Game, "rdr2.exe", "Red Dead Redemption 2"),
    app(Game, "cyberpunk2077.exe", "Cyberpunk 2077"),
    app(Game, "witcher3.exe", "Ведьмак 3"),
    app(Game, "league of legends.exe", "League of Legends"),
    app(Game, "overwatch.exe", "Overwatch"),
    app(Game, "helldivers2.exe", "Helldivers 2"),
    app(Game, "fortniteclient-win64-shipping.exe", "Fortnite"),
    app(Game, "eldenring.exe", "Elden Ring"),
    app(Game, "bg3.exe", "Baldur's Gate 3"),
    app(Editor, "code.exe", "Visual Studio Code"),
    app(Editor, "code - insiders.exe", "VS Code Insiders"),
    app(Editor, "cursor.exe", "Cursor"),
    app(Editor, "windsurf.exe", "Windsurf"),
    app(Editor, "antigravity.exe", "Antigravity"),
    app(Editor, "zed.exe", "Zed"),
    app(Editor, "pycharm64.exe", "PyCharm"),
    app(Editor, "idea64.exe", "IntelliJ IDEA"),
    app(Editor, "clion64.exe", "CLion"),
    app(Editor, "rustrover64.exe", "RustRover"),
    app(Editor, "webstorm64.exe", "WebStorm"),
    app(Editor, "devenv.exe", "Visual Studio"),
    app(Editor, "sublime_text.exe", "Sublime Text"),
    app(Editor, "notepad++.exe", "Notepad++"),
    app(Editor, "claude.exe", "Claude"),
    app(Terminal, "windowsterminal.exe", "Терминал Windows"),
    app(Terminal, "cmd.exe", "Командная строка"),
    app(Terminal, "powershell.exe", "Windows PowerShell"),
    app(Terminal, "pwsh.exe", "PowerShell 7"),
    app(Terminal, "conhost.exe", "Окно консоли"),
    app(Terminal, "openconsole.exe", "OpenConsole"),
    app(Terminal, "mintty.exe", "Git Bash"),
    app(Terminal, "bash.exe", "Bash"),
    app(Terminal, "wsl.exe", "WSL"),
    app(Terminal, "wezterm-gui.exe", "WezTerm"),
    app(Terminal, "alacritty.exe", "Alacritty"),
    app(Browser, "chrome.exe", "Google Chrome"),
    app(Browser, "msedge.exe", "Microsoft Edge"),
    app(Browser, "firefox.exe", "Firefox"),
    app(Browser, "opera.exe", "Opera"),
    app(Browser, "brave.exe", "Brave"),
    app(Browser, "browser.exe", "Яндекс Браузер"),
    app(Browser, "vivaldi.exe", "Vivaldi"),
    app(Browser, "chromium.exe", "Chromium"),
    app(Browser, "helium.exe", "Helium"),
    app(Browser, "arc.exe", "Arc"),
];

#[cfg(target_os = "macos")]
pub const KNOWN: &[Known] = &[
    app(Passwords, "com.1password.1password", "1Password"),
    app(Passwords, "com.agilebits.onepassword7", "1Password 7"),
    app(Passwords, "org.keepassxc.keepassxc", "KeePassXC"),
    app(Passwords, "com.bitwarden.desktop", "Bitwarden"),
    app(Passwords, "com.apple.passwords", "Пароли"),
    app(Passwords, "com.apple.keychainaccess", "Связка ключей"),
    app(Design, "com.autodesk.autocad", "AutoCAD"),
    app(Design, "org.blenderfoundation.blender", "Blender"),
    app(Design, "com.adobe.photoshop", "Photoshop"),
    app(Design, "com.adobe.illustrator", "Illustrator"),
    app(Design, "com.adobe.aftereffects", "After Effects"),
    app(Design, "com.adobe.premierepro", "Premiere Pro"),
    app(Design, "com.figma.desktop", "Figma"),
    app(Design, "com.bohemiancoding.sketch3", "Sketch"),
    app(Remote, "com.microsoft.rdc.macos", "Windows App"),
    app(Remote, "com.philandro.anydesk", "AnyDesk"),
    app(Remote, "com.teamviewer.teamviewer", "TeamViewer"),
    app(Remote, "tv.parsec.www", "Parsec"),
    app(Remote, "com.moonlight-stream.moonlight", "Moonlight"),
    app(Remote, "com.apple.screensharing", "Общий экран"),
    app(Remote, "com.parallels.desktop.console", "Parallels Desktop"),
    app(Remote, "com.vmware.fusion", "VMware Fusion"),
    app(Remote, "com.utmapp.utm", "UTM"),
    app(Editor, "com.microsoft.vscode", "Visual Studio Code"),
    app(Editor, "com.microsoft.vscodeinsiders", "VS Code Insiders"),
    app(Editor, "com.vscodium", "VSCodium"),
    app(Editor, "com.todesktop.230313mzl4w4u92", "Cursor"),
    app(Editor, "com.exafunction.windsurf", "Windsurf"),
    app(Editor, "com.google.antigravity", "Antigravity"),
    app(Editor, "dev.zed.zed", "Zed"),
    app(Editor, "com.apple.dt.xcode", "Xcode"),
    app(Editor, "com.jetbrains.pycharm", "PyCharm"),
    app(Editor, "com.jetbrains.pycharm.ce", "PyCharm CE"),
    app(Editor, "com.jetbrains.intellij", "IntelliJ IDEA"),
    app(Editor, "com.jetbrains.intellij.ce", "IntelliJ IDEA CE"),
    app(Editor, "com.jetbrains.clion", "CLion"),
    app(Editor, "com.jetbrains.rustrover", "RustRover"),
    app(Editor, "com.jetbrains.webstorm", "WebStorm"),
    app(Editor, "com.jetbrains.goland", "GoLand"),
    app(Editor, "com.google.android.studio", "Android Studio"),
    app(Editor, "com.sublimetext.4", "Sublime Text"),
    app(Editor, "com.anthropic.claudefordesktop", "Claude"),
    app(Terminal, "com.apple.terminal", "Терминал"),
    app(Terminal, "com.googlecode.iterm2", "iTerm2"),
    app(Terminal, "dev.warp.warp-stable", "Warp"),
    app(Terminal, "com.mitchellh.ghostty", "Ghostty"),
    app(Terminal, "net.kovidgoyal.kitty", "kitty"),
    app(Terminal, "org.alacritty", "Alacritty"),
    app(Terminal, "com.github.wez.wezterm", "WezTerm"),
    app(Browser, "com.apple.safari", "Safari"),
    app(Browser, "com.google.chrome", "Google Chrome"),
    app(Browser, "org.mozilla.firefox", "Firefox"),
    app(Browser, "com.microsoft.edgemac", "Microsoft Edge"),
    app(Browser, "com.operasoftware.opera", "Opera"),
    app(Browser, "com.brave.browser", "Brave"),
    app(Browser, "ru.yandex.desktop.yandex-browser", "Яндекс Браузер"),
    app(Browser, "com.vivaldi.vivaldi", "Vivaldi"),
    app(Browser, "org.chromium.chromium", "Chromium"),
    app(Browser, "company.thebrowser.browser", "Arc"),
    app(Browser, "net.imput.helium", "Helium"),
];

#[cfg(target_os = "linux")]
pub const KNOWN: &[Known] = &[
    app(Passwords, "org.keepassxc.keepassxc", "KeePassXC"),
    app(Passwords, "keepassxc", "KeePassXC"),
    app(Passwords, "bitwarden", "Bitwarden"),
    app(Passwords, "1password", "1Password"),
    app(Passwords, "org.gnome.world.secrets", "Секреты"),
    app(Passwords, "org.gnome.seahorse.application", "Пароли и ключи"),
    app(Passwords, "org.kde.kwalletmanager", "KWalletManager"),
    app(Passwords, "org.kde.kwalletmanager5", "KWalletManager"),
    app(Passwords, "kwalletmanager5", "KWalletManager"),
    app(Design, "blender", "Blender"),
    app(Design, "gimp", "GIMP"),
    app(Design, "org.gimp.gimp", "GIMP"),
    app(Design, "inkscape", "Inkscape"),
    app(Design, "org.inkscape.inkscape", "Inkscape"),
    app(Design, "krita", "Krita"),
    app(Design, "org.kde.krita", "Krita"),
    app(Design, "figma-linux", "Figma"),
    app(Design, "freecad", "FreeCAD"),
    app(Design, "org.freecad.freecad", "FreeCAD"),
    app(Remote, "remmina", "Remmina"),
    app(Remote, "org.remmina.remmina", "Remmina"),
    app(Remote, "anydesk", "AnyDesk"),
    app(Remote, "teamviewer", "TeamViewer"),
    app(Remote, "org.gnome.connections", "Подключения"),
    app(Remote, "krdc", "KRDC"),
    app(Remote, "org.kde.krdc", "KRDC"),
    app(Remote, "com.moonlight_stream.moonlight", "Moonlight"),
    app(Remote, "virt-manager", "virt-manager"),
    app(Remote, "virtualbox machine", "VirtualBox"),
    app(Remote, "vmware", "VMware"),
    app(Game, "steam_proton", "Игры Steam через Proton"),
    app(Editor, "code", "Visual Studio Code"),
    app(Editor, "code-oss", "Code - OSS"),
    app(Editor, "codium", "VSCodium"),
    app(Editor, "vscodium", "VSCodium"),
    app(Editor, "cursor", "Cursor"),
    app(Editor, "windsurf", "Windsurf"),
    app(Editor, "antigravity", "Antigravity"),
    app(Editor, "dev.zed.zed", "Zed"),
    app(Editor, "jetbrains-pycharm", "PyCharm"),
    app(Editor, "jetbrains-pycharm-ce", "PyCharm CE"),
    app(Editor, "jetbrains-idea", "IntelliJ IDEA"),
    app(Editor, "jetbrains-idea-ce", "IntelliJ IDEA CE"),
    app(Editor, "jetbrains-clion", "CLion"),
    app(Editor, "jetbrains-rustrover", "RustRover"),
    app(Editor, "jetbrains-webstorm", "WebStorm"),
    app(Editor, "jetbrains-goland", "GoLand"),
    app(Editor, "sublime_text", "Sublime Text"),
    app(Editor, "kate", "Kate"),
    app(Editor, "org.kde.kate", "Kate"),
    app(Editor, "kdevelop", "KDevelop"),
    app(Editor, "org.kde.kdevelop", "KDevelop"),
    app(Editor, "emacs", "Emacs"),
    app(Editor, "gvim", "GVim"),
    app(Terminal, "gnome-terminal-server", "Терминал GNOME"),
    app(Terminal, "org.gnome.terminal", "Терминал GNOME"),
    app(Terminal, "org.gnome.console", "Консоль GNOME"),
    app(Terminal, "org.gnome.ptyxis", "Ptyxis"),
    app(Terminal, "konsole", "Konsole"),
    app(Terminal, "org.kde.konsole", "Konsole"),
    app(Terminal, "yakuake", "Yakuake"),
    app(Terminal, "org.kde.yakuake", "Yakuake"),
    app(Terminal, "xfce4-terminal", "Терминал Xfce"),
    app(Terminal, "mate-terminal", "Терминал MATE"),
    app(Terminal, "tilix", "Tilix"),
    app(Terminal, "com.gexperts.tilix", "Tilix"),
    app(Terminal, "terminator", "Terminator"),
    app(Terminal, "guake", "Guake"),
    app(Terminal, "xterm", "XTerm"),
    app(Terminal, "uxterm", "UXTerm"),
    app(Terminal, "urxvt", "rxvt-unicode"),
    app(Terminal, "alacritty", "Alacritty"),
    app(Terminal, "kitty", "kitty"),
    app(Terminal, "foot", "foot"),
    app(Terminal, "org.wezfurlong.wezterm", "WezTerm"),
    app(Terminal, "com.mitchellh.ghostty", "Ghostty"),
    app(Terminal, "lxterminal", "LXTerminal"),
    app(Terminal, "qterminal", "QTerminal"),
    app(Terminal, "deepin-terminal", "Deepin Terminal"),
    app(Browser, "firefox", "Firefox"),
    app(Browser, "firefox-esr", "Firefox"),
    app(Browser, "org.mozilla.firefox", "Firefox"),
    app(Browser, "firefox_firefox", "Firefox"),
    app(Browser, "google-chrome", "Google Chrome"),
    app(Browser, "chromium", "Chromium"),
    app(Browser, "chromium-browser", "Chromium"),
    app(Browser, "brave-browser", "Brave"),
    app(Browser, "opera", "Opera"),
    app(Browser, "vivaldi-stable", "Vivaldi"),
    app(Browser, "yandex-browser", "Яндекс Браузер"),
    app(Browser, "microsoft-edge", "Microsoft Edge"),
    app(Browser, "librewolf", "LibreWolf"),
    app(Browser, "org.gnome.epiphany", "GNOME Web"),
    app(Browser, "helium", "Helium"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_lowercase_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for k in KNOWN {
            assert_eq!(k.id, k.id.to_lowercase(), "сравниваем строчными");
            assert!(seen.insert(k.id), "{} записана дважды", k.id);
            assert!(!k.name.is_empty());
        }
    }
}
