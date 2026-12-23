use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;

use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage,
    NSModalResponseOK, NSOpenPanel, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSBundle, NSFileManager, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use super::{pretty_name, App, Icon, Paths};

/// С этим ключом программа запускается молча, без окна настроек.
pub const HIDDEN_ARG: &str = "--hidden";
pub const BUNDLE_ID: &str = "io.github.pushkintv.smartkeys";
const ICON_SIZE: u32 = 48;

fn text(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// Сама программа, даже если спрашивает окно настроек: оно лежит рядом.
fn own_program() -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name("smart_keys")
}

/// Настройки — там же, где у всех программ macOS, словари — внутри `SmartKeys.app`.
pub fn paths() -> Paths {
    let own = own_program();
    let inside = own.parent().and_then(Path::parent).map(|contents| contents.join("Resources/dictionaries"));
    Paths {
        config: home().join("Library/Application Support/SmartKeys/config.json"),
        dicts: inside.filter(|d| d.is_dir()).unwrap_or_else(|| own.with_file_name("dictionaries")),
    }
}

// ── Запуск при входе в систему ──────────────────────────────────────────────

/// Задание для launchd: при входе он запускает всё, что лежит в этой папке.
fn agent_file() -> PathBuf {
    home().join(format!("Library/LaunchAgents/{BUNDLE_ID}.plist"))
}

fn escaped(path: &Path) -> String {
    path.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn agent_text(program: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{BUNDLE_ID}</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>{BUNDLE_ID}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
		<string>{HIDDEN_ARG}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
</dict>
</plist>
"#,
        escaped(program)
    )
}

/// Программу открыли прямо из образа диска или из «Загрузок». Во втором случае macOS
/// показывает ей временный путь, которого после перезагрузки уже не будет.
pub fn runs_from_temporary_place() -> bool {
    let own = own_program();
    own.starts_with("/Volumes") || own.components().any(|part| part.as_os_str() == "AppTranslocation")
}

/// Записана ли в автозапуске именно эта копия программы.
pub fn autostart() -> Option<bool> {
    let entry = fs::read_to_string(agent_file()).unwrap_or_default();
    Some(entry.contains(&format!("<string>{}</string>", escaped(&own_program()))))
}

pub fn set_autostart(on: bool) -> io::Result<()> {
    let file = agent_file();
    if !on {
        return match fs::remove_file(&file) {
            // Выключить и без того выключенное — не ошибка.
            Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        };
    }
    if runs_from_temporary_place() {
        return Err(io::Error::other("программа запущена не из папки «Программы»"));
    }
    fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    fs::write(&file, agent_text(&own_program()))
}

/// Программу перенесли в другую папку: запись автозапуска показывала бы в пустоту.
pub fn renew_autostart() {
    if agent_file().is_file() && autostart() == Some(false) {
        let _ = set_autostart(true);
    }
}

// ── Программы ───────────────────────────────────────────────────────────────

/// Имя программы в настройках: идентификатор пакета, а без него — имя файла.
pub fn app_id(app: &NSRunningApplication) -> Option<String> {
    let id = app.bundleIdentifier().map(|id| id.to_string()).filter(|id| !id.is_empty());
    id.or_else(|| file_name(app.executableURL()?.path()?.to_string())).map(|id| settings_id(&id))
}

/// Adobe дописывает к идентификатору версию: `com.adobe.PremierePro.25`.
fn settings_id(id: &str) -> String {
    let id = id.to_lowercase();
    let parts = if id.starts_with("com.adobe.") { 3 } else { usize::MAX };
    id.split('.').take(parts).collect::<Vec<_>>().join(".")
}

fn file_name(path: String) -> Option<String> {
    Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Игры сообщают о себе в описании пакета: у всех их разделов имя кончается на «games».
pub fn is_game(folder: &Path) -> bool {
    NSBundle::bundleWithPath(&text(&folder.to_string_lossy()))
        .and_then(|bundle| bundle.objectForInfoDictionaryKey(&text("LSApplicationCategoryType")))
        .and_then(|category| category.downcast::<NSString>().ok())
        .is_some_and(|category| category.to_string().ends_with("games"))
}

/// Программы со своим окном: у остальных нет иконки в Dock и печатать в них негде.
pub fn running_apps() -> Vec<App> {
    let mut found: Vec<App> = Vec::new();
    for app in NSWorkspace::sharedWorkspace().runningApplications() {
        let Some(id) = app_id(&app) else { continue };
        let known = id == BUNDLE_ID || found.iter().any(|a| a.id == id);
        if !known && app.activationPolicy() == NSApplicationActivationPolicy::Regular {
            let own = app.localizedName().map(|n| n.to_string());
            found.push(App { name: pretty_name(&id, own), icon: app.icon().and_then(|i| pixels(&i)), id });
        }
    }
    found
}

/// Программа, которая установлена, но сейчас не запущена.
pub fn installed_app(id: &str) -> Option<App> {
    let url = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&text(id))?;
    app_from_file(Path::new(&url.path()?.to_string()))
}

pub fn app_from_file(path: &Path) -> Option<App> {
    let place = text(&path.to_string_lossy());
    let id = settings_id(&NSBundle::bundleWithPath(&place)?.bundleIdentifier()?.to_string());
    // Название — как в Finder: на языке системы.
    let shown = NSFileManager::defaultManager().displayNameAtPath(&place).to_string();
    let own = shown.strip_suffix(".app").unwrap_or(&shown).to_string();
    let icon = pixels(&NSWorkspace::sharedWorkspace().iconForFile(&place));
    Some(App { name: pretty_name(&id, Some(own)), icon, id })
}

pub fn choose_app_file() -> Option<PathBuf> {
    // Окно выбора бывает только у главного потока.
    let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
    panel.setMessage(Some(&text("Какую программу добавить?")));
    panel.setPrompt(Some(&text("Добавить")));
    panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&text("/Applications"))));
    panel.setAllowsMultipleSelection(false);
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[text("app")])));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(panel.URLs().firstObject()?.path()?.to_string()))
}

/// Рисует картинку macOS в квадрат и отдаёт его точки.
fn pixels(image: &NSImage) -> Option<Icon> {
    let side = ICON_SIZE as isize;
    let canvas = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), null_mut(), side, side, 8, 4, true, false,
            NSDeviceRGBColorSpace, 4 * side, 32,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&canvas)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    let size = NSSize::new(ICON_SIZE.into(), ICON_SIZE.into());
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), size));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    let from = canvas.bitmapData();
    if from.is_null() {
        return None;
    }
    let mut rgba = unsafe { std::slice::from_raw_parts(from, (4 * ICON_SIZE * ICON_SIZE) as usize) }.to_vec();
    // Рисует macOS в цветах, уже умноженных на прозрачность, а нам нужны обычные.
    for p in rgba.chunks_mut(4).filter(|p| p[3] > 0) {
        for i in 0..3 {
            p[i] = (p[i] as u32 * 255 / p[3] as u32).min(255) as u8;
        }
    }
    Some(Icon { size: ICON_SIZE, rgba })
}

// ── Отдать системе ──────────────────────────────────────────────────────────

fn open(link: &str) -> bool {
    NSURL::URLWithString(&text(link)).is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

pub fn open_link(link: &str) -> bool {
    link.starts_with("https://") && open(link)
}

/// Убирает из «Универсального доступа» запись о нас, и только о нас.
pub fn forget_accessibility() -> io::Result<()> {
    let done = Command::new("/usr/bin/tccutil").args(["reset", "Accessibility", BUNDLE_ID]).output()?;
    if done.status.success() { Ok(()) } else { Err(io::Error::other("tccutil отказал")) }
}

/// Раздел «Универсальный доступ» в системных настройках.
pub fn open_accessibility_settings() -> bool {
    open("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
}

pub fn show_in_folder(file: &Path) -> bool {
    let url = NSURL::fileURLWithPath(&text(&file.to_string_lossy()));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_programs_are_described() {
        // В настройках имена строчными, а сам пакет называется com.apple.Terminal.
        let terminal = installed_app("com.apple.terminal").expect("Терминал есть в любой macOS");
        assert_eq!((terminal.id.as_str(), terminal.name.as_str()), ("com.apple.terminal", "Терминал"));
        let icon = terminal.icon.expect("и у него есть иконка");
        assert_eq!(icon.rgba.len(), (icon.size * icon.size * 4) as usize);
        assert!(icon.rgba.chunks(4).any(|p| p[3] == 255) && icon.rgba.chunks(4).any(|p| p[3] == 0));
        assert_eq!(installed_app("net.takoi.programmy"), None);
    }

    #[test]
    fn unknown_program_names_itself() {
        let edit = app_from_file(Path::new("/System/Applications/TextEdit.app")).unwrap();
        assert_eq!(edit.id, "com.apple.textedit");
        assert!(!edit.name.is_empty() && !edit.name.ends_with(".app"), "{}", edit.name);
        assert_eq!(app_from_file(Path::new("/etc/hosts")), None);
    }

    #[test]
    fn version_is_not_a_part_of_the_name() {
        assert_eq!(settings_id("com.adobe.PremierePro.14"), "com.adobe.premierepro");
        assert_eq!(settings_id("com.adobe.Photoshop"), "com.adobe.photoshop");
        assert_eq!(settings_id("com.jetbrains.pycharm.ce"), "com.jetbrains.pycharm.ce");
    }

    #[test]
    fn only_web_links_are_opened() {
        assert!(!open_link("file:///System/Applications/Calculator.app"));
        assert!(!open_link("x-apple.systempreferences:"));
    }

    #[test]
    fn autostart_entry_is_a_valid_plist() {
        let entry = agent_text(Path::new("/Applications/Кот & пёс.app/Contents/MacOS/smart_keys"));
        let file = std::env::temp_dir().join(format!("{BUNDLE_ID}.test.plist"));
        fs::write(&file, &entry).unwrap();
        let read = |key: &str| {
            let out = std::process::Command::new("plutil").args(["-extract", key, "raw", "-o", "-"]).arg(&file).output();
            String::from_utf8(out.unwrap().stdout).unwrap().trim().to_string()
        };
        assert_eq!(read("ProgramArguments.0"), "/Applications/Кот & пёс.app/Contents/MacOS/smart_keys");
        assert_eq!(read("ProgramArguments.1"), HIDDEN_ARG);
        assert_eq!(read("RunAtLoad"), "true");
        let _ = fs::remove_file(&file);
    }
}
