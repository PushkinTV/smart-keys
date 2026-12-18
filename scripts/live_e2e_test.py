# -*- coding: utf-8 -*-
"""Реальный live E2E-тест: запускает smart_keys.exe, открывает 2 настоящих окна Windows (Tkinter),
шлёт реальные Win32 SendInput-нажатия (как живой пользователь) и проверяет итоговый текст."""
import ctypes
import ctypes.wintypes as wt
import json
import subprocess
import tempfile
import threading
import time
import tkinter as tk
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "smart_keys.exe"
DICTS = ROOT / "dictionaries"

user32 = ctypes.WinDLL("user32", use_last_error=True)
INPUT_KEYBOARD = 1
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_UNICODE = 0x0004
VK_BACK = 0x08
ULONG_PTR = ctypes.c_uint64 if ctypes.sizeof(ctypes.c_void_p) == 8 else ctypes.c_uint32


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [
        ("wVk", wt.WORD),
        ("wScan", wt.WORD),
        ("dwFlags", wt.DWORD),
        ("time", wt.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class _INPUT_U(ctypes.Union):
    _fields_ = [("ki", KEYBDINPUT), ("_pad", ctypes.c_byte * 32)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUT_U)]


def send_char(ch: str):
    code = ord(ch)
    for flags in (KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP):
        inp = INPUT(type=INPUT_KEYBOARD)
        inp.u.ki = KEYBDINPUT(wVk=0, wScan=code, dwFlags=flags, time=0, dwExtraInfo=0)
        user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))
    time.sleep(0.025)


def send_backspace():
    for flags in (0, KEYEVENTF_KEYUP):
        inp = INPUT(type=INPUT_KEYBOARD)
        inp.u.ki = KEYBDINPUT(wVk=VK_BACK, wScan=0, dwFlags=flags, time=0, dwExtraInfo=0)
        user32.SendInput(1, ctypes.byref(inp), ctypes.sizeof(INPUT))
    time.sleep(0.05)


def type_text(s: str):
    for ch in s:
        send_char(ch)
    time.sleep(0.08)


def main():
    assert EXE.exists(), f"Missing {EXE}"
    with tempfile.TemporaryDirectory(prefix="sk_e2e_") as td:
        cfg_path = Path(td) / "config.json"
        cfg_path.write_text(json.dumps({
            "enabled": True,
            "autocorrect": True,
            "layout_switch": True,
            "secret_guard": True,
            "sound_on_secret": False,
            "auto_whitelist_after": 2,
            "excluded_processes": ["cmd.exe", "code.exe"],
            "user_words": [],
            "revert_counts": {},
            "typo_stats": {},
        }), encoding="utf-8")

        proc = subprocess.Popen([
            str(EXE), "--config", str(cfg_path), "--dicts", str(DICTS), "--no-mutex", "--no-tray"
        ])
        time.sleep(4.0)  # ждём загрузки словарей (~2с) и установки хука

        results = {}
        try:
            root = tk.Tk()
            root.title("SmartKeys E2E — Окно 1 (Telegram sim)")
            root.geometry("480x160+120+120")
            root.attributes("-topmost", True)
            box = tk.Text(root, font=("Consolas", 14))
            box.pack(expand=True, fill="both")
            root.update()
            root.lift()
            root.focus_force()
            box.focus_set()
            root.update()

            def scenario():
                time.sleep(0.4)
                # 1. Опечатки RU + раскладка RU
                type_text("Првиет, сеглдня [jhjij! ghbdtn ")
                time.sleep(0.15)
                results["s1"] = box.get("1.0", "end-1c")

                # 2. Откат Backspace + авто-вайтлист (2 раза)
                root.after(0, lambda: box.delete("1.0", "end"))
                time.sleep(0.1)
                type_text("првиет ")
                send_backspace()
                results["s2_revert1"] = box.get("1.0", "end-1c")
                type_text("првиет ")
                send_backspace()
                results["s2_revert2"] = box.get("1.0", "end-1c")
                type_text("првиет ")
                results["s2_whitelisted"] = box.get("1.0", "end-1c")

                # 3. Аббревиатуры и EN
                root.after(0, lambda: box.delete("1.0", "end"))
                time.sleep(0.1)
                type_text("teh API МЭИ руддщ ")
                results["s3_en"] = box.get("1.0", "end-1c")

                time.sleep(0.15)
                root.after(0, root.destroy)

            threading.Thread(target=scenario, daemon=True).start()
            root.mainloop()

            saved_cfg = json.loads(cfg_path.read_text(encoding="utf-8"))
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()

        print("LIVE E2E RESULTS:")
        for k, v in results.items():
            print(f"  {k}: {v!r}")
        print("  user_words:", saved_cfg.get("user_words"))
        print("  typo_stats:", saved_cfg.get("typo_stats"))

        assert results["s1"] == "Привет, сегодня хорошо! привет ", f"s1 failed: {results['s1']!r}"
        assert results["s2_revert1"] == "првиет ", f"s2_revert1 failed: {results['s2_revert1']!r}"
        assert results["s2_revert2"] == "првиет првиет ", f"s2_revert2 failed: {results['s2_revert2']!r}"
        assert results["s2_whitelisted"] == "првиет првиет првиет ", f"s2_whitelisted failed: {results['s2_whitelisted']!r}"
        assert results["s3_en"] == "the API МЭИ hello ", f"s3_en failed: {results['s3_en']!r}"
        assert "првиет" in saved_cfg.get("user_words", []), "првиет not auto-whitelisted!"
        print("ALL LIVE E2E CHECKS PASSED!")


if __name__ == "__main__":
    main()
