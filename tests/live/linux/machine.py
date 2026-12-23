"""Виртуальная машина снаружи: клавиатура, мышь и экран её «железа» (QEMU, протокол QMP)."""
import json
import socket


class Machine:
    #: Под этим адресом компьютер с QEMU виден изнутри машины.
    HOST = "10.0.2.2"
    PORT = 4444

    def __init__(self, host=HOST):
        self.line = socket.create_connection((host, self.PORT), 10).makefile("rw", encoding="utf-8")
        self.line.readline()  # приветствие
        self.ask("qmp_capabilities")

    def ask(self, command, **args):
        self.line.write(json.dumps({"execute": command, "arguments": args}) + "\n")
        self.line.flush()
        while True:
            said = json.loads(self.line.readline())
            assert "error" not in said, said
            if "return" in said:
                return said["return"]

    def events(self, *events):
        self.ask("input-send-event", events=[{"type": kind, "data": data} for kind, data in events])

    def shot(self, file):
        self.ask("screendump", filename=str(file), format="png")
