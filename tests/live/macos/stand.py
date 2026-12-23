# -*- coding: utf-8 -*-
"""Общее для живых проверок: окно для набора, отдельная копия программы, счёт ошибок."""
import json
import os
import signal
import subprocess
import sys
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
import keys as K  # noqa: E402

# Проверяем программу такой, какой её получит человек: из образа диска, в «Программах».
APP = Path("/Applications/SmartKeys.app")
PROGRAM = APP / "Contents/MacOS/smart_keys"
LAYOUTS = {"en": "com.apple.keylayout.ABC", "en-us": "com.apple.keylayout.US",
           "ru": "com.apple.keylayout.RussianWin", "ru-apple": "com.apple.keylayout.Russian"}
SHIFT = K.FLAG["shift"]


class LostFocus(Exception):
    pass


class Checks:
    def __init__(self):
        self.failed = []

    def __call__(self, what, got, want):
        ok = got == want
        print(f"{'  ok ' if ok else 'СБОЙ '} {what}" + ("" if ok else f": {got!r} вместо {want!r}"), flush=True)
        if not ok:
            self.failed.append(what)

    def finish(self):
        print("ВСЁ ПРОШЛО" if not self.failed else f"НЕ ПРОШЛО: {len(self.failed)}")
        return bool(self.failed)


def wait(condition, seconds=10, step=0.1):
    """Ждёт, пока условие не выполнится; возвращает последний ответ."""
    end = time.time() + seconds
    while not (got := condition()) and time.time() < end:
        time.sleep(step)
    return got


def steady(read, same=4, step=0.1):
    """Читает, пока ответ не перестанет меняться."""
    last, count = None, 0
    while count < same:
        time.sleep(step)
        now = read()
        count = count + 1 if now == last else 0
        last = now
    return last


class Pad:
    """Окно с обычным полем и полем пароля. Печатаем, только пока впереди оно — или та
    программа, которую назвали сами."""

    def __init__(self, program):
        self.proc = subprocess.Popen([program], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, text=True)
        self.target = None
        self.pid = self.ask("read")["pid"]
        self.enable("en", "ru")
        self.front()

    def ask(self, line):
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        return json.loads(self.proc.stdout.readline())

    def enable(self, *langs):
        """Включает в настройках macOS только эти раскладки."""
        for lang, name in sorted(LAYOUTS.items(), key=lambda item: item[0] not in langs):
            self.ask(f"{'enable' if lang in langs else 'disable'} {name}")
        time.sleep(1)

    def front(self):
        self.target = self.pid
        self.ask("front")
        assert wait(lambda: self.ask("read")["front"], 5), "окно не вышло вперёд"

    def mine_or_stop(self):
        now = self.ask("frontmost")
        if now["pid"] != self.target:
            raise LostFocus(f"впереди чужая программа: {now}")

    def select(self, lang):
        got = self.ask(f"select {LAYOUTS[lang]}")
        assert "error" not in got, got
        assert wait(lambda: self.ask("read")["layout"] == LAYOUTS[lang], 3), "раскладка не включилась"

    def fresh(self, lang, box="text"):
        """Пустое поле в фокусе и нужная раскладка."""
        if not self.ask("read")["front"]:
            self.front()
        self.ask(f"focus {box}")
        self.select(lang)
        time.sleep(0.15)
        # Стрелка: программа забывает, что было раньше; Enter — начало строки.
        self.key("left")
        self.key("enter")
        time.sleep(0.12)
        self.ask("clear")

    def text(self, box="text"):
        return steady(lambda: self.ask("read")[box])

    def layout(self):
        time.sleep(0.15)
        now = self.ask("read")["layout"]
        return {v: k for k, v in LAYOUTS.items()}.get(now, now)

    def stalls(self):
        """Самые долгие перерывы между нажатиями, дошедшими до окна: сколько миллисекунд и
        между какими символами."""
        events = [e for e in self.ask("events")["events"] if e[2]]
        gaps = [(round(b[0] - a[0]), a[2], b[2]) for a, b in zip(events, events[1:])]
        return sorted(gaps, reverse=True)[:3]

    def click(self, x, y, box="text"):
        at = self.ask(f"point {box} {x} {y}")
        self.mine_or_stop()
        K.click(at["x"], at["y"])
        time.sleep(0.2)

    # Нажатия.

    def key(self, name, pause=0.012, flags=0, repeats=0):
        """Нажатие. Клавиши ⌘, ⌃ и ⌥ из `flags` тоже нажимаем и отпускаем: иначе macOS считает,
        что их всё ещё держат, и щелчок по иконке после ⌘Q для неё — щелчок вместе с ⌘."""
        self.mine_or_stop()
        code = K.KEY.get(name, name)
        held = [K.KEY[mod] for mod in ("ctrl", "option", "cmd") if flags & K.FLAG[mod]]
        for mod in held:
            K.post(K.key(mod, True, flags))
        K.post(K.key(code, True, flags))
        for _ in range(repeats):
            time.sleep(0.03)
            K.post(K.key(code, True, flags, repeat=True))
        K.post(K.key(code, False, flags))
        for mod in held:
            K.post(K.key(mod, False))
        time.sleep(pause)

    def held(self, name, down):
        """Зажимает и отпускает Shift и ему подобные."""
        self.mine_or_stop()
        K.post(K.key(K.KEY[name], down, K.FLAG[name] if down else 0))

    def keys(self, text, lang, pause=0.012):
        for code, shift in K.strokes(text, lang):
            if shift:
                self.held("shift", True)
            self.key(code, pause, SHIFT if shift else 0)
            if shift:
                self.held("shift", False)

    def overlapped(self, groups, lang, pause=0.03):
        """Клавиши одной группы нажаты почти вместе: следующая раньше, чем отпустили прошлую."""
        for group in groups:
            codes = [code for code, _ in K.strokes(group, lang)]
            self.mine_or_stop()
            K.post(*[K.key(code, down) for down in (True, False) for code in codes])
            time.sleep(pause)

    def burst(self, text, lang):
        """Все нажатия сразу: так выглядит быстрый набор на загруженном компьютере."""
        events = []
        for code, shift in K.strokes(text, lang):
            flags = SHIFT if shift else 0
            events += [K.key(K.KEY["shift"], True, SHIFT)] * shift
            events += [K.key(code, True, flags), K.key(code, False, flags)]
            events += [K.key(K.KEY["shift"], False)] * shift
        self.mine_or_stop()
        K.post(*events)

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(5)


def run(*command, **options):
    """Выполняет команду и возвращает всё, что она написала."""
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True, **options)
    return (done.stdout + done.stderr).strip()


def running(pattern):
    """Номера процессов, чья командная строка подходит под образец."""
    return [int(n) for n in run("pgrep", "-f", pattern).split()]


def find(tree, **want):
    """Все элементы чужого окна с такими свойствами, по порядку."""
    found = [tree] if all(tree.get(k) == v for k, v in want.items()) else []
    for child in tree.get("children", []) + ([tree["extras"]] if "extras" in tree else []):
        found += find(child, **want)
    return found


def push(pad, pids, *labels):
    """Нажимает в этих программах первую найденную кнопку с одной из этих надписей."""
    return any(pad.ask(f"push {pid} {label}")["done"] for pid in pids for label in labels)


def middle(element):
    x, y, w, h = element["at"]
    return x + w / 2, y + h / 2


class Copy:
    """Отдельная копия программы со своими настройками."""

    def __init__(self, folder, *flags, **config):
        self.path = Path(folder) / "config.json"
        base = dict(version=2, sound_on_secret=False)
        self.path.write_text(json.dumps({**base, **config}, ensure_ascii=False), encoding="utf-8")
        self.proc = subprocess.Popen(
            [PROGRAM, "--config", self.path, "--hidden", "--no-mutex", "--accept-injected", *flags])
        self.pid = self.proc.pid
        assert wait(lambda: K.taps(self.pid), 15), "копия не начала следить за клавиатурой"

    def alive(self):
        return self.proc.poll() is None

    def config(self):
        return json.loads(self.path.read_text(encoding="utf-8"))

    def crash_log(self):
        log = self.path.with_name("smart_keys_crash.log")
        return log.read_text(encoding="utf-8") if log.exists() else ""

    def close(self):
        if self.alive():
            os.kill(self.pid, signal.SIGTERM)
        self.proc.wait(5)


def shot(folder, name):
    subprocess.run(["screencapture", "-x", str(Path(folder) / f"{name}.png")])


def look(pad, folder, name, *programs):
    """Снимок экрана и всё, что написано в окнах этих программ (образцы для `running`)."""
    shot(folder, name)
    seen = {pid: pad.ask(f"tree {pid}") for program in programs for pid in running(program)}
    (Path(folder) / f"{name}.json").write_text(json.dumps(seen, ensure_ascii=False, indent=1), encoding="utf-8")
    for pid, tree in seen.items():
        for window in find(tree, Role="AXWindow"):
            words = [e.get("Value") or e.get("Title") or e.get("Description") for e in find(window)]
            print(f"   {name}, {pid}:", [w for w in words if isinstance(w, str) and w.strip()][:120])
    return seen
