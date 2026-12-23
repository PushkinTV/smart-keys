#!/bin/sh
# Настоящий сеанс sway без монитора: рисует он в память, а клавиатуры берёт у системы. Сеанс
# открывает logind, поэтому работают и блокировка, и смена консоли.
#
#   sudo sway_session.sh install                       пакеты для проверок (Debian, Ubuntu)
#   sudo sway_session.sh start ПОЛЬЗОВАТЕЛЬ
#   sudo sway_session.sh stop
set -e
here=$(dirname "$(readlink -f "$0")")
case $1 in
install)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -qq -y --no-install-recommends sway swaylock foot fuzzel rofi suckless-tools xwayland xvfb grim \
        fonts-dejavu-core at-spi2-core python3-evdev python3-gi python3-dbus gir1.2-gtk-3.0 gir1.2-atspi-2.0
    # В облачных ядрах виртуальные клавиатуры лежат отдельно.
    modprobe uinput || apt-get install -qq -y "linux-modules-extra-$(uname -r)"
    ;;
start)
    user=$2
    uid=$(id -u "$user")
    modprobe uinput
    modprobe evdev
    session=/run/user/$uid/smart-keys-session
    rm -f "$session"
    systemd-run --quiet --collect --unit=smart-keys-sway --uid="$user" --working-directory="$(getent passwd "$user" | cut -d: -f6)" \
        -p PAMName=login -p TTYPath=/dev/tty8 -p StandardInput=tty-fail -p TTYReset=yes \
        -E XDG_SEAT=seat0 -E XDG_VTNR=8 -E XDG_SESSION_TYPE=wayland -E XDG_SESSION_CLASS=user \
        -E WLR_BACKENDS=headless,libinput -E WLR_RENDERER=pixman -E WLR_LIBINPUT_NO_DEVICES=1 \
        sway --config "$here/desktops/sway.conf"
    chvt 8
    for _ in $(seq 100); do
        socket=$(ls "/run/user/$uid/"sway-ipc.* 2>/dev/null | head -1)
        # Окружение, чтобы тест мог запускать программы там же, где и человек.
        [ -z "$socket" ] || runuser -u "$user" -- swaymsg -q -s "$socket" \
            exec "env | grep -E '^(DISPLAY|WAYLAND_DISPLAY|SWAYSOCK|DBUS_|XDG_|HOME|PATH|LANG)' > $session" || true
        grep -q ^SWAYSOCK "$session" 2>/dev/null && exit 0
        sleep 0.1
    done
    echo "сеанс не открылся" >&2
    journalctl --unit=smart-keys-sway --no-pager --lines=30 >&2
    exit 1
    ;;
stop)
    systemctl stop smart-keys-sway
    ;;
esac
