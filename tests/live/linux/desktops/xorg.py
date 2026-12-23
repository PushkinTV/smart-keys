"""Рабочие столы в сеансе Xorg: раскладку показывает X-сервер, переключает её Alt+Shift."""
from desks import InMachine, wait
from desktops.x11 import Server
from hands import ALT, SHIFT


class InXorg(InMachine):
    has_places = True

    def __init__(self, name):
        super().__init__(name)
        self.server = Server(self.env)

    def layout(self):
        return self.server.layout()

    def set_layout(self, lang):
        if self.layout() == lang:
            return
        self.keyboard.chord(ALT, SHIFT)
        wait(lambda: self.layout() == lang, "раскладка не переключилась")
