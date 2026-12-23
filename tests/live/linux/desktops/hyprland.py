"""Hyprland: две раскладки, между ними — Alt+Shift. Только в виртуальной машине: ему нужна
видеокарта."""
import json
import time
from pathlib import Path

from desks import LANGS, InMachine, wait
from desktops.sway import OWN, keyboards, own_places
from hands import ALT, SHIFT


class Desktop(InMachine):
    terminal = ["foot"]
    has_autostart = False
    own = (own_places, keyboards)
    same = ("layout", "variant", "options", "active_keymap")

    def settings(self):
        his = self.named(self.keyboard.device.name)["name"]
        # Сочетание для смены раскладки в Hyprland часто тоже назначают одной клавиатуре.
        alone = f"""
            input {{
                kb_layout = us
                kb_options =
            }}
            device {{
                name = {his}
                kb_layout = us,ru
                kb_options = grp:alt_shift_toggle
            }}
            unbind = SUPER, space
            bind = SUPER, space, exec, hyprctl switchxkblayout {his} next"""
        lamp = """
            input {
                numlock_by_default = true
            }"""
        return {"раскладки только у одной": alone, "Num Lock включён сразу": lamp}

    def layouts(self):
        return len(self.named(OWN)["layout"].split(","))

    def named(self, name):
        """Клавиатура, как её описывает Hyprland."""
        said = json.loads(self.out("hyprctl", "-j", "devices"))
        return next((k for k in said["keyboards"] if k["name"] == name.lower().replace(" ", "-")), None)

    def layout(self):
        # Пока программа работает, печатает человек через её клавиатуру.
        used = self.named(OWN) or self.named(self.keyboard.device.name)
        return LANGS[used["active_layout_index"]]

    def set_layout(self, lang):
        if self.layout() != lang:
            self.keyboard.chord(ALT, SHIFT)
            wait(lambda: self.layout() == lang, "раскладка не переключилась")

    def bring(self, pad):
        self.out("hyprctl", "dispatch", "focuswindow", "class:smart-keys-pad")

    def close_window(self):
        self.out("hyprctl", "dispatch", "killactive")

    def is_locked(self):
        return json.loads(self.out("hyprctl", "-j", "locked"))["locked"]

    def configure(self, settings):
        """Дописывает настройки клавиатур и велит Hyprland их перечитать."""
        Path(self.user.pw_dir, ".config/hypr/keyboards.conf").write_text(settings + "\n", encoding="utf-8")
        self.out("hyprctl", "reload")
        time.sleep(1)
