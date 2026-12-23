"""GNOME в Wayland, две раскладки, между ними — Super+пробел."""
import re
import shutil
import time

from desks import InMachine, wait
from hands import ESC, LOGO, SPACE
from shell import (all_extensions_off, extension_off, layout_stays, old_program, overview, own_places,
                   password_window)


class Desktop(InMachine):
    # Ptyxis появился в Ubuntu 24.10.
    terminal = ["ptyxis", "--standalone", "--"] if shutil.which("ptyxis") else ["gnome-terminal", "--wait", "--"]
    own = [own_places, overview, layout_stays, old_program, password_window, extension_off, all_extensions_off]
    #: В Wayland об окнах говорит только расширение, а без этого программа клавиатуру не берёт.
    works_without_extension = False

    def __init__(self, name):
        super().__init__(name)
        # Быстрее служба ввода путает буквы и сама, без нашей программы: 5 мс на букву — её предел.
        self.keyboard.event_gap = 0.003
        # Сеанс GNOME начинается с обзора. Ubuntu его прячет, но изредка не успевает.
        if "true" in self.out("gdbus", "call", "--session", "--dest", "org.gnome.Shell", "--object-path",
                              "/org/gnome/Shell", "--method", "org.freedesktop.DBus.Properties.Get",
                              "org.gnome.Shell", "OverviewActive"):
            self.keyboard.key(ESC)
            time.sleep(1)

    def layout(self):
        used = self.out("gsettings", "get", "org.gnome.desktop.input-sources", "mru-sources")
        last = re.search(r"'xkb', '(\w+)'", used)
        return "ru" if last and last[1] == "ru" else "en"

    def set_layout(self, lang):
        if self.layout() == lang:
            return
        self.keyboard.chord(LOGO, SPACE)
        wait(lambda: self.layout() == lang, "раскладка не переключилась")
        time.sleep(0.3)  # подсказка о раскладках закрывается не сразу
