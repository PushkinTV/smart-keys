"""Cinnamon, рабочий стол Linux Mint."""
import re

from desks import wait
from desktops.xorg import InXorg
from hands import LOGO, SPACE
from shell import layout_stays, own_places, password_window

SAVER = "org.cinnamon.ScreenSaver"


class Desktop(InXorg):
    terminal = ["gnome-terminal", "--wait", "--"]
    own = [own_places, layout_stays, password_window]

    def __init__(self, name):
        super().__init__(name)
        version = re.search(r"(\d+)\.(\d+)", self.out("cinnamon", "--version"))
        #: С 6.6 Cinnamon переключает раскладки сам, а не поручает это X-серверу.
        self.is_new = tuple(map(int, version.groups())) >= (6, 6)

    def set_layout(self, lang):
        if not self.is_new:
            super().set_layout(lang)
        elif self.layout() != lang:
            self.keyboard.chord(LOGO, SPACE)
            wait(lambda: self.layout() == lang, "раскладка не переключилась")

    def saver(self, method, *args):
        return self.out("gdbus", "call", "--session", "--dest", SAVER, "--object-path", "/" + SAVER.replace(".", "/"),
                        "--method", f"{SAVER}.{method}", *args)

    # В logind Cinnamon о блокировке не сообщает.
    def lock(self):
        self.saver("Lock", "")

    def is_locked(self):
        return "true" in self.saver("GetActive")
