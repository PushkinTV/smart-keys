#!/bin/sh
# Ставит файл выпуска в чистой системе, проверяет, что всё легло на место, и удаляет.
# Запускать от root в контейнере:
#     packaging/linux/check.sh <папка с файлами выпуска>
set -eu
cd "$1"
case $(uname -m) in
  x86_64) arch=x64 ;;
  aarch64) arch=arm64 ;;
esac
release=$(echo "$PWD"/SmartKeys-v*-linux-$arch.tar.gz)
release=${release%.tar.gz}
lib=/usr/lib/smart-keys

if command -v apt-get >/dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  put() { apt-get install -qq -y --reinstall "$release.deb"; }
  drop() { apt-get purge -qq -y smart-keys; }
elif command -v dnf >/dev/null; then
  dnf install -q -y util-linux >/dev/null
  put() { rpm -q smart-keys && dnf reinstall -q -y "$release.rpm" || dnf install -q -y "$release.rpm"; }
  drop() { dnf remove -q -y smart-keys; }
elif command -v zypper >/dev/null; then
  zypper -q -n install findutils >/dev/null
  put() { zypper -q -n install --force --allow-unsigned-rpm "$release.rpm"; }
  drop() { zypper -q -n remove smart-keys; }
else
  lib=/usr/local/lib/smart-keys
  tar -C /tmp -xzf "$release.tar.gz"
  put() { "/tmp/${release##*/}/install.sh"; }
  drop() { $lib/uninstall.sh; }
fi

fail() {
  echo "✗ $1" >&2
  exit 1
}

if [ $lib = /usr/local/lib/smart-keys ]; then
  # Без библиотек установщик обязан остановиться и сказать, каких не хватает.
  put > /tmp/said && fail "установщик не заметил, что библиотек нет"
  cat /tmp/said
  [ ! -e $lib ] || fail "установщик всё равно что-то поставил"
  pacman -Syu --noconfirm --needed gtk3 webkit2gtk-4.1 libxkbcommon xkeyboard-config >/dev/null
fi

check() {
  [ "$(stat -c '%U:%G %a' $lib/smart_keys)" = "root:input 2755" ] || fail "права: $(stat -c '%U:%G %a' $lib/smart_keys)"
  for program in smart_keys smart_keys_settings; do
    if ldd $lib/$program | grep 'not found'; then fail "$program: нет библиотек"; fi
  done
  if ldd $lib/smart_keys | grep -i gtk; then fail "программа связана с GTK"; fi
  for file in dictionaries/ru.skd dictionaries/en.skd grant-access; do
    [ -s $lib/$file ] || fail "нет $file"
  done
  # Обычный человек запускает программу; без рабочего стола она должна сказать именно это.
  said=$(su tester -c 'smart-keys --hidden' 2>&1) && fail "программа не заметила, что рабочего стола нет"
  echo "$said" | grep 'не найден рабочий стол' || fail "программа не запускается: $said"
}

useradd -m tester
put
check
echo "✓ установка"

# Доступ пропал — кнопка в окне настроек его возвращает.
chmod 755 $lib/smart_keys
$lib/grant-access
check
# А файлу, который может подменить кто угодно, доступ не даётся.
cp -R $lib /tmp/copy
chmod 755 /tmp/copy/smart_keys
for open in "chown tester /tmp/copy/smart_keys" "chown tester /tmp/copy" "chmod 777 /tmp/copy" "chmod 775 /tmp/copy/smart_keys"; do
  $open
  if /tmp/copy/grant-access; then fail "доступ дан чужому файлу: $open"; fi
  chown root /tmp/copy /tmp/copy/smart_keys
  chmod 755 /tmp/copy /tmp/copy/smart_keys
done
echo "✓ доступ к клавиатуре"

put
check
echo "✓ установка поверх"

drop
left=$(find / -xdev \( -path /proc -o -path /tmp -o -path /home -o -path "$PWD" -o -path /__w \) -prune -o -iname '*smart*keys*' -print)
[ -z "$left" ] || fail "после удаления осталось: $left"
echo "✓ удаление"
