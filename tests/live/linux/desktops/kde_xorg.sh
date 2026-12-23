# KDE Plasma в сеансе Xorg: чего не хватает чистой системе (см. `image.sh`).
. "$(dirname "$0")/desktops/kde.sh"
apt-get install -qq -y --no-install-recommends kwin-x11 xserver-xorg-core xserver-xorg-input-libinput >/dev/null
# В Plasma 6 сеанс Xorg — отдельный пакет, и называется он иначе.
session=plasma
if [ ! -e /usr/share/xsessions/plasma.desktop ]; then
    apt-get install -qq -y --no-install-recommends plasma-session-x11 >/dev/null
    session=plasmax11
fi
cat > /etc/sddm.conf.d/tests.conf <<END
[General]
DisplayServer=x11
[Autologin]
User=tester
Session=$session
END
