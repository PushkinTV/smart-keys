"""То, что относится к самому рабочему столу: расширение GNOME, поиск, экран блокировки, вопросы
о пароле, программы для X11."""
import re
import time

import hands
from desks import wait
from hands import ALT, CTRL, ENTER, LOGO
from window import HERE, Helper, Window

EXTENSION = "smart-keys@pushkintv.github.io"


def extension_new(desk, program, check, Copy, Pad, is_taken):
    """Программу только что поставили: новые расширения GNOME видит при следующем входе."""
    main, eyes = desk.run(program), Window(desk)
    try:
        wait(lambda: eyes.says("Нужно расширение для GNOME"), "окно не говорит о расширении", 20)
        desk.shot("extension-needed")
        check("расширение: без него клавиатура у программы", is_taken(desk.keyboard), desk.works_without_extension)
        eyes.click("Включить расширение", "button")
        time.sleep(1.5)
        desk.shot("extension-asked")
        listed = desk.out("gsettings", "get", "org.gnome.shell", "enabled-extensions")
        check("расширение: включится при входе", EXTENSION in listed, True)
        # Прослойка для старых программ запускается от первого же вопроса к ней.
        check("расширение: Xwayland зря не разбудили", desk.out("pgrep", "-x", "Xwayland"), "")
    finally:
        main.terminate()
        main.wait(5)
        eyes.close()


def extension_off(desk, program, check, Copy, Pad, is_taken):
    """Расширение выключили и снова включили, пока программа работает."""
    copy = Copy(desk, program)
    pad = Pad(desk)
    try:
        def typed():
            pad.fresh("ru")
            desk.keyboard.keys("скинь првиет ", "ru")
            return pad.text()

        check("расширение: работает", typed(), "скинь привет ")
        desk.out("gnome-extensions", "disable", EXTENSION)
        time.sleep(1)
        check("расширение: выключено — не исправляет", typed(), "скинь првиет ")
        desk.out("gnome-extensions", "enable", EXTENSION)
        time.sleep(1)
        check("расширение: включили — снова исправляет", typed(), "скинь привет ")
    finally:
        pad.close()
        copy.close()


def all_extensions_off(desk, program, check, Copy, Pad, is_taken):
    """Выключены все расширения разом. Так делает и сам GNOME, если он упал сразу после входа."""
    key = "org.gnome.shell", "disable-user-extensions"
    desk.out("gsettings", "set", *key, "true")
    panel, eyes = Helper(desk, HERE / "panel.py"), Window(desk)
    panel.proc.stdout.readline()
    main = desk.run(program)
    try:
        wait(lambda: eyes.says("Нужно расширение для GNOME"), "окно не говорит о расширении", 20)
        eyes.click("Включить расширение", "button")
        wait(lambda: panel.ask(do="notes"), "программа не сказала, что включатся все расширения")
        time.sleep(1)
        check("все расширения выключены: сначала предупредила", desk.out("gsettings", "get", *key), "true")
        eyes.click("Включить расширение", "button")
        wait(lambda: is_taken(desk.keyboard), "программа не заработала")
        check("все расширения выключены: включила вторым нажатием", desk.out("gsettings", "get", *key), "false")
    finally:
        desk.out("gsettings", "set", *key, "false")
        main.terminate()
        main.wait(5)
        eyes.close()
        panel.close()


def own_places(desk, program, check, Copy, Pad, is_taken):
    """Там, где печатают в самом рабочем столе: окно «Выполнить» и экран блокировки."""
    copy, kb = Copy(desk, program), desk.keyboard
    try:
        # Исправленная команда создала бы файлы с другими именами.
        home = copy.folder
        desk.set_layout("en")
        kb.chord(ALT, hands.e.KEY_F2)
        time.sleep(1)
        kb.keys(f"touch {home}/ghbdtn {home}/rfr ", "en", 0.03)
        desk.shot("run-command")
        kb.key(ENTER)
        time.sleep(1.5)
        made = sorted(file.name for file in home.iterdir() if re.fullmatch(r"[a-zа-я]+", file.name))
        check("окно «Выполнить» не тронуто", made, ["ghbdtn", "rfr"])

        desk.lock()
        wait(desk.is_locked, "экран не заблокировался")
        wait(lambda: not copy.has_keyboard(), "на экране блокировки клавиатура осталась у программы")
        time.sleep(1.5)
        kb.keys("ghbdtn", "en", 0.05)
        desk.shot("locked")
        kb.key(ENTER)
        wait(lambda: not desk.is_locked(), "пароль не подошёл", 15)
        check("пароль на экране блокировки дошёл как есть", desk.is_locked(), False)
        wait(copy.has_keyboard, "после разблокировки программа не вернулась")
        time.sleep(3)  # Ubuntu снова запускает значки рабочего стола, и они забирают фокус
        pad = Pad(desk)
        try:
            pad.fresh("ru")
            kb.keys("скинь првиет ", "ru")
            check("после разблокировки исправляет", pad.text(), "скинь привет ")
            pad.fresh("ru", "secret")
            kb.keys("првиет ", "ru")
            check("после разблокировки: поле пароля не тронуто", pad.text("secret"), "првиет ")
        finally:
            pad.close()
    finally:
        copy.close()


def secret_after_lock(desk, program, check, Copy, Pad, is_taken):
    """Экран закрылся посреди пароля. На это время программа перестаёт слушать поля, и о том, что
    курсор всё ещё в поле пароля, ей потом никто не скажет."""
    copy, pad = Copy(desk, program), None

    def cover(on):
        saver = "org.freedesktop.ScreenSaver"
        desk.out("busctl", "--user", "emit", "/" + saver.replace(".", "/"), saver, "ActiveChanged", "b", on)
    try:
        pad = Pad(desk)
        pad.fresh("ru", "secret")
        cover("true")
        wait(lambda: not copy.has_keyboard(), "экран закрыт, а клавиатура осталась у программы")
        cover("false")
        wait(copy.has_keyboard, "экран открылся, а программа не вернулась")
        time.sleep(0.5)
        desk.keyboard.keys("првиет ", "ru")
        check("экран закрывали посреди пароля: пароль не тронут", pad.text("secret"), "првиет ")
        pad.fresh("ru")
        desk.keyboard.keys("скинь првиет ", "ru")
        check("экран закрывали посреди пароля: в обычном поле исправляет", pad.text(), "скинь привет ")
    finally:
        pad and pad.close()
        copy.close()


def overview(desk, program, check, Copy, Pad, is_taken):
    """Поиск рабочего стола: там набирают названия программ и файлов."""
    copy, pad, kb = Copy(desk, program), None, desk.keyboard
    try:
        pad = Pad(desk)
        desk.set_layout("en")
        kb.key(LOGO)
        time.sleep(1.5)
        kb.keys("ghbdtn rfr ", "en", 0.05)
        time.sleep(0.5)
        desk.shot("overview")
        for key in (hands.e.KEY_A, hands.e.KEY_C):
            kb.chord(CTRL, key)
        for _ in range(2):
            kb.key(hands.ESC)
            time.sleep(1)
        pad.fresh("en")
        kb.chord(CTRL, hands.e.KEY_V)
        check("поиск рабочего стола не тронут", pad.text(), "ghbdtn rfr ")
    finally:
        pad and pad.close()
        copy.close()


def layout_stays(desk, program, check, Copy, Pad, is_taken):
    """Слово печатается в другой раскладке, а потом возвращается прежняя. О ней рабочий стол мог
    бы узнать раньше, чем о последних буквах."""
    copy, pad = Copy(desk, program, switch_system_layout=False), None
    try:
        pad = Pad(desk)
        seen = set()
        for _ in range(10):
            pad.fresh("en")
            desk.keyboard.burst("Ghbdtn rfr ltkf " * 4, "en")
            seen.add((pad.text(), desk.layout()))
        check("раскладка остаётся прежней: залпом, 120 слов", seen, {("Привет как дела " * 4, "en")})
    finally:
        pad and pad.close()
        copy.close()


def old_program(desk, program, check, Copy, Pad, is_taken):
    """Программа для X11: в Wayland она работает через прослойку, Xwayland."""
    copy, pad, keyboard = Copy(desk, program), None, desk.keyboard
    desk.env["GDK_BACKEND"] = "x11"
    try:
        pad = Pad(desk)
        pad.fresh("ru")
        keyboard.burst("Скинь Првиет, Маша! сеглдня\n", "ru")
        check("программа для X11: залпом", pad.text(), "Скинь Привет, Маша! сегодня\n")
        pad.fresh("en")
        keyboard.burst("ghbdtn rfr ltkf ", "en")
        check("программа для X11: чужая раскладка", pad.text(), "привет как дела ")
        pad.fresh("ru", "secret")
        keyboard.keys("првиет ", "ru")
        check("программа для X11: поле пароля", pad.text("secret"), "првиет ")
    finally:
        del desk.env["GDK_BACKEND"]
        pad and pad.close()
        copy.close()


def password_window(desk, program, check, Copy, Pad, is_taken):
    """Окно, в котором пароль спрашивает система."""
    copy = Copy(desk, program)
    try:
        desk.set_layout("en")
        # Окно появляется в сеансе того, кто запустил pkexec, а сами проверки работают не в нём.
        asked = desk.run("sh", "-c", "pkexec true; exit $?")
        time.sleep(3)
        desk.keyboard.keys("ghbdtn", "en", 0.05)
        desk.shot("password")
        desk.keyboard.key(ENTER)
        wait(lambda: asked.poll() is not None, "пароль не подошёл", 15)
        check("пароль в окне системы дошёл как есть", asked.returncode, 0)
    finally:
        copy.close()
