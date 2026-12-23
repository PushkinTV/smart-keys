"""Окно настроек, трей, уведомления, автозапуск и второй запуск — глазами и руками человека."""
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

from desks import wait

HERE = Path(__file__).resolve().parent
CARD = "4111 1111 1111 1111 "  # номер для проверок, настоящей карты с ним нет


def children(proc):
    """Процессы, которые программа запустила сама."""
    return subprocess.run(["pgrep", "-P", str(proc.pid)], capture_output=True, text=True).stdout.split()


class Helper:
    """Помощник, который живёт в сеансе человека и отвечает строкой на строку."""

    def __init__(self, desk, *command):
        self.proc = desk.run("python3", *command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def ask(self, **what):
        self.proc.stdin.write(json.dumps(what, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()
        return json.loads(self.proc.stdout.readline())

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(5)


class Window(Helper):
    def __init__(self, desk):
        super().__init__(desk, HERE / "eyes.py", "smart-keys")
        self.desk = desk

    def find(self, name, role=None, seconds=8):
        """Видимый элемент с таким названием. Ждёт, пока он появится."""
        end = time.monotonic() + seconds
        while True:
            seen = self.ask()
            for thing in seen:
                if thing["name"] == name and role in (None, thing["role"]):
                    return thing
            assert time.monotonic() < end, f"в окне нет «{name}»: {[t['name'] for t in seen if t['name']]}"
            time.sleep(0.2)

    def says(self, text):
        return any(text in thing["name"] + thing["text"] for thing in self.ask())

    def click(self, name, role=None, near=None):
        """Щёлкает по элементу. `near` — в той же строке, что и этот текст."""
        thing = self.find(name, role)
        if near:
            _, y, _, height = self.find(near)["box"]
            rows = [t for t in self.ask() if t["name"] == name and role in (None, t["role"])]
            thing = min(rows, key=lambda t: abs(t["box"][1] - y - height / 2))
        if self.desk.has_places:
            x, y, width, height = thing["box"]
            self.desk.mouse.click(x + width // 2, y + height // 2, self.desk.screen)
        else:
            self.ask(press=thing["number"])
        time.sleep(0.4)  # человек начинает печатать не сразу

    def is_open(self):
        return any(thing["role"] == "frame" for thing in self.ask())

    def is_active(self):
        return any(thing["role"] == "frame" and thing["active"] for thing in self.ask())


def window(desk, program, check, Pad, is_taken):
    home, keyboard = desk.folder(), desk.keyboard
    env = {**desk.env, "XDG_CONFIG_HOME": str(home)}
    config = home / "smart-keys" / "config.json"

    def read():
        return json.loads(config.read_text(encoding="utf-8"))

    def ok(what, got, want=True):
        check(f"окно: {what}", got, want)

    def front():
        """Человек вернулся в свою программу: пустое поле, русская раскладка."""
        desk.bring(pad)
        pad.fresh("ru")

    def token():
        """Пропуск вперёд: без него Wayland не покажет окно поверх того, где человек печатает."""
        return pad.ask("token") if "WAYLAND_DISPLAY" in env else ""

    def start_again():
        return desk.run(program, env={**env, "XDG_ACTIVATION_TOKEN": token()})

    panel = Helper(desk, HERE / "panel.py")
    panel.proc.stdout.readline()
    eyes = Window(desk)
    pad = None
    main = desk.run(program, env=env)
    try:
        ok("открылось при запуске", eyes.find("Работает", "heading", 15)["name"], "Работает")
        wait(lambda: is_taken(keyboard), "программа не забрала клавиатуру")
        eyes.click("Попробуйте здесь", "entry")
        wait(lambda: eyes.find("Попробуйте здесь", "entry")["focused"], "поле для пробы не получило курсор")
        desk.set_layout("en")
        time.sleep(0.2)  # рука не нажимает букву в тот же миг, когда раскладка сменилась
        keyboard.keys("ghbdtn rfr ltkf ", "en", 0.03)
        time.sleep(0.5)
        ok("проба внутри окна", eyes.find("Попробуйте здесь", "entry")["text"].strip("\ufffc"), "привет как дела ")

        pad = Pad(desk)
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("в программе исправляет", pad.text(), "скинь привет ")
        ok("исправление видно в окне", eyes.says("првиет"))
        keyboard.keys(CARD, "ru")
        wait(lambda: panel.ask(do="notes"), "нет предупреждения о секрете")
        note = panel.ask(do="notes")[0]
        ok("предупредило о номере карты", note["text"].startswith("Похоже, вы вводите секрет"))
        ok("и со звуком", note["sound"])

        ok("второй запуск сразу закончился", start_again().wait(5), 0)
        wait(eyes.is_active, "второй запуск не вывел окно вперёд")
        eyes.click("Программы", "button")
        eyes.find("Открыты сейчас")
        eyes.click("Выкл", "radio button", near="Smart-keys-pad")
        wait(lambda: "smart-keys-pad" in read()["excluded_processes"], "режим не записался")
        pad.close()
        pad = Pad(desk)
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("выключенную программу не трогает", pad.text(), "скинь првиет ")
        start_again().wait(5)
        wait(eyes.is_active, "окно не вышло вперёд")
        eyes.click("Всё", "radio button", near="Smart-keys-pad")
        wait(lambda: "smart-keys-pad" not in read()["excluded_processes"], "режим не записался")

        eyes.click("Общие", "button")
        eyes.find("Показать в папке")
        if desk.has_autostart:
            entry = home / "autostart" / "smart-keys.desktop"
            eyes.click("Запускать вместе с системой")
            wait(entry.exists, "автозапуск не включился")
            ok("автозапуск без окна", "--hidden" in entry.read_text(encoding="utf-8"))
            eyes.find("Запускать вместе с системой")
            time.sleep(0.5)
            eyes.click("Запускать вместе с системой")
            wait(lambda: not entry.exists(), "автозапуск не выключился")
        else:
            ok("автозапуск здесь за человеком, и окно его не обещает", not eyes.says("Запускать вместе с системой"))

        desk.close_window()
        wait(lambda: not eyes.is_open(), "окно не закрылось")
        ok("окно закрыто, программа работает", main.poll(), None)
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("и без окна исправляет", pad.text(), "скинь привет ")

        wait(lambda: panel.ask(do="items"), "нет значка в трее")
        ok("значок в трее один", panel.ask(do="items"), 1)
        about = panel.ask(do="about")
        ok("подсказка значка", about["tip"], "SmartKeys — работает")
        panel.ask(do="click", token=token())
        eyes.find("Работает", "heading")
        ok("щелчок по значку открывает окно", eyes.is_open())
        panel.ask(do="choose", what="Исправлять опечатки")
        wait(lambda: read()["autocorrect"] is False, "меню не выключило опечатки")
        wait(lambda: panel.ask(do="menu")["Исправлять опечатки"][1] is False, "галочка в меню осталась")
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("опечатки выключены", pad.text(), "скинь првиет ")
        panel.ask(do="click", token=token())
        wait(eyes.is_active, "щелчок по значку не вывел окно вперёд")
        panel.ask(do="choose", what="Исправлять опечатки")
        wait(lambda: read()["autocorrect"] is True, "меню не включило опечатки")
        panel.ask(do="choose", what="Пауза на час")
        wait(lambda: panel.ask(do="about")["tip"] == "SmartKeys — пауза", "пауза не началась")
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("пауза из меню", pad.text(), "скинь првиет ")
        ok("пауза не записана в файл", read()["enabled"], True)

        # Обновление: установщик кладёт новый файл на место старого.
        before = set(children(main))
        fresh = Path(f"{program}.new")
        shutil.copy2(program, fresh)
        shutil.copystat(program, fresh)
        os.chown(fresh, 0, os.stat(program).st_gid)
        os.chmod(fresh, 0o2755)
        fresh.replace(program)
        # Окно было открыто, и после обновления оно открывается снова — вторым новым процессом.
        wait(lambda: len(set(children(main)) - before) == 2, "после обновления программа не перезапустилась", 20)
        wait(lambda: is_taken(keyboard), "после обновления программа не забрала клавиатуру", 20)
        time.sleep(0.5)
        eyes.find("Работает", "heading", 15)
        time.sleep(0.5)
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("после обновления перезапустилась сама", pad.text(), "скинь привет ")
        ok("после обновления значок на месте", panel.ask(do="items"), 1)
        desk.shot("updated")

        panel.ask(do="choose", what="Выход")
        ok("выход из меню", main.wait(5), 0)
        wait(lambda: not eyes.is_open(), "окно осталось после выхода")
        wait(lambda: not panel.ask(do="items"), "значок остался после выхода")
        front()
        keyboard.keys("скинь првиет ", "ru")
        ok("после выхода клавиатура цела", pad.text(), "скинь првиет ")
        ok("лишних сообщений не было", len(panel.ask(do="notes")), 1)
    finally:
        if main.poll() is None:
            main.terminate()
            main.wait(5)
        for helper in (pad, panel, eyes):
            helper and helper.close()
