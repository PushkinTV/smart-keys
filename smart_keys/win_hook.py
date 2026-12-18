"""Нативный Win32 WH_KEYBOARD_LL хук через ctypes (без pynput и внешних зависимостей)."""
from __future__ import annotations

import ctypes
import ctypes.wintypes as wt
from typing import Callable

from .engine import TypingEngine

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

WH_KEYBOARD_LL = 13
WM_KEYDOWN = 0x0100
WM_SYSKEYDOWN = 0x0104
VK_BACK = 0x08
VK_RETURN = 0x0D
VK_TAB = 0x09
VK_ESCAPE = 0x1B
VK_CONTROL = 0x11
VK_MENU = 0x12
VK_LWIN = 0x5B
VK_RWIN = 0x5C

NAV_KEYS = {
    0x1B, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E,
}

# Уникальная метка наших собственных SendInput-событий (защита от бесконечной рекурсии)
SMARTKEYS_EXTRA = 0x534B4559  # 'SKEY'

INPUT_KEYBOARD = 1
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_UNICODE = 0x0004
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000

ULONG_PTR = ctypes.c_uint64 if ctypes.sizeof(ctypes.c_void_p) == 8 else ctypes.c_uint32


class KBDLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [
        ("vkCode", wt.DWORD),
        ("scanCode", wt.DWORD),
        ("flags", wt.DWORD),
        ("time", wt.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [
        ("wVk", wt.WORD),
        ("wScan", wt.WORD),
        ("dwFlags", wt.DWORD),
        ("time", wt.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class _INPUT_UNION(ctypes.Union):
    _fields_ = [("ki", KEYBDINPUT), ("_pad", ctypes.c_byte * 32)]


class INPUT(ctypes.Structure):
    _fields_ = [("type", wt.DWORD), ("u", _INPUT_UNION)]


HOOKPROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, wt.WPARAM, wt.LPARAM)

user32.SetWindowsHookExW.argtypes = [ctypes.c_int, HOOKPROC, wt.HINSTANCE, wt.DWORD]
user32.SetWindowsHookExW.restype = wt.HHOOK
user32.CallNextHookEx.argtypes = [wt.HHOOK, ctypes.c_int, wt.WPARAM, wt.LPARAM]
user32.CallNextHookEx.restype = ctypes.c_ssize_t
user32.UnhookWindowsHookEx.argtypes = [wt.HHOOK]
user32.UnhookWindowsHookEx.restype = wt.BOOL
user32.SendInput.argtypes = [wt.UINT, ctypes.POINTER(INPUT), ctypes.c_int]
user32.SendInput.restype = wt.UINT
user32.GetForegroundWindow.restype = wt.HWND
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetWindowThreadProcessId.restype = wt.DWORD
user32.GetKeyboardLayout.argtypes = [wt.DWORD]
user32.GetKeyboardLayout.restype = wt.HKL
user32.GetKeyboardState.argtypes = [ctypes.POINTER(ctypes.c_ubyte)]
user32.ToUnicodeEx.argtypes = [
    wt.UINT, wt.UINT, ctypes.POINTER(ctypes.c_ubyte),
    ctypes.c_wchar_p, ctypes.c_int, wt.UINT, wt.HKL,
]
user32.GetAsyncKeyState.argtypes = [ctypes.c_int]
user32.GetAsyncKeyState.restype = ctypes.c_short


def get_active_process_name() -> str | None:
    hwnd = user32.GetForegroundWindow()
    if not hwnd:
        return None
    pid = wt.DWORD(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if not pid.value:
        return None
    hproc = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid.value)
    if not hproc:
        return None
    try:
        buf = ctypes.create_unicode_buffer(512)
        size = wt.DWORD(512)
        if kernel32.QueryFullProcessImageNameW(hproc, 0, buf, ctypes.byref(size)):
            return buf.value.rsplit("\\", 1)[-1].lower()
    finally:
        kernel32.CloseHandle(hproc)
    return None


def _vk_to_char(vk: int, scan: int) -> str | None:
    if vk == VK_RETURN:
        return "\n"
    if vk == VK_TAB:
        return "\t"
    state = (ctypes.c_ubyte * 256)()
    user32.GetKeyboardState(state)
    # Дополнительно проверяем реальное состояние Shift и CapsLock
    if user32.GetAsyncKeyState(0x10) & 0x8000:
        state[0x10] = 0x80
    if user32.GetKeyState(0x14) & 0x0001:
        state[0x14] = 0x01
    hwnd = user32.GetForegroundWindow()
    tid = user32.GetWindowThreadProcessId(hwnd, None) if hwnd else 0
    hkl = user32.GetKeyboardLayout(tid)
    buf = ctypes.create_unicode_buffer(8)
    rc = user32.ToUnicodeEx(vk, scan, state, buf, 8, 0, hkl)
    if rc == 1:
        return buf.value[0]
    return None


def send_replacement(backspaces: int, text: str) -> None:
    items: list[INPUT] = []
    for _ in range(backspaces):
        for flags in (0, KEYEVENTF_KEYUP):
            inp = INPUT(type=INPUT_KEYBOARD)
            inp.u.ki = KEYBDINPUT(wVk=VK_BACK, wScan=0, dwFlags=flags, time=0, dwExtraInfo=SMARTKEYS_EXTRA)
            items.append(inp)
    for ch in text:
        if ch == "\n":
            for flags in (0, KEYEVENTF_KEYUP):
                inp = INPUT(type=INPUT_KEYBOARD)
                inp.u.ki = KEYBDINPUT(wVk=VK_RETURN, wScan=0, dwFlags=flags, time=0, dwExtraInfo=SMARTKEYS_EXTRA)
                items.append(inp)
            continue
        code = ord(ch)
        for flags in (KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP):
            inp = INPUT(type=INPUT_KEYBOARD)
            inp.u.ki = KEYBDINPUT(wVk=0, wScan=code, dwFlags=flags, time=0, dwExtraInfo=SMARTKEYS_EXTRA)
            items.append(inp)
    if items:
        arr = (INPUT * len(items))(*items)
        user32.SendInput(len(items), arr, ctypes.sizeof(INPUT))


def _mod_pressed() -> bool:
    return any(user32.GetAsyncKeyState(k) & 0x8000 for k in (VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN))


class KeyboardHook:
    def __init__(self, engine: TypingEngine, on_secret_warn: Callable[[str], None] | None = None) -> None:
        self.engine = engine
        self.on_secret_warn = on_secret_warn
        self._hook: wt.HHOOK | None = None
        self._thread_id: int | None = None
        self._proc = HOOKPROC(self._callback)
        self._last_hwnd: int = 0

    def _callback(self, nCode: int, wParam: wt.WPARAM, lParam: wt.LPARAM) -> int:
        if nCode >= 0 and wParam in (WM_KEYDOWN, WM_SYSKEYDOWN):
            info = ctypes.cast(lParam, ctypes.POINTER(KBDLLHOOKSTRUCT)).contents
            # Игнорируем наши собственные синтетические нажатия
            if info.dwExtraInfo == SMARTKEYS_EXTRA:
                return user32.CallNextHookEx(self._hook, nCode, wParam, lParam)

            hwnd = user32.GetForegroundWindow() or 0
            if hwnd != self._last_hwnd:
                self._last_hwnd = hwnd
                self.engine.on_navigation()

            if _mod_pressed():
                self.engine.on_navigation()
                return user32.CallNextHookEx(self._hook, nCode, wParam, lParam)

            vk = info.vkCode
            if vk in NAV_KEYS:
                self.engine.on_navigation()
                return user32.CallNextHookEx(self._hook, nCode, wParam, lParam)

            proc = get_active_process_name()
            if vk == VK_BACK:
                act = self.engine.on_backspace(proc)
                if act.kind == "replace":
                    send_replacement(act.backspaces, act.insert_text)
                    return 1  # поглощаем оригинальный Backspace
                return user32.CallNextHookEx(self._hook, nCode, wParam, lParam)

            ch = _vk_to_char(vk, info.scanCode)
            if ch:
                act = self.engine.on_char(ch, proc)
                if act.kind == "warn_secret":
                    if self.on_secret_warn:
                        self.on_secret_warn(act.reason)
                elif act.kind == "replace":
                    send_replacement(act.backspaces, act.insert_text)
                    return 1  # поглощаем триггер (он уже включён в insert_text)

        return user32.CallNextHookEx(self._hook, nCode, wParam, lParam)

    def run_forever(self) -> None:
        self._thread_id = kernel32.GetCurrentThreadId()
        self._hook = user32.SetWindowsHookExW(WH_KEYBOARD_LL, self._proc, None, 0)
        if not self._hook:
            raise OSError(f"SetWindowsHookExW failed: {ctypes.get_last_error()}")
        msg = wt.MSG()
        try:
            while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
                user32.TranslateMessage(ctypes.byref(msg))
                user32.DispatchMessageW(ctypes.byref(msg))
        finally:
            if self._hook:
                user32.UnhookWindowsHookEx(self._hook)
                self._hook = None

    def stop(self) -> None:
        if self._thread_id:
            user32.PostThreadMessageW(self._thread_id, 0x0012, 0, 0)  # WM_QUIT
