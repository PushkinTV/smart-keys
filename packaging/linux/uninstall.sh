#!/bin/sh
# Удаляет SmartKeys, установленный из архива. Настройки в домашней папке остаются.
set -eu
if [ "$(id -u)" != 0 ]; then
  exec sudo sh "$0"
fi

pkill -x smart_keys || true
cd /usr/local
rm -rf lib/smart-keys share/doc/smart-keys share/gnome-shell/extensions/smart-keys@pushkintv.github.io
rm -f bin/smart-keys share/applications/smart-keys.desktop share/icons/hicolor/*/apps/smart-keys.png
rm -f /etc/udev/rules.d/70-smart-keys.rules /etc/modules-load.d/smart-keys.conf
udevadm control --reload 2>/dev/null || true
echo "SmartKeys удалён. Настройки остались в ~/.config/smart-keys."
