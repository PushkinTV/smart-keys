#!/bin/sh
# Превращает чистый контейнер Ubuntu в обычный компьютер с рабочим столом: дальше его
# загрузит виртуальная машина (`vm.py build`).
#     image.sh gnome
set -e
desktop=$1
export DEBIAN_FRONTEND=noninteractive
echo '#!/bin/sh
exit 101' > /usr/sbin/policy-rc.d
rm -f /etc/dpkg/dpkg.cfg.d/excludes
apt-get update -qq

# Компьютер, сеть и то, чем пользуются проверки.
apt-get install -qq -y --no-install-recommends initramfs-tools >/dev/null
apt-get install -qq -y --no-install-recommends linux-image-virtual systemd-sysv dbus-user-session libpam-systemd \
    openssh-server sudo locales kbd xterm xvfb python3-gi python3-evdev python3-dbus gir1.2-gtk-3.0 gir1.2-atspi-2.0 \
    at-spi2-core >/dev/null
# Библиотеки, которые потянет за собой пакет SmartKeys: чтобы проверка не ждала сеть.
apt-get install -qq -y --no-install-recommends libwebkit2gtk-4.1-0 pkexec x11-xkb-utils xdg-utils librsvg2-common >/dev/null

. "$(dirname "$0")/desktops/$desktop.sh"

# Пароль — слово, которое SmartKeys исправил бы: на экране блокировки так быть не должно.
useradd --create-home --shell /bin/bash --groups sudo tester
echo tester:ghbdtn | chpasswd
# Снаружи внутрь пускают только с этого же компьютера.
passwd -d root >/dev/null
printf 'PermitRootLogin yes\nPermitEmptyPasswords yes\n' > /etc/ssh/sshd_config.d/tests.conf
systemctl enable ssh >/dev/null 2>&1

systemctl set-default graphical.target >/dev/null 2>&1

sed -i 's/^# *\(ru_RU.UTF-8\)/\1/' /etc/locale.gen
locale-gen >/dev/null
echo LANG=ru_RU.UTF-8 > /etc/default/locale
echo '/dev/vda / ext4 defaults 0 1' > /etc/fstab
# Иначе проводной сетью в Ubuntu никто не управляет.
mkdir -p /etc/NetworkManager/conf.d
touch /etc/NetworkManager/conf.d/10-globally-managed-devices.conf
: > /etc/machine-id
rm -f /usr/sbin/policy-rc.d
apt-get clean
rm -rf /var/lib/apt/lists/*
