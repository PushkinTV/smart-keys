"""Руки человека: клавиатура и мышь, которые система считает настоящими."""
import fcntl
import struct
import threading
import time

from evdev import AbsInfo, InputDevice, UInput, ecodes as e, list_devices

SHIFT, CTRL, ALT, LOGO = e.KEY_LEFTSHIFT, e.KEY_LEFTCTRL, e.KEY_LEFTALT, e.KEY_LEFTMETA
BACK, TAB, ENTER, SPACE, CAPS, LEFT, ESC = (
    e.KEY_BACKSPACE, e.KEY_TAB, e.KEY_ENTER, e.KEY_SPACE, e.KEY_CAPSLOCK, e.KEY_LEFT, e.KEY_ESC)

# Ряды клавиш по порядку кодов: сначала без Shift, потом с ним.
ROWS = [(2, 12), (16, 12), (30, 11), (43, 1), (44, 10), (41, 1)]
TEXTS = {
    "en": (["1234567890-=", "qwertyuiop[]", "asdfghjkl;'", "\\", "zxcvbnm,./", "`"],
           ["!@#$%^&*()_+", "QWERTYUIOP{}", 'ASDFGHJKL:"', "|", "ZXCVBNM<>?", "~"]),
    "ru": (["1234567890-=", "йцукенгшщзхъ", "фывапролджэ", "\\", "ячсмитьбю.", "ё"],
           ['!"№;%:?*()_+', "ЙЦУКЕНГШЩЗХЪ", "ФЫВАПРОЛДЖЭ", "/", "ЯЧСМИТЬБЮ,", "Ё"]),
}


def table(lang):
    out = {" ": (SPACE, False), "\n": (ENTER, False), "\t": (TAB, False)}
    for shift, rows in enumerate(TEXTS[lang]):
        for (code, _), row in zip(ROWS, rows):
            for i, ch in enumerate(row):
                out.setdefault(ch, (code + i, bool(shift)))
    return out


KEYS = {lang: table(lang) for lang in TEXTS}


class Hands:
    """Чем бы ни были клавиши, нажимают их одинаково."""

    #: Устройство, как его видит система.
    device = None
    #: Промежуток между событиями в `burst`, секунды.
    event_gap = 0.001

    def send(self, code, down):
        raise NotImplementedError

    def key(self, code, pause=0.012, hold=0.0):
        self.send(code, True)
        time.sleep(hold)
        self.send(code, False)
        time.sleep(pause)

    def chord(self, *codes):
        for code in codes:
            self.send(code, True)
            time.sleep(0.02)
        for code in reversed(codes):
            self.send(code, False)
            time.sleep(0.02)

    def keys(self, text, lang, pause=0.012):
        """Набирает текст клавишами, на которых он стоит в раскладке `lang`."""
        for ch in text:
            code, shift = KEYS[lang][ch]
            if shift:
                self.send(SHIFT, True)
            self.key(code, pause)
            if shift:
                self.send(SHIFT, False)

    def burst(self, text, lang):
        """Так быстро, как только может настоящая клавиатура: обычно по событию в миллисекунду."""
        for ch in text:
            code, shift = KEYS[lang][ch]
            events = [(code, True), (code, False)]
            if shift:
                events = [(SHIFT, True), *events, (SHIFT, False)]
            for event in events:
                self.send(*event)
                time.sleep(self.event_gap)


class Keyboard(Hands):
    """Клавиатура, которую система получает от ядра."""

    def __init__(self, name="Test physical keyboard"):
        lamps = [e.LED_NUML, e.LED_CAPSL, e.LED_SCROLLL]
        self.ui = UInput({e.EV_KEY: list(range(1, 128)) + [183, 184, 185], e.EV_LED: lamps},
                         name=name, vendor=0x1209, product=0x0001)
        self.device = self.ui.device
        time.sleep(1.5)  # пока её увидят и рабочий стол, и SmartKeys

    def send(self, code, down):
        self.ui.write(e.EV_KEY, code, int(down))
        self.ui.syn()

    def unplug(self):
        self.ui.close()


class Mouse:
    """Мышь с точными координатами — как у виртуальной машины."""

    TOP = 32767

    def __init__(self):
        axis = AbsInfo(0, 0, self.TOP, 0, 0, 0)
        self.ui = UInput({e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
                          e.EV_ABS: [(e.ABS_X, axis), (e.ABS_Y, axis)]},
                         name="Test physical mouse", vendor=0x1209, product=0x0002)

    def to(self, x, y):
        self.ui.write(e.EV_ABS, e.ABS_X, x)
        self.ui.write(e.EV_ABS, e.ABS_Y, y)
        self.ui.syn()

    def button(self, down):
        self.ui.write(e.EV_KEY, e.BTN_LEFT, int(down))
        self.ui.syn()

    def move(self, x, y, screen):
        """Ведёт указатель в точку экрана размером `screen`."""
        self.to(*(int((at + 0.5) * self.TOP / size) for at, size in zip((x, y), screen)))
        time.sleep(0.05)

    def click(self, x, y, screen):
        self.move(x, y, screen)
        for down in (True, False):
            self.button(down)
            time.sleep(0.03)
        time.sleep(0.15)


class Ear:
    """Что и когда нажимает клавиатура SmartKeys. Время ставит ядро, поэтому занятая машина
    пауз не съедает: опоздать может только тот, кто читает."""

    def __init__(self):
        device = next(d for d in map(InputDevice, list_devices()) if d.name == "SmartKeys virtual keyboard")
        fcntl.ioctl(device.fd, 0x400445a0, struct.pack("i", time.CLOCK_MONOTONIC))  # EVIOCSCLOCKID
        self.presses = []
        threading.Thread(target=self.listen, args=(device,), daemon=True).start()

    def listen(self, device):
        try:
            for event in device.read_loop():
                if event.type == e.EV_KEY and event.value and event.code not in (SHIFT, CTRL, ALT, LOGO):
                    self.presses.append((event.timestamp(), event.code))
        except OSError:
            pass  # программа закрылась, а с ней и клавиатура

    def hasty(self):
        """Где в замене нет паузы: стирание вплотную к буквам, буквы — к Enter. После этого
        слушает заново."""
        heard, self.presses = self.presses, []
        if BACK not in [code for _, code in heard]:
            return []  # замены не было: нажимал только человек
        kinds = {BACK: "стирание", ENTER: "Enter"}
        return [(kinds.get(a, "буква"), kinds.get(b, "буква"), round((after - before) * 1000))
                for (before, a), (after, b) in zip(heard, heard[1:])
                if kinds.get(a) != kinds.get(b) and after - before < 0.024]


#: Клавиши, которые в QEMU называются не так, как в ядре.
QEMU_NAMES = {
    "leftshift": "shift", "rightshift": "shift_r", "leftctrl": "ctrl", "rightctrl": "ctrl_r", "leftalt": "alt",
    "rightalt": "alt_r", "leftmeta": "meta_l", "space": "spc", "enter": "ret", "capslock": "caps_lock",
    "grave": "grave_accent", "leftbrace": "bracket_left", "rightbrace": "bracket_right",
}


class MachineKeyboard(Hands):
    """Клавиатура виртуальной машины: для системы внутри она из железа."""

    def __init__(self, machine):
        self.machine = machine
        self.device = next(d for d in map(InputDevice, list_devices()) if "Keyboard" in d.name and "QEMU" in d.name)

    def send(self, code, down):
        name = e.KEY[code].removeprefix("KEY_").lower()
        key = {"type": "qcode", "data": QEMU_NAMES.get(name, name)}
        self.machine.events(("key", {"down": bool(down), "key": key}))


class MachineMouse(Mouse):
    def __init__(self, machine):
        self.machine = machine

    def to(self, x, y):
        self.machine.events(("abs", {"axis": "x", "value": x}), ("abs", {"axis": "y", "value": y}))

    def button(self, down):
        self.machine.events(("btn", {"down": down, "button": "left"}))
