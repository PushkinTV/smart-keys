#!/usr/bin/env bash
# Собирает SmartKeys.app — один на Mac с Apple silicon и с Intel — и кладёт его в образ
# диска для выпуска:
#     packaging/macos/build.sh [профиль cargo]    →    out/SmartKeys-v<версия>-macos.dmg
set -euo pipefail
cd "$(dirname "$0")/../.."
profile=${1:-release}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
stage=out/SmartKeys
app=$stage/SmartKeys.app
id=io.github.pushkintv.smartkeys
export MACOSX_DEPLOYMENT_TARGET=11.0

packaging/get_dicts.sh
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  rustup target add "$target"
  cargo build --profile "$profile" --target "$target" --bin smart_keys --bin smart_keys_settings
done

rm -rf out
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/dictionaries"
for program in smart_keys smart_keys_settings; do
  lipo -create -output "$app/Contents/MacOS/$program" target/*-apple-darwin/"$profile/$program"
done
cp dictionaries/ru.skd dictionaries/en.skd "$app/Contents/Resources/dictionaries"
cp assets/smart-keys.icns LICENSE ui/onest-license.txt "$app/Contents/Resources"
sed "s/>VERSION</>$version</" packaging/macos/Info.plist > "$app/Contents/Info.plist"

# Платного сертификата Apple нет, поэтому подпись без имени автора. Совсем без неё
# macOS на Apple silicon программу не запустит.
codesign --force --sign - --identifier "$id.settings" "$app/Contents/MacOS/smart_keys_settings"
codesign --force --sign - "$app"
codesign --verify --strict --deep "$app"

ln -s /Applications "$stage/Applications"
cp packaging/macos/install.txt "$stage/Как установить.txt"
# Без этой пометки TextEdit угадывает кодировку сам.
xattr -w com.apple.TextEncoding "utf-8;134217984" "$stage/Как установить.txt"
# Где в окне образа стоят значки.
cp packaging/macos/DS_Store "$stage/.DS_Store"
dmg=out/SmartKeys-v$version-macos.dmg
# Иногда образ держит занятым служба macOS, которая его осматривает: пробуем ещё раз.
for attempt in 1 2 3 4 5; do
  hdiutil create -quiet -ov -volname SmartKeys -srcfolder "$stage" -fs HFS+ -format ULMO "$dmg" && break
  [ "$attempt" -lt 5 ] || exit 1
  sleep 5
done
ls -l "$dmg"
shasum -a 256 "$dmg"
