# Cinnamon, рабочий стол Linux Mint: чего не хватает чистой системе (см. `image.sh`).
apt-get install -qq -y --no-install-recommends cinnamon gnome-terminal gnome-keyring >/dev/null
session=cinnamon
. "$(dirname "$0")/desktops/xorg.sh"
