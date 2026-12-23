# -*- coding: utf-8 -*-
"""Показывает, какими кусками терминал отдаёт ввод программе и что вышло в строке.

    python3 chunks.py <файл для ответа>

Сам не должен тормозить: файл пишет другой поток. `stalls` — когда и на сколько приёмник
всё же замирал: тогда куски слипаются не по вине SmartKeys.
"""
import codecs
import json
import os
import select
import sys
import threading
import time
import tty

out = sys.argv[1]
line, log, stalls, start = [], [], [], time.monotonic()


def write():
    known = None
    while True:
        time.sleep(0.06)
        state = json.dumps({"line": "".join(line), "log": log[:], "stalls": stalls[:]})
        if state != known:
            with open(out + ".tmp", "w", encoding="utf-8") as f:
                f.write(state)
            os.replace(out + ".tmp", out)
            known = state


threading.Thread(target=write, daemon=True).start()
tty.setraw(0)
print("жду ввод\r\n", end="", flush=True)
decode = codecs.getincrementaldecoder("utf-8")()
seen = time.monotonic()
while True:
    ready = select.select([0], [], [], 0.004)[0]
    now = time.monotonic()
    if now - seen > 0.025:
        stalls.append([round((seen - start) * 1000), round((now - seen) * 1000)])
    seen = now
    if not ready:
        continue
    text = decode.decode(os.read(0, 65536))
    log.append([round((now - start) * 1000), text])
    echo = ""
    for ch in text:
        if ch in "\x7f\b":
            if line:
                line.pop()
            echo += "\b \b"
        elif ch == "\x03":
            sys.exit()
        else:
            line.append(ch)
            echo += "\r\n" if ch == "\r" else ch
    os.write(1, echo.encode())
