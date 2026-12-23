"""Живая проверка в Linux: настоящие окна и клавиатура, которую система считает настоящей.

    sudo python3 live.py x11 ФАЙЛ_СЕАНСА /usr/lib/smart-keys/smart_keys [ПРОВЕРКА…]
    sudo python3 live.py gnome ПОЛЬЗОВАТЕЛЬ /usr/lib/smart-keys/smart_keys [ПРОВЕРКА…]

Сеанс должен быть уже запущен: X11 — через `x11_session.sh`, остальные — в виртуальной
машине через `vm.py`. Настройки берутся из временной папки.
Проверки: `text`, `editor`, `terminal` — набор текста (они же — если ничего не названо);
`window` — окно настроек и трей; `strangers` — второй пользователь компьютера; `faults` —
поломки по заказу (нужна сборка с этим признаком); остальные — в `shell.py` и `desktops`.
Код выхода 0 — всё прошло.
"""
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

from evdev import InputDevice, ecodes

import hands
import desks
from desks import wait
from hands import ALT, BACK, CAPS, CTRL, ENTER, LEFT, SHIFT
from shell import extension_new
from strangers import strangers
from window import window

HERE = Path(__file__).resolve().parent
PAD = "smart-keys-pad"


class Copy:
    """Отдельная копия программы со своими настройками."""

    def __init__(self, desk, program, *args, **config):
        self.folder = desk.folder()
        self.path = self.folder / "config.json"
        base = dict(version=2, sound_on_secret=False)
        self.path.write_text(json.dumps({**base, **config}, ensure_ascii=False), encoding="utf-8")
        os.chown(self.path, desk.user.pw_uid, desk.user.pw_gid)
        self.keyboard = desk.keyboard
        self.proc = desk.run(program, "--config", self.path, "--hidden", "--no-mutex", "--no-tray", *args)
        wait_or_close(self.has_keyboard, "программа не забрала клавиатуру", self)
        time.sleep(0.2)

    def has_keyboard(self):
        return is_taken(self.keyboard)

    def typist(self):
        """Номер клавиатурного процесса."""
        out = subprocess.run(["pgrep", "-P", str(self.proc.pid)], capture_output=True, text=True).stdout.split()
        return int(out[0])

    def config(self):
        return json.loads(self.path.read_text(encoding="utf-8"))

    def crash_log(self):
        log = self.path.with_name("smart_keys_crash.log")
        return log.read_text(encoding="utf-8") if log.exists() else ""

    def close(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            self.proc.wait(5)
        shutil.rmtree(self.folder, ignore_errors=True)


def is_taken(keyboard):
    """Забрать устройство можно только один раз: второму система откажет."""
    device = InputDevice(keyboard.device.path)
    try:
        device.grab()
        device.ungrab()
        return False
    except OSError:
        return True
    finally:
        device.close()


def wait_or_close(ready, complaint, owner):
    """Оставшись работать, программа держала бы связь с машиной, и проверка не кончилась бы."""
    try:
        wait(ready, complaint)
    except AssertionError:
        owner.close()
        raise


def settled(read):
    """Значение, когда оно перестало меняться."""
    last, same = None, 0
    while same < 4:
        time.sleep(0.1)
        now = read()
        same, last = (same + 1 if now == last else 0), now
    return last


class Pad:
    def __init__(self, desk):
        self.desk, self.keyboard = desk, desk.keyboard
        self.proc = desk.run("python3", HERE / "pad.py", PAD, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        wait_or_close(lambda: self.ask("focused"), "окно не получило фокус", self)

    def ask(self, what, field="edit"):
        self.proc.stdin.write(json.dumps({"do": what, "field": field}) + "\n")
        self.proc.stdin.flush()
        return json.loads(self.proc.stdout.readline())

    def text(self, field="edit"):
        return settled(lambda: self.ask("text", field))

    def fresh(self, lang, field="edit"):
        """Пустое поле в фокусе и нужная раскладка."""
        self.ask("fresh", field)
        self.desk.set_layout(lang)
        wait(lambda: self.ask("focused", field), "фокус ушёл из окна")
        # Стрелка: программа забывает, что было раньше; Enter — начало строки.
        self.keyboard.key(LEFT)
        self.keyboard.key(ENTER)
        time.sleep(0.15)
        self.ask("fresh", field)

    def click_start(self):
        """Щёлкает в начало текста. Где окно на экране, видно по указателю над ним."""
        width, height = screen = self.desk.screen
        for i in range(25):
            at = (width * (i % 5 + 1) // 6, height * (i // 5 + 1) // 6)
            self.ask("pointer")  # где он был раньше, неважно
            self.desk.mouse.move(*at, screen)
            over = self.ask("pointer")
            if over:
                x, y = self.ask("start")
                return self.desk.mouse.click(at[0] - over[0] + x, at[1] - over[1] + y, screen)
        raise AssertionError("указатель не нашёл окно")

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(5)


def typing(pad, check, mode):
    """То, что должно работать и в обычных программах, и в редакторах с терминалами."""
    def ok(what, got, want):
        check(f"{mode}: {what}", got, want)

    kb = pad.keyboard
    pad.fresh("ru")
    kb.keys("првиет, сеглдня хорошая погода ", "ru", 0.03)
    ok("обычный набор", pad.text(), "привет, сегодня хорошая погода ")

    text = "првиет, сеглдня хорошая погода, незнаю потомучто вообщем как "
    want = "привет, сегодня хорошая погода, не знаю потому что в общем как "
    pad.fresh("ru")
    kb.keys(text, "ru", 0.004)
    ok("быстрый набор", pad.text(), want)

    pad.fresh("ru")
    kb.burst(text, "ru")
    ok("залпом", pad.text(), want)

    pad.fresh("ru")
    kb.burst("Скинь Првиет, Маша! Првиет\nи ещё сеглдня ", "ru")
    ok("залпом с Shift и Enter", pad.text(), "Скинь Привет, Маша! Привет\nи ещё сегодня ")

    pad.fresh("ru")
    hogs = [subprocess.Popen(["sh", "-c", "while :; do :; done"]) for _ in range(2 * os.cpu_count())]
    try:
        kb.keys(text, "ru", 0.03)
        pad.text()
    finally:
        [hog.kill() for hog in hogs]
    ok("на загруженном компьютере", pad.text(), want)

    pad.fresh("en")
    kb.keys("ghbdtn rfr ltkf ", "en", 0.03)
    ok("чужая раскладка на ходу", pad.text(), "привет как дела ")

    pad.fresh("en")
    kb.burst("ghbdtn rfr ltkf ", "en")
    ok("чужая раскладка залпом", pad.text(), "привет как дела ")

    pad.fresh("ru")
    kb.keys("скинь првиет\n", "ru", 0.03)
    ok("Enter", pad.text(), "скинь привет\n")

    pad.fresh("ru")
    kb.keys("скинь првиет", "ru")
    kb.chord(SHIFT, ENTER)
    ok("Shift+Enter", pad.text(), "скинь привет\n")
    kb.keys("да", "ru")
    ok("Shift не залип", pad.text(), "скинь привет\nда")

    pad.fresh("ru")
    kb.keys("скинь првиет ", "ru")
    kb.key(BACK)
    ok("Backspace сразу после замены", pad.text(), "скинь првиет ")


def scenario(pad, copy, check):
    kb, desk = pad.keyboard, pad.desk
    pad.fresh("ru")
    kb.keys("Првиет, сеглдня хорошая погода ", "ru")
    check("опечатки настоящими клавишами", pad.text(), "Привет, сегодня хорошая погода ")

    pad.fresh("en")
    kb.keys("ghbdtn ", "en")
    check("чужая раскладка", pad.text(), "привет ")
    check("раскладка переключилась", desk.layout(), "ru")
    kb.keys("как дела ", "ru")
    check("дальше по-русски", pad.text(), "привет как дела ")

    pad.fresh("en")
    kb.keys("ghbdtn ", "en")
    time.sleep(0.2)
    kb.key(BACK)
    check("Backspace вернул слово", pad.text(), "ghbdtn ")
    check("и раскладку", desk.layout(), "en")

    pad.fresh("ru")
    kb.key(CAPS)
    kb.keys("привет сеглдня ", "ru")
    lamp = ecodes.LED_CAPSL in kb.device.leds()
    kb.key(CAPS)
    check("Caps Lock", pad.text(), "ПРИВЕТ СЕГЛДНЯ ")
    check("лампочка Caps Lock горела", lamp, True)

    pad.fresh("ru")
    kb.keys("вчера сег", "ru")
    pad.click_start()
    kb.keys("лдня ", "ru")
    check("щелчок мышью", pad.text(), "лдня вчера сег")

    pad.fresh("en")
    pad.click_start()
    kb.keys("ghbdtn ", "en")
    check("слово сразу после щелчка", pad.text(), "привет ")

    pad.fresh("ru")
    kb.keys("скинь првиет как ", "ru")
    for _ in "привет как ":
        kb.key(BACK)
    kb.keys("првиет ", "ru")
    check("набрал заново — не спорим", pad.text(), "скинь првиет ")

    pad.fresh("ru", "secret")
    kb.keys("првиет сеглдня ", "ru")
    check("поле пароля", pad.text("secret"), "првиет сеглдня ")

    pad.fresh("ru")
    kb.chord(CTRL, ALT, 25)
    kb.keys("првиет ", "ru")
    check("пауза с клавиатуры", pad.text(), "првиет ")
    wait(lambda: copy.config()["enabled"] is False, "пауза не записалась")
    kb.chord(CTRL, ALT, 25)
    kb.keys("првиет ", "ru")
    check("и снова работает", pad.text(), "првиет привет ")

    # Настройки поправили в файле руками: программа берёт их сама.
    config = copy.config()
    copy.path.write_text(json.dumps({**config, "excluded_processes": [PAD]}), encoding="utf-8")
    time.sleep(0.5)
    pad.fresh("ru")
    kb.keys("првиет ", "ru")
    check("программа в исключениях", pad.text(), "првиет ")
    copy.path.write_text(json.dumps(config), encoding="utf-8")
    time.sleep(0.5)


def plugging(pad, copy, check):
    """Подключили вторую клавиатуру и выдернули её с зажатой клавишей."""
    second = hands.Keyboard()
    wait(lambda: is_taken(second), "новую клавиатуру программа не забрала")
    pad.fresh("ru")
    second.keys("скинь првиет ", "ru")
    check("вторая клавиатура работает", pad.text(), "скинь привет ")
    pad.fresh("ru")
    second.keys("скинь пр", "ru")
    second.send(hands.KEYS["ru"]["в"][0], True)
    second.unplug()
    time.sleep(1)
    check("отключённая клавиатура ничего не повторяет", pad.text(), "скинь прв")
    pad.fresh("ru")
    pad.keyboard.keys("скинь првиет ", "ru")
    check("первая работает дальше", pad.text(), "скинь привет ")


def surviving(pad, copy, check):
    """Клавиатурный процесс умирает по-разному, а печатать можно дальше."""
    kb = pad.keyboard
    key = hands.KEYS["ru"]["о"][0]
    for what, kill in [("убит", signal.SIGKILL), ("остановлен", signal.SIGSTOP)]:
        pad.fresh("ru")
        kb.keys("скинь ", "ru")
        kb.send(key, True)
        time.sleep(0.05)
        os.kill(copy.typist(), kill)
        time.sleep(0.1)
        kb.send(key, False)
        time.sleep(1)
        check(f"{what} с зажатой клавишей: ничего не залипло", pad.text(), "скинь о")
        wait(copy.has_keyboard, "после сбоя программа не вернулась")
        time.sleep(0.3)
        pad.fresh("ru")
        kb.keys("скинь првиет ", "ru")
        check(f"{what}: запустился заново", pad.text(), "скинь привет ")


def faults(pad, copy, check):
    """Поломки по заказу — если программа собрана с `--features faults`."""
    kb = pad.keyboard
    pad.fresh("ru")
    kb.keys("скинь прв", "ru")
    kb.key(183)
    kb.keys("иет првиет ", "ru")
    check("сбой в решении: печатать можно", pad.text(), "скинь првиет привет ")
    check("место сбоя в журнале", "typist.rs" in copy.crash_log(), True)
    pad.fresh("ru")
    started = time.monotonic()
    kb.key(184, pause=0)
    wait(lambda: not copy.has_keyboard(), "зависшая программа не отдала клавиатуру", 5)
    check("зависла: клавиатура вернулась за 3 с", time.monotonic() - started < 3, True)
    kb.keys("да", "ru")
    check("и печатает", pad.text(), "да")
    wait(copy.has_keyboard, "после зависания программа не вернулась")


def terminal(desk, copy, check):
    """Терминал читает ввод кусками: стирание, буквы и Enter должны приходить порознь."""
    keyboard, ear, hasty = desk.keyboard, hands.Ear(), []
    chunks = copy.folder / "chunks.json"
    window = desk.run(*desk.terminal, "python3", HERE / "console.py", chunks)

    def read():
        return json.loads(chunks.read_text(encoding="utf-8"))

    def typed(text, lang, pause=0.03, how=keyboard.keys):
        desk.set_layout(lang)
        time.sleep(0.05)
        keyboard.key(ENTER)
        before = len(settled(read)["line"])
        ear.presses.clear()
        if how == keyboard.burst:
            how(text, lang)
        else:
            how(text, lang, pause)
        line = settled(read)["line"][before:]
        hasty.extend(ear.hasty())
        return line

    def ok(what, got, want):
        check(f"терминал: {what}", got, want)

    try:
        wait(chunks.exists, "терминал не открылся")
        # Программа в терминале запускается раньше, чем его окно получает клавиатуру. Не каждый
        # терминал скажет, что она у него уже была, поэтому ждём не дольше 5 с.
        end = time.monotonic() + 5
        while not read()["focused"] and time.monotonic() < end:
            time.sleep(0.05)
        if not read()["focused"]:
            print("   …  терминал: не сказал, что клавиатура у него")
        time.sleep(0.5)
        ok("опечатки", typed("првиет, сеглдня хорошая погода ", "ru"), "привет, сегодня хорошая погода ")
        ok("быстрый набор", typed("незнаю потомучто вообщем как ", "ru", 0.004), "не знаю потому что в общем как ")
        ok("залпом", typed("првиет, сеглдня хорошая погода незнаю потомучто ", "ru", how=keyboard.burst),
           "привет, сегодня хорошая погода не знаю потому что ")
        ok("Enter", typed("скинь првиет\n", "ru"), "скинь привет\r")
        ok("Enter залпом", typed("скинь првиет\n", "ru", how=keyboard.burst), "скинь привет\r")
        ok("чужая раскладка", typed("ghbdtn rfr ltkf ", "en"), "привет как дела ")
        ok("команда не тронута", typed("git comit -m fix ; npm runn dev ", "en"), "git comit -m fix ; npm runn dev ")
        ok("пароль и Enter не тронуты", typed("ghbdtn\n", "en"), "ghbdtn\r")
        before = len(settled(read)["line"])
        desk.set_layout("ru")
        keyboard.keys("првиет ", "ru", 0.03)
        settled(read)
        hasty.extend(ear.hasty())
        keyboard.key(BACK)
        ok("Backspace вернул слово", settled(read)["line"][before:], "првиет ")
        ok("между стиранием, буквами и Enter есть пауза", hasty + ear.hasty(), [])
        # Терминал на занятой машине может проспать любую паузу, но не через раз.
        log = [chunk for _, chunk in read()["log"]]
        mixed = [c for c in log if "\x7f" in c and c.strip("\x7f") or "\r" in c and len(c) > 1]
        if mixed:
            print(f"   …  терминал: опоздал, и куски слиплись: {mixed}")
        ok("куски приходят порознь", len(mixed) * 2 < len(re.findall("\x7f+", "".join(log))), True)
    finally:
        # Вместе с программой внутри: прежний терминал GNOME показывает окно из другого процесса.
        subprocess.run(["pkill", "-f", str(chunks)])
        window.wait(5)


def main():
    desk = desks.find(*sys.argv[1:3])
    program, wanted = sys.argv[3], sys.argv[4:]
    failed, passed = [], []

    def shot():
        # Число сбоев — чтобы снимок с открытыми окнами не затёрло снимком, где их уже нет.
        desk.shot(f"failed-{time.strftime('%H%M%S')}-{len(failed)}")

    desks.on_trouble.append(shot)

    def check(what, got, want):
        ok = got == want
        (passed if ok else failed).append(what)
        print(f"{'  ok ' if ok else 'СБОЙ '} {what}" + ("" if ok else f": {got!r} вместо {want!r}"), flush=True)
        if not ok:
            shot()

    def attempt(what, act):
        try:
            act()
        except Exception as why:  # noqa: BLE001 — сбой сценария тоже сбой проверки
            check(f"{what}: сценарий дошёл до конца", repr(why), "да")

    def one(config, parts):
        """Копия программы, окно и все эти проверки в нём."""
        copy, pad = Copy(desk, program, **config), None
        try:
            pad = Pad(desk)
            for part in parts:
                part(pad, copy=copy, check=check)
        finally:
            pad and pad.close()
            copy.close()

    def text(mode):
        return lambda pad, copy, check: typing(pad, check, mode)

    def quiet(_pad, copy, check):
        check("журнал сбоев пуст", copy.crash_log(), "")

    def in_terminal():
        copy = Copy(desk, program)
        try:
            terminal(desk, copy, check)
            quiet(None, copy, check)
        finally:
            copy.close()

    editor = dict(prose_only_processes=[PAD])
    everything = {
        "text": lambda: one({}, [text("обычная программа"), scenario, plugging, surviving, quiet]),
        "editor": lambda: one(editor, [text("редактор"), quiet]),
        "terminal": in_terminal,
        "window": lambda: window(desk, program, check, Pad, is_taken),
        "strangers": lambda: strangers(desk, program, check, Copy, is_taken),
        "faults": lambda: one({}, [faults]),
        **{act.__name__: lambda act=act: act(desk, program, check, Copy, Pad, is_taken)
           for act in (extension_new, *desk.own)},
    }
    special = [act.__name__ for act in desk.own]
    for name in wanted or ["text", "editor", "terminal"]:
        for one_of in special if name == "own" else [name]:
            attempt(one_of, everything[one_of])
    print(f"прошло {len(passed)}, не прошло {len(failed)}")
    return bool(failed)


sys.exit(main())
