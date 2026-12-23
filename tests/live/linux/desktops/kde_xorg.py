"""KDE Plasma в сеансе Xorg: в Kubuntu 24.04 он открывается, если ничего не выбирать."""
import time

from desktops import kde
from hands import ALT, LOGO, e
from shell import layout_stays, own_places, password_window, secret_after_lock


class Desktop(kde.Desktop):
    own = [own_places, secret_after_lock, kde.layout_keys, layout_stays, kde.overview, password_window]

    def set_layout(self, lang):
        # Увидев новую клавиатуру, Plasma настраивает раскладки заново и ненадолго забывает своё
        # сочетание клавиш. Человек нажал бы ещё раз.
        for _ in range(5):
            if self.layout() == lang:
                return
            self.keyboard.chord(LOGO, ALT, e.KEY_K)
            time.sleep(0.5)
        raise AssertionError("раскладка не переключилась")
