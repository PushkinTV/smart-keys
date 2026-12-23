# Xfce: чего не хватает чистой системе (см. `image.sh`).
apt-get install -qq -y --no-install-recommends xfce4-session xfwm4 xfce4-panel xfdesktop4 xfce4-settings xfce4-notifyd \
    xfce4-terminal >/dev/null
session=xfce
. "$(dirname "$0")/desktops/xorg.sh"
