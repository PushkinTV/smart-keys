# Hyprland: чего не хватает чистой системе (см. `image.sh`).
apt-get install -qq -y --no-install-recommends hyprland hyprlock foot fuzzel rofi suckless-tools xwayland waybar polkitd \
    fonts-dejavu-core libgl1-mesa-dri libegl-mesa0 >/dev/null
here=$(dirname "$0")/desktops
install -D -m 644 "$here/hyprland.conf" /etc/skel/.config/hypr/hyprland.conf
touch /etc/skel/.config/hypr/keyboards.conf
cat > /etc/skel/.config/hypr/hyprlock.conf <<'END'
background {
    color = rgb(335577)
}
input-field {
    size = 400, 50
}
animations {
    enabled = false
}
END
cat > /etc/systemd/user/hyprland-session.target <<'END'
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
echo '[ "$(tty)" != /dev/tty1 ] || exec start-hyprland' > /etc/profile.d/hyprland.sh
