"""Конфигурация, исключения приложений и пользовательский белый список."""
from __future__ import annotations

import json
from dataclasses import asdict, dataclass, field
from pathlib import Path

DEFAULT_EXCLUDED_PROCESSES = [
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "conhost.exe",
    "mintty.exe",
    "bash.exe",
    "wsl.exe",
    "code.exe",
    "pycharm64.exe",
    "idea64.exe",
    "cursor.exe",
    "antigravity.exe",
    "keepass.exe",
    "keepassxc.exe",
    "bitwarden.exe",
    "1password.exe",
]


@dataclass
class AppConfig:
    enabled: bool = True
    autocorrect: bool = True
    layout_switch: bool = True
    secret_guard: bool = True
    auto_whitelist_after: int = 2
    min_word_len: int = 3
    excluded_processes: list[str] = field(default_factory=lambda: list(DEFAULT_EXCLUDED_PROCESSES))
    user_words: list[str] = field(default_factory=list)
    revert_counts: dict[str, int] = field(default_factory=dict)

    def normalized_excluded(self) -> set[str]:
        return {p.lower().strip() for p in self.excluded_processes if p.strip()}

    def normalized_user_words(self) -> set[str]:
        return {w.lower().strip() for w in self.user_words if w.strip()}

    def record_revert(self, word: str) -> bool:
        """Увеличивает счётчик откатов слова. Возвращает True, если слово попало в белый список."""
        key = word.lower().strip()
        if not key or key in self.normalized_user_words():
            return False
        count = self.revert_counts.get(key, 0) + 1
        self.revert_counts[key] = count
        if count >= self.auto_whitelist_after:
            self.user_words.append(key)
            return True
        return False


def load_config(path: Path) -> AppConfig:
    if not path.exists():
        cfg = AppConfig()
        save_config(cfg, path)
        return cfg
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
        known = {f for f in AppConfig.__dataclass_fields__}
        filtered = {k: v for k, v in raw.items() if k in known}
        return AppConfig(**filtered)
    except Exception:
        return AppConfig()


def save_config(cfg: AppConfig, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(asdict(cfg), ensure_ascii=False, indent=2), encoding="utf-8")
    tmp.replace(path)
