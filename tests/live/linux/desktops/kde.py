"""KDE Plasma в Wayland, две раскладки, между ними — Super+Alt+K."""
import subprocess
import time
from pathlib import Path

from desks import LANGS, InMachine, wait
from hands import ALT, LOGO, SHIFT, e
from shell import layout_stays, old_program, own_places, password_window, secret_after_lock


def set_options(desk, options):
    """Записывает настройки раскладок и сообщает о них, как «Параметры системы»."""
    config = Path(desk.user.pw_dir, ".config", "kxkbrc")
    config.write_text(f"[Layout]\nLayoutList=us,ru\nUse=true\n{options}", encoding="utf-8")
    # Plasma 6 узнаёт об этом от KConfig (имя ключа — байтами), Plasma 5 — отдельным сигналом.
    desk.out("busctl", "--user", "emit", "/kxkbrc", "org.kde.kconfig.notify", "ConfigChanged", "a{saay}",
             "1", "Layout", "1", "7", *map(str, b"Options"))
    desk.out("busctl", "--user", "emit", "/Layouts", "org.kde.keyboard", "reloadConfig")
    time.sleep(1)


def layout_keys(desk, program, check, Copy, Pad, is_taken):
    """Раскладку переключают Alt+Shift: об этом KWin говорит только после следующей буквы."""
    copy, pad, keyboard = Copy(desk, program), None, desk.keyboard
    try:
        pad = Pad(desk)
        set_options(desk, "Options=grp:alt_shift_toggle\nResetOldOptions=true\n")
        pad.fresh("en")
        keyboard.chord(ALT, SHIFT)
        keyboard.keys("првиет ", "ru")
        check("Alt+Shift: слово сразу после переключения", pad.text(), "привет ")
        pad.fresh("ru")
        keyboard.chord(ALT, SHIFT)
        keyboard.keys("ghbdtn ", "en")
        check("Alt+Shift: обратно и слово в чужой раскладке", pad.text(), "привет ")
        check("Alt+Shift: раскладка переключилась", desk.layout(), "ru")
    finally:
        set_options(desk, "")
        pad and pad.close()
        copy.close()


def overview(desk, program, check, Copy, Pad, is_taken):
    """Строка поиска в обзоре окон. Текущим KWin при этом считает окно под ним."""
    copy, pad, keyboard = Copy(desk, program), None, desk.keyboard
    try:
        pad = Pad(desk)
        pad.fresh("en")
        keyboard.chord(LOGO, e.KEY_W)
        time.sleep(1.5)
        keyboard.keys("ghbdtn rfr ", "en", 0.05)
        time.sleep(0.5)
        desk.shot("overview")
        check("обзор окон: слова в поиске не тронуты", desk.layout(), "en")
        keyboard.chord(LOGO, e.KEY_W)
        time.sleep(1.5)
        check("обзор окон: в окно под ним ничего не попало", pad.text(), "")
        # Печатаем сразу: Plasma 5 не говорит окну, что фокус вернулся, хотя буквы уже у него.
        keyboard.keys("ghbdtn ", "en")
        check("обзор закрыт: снова исправляет", pad.text(), "привет ")
    finally:
        pad and pad.close()
        copy.close()


def kwin_crash(desk, program, check, Copy, Pad, is_taken):
    """KWin упал. Он открывается снова, программы остаются — и наша тоже."""
    copy, pad = Copy(desk, program), None
    try:
        # Ровно это имя: рядом работает `kwin_wayland_wrapper`, он-то KWin и запускает.
        subprocess.run(["pkill", "-KILL", "-x", "kwin_wayland"], check=True)
        time.sleep(6)
        wait(copy.has_keyboard, "после сбоя KWin программа не вернулась", 20)
        pad = Pad(desk)
        pad.fresh("ru")
        desk.keyboard.keys("скинь првиет ", "ru")
        check("KWin упал и открылся снова: исправляет", pad.text(), "скинь привет ")
    finally:
        pad and pad.close()
        copy.close()


class Desktop(InMachine):
    terminal = ["konsole", "--separate", "-e"]
    own = [own_places, secret_after_lock, layout_keys, layout_stays, old_program, overview, password_window, kwin_crash]

    def layout(self):
        # Ответ: `u 0`.
        said = self.out("busctl", "--user", "call", "org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts", "getLayout")
        return LANGS[int(said.split()[1])]

    def set_layout(self, lang):
        if self.layout() == lang:
            return
        self.keyboard.chord(LOGO, ALT, e.KEY_K)
        wait(lambda: self.layout() == lang, "раскладка не переключилась")
