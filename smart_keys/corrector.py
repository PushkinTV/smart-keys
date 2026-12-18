"""Быстрый корректор опечаток (SymSpell + взвешенный Дамерау–Левенштейн по геометрии клавиш)."""
from __future__ import annotations

import math
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

from .keyboard_geo import detect_script, is_adjacent, preserve_case, switch_layout

# Максимальная взвешенная стоимость, выше которой мы НЕ правим слово (защита от ложных срабатываний)
MAX_COST_SHORT = 0.85   # длина 3–4 (только перестановка или соседняя клавиша)
MAX_COST_MEDIUM = 1.45  # длина 5–6
MAX_COST_LONG = 1.85    # длина 7+


@dataclass(frozen=True)
class Correction:
    original: str
    corrected: str
    kind: str  # "typo" | "layout"


def weighted_damerau(a: str, b: str, lang: str) -> float:
    """Взвешенное расстояние Дамерау–Левенштейна с учётом раскладки клавиатуры."""
    la, lb = len(a), len(b)
    if a == b:
        return 0.0
    if abs(la - lb) > 2:
        return 99.0

    # dp[i][j] = стоимость превращения a[:i] в b[:j]
    dp = [[0.0] * (lb + 1) for _ in range(la + 1)]
    for i in range(1, la + 1):
        dp[i][0] = float(i)
    for j in range(1, lb + 1):
        dp[0][j] = float(j)

    for i in range(1, la + 1):
        ca = a[i - 1]
        for j in range(1, lb + 1):
            cb = b[j - 1]
            if ca == cb:
                sub_cost = 0.0
            elif lang == "ru" and {ca, cb} == {"е", "ё"}:
                sub_cost = 0.1
            elif is_adjacent(ca, cb, lang):
                sub_cost = 0.65
            else:
                sub_cost = 1.5

            # Двойное случайное нажатие той же клавиши (приввет -> привет) стоит дешевле
            del_cost = 0.7 if (i > 1 and a[i - 1] == a[i - 2]) else 1.0
            ins_cost = 0.95

            best = min(
                dp[i - 1][j] + del_cost,
                dp[i][j - 1] + ins_cost,
                dp[i - 1][j - 1] + sub_cost,
            )
            # Перестановка двух соседних букв (првиет -> привет)
            if i > 1 and j > 1 and ca == b[j - 2] and a[i - 2] == cb:
                best = min(best, dp[i - 2][j - 2] + 0.55)
            dp[i][j] = best

    return dp[la][lb]


class SymSpellIndex:
    """Лёгкий индекс удалений (до 2 символов) для одного языка."""

    def __init__(self, lang: str, max_dist: int = 2) -> None:
        self.lang = lang
        self.max_dist = max_dist
        self.words: dict[str, int] = {}
        self.deletes: dict[str, list[str]] = defaultdict(list)

    def add_word(self, word: str, freq: int) -> None:
        w = word.lower().strip()
        if not w or len(w) < 2:
            return
        prev = self.words.get(w, 0)
        if freq <= prev and prev > 0:
            return
        is_new = prev == 0
        self.words[w] = max(freq, 1)
        if is_new and len(w) >= 3:
            for d in self._edits(w, 1 if len(w) <= 4 else self.max_dist):
                self.deletes[d].append(w)

    def load_file(self, path: Path, limit: int = 60_000) -> int:
        if not path.exists():
            return 0
        loaded = 0
        with path.open("r", encoding="utf-8", errors="ignore") as f:
            for line in f:
                parts = line.strip().split()
                if not parts:
                    continue
                word = parts[0].lower()
                freq = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else 1
                self.add_word(word, freq)
                loaded += 1
                if loaded >= limit:
                    break
        return loaded

    def _edits(self, word: str, dist: int) -> set[str]:
        results: set[str] = set()
        if dist <= 0 or len(word) <= 1:
            return results
        frontier = {word}
        for _ in range(dist):
            nxt: set[str] = set()
            for item in frontier:
                if len(item) <= 2:
                    continue
                for i in range(len(item)):
                    cand = item[:i] + item[i + 1 :]
                    if cand not in results:
                        results.add(cand)
                        nxt.add(cand)
            frontier = nxt
        return results

    def contains(self, word: str) -> bool:
        return word.lower() in self.words

    def best_match(self, word: str) -> tuple[str, float, int] | None:
        w = word.lower()
        if w in self.words:
            return (w, 0.0, self.words[w])
        if len(w) < 3:
            return None

        max_d = 1 if len(w) <= 4 else self.max_dist
        candidates: set[str] = set()
        if w in self.deletes:
            candidates.update(self.deletes[w])
        for d in self._edits(w, max_d):
            if d in self.words:
                candidates.add(d)
            if d in self.deletes:
                candidates.update(self.deletes[d])

        if not candidates:
            return None

        max_cost = MAX_COST_SHORT if len(w) <= 4 else (MAX_COST_MEDIUM if len(w) <= 6 else MAX_COST_LONG)
        best: tuple[str, float, int] | None = None
        best_score = 1e9

        for cand in candidates:
            if abs(len(cand) - len(w)) > 2:
                continue
            cost = weighted_damerau(w, cand, self.lang)
            if cost > max_cost:
                continue
            freq = self.words[cand]
            # Комбинированный скор: чем ниже, тем лучше. Частота работает как мягкий тай-брейкер.
            score = cost - 0.035 * math.log10(freq + 1)
            if score < best_score:
                best_score = score
                best = (cand, cost, freq)
        return best


class SmartCorrector:
    """Объединяет RU/EN словари, белый список и автопереключение раскладки."""

    def __init__(self, ru_index: SymSpellIndex, en_index: SymSpellIndex) -> None:
        self.ru = ru_index
        self.en = en_index

    def correct(
        self,
        word: str,
        user_words: set[str],
        autocorrect: bool = True,
        layout_switch: bool = True,
        min_len: int = 3,
    ) -> Correction | None:
        if not word or len(word) < min_len:
            return None
        # Не трогаем аббревиатуры (API, МЭИ), слова с цифрами, дефисами/подчёркиваниями и слэшами
        if word.isupper() and len(word) >= 2:
            return None
        if any(ch.isdigit() or ch in "_/@\\:" for ch in word):
            return None

        low = word.lower()
        if low in user_words:
            return None

        script = detect_script(word)
        if script not in ("ru", "en"):
            # Возможна случайная раскладка EN->RU со знаками вроде [ ] ; ' , . (напр. "ghbdtn" или "[jhjij")
            if layout_switch and any(ch in "[];',.`" for ch in word):
                alt_ru = switch_layout(low, "ru")
                if alt_ru in self.ru.words and alt_ru.isalpha():
                    return Correction(word, preserve_case(word, alt_ru), "layout")
            return None

        primary = self.ru if script == "ru" else self.en
        secondary = self.en if script == "ru" else self.ru
        other_lang = "en" if script == "ru" else "ru"

        # 1. Слово уже есть в основном словаре — не трогаем!
        if primary.contains(low):
            return None

        # 2. Проверяем, не набрано ли слово в неправильной раскладке (точное совпадение в другом словаре)
        if layout_switch:
            switched = switch_layout(low, other_lang)
            if switched.isalpha() and secondary.contains(switched):
                # Если в другом словаре слово точно существует, а в текущем нет — меняем раскладку
                return Correction(word, preserve_case(word, switched), "layout")

        # 3. Автокоррекция опечатки в текущем языке
        if autocorrect:
            match = primary.best_match(low)
            if match is not None:
                cand, _cost, _freq = match
                if cand != low:
                    return Correction(word, preserve_case(word, cand), "typo")

        return None


def load_default_corrector(dict_dir: Path) -> SmartCorrector:
    ru = SymSpellIndex("ru", max_dist=2)
    en = SymSpellIndex("en", max_dist=2)
    ru.load_file(dict_dir / "ru.txt", limit=60_000)
    en.load_file(dict_dir / "en.txt", limit=50_000)
    return SmartCorrector(ru, en)
