"""Xorg без большого рабочего стола (`x11_session.sh`)."""
import ctypes
import os
import pwd
from pathlib import Path

from desks import LANGS, Desk
from shell import secret_after_lock


class Server:
    """X-сервер: знает, какая раскладка включена, и может её переключить."""

    class State(ctypes.Structure):
        _fields_ = [("group", ctypes.c_ubyte), ("rest", ctypes.c_ubyte * 63)]

    def __init__(self, env):
        os.environ.setdefault("XAUTHORITY", env.get("XAUTHORITY", env["HOME"] + "/.Xauthority"))
        self.lib = ctypes.CDLL("libX11.so.6")
        self.lib.XOpenDisplay.restype = ctypes.c_void_p
        self.display = ctypes.c_void_p(self.lib.XOpenDisplay(env["DISPLAY"].encode()))
        assert self.display, "нет связи с X-сервером"

    def layout(self):
        state = self.State()
        self.lib.XkbGetState(self.display, 0x100, ctypes.byref(state))
        # Третьей рабочий стол иногда добавляет ещё одну английскую.
        return "ru" if state.group == 1 else "en"

    def set_layout(self, lang):
        self.lib.XkbLockGroup(self.display, 0x100, LANGS.index(lang))
        self.lib.XSync(self.display, 0)


class Desktop(Desk):
    terminal = ["xterm", "-fa", "monospace", "-fs", "10", "-e"]
    has_places = True
    own = [secret_after_lock]

    def __init__(self, session):
        lines = Path(session).read_text(encoding="utf-8").splitlines()
        env = dict(line.split("=", 1) for line in lines if "=" in line)
        super().__init__(pwd.getpwuid(os.stat(session).st_uid), env)
        self.server = Server(env)
        # Без большого рабочего стола новая клавиатура остаётся без выбранных раскладок.
        self.run("setxkbmap", "-layout", "us,ru").wait()

    def layout(self):
        return self.server.layout()

    def set_layout(self, lang):
        self.server.set_layout(lang)
