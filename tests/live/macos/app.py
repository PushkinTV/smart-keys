# -*- coding: utf-8 -*-
"""Живая проверка программы, установленной из образа диска: первый запуск без разрешения,
окно настроек, набор, повторный запуск, автозапуск, выход.

    python3 tests/live/macos/app.py <pad> <папка для снимков экрана>

Меняет разрешения macOS, поэтому годится только для одноразовой машины. Нужен sudo без
пароля.
"""
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

import access
from stand import APP, PROGRAM, Checks, K, Pad, find, look, middle, run, running, shot, steady, wait

PAD, SHOTS = sys.argv[1], Path(sys.argv[2])
AGENT = Path.home() / f"Library/LaunchAgents/{access.ID}.plist"
CONFIG = Path.home() / "Library/Application Support/SmartKeys/config.json"
CMD = K.FLAG["cmd"]
check = Checks()


def copies():
    """Запущенные копии программы."""
    return running(f"^{PROGRAM}( |$)")


def window():
    """Открытое окно настроек."""
    return running(f"^{PROGRAM}_settings( |$)")


# ── Окно настроек ───────────────────────────────────────────────────────────

class Window:
    """Окно настроек глазами программы для незрячих."""

    def __init__(self, pad):
        self.pad = pad
        self.pid = (wait(window, 15) or [0])[0]
        wait(lambda: self.find(Role="AXHeading"), 15)

    def tree(self):
        return self.pad.ask(f"tree {self.pid}") if self.pid else {}

    def find(self, **want):
        return find(self.tree(), **want)

    def texts(self):
        return [e["Value"] for e in self.find(Role="AXStaticText") if isinstance(e.get("Value"), str)]

    def says(self, part):
        return any(part in t for t in self.texts())

    def is_front(self):
        return self.pad.ask("frontmost")["pid"] == self.pid

    def take_keys(self):
        """Дальше печатаем в это окно."""
        assert wait(self.is_front, 5), f"окно настроек не впереди: {self.pad.ask('frontmost')}"
        self.pad.target = self.pid

    def click(self, role, name=None):
        def fits():
            return [e for e in self.find(Role=role) if e.get("at") and name in (None, e.get("Title"), e.get("Description"))]

        found = wait(fits, 5)
        assert found, f"в окне нет {role} «{name}»"
        K.click(*middle(found[0]))
        time.sleep(0.4)

    def save(self, name):
        shot(SHOTS, name)
        (SHOTS / f"{name}.json").write_text(json.dumps(self.tree(), ensure_ascii=False, indent=1), encoding="utf-8")


TYPED, FIXED = "првиет, сеглдня ", "привет, сегодня "


def typed(pad, text=TYPED, lang="ru"):
    pad.front()
    pad.fresh(lang)
    pad.keys(text, lang, 0.03)
    return pad.text()


# ── Сценарий ────────────────────────────────────────────────────────────────

def clean():
    """Убирает всё, что могла оставить прошлая попытка, кроме журнала сбоев."""
    run("launchctl", "bootout", f"gui/{os.getuid()}/{access.ID}")
    for pid in copies() + window():
        os.kill(pid, signal.SIGKILL)
    AGENT.unlink(missing_ok=True)
    CONFIG.unlink(missing_ok=True)
    access.forget()


def first_run(pad):
    run("open", APP)
    pids = wait(copies, 15)
    check("программа запустилась", len(pids), 1)
    panel = Window(pad)
    panel.save("first_run")
    check("окно настроек открылось само", bool(panel.find(Role="AXWindow")), True)
    check("и вышло вперёд", wait(panel.is_front, 5), True)
    check("без разрешения за клавиатурой не следит", K.taps(pids[0]), [])
    check("без разрешения набор не меняется", typed(pad), TYPED)
    allow(pad, "first")
    check("разрешение дали — заработало без перезапуска", bool(wait(lambda: K.taps(pids[0]), 10)), True)
    print("   вопрос новой копии:", run("/usr/bin/time", "-p", PROGRAM, "--has-access").split())
    check("окно это заметило", wait(lambda: not panel.says("пока не видит клавиатуру"), 5), True)
    check("опечатки исправляются", typed(pad), FIXED)
    check("раскладка тоже", (typed(pad, "ghbdtn ", "en"), pad.layout()), ("привет ", "ru"))
    return pids[0]


def allow(pad, name):
    """Кнопка в окне программы, потом переключатель в настройках macOS."""
    run("open", APP)
    panel = Window(pad)
    check("окно говорит, что не видит клавиатуру", wait(lambda: panel.says("пока не видит клавиатуру"), 5), True)
    panel.click("AXButton", "Открыть настройки macOS")
    front = wait(lambda: (f := pad.ask("frontmost"))["id"] == "com.apple.systempreferences" and f, 15)
    check("открылись настройки macOS", bool(front), True)
    time.sleep(5)
    look(pad, SHOTS, f"{name}_asked", access.SETTINGS, access.QUESTION)
    access.turn(pad, SHOTS, True, f"{name}_password")
    look(pad, SHOTS, f"{name}_allowed", access.QUESTION)


def in_window(pad, main):
    """Поле «Попробуйте», сочетания клавиш и закрытие окна."""
    run("open", APP)
    panel = Window(pad)
    panel.take_keys()
    panel.save("overview")

    def field():
        return steady(lambda: (panel.find(Role="AXTextField") or [{}])[0].get("Value"))

    panel.click("AXTextField")
    pad.select("en")
    pad.keys("ghbdtn rfr ltkf ", "en", 0.04)
    check("поле «Попробуйте»", field(), "привет как дела ")
    panel.save("tried")
    for keys in "ac":
        pad.key(K.EN[keys], flags=CMD, pause=0.2)
    pad.key("back", pause=0.2)
    check("⌘A и Backspace", field() or "", "")
    pad.key(K.EN["v"], flags=CMD, pause=0.2)
    pad.key(K.EN["v"], flags=CMD, pause=0.2)
    check("⌘C и ⌘V", field(), "привет как дела " * 2)
    pad.key(K.EN["z"], flags=CMD, pause=0.2)
    check("⌘Z", field(), "привет как дела ")

    pad.key(K.EN["w"], flags=CMD, pause=0.5)
    check("⌘W закрывает окно", wait(lambda: not window(), 5), True)
    check("а программа работает", copies(), [main])
    check("и исправляет", typed(pad), FIXED)


def icon(pad, main):
    got = wait(lambda: [e for e in find(pad.ask(f"tree {main}"), Role="AXMenuBarItem") if e.get("at")], 5)
    assert got, "нет иконки в строке меню"
    return got[0]


def choose(pad, main, title):
    """Выбирает пункт в меню иконки."""
    K.click(*middle(icon(pad, main)), right=True)
    item = wait(lambda: find(pad.ask(f"tree {main}"), Role="AXMenuItem", Title=title), 5)
    assert item, f"в меню нет «{title}»"
    K.click(*middle(item[0]))


def close_window(pad, main):
    """⌘Q закрывает только окно настроек."""
    panel = Window(pad)
    panel.take_keys()
    pad.key(K.EN["q"], flags=CMD, pause=0.5)
    return bool(wait(lambda: not window(), 5)) and copies() == [main]


def second_launch(pad, main):
    for way, start in [
        ("щелчок по иконке", lambda: K.click(*middle(icon(pad, main)))),
        ("пункт меню", lambda: choose(pad, main, "Настройки…")),
        ("open", lambda: run("open", APP)),
        ("open -n", lambda: run("open", "-n", APP)),
        ("сама программа", lambda: subprocess.run([PROGRAM], timeout=10)),
    ]:
        start()
        check(f"{way}: окно открылось и вышло вперёд", wait(Window(pad).is_front, 5), True)
        check(f"{way}: копия по-прежнему одна", wait(lambda: copies() == [main], 5), True)
        check(f"{way}: ⌘Q закрывает только окно", close_window(pad, main), True)


def programs(pad):
    """Страница «Программы» и выбор файла: окно выбора показывает сама macOS."""
    run("open", APP)
    panel = Window(pad)
    panel.take_keys()
    panel.click("AXButton", "Программы")
    check("открытые программы в списке", bool(wait(lambda: panel.says("Finder"), 5)), True)
    panel.save("programs")
    panel.click("AXButton", "Добавить другую…")
    time.sleep(2)
    panel.save("choose")
    pad.key("esc", pause=1)
    check("выбор файла отменили, окно живо", bool(window()) and panel.says("Открыты сейчас"), True)
    panel.click("AXButton", "Добавить другую…")
    time.sleep(2)
    pad.select("en")
    pad.keys("textedit", "en", 0.05)
    pad.key("enter", pause=1.5)
    panel.save("chosen")
    print("   выбрали:", [t for t in panel.texts() if "TextEdit" in t])


def autostart(pad, main):
    run("open", APP)
    panel = Window(pad)
    panel.take_keys()
    panel.click("AXButton", "Общие")
    panel.save("general")
    panel.click("AXCheckBox", "Запускать вместе с macOS")
    check("запись автозапуска появилась", bool(wait(AGENT.exists, 5)), True)
    print("  ", run("plutil", "-p", AGENT))
    print("   память, КБ: программа", run("ps", "-o", "rss=", "-p", main), "окно", run("ps", "-o", "rss=", "-p", panel.pid))
    choose(pad, main, "Выход")
    check("«Выход» закрывает и программу, и окно", bool(wait(lambda: not copies() and not window(), 10)), True)
    print("   launchctl:", run("launchctl", "bootstrap", f"gui/{os.getuid()}", AGENT) or "без замечаний")
    pids = wait(copies, 15)
    check("launchd запустил программу", len(pids), 1)
    check("и она следит за клавиатурой", bool(wait(lambda: K.taps(pids[0]), 10)), True)
    time.sleep(3)
    check("окна при этом нет", window(), [])
    check("опечатки исправляются", typed(pad), FIXED)
    return pids[0]


def access_taken(pad, main):
    """Разрешение забрали, пока программа работает: печатать это мешать не должно."""
    def click():
        for _ in range(3):
            pad.click(10, 10)
            time.sleep(0.8)

    def forget_and(act):
        """О команде macOS не сообщает. Программа узнаёт о ней по первым нажатиям: они
        пропадают."""
        access.forget()
        print("   сразу после команды:", act())

    for way, take in [
        ("переключателем", lambda: access.turn(pad, SHOTS, False, "taken_password")),
        ("кнопкой «−»", lambda: access.remove(pad)),
        ("командой, потом щёлкали", lambda: forget_and(click)),
        ("командой, потом печатали", lambda: forget_and(lambda: typed(pad))),
    ]:
        take()
        start = time.time()
        check(f"доступ забрали {way}: клавиатура свободна", wait(lambda: not K.taps(main), 2, 0.02), True)
        print(f"   через {time.time() - start:.1f} с")
        check(f"доступ забрали {way}: набор как без нас", typed(pad), TYPED)
        look(pad, SHOTS, "taken", access.QUESTION)
        allow(pad, "again")
        check(f"доступ забрали {way} и вернули", bool(wait(lambda: K.taps(main), 15)) and typed(pad), FIXED)


def updated(pad, main):
    """Вышла новая версия. Подпись у неё другая, и прежнее разрешение ей не подходит."""
    choose(pad, main, "Выход")
    wait(lambda: not copies(), 10)
    run("plutil", "-replace", "CFBundleVersion", "-string", "99", APP / "Contents/Info.plist")
    run("codesign", "--force", "--sign", "-", APP)
    run("open", APP)
    main = wait(copies, 15)[0]
    allow(pad, "updated")
    check("после обновления включили снова — работает", bool(wait(lambda: K.taps(main), 15)) and typed(pad), FIXED)


def finish():
    print("настройки:", CONFIG.read_text(encoding="utf-8") if CONFIG.exists() else "файла нет")
    log = CONFIG.with_name("smart_keys_crash.log")
    check("журнал сбоев пуст", log.read_text(encoding="utf-8") if log.exists() else "", "")


def main():
    clean()
    pad = Pad(PAD)
    K.as_keyboard()
    try:
        main_pid = first_run(pad)
        in_window(pad, main_pid)
        second_launch(pad, main_pid)
        programs(pad)
        main_pid = autostart(pad, main_pid)
        access_taken(pad, main_pid)
        updated(pad, main_pid)
        finish()
    except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
        shot(SHOTS, "app_failure")
        check("сценарий дошёл до конца", repr(why), "да")
    finally:
        for pid in copies():
            os.kill(pid, 15)
        pad.close()
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
