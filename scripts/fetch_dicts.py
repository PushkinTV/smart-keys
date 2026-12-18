# -*- coding: utf-8 -*-
"""Скачивает и очищает открытые частотные словари RU (120k) и EN (50k) из hermitdave/FrequencyWords."""
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DICT_DIR = ROOT / "dictionaries"
DICT_DIR.mkdir(exist_ok=True)

BAD_JOINED_RU = {
    "потомучто", "незнаю", "хотябы", "какбудто", "вцелом", "впринципе",
    "такчто", "приэтом", "немогу", "ненадо", "небуду", "незнал", "покрайней",
}


def fetch_ru(limit: int = 120_000) -> None:
    url = "https://raw.githubusercontent.com/hermitdave/FrequencyWords/master/content/2018/ru/ru_full.txt"
    tmp = DICT_DIR / "ru_full.tmp"
    out = DICT_DIR / "ru.txt"
    print("Downloading ru_full.txt...")
    urllib.request.urlretrieve(url, tmp)
    kept = []
    with tmp.open(encoding="utf-8", errors="ignore") as f:
        for line in f:
            parts = line.strip().split()
            if len(parts) < 2 or not parts[1].isdigit():
                continue
            w, freq = parts[0].lower(), int(parts[1])
            if w in BAD_JOINED_RU or not all(("а" <= c <= "я" or c == "ё") for c in w):
                continue
            kept.append((w, freq))
            if len(kept) >= limit:
                break
    tmp.unlink(missing_ok=True)
    with out.open("w", encoding="utf-8") as f:
        for w, freq in kept:
            f.write(f"{w} {freq}\n")
    print(f"Saved {out.name}: {len(kept)} words")


def fetch_en() -> None:
    url = "https://raw.githubusercontent.com/hermitdave/FrequencyWords/master/content/2018/en/en_50k.txt"
    out = DICT_DIR / "en.txt"
    print("Downloading en_50k.txt...")
    urllib.request.urlretrieve(url, out)
    print(f"Saved {out.name}")


if __name__ == "__main__":
    fetch_ru()
    fetch_en()
    print("Done! FST caches (ru.fst, en.fst) will be built automatically on first launch.")
