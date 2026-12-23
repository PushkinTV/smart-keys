//! Иконка и сведения о программе, которые Windows показывает в свойствах exe и в
//! Диспетчере задач. Собрать их умеет только набор Microsoft; с GNU exe остаётся без них.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        describe_exe();
    }
}

#[cfg(windows)]
fn describe_exe() {
    println!("cargo:rerun-if-changed=assets/smart-keys.ico");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/smart-keys.ico").replace('\\', "/");
    let text = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041904B0"
    BEGIN
      VALUE "FileDescription", "SmartKeys"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "SmartKeys"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "MIT, github.com/PushkinTV/smart-keys"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x419, 1200
  END
END
"#
    );
    let file = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR задаёт cargo")).join("smart-keys.rc");
    std::fs::write(&file, text).expect("файл ресурсов не записан");
    embed_resource::compile(&file, embed_resource::NONE).manifest_required().expect("ресурсы не собрались");
}
