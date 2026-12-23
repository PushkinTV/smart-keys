# KDE Plasma в Wayland: чего не хватает чистой системе (см. `image.sh`).
apt-get install -qq -y --no-install-recommends kde-plasma-desktop sddm sddm-theme-breeze konsole systemsettings \
    kde-config-screenlocker ksshaskpass xdg-desktop-portal-kde breeze-gtk-theme kde-config-gtk-style kio-extras \
    libgl1-mesa-dri libegl1 fonts-noto-core network-manager >/dev/null
# В Plasma 5 сеанс Wayland — отдельный пакет, и называется он иначе.
session=plasma
if [ ! -e /usr/share/wayland-sessions/plasma.desktop ]; then
    apt-get install -qq -y --no-install-recommends plasma-workspace-wayland qtwayland5 >/dev/null
    session=plasmawayland
fi

# Старый SDDM иначе сначала запустил бы Xorg, а его здесь нет.
mkdir -p /etc/sddm.conf.d
cat > /etc/sddm.conf.d/tests.conf <<END
[General]
DisplayServer=wayland
[Autologin]
User=tester
Session=$session
END
echo /usr/bin/sddm > /etc/X11/default-display-manager
systemctl enable sddm >/dev/null 2>&1

# Две раскладки, как их записывают «Параметры системы».
mkdir -p /etc/skel/.config
cat > /etc/skel/.config/kxkbrc <<'END'
[Layout]
LayoutList=us,ru
Use=true
END
# Экран не гаснет и сам не блокируется, а кошелёк с паролями не просит его завести.
cat > /etc/skel/.config/kscreenlockerrc <<'END'
[Daemon]
Autolock=false
LockOnResume=false
Timeout=0
END
cat > /etc/skel/.config/kwalletrc <<'END'
[Wallet]
Enabled=false
First Use=false
END
