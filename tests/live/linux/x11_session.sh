#!/bin/sh
# Настоящий сеанс X11 без монитора: Xorg с видеодрайвером-пустышкой и вводом через
# libinput. Сеанс открывает logind, поэтому работают и блокировка, и смена консоли.
#
#   sudo x11_session.sh install                       пакеты для проверок (Debian, Ubuntu)
#   sudo x11_session.sh start ПОЛЬЗОВАТЕЛЬ [программа рабочего стола]
#   sudo x11_session.sh check ПОЛЬЗОВАТЕЛЬ программа проверки…    живые проверки, если надо — дважды
#   sudo x11_session.sh stop
set -e
here=$(dirname "$(readlink -f "$0")")
case $1 in
install)
    export DEBIAN_FRONTEND=noninteractive
    timeout 120 apt-get update -qq || apt-get update -qq
    apt-get install -qq -y xserver-xorg-core xserver-xorg-input-libinput xserver-xorg-video-dummy xvfb xinit openbox xterm \
        x11-xserver-utils x11-xkb-utils at-spi2-core python3-evdev python3-gi python3-dbus gir1.2-gtk-3.0 gir1.2-atspi-2.0
    # В облачных ядрах виртуальные клавиатуры лежат отдельно.
    modprobe uinput || apt-get install -qq -y "linux-modules-extra-$(uname -r)"
    ;;
start)
    user=$2 desktop=${3:-openbox}
    modprobe uinput
    modprobe evdev
    session=/run/user/$(id -u "$user")/smart-keys-session
    rm -f "$session"
    systemd-run --quiet --collect --unit=smart-keys-x11 --uid="$user" --working-directory="$(getent passwd "$user" | cut -d: -f6)" \
        -p PAMName=login -p TTYPath=/dev/tty7 -p StandardInput=tty-fail -p TTYReset=yes \
        -E XDG_SEAT=seat0 -E XDG_VTNR=7 -E XDG_SESSION_TYPE=x11 -E XDG_SESSION_CLASS=user \
        xinit "$here/x11_client.sh" "$desktop" -- /usr/lib/xorg/Xorg :7 vt7 -keeptty -noreset \
        -config "$here/xorg.conf" -logfile /tmp/smart-keys-xorg.log
    chvt 7
    # Рабочий стол открылся, когда рассказал о себе целиком.
    for _ in $(seq 100); do
        grep -q ^DBUS_ "$session" 2>/dev/null && exit 0
        sleep 0.1
    done
    echo "сеанс не открылся" >&2
    tail -30 /tmp/smart-keys-xorg.log >&2
    exit 1
    ;;
check)
    user=$2
    shift 2
    # Чужая занятая машина изредка не успевает и сама по себе. Настоящая поломка повторится.
    for attempt in первого второго; do
        python3 "$here/live.py" x11 "/run/user/$(id -u "$user")/smart-keys-session" "$@" && exit 0
        echo "::warning::не прошло с $attempt раза: $*"
        "$0" stop
        "$0" start "$user"
    done
    exit 1
    ;;
stop)
    systemctl stop smart-keys-x11
    ;;
esac
