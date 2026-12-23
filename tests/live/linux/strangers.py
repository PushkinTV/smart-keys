"""Другой пользователь того же компьютера: чужую клавиатуру программа ему отдать не должна.

Проверка сама заводит пользователя и удаляет его, поэтому годится только для машины, на
которой не жалко ничего. И идёт последней: Xorg с видеодрайвером-пустышкой после смены
консоли клавиатуры теряет, с программой и без неё.
"""
import os
import pwd
import signal
import subprocess
import time

from desks import wait

GUEST = "smart-keys-guest"
UNIT = "smart-keys-guest"
# Свободная консоль, на которой «входит» второй человек.
CONSOLE = 9


def out(*command):
    return subprocess.run(command, capture_output=True, text=True, check=True).stdout.strip()


def busy(pid):
    """Сколько секунд процессора процесс потратил."""
    times = open(f"/proc/{pid}/stat", encoding="utf-8").read().rsplit(")", 1)[1].split()
    return (int(times[11]) + int(times[12])) / os.sysconf("SC_CLK_TCK")


def strangers(desk, program, check, Copy, is_taken):
    keyboard = desk.keyboard

    def ok(what, got, want=True):
        check(f"чужой: {what}", got, want)

    subprocess.run(["useradd", "--create-home", GUEST], check=True)
    guest = pwd.getpwnam(GUEST)
    home = out("cat", "/sys/class/tty/tty0/active").removeprefix("tty")
    session = out("loginctl", "show-seat", "seat0", "--property=ActiveSession", "--value")
    screen = subprocess.Popen(["Xvfb", ":77", "-ac", "-nolisten", "tcp"], stderr=subprocess.DEVNULL)
    copy = None
    try:
        time.sleep(1)
        # Всё, что можно подделать: шина, номер чужого сеанса, место.
        fake = {
            "PATH": os.environ["PATH"], "HOME": guest.pw_dir, "DISPLAY": ":77", "XDG_SESSION_ID": session,
            "DBUS_SYSTEM_BUS_ADDRESS": "unix:path=/nonexistent", "XDG_RUNTIME_DIR": guest.pw_dir,
        }
        for seat in ["seat0", "../../../tmp/seat"]:
            proc = subprocess.Popen(
                [program, "--hidden", "--no-mutex", "--no-tray", "--config", f"{guest.pw_dir}/config.json"],
                env={**fake, "XDG_SEAT": seat}, user=guest.pw_uid, group=guest.pw_gid, extra_groups=[],
                cwd=guest.pw_dir, stderr=subprocess.DEVNULL)
            time.sleep(5)
            ok(f"запущена и работает ({seat})", proc.poll(), None)
            ok(f"клавиатуру не получила ({seat})", is_taken(keyboard), False)
            typist = out("pgrep", "-P", str(proc.pid))
            before = busy(typist)
            time.sleep(2)
            ok(f"и не крутится впустую ({seat})", busy(typist) - before < 0.2)
            proc.terminate()
            proc.wait(5)

        copy = Copy(desk, program)
        subprocess.run(["systemd-run", "--quiet", "--collect", f"--unit={UNIT}", f"--uid={GUEST}", "-p", "PAMName=login",
                        "-p", f"TTYPath=/dev/tty{CONSOLE}", "-p", "StandardInput=tty-force", "-E", "XDG_SEAT=seat0",
                        "-E", f"XDG_VTNR={CONSOLE}", "sleep", "300"], check=True)
        time.sleep(1)
        for what, stop in [("", False), (", второй процесс остановлен", True)]:
            if stop:
                # О смене сеанса сообщает второй процесс, а его человек остановить может.
                os.kill(copy.proc.pid, signal.SIGSTOP)
            subprocess.run(["chvt", str(CONSOLE)], check=True)
            wait(lambda: out("loginctl", "show-seat", "seat0", "--property=ActiveSession", "--value") != session,
                 "второй человек не вошёл")
            time.sleep(1)
            ok(f"за компьютером другой: клавиатура отдана{what}", copy.has_keyboard(), False)
            subprocess.run(["chvt", home], check=True)
            os.kill(copy.proc.pid, signal.SIGCONT)
            wait(copy.has_keyboard, "человек вернулся, а программа нет")
            ok(f"вернулся: снова работает{what}", copy.has_keyboard())
    finally:
        subprocess.run(["chvt", home])
        copy and copy.close()
        screen.terminate()
        subprocess.run(["systemctl", "stop", UNIT], stderr=subprocess.DEVNULL)
        time.sleep(1)
        subprocess.run(["userdel", "--remove", "--force", GUEST], stderr=subprocess.DEVNULL)
