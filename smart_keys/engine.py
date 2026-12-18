"""Независимая от WinAPI машина состояний ввода (удобно тестировать в песочнице)."""
from __future__ import annotations

from dataclasses import dataclass, field
from typing import Callable

from .config import AppConfig
from .corrector import SmartCorrector
from .secrets_guard import detect_secret

WORD_BOUNDARIES = set(" \t\n\r!?)},;:")
# Точка и запятая — особый случай: в EN раскладке это 'ю' и 'б' при ошибочном вводе RU
EXTRA_WORD_CHARS = set("[];',.`~{}:\"<>")


@dataclass(frozen=True)
class Action:
    """Действие, которое должен выполнить Win32-хук."""
    kind: str  # "none" | "replace" | "warn_secret"
    backspaces: int = 0
    insert_text: str = ""
    original: str = ""
    corrected: str = ""
    reason: str = ""


@dataclass
class SessionStats:
    typos_fixed: int = 0
    layouts_fixed: int = 0
    reverts: int = 0
    auto_whitelisted: int = 0
    secrets_warned: int = 0


@dataclass
class _LastFix:
    original: str
    corrected: str
    trigger: str
    # сколько символов уже удалено/введено после исправления (0 = сразу после исправления)
    active: bool = True


class TypingEngine:
    def __init__(
        self,
        corrector: SmartCorrector,
        config: AppConfig,
        on_config_change: Callable[[AppConfig], None] | None = None,
    ) -> None:
        self.corrector = corrector
        self.config = config
        self.on_config_change = on_config_change
        self.stats = SessionStats()

        self._word_buf: list[str] = []
        self._line_buf: str = ""
        self._last_fix: _LastFix | None = None
        self._last_warned_secret: str = ""

    def reset_buffer(self) -> None:
        self._word_buf.clear()
        self._last_fix = None

    def _is_excluded(self, process_name: str | None) -> bool:
        if not process_name:
            return False
        return process_name.lower() in self.config.normalized_excluded()

    def on_char(self, ch: str, process_name: str | None = None) -> Action:
        if not self.config.enabled or self._is_excluded(process_name):
            self.reset_buffer()
            return Action("none")

        if not ch:
            return Action("none")

        # Обновляем скользящее окно строки для детектора секретов (последние 160 символов)
        if ch in ("\r", "\n"):
            self._line_buf = ""
            self._last_warned_secret = ""
        else:
            self._line_buf = (self._line_buf + ch)[-160:]

        # Любой новый обычный символ отменяет окно мгновенного отката
        self._last_fix = None

        # Проверка секретов (API-ключ, токен, карта)
        if self.config.secret_guard:
            label = detect_secret(self._line_buf)
            if label and label != self._last_warned_secret:
                self._last_warned_secret = label
                self.stats.secrets_warned += 1
                self._word_buf.clear()
                return Action("warn_secret", reason=label)

        # Разделитель слова -> пытаемся исправить накопленное слово
        if ch in (" ", "\t", "\n", "\r", "!", "?", ")", "}"):
            word = "".join(self._word_buf)
            self._word_buf.clear()
            if not word:
                return Action("none")

            fix = self.corrector.correct(
                word=word,
                user_words=self.config.normalized_user_words(),
                autocorrect=self.config.autocorrect,
                layout_switch=self.config.layout_switch,
                min_len=self.config.min_word_len,
            )
            if fix is None:
                return Action("none")

            if fix.kind == "typo":
                self.stats.typos_fixed += 1
            else:
                self.stats.layouts_fixed += 1

            self._last_fix = _LastFix(original=fix.original, corrected=fix.corrected, trigger=ch)
            # Удаляем исходное слово + только что нажатый разделитель (или заменяем до разделителя)
            return Action(
                kind="replace",
                backspaces=len(fix.original),
                insert_text=fix.corrected + ch,
                original=fix.original,
                corrected=fix.corrected,
                reason=fix.kind,
            )

        # Точка/запятая: если текущее слово целиком латиница и выглядит как русское (напр. "k.,k.") -> оставляем в буфере
        if ch in EXTRA_WORD_CHARS and all(c.isascii() for c in self._word_buf):
            if len(self._word_buf) < 40:
                self._word_buf.append(ch)
            return Action("none")

        if ch.isalpha() or ch in ("'", "-", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "_", "/", "@", ":"):
            if len(self._word_buf) < 60:
                self._word_buf.append(ch)
            else:
                self._word_buf.clear()
            return Action("none")

        # Прочие знаки препинания сбрасывают буфер
        self._word_buf.clear()
        return Action("none")

    def on_backspace(self, process_name: str | None = None) -> Action:
        if not self.config.enabled or self._is_excluded(process_name):
            self.reset_buffer()
            return Action("none")

        if self._line_buf:
            self._line_buf = self._line_buf[:-1]

        # Мгновенный откат последнего автоисправления одним нажатием Backspace
        if self._last_fix is not None and self._last_fix.active:
            fix = self._last_fix
            self._last_fix = None
            self.stats.reverts += 1
            if self.config.record_revert(fix.original):
                self.stats.auto_whitelisted += 1
            if self.on_config_change:
                self.on_config_change(self.config)
            return Action(
                kind="replace",
                backspaces=len(fix.corrected) + len(fix.trigger),
                insert_text=fix.original + fix.trigger,
                original=fix.corrected,
                corrected=fix.original,
                reason="revert",
            )

        if self._word_buf:
            self._word_buf.pop()
        return Action("none")

    def on_navigation(self) -> None:
        """Стрелки, клик мыши, Escape, Home/End, смена окна — сбрасывают буфер."""
        self.reset_buffer()
