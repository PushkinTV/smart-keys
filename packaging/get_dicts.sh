#!/usr/bin/env bash
# Кладёт в dictionaries/ готовые ru.skd и en.skd из выпуска 2.0.0: собирать их из
# исходников долго, а со временем источники меняются.
set -euo pipefail
cd "$(dirname "$0")/.."
url=https://github.com/PushkinTV/smart-keys/releases/download/v2.0.0/SmartKeys-v2.0.0-windows-x64.zip
sum=8ab1992201ec17a08b93c81dfc99ee4867a1da1cab48c6ce9e027016c3c606a1
[ -f dictionaries/ru.skd ] && [ -f dictionaries/en.skd ] && exit 0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/dicts.zip" "$url"
have=$( (sha256sum "$tmp/dicts.zip" 2>/dev/null || shasum -a 256 "$tmp/dicts.zip") | cut -d' ' -f1)
[ "$have" = "$sum" ] || { echo "архив со словарями не тот: $have" >&2; exit 1; }
if command -v unzip >/dev/null; then
  unzip -q -o "$tmp/dicts.zip" 'dictionaries/*.skd' -d "$tmp"
else
  7z x -y -o"$tmp" "$tmp/dicts.zip" 'dictionaries/*.skd' >/dev/null
fi
mv "$tmp"/dictionaries/*.skd dictionaries/
ls -l dictionaries/*.skd
