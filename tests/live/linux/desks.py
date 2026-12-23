"""Рабочие столы, на которых идут проверки. Чем каждый отличается для человека за
компьютером, написано в `desktops`."""
import importlib
import os
import pwd
import subprocess
import tempfile
import time
from pathlib import Path

import hands
from hands import ALT, TAB
from machine import Machine

LANGS = ["en", "ru"]


#: Что сделать, если чего-то не дождались. Окна ещё открыты, и на снимке видно почему.
on_trouble = []


def wait(ready, complaint, seconds=10):
    end = time.monotonic() + seconds
    while not ready():
        if time.monotonic() > end:
            for act in on_trouble:
                act()
            raise AssertionError(complaint)
        time.sleep(0.05)


class Desk:
    """Рабочий стол. Программы на нём запускаются от имени его хозяина."""

    #: Чем открыть в терминале программу.
    terminal = None
    screen = (1280, 800)
    #: Окно само знает, где оно на экране.
    has_places = False
    #: Рабочий стол сам запускает программы из автозапуска.
    has_autostart = True
    #: Проверки, которые есть только у этого рабочего стола.
    own = ()

    def __init__(self, user, env):
        self.user, self.env = user, env
        self.keyboard, self.mouse = self.plug_in()

    def plug_in(self):
        return hands.Keyboard(), hands.Mouse()

    def run(self, *command, env=None, **more):
        user = self.user
        return subprocess.Popen(
            list(map(str, command)), env=env or self.env, user=user.pw_uid, group=user.pw_gid,
            extra_groups=os.getgrouplist(user.pw_name, user.pw_gid), cwd=user.pw_dir, **more)

    def out(self, *command):
        return self.run(*command, stdout=subprocess.PIPE, text=True).communicate()[0].strip()

    def folder(self):
        folder = tempfile.mkdtemp(prefix="smart_keys_live_")
        os.chown(folder, self.user.pw_uid, self.user.pw_gid)
        return Path(folder)

    def layout(self):
        raise NotImplementedError

    def set_layout(self, lang):
        raise NotImplementedError

    def bring(self, pad):
        """Человек вернулся в свою программу."""
        pad.ask("front")

    def close_window(self):
        """Закрывает окно, которое сейчас впереди."""
        self.keyboard.chord(ALT, hands.e.KEY_F4)

    def shot(self, name):
        """Снимок экрана — посмотреть глазами."""


class InMachine(Desk):
    """Настоящий рабочий стол в виртуальной машине (`vm.py`). Клавиши, мышь и экран — её
    «железо», а программы запускаются оттуда же, откуда их запускает меню рабочего стола."""

    def __init__(self, name):
        user = pwd.getpwnam(name)
        runtime = f"/run/user/{user.pw_uid}"
        self.user = user
        self.env = {"HOME": user.pw_dir, "PATH": os.environ["PATH"], "XDG_RUNTIME_DIR": runtime,
                    "DBUS_SESSION_BUS_ADDRESS": f"unix:path={runtime}/bus"}
        self.machine = Machine()
        said = Desk.run(self, "systemctl", "--user", "show-environment", stdout=subprocess.PIPE, text=True)
        own = dict(line.split("=", 1) for line in said.communicate()[0].splitlines() if "=" in line)
        super().__init__(user, {**own, **self.env})

    def plug_in(self):
        return hands.MachineKeyboard(self.machine), hands.MachineMouse(self.machine)

    def run(self, *command, **more):
        return super().run("systemd-run", "--user", "--scope", "--quiet", "--collect", "--", *command, **more)

    def bring(self, pad):
        if not pad.ask("focused"):
            self.keyboard.chord(ALT, TAB)

    def session(self):
        said = subprocess.run(["loginctl", "show-seat", "seat0", "--property=ActiveSession", "--value"],
                              capture_output=True, text=True, check=True)
        return said.stdout.strip()

    def lock(self):
        subprocess.run(["loginctl", "lock-session", self.session()], check=True)

    def is_locked(self):
        said = subprocess.run(["loginctl", "show-session", self.session(), "--property=LockedHint", "--value"],
                              capture_output=True, text=True, check=True)
        return said.stdout.strip() == "yes"

    def shot(self, name):
        self.machine.shot(f"/tmp/smart-keys-shots/{name}.png")


def find(name, who):
    """Рабочий стол по названию: `x11`, `gnome`…"""
    return importlib.import_module(f"desktops.{name}").Desktop(who)
