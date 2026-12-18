"""Геометрия клавиатур QWERTY / ЙЦУКЕН и конвертация раскладки."""
from __future__ import annotations

import math

_EN_ROWS = [
    "`1234567890-=",
    "qwertyuiop[]\\",
    "asdfghjkl;'",
    "zxcvbnm,./",
]

_RU_ROWS = [
    "ё1234567890-=",
    "йцукенгшщзхъ\\",
    "фывапролджэ",
    "ячсмитьбю.",
]

# Таблицы перевода раскладки (включая знаки, которые в RU являются буквами)
_EN_CHARS = "`qwertyuiop[]asdfghjkl;'zxcvbnm,."
_RU_CHARS = "ёйцукенгшщзхъфывапролджэячсмитьбю"

EN_TO_RU: dict[str, str] = {}
RU_TO_EN: dict[str, str] = {}

for e, r in zip(_EN_CHARS, _RU_CHARS):
    EN_TO_RU[e] = r
    RU_TO_EN[r] = e
    RU_TO_EN[r.upper()] = e.upper() if e.isalpha() else e

_EN_SHIFT_PAIRS = [("~", "Ё"), ("{", "Х"), ("}", "Ъ"), (":", "Ж"), ('"', "Э"), ("<", "Б"), (">", "Ю")]
for e_up, r_up in _EN_SHIFT_PAIRS:
    EN_TO_RU[e_up] = r_up
    RU_TO_EN[r_up] = e_up

for e, r in zip(_EN_CHARS, _RU_CHARS):
    if e.isalpha():
        EN_TO_RU[e.upper()] = r.upper()

# Координаты клавиш (с учётом реального смещения рядов)
_ROW_OFFSETS = [0.0, 0.5, 0.75, 1.25]


def _build_coords(rows: list[str]) -> dict[str, tuple[float, float]]:
    coords: dict[str, tuple[float, float]] = {}
    for y, (row, offset) in enumerate(zip(rows, _ROW_OFFSETS)):
        for x, ch in enumerate(row):
            coords[ch] = (x + offset, float(y))
    return coords


EN_COORDS = _build_coords(_EN_ROWS)
RU_COORDS = _build_coords(_RU_ROWS)


def key_distance(c1: str, c2: str, lang: str) -> float:
    """Евклидово расстояние между клавишами на физической клавиатуре."""
    a, b = c1.lower(), c2.lower()
    if a == b:
        return 0.0
    coords = RU_COORDS if lang == "ru" else EN_COORDS
    p1 = coords.get(a)
    p2 = coords.get(b)
    if p1 is None or p2 is None:
        return 3.0
    return math.hypot(p1[0] - p2[0], p1[1] - p2[1])


def is_adjacent(c1: str, c2: str, lang: str) -> bool:
    """Возвращает True, если клавиши соседние (включая диагональ)."""
    return 0.0 < key_distance(c1, c2, lang) <= 1.35


def switch_layout(text: str, to_lang: str) -> str:
    """Переводит слово между EN и RU раскладками с сохранением регистра."""
    mapping = EN_TO_RU if to_lang == "ru" else RU_TO_EN
    return "".join(mapping.get(ch, ch) for ch in text)


def detect_script(word: str) -> str:
    """Возвращает 'ru', 'en', 'mixed' или 'other'."""
    has_ru = False
    has_en = False
    for ch in word.lower():
        if "а" <= ch <= "я" or ch == "ё":
            has_ru = True
        elif "a" <= ch <= "z":
            has_en = True
    if has_ru and not has_en:
        return "ru"
    if has_en and not has_ru:
        return "en"
    if has_ru and has_en:
        return "mixed"
    return "other"


def preserve_case(source: str, target: str) -> str:
    """Переносит регистр с исходного слова на исправленное (Title / UPPER / lower)."""
    if not source or not target:
        return target
    if source.isupper() and len(source) > 1:
        return target.upper()
    if source[0].isupper():
        return target[0].upper() + target[1:].lower()
    return target.lower()
