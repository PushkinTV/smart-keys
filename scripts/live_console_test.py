# -*- coding: utf-8 -*-
"""Живая проверка в терминале: настоящие клавиши, настоящая консоль.

    python scripts/live_console_test.py <smart_keys.exe> [conhost|wt]

Терминал отдаёт ввод программе потоком. Если стирание слиплось в нём с буквами или Enter
с текстом, программы вроде Claude Code понимают это неверно, поэтому читатель на Node
(live_console_reader.cjs) записывает, какими кусками дошёл ввод. На время проверки окно
держит фокус: не печатайте.
"""
import ctypes
import ctypes.wintypes as wt
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WM_INPUTLANGCHANGEREQUEST = 0x0050


def inside(who, out):
    """Эта часть работает внутри проверяемого терминала: сообщает его окно и читает ввод."""
    kernel32, user32 = ctypes.windll.kernel32, ctypes.windll.user32
    kernel32.GetConsoleWindow.restype = user32.GetAncestor.restype = ctypes.c_void_p
    user32.GetAncestor.argtypes = [ctypes.c_void_p, ctypes.c_uint]
    console = kernel32.GetConsoleWindow()
    # У Windows Terminal настоящее окно — владелец консольного.
    window = user32.GetAncestor(console, 3) or console
    Path(who).write_text(json.dumps(window), encoding="utf-8")
    subprocess.run(["node", str(HERE / "live_console_reader.cjs"), out])


def read(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def wait_for(path):
    """Первый запуск Node на холодной машине занимает и десять секунд."""
    for _ in range(400):
        if found := read(path):
            return found
        time.sleep(0.1)
    raise RuntimeError("терминал не ответил")


class Terminal:
    def __init__(self, live, kind, folder):
        self.live, self.user32 = live, live.user32
        who, self.out = Path(folder) / "who.json", Path(folder) / "input.json"
        host = ["wt.exe", "-w", "new", "--title", "SmartKeys test"] if kind == "wt" else ["conhost.exe"]
        subprocess.Popen(host + [sys.executable, __file__, "--inside", str(who), str(self.out)])
        hwnd = wait_for(who)
        cls = ctypes.create_unicode_buffer(100)
        self.user32.GetClassNameW(hwnd, cls, 100)
        assert cls.value in ("ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"), cls.value
        self.hwnd = hwnd
        live.MINE.add(hwnd)
        self.user32.SetWindowPos(hwnd, -1, 200, 160, 900, 400, 0x40)
        wait_for(self.out)
        time.sleep(0.5)
        r = wt.RECT()
        self.user32.GetWindowRect(hwnd, ctypes.byref(r))
        live.click((r.left + r.right) // 2, (r.top + r.bottom) // 2)
        time.sleep(0.4)
        assert self.user32.GetForegroundWindow() == hwnd, "терминал не получил фокус"

    def input(self):
        """Что пришло, когда ввод перестал меняться: строка и куски."""
        last, same = None, 0
        while same < 4:
            time.sleep(0.1)
            now = read(self.out) or {"line": "", "chunks": []}
            same = same + 1 if now == last else 0
            last = now
        return last

    def typed(self, how, lang):
        """Что добавилось в строку, пока выполнялось `how`."""
        self.user32.PostMessageW(self.hwnd, WM_INPUTLANGCHANGEREQUEST, 0, self.live.HKL[lang])
        time.sleep(0.4)
        self.live.key("left")
        self.live.key("enter")
        before = len(self.input()["line"])
        how()
        return self.input()["line"][before:]

    def close(self):
        if self.user32.GetForegroundWindow() == self.hwnd:
            ctrl = self.live.VK["ctrl"]
            self.live.send(ctrl)
            self.live.key(ord("C"))
            self.live.send(ctrl, up=True)
            time.sleep(0.4)
        self.user32.PostMessageW(self.hwnd, self.live.WM_CLOSE, 0, 0)


def scenario(live, terminal, check):
    def slow(text, lang, pause=0.03):
        return terminal.typed(lambda: live.keys(text, lang, pause), lang)

    check("опечатки", slow("првиет, сеглдня хорошая погода ", "ru"), "привет, сегодня хорошая погода ")
    check("быстрый набор", slow("незнаю потомучто вообщем как ", "ru", 0.004), "не знаю потому что в общем как ")
    text = "првиет, сеглдня хорошая погода незнаю потомучто "
    check("залпом", terminal.typed(lambda: live.burst(text, "ru"), "ru"), "привет, сегодня хорошая погода не знаю потому что ")
    check("Enter", slow("скинь првиет\n", "ru"), "скинь привет\r")
    check("чужая раскладка", slow("ghbdtn rfr ltkf ", "en"), "привет как дела ")
    check("команда не тронута", slow("git comit -m fix ; npm runn dev ", "en"), "git comit -m fix ; npm runn dev ")
    check("пароль и Enter не тронуты", slow("ghbdtn\n", "en"), "ghbdtn\r")

    def undo():
        live.keys("првиет ", "ru", 0.03)
        terminal.input()
        live.key("back")
    check("Backspace вернул слово", terminal.typed(undo, "ru"), "првиет ")

    chunks = terminal.input()["chunks"]
    fair = [c["text"] for c in chunks if not c["late"]]
    note = f"кусков {len(fair)}, ещё {len(chunks) - len(fair)} не в счёт: читатель замирал"
    erasing = "\x7f\b"
    check(f"стирание не смешано с буквами ({note})", [c for c in fair if set(c) & set(erasing) and c.strip(erasing)], [])
    check("Enter не слипся с текстом", [c for c in fair if "\r" in c and len(c) > 1], [])


def main():
    import live_e2e_test as live
    exe, kind = Path(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else "conhost"
    live.user32.SetWindowPos.argtypes = [wt.HWND, wt.HWND] + [ctypes.c_int] * 4 + [wt.UINT]
    live.user32.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
    live.user32.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
    before = live.user32.GetForegroundWindow()
    failed = []

    def check(what, got, want):
        ok = got == want
        print(f"{'  ok ' if ok else 'СБОЙ '} {kind}: {what}" + ("" if ok else f": {got!r} вместо {want!r}"), flush=True)
        if not ok:
            failed.append(what)

    with tempfile.TemporaryDirectory(prefix="smart_keys_live_") as folder:
        copy, terminal = live.Copy(exe, folder), None
        try:
            terminal = Terminal(live, kind, folder)
            scenario(live, terminal, check)
            check("журнал сбоев пуст", copy.crash_log(), "")
        except Exception as e:  # noqa: BLE001 — сбой сценария тоже сбой проверки
            check("сценарий дошёл до конца", repr(e), "да")
        finally:
            live.send(live.VK["shift"], up=True)
            if terminal:
                terminal.close()
            copy.close()
            time.sleep(0.4)
            if before:
                live.user32.SetForegroundWindow(before)
    print("ВСЁ ПРОШЛО" if not failed else f"НЕ ПРОШЛО: {len(failed)}")
    return bool(failed)


if __name__ == "__main__":
    if sys.argv[1] == "--inside":
        inside(*sys.argv[2:])
    else:
        sys.exit(main())
