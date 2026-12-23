# -*- coding: utf-8 -*-
"""Первый запуск скачанной программы в русской macOS. Платной подписи Apple у программы нет,
поэтому сначала macOS её не пускает. Идём тем же путём, что и человек: отказ → «Системные
настройки» → «Все равно открыть» → пароль администратора. Пароля мы не знаем, поэтому от него
отказываемся, снимаем с программы пометку «скачано» и продолжаем с доступа к клавиатуре.

    python3 tests/live/macos/gatekeeper.py <pad> <папка для снимков экрана>

Меняет язык системы на русский и разрешения macOS, поэтому годится только для одноразовой
машины. Нужен sudo без пароля.
"""
import os
import subprocess
import sys
import time
import uuid

import access
from stand import APP, PROGRAM, Checks, K, Pad, find, look, push, run, running, shot, wait

PAD, SHOTS = sys.argv[1], sys.argv[2]
REFUSAL = "CoreServicesUIAgent$"
OPEN_ANYWAY = "Все равно открыть", "Всё равно открыть", "Open Anyway"
SECURITY = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"
check = Checks()


def copies():
    return running(f"^{PROGRAM}( |$)")


def window():
    return running(f"^{PROGRAM}_settings( |$)")


def open_anyway(pad):
    """Отказ и разрешение в настройках, до самого пароля."""
    # `open` ждёт, пока человек не закроет отказ.
    opening = subprocess.Popen(["open", APP])
    time.sleep(6)
    seen = look(pad, SHOTS, "gate_1_refused", REFUSAL)
    # Сам процесс macOS создаёт, но не даёт ему начаться.
    check("скачанную программу macOS сразу не пускает", window(), [])
    check("отказ закрывается", push(pad, seen, "Готово", "Done", "OK"), True)
    opening.wait(20)

    run("open", SECURITY)
    time.sleep(6)
    seen = look(pad, SHOTS, "gate_2_settings", access.SETTINGS)
    check("в настройках есть кнопка", push(pad, seen, *OPEN_ANYWAY), True)
    time.sleep(4)
    seen = look(pad, SHOTS, "gate_3_again", REFUSAL)
    check("macOS переспрашивает", push(pad, seen, *OPEN_ANYWAY), True)
    check("и просит пароль", wait(lambda: access.asks_password(pad), 10), True)
    look(pad, SHOTS, "gate_4_password", access.PASSWORD_WINDOW)
    access.refuse_password(pad)


def typed(pad):
    pad.fresh("ru")
    pad.keys("првиет ", "ru", 0.03)
    return pad.text()


def allow_access(pad):
    """Доступ к клавиатуре: кнопка в окне программы и переключатель в настройках macOS."""
    check("кнопка в окне SmartKeys", wait(lambda: push(pad, window(), "Открыть настройки macOS"), 15, 0.5), True)
    box = wait(lambda: access.switch(pad), 30, 0.5)
    look(pad, SHOTS, "access_1_asked", access.SETTINGS, access.QUESTION)
    check("SmartKeys есть в списке, переключатель выключен", box and box["Value"], 0)
    access.turn(pad, SHOTS, True, "access_2_password")
    check("переключатель включили — заработало само", bool(wait(lambda: K.taps(copies()[0]), 15)), True)
    look(pad, SHOTS, "access_3_allowed", access.SETTINGS, access.QUESTION, f"^{PROGRAM}_settings")
    # Вопрос macOS мог остаться под окном настроек.
    for pid in running(access.QUESTION):
        for button in find(pad.ask(f"tree {pid}"), Role="AXButton"):
            if button.get("Title") and "астройки" not in button["Title"]:
                print("   остался вопрос macOS, нажимаем", button["Title"], push(pad, [pid], button["Title"]))
                time.sleep(3)
    check("исправляет", typed(pad), "привет ")


def main():
    run("defaults", "write", "-g", "AppleLanguages", "-array", "ru-RU", "en-US")
    run("defaults", "write", "-g", "AppleLocale", "ru_RU")
    # Окна с отказом показывает служба, которая уже запущена по-английски.
    run("launchctl", "kickstart", "-k", f"gui/{os.getuid()}/com.apple.coreservices.uiagent")
    run("killall", "System Settings")
    access.forget()
    # 0181 ставит Finder, когда программу из скачанного образа перетащили в «Программы».
    mark = f"0181;{int(time.time()):x};Safari;{uuid.uuid4()}"
    run("xattr", "-r", "-w", "com.apple.quarantine", mark, APP)
    print("оценка macOS:", run("spctl", "--assess", "--type", "execute", "-vv", APP))
    pad = Pad(PAD)
    K.as_keyboard()
    try:
        assert not copies(), "программа уже запущена: чистого первого запуска не выйдет"
        open_anyway(pad)
        run("xattr", "-dr", "com.apple.quarantine", APP)
        run("open", APP)
        check("без пометки «скачано» открывается сразу", len(wait(window, 20)), 1)
        allow_access(pad)
    except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
        shot(SHOTS, "gate_failure")
        check("сценарий дошёл до конца", repr(why), "да")
    finally:
        for pid in copies():
            os.kill(pid, 15)
        pad.close()
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
