# Общее для рабочих столов в сеансе Xorg: человек входит сам, без вопросов (см. `image.sh`).
# Какой сеанс открыть, сказано в `session`.
apt-get install -qq -y --no-install-recommends xserver-xorg-core xserver-xorg-input-libinput x11-xserver-utils \
    lightdm lightdm-gtk-greeter libgl1-mesa-dri network-manager fonts-dejavu-core adwaita-icon-theme >/dev/null
mkdir -p /etc/lightdm/lightdm.conf.d
printf '[Seat:*]\nautologin-user=tester\nautologin-session=%s\n' "$session" > /etc/lightdm/lightdm.conf.d/tests.conf
echo /usr/sbin/lightdm > /etc/X11/default-display-manager
systemctl enable lightdm >/dev/null 2>&1

# Две раскладки, как их записывает установщик Ubuntu.
cat > /etc/default/keyboard <<'END'
XKBMODEL="pc105"
XKBLAYOUT="us,ru"
XKBVARIANT=","
XKBOPTIONS="grp:alt_shift_toggle"
END

# Рабочий стол открылся: дальше об этом узнаёт `vm.py`.
cat > /etc/systemd/user/tests-session.target <<'END'
[Unit]
BindsTo=graphical-session.target
Wants=graphical-session-pre.target
After=graphical-session-pre.target
END
cat > /etc/xdg/autostart/tests-session.desktop <<'END'
[Desktop Entry]
Type=Application
Name=Tests
Exec=systemctl --user start tests-session.target
END
