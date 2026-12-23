"""Приёмник в терминале: какими кусками приходит ввод и что вышло в строке."""
import json
import os
import sys
import termios
import time
import tty

out, start = sys.argv[1], time.monotonic()
line, log = [], []
#: Клавиатура у окна терминала. Терминал сам говорит об этом, если попросить (режим 1004).
focused = False
saved = termios.tcgetattr(0)
tty.setraw(0)
os.write(1, "жду ввод\r\n\x1b[?1004h".encode())


def save():
    with open(out + ".tmp", "w", encoding="utf-8") as f:
        json.dump({"line": "".join(line), "log": log, "focused": focused}, f, ensure_ascii=False)
    os.replace(out + ".tmp", out)


save()
tail = b""
while True:
    data = tail + os.read(0, 65536)
    if not data or b"\x04" in data:
        break
    # Буква могла разорваться на границе куска.
    text = data.decode("utf-8", "ignore")
    tail = data[len(text.encode()):]
    for said, has in (("\x1b[O", False), ("\x1b[I", True)):
        if said in text:
            focused, text = has, text.replace(said, "")
            if has:
                os.write(1, b"\x1b[?1004l")  # дальше знать незачем
    log.append([round((time.monotonic() - start) * 1000), text])
    echo = ""
    for ch in text:
        if ch in "\x7f\b":
            if line:
                line.pop()
            echo += "\b \b"
        else:
            line.append(ch)
            echo += "\r\n" if ch == "\r" else ch
    os.write(1, echo.encode())
    save()
termios.tcsetattr(0, termios.TCSADRAIN, saved)
