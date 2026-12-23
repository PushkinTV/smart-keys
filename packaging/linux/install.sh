#!/bin/sh
# Ставит SmartKeys для всех, кто пользуется этим компьютером:
#     ./install.sh
# Удалить потом:
#     sudo /usr/local/lib/smart-keys/uninstall.sh
set -eu
cd "$(dirname "$0")"

if [ "$(id -u)" != 0 ]; then
  if command -v sudo >/dev/null; then
    exec sudo sh ./install.sh
  fi
  echo "Запустите install.sh от администратора (root)." >&2
  exit 1
fi

missing=$(ldd files/lib/smart-keys/smart_keys files/lib/smart-keys/smart_keys_settings 2>&1 | grep 'not found' | sort -u || true)
if [ -n "$missing" ]; then
  echo "В системе не хватает библиотек:"
  echo "$missing"
  if command -v pacman >/dev/null; then
    echo "Поставьте их и запустите install.sh ещё раз:"
    echo "    sudo pacman -S --needed gtk3 webkit2gtk-4.1 libxkbcommon xkeyboard-config"
  elif command -v apt-get >/dev/null || command -v dnf >/dev/null || command -v zypper >/dev/null; then
    echo "Возьмите вместо архива пакет .deb или .rpm: он поставит их сам."
  fi
  exit 1
fi

umask 022
own=/usr/local/lib/smart-keys
# Работающую программу нельзя переписать поверх, а убрать и положить новую — можно.
rm -rf "$own" /usr/local/bin/smart-keys
cp -R files/. /usr/local/
mkdir -p /etc/udev/rules.d /etc/modules-load.d
cp "$own/70-smart-keys.rules" /etc/udev/rules.d/
cp "$own/modules-load.conf" /etc/modules-load.d/smart-keys.conf
"$own/grant-access"

echo "Готово. Откройте SmartKeys в меню программ."
echo "Удалить: sudo $own/uninstall.sh"
