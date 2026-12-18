"""Системный трей (pystray + Pillow) с аварийной паузой и уведомлениями."""
from __future__ import annotations

import os
from pathlib import Path
from typing import Callable

import pystray
from PIL import Image, ImageDraw
from pystray import MenuItem as Item

from .config import AppConfig
from .engine import SessionStats


def _make_icon(color: str) -> Image.Image:
    img = Image.new("RGBA", (64, 64), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((6, 14, 58, 50), radius=10, fill=color, outline="#ffffff", width=3)
    # Имитация клавиш
    for x in (14, 26, 38):
        d.rectangle((x, 22, x + 8, 30), fill="#ffffff")
    d.rectangle((18, 36, 46, 42), fill="#ffffff")
    return img


class TrayApp:
    def __init__(
        self,
        config: AppConfig,
        config_path: Path,
        stats: SessionStats,
        on_save: Callable[[AppConfig], None],
        on_exit: Callable[[], None],
    ) -> None:
        self.config = config
        self.config_path = config_path
        self.stats = stats
        self.on_save = on_save
        self.on_exit = on_exit
        self._img_on = _make_icon("#16a34a")
        self._img_off = _make_icon("#64748b")
        self.icon = pystray.Icon(
            "SmartKeys",
            self._img_on if config.enabled else self._img_off,
            "SmartKeys — активен" if config.enabled else "SmartKeys — пауза",
            menu=self._build_menu(),
        )

    def _build_menu(self) -> pystray.Menu:
        return pystray.Menu(
            Item("Включено", self._toggle_enabled, checked=lambda _: self.config.enabled),
            pystray.Menu.SEPARATOR,
            Item("Автокоррекция RU/EN", self._toggle_autocorrect, checked=lambda _: self.config.autocorrect),
            Item("Автопереключение раскладки", self._toggle_layout, checked=lambda _: self.config.layout_switch),
            Item("Защита от утечки ключей", self._toggle_secret, checked=lambda _: self.config.secret_guard),
            pystray.Menu.SEPARATOR,
            Item(self._stats_label, lambda *_: None, enabled=False),
            Item("Открыть config.json", self._open_config),
            Item("Выход", self._quit),
        )

    def _stats_label(self, _item) -> str:
        s = self.stats
        return f"Исправлено: {s.typos_fixed} | Раскладка: {s.layouts_fixed} | Откатов: {s.reverts}"

    def _refresh(self) -> None:
        self.icon.icon = self._img_on if self.config.enabled else self._img_off
        self.icon.title = "SmartKeys — активен" if self.config.enabled else "SmartKeys — пауза"
        self.icon.update_menu()
        self.on_save(self.config)

    def _toggle_enabled(self, *_):
        self.config.enabled = not self.config.enabled
        self._refresh()

    def _toggle_autocorrect(self, *_):
        self.config.autocorrect = not self.config.autocorrect
        self._refresh()

    def _toggle_layout(self, *_):
        self.config.layout_switch = not self.config.layout_switch
        self._refresh()

    def _toggle_secret(self, *_):
        self.config.secret_guard = not self.config.secret_guard
        self._refresh()

    def _open_config(self, *_):
        if self.config_path.exists():
            os.startfile(str(self.config_path))

    def notify_secret(self, label: str) -> None:
        try:
            self.icon.notify(f"Похоже, вы вводите секрет: {label}", title="SmartKeys — внимание")
        except Exception:
            pass

    def _quit(self, *_):
        self.icon.stop()
        self.on_exit()

    def run(self) -> None:
        self.icon.run()
