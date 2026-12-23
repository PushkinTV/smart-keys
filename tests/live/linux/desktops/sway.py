"""sway: две раскладки, между ними — Alt+Shift. Работает и в виртуальной машине, и без неё —
в сеансе без монитора (`sway_session.sh`)."""
import json
import os
import pwd
import subprocess
import time
from pathlib import Path

from desks import LANGS, Desk, InMachine, wait
from hands import ALT, ENTER, LOGO, SHIFT, SPACE, e

OWN = "SmartKeys virtual keyboard"
#: Меню запуска: первые два рисует сам Wayland, dmenu работает через X11.
MENUS = {"fuzzel": "fuzzel --dmenu", "rofi": "rofi -dmenu", "dmenu": "dmenu"}


def own_places(desk, program, check, Copy, Pad, is_taken):
    """Меню запуска и экран блокировки. О том, что клавиатура у них, sway не рассказывает."""
    copy, kb = Copy(desk, program), desk.keyboard
    pad = Pad(desk)
    try:
        def in_window(when):
            pad.fresh("en")
            kb.keys("ghbdtn rfr ltkf ", "en", 0.03)
            check(f"{when}: в окне исправляет", pad.text(), "привет как дела ")

        in_window("до меню")
        for name, command in MENUS.items():
            answer = copy.folder / name
            desk.set_layout("en")
            menu = desk.run("sh", "-c", f"echo | {command} > {answer}")
            time.sleep(1.5)
            kb.keys("ghbdtn rfr ltkf", "en", 0.03)
            desk.shot(name)
            kb.key(ENTER)
            menu.wait(5)
            check(f"{name}: не тронуто", answer.read_text(encoding="utf-8").strip(), "ghbdtn rfr ltkf")
            in_window(f"после {name}")

        desk.set_layout("en")
        kb.chord(LOGO, e.KEY_L)
        wait(desk.is_locked, "экран не заблокировался")
        time.sleep(3)  # без видеокарты экран блокировки рисуется не сразу
        kb.keys("ghbdtn", "en", 0.05)
        desk.shot("locked")
        kb.key(ENTER)
        wait(lambda: not desk.is_locked(), "пароль не подошёл", 15)
        check("пароль на экране блокировки дошёл как есть", desk.is_locked(), False)
        time.sleep(1.5)  # Hyprland о разблокировке не говорит, и программа проверяет сама
        in_window("после блокировки")
    finally:
        pad.close()
        copy.close()


def keyboards(desk, program, check, Copy, Pad, is_taken):
    """Раскладки выбраны только для одной клавиатуры, по имени. Новой клавиатуре, а наша для
    рабочего стола новая, достались бы другие."""
    kb = desk.keyboard

    def like_his(what):
        own, person = desk.named(OWN), desk.named(kb.device.name)
        check(f"{what}: наша клавиатура — как у человека", *([k[a] for a in desk.same] for k in (own, person)))

    def works(what, pad):
        pad.fresh("en")
        kb.keys("ghbdtn rfr ltkf ", "en", 0.03)
        check(f"{what}: чужая раскладка", pad.text(), "привет как дела ")
        kb.chord(LOGO, SPACE)
        wait(lambda: desk.layout() == "en", "Super+пробел не переключил раскладку")
        kb.chord(LOGO, SPACE)
        wait(lambda: desk.layout() == "ru", "Super+пробел не переключил раскладку обратно")
        kb.keys("скинь првиет ", "ru")
        check(f"{what}: переключает сам человек", pad.text(), "привет как дела скинь привет ")

    for what, settings in desk.settings().items():
        copy = pad = None
        try:
            desk.configure(settings)
            desk.set_layout("ru")
            copy = Copy(desk, program)
            check(f"{what}: выбранная раскладка осталась", desk.layout(), "ru")
            like_his(what)
            pad = Pad(desk)
            works(what, pad)
            # Перечитав настройки, рабочий стол забывает всё, о чём его просили на ходу.
            desk.configure(settings)
            wait(lambda: desk.layouts() == 2, "настройки перечитаны, а раскладок нет")
            time.sleep(0.5)
            like_his(f"{what}, настройки перечитаны")
            works(f"{what}, настройки перечитаны", pad)
        finally:
            pad and pad.close()
            copy and copy.close()
            desk.configure("")


class Sway:
    """Чем sway отличается для человека за компьютером."""

    terminal = ["foot"]
    has_autostart = False
    own = (own_places, keyboards)
    #: В чём наша клавиатура должна повторять клавиатуру человека.
    same = ("xkb_layout_names", "repeat_delay", "repeat_rate", "xkb_active_layout_index")

    def settings(self):
        his = self.named(self.keyboard.device.name)["identifier"]
        alone = f"""
            input type:keyboard xkb_layout us
            input "{his}" {{
                xkb_layout us,ru
                repeat_delay 350
                repeat_rate 40
            }}"""
        return {"раскладки только у одной": alone, "Num Lock включён сразу": "input type:keyboard xkb_numlock enabled"}

    def layouts(self):
        return len(self.named(OWN)["xkb_layout_names"])

    def named(self, name):
        """Клавиатура, как её описывает sway."""
        said = json.loads(self.out("swaymsg", "--raw", "--type", "get_inputs"))
        return next((k for k in said if k["type"] == "keyboard" and k["name"] == name), None)

    def layout(self):
        # Пока программа работает, печатает человек через её клавиатуру.
        used = self.named(OWN) or self.named(self.keyboard.device.name)
        return LANGS[used["xkb_active_layout_index"]]

    def set_layout(self, lang):
        if self.layout() != lang:
            self.keyboard.chord(ALT, SHIFT)
            wait(lambda: self.layout() == lang, "раскладка не переключилась")

    def bring(self, pad):
        self.out("swaymsg", '[app_id="smart-keys-pad"] focus')

    def close_window(self):
        self.out("swaymsg", "kill")

    def is_locked(self):
        return not subprocess.run(["pgrep", "-x", "swaylock"], stdout=subprocess.DEVNULL).returncode

    def configure(self, settings):
        """Дописывает настройки клавиатур и велит sway их перечитать."""
        file = Path(self.user.pw_dir, ".config/sway/keyboards")
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(settings + "\n", encoding="utf-8")
        self.out("swaymsg", "reload")
        time.sleep(1)


class Here(Sway, Desk):
    """Сеанс без монитора: клавиатура и мышь — через ядро."""

    def __init__(self, session):
        lines = Path(session).read_text(encoding="utf-8").splitlines()
        env = dict(line.split("=", 1) for line in lines if "=" in line)
        super().__init__(pwd.getpwuid(os.stat(session).st_uid), env)

    def shot(self, name):
        self.out("grim", f"/tmp/smart-keys-shots/{name}.png")


class There(Sway, InMachine):
    """Настоящий рабочий стол в виртуальной машине."""


def Desktop(who):  # noqa: N802 — так его зовут все
    return Here(who) if "/" in who else There(who)
