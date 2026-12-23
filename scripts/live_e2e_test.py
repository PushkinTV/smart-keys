# -*- coding: utf-8 -*-
"""Живая проверка: отдельная копия smart_keys.exe, настоящее окно и настоящие клавиши.

    python scripts/live_e2e_test.py [путь к smart_keys.exe]

Настройки берутся из временной папки, рабочий config.json не трогается. На время
проверки (около минуты) окно держит фокус: не печатайте. Обычную копию SmartKeys
лучше закрыть. Если фокус ушёл в чужое окно, проверка сразу останавливается.
Код выхода 0 — всё прошло.
"""
import ctypes
import ctypes.wintypes as wt
import json
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DICTS = ROOT / "dictionaries"

user32 = ctypes.WinDLL("user32", use_last_error=True)
KEYUP = 0x0002
VK = dict(back=0x08, tab=0x09, enter=0x0D, shift=0x10, ctrl=0x11, alt=0x12, caps=0x14, esc=0x1B, left=0x25)
WM_TRAY = 0x8000 + 1
WM_RBUTTONUP, WM_CLOSE, WM_CANCELMODE, WM_SETTEXT, WM_GETTEXT = 0x0205, 0x0010, 0x001F, 0x000C, 0x000D
WM_ASK = 0x8000 + 50


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", wt.WORD), ("wScan", wt.WORD), ("dwFlags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", wt.LONG), ("dy", wt.LONG), ("mouseData", wt.DWORD), ("dwFlags", wt.DWORD),
                ("time", wt.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class _U(ctypes.Union):
    _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _U)]


for name, res, args in [
    ("VkKeyScanExW", ctypes.c_short, [wt.WCHAR, wt.HANDLE]),
    ("MapVirtualKeyW", wt.UINT, [wt.UINT, wt.UINT]),
    ("GetKeyboardLayout", wt.HANDLE, [wt.DWORD]),
    ("ActivateKeyboardLayout", wt.HANDLE, [wt.HANDLE, wt.UINT]),
    ("GetWindowThreadProcessId", wt.DWORD, [wt.HWND, ctypes.POINTER(wt.DWORD)]),
    ("GetForegroundWindow", wt.HWND, []),
    ("SetForegroundWindow", wt.BOOL, [wt.HWND]),
    ("PostMessageW", wt.BOOL, [wt.HWND, wt.UINT, ctypes.c_size_t, ctypes.c_ssize_t]),
    ("FindWindowExW", wt.HWND, [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]),
    ("GetKeyboardLayoutList", ctypes.c_int, [ctypes.c_int, ctypes.POINTER(wt.HANDLE)]),
    ("GetAncestor", wt.HWND, [wt.HWND, wt.UINT]),
    ("SetCursorPos", wt.BOOL, [ctypes.c_int, ctypes.c_int]),
    ("WindowFromPoint", wt.HWND, [wt.POINT]),
    ("SetWindowsHookExW", wt.HANDLE, [ctypes.c_int, ctypes.c_void_p, wt.HANDLE, wt.DWORD]),
    ("CallNextHookEx", ctypes.c_ssize_t, [wt.HANDLE, ctypes.c_int, ctypes.c_size_t, ctypes.c_ssize_t]),
    ("UnhookWindowsHookEx", wt.BOOL, [wt.HANDLE]),
    ("CreateWindowExW", wt.HWND, [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD] + [ctypes.c_int] * 4
     + [wt.HWND, wt.HANDLE, wt.HANDLE, ctypes.c_void_p]),
    ("SetFocus", wt.HWND, [wt.HWND]),
    ("DestroyWindow", wt.BOOL, [wt.HWND]),
    ("ClientToScreen", wt.BOOL, [wt.HWND, ctypes.POINTER(wt.POINT)]),
    ("SendMessageW", ctypes.c_ssize_t, [wt.HWND, wt.UINT, ctypes.c_size_t, ctypes.c_void_p]),
    ("PostThreadMessageW", wt.BOOL, [wt.DWORD, wt.UINT, ctypes.c_size_t, ctypes.c_ssize_t]),
]:
    f = getattr(user32, name)
    f.restype, f.argtypes = res, args


def language(hkl):
    return {0x19: "ru", 0x09: "en"}.get((hkl or 0) & 0x3FF)


def layouts():
    """Раскладки, которые стоят в системе: {'ru': HKL, 'en': HKL}."""
    buf = (wt.HANDLE * 32)()
    n = user32.GetKeyboardLayoutList(32, buf)
    out = {}
    for h in buf[:n]:
        out.setdefault(language(h), h)
    return out


HKL = layouts()


# Окна, в которые можно печатать. Нажатие уходит туда, где фокус, поэтому перед каждым
# проверяем, что фокус у нас: иначе проверка напечатает в чужую переписку.
MINE = set()


class LostFocus(Exception):
    pass


def my_window_or_stop():
    if user32.GetForegroundWindow() not in MINE:
        raise LostFocus("фокус ушёл в чужое окно, печатать нельзя")


def key_event(vk, up=False):
    i = INPUT(type=1)
    i.u.ki = KEYBDINPUT(vk, user32.MapVirtualKeyW(vk, 0), KEYUP if up else 0, 0, 0)
    return i


def send(vk, up=False):
    if not up:
        my_window_or_stop()
    user32.SendInput(1, ctypes.byref(key_event(vk, up)), ctypes.sizeof(INPUT))


def key(name_or_vk, pause=0.012):
    vk = VK.get(name_or_vk, name_or_vk)
    send(vk)
    send(vk, up=True)
    time.sleep(pause)


def strokes(text, lang):
    """Клавиши, на которых в раскладке `lang` стоят символы текста: (код, нужен ли Shift)."""
    for ch in text:
        code = VK["enter"] if ch == "\n" else user32.VkKeyScanExW(ch, HKL[lang])
        assert code != -1, f"нет клавиши для {ch!r} в раскладке {lang}"
        yield code & 0xFF, bool(code >> 8 & 1)


def keys(text, lang, pause=0.012):
    """Набирает текст по одной клавише."""
    for vk, shift in strokes(text, lang):
        if shift:
            send(VK["shift"])
        key(vk, pause)
        if shift:
            send(VK["shift"], up=True)


def burst(text, lang):
    """Набирает весь текст одним залпом: все нажатия уже в очереди, когда программа
    берётся за первое. Так выглядит быстрый набор на загруженном компьютере."""
    events = []
    for vk, shift in strokes(text, lang):
        events += [key_event(VK["shift"])] * shift
        events += [key_event(vk), key_event(vk, up=True)]
        events += [key_event(VK["shift"], up=True)] * shift
    my_window_or_stop()
    user32.SendInput(len(events), (INPUT * len(events))(*events), ctypes.sizeof(INPUT))


def click(x, y):
    if user32.GetAncestor(user32.WindowFromPoint(wt.POINT(x, y)), 2) not in MINE:
        raise LostFocus("в этой точке чужое окно, щёлкать нельзя")
    user32.SetCursorPos(x, y)
    time.sleep(0.05)
    for flags in (0x0002, 0x0004):
        i = INPUT(type=0)
        i.u.mi = MOUSEINPUT(0, 0, 0, flags, 0, 0)
        user32.SendInput(1, ctypes.byref(i), ctypes.sizeof(INPUT))
    time.sleep(0.15)


class SlowNeighbour:
    """Чужая программа, которая тоже следит за клавиатурой и отвечает не сразу. Так ведёт
    себя любой такой сосед на загруженном компьютере: каждое нажатие идёт дольше."""

    def __enter__(self):
        ready = threading.Event()
        threading.Thread(target=self._live, args=(ready,), daemon=True).start()
        assert ready.wait(5) and self.hook, "перехватчик не установился"

    def _live(self, ready):
        @ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, ctypes.c_size_t, ctypes.c_ssize_t)
        def proc(code, w, l):
            time.sleep(0.01)
            return user32.CallNextHookEx(None, code, w, l)
        self.thread = ctypes.windll.kernel32.GetCurrentThreadId()
        self.hook = user32.SetWindowsHookExW(13, ctypes.cast(proc, ctypes.c_void_p), None, 0)
        ready.set()
        msg = wt.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            pass
        user32.UnhookWindowsHookEx(self.hook)

    def __exit__(self, *_):
        user32.PostThreadMessageW(self.thread, 0x0012, 0, 0)
        time.sleep(0.1)


def own_window(pid):
    """Скрытое окно именно этой копии программы."""
    h = None
    while h := user32.FindWindowExW(None, h, "SmartKeysHiddenWindowClass", None):
        p = wt.DWORD()
        user32.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid:
            return h
    return None


class Copy:
    """Отдельная копия программы со своими настройками."""

    def __init__(self, exe, folder, **config):
        self.path = Path(folder) / "config.json"
        base = dict(version=2, sound_on_secret=False, pause_hotkey="", auto_pause_fullscreen=False)
        self.path.write_text(json.dumps({**base, **config}, ensure_ascii=False), encoding="utf-8")
        self.proc = subprocess.Popen([str(exe), "--config", str(self.path), "--dicts", str(DICTS),
                                      "--hidden", "--no-mutex", "--accept-injected"])
        for _ in range(100):
            time.sleep(0.1)
            self.hwnd = own_window(self.proc.pid)
            if self.hwnd:
                MINE.add(self.hwnd)  # фокус переходит к нему, пока открыто меню в трее
                time.sleep(0.4)
                return
        raise RuntimeError("копия не запустилась")

    def alive(self):
        return self.proc.poll() is None

    def config(self):
        return json.loads(self.path.read_text(encoding="utf-8"))

    def crash_log(self):
        log = self.path.with_name("smart_keys_crash.log")
        return log.read_text(encoding="utf-8") if log.exists() else ""

    def close(self):
        if self.alive():
            user32.PostMessageW(self.hwnd, WM_CLOSE, 0, 0)
            try:
                self.proc.wait(3)
            except subprocess.TimeoutExpired:
                self.proc.kill()


class Pad:
    """Окно с обычным многострочным полем Windows, как в Блокноте, и полем пароля."""

    def __init__(self):
        self.jobs = queue.Queue()
        ready = threading.Event()
        threading.Thread(target=self._live, args=(ready,), daemon=True).start()
        assert ready.wait(5), "окно не создалось"

    def _live(self, ready):
        visible, child, multiline, password = 0x10CF0000, 0x50800000, 0x1044, 0x0020
        self.top = user32.CreateWindowExW(8, "STATIC", "Проверка SmartKeys — не печатайте", visible,
                                          200, 160, 640, 240, None, None, None, None)
        self.edit = user32.CreateWindowExW(0, "EDIT", "", child | multiline, 0, 0, 620, 140, self.top, None, None, None)
        self.secret = user32.CreateWindowExW(0, "EDIT", "", child | password, 0, 150, 620, 30, self.top, None, None, None)
        self.thread = user32.GetWindowThreadProcessId(self.top, None)
        MINE.add(self.top)
        ready.set()
        msg = wt.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            if msg.message == WM_ASK:
                f, out, done = self.jobs.get()
                out.append(f())
                done.set()
            else:
                user32.TranslateMessage(ctypes.byref(msg))
                user32.DispatchMessageW(ctypes.byref(msg))

    def ask(self, f):
        """Выполняет `f` в потоке окна и возвращает ответ."""
        out, done = [], threading.Event()
        self.jobs.put((f, out, done))
        user32.PostThreadMessageW(self.thread, WM_ASK, 0, 0)
        assert done.wait(5), "окно не отвечает"
        return out[0]

    def text(self, box=None):
        """Текст поля, когда он перестал меняться."""
        buf = ctypes.create_unicode_buffer(2000)
        last, same = None, 0
        while same < 4:
            time.sleep(0.1)
            user32.SendMessageW(box or self.edit, WM_GETTEXT, 2000, buf)
            same = same + 1 if buf.value == last else 0
            last = buf.value
        return last.replace("\r\n", "\n")

    def fresh(self, lang, box=None):
        """Пустое поле в фокусе и нужная раскладка."""
        box = box or self.edit

        def show():
            user32.SetForegroundWindow(self.top)
            user32.SetFocus(box)
            user32.ActivateKeyboardLayout(HKL[lang], 0)
        if user32.GetForegroundWindow() != self.top:
            # Windows отдаёт фокус тому, кто последним получил ввод: щёлкаем по окну.
            click(*self.point(300, 100))
        self.ask(show)
        time.sleep(0.15)
        assert user32.GetForegroundWindow() == self.top, "фокус у другого окна"
        # Стрелка: программа забывает, что было раньше; Enter — начало строки.
        key("left")
        key("enter")
        time.sleep(0.1)
        user32.SendMessageW(box, WM_SETTEXT, 0, ctypes.create_unicode_buffer(""))

    def point(self, x, y):
        p = wt.POINT(x, y)
        user32.ClientToScreen(self.edit, ctypes.byref(p))
        return p.x, p.y

    def layout(self):
        time.sleep(0.15)
        return language(user32.GetKeyboardLayout(self.thread))

    def close(self):
        self.ask(lambda: user32.DestroyWindow(self.top))


def typing(pad, check, mode):
    """То, что должно работать и в обычных программах, и в редакторах с терминалами."""
    def ok(what, got, want):
        check(f"{mode}: {what}", got, want)

    pad.fresh("ru")
    keys("првиет, сеглдня хорошая погода ", "ru", 0.03)
    ok("обычный набор", pad.text(), "привет, сегодня хорошая погода ")

    text = "првиет, сеглдня хорошая погода, незнаю потомучто вообщем как "
    want = "привет, сегодня хорошая погода, не знаю потому что в общем как "
    pad.fresh("ru")
    keys(text, "ru", 0.004)
    ok("быстрый набор", pad.text(), want)

    pad.fresh("ru")
    burst(text, "ru")
    ok("залпом", pad.text(), want)

    pad.fresh("ru")
    burst("Скинь Првиет, Маша! Првиет\nи ещё сеглдня ", "ru")
    ok("залпом с Shift и Enter", pad.text(), "Скинь Привет, Маша! Привет\nи ещё сегодня ")

    pad.fresh("ru")
    with SlowNeighbour():
        keys(text, "ru", 0.03)
        pad.text()
    ok("с медленным соседом", pad.text(), want)

    pad.fresh("en")
    keys("ghbdtn rfr ltkf ", "en", 0.03)
    ok("чужая раскладка на ходу", pad.text(), "привет как дела ")

    pad.fresh("en")
    burst("ghbdtn rfr ltkf ", "en")
    ok("чужая раскладка залпом", pad.text(), "привет как дела ")

    pad.fresh("ru")
    keys("скинь првиет\n", "ru", 0.03)
    ok("Enter", pad.text(), "скинь привет\n")

    pad.fresh("ru")
    keys("скинь првиет", "ru")
    send(VK["shift"])
    key("enter")
    send(VK["shift"], up=True)
    ok("Shift+Enter", pad.text(), "скинь привет\n")
    ok("Shift не залип", user32.GetAsyncKeyState(VK["shift"]) & 0x8000, 0)

    pad.fresh("ru")
    keys("скинь првиет ", "ru")
    key("back")
    ok("Backspace сразу после замены", pad.text(), "скинь првиет ")


def scenario(pad, copy, check):
    pad.fresh("ru")
    keys("Првиет, сеглдня хорошая погода ", "ru")
    check("опечатки настоящими клавишами", pad.text(), "Привет, сегодня хорошая погода ")

    pad.fresh("ru")
    keys("незнаю потомучто вообщем ", "ru", 0.004)
    check("быстрый набор", pad.text(), "не знаю потому что в общем ")

    pad.fresh("en")
    keys("ghbdtn ", "en")
    check("чужая раскладка", pad.text(), "привет ")
    check("раскладка окна переключилась", pad.layout(), "ru")
    keys("как дела ", "ru")
    check("дальше по-русски", pad.text(), "привет как дела ")

    pad.fresh("en")
    keys("ghbdtn ", "en")
    time.sleep(0.2)
    key("back")
    check("Backspace вернул слово", pad.text(), "ghbdtn ")
    check("и раскладку", pad.layout(), "en")

    pad.fresh("ru")
    key("caps")
    keys("привет сеглдня ", "ru")
    key("caps")
    check("Caps Lock", pad.text(), "ПРИВЕТ СЕГЛДНЯ ")

    pad.fresh("ru")
    keys("скинь првиет\n", "ru")
    check("Enter", pad.text(), "скинь привет\n")

    pad.fresh("ru")
    keys("скинь првиет", "ru")
    send(VK["shift"])
    key("enter")
    send(VK["shift"], up=True)
    check("Shift+Enter", pad.text(), "скинь привет\n")

    # Щёлкнули в начало строки: стирать «слева от курсора» больше нечего.
    pad.fresh("ru")
    keys("вчера сег", "ru")
    click(*pad.point(1, 8))
    keys("лдня ", "ru")
    check("щелчок мышью", pad.text(), "лдня вчера сег")

    pad.fresh("ru")
    keys("скинь првиет как ", "ru")
    for _ in "привет как ":
        key("back")
    keys("првиет ", "ru")
    check("набрал заново — не спорим", pad.text(), "скинь првиет ")

    pad.fresh("ru", pad.secret)
    keys("првиет сеглдня ", "ru")
    check("поле пароля", pad.text(pad.secret), "првиет сеглдня ")

    # Версия 1.0 падала: открытое меню в трее и любая клавиша.
    pad.fresh("ru")
    user32.PostMessageW(copy.hwnd, WM_TRAY, 0, WM_RBUTTONUP)
    time.sleep(0.6)
    keys("ывап", "ru")
    time.sleep(0.2)
    user32.PostMessageW(copy.hwnd, WM_CANCELMODE, 0, 0)
    key("esc")
    time.sleep(0.4)
    check("меню открыто, нажаты клавиши: жива", copy.alive(), True)
    pad.fresh("ru")
    keys("првиет ", "ru")
    check("после меню продолжает работать", pad.text(), "привет ")


def main():
    exe = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "release" / "smart_keys.exe"
    assert exe.exists(), f"нет {exe}"
    assert {"ru", "en"} <= HKL.keys(), "нужны русская и английская раскладки"
    before = user32.GetForegroundWindow()
    failed = []

    def check(what, got, want):
        ok = got == want
        print(f"{'  ok ' if ok else 'СБОЙ '} {what}" + ("" if ok else f": {got!r} вместо {want!r}"), flush=True)
        if not ok:
            failed.append(what)

    # Наше окно принадлежит python: во втором проходе он сойдёт за редактор.
    passes = [
        ("обычная программа", {}, True),
        ("редактор", dict(prose_only_processes=[Path(sys.executable).name.lower()]), False),
    ]
    try:
        pad = Pad()
        for mode, config, everything in passes:
            with tempfile.TemporaryDirectory(prefix="smart_keys_live_") as folder:
                copy = Copy(exe, folder, **config)
                try:
                    typing(pad, check, mode)
                    if everything:
                        scenario(pad, copy, check)
                    check(f"{mode}: в настройках нет списка опечаток", "typo_stats" in copy.config(), False)
                    check(f"{mode}: журнал сбоев пуст", copy.crash_log(), "")
                finally:
                    copy.close()
        pad.close()
    except Exception as e:  # noqa: BLE001 — сбой сценария тоже сбой проверки
        check("сценарий дошёл до конца", repr(e), "да")
    finally:
        send(VK["shift"], up=True)
        if before:
            user32.SetForegroundWindow(before)
    print("ВСЁ ПРОШЛО" if not failed else f"НЕ ПРОШЛО: {len(failed)}")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
