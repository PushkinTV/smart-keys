# -*- coding: utf-8 -*-
"""Нажатия и щелчки для живых проверок: события уходят туда же, куда их шлёт клавиатура.

Запущенный как программа, читает события со стандартного ввода: так их отправляет помощник
с правами root, см. `as_keyboard`.
"""
import ctypes
import json
import subprocess
import sys
import time
from ctypes import c_bool, c_double, c_float, c_int32, c_int64, c_uint16, c_uint32, c_uint64, c_void_p

CG = ctypes.CDLL("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")


class Point(ctypes.Structure):
    _fields_ = [("x", c_double), ("y", c_double)]


for name, res, args in [
    ("CGEventSourceCreate", c_void_p, [c_int32]),
    ("CGEventCreateKeyboardEvent", c_void_p, [c_void_p, c_uint16, c_bool]),
    ("CGEventCreateMouseEvent", c_void_p, [c_void_p, c_uint32, Point, c_uint32]),
    ("CGEventSetFlags", None, [c_void_p, c_uint64]),
    ("CGEventSetIntegerValueField", None, [c_void_p, c_uint32, c_int64]),
    ("CGEventPost", None, [c_uint32, c_void_p]),
    ("CGEventSourceFlagsState", c_uint64, [c_int32]),
    ("CGGetEventTapList", c_int32, [c_uint32, c_void_p, c_void_p]),
    ("CFRelease", None, [c_void_p]),
]:
    f = getattr(CG, name)
    f.restype, f.argtypes = res, args

class Tap(ctypes.Structure):
    _fields_ = [("id", c_uint32), ("point", c_uint32), ("options", c_uint32), ("mask", c_uint64),
                ("pid", c_int32), ("target", c_int32), ("enabled", c_bool),
                ("min_us", c_float), ("avg_us", c_float), ("max_us", c_float)]


SOURCE = CG.CGEventSourceCreate(1)
HID = 0
KEY = dict(enter=36, tab=48, space=49, back=51, esc=53, caps=57, shift=56, option=58, ctrl=59, cmd=55,
           left=123, right=124, down=125, up=126, home=115, end=119)
# Вместе с общим признаком настоящая клавиатура сообщает, какая именно клавиша нажата.
FLAG = dict(shift=0x20002, ctrl=0x40001, option=0x80020, cmd=0x100008, caps=0x10000)

# Буквы и знаки по кодам клавиш: раскладки ABC и «Русская – ПК».
EN = {c: k for k, c in {
    0: "a", 1: "s", 2: "d", 3: "f", 4: "h", 5: "g", 6: "z", 7: "x", 8: "c", 9: "v", 11: "b", 12: "q", 13: "w",
    14: "e", 15: "r", 16: "y", 17: "t", 18: "1", 19: "2", 20: "3", 21: "4", 22: "6", 23: "5", 24: "=", 25: "9",
    26: "7", 27: "-", 28: "8", 29: "0", 30: "]", 31: "o", 32: "u", 33: "[", 34: "i", 35: "p", 37: "l", 38: "j",
    39: "'", 40: "k", 41: ";", 42: "\\", 43: ",", 44: "/", 45: "n", 46: "m", 47: ".", 50: "`", 49: " ", 36: "\n",
}.items()}
RU = {ru: EN[en] for en, ru in zip("qwertyuiop[]asdfghjkl;'zxcvbnm,./`", "йцукенгшщзхъфывапролджэячсмитьбю.ё")}
RU.update({" ": 49, "\n": 36, "-": 27, "0": 29})


def taps(pid):
    """Работающие перехватчики программы; `avg_us` — сколько каждый в среднем держит событие."""
    count = c_uint32()
    CG.CGGetEventTapList(0, None, ctypes.byref(count))
    found = (Tap * (count.value + 8))()
    CG.CGGetEventTapList(len(found), found, ctypes.byref(count))
    return [t for t in found[:count.value] if t.pid == pid and t.enabled]


def flags_down():
    """Какие клавиши вроде Shift система считает зажатыми."""
    return CG.CGEventSourceFlagsState(1) & 0x1E0000


def key(code, down, flags=0, repeat=False):
    """Событие для `post`: нажатие или отпускание клавиши."""
    return "key", code, down, flags, repeat


def make(event):
    kind, *what = event
    if kind == "mouse":
        kind, x, y, button = what
        return CG.CGEventCreateMouseEvent(SOURCE, kind, Point(x, y), button)
    code, down, flags, repeat = what
    e = CG.CGEventCreateKeyboardEvent(SOURCE, code, down)
    CG.CGEventSetFlags(e, flags | 0x100)
    if repeat:
        CG.CGEventSetIntegerValueField(e, 8, 1)
    return e


helper = None


def as_keyboard():
    """Дальше нажатия отправляет root. Для SmartKeys это не программа, а клавиатура: так
    его проверяют без ключа --accept-injected."""
    global helper
    helper = subprocess.Popen(["sudo", sys.executable, __file__], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              text=True)


def post(*events):
    """Отправляет события подряд, без пауз."""
    if helper:
        helper.stdin.write(json.dumps(events) + "\n")
        helper.stdin.flush()
        assert helper.stdout.readline(), "помощник не отвечает"
        return
    ready = [make(e) for e in events]
    for e in ready:
        CG.CGEventPost(HID, e)
        CG.CFRelease(e)


def press(code, flags=0):
    post(key(code, True, flags), key(code, False, flags))


def click(x, y, right=False):
    """Щелчок; координаты — от левого верхнего угла экрана."""
    for kind in (5, 3, 4) if right else (5, 1, 2):  # подвели, нажали, отпустили
        post(("mouse", kind, x, y, int(right)))
        time.sleep(0.05)


def strokes(text, lang):
    """Клавиши, на которых стоят символы текста: (код, нужен ли Shift)."""
    table, shifted = (RU, {",": 44, "!": 18, "?": 26}) if lang == "ru" else (EN, {"?": 44, "!": 18, ":": 41, "^": 22})
    for ch in text:
        if ch in table:
            yield table[ch], False
        elif ch in shifted:
            yield shifted[ch], True
        else:
            yield table[ch.lower()], True


if __name__ == "__main__":
    for line in sys.stdin:
        post(*json.loads(line))
        print("ok", flush=True)
