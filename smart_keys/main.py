"""Точка входа SmartKeys."""
from __future__ import annotations

import threading
import winsound
from pathlib import Path

from .config import load_config, save_config
from .corrector import load_default_corrector
from .engine import TypingEngine
from .tray import TrayApp
from .win_hook import KeyboardHook

ROOT = Path(__file__).resolve().parent.parent
CONFIG_PATH = ROOT / "config.json"
DICT_DIR = ROOT / "dictionaries"


def main() -> None:
    cfg = load_config(CONFIG_PATH)
    corrector = load_default_corrector(DICT_DIR)
    engine = TypingEngine(corrector, cfg, on_config_change=lambda c: save_config(c, CONFIG_PATH))

    hook_holder: list[KeyboardHook] = []

    def on_exit() -> None:
        if hook_holder:
            hook_holder[0].stop()

    tray = TrayApp(cfg, CONFIG_PATH, engine.stats, on_save=lambda c: save_config(c, CONFIG_PATH), on_exit=on_exit)

    def on_secret_warn(label: str) -> None:
        try:
            winsound.MessageBeep(winsound.MB_ICONEXCLAMATION)
        except Exception:
            pass
        tray.notify_secret(label)

    hook = KeyboardHook(engine, on_secret_warn=on_secret_warn)
    hook_holder.append(hook)

    t = threading.Thread(target=hook.run_forever, name="SmartKeysHook", daemon=True)
    t.start()
    tray.run()


if __name__ == "__main__":
    main()
