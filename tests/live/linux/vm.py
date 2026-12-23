"""Настоящий рабочий стол в виртуальной машине: клавиши и экран у него как у железа.

    vm.py build ubuntu:26.04 gnome диск.img    сделать диск; ядро ляжет рядом с ним
    vm.py start диск.img                       включить и дождаться, пока человек войдёт
    vm.py run КОМАНДА…                         выполнить внутри от администратора
    vm.py check СЕКУНД КОМАНДА…                то же, но не дольше и, если надо, дважды
    vm.py put ФАЙЛ… ПАПКА                      положить внутрь
    vm.py restart                              перезагрузить
    vm.py shot НАЗВАНИЕ                        снимок экрана в /tmp/smart-keys-shots

Нужны docker, qemu-system-x86 и /dev/kvm. Диск при работе не меняется: каждый запуск — с
чистого места.
"""
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from machine import Machine

HERE = Path(__file__).resolve().parent
SHOTS = Path("/tmp/smart-keys-shots")
SSH = ["-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR",
       "-o", "ConnectTimeout=5"]
USER = "tester"


def do(*command, **more):
    return subprocess.run(list(map(str, command)), check=True, **more)


def build(system, desktop, disk):
    disk = Path(disk).resolve()
    raw = disk.with_suffix(".raw")
    do("docker", "run", "--name", "smart-keys-vm", "-v", f"{HERE}:/live:ro", system, "sh", "/live/image.sh", desktop)
    do("truncate", "-s", "16G", raw)
    do("mkfs.ext4", "-q", "-F", raw)
    with tempfile.TemporaryDirectory() as place:
        do("sudo", "mount", "-o", "loop", raw, place)
        try:
            do("sh", "-c", f"docker export smart-keys-vm | sudo tar -x --xattrs --xattrs-include='*' -C {place}")
            # Без этого система думала бы, что она всё ещё в контейнере.
            do("sudo", "rm", "-f", f"{place}/.dockerenv")
            do("sudo", "sh", "-c", f"echo desk > {place}/etc/hostname; echo 127.0.0.1 localhost desk > {place}/etc/hosts")
            do("sudo", "ln", "-sf", "../run/systemd/resolve/stub-resolv.conf", f"{place}/etc/resolv.conf")
            for name in ("vmlinuz", "initrd.img"):
                [found] = Path(place, "boot").glob(f"{name}-*")
                do("sudo", "install", "-m", "644", found, disk.with_name(name))
        finally:
            do("sudo", "umount", place)
    do("docker", "rm", "smart-keys-vm")
    do("qemu-img", "convert", "-O", "qcow2", raw, disk)
    raw.unlink()


def start(disk):
    disk = Path(disk).resolve()
    SHOTS.mkdir(exist_ok=True)
    do("qemu-system-x86_64", "-machine", "q35,accel=kvm,i8042=off", "-cpu", "host", "-smp", "4", "-m", "6G",
       "-drive", f"file={disk},if=virtio,format=qcow2,snapshot=on",
       "-kernel", disk.with_name("vmlinuz"), "-initrd", disk.with_name("initrd.img"),
       "-append", "root=/dev/vda rw console=ttyS0 systemd.firstboot=off",
       "-device", "virtio-vga,xres=1280,yres=800", "-device", "virtio-keyboard-pci", "-device", "virtio-tablet-pci",
       "-netdev", "user,id=net,hostfwd=tcp:127.0.0.1:2222-:22", "-device", "virtio-net-pci,netdev=net",
       "-qmp", "tcp:127.0.0.1:4444,server=on,wait=off", "-display", "none", "-daemonize",
       "-serial", f"file:{SHOTS}/console.log")
    wait_for_desktop()


def inside(command, **more):
    return subprocess.run(["ssh", *SSH, "-p", "2222", "root@127.0.0.1", command], **more)


def wait_for_desktop(seconds=240):
    """Человек вошёл, когда на экране сеанс его рабочего стола."""
    ready = f"runuser -u {USER} -- env XDG_RUNTIME_DIR=/run/user/$(id -u {USER}) " \
            "systemctl --user is-active --quiet graphical-session.target"
    end = time.monotonic() + seconds
    while inside(ready, stderr=subprocess.DEVNULL, stdout=subprocess.DEVNULL).returncode:
        if time.monotonic() > end:
            shot("no-desktop")
            sys.exit("рабочий стол не открылся")
        time.sleep(2)
    time.sleep(5)


def restart():
    # GNOME, который завис при выключении в первую минуту после входа, считает, что виноваты
    # чужие расширения, и выключает их все. С ним это бывает: раз на полторы сотни.
    early = f"/run/user/$(id -u {USER})/gnome-shell-disable-extensions"
    inside(f"timeout 90 sh -c 'while [ -e {early} ]; do sleep 1; done'")
    inside("systemctl reboot")
    time.sleep(8)
    wait_for_desktop()


def shot(name):
    Machine("127.0.0.1").shot(SHOTS / f"{name}.png")


def put(*names):
    *files, folder = names
    inside(f"mkdir -p {folder}", check=True)
    do("scp", *SSH, "-q", "-r", "-P", "2222", *files, f"root@127.0.0.1:{folder}/")


def run(*command):
    sys.exit(inside(" ".join(command)).returncode)


def check(seconds, *command):
    """Чужая занятая машина изредка не успевает и сама по себе. Настоящая поломка повторится."""
    for attempt in ("первого", "второго"):
        try:
            if not inside(" ".join(command), timeout=int(seconds)).returncode:
                return
        except subprocess.TimeoutExpired:
            print(f"не уложилось в {seconds} с")
        print(f"::warning::не прошло с {attempt} раза: {' '.join(command)}", flush=True)
        with open(SHOTS / f"journal-{time.strftime('%H%M%S')}.log", "w") as journal:
            inside("journalctl -b --no-pager", stdout=journal)
        restart()  # от неудачной проверки могли остаться программы и окна
    sys.exit(1)


if __name__ == "__main__":
    globals()[sys.argv[1]](*sys.argv[2:])
