# -*- coding: utf-8 -*-
"""Доступ к клавиатуре так, как его даёт и забирает человек: переключателем в «Системных
настройках».

macOS просит для этого пароль от Mac, а его мы не знаем. Поэтому от пароля отказываемся,
узнаём из журнала macOS, на какие права он был нужен, и раздаём их всем. Годится такое только
для одноразовой машины. Нужен sudo без пароля.
"""
import re
import subprocess
import time

from stand import K, find, look, middle, push, run, running, wait

ID = "io.github.pushkintv.smartkeys"
SETTINGS, QUESTION = "MacOS/System Settings$", "universalAccessAuthWarn"
PASSWORD_WINDOW = "SecurityAgent$|coreautha$"
LIST = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"


def forget():
    """Забирает доступ командой."""
    print("  ", run("tccutil", "reset", "Accessibility", ID))


def asks_password(pad):
    return pad.ask("secure")["on"]


def refuse_password(pad):
    pad.target = pad.ask("frontmost")["pid"]
    pad.key("esc", pause=1)
    # Одно из окон с паролем клавишу Esc не замечает.
    if asks_password(pad):
        push(pad, running(PASSWORD_WINDOW), "Отменить", "Cancel")
    assert wait(lambda: not asks_password(pad), 10), "окно с паролем не закрылось"


def allow_asked():
    """Раздаёт всем права, о которых macOS спрашивала в последнюю минуту."""
    log = run("sudo", "log", "show", "--last", "1m", "--style", "compact", "--info",
              "--predicate", 'process == "authd"').splitlines()
    asked = set()
    for at, line in enumerate(log):
        # Сама security, которую мы зовём ниже, тоже спрашивает.
        question = re.search(r"Process (?!/usr/bin/security )(\S+) .*evaluates (\d+) rights", line)
        if question:
            names = [name.strip(' \t",') for name in log[at + 1:at + 1 + int(question[2])]]
            print("   просила", question[1].split("/")[-1], names)
            asked.update(names)
    for right in sorted(asked):
        run("sudo", "security", "authorizationdb", "write", right, "allow")


def without_password(pad, shots, name, act):
    """Делает то, на что macOS просит пароль."""
    for attempt in range(1, 4):
        act()
        if not wait(lambda: asks_password(pad), 6):
            return
        look(pad, shots, f"{name}_{attempt}", PASSWORD_WINDOW)
        refuse_password(pad)
        allow_asked()
    raise AssertionError("macOS всё равно просит пароль")


def switch(pad):
    """Переключатель в той же строке списка, что и название программы."""
    for pid in running(SETTINGS):
        tree = pad.ask(f"tree {pid}")
        lines = [middle(e)[1] for e in find(tree, Value="SmartKeys") if e.get("at")]
        for box in find(tree, Role="AXCheckBox"):
            if any(abs(middle(box)[1] - y) < 14 for y in lines):
                return box


def open_list(pad):
    """Список «Универсальный доступ», а в нём уже видна наша строка."""
    subprocess.run(["open", LIST], check=True)
    assert wait(lambda: switch(pad), 30, 0.5), "SmartKeys нет в списке"
    # Список ещё может сдвинуться.
    time.sleep(1.5)


def remove(pad):
    """Убирает SmartKeys из списка кнопкой «−». Пароль ей нужен тот же, что и переключателю, и
    после него уже не спросят. Строка тут же появляется снова, но с выключенным
    переключателем."""
    open_list(pad)
    x, y = middle(switch(pad))
    # Строка выделяется щелчком левее переключателя.
    K.click(x - 150, y)
    time.sleep(0.5)
    assert push(pad, running(SETTINGS), "Remove", "Удалить"), "кнопка «−» не нажимается"


def turn(pad, shots, on, name):
    """Включает или выключает SmartKeys в списке."""
    open_list(pad)
    without_password(pad, shots, name, lambda: K.click(*middle(switch(pad))))
    now = wait(lambda: (box := switch(pad)) and bool(box["Value"]) == on, 10)
    assert now, f"переключатель остался прежним: {switch(pad)}"
