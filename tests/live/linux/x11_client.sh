#!/bin/sh
# Внутри сеанса: рабочий стол и файл с окружением, чтобы тест мог запускать здесь программы.
setxkbmap -layout us,ru
xset b off
session=$XDG_RUNTIME_DIR/smart-keys-session
env | grep -E '^(DISPLAY|XAUTHORITY|XDG_|HOME|PATH|LANG)' > "$session"
exec dbus-run-session -- sh -c 'env | grep ^DBUS_ >> "$0"; exec "$1"' "$session" "$1"
