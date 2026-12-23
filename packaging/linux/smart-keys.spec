# Пакет для Fedora и openSUSE. Файлы уже собраны и разложены: см. build.sh.
%define debug_package %{nil}
%define __os_install_post %{nil}
%define _build_id_links none
%define _binary_payload w6.xzdio

Name: smart-keys
Version: %{ver}
Release: 1
Summary: Исправляет опечатки и забытую раскладку прямо во время набора
License: MIT AND CC-BY-SA-4.0 AND OFL-1.1
URL: https://github.com/PushkinTV/smart-keys
AutoProv: no
Requires: xkeyboard-config
Recommends: xkbcomp
Recommends: xdg-utils
Recommends: polkit
Recommends: librsvg2

%description
По-русски и по-английски, во всех программах и без интернета. Слово исправляется,
когда нажат пробел или Enter. Если исправлено зря, помогает Backspace.

%install
cp -a %{tree}/. %{buildroot}/

%post
/usr/lib/smart-keys/grant-access || :

%preun
# При обновлении программа перезапустится сама.
if [ $1 -eq 0 ]; then pkill -x smart_keys || :; fi

%postun
udevadm control --reload 2>/dev/null || :

%files -f %{list}
%defattr(-, root, root)
%dir /usr/lib/smart-keys
%dir /usr/lib/smart-keys/dictionaries
%dir /usr/share/doc/smart-keys
%dir /usr/share/gnome-shell
%dir /usr/share/gnome-shell/extensions
%dir /usr/share/gnome-shell/extensions/smart-keys@pushkintv.github.io
%attr(2755, root, input) /usr/lib/smart-keys/smart_keys
