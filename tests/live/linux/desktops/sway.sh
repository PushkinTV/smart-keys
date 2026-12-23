# sway: чего не хватает чистой системе (см. `image.sh`). dmenu — меню запуска, которое
# работает через X11.
apt-get install -qq -y --no-install-recommends sway swaylock foot fuzzel rofi suckless-tools xwayland waybar polkitd \
    fonts-dejavu-core libgl1-mesa-dri >/dev/null
here=$(dirname "$0")/desktops
install -D -m 644 "$here/sway.conf" /etc/skel/.config/sway/config
cat > /etc/systemd/user/sway-session.target <<'END'
[Unit]
BindsTo=graphical-session.target
Wants=graphical-session-pre.target
After=graphical-session-pre.target
END
# Сеть: без неё снаружи внутрь не попасть.
printf '[Match]\nType=ether\n[Network]\nDHCP=yes\n' > /etc/systemd/network/wired.network
systemctl enable systemd-networkd >/dev/null 2>&1
# Человек входит на первой консоли сам, и там сразу открывается рабочий стол.
mkdir -p /etc/systemd/system/getty@tty1.service.d
cat > /etc/systemd/system/getty@tty1.service.d/autologin.conf <<'END'
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin tester --noclear %I $TERM
END
echo '[ "$(tty)" != /dev/tty1 ] || exec sway' > /etc/profile.d/sway.sh
