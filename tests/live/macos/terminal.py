# -*- coding: utf-8 -*-
"""Живая проверка в «Терминале» macOS: чистый текст и какими кусками он дошёл.

    python3 tests/live/macos/terminal.py <pad> <папка для снимков экрана>
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from stand import Checks, Copy, K, Pad, shot, steady, wait

PAD, SHOTS = sys.argv[1], sys.argv[2]
HERE = Path(__file__).parent
check = Checks()


def read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def open_terminal(pad, folder):
    """Открывает «Терминал» с программой, которая показывает, что ей пришло."""
    out, script = folder / "chunks.json", folder / "run.command"
    script.write_text(f"#!/bin/sh\nexec '{sys.executable}' '{HERE / 'chunks.py'}' '{out}'\n", encoding="utf-8")
    script.chmod(0o755)
    subprocess.run(["open", "-a", "Terminal", str(script)], check=True)
    assert wait(lambda: read(out), 30), "терминал не ответил"
    front = wait(lambda: (f := pad.ask("frontmost"))["id"] == "com.apple.Terminal" and f, 10)
    assert front, "терминал не вышел вперёд"
    pad.target = front["pid"]
    time.sleep(1)
    return out


def scenario(pad, out):
    def line():
        return steady(lambda: read(out))

    def typed(text, lang, pause=0.03, burst=False):
        pad.select(lang)
        time.sleep(0.3)
        before = len(line()["line"])
        pad.key("left")
        pad.key("enter")
        # Стрелка — три символа, Enter — один. Пока их нет, терминал ещё не отвечает.
        assert wait(lambda: len((read(out) or line())["line"]) >= before + 4, 10), "терминал не принимает нажатия"
        start = len(line()["line"])
        pad.burst(text, lang) if burst else pad.keys(text, lang, pause)
        return line()["line"][start:]

    check("опечатки", typed("првиет, сеглдня хорошая погода ", "ru"), "привет, сегодня хорошая погода ")
    check("быстрый набор", typed("незнаю потомучто вообщем как ", "ru", 0.004), "не знаю потому что в общем как ")
    for attempt in range(1, 4):
        check(f"залпом, раз {attempt}", typed("првиет, сеглдня хорошая погода незнаю потомучто ", "ru", burst=True),
              "привет, сегодня хорошая погода не знаю потому что ")
    check("Enter", typed("скинь првиет\n", "ru"), "скинь привет\r")
    check("чужая раскладка", typed("ghbdtn rfr ltkf ", "en"), "привет как дела ")
    check("чужая раскладка залпом", typed("ghbdtn rfr ltkf ", "en", burst=True), "привет как дела ")
    check("команда не тронута", typed("git comit -m fix ; npm runn dev ", "en"), "git comit -m fix ; npm runn dev ")
    check("пароль и Enter не тронуты", typed("ghbdtn\n", "en"), "ghbdtn\r")
    before = typed("првиет ", "ru")
    pad.key("back")
    check("Backspace вернул слово", (before, line()["line"][-7:]), ("привет ", "првиет "))

    now = line()
    erased = [c for _, c in now["log"] if "\x7f" in c or "\b" in c]
    print(f"   кусков: {len(now['log'])}, со стиранием: {len(erased)}, приёмник замирал: {now['stalls']}")
    check("стирание не смешано с буквами в одном куске", [c for c in erased if c.strip("\x7f\b")], [])
    check("Enter не слипся с текстом", [c for _, c in now["log"] if "\r" in c and len(c) > 1], [])


def main():
    pad = Pad(PAD)
    with tempfile.TemporaryDirectory(prefix="smart_keys_live_") as folder:
        copy = Copy(folder)
        try:
            scenario(pad, open_terminal(pad, Path(folder)))
            shot(SHOTS, "terminal")
            check("журнал сбоев пуст", copy.crash_log(), "")
        except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
            shot(SHOTS, "terminal_failure")
            check("сценарий дошёл до конца", repr(why), "да")
        finally:
            if pad.target != pad.pid and pad.ask("frontmost")["pid"] == pad.target:
                os.kill(pad.target, 15)
            copy.close()
            pad.close()
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
