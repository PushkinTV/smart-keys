#!/usr/bin/env bash
# Собирает SmartKeys и делает файлы выпуска для архитектуры этой машины:
#     packaging/linux/build.sh [профиль cargo]
#     →  out/SmartKeys-v<версия>-linux-<x64|arm64>.deb, .rpm и .tar.gz
#
# Собирать надо в самой старой системе, где программа должна работать, — в Ubuntu 22.04.
# Нужны: libxkbcommon-dev libgtk-3-dev libwebkit2gtk-4.1-dev dpkg-dev rpm
set -euo pipefail
cd "$(dirname "$0")/../.."
umask 022
here=packaging/linux
profile=${1:-release}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
machine=$(uname -m)
case $machine in
  x86_64) arch=x64 deb_arch=amd64 ;;
  aarch64) arch=arm64 deb_arch=arm64 ;;
  *) echo "для $machine файлов выпуска нет" >&2; exit 1 ;;
esac
name=SmartKeys-v$version-linux-$arch

packaging/get_dicts.sh
# По отдельности: окну настроек нужен GTK, а самой программе — нет.
cargo build --profile "$profile" --no-default-features --bin smart_keys
cargo build --profile "$profile" --bin smart_keys_settings
built=${CARGO_TARGET_DIR:-target}/$profile

rm -rf out
mkdir out

# Всё, что в пакетах лежит в /usr, а после install.sh — в /usr/local.
fill() {
  local lib=$1/lib/smart-keys share=$1/share size
  install -D -m 755 -t "$lib" "$built/smart_keys" "$built/smart_keys_settings" "$here/grant-access"
  install -D -m 644 -t "$lib/dictionaries" dictionaries/ru.skd dictionaries/en.skd
  install -D -m 644 -t "$share/applications" "$here/smart-keys.desktop"
  for size in 48 128 256; do
    install -D -m 644 "assets/smart-keys-$size.png" "$share/icons/hicolor/${size}x$size/apps/smart-keys.png"
  done
  install -D -m 644 -t "$share/doc/smart-keys" README.md LICENSE
  install -m 644 ui/onest-license.txt "$share/doc/smart-keys/LICENSE-Onest.txt"
  if [ -d "$here/gnome" ]; then
    install -D -m 644 -t "$share/gnome-shell/extensions/smart-keys@pushkintv.github.io" "$here"/gnome/*
  fi
  mkdir "$1/bin"
  ln -s ../lib/smart-keys/smart_keys "$1/bin/smart-keys"
}

# ── Пакеты ─────────────────────────────────────────────────────────

tree=$PWD/out/tree
fill "$tree/usr"
install -D -m 644 -t "$tree/usr/lib/udev/rules.d" "$here/70-smart-keys.rules"
install -D -m 644 "$here/modules-load.conf" "$tree/usr/lib/modules-load.d/smart-keys.conf"

(cd "$tree" && find . ! -type d ! -path ./usr/lib/smart-keys/smart_keys | sed 's/^\.//') > out/files
rpmbuild -bb --quiet --target "$machine" \
  --define "_topdir $PWD/out/rpm" --define "ver $version" --define "tree $tree" --define "list $PWD/out/files" \
  "$here/smart-keys.spec"
mv "out/rpm/RPMS/$machine/"*.rpm "out/$name.rpm"

# Какие библиотеки нужны и не старше каких, система знает сама.
mkdir -p out/deps/debian
touch out/deps/debian/control
needs=$(cd out/deps && dpkg-shlibdeps -O "$tree"/usr/lib/smart-keys/smart_keys* | sed -n 's/^shlibs:Depends=//p')

mkdir "$tree/DEBIAN"
script() {
  printf '#!/bin/sh\nset -e\n%s\n' "$2" > "$tree/DEBIAN/$1"
  chmod 755 "$tree/DEBIAN/$1"
}
script postinst 'if [ "$1" = configure ]; then /usr/lib/smart-keys/grant-access || true; fi'
script prerm '# При обновлении программа перезапустится сама.
if [ "$1" = remove ]; then pkill -x smart_keys || true; fi'
script postrm 'if [ "$1" = remove ]; then udevadm control --reload 2>/dev/null || true; fi'
cat > "$tree/DEBIAN/control" <<END
Package: smart-keys
Version: $version
Architecture: $deb_arch
Maintainer: PushkinTV <PushkinTV@users.noreply.github.com>
Homepage: https://github.com/PushkinTV/smart-keys
Section: utils
Priority: optional
Installed-Size: $(du -sk "$tree/usr" | cut -f1)
Depends: $needs, xkb-data
Recommends: pkexec | policykit-1, x11-xkb-utils, xdg-utils, librsvg2-common
Description: Исправляет опечатки и забытую раскладку прямо во время набора
 По-русски и по-английски, во всех программах и без интернета. Слово исправляется,
 когда нажат пробел или Enter. Если исправлено зря, помогает Backspace.
END
dpkg-deb --build --root-owner-group -Zxz "$tree" "out/$name.deb"

# ── Архив для остальных систем ─────────────────────────────────────

folder=out/$name
fill "$folder/files"
install -m 644 -t "$folder/files/lib/smart-keys" "$here/70-smart-keys.rules" "$here/modules-load.conf"
install -m 755 -t "$folder/files/lib/smart-keys" "$here/uninstall.sh"
install -m 755 -t "$folder" "$here/install.sh"
install -m 644 -t "$folder" README.md LICENSE
tar -C out --sort=name --owner=0 --group=0 -czf "out/$name.tar.gz" "$name"

rm -rf out/tree out/files out/rpm out/deps "$folder"
cd out
ls -l
sha256sum ./*
